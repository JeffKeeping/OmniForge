use crate::core::disk_health::PhysicalDiskHealth;
use crate::core::system::{format_bytes, write_clipboard_text};
use crate::ui::icons::{paint_icon, IconKind, IconMotion};
use crate::ui::theme::FluentPalette;
use crate::ui::widgets::{win_btn, win_btn_accent, win_card};
use egui::{pos2, vec2, Align, Color32, CornerRadius, FontId, Frame, Margin, Sense, Stroke, Ui};

pub enum DiskHealthAction {
    None,
    Refresh,
    EnableAdmin,
    Toast(String),
}

#[derive(Default)]
pub struct DiskHealthViewState {
    pub disks: Vec<PhysicalDiskHealth>,
    pub selected_idx: usize,
    pub loading: bool,
    pub loaded_once: bool,
}

impl DiskHealthViewState {
    pub fn apply_disks(&mut self, disks: Vec<PhysicalDiskHealth>) {
        self.disks = disks;
        self.loading = false;
        self.loaded_once = true;
        if self.selected_idx >= self.disks.len() {
            self.selected_idx = 0;
        }
    }
}

pub fn render_disk_health(
    ui: &mut Ui,
    pal: &FluentPalette,
    state: &mut DiskHealthViewState,
    is_elevated: bool,
) -> DiskHealthAction {
    let mut action = DiskHealthAction::None;

    // Header
    ui.horizontal(|ui| {
        ui.label(
            egui::RichText::new("磁盘健康")
                .size(22.0)
                .strong()
                .color(pal.text_primary),
        );
        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
            if win_btn(
                ui,
                pal,
                "dh_refresh",
                Some((IconKind::Refresh, IconMotion::Spin)),
                if state.loading { "检测中..." } else { "刷新" },
            )
            .clicked()
                && !state.loading
            {
                action = DiskHealthAction::Refresh;
            }
            if let Some(d) = state.disks.get(state.selected_idx) {
                if win_btn(
                    ui,
                    pal,
                    "dh_copy",
                    Some((IconKind::Copy, IconMotion::Pop)),
                    "复制报告",
                )
                .clicked()
                {
                    let report = build_disk_report(d);
                    let _ = write_clipboard_text(&report);
                    action = DiskHealthAction::Toast("磁盘 S.M.A.R.T. 体检报告已复制".to_string());
                }
            }
        });
    });

    ui.add_space(10.0);

    // Admin prompt banner only if SMART attributes could not be read without elevation
    let needs_admin = !is_elevated
        && state
            .disks
            .get(state.selected_idx)
            .map(|d| !d.smart_available || d.attributes.is_empty())
            .unwrap_or(false);
    if needs_admin {
        Frame::new()
            .fill(Color32::from_rgba_unmultiplied(pal.warning.r(), pal.warning.g(), pal.warning.b(), 20))
            .stroke(Stroke::new(1.0, Color32::from_rgba_unmultiplied(pal.warning.r(), pal.warning.g(), pal.warning.b(), 72)))
            .corner_radius(CornerRadius::same(6))
            .inner_margin(Margin::symmetric(14, 8))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let (ir, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                    paint_icon(ui.painter(), ir.center(), 13.0, IconKind::Shield, pal.warning, 1.5);
                    ui.label(
                        egui::RichText::new("读取底层 NVMe / SATA 完整 S.M.A.R.T. 数据需要管理员权限")
                            .size(12.0)
                            .color(pal.text_primary),
                    );
                    ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                        if win_btn_accent(
                            ui,
                            pal,
                            "dh_admin_btn",
                            Some((IconKind::ShieldCheck, IconMotion::Pop)),
                            "开启管理员权限",
                            true,
                        )
                        .clicked()
                        {
                            action = DiskHealthAction::EnableAdmin;
                        }
                    });
                });
            });
        ui.add_space(10.0);
    }

    if state.disks.is_empty() {
        win_card(ui, pal, Margin::same(28), |ui| {
            ui.vertical_centered(|ui| {
                ui.label(
                    egui::RichText::new(if state.loading {
                        "正在读取物理磁盘信息..."
                    } else {
                        "未检测到物理磁盘"
                    })
                    .size(13.5)
                    .color(pal.text_secondary),
                );
            });
        });
        return action;
    }

    // Physical disk selector strip
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
        for (idx, d) in state.disks.iter().enumerate() {
            let active = idx == state.selected_idx;
            let status_col = health_color(&d.health_status, pal);
            let letters = if d.drive_letters.is_empty() {
                format!("Disk {}", d.disk_index)
            } else {
                d.drive_letters.join(" ")
            };
            let title = format!("{}  {}", letters, truncate_str(&d.model, 24));
            let sub = format!(
                "{} · {}{}",
                d.media_type,
                format_bytes(d.capacity_bytes),
                d.temperature_c
                    .map(|t| format!(" · {}°C", t))
                    .unwrap_or_default()
            );

            let (rect, resp) = ui.allocate_exact_size(vec2(296.0, 52.0), Sense::click());
            let bg = if active {
                pal.card_bg_hover
            } else if resp.hovered() {
                pal.subtle_hover
            } else {
                pal.card_bg
            };
            let border = if active { pal.accent } else { pal.card_border };
            ui.painter().rect(
                rect,
                CornerRadius::same(7),
                bg,
                Stroke::new(if active { 1.5 } else { 1.0 }, border),
                egui::StrokeKind::Inside,
            );
            ui.painter()
                .circle_filled(pos2(rect.left() + 14.0, rect.top() + 19.0), 4.0, status_col);
            ui.painter().text(
                pos2(rect.left() + 26.0, rect.top() + 18.0),
                egui::Align2::LEFT_CENTER,
                title,
                FontId::proportional(12.5),
                pal.text_primary,
            );
            ui.painter().text(
                pos2(rect.left() + 26.0, rect.top() + 36.0),
                egui::Align2::LEFT_CENTER,
                sub,
                FontId::proportional(11.0),
                pal.text_secondary,
            );
            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                state.selected_idx = idx;
            }
        }
    });

    ui.add_space(12.0);
    let disk = state.disks[state.selected_idx].clone();

    egui::ScrollArea::vertical()
        .id_salt("disk_health_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            // 3 Hero metric cards
            let gap = 10.0;
            let card_w = ((ui.available_width() - gap * 2.0) / 3.0).floor().max(180.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                let h_col = health_color(&disk.health_status, pal);
                let h_txt = match disk.health_status.as_str() {
                    "good" => "良好",
                    "caution" => "警告",
                    "bad" => "危险",
                    _ => "未知",
                };
                let h_val = disk
                    .health_percent
                    .map(|p| format!("{} · {}%", h_txt, p))
                    .unwrap_or_else(|| h_txt.to_string());
                hero_card(ui, pal, card_w, IconKind::CheckCircle, "健康状态", &h_val, h_col);

                let t_val = disk
                    .temperature_c
                    .map(|t| format!("{} °C", t))
                    .unwrap_or_else(|| "—".to_string());
                let t_col = match disk.temperature_c {
                    Some(t) if t >= 65 => pal.danger,
                    Some(t) if t >= 52 => pal.warning,
                    Some(_) => pal.accent_text,
                    None => pal.text_tertiary,
                };
                hero_card(ui, pal, card_w, IconKind::Thermometer, "实时温度", &t_val, t_col);

                let p_val = disk
                    .power_on_hours
                    .map(|h| format!("{} 小时", h))
                    .unwrap_or_else(|| "—".to_string());
                hero_card(ui, pal, card_w, IconKind::Clock, "通电时间", &p_val, pal.text_primary);
            });

            ui.add_space(10.0);

            // Hardware spec grid (2 rows x 4 exact equal-width columns spanning 100% card width)
            let full_spec_w = ui.available_width();
            win_card(ui, pal, Margin::symmetric(16, 12), |ui| {
                let inner_w = (full_spec_w - 34.0).max(480.0);
                let specs = [
                    ("型号", disk.model.clone()),
                    ("固件版本", non_empty(&disk.firmware)),
                    ("序列号", non_empty(&disk.serial)),
                    ("接口 / 介质", format!("{} · {}", disk.interface_type, disk.media_type)),
                    ("物理容量", format_bytes(disk.capacity_bytes)),
                    (
                        "通电次数",
                        disk.power_cycles
                            .map(|c| format!("{} 次", c))
                            .unwrap_or_else(|| "—".into()),
                    ),
                    (
                        "累计读取 / 写入",
                        match (disk.host_reads_gb, disk.host_writes_gb) {
                            (Some(r), Some(w)) => format!("{:.0} GB / {:.0} GB", r, w),
                            (None, Some(w)) => format!("— / {:.0} GB", w),
                            _ => "—".into(),
                        },
                    ),
                    (
                        "日均写入 / 异常断电",
                        format!(
                            "{} / {}",
                            disk.avg_daily_write_gb
                                .map(|g| format!("{:.1} GB", g))
                                .unwrap_or_else(|| "—".into()),
                            disk.unsafe_shutdowns
                                .map(|u| format!("{} 次", u))
                                .unwrap_or_else(|| "—".into())
                        ),
                    ),
                ];

                let col_w = inner_w / 4.0;
                for (ri, row) in specs.chunks(4).enumerate() {
                    let (row_rect, _) = ui.allocate_exact_size(vec2(inner_w, 40.0), Sense::hover());
                    for (ci, (k, v)) in row.iter().enumerate() {
                        let x = row_rect.left() + ci as f32 * col_w;
                        let max_chars = ((col_w - 16.0) / 7.2).max(12.0) as usize;
                        ui.painter().text(
                            pos2(x, row_rect.top() + 9.0),
                            egui::Align2::LEFT_CENTER,
                            *k,
                            FontId::proportional(11.0),
                            pal.text_tertiary,
                        );
                        ui.painter().text(
                            pos2(x, row_rect.top() + 27.0),
                            egui::Align2::LEFT_CENTER,
                            truncate_str(v, max_chars),
                            FontId::proportional(12.5),
                            pal.text_primary,
                        );
                    }
                    if ri == 0 {
                        ui.add_space(6.0);
                    }
                }
            });

            ui.add_space(10.0);

            // SMART Attributes Table
            win_card(ui, pal, Margin::same(0), |ui| {
                // Table header
                let hdr_w = ui.available_width();
                let (hrect, _) = ui.allocate_exact_size(vec2(hdr_w, 32.0), Sense::hover());
                ui.painter().rect_filled(
                    hrect,
                    CornerRadius {
                        nw: 8,
                        ne: 8,
                        sw: 0,
                        se: 0,
                    },
                    pal.table_head_bg,
                );
                let cols = [
                    (hrect.left() + 14.0, "ID"),
                    (hrect.left() + 68.0, "S.M.A.R.T. 属性"),
                    (hrect.right() - 320.0, "当前 / 最差 / 阈值"),
                    (hrect.right() - 168.0, "原始值"),
                ];
                for (x, title) in cols {
                    ui.painter().text(
                        pos2(x, hrect.center().y),
                        egui::Align2::LEFT_CENTER,
                        title,
                        FontId::proportional(11.5),
                        pal.text_secondary,
                    );
                }

                if disk.attributes.is_empty() {
                    Frame::new().inner_margin(Margin::same(20)).show(ui, |ui| {
                        ui.label(
                            egui::RichText::new("当前磁盘未返回 S.M.A.R.T. 详细属性")
                                .size(12.5)
                                .color(pal.text_tertiary),
                        );
                    });
                } else {
                    for (i, attr) in disk.attributes.iter().enumerate() {
                        let (r, resp) = ui.allocate_exact_size(vec2(hdr_w, 32.0), Sense::hover());
                        if resp.hovered() {
                            ui.painter().rect_filled(r, 0.0, pal.subtle_hover);
                        }
                        let st_col = health_color(&attr.status, pal);
                        ui.painter()
                            .circle_filled(pos2(r.left() + 14.0, r.center().y), 3.5, st_col);
                        ui.painter().text(
                            pos2(r.left() + 26.0, r.center().y),
                            egui::Align2::LEFT_CENTER,
                            &attr.id,
                            FontId::monospace(11.5),
                            pal.text_tertiary,
                        );
                        ui.painter().text(
                            pos2(r.left() + 68.0, r.center().y),
                            egui::Align2::LEFT_CENTER,
                            &attr.name,
                            FontId::proportional(12.5),
                            pal.text_primary,
                        );
                        let cwt = format!(
                            "{} / {} / {}",
                            attr.current.map(|v| v.to_string()).unwrap_or_else(|| "—".into()),
                            attr.worst.map(|v| v.to_string()).unwrap_or_else(|| "—".into()),
                            attr.threshold.map(|v| v.to_string()).unwrap_or_else(|| "—".into()),
                        );
                        ui.painter().text(
                            pos2(r.right() - 320.0, r.center().y),
                            egui::Align2::LEFT_CENTER,
                            cwt,
                            FontId::monospace(11.5),
                            pal.text_secondary,
                        );
                        let val_display = if !attr.display_value.is_empty() {
                            &attr.display_value
                        } else {
                            &attr.raw_value
                        };
                        ui.painter().text(
                            pos2(r.right() - 168.0, r.center().y),
                            egui::Align2::LEFT_CENTER,
                            val_display,
                            FontId::monospace(11.5),
                            pal.text_primary,
                        );
                        if i + 1 < disk.attributes.len() {
                            ui.painter().line_segment(
                                [pos2(r.left() + 12.0, r.bottom()), pos2(r.right() - 12.0, r.bottom())],
                                Stroke::new(1.0, pal.divider),
                            );
                        }
                    }
                }
            });
        });

    action
}

fn hero_card(
    ui: &mut Ui,
    pal: &FluentPalette,
    width: f32,
    icon: IconKind,
    label: &str,
    value: &str,
    value_col: Color32,
) {
    let (rect, _) = ui.allocate_exact_size(vec2(width, 74.0), Sense::hover());
    ui.painter().rect(
        rect,
        CornerRadius::same(8),
        pal.card_bg,
        Stroke::new(1.0, pal.card_border),
        egui::StrokeKind::Inside,
    );
    paint_icon(
        ui.painter(),
        pos2(rect.left() + 24.0, rect.top() + 23.0),
        14.0,
        icon,
        value_col,
        1.6,
    );
    ui.painter().text(
        pos2(rect.left() + 40.0, rect.top() + 23.0),
        egui::Align2::LEFT_CENTER,
        label,
        FontId::proportional(12.0),
        pal.text_secondary,
    );
    ui.painter().text(
        pos2(rect.left() + 18.0, rect.top() + 52.0),
        egui::Align2::LEFT_CENTER,
        value,
        FontId::proportional(20.0),
        value_col,
    );
}

fn health_color(status: &str, pal: &FluentPalette) -> Color32 {
    match status {
        "good" => pal.success,
        "caution" => pal.warning,
        "bad" => pal.danger,
        _ => pal.text_tertiary,
    }
}

fn non_empty(s: &str) -> String {
    if s.trim().is_empty() {
        "—".to_string()
    } else {
        s.trim().to_string()
    }
}

fn truncate_str(s: &str, max_chars: usize) -> String {
    let chars: Vec<char> = s.chars().collect();
    if chars.len() <= max_chars {
        s.to_string()
    } else {
        let mut out: String = chars[..max_chars.saturating_sub(1)].iter().collect();
        out.push('…');
        out
    }
}

fn build_disk_report(d: &PhysicalDiskHealth) -> String {
    let mut lines = vec![
        format!("OmniForge 磁盘体检报告 - {}", d.model),
        format!(
            "接口/介质: {} / {} | 容量: {}",
            d.interface_type,
            d.media_type,
            format_bytes(d.capacity_bytes)
        ),
        format!("固件: {} | 序列号: {}", d.firmware, d.serial),
        format!(
            "健康: {} ({}%) | 温度: {} | 通电: {} 小时",
            d.health_status,
            d.health_percent.map(|v| v.to_string()).unwrap_or_else(|| "-".into()),
            d.temperature_c.map(|v| format!("{}°C", v)).unwrap_or_else(|| "-".into()),
            d.power_on_hours.map(|v| v.to_string()).unwrap_or_else(|| "-".into())
        ),
    ];
    for a in &d.attributes {
        lines.push(format!("[{}] {}: {}", a.id, a.name, a.display_value));
    }
    lines.join("\n")
}
