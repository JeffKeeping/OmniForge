#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod core;
mod ui;

use crate::core::system::route_permanent_admin_on_startup;
use crate::ui::OmniForgeApp;
use egui::{vec2, IconData, ViewportBuilder};
use std::path::PathBuf;
use std::sync::Arc;

fn load_window_icon() -> Option<Arc<IconData>> {
    let bytes = include_bytes!("../icons/128x128.png");
    let img = image::load_from_memory(bytes).ok()?.to_rgba8();
    let (width, height) = img.dimensions();
    Some(Arc::new(IconData {
        rgba: img.into_raw(),
        width,
        height,
    }))
}

fn parse_capture_docs_arg() -> Option<PathBuf> {
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        if a == "--capture-docs" {
            return args.next().map(PathBuf::from);
        }
    }
    None
}

fn main() -> eframe::Result<()> {
    let capture_dir = parse_capture_docs_arg();

    // Early permanent Skip-UAC admin routing (skips in automated screenshot capture mode)
    if capture_dir.is_none() && route_permanent_admin_on_startup() {
        return Ok(());
    }

    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .thread_name("omniforge-rt")
        .build()
        .expect("failed to initialize Tokio runtime");
    let rt_handle = rt.handle().clone();

    let mut viewport = ViewportBuilder::default()
        .with_title("OmniForge")
        .with_inner_size(vec2(1200.0, 780.0))
        .with_min_inner_size(vec2(960.0, 640.0))
        .with_decorations(false)
        .with_transparent(true);

    if let Some(icon) = load_window_icon() {
        viewport = viewport.with_icon(icon);
    }

    let native_options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    eframe::run_native(
        "OmniForge",
        native_options,
        Box::new(move |cc| Ok(Box::new(OmniForgeApp::new(cc, rt_handle, capture_dir)))),
    )
}

#[cfg(test)]
mod tests {
    use crate::core::cleaner::builtin_rules;
    use crate::core::disk_health::scan_physical_disks;
    use crate::core::mem_reduct::{get_memory_snapshot, list_top_memory_processes};
    use crate::core::uninstaller::{get_app_icons_rgba, list_installed_apps, AppIconRequest};

    #[test]
    fn test_cleanup_rules_are_safe_only() {
        let rules = builtin_rules();
        assert!(rules.len() >= 15);
        // Zero dangerous red-dot rules (level == 0 must never exist)
        assert!(rules.iter().all(|r| r.level >= 1));
    }

    #[test]
    fn test_disk_health_and_memory_snapshot() {
        let disks = scan_physical_disks();
        assert!(!disks.is_empty(), "expected at least 1 physical disk");
        let mem = get_memory_snapshot();
        assert!(mem.phys_total_bytes > 0);
        let procs = list_top_memory_processes(5);
        assert!(!procs.is_empty());
    }

    #[test]
    fn test_installed_apps_and_rgba_icons() {
        let apps = list_installed_apps();
        assert!(!apps.is_empty(), "expected installed apps on Windows");
        let reqs: Vec<AppIconRequest> = apps
            .iter()
            .filter(|a| a.category == "app")
            .take(10)
            .map(|a| AppIconRequest {
                id: a.id.clone(),
                name: a.name.clone(),
                icon_source: a.icon_source.clone(),
                install_location: a.install_location.clone(),
                uninstall_string: a.uninstall_string.clone(),
                is_store_app: a.is_store_app,
            })
            .collect();
        let icons = get_app_icons_rgba(&reqs);
        assert!(!icons.is_empty(), "expected at least 1 decoded native RGBA app icon");
        for raw in icons.values() {
            assert_eq!(raw.rgba.len(), raw.width * raw.height * 4);
        }
    }
}
