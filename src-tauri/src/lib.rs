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
use mem_reduct::{
    MemoryCleanOptions, MemoryCleanResult, MemoryHistoryStore, MemorySnapshot, ProcessMemoryItem,
};
use parking_lot::{Mutex, RwLock};
use serde::Serialize;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};
use system::{LiveMetrics, SingleInstanceGuard, SystemOverview, WindowsThemeInfo};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{
    AppHandle, Emitter, Manager, PhysicalPosition, State, WebviewUrl, WebviewWindowBuilder,
    WindowEvent,
};
use uninstaller::{
    AppIconRequest, InstalledApp, LeftoverCleanReport, LeftoverCleanTarget, LeftoverScanResult,
    UninstallExecResult,
};

pub struct AppState {
    pub rules: RwLock<Vec<CleanupRule>>,
    pub downloader: Arc<DownloadManager>,
    pub indexer: Arc<FileIndexer>,
    pub active_tab: RwLock<String>,
    pub is_dark: RwLock<bool>,
    pub mica_active: AtomicBool,
    pub last_tray_open_ms: AtomicU64,
    pub instance_guard: Mutex<Option<SingleInstanceGuard>>,
}

fn now_epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn clean_exit_app(app: &AppHandle) {
    if let Some(tray) = app.remove_tray_by_id("omniforge-tray") {
        drop(tray);
    }
    if let Some(state) = app.try_state::<AppState>() {
        if let Some(mut g) = state.instance_guard.lock().take() {
            g.release();
        }
    }
    app.exit(0);
}

#[derive(Debug, Clone, Serialize)]
struct TraySyncPayload {
    active_tab: String,
    is_dark: bool,
    is_elevated: bool,
    supports_mica: bool,
    accent_hex: String,
    accent_light_hex: String,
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
fn get_windows_theme(state: State<'_, AppState>) -> WindowsThemeInfo {
    let mut info = system::get_windows_theme();
    info.supports_mica = state.mica_active.load(Ordering::Relaxed);
    info
}

#[tauri::command]
fn set_window_theme(app: AppHandle, state: State<'_, AppState>, dark: bool) -> Result<bool, String> {
    *state.is_dark.write() = dark;
    #[cfg(windows)]
    {
        let mut mica_ok = false;
        if let Some(window) = app.get_webview_window("main") {
            if system::supports_win11_mica() {
                mica_ok = window_vibrancy::apply_mica(&window, Some(dark)).is_ok();
            }
        }
        state.mica_active.store(mica_ok, Ordering::Relaxed);
        if let Some(tray_win) = app.get_webview_window("tray-menu") {
            if let Ok(hwnd) = tray_win.hwnd() {
                system::apply_win11_flyout_backdrop(hwnd.0 as isize, dark);
            }
            let theme = system::get_windows_theme();
            let _ = tray_win.emit(
                "tray-sync",
                TraySyncPayload {
                    active_tab: state.active_tab.read().clone(),
                    is_dark: dark,
                    is_elevated: system::is_elevated(),
                    supports_mica: mica_ok,
                    accent_hex: theme.accent_hex,
                    accent_light_hex: theme.accent_light_hex,
                },
            );
        }
        return Ok(mica_ok);
    }
    #[cfg(not(windows))]
    Ok(false)
}

#[tauri::command]
fn set_active_tab(state: State<'_, AppState>, tab: String) {
    *state.active_tab.write() = tab;
}

#[tauri::command]
fn relaunch_as_admin(app: AppHandle) -> Result<(), String> {
    // Release single-instance lock & tray icon cleanly before launching elevated handoff instance
    if let Some(state) = app.try_state::<AppState>() {
        if let Some(mut g) = state.instance_guard.lock().take() {
            g.release();
        }
    }
    match system::launch_self_elevated_with_arg(Some("--install-skip-uac")) {
        Ok(_) => {
            clean_exit_app(&app);
            Ok(())
        }
        Err(e) => {
            // Re-acquire lock if user cancelled UAC prompt
            if let Some(state) = app.try_state::<AppState>() {
                *state.instance_guard.lock() = system::acquire_single_instance(false);
            }
            Err(e)
        }
    }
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
    system::read_clipboard_url()
}

// === WINDOWS 11 FLUENT TRAY FLYOUT COMMANDS ===

#[tauri::command]
fn tray_get_state(state: State<'_, AppState>) -> TraySyncPayload {
    let theme = system::get_windows_theme();
    TraySyncPayload {
        active_tab: state.active_tab.read().clone(),
        is_dark: *state.is_dark.read(),
        is_elevated: system::is_elevated(),
        supports_mica: state.mica_active.load(Ordering::Relaxed),
        accent_hex: theme.accent_hex,
        accent_light_hex: theme.accent_light_hex,
    }
}

#[tauri::command]
fn tray_hide_menu(app: AppHandle) {
    if let Some(w) = app.get_webview_window("tray-menu") {
        let _ = w.hide();
    }
}

#[tauri::command]
fn tray_navigate(app: AppHandle, state: State<'_, AppState>, tab: String) {
    *state.active_tab.write() = tab.clone();
    if let Some(w) = app.get_webview_window("tray-menu") {
        let _ = w.hide();
    }
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.unminimize();
        let _ = win.show();
        let _ = win.set_focus();
        let _ = win.emit("tray-navigate", tab);
    }
}

#[tauri::command]
fn tray_quick_clean_memory(app: AppHandle) {
    if let Some(w) = app.get_webview_window("tray-menu") {
        let _ = w.hide();
    }
    std::thread::spawn(move || {
        // Fast non-blocking memory clean (skips synchronous dirty-page disk flush & full-RAM page scan)
        let opts = MemoryCleanOptions {
            working_sets: true,
            system_file_cache: true,
            standby_list: true,
            standby_list_low: false,
            modified_page_list: false,
            combine_memory_lists: false,
        };
        let res = mem_reduct::clean_memory(&opts);
        let history = mem_reduct::get_memory_history();
        let _ = app.emit("memory-history-updated", history);
        let _ = app.emit("memory-cleaned-from-tray", res);
    });
}

#[tauri::command]
fn tray_quit_app(app: AppHandle) {
    clean_exit_app(&app);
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
fn get_memory_history() -> MemoryHistoryStore {
    mem_reduct::get_memory_history()
}

#[tauri::command]
fn clear_memory_history(app: AppHandle) -> MemoryHistoryStore {
    mem_reduct::clear_memory_history();
    let h = mem_reduct::get_memory_history();
    let _ = app.emit("memory-history-updated", &h);
    h
}

#[tauri::command]
async fn clean_system_memory(
    app: AppHandle,
    options: MemoryCleanOptions,
) -> Result<MemoryCleanResult, String> {
    let res = tokio::task::spawn_blocking(move || mem_reduct::clean_memory(&options))
        .await
        .map_err(|e| e.to_string())?;
    let history = mem_reduct::get_memory_history();
    let _ = app.emit("memory-history-updated", history);
    Ok(res)
}

#[tauri::command]
async fn list_top_memory_processes(limit: Option<usize>) -> Result<Vec<ProcessMemoryItem>, String> {
    let n = limit.unwrap_or(10);
    tokio::task::spawn_blocking(move || mem_reduct::list_top_memory_processes(n))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn trim_process_memory(
    app: AppHandle,
    pid: u32,
    proc_name: Option<String>,
) -> Result<u64, String> {
    let freed = tokio::task::spawn_blocking(move || {
        mem_reduct::trim_single_process(pid, proc_name.as_deref())
    })
    .await
    .map_err(|e| e.to_string())??;
    let history = mem_reduct::get_memory_history();
    let _ = app.emit("memory-history-updated", history);
    Ok(freed)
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
    // Grace period (90s) avoids re-reading disk on quick tab switches while still reclaiming idle RAM
    state.indexer.schedule_delayed_unload(90);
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

fn open_fluent_tray_menu(app: &AppHandle) {
    let Some(tray_win) = app.get_webview_window("tray-menu") else {
        return;
    };

    let scale = tray_win.scale_factor().unwrap_or(1.0);
    let (phys_w, phys_h) = tray_win
        .outer_size()
        .map(|s| (s.width as i32, s.height as i32))
        .unwrap_or(((244.0 * scale).round() as i32, (412.0 * scale).round() as i32));
    let margin = (12.0 * scale).round() as i32;

    // Fixed Windows 11 system-tray flyout anchor: bottom-right of active monitor's work area
    // directly above the taskbar (matches Win11 Quick Settings / Notification flyout, never jumps with mouse).
    let (_, (wl, wt, wr, wb)) = system::get_cursor_and_work_area();
    let x = (wr - phys_w - margin).max(wl + margin);
    let y = (wb - phys_h - margin).max(wt + margin);

    let _ = tray_win.set_position(PhysicalPosition::new(x, y));

    if let Some(state) = app.try_state::<AppState>() {
        state.last_tray_open_ms.store(now_epoch_ms(), Ordering::SeqCst);
        let is_dark = *state.is_dark.read();
        let theme = system::get_windows_theme();
        #[cfg(windows)]
        if let Ok(hwnd) = tray_win.hwnd() {
            system::apply_win11_flyout_backdrop(hwnd.0 as isize, is_dark);
        }
        let _ = tray_win.emit(
            "tray-sync",
            TraySyncPayload {
                active_tab: state.active_tab.read().clone(),
                is_dark,
                is_elevated: system::is_elevated(),
                supports_mica: state.mica_active.load(Ordering::Relaxed),
                accent_hex: theme.accent_hex,
                accent_light_hex: theme.accent_light_hex,
            },
        );
    }

    let _ = tray_win.show();
    #[cfg(windows)]
    if let Ok(hwnd) = tray_win.hwnd() {
        system::force_foreground_window(hwnd.0 as isize);
    }
    let _ = tray_win.set_focus();
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let args: Vec<String> = std::env::args().collect();
    let is_handoff = args
        .iter()
        .any(|a| a == "--install-skip-uac" || a == "--elevated-launch");

    // 1. Single-Instance Guard FIRST: if an instance is already running (even hidden in tray or
    //    elevated), wake its main window immediately and exit without spawning duplicate tray icons.
    let single_guard = match system::acquire_single_instance(is_handoff) {
        Some(g) => g,
        None => return,
    };

    // 2. Early permanent Skip-UAC admin routing (only if skip_uac.flag matches THIS exact exe path)
    let skip_uac_bypass = args.iter().any(|a| a == "--no-skip-uac");
    if !skip_uac_bypass && system::is_skip_uac_enabled() && !system::is_elevated() && !is_handoff {
        // Release single-instance lock BEFORE handing off to scheduled elevated task
        drop(single_guard);
        if system::route_permanent_admin_on_startup() {
            return;
        }
        // Fallback if scheduled task failed -> re-acquire and continue normally
        let Some(re_guard) = system::acquire_single_instance(false) else {
            return;
        };
        run_with_guard(re_guard);
        return;
    }

    // Handle --install-skip-uac / --uninstall-skip-uac flags when already elevated
    if !skip_uac_bypass && system::route_permanent_admin_on_startup() {
        return;
    }

    run_with_guard(single_guard);
}

fn run_with_guard(single_guard: SingleInstanceGuard) {
    #[cfg(windows)]
    if std::env::var_os("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS").is_none() {
        std::env::set_var(
            "WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS",
            "--disable-background-networking --disable-component-update --disable-sync --no-pings --disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection,Translate",
        );
    }

    let init_theme = system::get_windows_theme();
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
        active_tab: RwLock::new("dashboard".to_string()),
        is_dark: RwLock::new(init_theme.is_dark),
        mica_active: AtomicBool::new(false),
        last_tray_open_ms: AtomicU64::new(0),
        instance_guard: Mutex::new(Some(single_guard)),
    };

    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_shell::init())
        .manage(state)
        .setup(move |app| {
            let theme = system::get_windows_theme();

            #[cfg(windows)]
            if let Some(window) = app.get_webview_window("main") {
                let mica_ok = if theme.supports_mica {
                    window_vibrancy::apply_mica(&window, Some(theme.is_dark)).is_ok()
                } else {
                    false
                };
                if let Some(st) = app.try_state::<AppState>() {
                    st.mica_active.store(mica_ok, Ordering::Relaxed);
                }
                if let Ok(icon) = tauri::image::Image::from_bytes(include_bytes!("../icons/icon.png")) {
                    let _ = window.set_icon(icon);
                }
            }

            // Pre-create hidden Windows 11 Fluent 2 Acrylic System Tray Flyout window
            if let Ok(tray_win) = WebviewWindowBuilder::new(
                app,
                "tray-menu",
                WebviewUrl::App("index.html?mode=tray".into()),
            )
            .title("OmniForge 托盘菜单")
            .inner_size(244.0, 412.0)
            .decorations(false)
            .transparent(true)
            .resizable(false)
            .skip_taskbar(true)
            .always_on_top(true)
            .visible(false)
            .shadow(true)
            .build()
            {
                #[cfg(windows)]
                if let Ok(hwnd) = tray_win.hwnd() {
                    system::apply_win11_flyout_backdrop(hwnd.0 as isize, theme.is_dark);
                }
            }

            // Build Windows System Tray WITHOUT legacy Win32 HMENU so right-click opens our Fluent 2 Flyout
            let mut tray_builder = TrayIconBuilder::with_id("omniforge-tray")
                .tooltip("OmniForge")
                .on_tray_icon_event(|tray, event| match event {
                    TrayIconEvent::Click {
                        button: MouseButton::Right,
                        button_state: MouseButtonState::Up,
                        ..
                    } => {
                        open_fluent_tray_menu(tray.app_handle());
                    }
                    TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    }
                    | TrayIconEvent::DoubleClick {
                        button: MouseButton::Left,
                        ..
                    } => {
                        if let Some(w) = tray.app_handle().get_webview_window("tray-menu") {
                            let _ = w.hide();
                        }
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

            // Zero-CPU loopback wake listener so launching a second instance wakes this main window
            let wake_handle = app.handle().clone();
            system::start_wake_listener(move || {
                if let Some(w) = wake_handle.get_webview_window("tray-menu") {
                    let _ = w.hide();
                }
                if let Some(win) = wake_handle.get_webview_window("main") {
                    let _ = win.unminimize();
                    let _ = win.show();
                    #[cfg(windows)]
                    if let Ok(hwnd) = win.hwnd() {
                        system::force_foreground_window(hwnd.0 as isize);
                    }
                    let _ = win.set_focus();
                }
            });

            Ok(())
        })
        .on_window_event(|window, event| {
            if window.label() == "tray-menu" {
                match event {
                    WindowEvent::Focused(false) => {
                        let recently_opened = window
                            .try_state::<AppState>()
                            .map(|s| {
                                let opened = s.last_tray_open_ms.load(Ordering::SeqCst);
                                now_epoch_ms().saturating_sub(opened) < 240
                            })
                            .unwrap_or(false);
                        if !recently_opened {
                            let _ = window.hide();
                        }
                    }
                    WindowEvent::CloseRequested { api, .. } => {
                        api.prevent_close();
                        let _ = window.hide();
                    }
                    _ => {}
                }
                return;
            }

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
            set_active_tab,
            relaunch_as_admin,
            open_in_explorer,
            open_file_default,
            show_file_properties,
            delete_indexed_file,
            read_clipboard_url,
            tray_get_state,
            tray_hide_menu,
            tray_navigate,
            tray_quick_clean_memory,
            tray_quit_app,
            get_cleanup_rules,
            scan_cleanup_rules,
            execute_cleanup,
            get_disk_health,
            get_memory_snapshot,
            get_memory_history,
            clear_memory_history,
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
        assert!(!disks.is_empty());
        let mem = mem_reduct::get_memory_snapshot();
        assert!(mem.phys_total_bytes > 0);
    }

    #[test]
    fn test_single_instance_mutex_blocks_duplicate_and_releases() {
        let name = format!("Local\\OmniForge_UnitTest_Mutex_{}", std::process::id());
        let g1 = system::acquire_named_mutex(&name, false, false);
        assert!(g1.is_some(), "first mutex acquisition should succeed");
        let g2 = system::acquire_named_mutex(&name, false, false);
        assert!(g2.is_none(), "second mutex acquisition while first is held must be blocked");
        drop(g1);
        let g3 = system::acquire_named_mutex(&name, false, false);
        assert!(g3.is_some(), "mutex acquisition after drop must succeed");
    }

    #[test]
    fn test_fast_search_and_memory_clean_latency() {
        let idx = FileIndexer::new();
        // First search triggers one-time v3->v4 migration if needed; second measures hot/warm search
        let empty_req = SearchRequest {
            query: String::new(),
            sort_by: "name".into(),
            sort_desc: false,
            case_sensitive: false,
            use_regex: false,
            limit: 250,
            offset: 0,
        };
        let r0 = idx.search(None, &empty_req);
        // Unload and measure real cold load of raw binary v4 + O(1) empty query
        idx.unload();
        let t_cold = std::time::Instant::now();
        let r_cold = idx.search(None, &empty_req);
        let cold_ms = t_cold.elapsed().as_secs_f64() * 1000.0;

        let t_hot = std::time::Instant::now();
        let r_hot = idx.search(None, &empty_req);
        let hot_ms = t_hot.elapsed().as_secs_f64() * 1000.0;

        let t_kw = std::time::Instant::now();
        let r_kw = idx.search(
            None,
            &SearchRequest {
                query: "omniforge".into(),
                sort_by: "name".into(),
                sort_desc: false,
                case_sensitive: false,
                use_regex: false,
                limit: 250,
                offset: 0,
            },
        );
        let kw_ms = t_kw.elapsed().as_secs_f64() * 1000.0;

        let t_sz = std::time::Instant::now();
        let _r_sz = idx.search(
            None,
            &SearchRequest {
                query: String::new(),
                sort_by: "size".into(),
                sort_desc: true,
                case_sensitive: false,
                use_regex: false,
                limit: 250,
                offset: 0,
            },
        );
        let sz_ms = t_sz.elapsed().as_secs_f64() * 1000.0;

        let t_mem = std::time::Instant::now();
        let mem_res = mem_reduct::clean_memory(&MemoryCleanOptions {
            working_sets: true,
            system_file_cache: true,
            standby_list: true,
            standby_list_low: false,
            modified_page_list: false,
            combine_memory_lists: false,
        });
        let mem_ms = t_mem.elapsed().as_secs_f64() * 1000.0;

        println!(
            "BENCH ({} entries) -> v4_cold_load+search={:.1}ms | hot_empty={:.2}ms | kw_search={:.1}ms ({} hits) | size_topK={:.1}ms | fast_mem_clean={:.1}ms (steps={:?})",
            r0.indexed_total,
            cold_ms,
            hot_ms,
            kw_ms,
            r_kw.total_matches,
            sz_ms,
            mem_ms,
            mem_res.executed_steps
        );
        assert_eq!(r_cold.indexed_total, r_hot.indexed_total);
    }

    #[test]
    fn test_list_installed_apps() {
        let apps = uninstaller::list_installed_apps();
        assert!(!apps.is_empty());
        let sample_reqs: Vec<AppIconRequest> = apps
            .iter()
            .filter(|a| a.category == "app")
            .take(15)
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
        assert!(!icons.is_empty());
    }
}
