use egui::{Color32, CornerRadius, FontData, FontDefinitions, FontFamily, Stroke, Visuals};
use std::sync::Arc;

#[derive(Debug, Clone, Copy)]
pub struct FluentPalette {
    pub is_dark: bool,
    pub mica_tint: Color32,
    pub layer_bg: Color32,
    pub layer_border: Color32,
    pub card_bg: Color32,
    pub card_bg_hover: Color32,
    pub card_border: Color32,
    pub subtle_hover: Color32,
    pub subtle_active: Color32,
    pub control_bg: Color32,
    pub control_bg_hover: Color32,
    pub control_border: Color32,
    pub control_border_bottom: Color32,
    pub input_bg: Color32,
    pub input_border_bottom: Color32,
    pub divider: Color32,
    pub track_bg: Color32,
    pub modal_bg: Color32,
    pub flyout_bg: Color32,
    pub table_head_bg: Color32,
    pub text_primary: Color32,
    pub text_secondary: Color32,
    pub text_tertiary: Color32,
    pub accent: Color32,
    pub accent_text: Color32,
    pub accent_on: Color32,
    pub accent_subtle: Color32,
    pub danger: Color32,
    pub success: Color32,
    pub warning: Color32,
}

pub fn parse_hex_color(hex: &str, fallback: Color32) -> Color32 {
    let s = hex.trim().trim_start_matches('#');
    if s.len() == 6 {
        if let (Ok(r), Ok(g), Ok(b)) = (
            u8::from_str_radix(&s[0..2], 16),
            u8::from_str_radix(&s[2..4], 16),
            u8::from_str_radix(&s[4..6], 16),
        ) {
            return Color32::from_rgb(r, g, b);
        }
    }
    fallback
}

impl FluentPalette {
    pub fn from_theme(is_dark: bool, accent_hex: &str, accent_light_hex: &str) -> Self {
        let win_accent = parse_hex_color(accent_hex, Color32::from_rgb(0x00, 0x67, 0xC0));
        let win_accent_light =
            parse_hex_color(accent_light_hex, Color32::from_rgb(0x60, 0xCD, 0xFF));

        if is_dark {
            Self {
                is_dark: true,
                mica_tint: Color32::from_rgba_unmultiplied(28, 28, 30, 232),
                layer_bg: Color32::from_rgba_unmultiplied(39, 39, 42, 215),
                layer_border: Color32::from_rgba_unmultiplied(255, 255, 255, 18),
                card_bg: Color32::from_rgba_unmultiplied(255, 255, 255, 14),
                card_bg_hover: Color32::from_rgba_unmultiplied(255, 255, 255, 22),
                card_border: Color32::from_rgba_unmultiplied(255, 255, 255, 20),
                subtle_hover: Color32::from_rgba_unmultiplied(255, 255, 255, 15),
                subtle_active: Color32::from_rgba_unmultiplied(255, 255, 255, 21),
                control_bg: Color32::from_rgba_unmultiplied(255, 255, 255, 16),
                control_bg_hover: Color32::from_rgba_unmultiplied(255, 255, 255, 25),
                control_border: Color32::from_rgba_unmultiplied(255, 255, 255, 22),
                control_border_bottom: Color32::from_rgba_unmultiplied(255, 255, 255, 32),
                input_bg: Color32::from_rgba_unmultiplied(255, 255, 255, 14),
                input_border_bottom: Color32::from_rgba_unmultiplied(255, 255, 255, 128),
                divider: Color32::from_rgba_unmultiplied(255, 255, 255, 20),
                track_bg: Color32::from_rgba_unmultiplied(255, 255, 255, 26),
                modal_bg: Color32::from_rgb(44, 44, 46),
                flyout_bg: Color32::from_rgba_unmultiplied(40, 40, 44, 244),
                table_head_bg: Color32::from_rgba_unmultiplied(36, 36, 39, 235),
                text_primary: Color32::from_rgba_unmultiplied(255, 255, 255, 245),
                text_secondary: Color32::from_rgba_unmultiplied(255, 255, 255, 184),
                text_tertiary: Color32::from_rgba_unmultiplied(255, 255, 255, 128),
                accent: win_accent_light,
                accent_text: win_accent_light,
                accent_on: Color32::from_rgb(10, 10, 12),
                accent_subtle: Color32::from_rgba_unmultiplied(
                    win_accent_light.r(),
                    win_accent_light.g(),
                    win_accent_light.b(),
                    34,
                ),
                danger: Color32::from_rgb(0xFF, 0x99, 0xA4),
                success: Color32::from_rgb(0x6C, 0xCB, 0x5F),
                warning: Color32::from_rgb(0xFC, 0xE1, 0x00),
            }
        } else {
            Self {
                is_dark: false,
                mica_tint: Color32::from_rgba_unmultiplied(243, 243, 245, 236),
                layer_bg: Color32::from_rgba_unmultiplied(249, 249, 251, 224),
                layer_border: Color32::from_rgba_unmultiplied(0, 0, 0, 16),
                card_bg: Color32::from_rgba_unmultiplied(255, 255, 255, 212),
                card_bg_hover: Color32::from_rgba_unmultiplied(255, 255, 255, 244),
                card_border: Color32::from_rgba_unmultiplied(0, 0, 0, 18),
                subtle_hover: Color32::from_rgba_unmultiplied(0, 0, 0, 10),
                subtle_active: Color32::from_rgba_unmultiplied(0, 0, 0, 15),
                control_bg: Color32::from_rgba_unmultiplied(255, 255, 255, 210),
                control_bg_hover: Color32::from_rgba_unmultiplied(250, 250, 252, 248),
                control_border: Color32::from_rgba_unmultiplied(0, 0, 0, 22),
                control_border_bottom: Color32::from_rgba_unmultiplied(0, 0, 0, 42),
                input_bg: Color32::from_rgba_unmultiplied(255, 255, 255, 224),
                input_border_bottom: Color32::from_rgba_unmultiplied(0, 0, 0, 115),
                divider: Color32::from_rgba_unmultiplied(0, 0, 0, 17),
                track_bg: Color32::from_rgba_unmultiplied(0, 0, 0, 22),
                modal_bg: Color32::from_rgb(249, 249, 251),
                flyout_bg: Color32::from_rgba_unmultiplied(248, 248, 250, 246),
                table_head_bg: Color32::from_rgba_unmultiplied(244, 244, 246, 240),
                text_primary: Color32::from_rgba_unmultiplied(0, 0, 0, 232),
                text_secondary: Color32::from_rgba_unmultiplied(0, 0, 0, 160),
                text_tertiary: Color32::from_rgba_unmultiplied(0, 0, 0, 112),
                accent: win_accent,
                accent_text: win_accent,
                accent_on: Color32::WHITE,
                accent_subtle: Color32::from_rgba_unmultiplied(
                    win_accent.r(),
                    win_accent.g(),
                    win_accent.b(),
                    28,
                ),
                danger: Color32::from_rgb(0xC4, 0x2B, 0x1C),
                success: Color32::from_rgb(0x0F, 0x7B, 0x0F),
                warning: Color32::from_rgb(0x9D, 0x5D, 0x00),
            }
        }
    }
}

/// WinUI 3 `ControlFastOutSlowInKeySpline` (cubic-bezier(0, 0, 0, 1)) — fast start, exact settle.
#[inline]
pub fn ease_winui(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

/// One-shot directional swell/nudge curve matching Argus `icon_motion.rs` `there_and_back`.
#[inline]
pub fn there_and_back(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    (std::f32::consts::PI * ease_winui(t)).sin()
}

/// Loads native Windows 11 Segoe UI + Microsoft YaHei UI + Consolas fonts for crisp CJK & Latin UI.
pub fn install_windows_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();

    let win_fonts = std::path::Path::new(r"C:\Windows\Fonts");
    let mut prop_chain: Vec<String> = Vec::new();
    let mut mono_chain: Vec<String> = Vec::new();

    if let Ok(bytes) = std::fs::read(win_fonts.join("segoeui.ttf")) {
        fonts
            .font_data
            .insert("segoe_ui".into(), Arc::new(FontData::from_owned(bytes)));
        prop_chain.push("segoe_ui".into());
    }
    if let Ok(bytes) = std::fs::read(win_fonts.join("msyh.ttc")) {
        fonts
            .font_data
            .insert("msyh".into(), Arc::new(FontData::from_owned(bytes)));
        prop_chain.push("msyh".into());
    } else if let Ok(bytes) = std::fs::read(win_fonts.join("simhei.ttf")) {
        fonts
            .font_data
            .insert("simhei".into(), Arc::new(FontData::from_owned(bytes)));
        prop_chain.push("simhei".into());
    }
    if let Ok(bytes) = std::fs::read(win_fonts.join("consola.ttf")) {
        fonts
            .font_data
            .insert("consolas".into(), Arc::new(FontData::from_owned(bytes)));
        mono_chain.push("consolas".into());
    }
    if fonts.font_data.contains_key("msyh") {
        mono_chain.push("msyh".into());
    }

    if !prop_chain.is_empty() {
        let fam = fonts.families.entry(FontFamily::Proportional).or_default();
        for (i, name) in prop_chain.into_iter().enumerate() {
            fam.insert(i, name);
        }
    }
    if !mono_chain.is_empty() {
        let fam = fonts.families.entry(FontFamily::Monospace).or_default();
        for (i, name) in mono_chain.into_iter().enumerate() {
            fam.insert(i, name);
        }
    }

    ctx.set_fonts(fonts);
}

pub fn apply_egui_visuals(ctx: &egui::Context, pal: &FluentPalette) {
    let mut v = if pal.is_dark {
        Visuals::dark()
    } else {
        Visuals::light()
    };

    v.panel_fill = Color32::TRANSPARENT;
    v.window_fill = pal.modal_bg;
    v.window_stroke = Stroke::new(1.0, pal.card_border);
    v.window_corner_radius = CornerRadius::same(8);
    v.faint_bg_color = pal.subtle_hover;
    v.extreme_bg_color = pal.input_bg;
    v.override_text_color = Some(pal.text_primary);
    v.selection.bg_fill = pal.accent_subtle;
    v.selection.stroke = Stroke::new(1.0, pal.accent);

    v.widgets.noninteractive.bg_fill = Color32::TRANSPARENT;
    v.widgets.noninteractive.weak_bg_fill = Color32::TRANSPARENT;
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, pal.divider);
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, pal.text_primary);
    v.widgets.noninteractive.corner_radius = CornerRadius::same(4);

    v.widgets.inactive.bg_fill = pal.control_bg;
    v.widgets.inactive.weak_bg_fill = pal.control_bg;
    v.widgets.inactive.bg_stroke = Stroke::new(1.0, pal.control_border);
    v.widgets.inactive.fg_stroke = Stroke::new(1.0, pal.text_primary);
    v.widgets.inactive.corner_radius = CornerRadius::same(4);

    v.widgets.hovered.bg_fill = pal.control_bg_hover;
    v.widgets.hovered.weak_bg_fill = pal.control_bg_hover;
    v.widgets.hovered.bg_stroke = Stroke::new(1.0, pal.control_border_bottom);
    v.widgets.hovered.fg_stroke = Stroke::new(1.0, pal.text_primary);
    v.widgets.hovered.corner_radius = CornerRadius::same(4);
    v.widgets.hovered.expansion = 0.0;

    v.widgets.active.bg_fill = pal.subtle_active;
    v.widgets.active.weak_bg_fill = pal.subtle_active;
    v.widgets.active.bg_stroke = Stroke::new(1.0, pal.accent);
    v.widgets.active.fg_stroke = Stroke::new(1.0, pal.text_primary);
    v.widgets.active.corner_radius = CornerRadius::same(4);
    v.widgets.active.expansion = 0.0;

    ctx.set_visuals(v);

    ctx.style_mut(|st| {
        st.spacing.item_spacing = egui::vec2(8.0, 6.0);
        st.spacing.button_padding = egui::vec2(10.0, 5.0);
        st.spacing.scroll.bar_width = 5.0;
        st.spacing.scroll.bar_inner_margin = 3.0;
        st.spacing.scroll.floating = true;
        st.animation_time = 0.16;
    });
}
