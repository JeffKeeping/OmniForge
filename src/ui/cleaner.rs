use crate::core::cleaner::{builtin_rules, CleanExecutionReport, CleanupRule, RuleScanResult};
use crate::core::system::format_bytes;
use crate::ui::icons::{paint_icon, IconKind, IconMotion};
use crate::ui::theme::FluentPalette;
use crate::ui::widgets::{win_btn, win_btn_accent, win_card, win_checkbox};
use egui::{pos2, vec2, Align, Color32, CornerRadius, FontId, Frame, Margin, Rect, Sense, Stroke, Ui};
use std::collections::{HashMap, HashSet};

pub enum CleanerAction {
    None,
    ScanAll,
    CleanSelected(Vec<String>),
}

pub struct CleanerViewState {
    pub rules: Vec<CleanupRule>,
    pub active_group: String,
    pub selected: HashSet<String>,
    pub scan_results: HashMap<String, RuleScanResult>,
    pub expanded: HashSet<String>,
    pub scanning: bool,
    pub cleaning: bool,
    pub last_report: Option<CleanExecutionReport>,
}

impl Default for CleanerViewState {
    fn default() -> Self {
        let rules = builtin_rules();
        let mut selected = HashSet::new();
        for r in &rules {
            if r.level >= 2 {
                selected.insert(r.id.clone());
            }
        }
        Self {
            rules,
            active_group: "全部".to_string(),
            selected,
            scan_results: HashMap::new(),
            expanded: HashSet::new(),
            scanning: false,
            cleaning: false,
            last_report: None,
        }
    }
}

impl CleanerViewState {
    pub fn apply_scan_results(&mut self, results: Vec<RuleScanResult>) {
        self.scanning = false;
        self.scan_results.clear();
        for r in results {
            self.scan_results.insert(r.rule_id.clone(), r);
        }
    }

    /// After cleaning completes: uncheck cleaned items & zero out their scanned bytes without auto-rescanning.
    pub fn apply_clean_report(&mut self, report: CleanExecutionReport) {
        self.cleaning = false;
        for item in &report.items {
            self.selected.remove(&item.rule_id);
            if let Some(res) = self.scan_results.get_mut(&item.rule_id) {
                res.reclaimable_bytes = res.reclaimable_bytes.saturating_sub(item.freed_bytes);
                res.file_count = res.file_count.saturating_sub(item.deleted_files);
                if res.reclaimable_bytes == 0 {
                    res.samples.clear();
                }
                res.status = "cleaned".to_string();
                res.note = format!("已释放 {}", format_bytes(item.freed_bytes));
            }
        }
        self.last_report = Some(report);
    }

    pub fn selected_reclaimable_bytes(&self) -> u64 {
        self.selected
            .iter()
            .filter_map(|id| self.scan_results.get(id))
            .map(|r| r.reclaimable_bytes)
            .sum()
    }

    pub fn total_reclaimable_bytes(&self) -> u64 {
        self.scan_results.values().map(|r| r.reclaimable_bytes).sum()
    }
}

pub fn render_cleaner(
    ui: &mut Ui,
    pal: &FluentPalette,
    state: &mut CleanerViewState,
    is_elevated: bool,
) -> CleanerAction {
    let mut action = CleanerAction::None;

    // Header bar
    ui.horizontal(|ui| {
        ui.label(
            egui::RichText::new("空间清理")
                .size(22.0)
                .strong()
                .color(pal.text_primary),
        );
        if !state.scan_results.is_empty() {
            ui.add_space(6.0);
            ui.label(
                egui::RichText::new(format!("可释放 {}", format_bytes(state.total_reclaimable_bytes())))
                    .size(12.5)
                    .color(pal.accent_text),
            );
        }
        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
            let can_clean = !state.scanning && !state.cleaning && !state.selected.is_empty();
            let clean_label = if state.cleaning {
                "清理中...".to_string()
            } else {
                format!("清理已选 ({})", state.selected.len())
            };
            if win_btn_accent(
                ui,
                pal,
                "cl_clean",
                Some((IconKind::Sparkles, IconMotion::Pop)),
                &clean_label,
                can_clean,
            )
            .clicked()
            {
                let ids: Vec<String> = state.selected.iter().cloned().collect();
                action = CleanerAction::CleanSelected(ids);
            }

            let scan_label = if state.scanning { "扫描中..." } else { "扫描" };
            if win_btn(
                ui,
                pal,
                "cl_scan",
                Some((IconKind::Scan, IconMotion::Pop)),
                scan_label,
            )
            .clicked()
                && !state.scanning
                && !state.cleaning
            {
                action = CleanerAction::ScanAll;
            }
        });
    });

    if let Some(ref rep) = state.last_report {
        ui.add_space(8.0);
        Frame::new()
            .fill(Color32::from_rgba_unmultiplied(pal.success.r(), pal.success.g(), pal.success.b(), 20))
            .stroke(Stroke::new(1.0, Color32::from_rgba_unmultiplied(pal.success.r(), pal.success.g(), pal.success.b(), 70)))
            .corner_radius(CornerRadius::same(6))
            .inner_margin(Margin::symmetric(12, 7))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let (ir, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                    paint_icon(ui.painter(), ir.center(), 13.0, IconKind::CheckCircle, pal.success, 1.6);
                    ui.label(
                        egui::RichText::new(format!(
                            "上次清理释放 {} · 删除 {} 项 · 耗时 {:.2}s",
                            format_bytes(rep.total_freed_bytes),
                            rep.total_deleted_files,
                            rep.elapsed_ms as f64 / 1000.0
                        ))
                        .size(12.0)
                        .color(pal.text_primary),
                    );
                });
            });
    }

    ui.add_space(10.0);

    // Collect groups in stable order
    let mut groups: Vec<String> = vec!["全部".to_string()];
    for r in &state.rules {
        if !groups.contains(&r.group) {
            groups.push(r.group.clone());
        }
    }

    // Split layout: left category rail (156px) + right rules list
    let avail = ui.available_size();
    let rail_w = 152.0;
    let body_h = (avail.y - 44.0).max(200.0);

    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 12.0;

        // Left category rail
        ui.allocate_ui_with_layout(
            vec2(rail_w, body_h),
            egui::Layout::top_down(Align::LEFT),
            |ui| {
                win_card(ui, pal, Margin::symmetric(6, 6), |ui| {
                    ui.set_min_size(vec2(rail_w - 14.0, body_h - 14.0));
                    for g in &groups {
                        let count = if g == "全部" {
                            state.rules.len()
                        } else {
                            state.rules.iter().filter(|r| &r.group == g).count()
                        };
                        let active = &state.active_group == g;
                        let (rect, resp) =
                            ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::click());
                        if active {
                            ui.painter().rect_filled(rect, CornerRadius::same(5), pal.subtle_active);
                            let pill = Rect::from_center_size(
                                pos2(rect.left() + 2.5, rect.center().y),
                                vec2(3.0, 14.0),
                            );
                            ui.painter().rect_filled(pill, CornerRadius::same(2), pal.accent);
                        } else if resp.hovered() {
                            ui.painter().rect_filled(rect, CornerRadius::same(5), pal.subtle_hover);
                        }
                        ui.painter().text(
                            pos2(rect.left() + 12.0, rect.center().y),
                            egui::Align2::LEFT_CENTER,
                            g,
                            FontId::proportional(12.5),
                            if active { pal.text_primary } else { pal.text_secondary },
                        );
                        ui.painter().text(
                            pos2(rect.right() - 10.0, rect.center().y),
                            egui::Align2::RIGHT_CENTER,
                            count.to_string(),
                            FontId::proportional(11.0),
                            pal.text_tertiary,
                        );
                        if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                            state.active_group = g.clone();
                        }
                    }
                });
            },
        );

        // Right rules list
        let right_w = (avail.x - rail_w - 12.0).max(300.0);
        ui.allocate_ui_with_layout(
            vec2(right_w, body_h),
            egui::Layout::top_down(Align::LEFT),
            |ui| {
                win_card(ui, pal, Margin::same(0), |ui| {
                    ui.set_min_size(vec2(right_w - 2.0, body_h - 2.0));
                    egui::ScrollArea::vertical()
                        .id_salt("cleaner_rules_scroll")
                        .auto_shrink([false, false])
                        .max_height(body_h - 4.0)
                        .show(ui, |ui| {
                            let visible_indices: Vec<usize> = state
                                .rules
                                .iter()
                                .enumerate()
                                .filter(|(_, r)| state.active_group == "全部" || r.group == state.active_group)
                                .map(|(i, _)| i)
                                .collect();

                            for (pos, idx) in visible_indices.iter().enumerate() {
                                let rule = state.rules[*idx].clone();
                                let res = state.scan_results.get(&rule.id).cloned();
                                let mut checked = state.selected.contains(&rule.id);
                                let expanded = state.expanded.contains(&rule.id);

                                Frame::new()
                                    .inner_margin(Margin::symmetric(14, 10))
                                    .show(ui, |ui| {
                                        ui.horizontal(|ui| {
                                            if win_checkbox(ui, pal, &mut checked) {
                                                if checked {
                                                    state.selected.insert(rule.id.clone());
                                                } else {
                                                    state.selected.remove(&rule.id);
                                                }
                                            }
                                            ui.add_space(6.0);
                                            ui.vertical(|ui| {
                                                ui.horizontal(|ui| {
                                                    ui.label(
                                                        egui::RichText::new(&rule.name)
                                                            .size(13.0)
                                                            .color(pal.text_primary),
                                                    );
                                                    let (badge_txt, badge_col) = match rule.level {
                                                        3 => ("安全", pal.success),
                                                        2 => ("推荐", pal.accent_text),
                                                        _ => ("进阶", pal.warning),
                                                    };
                                                    Frame::new()
                                                        .fill(Color32::from_rgba_unmultiplied(
                                                            badge_col.r(),
                                                            badge_col.g(),
                                                            badge_col.b(),
                                                            24,
                                                        ))
                                                        .corner_radius(CornerRadius::same(4))
                                                        .inner_margin(Margin::symmetric(5, 1))
                                                        .show(ui, |ui| {
                                                            ui.label(
                                                                egui::RichText::new(badge_txt)
                                                                    .size(10.5)
                                                                    .color(badge_col),
                                                            );
                                                        });
                                                    if rule.requires_admin && !is_elevated {
                                                        let (sr, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                                                        paint_icon(ui.painter(), sr.center(), 12.0, IconKind::Shield, pal.warning, 1.5);
                                                    }
                                                });
                                                ui.label(
                                                    egui::RichText::new(&rule.description)
                                                        .size(11.5)
                                                        .color(pal.text_tertiary),
                                                );
                                            });

                                            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                                                let has_samples = res
                                                    .as_ref()
                                                    .map(|r| !r.samples.is_empty())
                                                    .unwrap_or(false);
                                                if has_samples {
                                                    let (cr, cresp) = ui.allocate_exact_size(vec2(24.0, 24.0), Sense::click());
                                                    if cresp.hovered() {
                                                        ui.painter().rect_filled(cr, 4.0, pal.subtle_hover);
                                                    }
                                                    paint_icon(
                                                        ui.painter(),
                                                        cr.center(),
                                                        11.0,
                                                        if expanded { IconKind::ChevronDown } else { IconKind::ChevronRight },
                                                        pal.text_secondary,
                                                        1.5,
                                                    );
                                                    if cresp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                                        if expanded {
                                                            state.expanded.remove(&rule.id);
                                                        } else {
                                                            state.expanded.insert(rule.id.clone());
                                                        }
                                                    }
                                                }
                                                if let Some(ref r) = res {
                                                    let bytes_str = if r.status == "cleaned" {
                                                        r.note.clone()
                                                    } else if r.reclaimable_bytes > 0 {
                                                        format!(
                                                            "{} ({} 项)",
                                                            format_bytes(r.reclaimable_bytes),
                                                            r.file_count
                                                        )
                                                    } else if !r.note.is_empty() {
                                                        r.note.clone()
                                                    } else {
                                                        "0 B".to_string()
                                                    };
                                                    let col = if r.status == "cleaned" {
                                                        pal.success
                                                    } else if r.reclaimable_bytes > 0 {
                                                        pal.accent_text
                                                    } else {
                                                        pal.text_tertiary
                                                    };
                                                    ui.label(
                                                        egui::RichText::new(bytes_str)
                                                            .size(12.0)
                                                            .monospace()
                                                            .color(col),
                                                    );
                                                } else {
                                                    ui.label(
                                                        egui::RichText::new("待扫描")
                                                            .size(11.5)
                                                            .color(pal.text_tertiary),
                                                    );
                                                }
                                            });
                                        });

                                        if expanded {
                                            if let Some(ref r) = res {
                                                ui.add_space(6.0);
                                                Frame::new()
                                                    .fill(pal.subtle_hover)
                                                    .corner_radius(CornerRadius::same(5))
                                                    .inner_margin(Margin::symmetric(10, 6))
                                                    .show(ui, |ui| {
                                                        for s in r.samples.iter().take(6) {
                                                            ui.horizontal(|ui| {
                                                                ui.label(
                                                                    egui::RichText::new(&s.path)
                                                                        .size(11.0)
                                                                        .monospace()
                                                                        .color(pal.text_secondary),
                                                                );
                                                                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                                                                    ui.label(
                                                                        egui::RichText::new(format_bytes(s.size_bytes))
                                                                            .size(11.0)
                                                                            .monospace()
                                                                            .color(pal.text_tertiary),
                                                                    );
                                                                });
                                                            });
                                                        }
                                                    });
                                            }
                                        }
                                    });

                                if pos + 1 < visible_indices.len() {
                                    let (dr, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
                                    ui.painter().line_segment(
                                        [pos2(dr.left() + 14.0, dr.top()), pos2(dr.right() - 14.0, dr.top())],
                                        Stroke::new(1.0, pal.divider),
                                    );
                                }
                            }
                        });
                });
            },
        );
    });

    // Bottom quick selection bar
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        if win_btn(ui, pal, "cl_sel_all", None, "全选").clicked() {
            for r in &state.rules {
                state.selected.insert(r.id.clone());
            }
        }
        if win_btn(ui, pal, "cl_sel_safe", None, "仅安全项").clicked() {
            state.selected.clear();
            for r in &state.rules {
                if r.level >= 2 {
                    state.selected.insert(r.id.clone());
                }
            }
        }
        if win_btn(ui, pal, "cl_sel_none", None, "取消全选").clicked() {
            state.selected.clear();
        }
        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
            ui.label(
                egui::RichText::new(format!(
                    "已勾选 {} / {} 项 · 预计释放 {}",
                    state.selected.len(),
                    state.rules.len(),
                    format_bytes(state.selected_reclaimable_bytes())
                ))
                .size(12.0)
                .color(pal.text_secondary),
            );
        });
    });

    action
}
