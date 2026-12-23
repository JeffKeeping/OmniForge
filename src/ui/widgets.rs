use crate::ui::icons::{icon_motion_transform, paint_icon, paint_icon_transformed, IconKind, IconMotion};
use crate::ui::theme::{ease_winui, FluentPalette};
use egui::{
    pos2, vec2, Align, Align2, Color32, CornerRadius, FontId, Frame, Id, Margin, Rect, Response,
    Sense, Stroke, Ui,
};

pub fn win_card(
    ui: &mut Ui,
    pal: &FluentPalette,
    padding: Margin,
    add_contents: impl FnOnce(&mut Ui),
) -> Response {
    Frame::new()
        .fill(pal.card_bg)
        .stroke(Stroke::new(1.0, pal.card_border))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(padding)
        .show(ui, add_contents)
        .response
}

/// Interactive Fluent 2 card with hover elevation tint, accent hairline border, and press scale feedback.
pub fn win_card_interactive(
    ui: &mut Ui,
    pal: &FluentPalette,
    id: Id,
    desired_size: egui::Vec2,
    paint_inner: impl FnOnce(&mut Ui, Rect, bool),
) -> Response {
    let (rect, resp) = ui.allocate_exact_size(desired_size, Sense::click());
    let hovered = resp.hovered();
    let pressed = resp.is_pointer_button_down_on();

    let lift = ui
        .ctx()
        .animate_value_with_time(id.with("lift"), if hovered && !pressed { 1.0 } else { 0.0 }, 0.16);
    let draw_rect = rect.translate(vec2(0.0, -1.5 * ease_winui(lift)));

    let bg = if hovered { pal.card_bg_hover } else { pal.card_bg };
    let border = if hovered {
        Color32::from_rgba_unmultiplied(pal.accent.r(), pal.accent.g(), pal.accent.b(), 88)
    } else {
        pal.card_border
    };

    ui.painter()
        .rect(draw_rect, CornerRadius::same(8), bg, Stroke::new(1.0, border), egui::StrokeKind::Inside);

    let mut child_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(draw_rect.shrink2(vec2(18.0, 16.0)))
            .layout(egui::Layout::top_down(Align::LEFT)),
    );
    paint_inner(&mut child_ui, draw_rect, hovered);

    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

#[allow(clippy::too_many_arguments)]
pub fn win_button_full(
    ui: &mut Ui,
    pal: &FluentPalette,
    id_salt: &str,
    icon: Option<(IconKind, IconMotion)>,
    label: &str,
    accent: bool,
    danger_text: bool,
    enabled: bool,
    height: f32,
) -> Response {
    let font = FontId::proportional(12.5);
    let text_galley = if label.is_empty() {
        None
    } else {
        Some(ui.painter().layout_no_wrap(
            label.to_string(),
            font.clone(),
            if accent {
                pal.accent_on
            } else if danger_text {
                pal.danger
            } else {
                pal.text_primary
            },
        ))
    };

    let icon_w = if icon.is_some() { 14.0 } else { 0.0 };
    let gap = if icon.is_some() && text_galley.is_some() {
        6.0
    } else {
        0.0
    };
    let text_w = text_galley.as_ref().map(|g| g.size().x).unwrap_or(0.0);
    let pad_x = if text_galley.is_some() { 12.0 } else { 8.0 };
    let desired = vec2((pad_x * 2.0 + icon_w + gap + text_w).max(height), height);

    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, resp) = ui.allocate_exact_size(desired, sense);
    let hovered = enabled && resp.hovered();
    let pressed = enabled && resp.is_pointer_button_down_on();
    let draw_rect = if pressed { rect.shrink(0.5) } else { rect };

    let (bg, border, fg) = if accent {
        let mut c = pal.accent;
        if !enabled {
            c = Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), 110);
        } else if pressed {
            c = Color32::from_rgb(
                (c.r() as f32 * 0.90) as u8,
                (c.g() as f32 * 0.90) as u8,
                (c.b() as f32 * 0.90) as u8,
            );
        } else if hovered {
            c = Color32::from_rgb(
                (c.r() as u16 + 14).min(255) as u8,
                (c.g() as u16 + 14).min(255) as u8,
                (c.b() as u16 + 14).min(255) as u8,
            );
        }
        (
            c,
            Color32::from_rgba_unmultiplied(255, 255, 255, 24),
            pal.accent_on,
        )
    } else {
        let bg = if !enabled {
            Color32::from_rgba_unmultiplied(pal.control_bg.r(), pal.control_bg.g(), pal.control_bg.b(), 100)
        } else if pressed {
            pal.subtle_active
        } else if hovered {
            pal.control_bg_hover
        } else {
            pal.control_bg
        };
        let fg_base = if danger_text {
            pal.danger
        } else {
            pal.text_primary
        };
        let fg = if enabled {
            fg_base
        } else {
            Color32::from_rgba_unmultiplied(fg_base.r(), fg_base.g(), fg_base.b(), 115)
        };
        (bg, pal.control_border, fg)
    };

    let p = ui.painter();
    p.rect(
        draw_rect,
        CornerRadius::same(4),
        bg,
        Stroke::new(1.0, border),
        egui::StrokeKind::Inside,
    );
    if !accent && enabled {
        p.line_segment(
            [
                pos2(draw_rect.left() + 3.0, draw_rect.bottom() - 0.5),
                pos2(draw_rect.right() - 3.0, draw_rect.bottom() - 0.5),
            ],
            Stroke::new(1.0, pal.control_border_bottom),
        );
    }

    let content_w = icon_w + gap + text_w;
    let start_x = draw_rect.center().x - content_w * 0.5;
    if let Some((kind, mot)) = icon {
        let (sc, ang, sh) = icon_motion_transform(ui.ctx(), ui.make_persistent_id(id_salt), hovered, mot);
        paint_icon_transformed(
            p,
            pos2(start_x + icon_w * 0.5, draw_rect.center().y),
            13.5,
            kind,
            fg,
            1.5,
            sc,
            ang,
            sh,
        );
    }
    if let Some(galley) = text_galley {
        let tx = start_x + icon_w + gap;
        let ty = draw_rect.center().y - galley.size().y * 0.5;
        p.galley(pos2(tx, ty), galley, fg);
    }

    if enabled {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        resp
    }
}

pub fn win_btn(
    ui: &mut Ui,
    pal: &FluentPalette,
    id: &str,
    icon: Option<(IconKind, IconMotion)>,
    label: &str,
) -> Response {
    win_button_full(ui, pal, id, icon, label, false, false, true, 30.0)
}

pub fn win_btn_accent(
    ui: &mut Ui,
    pal: &FluentPalette,
    id: &str,
    icon: Option<(IconKind, IconMotion)>,
    label: &str,
    enabled: bool,
) -> Response {
    win_button_full(ui, pal, id, icon, label, true, false, enabled, 30.0)
}

pub fn win_checkbox(ui: &mut Ui, pal: &FluentPalette, checked: &mut bool) -> bool {
    let (rect, resp) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::click());
    let mut changed = false;
    if resp.clicked() {
        *checked = !*checked;
        changed = true;
    }
    let bg = if *checked {
        pal.accent
    } else if resp.hovered() {
        pal.subtle_hover
    } else {
        Color32::TRANSPARENT
    };
    let border = if *checked {
        pal.accent
    } else {
        pal.input_border_bottom
    };
    ui.painter().rect(
        rect,
        CornerRadius::same(4),
        bg,
        Stroke::new(1.0, border),
        egui::StrokeKind::Inside,
    );
    if *checked {
        paint_icon(ui.painter(), rect.center(), 10.5, IconKind::Check, pal.accent_on, 2.0);
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    changed
}

pub fn win_toggle_switch(ui: &mut Ui, pal: &FluentPalette, id: Id, on: &mut bool) -> bool {
    let (rect, resp) = ui.allocate_exact_size(vec2(40.0, 20.0), Sense::click());
    let mut changed = false;
    if resp.clicked() {
        *on = !*on;
        changed = true;
    }
    let t = ui
        .ctx()
        .animate_value_with_time(id.with("sw"), if *on { 1.0 } else { 0.0 }, 0.18);
    let eased = ease_winui(t);

    let bg = if *on { pal.accent } else { Color32::TRANSPARENT };
    let border = if *on { pal.accent } else { pal.input_border_bottom };
    ui.painter().rect(
        rect,
        CornerRadius::same(10),
        bg,
        Stroke::new(1.0, border),
        egui::StrokeKind::Inside,
    );

    let thumb_x = egui::lerp((rect.left() + 10.0)..=(rect.right() - 10.0), eased);
    let thumb_r = if resp.hovered() { 6.3 } else { 5.6 };
    let thumb_col = if *on { pal.accent_on } else { pal.text_secondary };
    ui.painter()
        .circle_filled(pos2(thumb_x, rect.center().y), thumb_r, thumb_col);

    resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    changed
}

pub fn win_progress_bar(ui: &mut Ui, pal: &FluentPalette, id: Id, fraction: f32, color: Color32) {
    let avail_w = ui.available_width().max(40.0);
    let (rect, _) = ui.allocate_exact_size(vec2(avail_w, 6.0), Sense::hover());
    let anim = ui
        .ctx()
        .animate_value_with_time(id.with("pb"), fraction.clamp(0.0, 1.0), 0.34);
    ui.painter()
        .rect_filled(rect, CornerRadius::same(3), pal.track_bg);
    if anim > 0.001 {
        let fill_rect = Rect::from_min_size(rect.min, vec2((rect.width() * anim).max(4.0), rect.height()));
        ui.painter()
            .rect_filled(fill_rect, CornerRadius::same(3), color);
    }
}

pub fn win_search_input(
    ui: &mut Ui,
    pal: &FluentPalette,
    text: &mut String,
    hint: &str,
    width: f32,
) -> Response {
    Frame::new()
        .fill(pal.input_bg)
        .stroke(Stroke::new(1.0_f32, pal.control_border))
        .corner_radius(CornerRadius::same(4))
        .inner_margin(Margin::symmetric(8, 4))
        .show(ui, |ui| {
            ui.set_width((width - 16.0).max(60.0));
            ui.with_layout(egui::Layout::left_to_right(Align::Center), |ui| {
                let (icon_rect, _) = ui.allocate_exact_size(vec2(14.0, 20.0), Sense::hover());
                paint_icon(ui.painter(), icon_rect.center(), 13.0, IconKind::Search, pal.text_tertiary, 1.5);
                let edit_w = (ui.available_width() - if text.is_empty() { 4.0 } else { 22.0 }).max(40.0);
                let resp = ui.add(
                    egui::TextEdit::singleline(text)
                        .hint_text(hint)
                        .frame(false)
                        .desired_width(edit_w),
                );
                if !text.is_empty() {
                    let (xr, xresp) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::click());
                    paint_icon(ui.painter(), xr.center(), 10.0, IconKind::Close, pal.text_tertiary, 1.5);
                    if xresp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        text.clear();
                    }
                }
                resp
            })
            .inner
        })
        .inner
}

/// Argus `presence.rs` authentic WinUI 3 ContentDialog:
/// scales 0.96 -> 1.0 over 250ms (0,0,0,1), fades in over 83ms, centered over soft scrim.
pub fn win_modal(
    ctx: &egui::Context,
    pal: &FluentPalette,
    id: Id,
    opened_at: f64,
    max_width: f32,
    title: &str,
    body: impl FnOnce(&mut Ui),
) -> bool {
    let now = ctx.input(|i| i.time);
    let elapsed = (now - opened_at).max(0.0) as f32;
    let scale_t = ease_winui((elapsed / 0.250).min(1.0));
    let fade_t = (elapsed / 0.083).min(1.0);
    if elapsed < 0.26 {
        ctx.request_repaint();
    }

    let screen = ctx.screen_rect();
    let scrim_alpha = (118.0 * fade_t) as u8;
    let mut dismissed = false;

    egui::Area::new(id.with("scrim"))
        .order(egui::Order::Foreground)
        .fixed_pos(screen.min)
        .show(ctx, |ui| {
            let resp = ui.allocate_rect(screen, Sense::click());
            ui.painter()
                .rect_filled(screen, 0.0, Color32::from_rgba_unmultiplied(0, 0, 0, scrim_alpha));
            if resp.clicked() || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                dismissed = true;
            }
        });

    let scale = 0.96 + 0.04 * scale_t;
    let width = (max_width * scale).min(screen.width() - 48.0);

    egui::Area::new(id.with("dialog"))
        .order(egui::Order::Foreground)
        .anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0))
        .show(ctx, |ui| {
            Frame::new()
                .fill(pal.modal_bg)
                .stroke(Stroke::new(1.0, pal.card_border))
                .corner_radius(CornerRadius::same(10))
                .shadow(egui::epaint::Shadow {
                    offset: [0, 12],
                    blur: 32,
                    spread: 0,
                    color: Color32::from_rgba_unmultiplied(0, 0, 0, if pal.is_dark { 130 } else { 55 }),
                })
                .inner_margin(Margin::same(0))
                .show(ui, |ui| {
                    ui.set_width(width);
                    // Header
                    Frame::new()
                        .inner_margin(Margin::symmetric(20, 14))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(
                                    egui::RichText::new(title)
                                        .size(15.0)
                                        .strong()
                                        .color(pal.text_primary),
                                );
                                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                                    let (xr, xresp) =
                                        ui.allocate_exact_size(vec2(24.0, 24.0), Sense::click());
                                    if xresp.hovered() {
                                        ui.painter().rect_filled(xr, 4.0, pal.subtle_hover);
                                    }
                                    paint_icon(ui.painter(), xr.center(), 11.0, IconKind::Close, pal.text_secondary, 1.5);
                                    if xresp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                        dismissed = true;
                                    }
                                });
                            });
                        });
                    ui.painter().line_segment(
                        [
                            pos2(ui.min_rect().left(), ui.cursor().top()),
                            pos2(ui.min_rect().right(), ui.cursor().top()),
                        ],
                        Stroke::new(1.0, pal.divider),
                    );
                    Frame::new()
                        .inner_margin(Margin::symmetric(20, 16))
                        .show(ui, body);
                });
        });

    dismissed
}
