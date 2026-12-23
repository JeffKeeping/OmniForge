mod cleaner;
mod disk_health;
mod downloader;
mod indexer;
mod mem_reduct;
mod system;

use cleaner::{CleanExecutionReport, CleanupRule, RuleScanResult};
use disk_health::PhysicalDiskHealth;
use downloader::{DownloadManager, DownloadTask, NewDownloadRequest, ProbeResult};
use indexer::{FileIndexer, IndexStatus, SearchRequest, SearchResponse};
use mem_reduct::{MemoryCleanOptions, MemoryCleanResult, MemorySnapshot, ProcessMemoryItem};
use parking_lot::RwLock;
use std::sync::Arc;
use system::{LiveMetrics, SystemOverview, WindowsThemeInfo};
use tauri::{AppHandle, Manager, State};

pub struct AppState {
    pub rules: RwLock<Vec<CleanupRule>>,
    pub downloader: Arc<DownloadManager>,
    pub indexer: Arc<FileIndexer>,
}

#[tauri::command]
fn get_system_overview() -> SystemOverview {
    system::get_system_overview()
}

#[tauri::command]
fn get_live_metrics() -> LiveMetrics {
    system::get_live_metrics()
}

#[tauri::command]
fn get_windows_theme() -> WindowsThemeInfo {
    system::get_windows_theme()
}

#[tauri::command]
fn set_window_theme(app: AppHandle, dark: bool) -> Result<(), String> {
    #[cfg(windows)]
    if let Some(window) = app.get_webview_window("main") {
        let _ = window_vibrancy::apply_mica(&window, Some(dark));
    }
    Ok(())
}

#[tauri::command]
fn relaunch_as_admin(app: AppHandle) -> Result<(), String> {
    system::relaunch_as_admin()?;
    app.exit(0);
    Ok(())
}

#[tauri::command]
fn open_in_explorer(path: String) -> Result<(), String> {
    system::open_in_explorer(&path)
}

#[tauri::command]
fn open_file_default(path: String) -> Result<(), String> {
    system::open_file_default(&path)
}

#[tauri::command]
fn show_file_properties(path: String) -> Result<(), String> {
    system::show_file_properties(&path)
}

#[tauri::command]
fn delete_indexed_file(state: State<'_, AppState>, path: String) -> Result<(), String> {
    system::trash_file(&path)?;
    state.indexer.remove_path(&path);
    Ok(())
}

#[tauri::command]
fn read_clipboard_url() -> Option<String> {
    let text = system::read_clipboard_text()?;
    let trimmed = text.trim();
    if (trimmed.starts_with("http://") || trimmed.starts_with("https://"))
        && !trimmed.contains('\n')
        && trimmed.len() < 2048
    {
        Some(trimmed.to_string())
    } else {
        None
    }
}

// === STORAGE CLEANER ===

#[tauri::command]
fn get_cleanup_rules(state: State<'_, AppState>) -> Vec<CleanupRule> {
    state.rules.read().clone()
}

#[tauri::command]
async fn scan_cleanup_rules(state: State<'_, AppState>) -> Result<Vec<RuleScanResult>, String> {
    let rules = state.rules.read().clone();
    tokio::task::spawn_blocking(move || cleaner::scan_rules(&rules))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn execute_cleanup(
    state: State<'_, AppState>,
    selected_ids: Vec<String>,
) -> Result<CleanExecutionReport, String> {
    let rules = state.rules.read().clone();
    tokio::task::spawn_blocking(move || cleaner::execute_cleanup(&rules, &selected_ids))
        .await
        .map_err(|e| e.to_string())
}

// === DISK HEALTH (SMART / NVMe) ===

#[tauri::command]
async fn get_disk_health() -> Result<Vec<PhysicalDiskHealth>, String> {
    tokio::task::spawn_blocking(disk_health::scan_physical_disks)
        .await
        .map_err(|e| e.to_string())
}

// === MEMORY OPTIMIZER ===

#[tauri::command]
fn get_memory_snapshot() -> MemorySnapshot {
    mem_reduct::get_memory_snapshot()
}

#[tauri::command]
async fn clean_system_memory(options: MemoryCleanOptions) -> Result<MemoryCleanResult, String> {
    tokio::task::spawn_blocking(move || mem_reduct::clean_memory(&options))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn list_top_memory_processes(limit: Option<usize>) -> Result<Vec<ProcessMemoryItem>, String> {
    let n = limit.unwrap_or(10);
    tokio::task::spawn_blocking(move || mem_reduct::list_top_memory_processes(n))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn trim_process_memory(pid: u32) -> Result<u64, String> {
    tokio::task::spawn_blocking(move || mem_reduct::trim_single_process(pid))
        .await
        .map_err(|e| e.to_string())?
}

// === MULTI-THREAD DOWNLOADER ===

#[tauri::command]
fn list_downloads(state: State<'_, AppState>) -> Vec<DownloadTask> {
    state.downloader.list_tasks()
}

#[tauri::command]
async fn probe_download_url(
    state: State<'_, AppState>,
    url: String,
    referer: Option<String>,
) -> Result<ProbeResult, String> {
    state.downloader.probe_url(&url, referer).await
}

#[tauri::command]
async fn add_download_task(
    app: AppHandle,
    state: State<'_, AppState>,
    request: NewDownloadRequest,
) -> Result<DownloadTask, String> {
    state.downloader.add_task(app, request).await
}

#[tauri::command]
fn start_download_task(
    app: AppHandle,
    state: State<'_, AppState>,
    task_id: String,
) -> Result<(), String> {
    state.downloader.start_task(app, &task_id)
}

#[tauri::command]
fn pause_download_task(
    app: AppHandle,
    state: State<'_, AppState>,
    task_id: String,
) -> Result<(), String> {
    state.downloader.pause_task(&app, &task_id)
}

#[tauri::command]
fn remove_download_task(
    app: AppHandle,
    state: State<'_, AppState>,
    task_id: String,
    delete_file: bool,
) -> Result<(), String> {
    state
        .downloader
        .remove_task(&app, &task_id, delete_file)
}

#[tauri::command]
fn pause_all_downloads(app: AppHandle, state: State<'_, AppState>) {
    state.downloader.pause_all(&app);
}

#[tauri::command]
fn resume_all_downloads(app: AppHandle, state: State<'_, AppState>) {
    state.downloader.resume_all(app);
}

#[tauri::command]
fn clear_completed_downloads(app: AppHandle, state: State<'_, AppState>) {
    state.downloader.clear_completed(&app);
}

#[tauri::command]
async fn add_batch_downloads(
    app: AppHandle,
    state: State<'_, AppState>,
    urls: Vec<String>,
    save_dir: Option<String>,
    threads: Option<usize>,
) -> Result<usize, String> {
    let mut created = 0usize;
    for raw in urls {
        let u = raw.trim().to_string();
        if !(u.starts_with("http://") || u.starts_with("https://")) {
            continue;
        }
        let req = NewDownloadRequest {
            url: u,
            filename: None,
            save_dir: save_dir.clone(),
            threads,
            speed_limit_kbps: Some(0),
            referer: None,
            auto_categorize: Some(true),
        };
        if state.downloader.add_task(app.clone(), req).await.is_ok() {
            created += 1;
        }
    }
    Ok(created)
}

#[tauri::command]
async fn verify_download_sha256(
    app: AppHandle,
    state: State<'_, AppState>,
    task_id: String,
) -> Result<String, String> {
    let dl = Arc::clone(&state.downloader);
    tokio::task::spawn_blocking(move || dl.compute_task_sha256(&app, &task_id))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
fn export_browser_bridge() -> Result<String, String> {
    downloader::export_browser_bridge_manifest()
}

// === FILE INDEXER & SEARCH ===

#[tauri::command]
fn get_index_status(state: State<'_, AppState>) -> IndexStatus {
    state.indexer.get_status()
}

#[tauri::command]
fn rebuild_file_index(
    app: AppHandle,
    state: State<'_, AppState>,
    roots: Vec<String>,
) -> Result<(), String> {
    state.indexer.rebuild_index(app, roots)
}

#[tauri::command]
async fn search_files(
    state: State<'_, AppState>,
    request: SearchRequest,
) -> Result<SearchResponse, String> {
    let idx = Arc::clone(&state.indexer);
    tokio::task::spawn_blocking(move || idx.search(&request))
        .await
        .map_err(|e| e.to_string())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let downloader = Arc::new(DownloadManager::new());
    let indexer = Arc::new(FileIndexer::new());

    let idx_hook = Arc::clone(&indexer);
    downloader.set_on_complete_hook(Arc::new(move |saved_path| {
        idx_hook.upsert_path(saved_path);
    }));

    let state = AppState {
        rules: RwLock::new(cleaner::builtin_rules()),
        downloader,
        indexer: Arc::clone(&indexer),
    };

    let auto_idx = Arc::clone(&indexer);

    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_shell::init())
        .manage(state)
        .setup(move |app| {
            #[cfg(windows)]
            if let Some(window) = app.get_webview_window("main") {
                let theme = system::get_windows_theme();
                let _ = window_vibrancy::apply_mica(&window, Some(theme.is_dark));
                // Force fresh runtime window/taskbar icon from embedded PNG bytes
                if let Ok(icon) = tauri::image::Image::from_bytes(include_bytes!("../icons/icon.png")) {
                    let _ = window.set_icon(icon);
                }
            }
            // Automatically resume incremental file index watcher on startup (never forces full rescan)
            auto_idx.start_auto_sync(app.handle().clone());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_system_overview,
            get_live_metrics,
            get_windows_theme,
            set_window_theme,
            relaunch_as_admin,
            open_in_explorer,
            open_file_default,
            show_file_properties,
            delete_indexed_file,
            read_clipboard_url,
            get_cleanup_rules,
            scan_cleanup_rules,
            execute_cleanup,
            get_disk_health,
            get_memory_snapshot,
            clean_system_memory,
            list_top_memory_processes,
            trim_process_memory,
            list_downloads,
            probe_download_url,
            add_download_task,
            add_batch_downloads,
            start_download_task,
            pause_download_task,
            pause_all_downloads,
            resume_all_downloads,
            clear_completed_downloads,
            remove_download_task,
            verify_download_sha256,
            export_browser_bridge,
            get_index_status,
            rebuild_file_index,
            search_files,
        ])
        .run(tauri::generate_context!())
        .expect("error while running OmniForge");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_no_dangerous_rules_or_legacy_brands() {
        let rules = cleaner::builtin_rules();
        assert!(!rules.is_empty());
        for r in &rules {
            assert!(r.level >= 1, "dangerous level-0 rule should be removed: {}", r.name);
            let low = format!("{} {}", r.name, r.description).to_lowercase();
            assert!(!low.contains("dism++"));
            assert!(!low.contains("idm"));
            assert!(!low.contains("everything"));
        }
    }

    #[test]
    fn test_disk_health_and_memory_snapshot() {
        let disks = disk_health::scan_physical_disks();
        println!("Found {} physical disks: {:?}", disks.len(), disks.iter().map(|d| (&d.model, d.temperature_c, d.health_percent, d.smart_available)).collect::<Vec<_>>());
        assert!(!disks.is_empty());
        let mem = mem_reduct::get_memory_snapshot();
        assert!(mem.phys_total_bytes > 0);
    }
}
