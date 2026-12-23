pub mod cleaner;
pub mod dashboard;
pub mod disk_health;
pub mod downloader;
pub mod icons;
pub mod memory;
pub mod search;
pub mod theme;
pub mod titlebar;
pub mod tray;
pub mod uninstaller;
pub mod widgets;

use crate::core::cleaner::{builtin_rules, execute_cleanup, scan_rules, CleanExecutionReport, RuleScanResult};
use crate::core::disk_health::{scan_physical_disks, PhysicalDiskHealth};
use crate::core::downloader::{export_browser_bridge_manifest, DownloadManager, NewDownloadRequest, ProbeResult};
use crate::core::indexer::{FileIndexer, IndexStatus, SearchResponse};
use crate::core::mem_reduct::{
    clean_memory, clear_memory_history, get_memory_history, get_memory_snapshot,
    list_top_memory_processes, trim_single_process, MemoryCleanOptions, MemoryCleanResult,
    MemoryHistoryStore, MemorySnapshot, ProcessMemoryItem,
};
use crate::core::system::{
    apply_win11_mica, format_bytes, get_windows_theme, is_elevated,
    launch_self_elevated_with_arg, list_drives, read_clipboard_url,
    trim_current_process_working_set, DriveInfo,
};
use crate::core::uninstaller::{
    clean_leftovers, get_app_icons_rgba, is_uninstall_entry_present, jump_to_registry_key,
    list_installed_apps, list_store_apps, remove_uninstall_entry, run_app_uninstall,
    scan_app_leftovers, terminate_processes, AppIconRequest, InstalledApp, LeftoverCleanReport,
    LeftoverScanResult, RawRgbaIcon,
};
use crate::ui::cleaner::{render_cleaner, CleanerAction, CleanerViewState};
use crate::ui::dashboard::render_dashboard;
use crate::ui::disk_health::{render_disk_health, DiskHealthAction, DiskHealthViewState};
use crate::ui::downloader::{render_downloader, DownloaderAction, DownloaderViewState};
use crate::ui::icons::{icon_motion_transform, paint_icon, paint_icon_transformed, IconKind, IconMotion};
use crate::ui::memory::{render_memory, MemoryAction, MemoryViewState};
use crate::ui::search::{render_search, SearchAction, SearchViewState};
use crate::ui::theme::{apply_egui_visuals, ease_winui, install_windows_fonts, FluentPalette};
use crate::ui::titlebar::{render_titlebar, TitleBarAction};
use crate::ui::tray::{
    paint_tray_flyout_contents, show_tray_flyout_viewport, TrayFlyoutAction, TrayFlyoutState,
    FLYOUT_HEIGHT, FLYOUT_WIDTH,
};
use crate::ui::uninstaller::{render_uninstaller, UninstallerAction, UninstallerViewState};

use egui::{
    pos2, vec2, Align, Align2, Color32, ColorImage, CornerRadius, FontId, Frame, Id, Margin, Pos2,
    Rect, Sense, Stroke, TextureHandle, TextureOptions, ViewportCommand,
};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use tray_icon::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NavTab {
    Dashboard,
    Cleaner,
    Uninstaller,
    DiskHealth,
    Memory,
    Downloader,
    Search,
}

impl NavTab {
    pub fn all() -> &'static [NavTab] {
        &[
            NavTab::Dashboard,
            NavTab::Cleaner,
            NavTab::Uninstaller,
            NavTab::DiskHealth,
            NavTab::Memory,
            NavTab::Downloader,
            NavTab::Search,
        ]
    }

    pub fn index(self) -> usize {
        match self {
            NavTab::Dashboard => 0,
            NavTab::Cleaner => 1,
            NavTab::Uninstaller => 2,
            NavTab::DiskHealth => 3,
            NavTab::Memory => 4,
            NavTab::Downloader => 5,
            NavTab::Search => 6,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            NavTab::Dashboard => "概览",
            NavTab::Cleaner => "空间清理",
            NavTab::Uninstaller => "应用卸载",
            NavTab::DiskHealth => "磁盘健康",
            NavTab::Memory => "内存优化",
            NavTab::Downloader => "高速下载",
            NavTab::Search => "文件搜索",
        }
    }

    pub fn icon(self) -> (IconKind, IconMotion) {
        match self {
            NavTab::Dashboard => (IconKind::Dashboard, IconMotion::Pop),
            NavTab::Cleaner => (IconKind::Trash, IconMotion::Swing),
            NavTab::Uninstaller => (IconKind::Package, IconMotion::Pop),
            NavTab::DiskHealth => (IconKind::Activity, IconMotion::Pop),
            NavTab::Memory => (IconKind::Memory, IconMotion::Pop),
            NavTab::Downloader => (IconKind::Download, IconMotion::NudgeDown),
            NavTab::Search => (IconKind::Search, IconMotion::Pop),
        }
    }

    pub fn shortcut_hint(self) -> &'static str {
        match self {
            NavTab::Dashboard => "Alt+1",
            NavTab::Cleaner => "Alt+2",
            NavTab::Uninstaller => "Alt+3",
            NavTab::DiskHealth => "Alt+4",
            NavTab::Memory => "Alt+5",
            NavTab::Downloader => "Alt+6",
            NavTab::Search => "Alt+7",
        }
    }
}

enum BgMsg {
    TrayLeftClick,
    TrayRightClick,
    CleanerScanDone(Vec<RuleScanResult>),
    CleanerCleanDone(CleanExecutionReport),
    DisksLoaded(Vec<PhysicalDiskHealth>),
    MemoryLoaded {
        snap: MemorySnapshot,
        procs: Vec<ProcessMemoryItem>,
        history: MemoryHistoryStore,
    },
    MemoryCleaned {
        result: MemoryCleanResult,
        snap: MemorySnapshot,
        procs: Vec<ProcessMemoryItem>,
        history: MemoryHistoryStore,
        from_tray: bool,
    },
    AppsLoaded(Vec<InstalledApp>),
    StoreAppsLoaded(Result<Vec<InstalledApp>, String>),
    IconsLoaded(HashMap<String, RawRgbaIcon>),
    UninstallLaunched {
        app: InstalledApp,
        res: Result<crate::core::uninstaller::UninstallExecResult, String>,
    },
    WatchEntryGone(InstalledApp),
    LeftoversScanned(LeftoverScanResult),
    LeftoversCleaned(LeftoverCleanReport),
    DownloadProbed(Result<ProbeResult, String>),
    SearchDone {
        resp: SearchResponse,
        status: IndexStatus,
    },
    IndexRebuilt(IndexStatus),
    Toast(String),
}

struct ToastItem {
    text: String,
    created_at: f64,
}

/// Optional automated documentation screenshot runner (`--capture-docs <dir>`).
struct CaptureSession {
    out_dir: PathBuf,
    step: usize,
    step_started_at: f64,
    shot_requested: bool,
    show_inline_tray: bool,
    tray_crop_rect: Option<Rect>,
}

const CAPTURE_PLAN: &[(&str, NavTab, bool)] = &[
    ("preview.png", NavTab::Dashboard, false),
    ("cleaner.png", NavTab::Cleaner, false),
    ("uninstaller.png", NavTab::Uninstaller, false),
    ("disk_health.png", NavTab::DiskHealth, false),
    ("memory.png", NavTab::Memory, false),
    ("downloader.png", NavTab::Downloader, false),
    ("search.png", NavTab::Search, false),
    ("tray_menu.png", NavTab::Dashboard, true),
];

pub struct OmniForgeApp {
    rt: tokio::runtime::Handle,
    tx: Sender<BgMsg>,
    rx: Receiver<BgMsg>,
    downloader: Arc<DownloadManager>,
    indexer: Arc<FileIndexer>,

    main_hwnd: Option<isize>,
    is_dark: bool,
    accent_hex: String,
    accent_light_hex: String,
    palette: FluentPalette,
    is_elevated: bool,
    drives: Vec<DriveInfo>,

    app_icon_tex: Option<TextureHandle>,
    _tray_icon: Option<TrayIcon>,
    tray_flyout: TrayFlyoutState,
    allow_exit: bool,
    hidden_in_tray: bool,

    active_tab: NavTab,
    tab_entered_at: f64,
    nav_indicator_y: f32,

    cleaner: CleanerViewState,
    uninstaller: UninstallerViewState,
    disk_health: DiskHealthViewState,
    memory: MemoryViewState,
    dl_view: DownloaderViewState,
    search: SearchViewState,

    toasts: Vec<ToastItem>,
    startup_trimmed: bool,
    capture: Option<CaptureSession>,
}

impl OmniForgeApp {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        rt: tokio::runtime::Handle,
        capture_dir: Option<PathBuf>,
    ) -> Self {
        install_windows_fonts(&cc.egui_ctx);

        let win_theme = get_windows_theme();
        let is_dark = win_theme.is_dark;
        let palette = FluentPalette::from_theme(is_dark, &win_theme.accent_hex, &win_theme.accent_light_hex);
        apply_egui_visuals(&cc.egui_ctx, &palette);

        let main_hwnd = extract_hwnd(cc);
        if let Some(hwnd) = main_hwnd {
            apply_win11_mica(hwnd, is_dark);
        }

        let (tx, rx) = mpsc::channel::<BgMsg>();

        // Load embedded app icon into GPU texture + system tray icon
        let app_icon_tex = load_embedded_icon_texture(&cc.egui_ctx);
        let tray_icon = if capture_dir.is_none() {
            setup_system_tray(&cc.egui_ctx, tx.clone())
        } else {
            None
        };

        // Initialize pure-Rust core engines
        let downloader = Arc::new(DownloadManager::new());
        downloader.set_runtime_handle(rt.clone());
        let ctx_dl = cc.egui_ctx.clone();
        downloader.set_on_update_hook(Arc::new(move || {
            ctx_dl.request_repaint();
        }));

        let indexer = Arc::new(FileIndexer::new());
        let idx_status = indexer.get_status();

        let idx_hook = indexer.clone();
        downloader.set_on_complete_hook(Arc::new(move |path| {
            idx_hook.upsert_path(path);
        }));

        let mut search = SearchViewState::default();
        search.status = idx_status;

        let mut memory = MemoryViewState::default();
        memory.history = get_memory_history();

        let capture = capture_dir.map(|out_dir| {
            let _ = std::fs::create_dir_all(&out_dir);
            CaptureSession {
                out_dir,
                step: 0,
                step_started_at: 0.0,
                shot_requested: false,
                show_inline_tray: false,
                tray_crop_rect: None,
            }
        });

        Self {
            rt,
            tx,
            rx,
            downloader,
            indexer,
            main_hwnd,
            is_dark,
            accent_hex: win_theme.accent_hex,
            accent_light_hex: win_theme.accent_light_hex,
            palette,
            is_elevated: is_elevated(),
            drives: list_drives(),
            app_icon_tex,
            _tray_icon: tray_icon,
            tray_flyout: TrayFlyoutState::default(),
            allow_exit: false,
            hidden_in_tray: false,
            active_tab: NavTab::Dashboard,
            tab_entered_at: 0.0,
            nav_indicator_y: 0.0,
            cleaner: CleanerViewState::default(),
            uninstaller: UninstallerViewState::default(),
            disk_health: DiskHealthViewState::default(),
            memory,
            dl_view: DownloaderViewState::default(),
            search,
            toasts: Vec::new(),
            startup_trimmed: false,
            capture,
        }
    }

    fn push_toast(&mut self, ctx: &egui::Context, text: impl Into<String>) {
        let now = ctx.input(|i| i.time);
        self.toasts.push(ToastItem {
            text: text.into(),
            created_at: now,
        });
        if self.toasts.len() > 4 {
            self.toasts.remove(0);
        }
        ctx.request_repaint();
    }

    fn toggle_theme(&mut self, ctx: &egui::Context) {
        self.is_dark = !self.is_dark;
        self.palette = FluentPalette::from_theme(self.is_dark, &self.accent_hex, &self.accent_light_hex);
        apply_egui_visuals(ctx, &self.palette);
        if let Some(hwnd) = self.main_hwnd {
            apply_win11_mica(hwnd, self.is_dark);
        }
        self.tray_flyout.dwm_applied_dark = None;
    }

    fn navigate_to(&mut self, ctx: &egui::Context, target: NavTab) {
        if self.active_tab == NavTab::Search && target != NavTab::Search {
            // Preserve low idle RAM: unload compact arena from RAM & trim working set when leaving File Search
            self.indexer.unload();
            trim_current_process_working_set();
        }
        self.active_tab = target;
        self.tab_entered_at = ctx.input(|i| i.time);

        match target {
            NavTab::DiskHealth if !self.disk_health.loaded_once && !self.disk_health.loading => {
                self.spawn_load_disks(ctx);
            }
            NavTab::Memory if !self.memory.loaded_once && !self.memory.loading => {
                self.spawn_load_memory(ctx);
            }
            NavTab::Uninstaller if !self.uninstaller.loaded_once && !self.uninstaller.loading => {
                self.spawn_load_apps(ctx);
            }
            NavTab::Search => {
                self.search.dirty = true;
                self.search.focus_input_once = true;
            }
            _ => {}
        }
        ctx.request_repaint();
    }

    fn show_from_tray(&mut self, ctx: &egui::Context) {
        self.hidden_in_tray = false;
        ctx.send_viewport_cmd(ViewportCommand::Visible(true));
        ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd(ViewportCommand::Focus);
        ctx.request_repaint();
    }

    fn hide_to_tray(&mut self, ctx: &egui::Context) {
        self.hidden_in_tray = true;
        self.tray_flyout.close();
        self.indexer.unload();
        trim_current_process_working_set();
        ctx.send_viewport_cmd(ViewportCommand::Visible(false));
    }

    fn trigger_enable_admin(&mut self, ctx: &egui::Context) {
        // Silently installs Skip-UAC scheduled task on first elevation so future launches stay elevated
        match launch_self_elevated_with_arg(Some("--install-skip-uac")) {
            Ok(_) => {
                self.allow_exit = true;
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }
            Err(e) => {
                self.push_toast(ctx, e);
            }
        }
    }

    // ---- Background worker dispatchers ----

    fn spawn_cleaner_scan(&mut self, ctx: &egui::Context) {
        self.cleaner.scanning = true;
        let tx = self.tx.clone();
        let c = ctx.clone();
        std::thread::spawn(move || {
            let rules = builtin_rules();
            let results = scan_rules(&rules);
            let _ = tx.send(BgMsg::CleanerScanDone(results));
            c.request_repaint();
        });
    }

    fn spawn_cleaner_clean(&mut self, ctx: &egui::Context, ids: Vec<String>) {
        self.cleaner.cleaning = true;
        let tx = self.tx.clone();
        let c = ctx.clone();
        std::thread::spawn(move || {
            let rules = builtin_rules();
            let report = execute_cleanup(&rules, &ids);
            let _ = tx.send(BgMsg::CleanerCleanDone(report));
            c.request_repaint();
        });
    }

    fn spawn_load_disks(&mut self, ctx: &egui::Context) {
        self.disk_health.loading = true;
        let tx = self.tx.clone();
        let c = ctx.clone();
        std::thread::spawn(move || {
            let disks = scan_physical_disks();
            let _ = tx.send(BgMsg::DisksLoaded(disks));
            c.request_repaint();
        });
    }

    fn spawn_load_memory(&mut self, ctx: &egui::Context) {
        self.memory.loading = true;
        let tx = self.tx.clone();
        let c = ctx.clone();
        std::thread::spawn(move || {
            let snap = get_memory_snapshot();
            let procs = list_top_memory_processes(8);
            let history = get_memory_history();
            let _ = tx.send(BgMsg::MemoryLoaded { snap, procs, history });
            c.request_repaint();
        });
    }

    fn spawn_clean_memory(&mut self, ctx: &egui::Context, opts: MemoryCleanOptions, from_tray: bool) {
        self.memory.cleaning = true;
        let tx = self.tx.clone();
        let c = ctx.clone();
        std::thread::spawn(move || {
            let result = clean_memory(&opts);
            let snap = get_memory_snapshot();
            let procs = list_top_memory_processes(8);
            let history = get_memory_history();
            let _ = tx.send(BgMsg::MemoryCleaned {
                result,
                snap,
                procs,
                history,
                from_tray,
            });
            c.request_repaint();
        });
    }

    fn spawn_trim_process(&mut self, ctx: &egui::Context, pid: u32, name: String) {
        let tx = self.tx.clone();
        let c = ctx.clone();
        std::thread::spawn(move || {
            match trim_single_process(pid, Some(&name)) {
                Ok(freed) => {
                    let _ = tx.send(BgMsg::Toast(format!(
                        "已释放 {} 工作集 {}",
                        name,
                        format_bytes(freed)
                    )));
                }
                Err(e) => {
                    let _ = tx.send(BgMsg::Toast(e));
                }
            }
            let snap = get_memory_snapshot();
            let procs = list_top_memory_processes(8);
            let history = get_memory_history();
            let _ = tx.send(BgMsg::MemoryLoaded { snap, procs, history });
            c.request_repaint();
        });
    }

    fn spawn_load_apps(&mut self, ctx: &egui::Context) {
        self.uninstaller.loading = true;
        let tx = self.tx.clone();
        let c = ctx.clone();
        std::thread::spawn(move || {
            let apps = list_installed_apps();
            let _ = tx.send(BgMsg::AppsLoaded(apps));
            c.request_repaint();
        });
    }

    fn spawn_load_store_apps(&mut self, ctx: &egui::Context) {
        self.uninstaller.store_loading = true;
        let tx = self.tx.clone();
        let c = ctx.clone();
        std::thread::spawn(move || {
            let res = list_store_apps();
            let _ = tx.send(BgMsg::StoreAppsLoaded(res));
            c.request_repaint();
        });
    }

    fn spawn_load_app_icons(&mut self, ctx: &egui::Context, apps: Vec<InstalledApp>) {
        let reqs: Vec<AppIconRequest> = apps
            .into_iter()
            .map(|a| AppIconRequest {
                id: a.id,
                name: a.name,
                icon_source: a.icon_source,
                install_location: a.install_location,
                uninstall_string: a.uninstall_string,
                is_store_app: a.is_store_app,
            })
            .collect();
        let tx = self.tx.clone();
        let c = ctx.clone();
        std::thread::spawn(move || {
            let icons = get_app_icons_rgba(&reqs);
            if !icons.is_empty() {
                let _ = tx.send(BgMsg::IconsLoaded(icons));
                c.request_repaint();
            }
        });
    }

    fn spawn_uninstall_app(&mut self, ctx: &egui::Context, app: InstalledApp, quiet: bool) {
        let tx = self.tx.clone();
        let c = ctx.clone();
        std::thread::spawn(move || {
            let res = run_app_uninstall(&app, quiet);
            let _ = tx.send(BgMsg::UninstallLaunched { app, res });
            c.request_repaint();
        });
    }

    fn spawn_scan_leftovers(&mut self, ctx: &egui::Context, app: InstalledApp) {
        self.uninstaller.leftover_app = Some(app.clone());
        self.uninstaller.leftover_scanning = true;
        self.uninstaller.leftover_cleaning = false;
        self.uninstaller.leftover_result = None;
        self.uninstaller.leftover_report = None;
        self.uninstaller.leftover_opened_at = ctx.input(|i| i.time);
        let tx = self.tx.clone();
        let c = ctx.clone();
        std::thread::spawn(move || {
            let res = scan_app_leftovers(&app);
            let _ = tx.send(BgMsg::LeftoversScanned(res));
            c.request_repaint();
        });
    }

    fn spawn_clean_leftovers(
        &mut self,
        ctx: &egui::Context,
        app: InstalledApp,
        targets: Vec<crate::core::uninstaller::LeftoverCleanTarget>,
    ) {
        self.uninstaller.leftover_cleaning = true;
        let force = self.uninstaller.force_mode;
        let tx = self.tx.clone();
        let c = ctx.clone();
        std::thread::spawn(move || {
            let rep = clean_leftovers(&targets);
            if force && !app.registry_key.is_empty() {
                let _ = remove_uninstall_entry(&app.registry_key);
            }
            let _ = tx.send(BgMsg::LeftoversCleaned(rep));
            let apps = list_installed_apps();
            let _ = tx.send(BgMsg::AppsLoaded(apps));
            c.request_repaint();
        });
    }

    fn spawn_search(&mut self, ctx: &egui::Context, req: crate::core::indexer::SearchRequest) {
        let idx = self.indexer.clone();
        let tx = self.tx.clone();
        let c = ctx.clone();
        std::thread::spawn(move || {
            let resp = idx.search(None, &req);
            let status = idx.get_status();
            let _ = tx.send(BgMsg::SearchDone { resp, status });
            c.request_repaint();
        });
    }

    fn spawn_rebuild_index(&mut self, ctx: &egui::Context, roots: Vec<String>) {
        self.search.status.indexing = true;
        let idx = self.indexer.clone();
        let tx = self.tx.clone();
        let c = ctx.clone();
        let cb: crate::core::indexer::RepaintCallback = Arc::new(move || {
            c.request_repaint();
        });
        let c2 = ctx.clone();
        std::thread::spawn(move || {
            if let Err(e) = idx.rebuild_index(Some(cb), roots) {
                let _ = tx.send(BgMsg::Toast(format!("重建索引失败: {}", e)));
            }
            let status = idx.get_status();
            let _ = tx.send(BgMsg::IndexRebuilt(status));
            c2.request_repaint();
        });
    }

    fn drain_messages(&mut self, ctx: &egui::Context) {
        while let Ok(msg) = self.rx.try_recv() {
            match msg {
                BgMsg::TrayLeftClick => {
                    self.tray_flyout.close();
                    self.show_from_tray(ctx);
                }
                BgMsg::TrayRightClick => {
                    self.tray_flyout.open_at_cursor(ctx);
                }
                BgMsg::CleanerScanDone(results) => {
                    self.cleaner.apply_scan_results(results);
                }
                BgMsg::CleanerCleanDone(report) => {
                    let msg = format!(
                        "清理完成：释放 {}（删除 {} 项）",
                        format_bytes(report.total_freed_bytes),
                        report.total_deleted_files
                    );
                    self.cleaner.apply_clean_report(report);
                    self.push_toast(ctx, msg);
                }
                BgMsg::DisksLoaded(disks) => {
                    self.disk_health.apply_disks(disks);
                }
                BgMsg::MemoryLoaded { snap, procs, history } => {
                    self.memory.snapshot = Some(snap);
                    self.memory.processes = procs;
                    self.memory.history = history;
                    self.memory.loading = false;
                    self.memory.loaded_once = true;
                }
                BgMsg::MemoryCleaned {
                    result,
                    snap,
                    procs,
                    history,
                    from_tray,
                } => {
                    self.memory.cleaning = false;
                    self.memory.snapshot = Some(snap);
                    self.memory.processes = procs;
                    self.memory.history = history;
                    let freed = result.freed_bytes.max(0) as u64;
                    let prefix = if from_tray { "快速清理内存完成" } else { "内存清理完成" };
                    self.push_toast(
                        ctx,
                        format!(
                            "{}：释放 {}（{:.0}% -> {:.0}%）",
                            prefix,
                            format_bytes(freed),
                            result.before_percent,
                            result.after_percent
                        ),
                    );
                }
                BgMsg::AppsLoaded(apps) => {
                    self.uninstaller.apps = apps;
                    self.uninstaller.loading = false;
                    self.uninstaller.loaded_once = true;
                }
                BgMsg::StoreAppsLoaded(res) => {
                    self.uninstaller.store_loading = false;
                    match res {
                        Ok(list) => {
                            self.uninstaller.store_apps = list;
                            self.uninstaller.store_loaded = true;
                        }
                        Err(e) => self.push_toast(ctx, format!("加载商店应用失败: {}", e)),
                    }
                }
                BgMsg::IconsLoaded(icons) => {
                    self.uninstaller.upload_rgba_icons(ctx, icons);
                }
                BgMsg::UninstallLaunched { app, res } => match res {
                    Ok(exec) if exec.launched => {
                        if app.is_store_app {
                            self.push_toast(ctx, format!("{} 已卸载", app.name));
                            self.spawn_load_store_apps(ctx);
                        } else if !app.registry_key.is_empty() {
                            self.uninstaller.watched_uninstall = Some(app);
                            self.uninstaller.last_watch_poll_at = ctx.input(|i| i.time);
                        } else {
                            self.push_toast(ctx, exec.message);
                        }
                    }
                    Ok(exec) => {
                        self.push_toast(ctx, exec.message);
                    }
                    Err(e) => {
                        self.push_toast(ctx, e);
                    }
                },
                BgMsg::WatchEntryGone(app) => {
                    self.uninstaller.watched_uninstall = None;
                    self.uninstaller.completion_prompt_app = Some(app);
                    self.uninstaller.completion_prompt_opened_at = ctx.input(|i| i.time);
                    self.spawn_load_apps(ctx);
                }
                BgMsg::LeftoversScanned(res) => {
                    self.uninstaller.apply_leftover_scan(res);
                }
                BgMsg::LeftoversCleaned(rep) => {
                    self.uninstaller.leftover_cleaning = false;
                    self.uninstaller.leftover_report = Some(rep);
                }
                BgMsg::DownloadProbed(res) => {
                    self.dl_view.apply_probe(res);
                }
                BgMsg::SearchDone { resp, status } => {
                    self.search.response = Some(resp);
                    self.search.status = status;
                }
                BgMsg::IndexRebuilt(status) => {
                    let msg = format!(
                        "索引建立完成：{} 项（{:.2}s）",
                        status.indexed_files + status.indexed_dirs,
                        status.last_build_ms as f64 / 1000.0
                    );
                    self.search.status = status;
                    self.search.dirty = true;
                    self.push_toast(ctx, msg);
                }
                BgMsg::Toast(t) => {
                    self.push_toast(ctx, t);
                }
            }
        }
    }

    fn handle_periodic_opt_in_tasks(&mut self, ctx: &egui::Context) {
        let now = ctx.input(|i| i.time);

        // 1. Uninstall completion watcher (ONLY active when user just launched an uninstaller)
        if let Some(watched) = self.uninstaller.watched_uninstall.clone() {
            if now - self.uninstaller.last_watch_poll_at >= 0.9 {
                self.uninstaller.last_watch_poll_at = now;
                let tx = self.tx.clone();
                let c = ctx.clone();
                std::thread::spawn(move || {
                    if !is_uninstall_entry_present(&watched.registry_key) {
                        let _ = tx.send(BgMsg::WatchEntryGone(watched));
                        c.request_repaint();
                    }
                });
            }
            ctx.request_repaint_after(std::time::Duration::from_millis(900));
        }

        // 2. Opt-in Memory auto-threshold / auto-interval (ZERO polling when disabled!)
        if self.memory.auto_threshold_enabled && !self.memory.cleaning {
            if now - self.memory.last_auto_check_at >= 5.0 {
                self.memory.last_auto_check_at = now;
                let snap = get_memory_snapshot();
                if snap.phys_percent >= self.memory.auto_threshold_pct as f64 {
                    self.spawn_clean_memory(ctx, self.memory.options.clone(), false);
                }
            }
            ctx.request_repaint_after(std::time::Duration::from_secs(5));
        }
        if self.memory.auto_interval_enabled && !self.memory.cleaning {
            let interval_s = (self.memory.auto_interval_mins as f64) * 60.0;
            if self.memory.last_interval_clean_at == 0.0 {
                self.memory.last_interval_clean_at = now;
            } else if now - self.memory.last_interval_clean_at >= interval_s {
                self.memory.last_interval_clean_at = now;
                self.spawn_clean_memory(ctx, self.memory.options.clone(), false);
            }
            ctx.request_repaint_after(std::time::Duration::from_secs(15));
        }

        // 3. Opt-in Downloader clipboard URL watcher
        if self.dl_view.clipboard_watch {
            if now - self.dl_view.last_clip_check_at >= 1.2 {
                self.dl_view.last_clip_check_at = now;
                if let Some(url) = read_clipboard_url() {
                    if url != self.dl_view.last_clipboard_url {
                        self.dl_view.last_clipboard_url = url.clone();
                        self.dl_view.open_new_modal(ctx, Some(url));
                    }
                }
            }
            ctx.request_repaint_after(std::time::Duration::from_millis(1200));
        }
    }

    fn handle_global_shortcuts(&mut self, ctx: &egui::Context) {
        if ctx.wants_keyboard_input() {
            return;
        }
        ctx.input(|i| {
            if i.modifiers.ctrl && i.key_pressed(egui::Key::K) {
                self.navigate_to(ctx, NavTab::Search);
            } else if i.modifiers.alt {
                let target = if i.key_pressed(egui::Key::Num1) {
                    Some(NavTab::Dashboard)
                } else if i.key_pressed(egui::Key::Num2) {
                    Some(NavTab::Cleaner)
                } else if i.key_pressed(egui::Key::Num3) {
                    Some(NavTab::Uninstaller)
                } else if i.key_pressed(egui::Key::Num4) {
                    Some(NavTab::DiskHealth)
                } else if i.key_pressed(egui::Key::Num5) {
                    Some(NavTab::Memory)
                } else if i.key_pressed(egui::Key::Num6) {
                    Some(NavTab::Downloader)
                } else if i.key_pressed(egui::Key::Num7) {
                    Some(NavTab::Search)
                } else {
                    None
                };
                if let Some(t) = target {
                    self.navigate_to(ctx, t);
                }
            }
        });
    }

    fn tick_capture_session(&mut self, ctx: &egui::Context) {
        let Some(_) = self.capture else {
            return;
        };
        let now = ctx.input(|i| i.time);

        // Save incoming screenshot event if ready
        let mut captured_img: Option<Arc<ColorImage>> = None;
        ctx.input(|i| {
            for ev in &i.events {
                if let egui::Event::Screenshot { image, .. } = ev {
                    captured_img = Some(image.clone());
                }
            }
        });

        if let Some(img) = captured_img {
            if let Some(cap) = self.capture.as_mut() {
                if let Some((filename, _, is_tray)) = CAPTURE_PLAN.get(cap.step) {
                    let out_path = cap.out_dir.join(filename);
                    let ppp = ctx.pixels_per_point().max(1.0);
                    let crop = if *is_tray {
                        cap.tray_crop_rect.map(|r| {
                            let pad = 16.0;
                            let x0 = ((r.min.x - pad).max(0.0) * ppp) as usize;
                            let y0 = ((r.min.y - pad).max(0.0) * ppp) as usize;
                            let x1 = (((r.max.x + pad) * ppp) as usize).min(img.size[0]);
                            let y1 = (((r.max.y + pad) * ppp) as usize).min(img.size[1]);
                            (x0, y0, x1.saturating_sub(x0), y1.saturating_sub(y0))
                        })
                    } else {
                        None
                    };
                    save_color_image_png(&img, &out_path, crop);
                }
                cap.step += 1;
                cap.shot_requested = false;
                cap.step_started_at = 0.0;
                cap.show_inline_tray = false;
                cap.tray_crop_rect = None;
                if cap.step >= CAPTURE_PLAN.len() {
                    self.allow_exit = true;
                    ctx.send_viewport_cmd(ViewportCommand::Close);
                    return;
                }
            }
        }

        let (step, step_started_at, shot_requested) = {
            let cap = self.capture.as_ref().unwrap();
            (cap.step, cap.step_started_at, cap.shot_requested)
        };
        let Some((_, target_tab, is_tray)) = CAPTURE_PLAN.get(step).copied() else {
            return;
        };

        if step_started_at == 0.0 {
            self.navigate_to(ctx, target_tab);
            if target_tab == NavTab::Cleaner && self.cleaner.scan_results.is_empty() && !self.cleaner.scanning {
                self.spawn_cleaner_scan(ctx);
            }
            if target_tab == NavTab::Search {
                self.search.query = "omniforge".to_string();
                self.search.dirty = true;
            }
            if let Some(cap) = self.capture.as_mut() {
                cap.step_started_at = now.max(0.001);
                cap.show_inline_tray = is_tray;
            }
            ctx.request_repaint();
            return;
        }

        let elapsed = (now - step_started_at).max(0.0);
        let ready = match target_tab {
            NavTab::Dashboard => elapsed >= 0.45,
            NavTab::Cleaner => !self.cleaner.scanning && elapsed >= 0.45,
            NavTab::Uninstaller => {
                self.uninstaller.loaded_once
                    && !self.uninstaller.loading
                    && (self.uninstaller.icon_textures.len() >= 10 || elapsed >= 2.2)
                    && elapsed >= 0.65
            }
            NavTab::DiskHealth => self.disk_health.loaded_once && !self.disk_health.loading && elapsed >= 0.50,
            NavTab::Memory => self.memory.loaded_once && !self.memory.loading && elapsed >= 0.50,
            NavTab::Downloader => elapsed >= 0.45,
            NavTab::Search => (self.search.response.is_some() || elapsed >= 1.2) && elapsed >= 0.55,
        };

        if ready && !shot_requested {
            if let Some(cap) = self.capture.as_mut() {
                cap.shot_requested = true;
            }
            ctx.send_viewport_cmd(ViewportCommand::Screenshot(egui::UserData::default()));
        }
        ctx.request_repaint();
    }
}

impl eframe::App for OmniForgeApp {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        // Transparent framebuffer so Windows 11 DWM Mica shows cleanly behind the sidebar!
        [0.0, 0.0, 0.0, 0.0]
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // One-time post-startup working-set trim once GPU shader compilation finishes (~0.9s)
        // Reclaims ~77 MB of one-shot NVIDIA/GPU GLSL compiler pages immediately.
        if !self.startup_trimmed {
            if ctx.input(|i| i.time) >= 0.9 {
                self.startup_trimmed = true;
                trim_current_process_working_set();
            } else {
                ctx.request_repaint_after(std::time::Duration::from_millis(950));
            }
        }

        // Intercept OS close request (Alt+F4 / taskbar close) -> hide to tray unless explicitly exiting
        if ctx.input(|i| i.viewport().close_requested()) && !self.allow_exit {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            self.hide_to_tray(ctx);
        }

        self.drain_messages(ctx);
        self.handle_periodic_opt_in_tasks(ctx);
        self.handle_global_shortcuts(ctx);
        self.tick_capture_session(ctx);

        let pal = self.palette;

        // Render Windows 11 Fluent 2 Acrylic System Tray Right-Click Flyout viewport when open
        let fly_action = show_tray_flyout_viewport(
            ctx,
            &mut self.tray_flyout,
            &pal,
            self.app_icon_tex.as_ref(),
            self.is_elevated,
            self.active_tab,
        );
        match fly_action {
            TrayFlyoutAction::Navigate(tab) => {
                self.show_from_tray(ctx);
                self.navigate_to(ctx, tab);
            }
            TrayFlyoutAction::QuickCleanMemory => {
                self.spawn_clean_memory(ctx, self.memory.options.clone(), true);
            }
            TrayFlyoutAction::ExitApp => {
                self.allow_exit = true;
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }
            TrayFlyoutAction::Dismiss | TrayFlyoutAction::None => {}
        }

        // Skip painting main window UI while hidden in system tray (keeps CPU 0%)
        if self.hidden_in_tray {
            return;
        }

        // Outer translucent Mica surface
        egui::CentralPanel::default()
            .frame(Frame::NONE.fill(pal.mica_tint))
            .show(ctx, |ui| {
                // 1. Borderless Windows 11 TitleBar (40px)
                match render_titlebar(ui, &pal, self.app_icon_tex.as_ref(), self.is_dark) {
                    TitleBarAction::ToggleTheme => self.toggle_theme(ctx),
                    TitleBarAction::HideToTray => self.hide_to_tray(ctx),
                    TitleBarAction::None => {}
                }

                // 2. Body: Left NavigationView Sidebar (200px) + Right Layered Content Card
                let body_rect = ui.available_rect_before_wrap();
                let sidebar_w = 200.0;

                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing = vec2(0.0, 0.0);

                    // ---- Left NavigationView Sidebar ----
                    ui.allocate_ui_with_layout(
                        vec2(sidebar_w, body_rect.height()),
                        egui::Layout::top_down(Align::LEFT),
                        |ui| {
                            Frame::new()
                                .inner_margin(Margin {
                                    left: 10,
                                    right: 10,
                                    top: 6,
                                    bottom: 12,
                                })
                                .show(ui, |ui| {
                                    ui.set_min_size(vec2(sidebar_w - 20.0, body_rect.height() - 18.0));

                                    // Nav items + Argus-style smoothly gliding 3x16px accent pill
                                    let nav_origin_y = ui.cursor().top();
                                    let row_h = 36.0;
                                    let row_gap = 3.0;
                                    let target_y = nav_origin_y
                                        + self.active_tab.index() as f32 * (row_h + row_gap)
                                        + row_h * 0.5;
                                    if self.nav_indicator_y == 0.0 {
                                        self.nav_indicator_y = target_y;
                                    }
                                    let anim_y = ctx.animate_value_with_time(
                                        Id::new("nav_pill_y"),
                                        target_y,
                                        0.20,
                                    );
                                    self.nav_indicator_y = anim_y;

                                    let mut clicked_tab = None;
                                    for &tab in NavTab::all() {
                                        let active = tab == self.active_tab;
                                        let (rect, resp) = ui.allocate_exact_size(
                                            vec2(sidebar_w - 20.0, row_h),
                                            Sense::click(),
                                        );
                                        let hovered = resp.hovered();
                                        if active {
                                            ui.painter().rect_filled(
                                                rect,
                                                CornerRadius::same(5),
                                                pal.subtle_active,
                                            );
                                        } else if hovered {
                                            ui.painter().rect_filled(
                                                rect,
                                                CornerRadius::same(5),
                                                pal.subtle_hover,
                                            );
                                        }

                                        let (ik, imot) = tab.icon();
                                        let fg = if active {
                                            pal.text_primary
                                        } else if hovered {
                                            pal.text_primary
                                        } else {
                                            pal.text_secondary
                                        };
                                        let ic_col = if active { pal.accent_text } else { fg };
                                        let (sc, ang, sh) = icon_motion_transform(
                                            ctx,
                                            Id::new(("nav_ic", tab)),
                                            hovered,
                                            imot,
                                        );
                                        paint_icon_transformed(
                                            ui.painter(),
                                            pos2(rect.left() + 20.0, rect.center().y),
                                            14.5,
                                            ik,
                                            ic_col,
                                            1.55,
                                            sc,
                                            ang,
                                            sh,
                                        );
                                        ui.painter().text(
                                            pos2(rect.left() + 40.0, rect.center().y),
                                            Align2::LEFT_CENTER,
                                            tab.label(),
                                            FontId::proportional(13.0),
                                            fg,
                                        );

                                        if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                            clicked_tab = Some(tab);
                                        }
                                        ui.add_space(row_gap);
                                    }

                                    // Paint gliding vertical accent indicator pill
                                    let pill_rect = Rect::from_center_size(
                                        pos2(ui.min_rect().left() + 2.5, anim_y),
                                        vec2(3.0, 16.0),
                                    );
                                    ui.painter()
                                        .rect_filled(pill_rect, CornerRadius::same(2), pal.accent);

                                    if let Some(t) = clicked_tab {
                                        self.navigate_to(ctx, t);
                                    }

                                    // Bottom sidebar footer: Admin status or elevation trigger
                                    ui.with_layout(egui::Layout::bottom_up(Align::LEFT), |ui| {
                                        if self.is_elevated {
                                            let (r, _) = ui.allocate_exact_size(
                                                vec2(sidebar_w - 20.0, 34.0),
                                                Sense::hover(),
                                            );
                                            paint_icon(
                                                ui.painter(),
                                                pos2(r.left() + 18.0, r.center().y),
                                                14.0,
                                                IconKind::ShieldCheck,
                                                pal.success,
                                                1.6,
                                            );
                                            ui.painter().text(
                                                pos2(r.left() + 36.0, r.center().y),
                                                Align2::LEFT_CENTER,
                                                "管理员",
                                                FontId::proportional(12.5),
                                                pal.success,
                                            );
                                        } else {
                                            let (r, resp) = ui.allocate_exact_size(
                                                vec2(sidebar_w - 20.0, 34.0),
                                                Sense::click(),
                                            );
                                            if resp.hovered() {
                                                ui.painter().rect_filled(
                                                    r,
                                                    CornerRadius::same(5),
                                                    pal.subtle_hover,
                                                );
                                            }
                                            paint_icon(
                                                ui.painter(),
                                                pos2(r.left() + 18.0, r.center().y),
                                                14.0,
                                                IconKind::Shield,
                                                pal.text_secondary,
                                                1.5,
                                            );
                                            ui.painter().text(
                                                pos2(r.left() + 36.0, r.center().y),
                                                Align2::LEFT_CENTER,
                                                "开启管理员权限",
                                                FontId::proportional(12.5),
                                                pal.text_primary,
                                            );
                                            if resp
                                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                                .clicked()
                                            {
                                                self.trigger_enable_admin(ctx);
                                            }
                                        }
                                    });
                                });
                        },
                    );

                    // ---- Right Fluent 2 Layered Content Surface ----
                    let content_w = (body_rect.width() - sidebar_w).max(400.0);
                    ui.allocate_ui_with_layout(
                        vec2(content_w, body_rect.height()),
                        egui::Layout::top_down(Align::LEFT),
                        |ui| {
                            let now = ctx.input(|i| i.time);
                            let page_t = ease_winui(((now - self.tab_entered_at).max(0.0) as f32 / 0.16).min(1.0));
                            if page_t < 1.0 {
                                ctx.request_repaint();
                            }

                            Frame::new()
                                .fill(pal.layer_bg)
                                .stroke(Stroke::new(1.0, pal.layer_border))
                                .corner_radius(CornerRadius {
                                    nw: 10,
                                    ne: 0,
                                    sw: 0,
                                    se: 0,
                                })
                                .inner_margin(Margin {
                                    left: 24,
                                    right: 24,
                                    top: 18,
                                    bottom: 16,
                                })
                                .show(ui, |ui| {
                                    ui.set_min_size(vec2(content_w - 50.0, body_rect.height() - 36.0));
                                    ui.add_space((1.0 - page_t) * 5.0);

                                    match self.active_tab {
                                        NavTab::Dashboard => {
                                            if let Some(target) =
                                                render_dashboard(ui, &pal, self.tab_entered_at)
                                            {
                                                self.navigate_to(ctx, target);
                                            }
                                        }
                                        NavTab::Cleaner => {
                                            match render_cleaner(ui, &pal, &mut self.cleaner, self.is_elevated) {
                                                CleanerAction::ScanAll => self.spawn_cleaner_scan(ctx),
                                                CleanerAction::CleanSelected(ids) => {
                                                    self.spawn_cleaner_clean(ctx, ids)
                                                }
                                                CleanerAction::None => {}
                                            }
                                        }
                                        NavTab::Uninstaller => {
                                            match render_uninstaller(ui, &pal, &mut self.uninstaller) {
                                                UninstallerAction::RefreshList => {
                                                    self.spawn_load_apps(ctx);
                                                }
                                                UninstallerAction::LoadStoreApps => {
                                                    self.spawn_load_store_apps(ctx);
                                                }
                                                UninstallerAction::RequestIcons(apps) => {
                                                    self.spawn_load_app_icons(ctx, apps);
                                                }
                                                UninstallerAction::LaunchUninstall { app, quiet } => {
                                                    self.spawn_uninstall_app(ctx, app, quiet);
                                                }
                                                UninstallerAction::ForceRemove(app) => {
                                                    self.spawn_scan_leftovers(ctx, app);
                                                }
                                                UninstallerAction::ScanLeftovers(app) => {
                                                    self.spawn_scan_leftovers(ctx, app);
                                                }
                                                UninstallerAction::TerminateProcesses(pids) => {
                                                    let killed = terminate_processes(&pids);
                                                    self.push_toast(ctx, format!("已结束 {} 个占用进程", killed));
                                                    if let Some(app) = self.uninstaller.leftover_app.clone() {
                                                        self.spawn_scan_leftovers(ctx, app);
                                                    }
                                                }
                                                UninstallerAction::CleanLeftovers { app, targets } => {
                                                    self.spawn_clean_leftovers(ctx, app, targets);
                                                }
                                                UninstallerAction::JumpRegistry(key) => {
                                                    if let Err(e) = jump_to_registry_key(&key) {
                                                        self.push_toast(ctx, e);
                                                    }
                                                }
                                                UninstallerAction::RemoveRegistryEntry(key) => {
                                                    match remove_uninstall_entry(&key) {
                                                        Ok(_) => {
                                                            self.push_toast(ctx, "已移除失效注册表条目");
                                                            self.spawn_load_apps(ctx);
                                                        }
                                                        Err(e) => self.push_toast(ctx, e),
                                                    }
                                                }
                                                UninstallerAction::Toast(t) => self.push_toast(ctx, t),
                                                UninstallerAction::None => {}
                                            }
                                        }
                                        NavTab::DiskHealth => {
                                            match render_disk_health(
                                                ui,
                                                &pal,
                                                &mut self.disk_health,
                                                self.is_elevated,
                                            ) {
                                                DiskHealthAction::Refresh => self.spawn_load_disks(ctx),
                                                DiskHealthAction::EnableAdmin => {
                                                    self.trigger_enable_admin(ctx)
                                                }
                                                DiskHealthAction::Toast(t) => self.push_toast(ctx, t),
                                                DiskHealthAction::None => {}
                                            }
                                        }
                                        NavTab::Memory => {
                                            match render_memory(
                                                ui,
                                                &pal,
                                                &mut self.memory,
                                                self.is_elevated,
                                            ) {
                                                MemoryAction::Refresh => self.spawn_load_memory(ctx),
                                                MemoryAction::CleanMemory(opts) => {
                                                    self.spawn_clean_memory(ctx, opts, false);
                                                }
                                                MemoryAction::TrimProcess { pid, name } => {
                                                    self.spawn_trim_process(ctx, pid, name);
                                                }
                                                MemoryAction::ClearHistory => {
                                                    clear_memory_history();
                                                    self.memory.history = get_memory_history();
                                                    self.push_toast(ctx, "清理记录已清空");
                                                }
                                                MemoryAction::EnableAdmin => {
                                                    self.trigger_enable_admin(ctx);
                                                }
                                                MemoryAction::None => {}
                                            }
                                        }
                                        NavTab::Downloader => {
                                            let tasks = self.downloader.list_tasks();
                                            match render_downloader(ui, &pal, &mut self.dl_view, &tasks) {
                                                DownloaderAction::ProbeUrl { url, referer } => {
                                                    let mgr = self.downloader.clone();
                                                    let tx = self.tx.clone();
                                                    let c = ctx.clone();
                                                    self.rt.spawn(async move {
                                                        let res = mgr.probe_url(&url, referer).await;
                                                        let _ = tx.send(BgMsg::DownloadProbed(res));
                                                        c.request_repaint();
                                                    });
                                                }
                                                DownloaderAction::CreateSingle(req) => {
                                                    let mgr = self.downloader.clone();
                                                    let tx = self.tx.clone();
                                                    let c = ctx.clone();
                                                    self.rt.spawn(async move {
                                                        if let Err(e) = mgr.add_task(req).await {
                                                            let _ = tx.send(BgMsg::Toast(format!("创建失败: {}", e)));
                                                        }
                                                        c.request_repaint();
                                                    });
                                                }
                                                DownloaderAction::CreateBatch {
                                                    urls,
                                                    save_dir,
                                                    threads,
                                                    referer,
                                                } => {
                                                    let mgr = self.downloader.clone();
                                                    let tx = self.tx.clone();
                                                    let c = ctx.clone();
                                                    self.rt.spawn(async move {
                                                        let mut ok = 0usize;
                                                        for u in urls {
                                                            let req = NewDownloadRequest {
                                                                url: u,
                                                                filename: None,
                                                                save_dir: save_dir.clone(),
                                                                threads: Some(threads),
                                                                speed_limit_kbps: Some(0),
                                                                referer: referer.clone(),
                                                                auto_categorize: Some(true),
                                                            };
                                                            if mgr.add_task(req).await.is_ok() {
                                                                ok += 1;
                                                            }
                                                        }
                                                        let _ = tx.send(BgMsg::Toast(format!(
                                                            "已批量添加 {} 个下载任务",
                                                            ok
                                                        )));
                                                        c.request_repaint();
                                                    });
                                                }
                                                DownloaderAction::PauseTask(id) => {
                                                    let _ = self.downloader.pause_task(&id);
                                                }
                                                DownloaderAction::ResumeTask(id) => {
                                                    if let Err(e) = self.downloader.start_task(&id) {
                                                        self.push_toast(ctx, e);
                                                    }
                                                }
                                                DownloaderAction::RemoveTask { id, delete_file } => {
                                                    let _ = self.downloader.remove_task(&id, delete_file);
                                                }
                                                DownloaderAction::PauseAll => self.downloader.pause_all(),
                                                DownloaderAction::ResumeAll => self.downloader.resume_all(),
                                                DownloaderAction::ClearCompleted => {
                                                    self.downloader.clear_completed()
                                                }
                                                DownloaderAction::ComputeSha256(id) => {
                                                    let mgr = self.downloader.clone();
                                                    let tx = self.tx.clone();
                                                    let c = ctx.clone();
                                                    std::thread::spawn(move || {
                                                        match mgr.compute_task_sha256(&id) {
                                                            Ok(h) => {
                                                                let _ = tx.send(BgMsg::Toast(format!(
                                                                    "SHA-256 计算完成: {}...",
                                                                    &h[..16.min(h.len())]
                                                                )));
                                                            }
                                                            Err(e) => {
                                                                let _ = tx.send(BgMsg::Toast(e));
                                                            }
                                                        }
                                                        c.request_repaint();
                                                    });
                                                }
                                                DownloaderAction::ExportBrowserBridge => {
                                                    match export_browser_bridge_manifest() {
                                                        Ok(p) => self.push_toast(
                                                            ctx,
                                                            format!("浏览器桥接配置已导出至 {}", p),
                                                        ),
                                                        Err(e) => self.push_toast(ctx, e),
                                                    }
                                                }
                                                DownloaderAction::Toast(t) => self.push_toast(ctx, t),
                                                DownloaderAction::None => {}
                                            }
                                        }
                                        NavTab::Search => {
                                            match render_search(ui, &pal, &mut self.search, &self.drives) {
                                                SearchAction::ExecuteSearch(req) => {
                                                    self.spawn_search(ctx, req)
                                                }
                                                SearchAction::RebuildIndex(roots) => {
                                                    self.spawn_rebuild_index(ctx, roots)
                                                }
                                                SearchAction::FileDeleted(path) => {
                                                    self.indexer.remove_path(&path);
                                                    self.search.dirty = true;
                                                    self.push_toast(ctx, "文件已移入回收站");
                                                }
                                                SearchAction::Toast(t) => self.push_toast(ctx, t),
                                                SearchAction::None => {}
                                            }
                                        }
                                    }
                                });
                        },
                    );
                });
            });

        // Inline Tray Flyout Showcase during `--capture-docs` for `docs/tray_menu.png`
        let show_inline_tray = self
            .capture
            .as_ref()
            .map(|c| c.show_inline_tray)
            .unwrap_or(false);
        if show_inline_tray {
            let screen = ctx.screen_rect();
            // Clean soft backdrop so tray_menu.png shows the Win11 Fluent flyout with zero card bleed
            egui::Area::new(Id::new("capture_tray_backdrop"))
                .order(egui::Order::Foreground)
                .fixed_pos(screen.min)
                .show(ctx, |ui| {
                    ui.painter().rect_filled(
                        screen,
                        0.0,
                        Color32::from_rgba_unmultiplied(238, 240, 244, 248),
                    );
                });
            let area_pos = pos2(
                screen.center().x - FLYOUT_WIDTH * 0.5,
                screen.center().y - FLYOUT_HEIGHT * 0.5,
            );
            let resp = egui::Area::new(Id::new("capture_tray_flyout"))
                .order(egui::Order::Foreground)
                .fixed_pos(area_pos)
                .show(ctx, |ui| {
                    let _ = paint_tray_flyout_contents(
                        ui,
                        &pal,
                        self.app_icon_tex.as_ref(),
                        self.is_elevated,
                        NavTab::Memory,
                        0.0,
                    );
                });
            if let Some(cap) = self.capture.as_mut() {
                cap.tray_crop_rect = Some(resp.response.rect);
            }
        }

        // Floating Toast Stack (bottom-right)
        let now = ctx.input(|i| i.time);
        self.toasts.retain(|t| now - t.created_at < 3.6);
        if !self.toasts.is_empty() {
            ctx.request_repaint_after(std::time::Duration::from_millis(120));
            egui::Area::new(Id::new("omniforge_toasts"))
                .order(egui::Order::Foreground)
                .anchor(Align2::RIGHT_BOTTOM, vec2(-20.0, -20.0))
                .show(ctx, |ui| {
                    ui.vertical(|ui| {
                        for t in &self.toasts {
                            Frame::new()
                                .fill(pal.flyout_bg)
                                .stroke(Stroke::new(1.0, pal.card_border))
                                .corner_radius(CornerRadius::same(7))
                                .shadow(egui::epaint::Shadow {
                                    offset: [0, 6],
                                    blur: 18,
                                    spread: 0,
                                    color: Color32::from_rgba_unmultiplied(0, 0, 0, if pal.is_dark { 100 } else { 36 }),
                                })
                                .inner_margin(Margin::symmetric(14, 9))
                                .show(ui, |ui| {
                                    ui.label(
                                        egui::RichText::new(&t.text)
                                            .size(12.5)
                                            .color(pal.text_primary),
                                    );
                                });
                            ui.add_space(6.0);
                        }
                    });
                });
        }
    }
}

fn load_embedded_icon_texture(ctx: &egui::Context) -> Option<TextureHandle> {
    let bytes = include_bytes!("../../icons/128x128.png");
    let img = image::load_from_memory(bytes).ok()?.to_rgba8();
    let (w, h) = img.dimensions();
    let ci = ColorImage::from_rgba_unmultiplied([w as usize, h as usize], img.as_raw());
    Some(ctx.load_texture("omniforge_app_icon", ci, TextureOptions::LINEAR))
}

fn setup_system_tray(ctx: &egui::Context, tx: Sender<BgMsg>) -> Option<TrayIcon> {
    let bytes = include_bytes!("../../icons/32x32.png");
    let img = image::load_from_memory(bytes).ok()?.to_rgba8();
    let (w, h) = img.dimensions();
    let icon = tray_icon::Icon::from_rgba(img.into_raw(), w, h).ok()?;

    let tray = TrayIconBuilder::new()
        .with_tooltip("OmniForge")
        .with_icon(icon)
        .build()
        .ok()?;

    let ctx_wake = ctx.clone();
    TrayIconEvent::set_event_handler(Some(move |event: TrayIconEvent| match event {
        TrayIconEvent::Click {
            button: MouseButton::Right,
            button_state: MouseButtonState::Up,
            ..
        } => {
            let _ = tx.send(BgMsg::TrayRightClick);
            ctx_wake.request_repaint();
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
            let _ = tx.send(BgMsg::TrayLeftClick);
            ctx_wake.request_repaint();
        }
        _ => {}
    }));

    Some(tray)
}

#[cfg(windows)]
fn extract_hwnd(cc: &eframe::CreationContext<'_>) -> Option<isize> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let handle = cc.window_handle().ok()?;
    match handle.as_raw() {
        RawWindowHandle::Win32(h) => Some(h.hwnd.get()),
        _ => None,
    }
}

#[cfg(not(windows))]
fn extract_hwnd(_cc: &eframe::CreationContext<'_>) -> Option<isize> {
    None
}

fn save_color_image_png(
    img: &ColorImage,
    path: &std::path::Path,
    crop: Option<(usize, usize, usize, usize)>,
) {
    let full_w = img.size[0];
    let full_h = img.size[1];
    let (x0, y0, w, h) = crop.unwrap_or((0, 0, full_w, full_h));
    if w == 0 || h == 0 {
        return;
    }
    let mut buf = Vec::with_capacity(w * h * 4);
    for y in y0..(y0 + h).min(full_h) {
        let row_start = y * full_w;
        for x in x0..(x0 + w).min(full_w) {
            let c = img.pixels[row_start + x];
            // Flatten alpha over solid fluent backdrop so PNG displays crisply on GitHub README
            let a = c.a() as f32 / 255.0;
            let bg = 243.0f32;
            let r = (c.r() as f32 * a + bg * (1.0 - a)).round() as u8;
            let g = (c.g() as f32 * a + bg * (1.0 - a)).round() as u8;
            let b = (c.b() as f32 * a + bg * (1.0 - a)).round() as u8;
            buf.extend_from_slice(&[r, g, b, 255]);
        }
    }
    let _ = image::save_buffer(path, &buf, w as u32, h as u32, image::ColorType::Rgba8);
}
