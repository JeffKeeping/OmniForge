mod cleaner;
mod disk_health;
mod downloader;
mod indexer;
mod mem_reduct;
mod system;
mod uninstaller;

use cleaner::{CleanExecutionReport, CleanupRule, RuleScanResult};
use disk_health::PhysicalDiskHealth;
use downloader::{DownloadManager, DownloadTask, NewDownloadRequest, ProbeResult};
use indexer::{FileIndexer, IndexStatus, SearchRequest, SearchResponse};
use mem_reduct::{MemoryCleanOptions, MemoryCleanResult, MemorySnapshot, ProcessMemoryItem};
use parking_lot::RwLock;
use std::sync::Arc;
use system::{LiveMetrics, SystemOverview, WindowsThemeInfo};
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager, State, WindowEvent};
use uninstaller::{
    AppIconRequest, InstalledApp, LeftoverCleanReport, LeftoverCleanTarget, LeftoverScanResult,
    UninstallExecResult,
};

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
async fn start_download_task(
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
async fn resume_all_downloads(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<(), String> {
    state.downloader.resume_all(app);
    Ok(())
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
    app: AppHandle,
    state: State<'_, AppState>,
    request: SearchRequest,
) -> Result<SearchResponse, String> {
    let idx = Arc::clone(&state.indexer);
    tokio::task::spawn_blocking(move || idx.search(Some(&app), &request))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn unload_file_index(state: State<'_, AppState>) {
    state.indexer.unload();
}

// === APP UNINSTALLER ===

#[tauri::command]
async fn list_installed_apps() -> Result<Vec<InstalledApp>, String> {
    tokio::task::spawn_blocking(uninstaller::list_installed_apps)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn list_store_apps() -> Result<Vec<InstalledApp>, String> {
    tokio::task::spawn_blocking(uninstaller::list_store_apps)
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn run_app_uninstall(
    app: InstalledApp,
    quiet: bool,
) -> Result<UninstallExecResult, String> {
    tokio::task::spawn_blocking(move || uninstaller::run_app_uninstall(&app, quiet))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn scan_app_leftovers(app: InstalledApp) -> Result<LeftoverScanResult, String> {
    tokio::task::spawn_blocking(move || uninstaller::scan_app_leftovers(&app))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn clean_app_leftovers(
    targets: Vec<LeftoverCleanTarget>,
) -> Result<LeftoverCleanReport, String> {
    tokio::task::spawn_blocking(move || uninstaller::clean_leftovers(&targets))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn terminate_app_processes(pids: Vec<u32>) -> Result<usize, String> {
    tokio::task::spawn_blocking(move || uninstaller::terminate_processes(&pids))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn remove_uninstall_entry(registry_key: String) -> Result<(), String> {
    uninstaller::remove_uninstall_entry(&registry_key)
}

#[tauri::command]
fn is_uninstall_entry_present(registry_key: String) -> bool {
    uninstaller::is_uninstall_entry_present(&registry_key)
}

#[tauri::command]
fn jump_to_registry_key(registry_key: String) -> Result<(), String> {
    uninstaller::jump_to_registry_key(&registry_key)
}

#[tauri::command]
async fn get_app_icons(
    requests: Vec<AppIconRequest>,
) -> Result<std::collections::HashMap<String, String>, String> {
    tokio::task::spawn_blocking(move || uninstaller::get_app_icons(&requests))
        .await
        .map_err(|e| e.to_string())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    #[cfg(windows)]
    if std::env::var_os("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS").is_none() {
        std::env::set_var(
            "WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS",
            "--disable-background-networking --disable-component-update --disable-sync --no-pings --disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection,Translate",
        );
    }

    let downloader = Arc::new(DownloadManager::new());
    let indexer = Arc::new(FileIndexer::new());

    let idx_hook = Arc::clone(&indexer);
    downloader.set_on_complete_hook(Arc::new(move |saved_path| {
        idx_hook.upsert_path(saved_path);
    }));

    let state = AppState {
        rules: RwLock::new(cleaner::builtin_rules()),
        downloader,
        indexer,
    };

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

            // Build Windows System Tray ("隐藏的图标") with Show / Quick Memory Clean / Quit
            let show_item = MenuItem::with_id(app, "show", "显示 OmniForge", true, None::<&str>)?;
            let clean_mem_item =
                MenuItem::with_id(app, "clean_mem", "快速清理内存", true, None::<&str>)?;
            let sep = PredefinedMenuItem::separator(app)?;
            let quit_item = MenuItem::with_id(app, "quit", "退出", true, None::<&str>)?;
            let tray_menu = Menu::with_items(app, &[&show_item, &clean_mem_item, &sep, &quit_item])?;

            let mut tray_builder = TrayIconBuilder::with_id("omniforge-tray")
                .menu(&tray_menu)
                .show_menu_on_left_click(false)
                .tooltip("OmniForge")
                .on_menu_event(|app_handle, event| match event.id().as_ref() {
                    "show" => {
                        if let Some(win) = app_handle.get_webview_window("main") {
                            let _ = win.unminimize();
                            let _ = win.show();
                            let _ = win.set_focus();
                        }
                    }
                    "clean_mem" => {
                        std::thread::spawn(|| {
                            let opts = MemoryCleanOptions {
                                working_sets: true,
                                system_file_cache: true,
                                standby_list: true,
                                standby_list_low: false,
                                modified_page_list: true,
                                combine_memory_lists: true,
                            };
                            let _ = mem_reduct::clean_memory(&opts);
                        });
                    }
                    "quit" => {
                        app_handle.exit(0);
                    }
                    _ => {}
                })
                .on_tray_icon_event(|tray, event| match event {
                    TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    }
                    | TrayIconEvent::DoubleClick {
                        button: MouseButton::Left,
                        ..
                    } => {
                        if let Some(win) = tray.app_handle().get_webview_window("main") {
                            let _ = win.unminimize();
                            let _ = win.show();
                            let _ = win.set_focus();
                        }
                    }
                    _ => {}
                });

            if let Ok(tray_icon) =
                tauri::image::Image::from_bytes(include_bytes!("../icons/32x32.png"))
            {
                tray_builder = tray_builder.icon(tray_icon);
            }
            let _ = tray_builder.build(app)?;

            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                let _ = window.hide();
                if let Some(state) = window.try_state::<AppState>() {
                    state.indexer.unload();
                }
                system::trim_current_process_working_set();
            }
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
            unload_file_index,
            list_installed_apps,
            list_store_apps,
            run_app_uninstall,
            scan_app_leftovers,
            clean_app_leftovers,
            terminate_app_processes,
            remove_uninstall_entry,
            is_uninstall_entry_present,
            jump_to_registry_key,
            get_app_icons,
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

    #[test]
    fn test_list_installed_apps() {
        let apps = uninstaller::list_installed_apps();
        let user_apps = apps.iter().filter(|a| a.category == "app").count();
        println!("Found {} registry entries ({} normal apps)", apps.len(), user_apps);
        assert!(!apps.is_empty());

        let sample_reqs: Vec<AppIconRequest> = apps
            .iter()
            .filter(|a| a.category == "app")
            .take(20)
            .map(|a| AppIconRequest {
                id: a.id.clone(),
                name: a.name.clone(),
                icon_source: a.icon_source.clone(),
                install_location: a.install_location.clone(),
                uninstall_string: a.uninstall_string.clone(),
                is_store_app: a.is_store_app,
            })
            .collect();
        let icons = uninstaller::get_app_icons(&sample_reqs);
        println!("Extracted {}/{} native Win32 app icons", icons.len(), sample_reqs.len());
        assert!(!icons.is_empty());
    }
}
