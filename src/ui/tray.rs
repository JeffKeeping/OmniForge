use crate::ui::icons::{icon_motion_transform, paint_icon_transformed, IconKind, IconMotion};
use crate::ui::theme::{ease_winui, FluentPalette};
use crate::ui::NavTab;
use egui::{
    pos2, vec2, Color32, CornerRadius, FontId, Frame, Margin, Pos2, Rect, Sense, Stroke,
    TextureHandle, Ui, ViewportBuilder, ViewportId,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayFlyoutAction {
    None,
    Navigate(NavTab),
    QuickCleanMemory,
    ExitApp,
    Dismiss,
}

#[derive(Debug, Clone)]
pub struct TrayFlyoutState {
    pub open: bool,
    pub pos: Pos2,
    pub opened_at: f64,
    pub dwm_applied_dark: Option<bool>,
    pub focused_once: bool,
}

impl Default for TrayFlyoutState {
    fn default() -> Self {
        Self {
            open: false,
            pos: pos2(0.0, 0.0),
            opened_at: 0.0,
            dwm_applied_dark: None,
            focused_once: false,
        }
    }
}

pub const FLYOUT_WIDTH: f32 = 236.0;
pub const FLYOUT_HEIGHT: f32 = 388.0;

impl TrayFlyoutState {
    /// Opens the Windows 11 Fluent 2 tray flyout anchored right above the cursor within the work area.
    pub fn open_at_cursor(&mut self, ctx: &egui::Context) {
        let ppp = ctx.pixels_per_point().max(1.0);
        let ((cx, cy), (wl, wt, wr, wb)) = crate::core::system::get_cursor_and_work_area();
        let cx_pt = cx as f32 / ppp;
        let cy_pt = cy as f32 / ppp;
        let wl_pt = wl as f32 / ppp;
        let wt_pt = wt as f32 / ppp;
        let wr_pt = wr as f32 / ppp;
        let wb_pt = wb as f32 / ppp;

        let margin = 10.0;
        let x = (cx_pt - FLYOUT_WIDTH * 0.5).clamp(wl_pt + margin, (wr_pt - FLYOUT_WIDTH - margin).max(wl_pt + margin));
        let y = if cy_pt - FLYOUT_HEIGHT - 12.0 >= wt_pt + margin {
            cy_pt - FLYOUT_HEIGHT - 12.0
        } else {
            (wb_pt - FLYOUT_HEIGHT - margin).max(wt_pt + margin)
        };

        self.pos = pos2(x.round(), y.round());
        self.open = true;
        self.opened_at = ctx.input(|i| i.time);
        self.dwm_applied_dark = None;
        self.focused_once = false;
        ctx.request_repaint();
    }

    pub fn close(&mut self) {
        self.open = false;
        self.dwm_applied_dark = None;
        self.focused_once = false;
    }
}

/// Renders the shared Windows 11 Fluent 2 Acrylic tray flyout surface (reused both in the real
/// OS-level floating tray viewport and in inline screenshot preview mode).
pub fn paint_tray_flyout_contents(
    ui: &mut Ui,
    pal: &FluentPalette,
    app_icon: Option<&TextureHandle>,
    is_elevated: bool,
    active_tab: NavTab,
    opened_at: f64,
) -> TrayFlyoutAction {
    let mut action = TrayFlyoutAction::None;
    let now = ui.ctx().input(|i| i.time);
    let anim = ease_winui(((now - opened_at).max(0.0) as f32 / 0.16).min(1.0));
    if anim < 1.0 {
        ui.ctx().request_repaint();
    }

    Frame::new()
        .fill(pal.flyout_bg)
        .stroke(Stroke::new(1.0_f32, pal.card_border))
        .corner_radius(CornerRadius::same(10))
        .shadow(egui::epaint::Shadow {
            offset: [0, 8],
            blur: 24,
            spread: 0,
            color: Color32::from_rgba_unmultiplied(0, 0, 0, if pal.is_dark { 115 } else { 42 }),
        })
        .inner_margin(Margin::symmetric(6, 8))
        .show(ui, |ui| {
            let inner_w = FLYOUT_WIDTH - 14.0;
            ui.set_width(inner_w);
            ui.set_max_width(inner_w);
            ui.set_min_height(FLYOUT_HEIGHT - 18.0);
            ui.spacing_mut().item_spacing = vec2(0.0, 2.0);

            // Header bar: OmniForge icon + title + Admin badge
            let (hdr_rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::hover());
            let p = ui.painter();
            if let Some(tex) = app_icon {
                let ir = Rect::from_center_size(pos2(hdr_rect.left() + 18.0, hdr_rect.center().y), vec2(18.0, 18.0));
                p.image(tex.id(), ir, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE);
            }
            p.text(
                pos2(hdr_rect.left() + 34.0, hdr_rect.center().y),
                egui::Align2::LEFT_CENTER,
                "OmniForge",
                FontId::proportional(13.0),
                pal.text_primary,
            );
            if is_elevated {
                let badge_rect = Rect::from_min_size(
                    pos2(hdr_rect.right() - 56.0, hdr_rect.center().y - 9.0),
                    vec2(48.0, 18.0),
                );
                p.rect_filled(
                    badge_rect,
                    CornerRadius::same(9),
                    Color32::from_rgba_unmultiplied(pal.success.r(), pal.success.g(), pal.success.b(), 26),
                );
                p.text(
                    badge_rect.center(),
                    egui::Align2::CENTER_CENTER,
                    "管理员",
                    FontId::proportional(10.5),
                    pal.success,
                );
            }

            paint_flyout_divider(ui, pal);

            // All 7 OmniForge modules
            let modules = [
                (NavTab::Dashboard, "概览", IconKind::Dashboard, IconMotion::Pop),
                (NavTab::Cleaner, "空间清理", IconKind::Trash, IconMotion::Swing),
                (NavTab::Uninstaller, "应用卸载", IconKind::Package, IconMotion::Pop),
                (NavTab::DiskHealth, "磁盘健康", IconKind::Activity, IconMotion::Pop),
                (NavTab::Memory, "内存优化", IconKind::Memory, IconMotion::Pop),
                (NavTab::Downloader, "高速下载", IconKind::Download, IconMotion::NudgeDown),
                (NavTab::Search, "文件搜索", IconKind::Search, IconMotion::Pop),
            ];

            for (tab, label, icon, mot) in modules {
                let is_curr = tab == active_tab;
                if flyout_menu_item(ui, pal, label, icon, mot, is_curr, false, Some(tab.shortcut_hint())) {
                    action = TrayFlyoutAction::Navigate(tab);
                }
            }

            paint_flyout_divider(ui, pal);

            if flyout_menu_item(
                ui,
                pal,
                "快速清理内存",
                IconKind::Sparkles,
                IconMotion::Pop,
                false,
                false,
                None,
            ) {
                action = TrayFlyoutAction::QuickCleanMemory;
            }

            paint_flyout_divider(ui, pal);

            if flyout_menu_item(
                ui,
                pal,
                "退出 OmniForge",
                IconKind::Power,
                IconMotion::None,
                false,
                true,
                None,
            ) {
                action = TrayFlyoutAction::ExitApp;
            }
        });

    if ui.ctx().input(|i| i.key_pressed(egui::Key::Escape)) {
        action = TrayFlyoutAction::Dismiss;
    }

    action
}

fn paint_flyout_divider(ui: &mut Ui, pal: &FluentPalette) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 9.0), Sense::hover());
    ui.painter().line_segment(
        [pos2(r.left() + 8.0, r.center().y), pos2(r.right() - 8.0, r.center().y)],
        Stroke::new(1.0, pal.divider),
    );
}

#[allow(clippy::too_many_arguments)]
fn flyout_menu_item(
    ui: &mut Ui,
    pal: &FluentPalette,
    label: &str,
    icon: IconKind,
    motion: IconMotion,
    active: bool,
    danger: bool,
    shortcut: Option<&str>,
) -> bool {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::click());
    let hovered = resp.hovered();
    let p = ui.painter();

    if hovered {
        let bg = if danger {
            Color32::from_rgba_unmultiplied(pal.danger.r(), pal.danger.g(), pal.danger.b(), 26)
        } else {
            pal.subtle_hover
        };
        p.rect_filled(rect, CornerRadius::same(5), bg);
    } else if active {
        p.rect_filled(rect, CornerRadius::same(5), pal.subtle_active);
    }

    if active {
        let pill = Rect::from_center_size(pos2(rect.left() + 3.0, rect.center().y), vec2(3.0, 16.0));
        p.rect_filled(pill, CornerRadius::same(2), pal.accent);
    }

    let fg = if danger && hovered {
        pal.danger
    } else if active {
        pal.accent_text
    } else {
        pal.text_primary
    };
    let icon_col = if danger {
        if hovered { pal.danger } else { pal.text_secondary }
    } else if active {
        pal.accent_text
    } else {
        pal.text_secondary
    };

    let (sc, ang, sh) = icon_motion_transform(ui.ctx(), ui.make_persistent_id(label), hovered, motion);
    paint_icon_transformed(
        p,
        pos2(rect.left() + 20.0, rect.center().y),
        14.0,
        icon,
        icon_col,
        1.5,
        sc,
        ang,
        sh,
    );

    p.text(
        pos2(rect.left() + 38.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        label,
        FontId::proportional(13.0),
        fg,
    );

    if let Some(sc_text) = shortcut {
        p.text(
            pos2(rect.right() - 10.0, rect.center().y),
            egui::Align2::RIGHT_CENTER,
            sc_text,
            FontId::proportional(11.0),
            pal.text_tertiary,
        );
    }

    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

/// Renders the native OS-level Windows 11 Acrylic Tray Flyout Viewport when `state.open` is true.
pub fn show_tray_flyout_viewport(
    ctx: &egui::Context,
    state: &mut TrayFlyoutState,
    pal: &FluentPalette,
    app_icon: Option<&TextureHandle>,
    is_elevated: bool,
    active_tab: NavTab,
) -> TrayFlyoutAction {
    if !state.open {
        return TrayFlyoutAction::None;
    }

    let vp_id = ViewportId::from_hash_of("omniforge_win11_tray_flyout");
    let builder = ViewportBuilder::default()
        .with_title("OmniForge 托盘菜单")
        .with_decorations(false)
        .with_transparent(true)
        .with_resizable(false)
        .with_taskbar(false)
        .with_always_on_top()
        .with_position(state.pos)
        .with_inner_size(vec2(FLYOUT_WIDTH, FLYOUT_HEIGHT));

    let mut action = TrayFlyoutAction::None;
    let is_dark = pal.is_dark;
    let opened_at = state.opened_at;

    ctx.show_viewport_immediate(vp_id, builder, |vp_ctx, _class| {
        // Apply Windows 11 Acrylic + Rounded Corners once per open / theme change
        if state.dwm_applied_dark != Some(is_dark) {
            state.dwm_applied_dark = Some(is_dark);
            vp_ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            // Try applying rounded flyout DWM backdrop to foreground/popup window on next frame
            apply_flyout_dwm_by_title(is_dark);
        }

        let focused = vp_ctx.input(|i| i.viewport().focused).unwrap_or(true);
        let now = vp_ctx.input(|i| i.time);
        if focused {
            state.focused_once = true;
        }
        // Auto-dismiss when clicking outside the flyout (after short debounce)
        if !focused && (state.focused_once || (now - opened_at) > 0.35) {
            action = TrayFlyoutAction::Dismiss;
        }

        egui::CentralPanel::default()
            .frame(Frame::NONE.fill(Color32::TRANSPARENT))
            .show(vp_ctx, |ui| {
                let res = paint_tray_flyout_contents(
                    ui,
                    pal,
                    app_icon,
                    is_elevated,
                    active_tab,
                    opened_at,
                );
                if res != TrayFlyoutAction::None {
                    action = res;
                }
            });
    });

    if action != TrayFlyoutAction::None {
        state.close();
    }

    action
}

#[cfg(windows)]
fn apply_flyout_dwm_by_title(is_dark: bool) {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::UI::WindowsAndMessaging::FindWindowW;

    let title: Vec<u16> = OsStr::new("OmniForge 托盘菜单")
        .encode_wide()
        .chain(Some(0))
        .collect();
    unsafe {
        if let Ok(hwnd) = FindWindowW(PCWSTR::null(), PCWSTR(title.as_ptr())) {
            if !hwnd.0.is_null() {
                crate::core::system::apply_win11_flyout_backdrop(hwnd.0 as isize, is_dark);
            }
        }
    }
}

#[cfg(not(windows))]
fn apply_flyout_dwm_by_title(_is_dark: bool) {}
