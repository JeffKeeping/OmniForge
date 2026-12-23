use crate::ui::icons::{icon_motion_transform, paint_icon_transformed, IconKind, IconMotion};
use crate::ui::theme::FluentPalette;
use egui::{vec2, Align, Color32, FontId, Pos2, Sense, TextureHandle, Ui, ViewportCommand};

pub enum TitleBarAction {
    None,
    ToggleTheme,
    HideToTray,
}

/// Native 40px Windows 11 borderless titlebar with drag region, theme switch, and flush 46x40 caption controls.
pub fn render_titlebar(
    ui: &mut Ui,
    pal: &FluentPalette,
    app_icon: Option<&TextureHandle>,
    is_dark: bool,
) -> TitleBarAction {
    let mut action = TitleBarAction::None;
    let full_rect = ui.available_rect_before_wrap();
    let bar_rect = egui::Rect::from_min_size(full_rect.min, vec2(full_rect.width(), 40.0));
    let drag_rect = egui::Rect::from_min_size(
        bar_rect.min,
        vec2((bar_rect.width() - 46.0 * 4.0).max(80.0), 40.0),
    );

    // Drag & double-click maximize area
    let drag_resp = ui.interact(drag_rect, ui.make_persistent_id("title_drag"), Sense::click_and_drag());
    if drag_resp.drag_started_by(egui::PointerButton::Primary) {
        ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
    }
    if drag_resp.double_clicked() {
        let max = ui.ctx().input(|i| i.viewport().maximized.unwrap_or(false));
        ui.ctx().send_viewport_cmd(ViewportCommand::Maximized(!max));
    }

    // Left App Icon + Title
    let p = ui.painter();
    if let Some(tex) = app_icon {
        let icon_rect = egui::Rect::from_center_size(
            Pos2::new(bar_rect.left() + 22.0, bar_rect.center().y),
            vec2(18.0, 18.0),
        );
        p.image(
            tex.id(),
            icon_rect,
            egui::Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
            Color32::WHITE,
        );
    }
    p.text(
        Pos2::new(bar_rect.left() + 40.0, bar_rect.center().y),
        egui::Align2::LEFT_CENTER,
        "OmniForge",
        FontId::proportional(12.5),
        pal.text_primary,
    );

    // Right flush 46x40 buttons: Theme | Minimize | Maximize | Close (Hide to Tray)
    let mut btn_x = bar_rect.right() - 46.0 * 4.0;
    let buttons = [
        (
            "tb_theme",
            if is_dark { IconKind::Sun } else { IconKind::Moon },
            if is_dark { IconMotion::Spin } else { IconMotion::Swing },
            false,
            if is_dark { "切换浅色模式" } else { "切换深色模式" },
        ),
        ("tb_min", IconKind::Minus, IconMotion::None, false, "最小化"),
        ("tb_max", IconKind::Maximize, IconMotion::None, false, "最大化"),
        ("tb_close", IconKind::Close, IconMotion::None, true, "隐藏到系统托盘"),
    ];

    for (idx, (id, kind, mot, is_close, tip)) in buttons.into_iter().enumerate() {
        let r = egui::Rect::from_min_size(Pos2::new(btn_x, bar_rect.top()), vec2(46.0, 40.0));
        let resp = ui
            .interact(r, ui.make_persistent_id(id), Sense::click())
            .on_hover_text(tip);
        let hovered = resp.hovered();
        if hovered {
            let fill = if is_close {
                Color32::from_rgb(0xC4, 0x2B, 0x1C)
            } else {
                pal.subtle_hover
            };
            ui.painter().rect_filled(r, 0.0, fill);
        }
        let fg = if hovered && is_close {
            Color32::WHITE
        } else if hovered {
            pal.text_primary
        } else {
            pal.text_secondary
        };
        let (sc, ang, sh) = icon_motion_transform(ui.ctx(), ui.make_persistent_id(id), hovered, mot);
        paint_icon_transformed(
            ui.painter(),
            r.center(),
            if idx == 2 { 10.5 } else { 12.0 },
            kind,
            fg,
            1.45,
            sc,
            ang,
            sh,
        );
        if resp.clicked() {
            match idx {
                0 => action = TitleBarAction::ToggleTheme,
                1 => ui.ctx().send_viewport_cmd(ViewportCommand::Minimized(true)),
                2 => {
                    let max = ui.ctx().input(|i| i.viewport().maximized.unwrap_or(false));
                    ui.ctx().send_viewport_cmd(ViewportCommand::Maximized(!max));
                }
                3 => action = TitleBarAction::HideToTray,
                _ => {}
            }
        }
        btn_x += 46.0;
    }

    // Reserve exact 40px height
    ui.allocate_space(vec2(bar_rect.width(), 40.0));
    let _ = Align::Center;
    action
}
