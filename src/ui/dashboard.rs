use crate::ui::icons::{icon_motion_transform, paint_icon_transformed, IconKind, IconMotion};
use crate::ui::theme::{ease_winui, FluentPalette};
use crate::ui::widgets::win_card_interactive;
use crate::ui::NavTab;
use egui::{pos2, vec2, Align2, Color32, CornerRadius, FontId, Id, Rect, Ui};

struct ToolCardSpec {
    tab: NavTab,
    title: &'static str,
    subtitle: &'static str,
    icon: IconKind,
    motion: IconMotion,
    tint_rgb: (u8, u8, u8),
}

const TOOL_CARDS: &[ToolCardSpec] = &[
    ToolCardSpec {
        tab: NavTab::Cleaner,
        title: "空间清理",
        subtitle: "系统缓存、临时文件与冗余组件",
        icon: IconKind::Trash,
        motion: IconMotion::Swing,
        tint_rgb: (0x00, 0x78, 0xD4),
    },
    ToolCardSpec {
        tab: NavTab::Uninstaller,
        title: "应用卸载",
        subtitle: "程序卸载与深层文件注册表残留清理",
        icon: IconKind::Package,
        motion: IconMotion::Pop,
        tint_rgb: (0x87, 0x64, 0xB8),
    },
    ToolCardSpec {
        tab: NavTab::DiskHealth,
        title: "磁盘健康",
        subtitle: "NVMe / SATA 硬盘 S.M.A.R.T. 实时体检",
        icon: IconKind::Activity,
        motion: IconMotion::Pop,
        tint_rgb: (0x10, 0x89, 0x3E),
    },
    ToolCardSpec {
        tab: NavTab::Memory,
        title: "内存优化",
        subtitle: "物理内存工作集与内核缓存一键释放",
        icon: IconKind::Memory,
        motion: IconMotion::Pop,
        tint_rgb: (0x03, 0x83, 0x87),
    },
    ToolCardSpec {
        tab: NavTab::Downloader,
        title: "高速下载",
        subtitle: "64 线程并发分片与断点续传引擎",
        icon: IconKind::Download,
        motion: IconMotion::NudgeDown,
        tint_rgb: (0x00, 0x67, 0xC0),
    },
    ToolCardSpec {
        tab: NavTab::Search,
        title: "文件搜索",
        subtitle: "NTFS MFT 全盘极速瞬时文件检索",
        icon: IconKind::Search,
        motion: IconMotion::Pop,
        tint_rgb: (0xCA, 0x50, 0x10),
    },
];

pub fn render_dashboard(
    ui: &mut Ui,
    pal: &FluentPalette,
    entered_at: f64,
) -> Option<NavTab> {
    let mut navigate_to = None;
    let now = ui.ctx().input(|i| i.time);
    let elapsed = (now - entered_at).max(0.0) as f32;
    if elapsed < 0.35 {
        ui.ctx().request_repaint();
    }

    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.label(
            egui::RichText::new("概览")
                .size(22.0)
                .strong()
                .color(pal.text_primary),
        );
    });
    ui.add_space(14.0);

    let avail_w = ui.available_width();
    let cols = if avail_w >= 820.0 {
        3
    } else if avail_w >= 520.0 {
        2
    } else {
        1
    };
    let gap = 12.0;
    let card_w = ((avail_w - gap * (cols as f32 - 1.0)) / cols as f32).floor().max(220.0);
    let card_h = 112.0;

    for row in TOOL_CARDS.chunks(cols) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for (ci, spec) in row.iter().enumerate() {
                let global_idx = TOOL_CARDS.iter().position(|x| x.tab == spec.tab).unwrap_or(ci);
                let delay = global_idx as f32 * 0.025;
                let t = ease_winui(((elapsed - delay) / 0.20).clamp(0.0, 1.0));
                let y_shift = (1.0 - t) * 8.0;

                let card_id = Id::new(("dash_card", spec.tab));
                let resp = win_card_interactive(ui, pal, card_id, vec2(card_w, card_h), |cui, rect, hovered| {
                    let inner = rect.translate(vec2(0.0, y_shift));
                    let p = cui.painter();
                    let (r, g, b) = spec.tint_rgb;
                    let badge_bg = Color32::from_rgba_unmultiplied(r, g, b, if pal.is_dark { 46 } else { 26 });
                    let badge_fg = if pal.is_dark {
                        Color32::from_rgb(
                            (r as u16 + 70).min(255) as u8,
                            (g as u16 + 70).min(255) as u8,
                            (b as u16 + 70).min(255) as u8,
                        )
                    } else {
                        Color32::from_rgb(r, g, b)
                    };

                    // Top row: Icon badge + Arrow on right
                    let badge_rect = Rect::from_min_size(pos2(inner.left() + 18.0, inner.top() + 16.0), vec2(36.0, 36.0));
                    p.rect_filled(badge_rect, CornerRadius::same(8), badge_bg);
                    let (sc, ang, sh) = icon_motion_transform(cui.ctx(), card_id.with("ic"), hovered, spec.motion);
                    paint_icon_transformed(p, badge_rect.center(), 18.0, spec.icon, badge_fg, 1.7, sc, ang, sh);

                    // Hover arrow nudge
                    let (_, _, arrow_shift) = icon_motion_transform(
                        cui.ctx(),
                        card_id.with("arr"),
                        hovered,
                        IconMotion::NudgeRight,
                    );
                    let arrow_col = if hovered { pal.accent_text } else { pal.text_tertiary };
                    paint_icon_transformed(
                        p,
                        pos2(inner.right() - 22.0, badge_rect.center().y),
                        12.0,
                        IconKind::ChevronRight,
                        arrow_col,
                        1.6,
                        1.0,
                        0.0,
                        arrow_shift,
                    );

                    // Title & concise subtitle
                    p.text(
                        pos2(inner.left() + 18.0, inner.top() + 68.0),
                        Align2::LEFT_CENTER,
                        spec.title,
                        FontId::proportional(14.5),
                        pal.text_primary,
                    );
                    p.text(
                        pos2(inner.left() + 18.0, inner.top() + 90.0),
                        Align2::LEFT_CENTER,
                        spec.subtitle,
                        FontId::proportional(11.5),
                        pal.text_secondary,
                    );
                });

                if resp.clicked() {
                    navigate_to = Some(spec.tab);
                }
            }
        });
        ui.add_space(gap);
    }

    navigate_to
}
