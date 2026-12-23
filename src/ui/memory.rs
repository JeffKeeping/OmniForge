use crate::core::mem_reduct::{
    MemoryCleanOptions, MemoryHistoryStore, MemorySnapshot, ProcessMemoryItem,
};
use crate::core::system::format_bytes;
use crate::ui::icons::{paint_icon, IconKind, IconMotion};
use crate::ui::theme::FluentPalette;
use crate::ui::widgets::{
    win_btn, win_btn_accent, win_card, win_checkbox, win_progress_bar, win_toggle_switch,
};
use egui::{pos2, vec2, Align, Color32, CornerRadius, FontId, Frame, Id, Margin, Sense, Stroke, Ui};

pub enum MemoryAction {
    None,
    Refresh,
    CleanMemory(MemoryCleanOptions),
    TrimProcess { pid: u32, name: String },
    ClearHistory,
    EnableAdmin,
}

pub struct MemoryViewState {
    pub snapshot: Option<MemorySnapshot>,
    pub processes: Vec<ProcessMemoryItem>,
    pub history: MemoryHistoryStore,
    pub options: MemoryCleanOptions,
    pub auto_threshold_enabled: bool,
    pub auto_threshold_pct: u32,
    pub auto_interval_enabled: bool,
    pub auto_interval_mins: u32,
    pub last_auto_check_at: f64,
    pub last_interval_clean_at: f64,
    pub cleaning: bool,
    pub loading: bool,
    pub loaded_once: bool,
}

impl Default for MemoryViewState {
    fn default() -> Self {
        Self {
            snapshot: None,
            processes: Vec::new(),
            history: MemoryHistoryStore::default(),
            options: MemoryCleanOptions {
                working_sets: true,
                system_file_cache: true,
                standby_list: true,
                standby_list_low: false,
                modified_page_list: true,
                combine_memory_lists: true,
            },
            auto_threshold_enabled: false,
            auto_threshold_pct: 80,
            auto_interval_enabled: false,
            auto_interval_mins: 30,
            last_auto_check_at: 0.0,
            last_interval_clean_at: 0.0,
            cleaning: false,
            loading: false,
            loaded_once: false,
        }
    }
}

pub fn render_memory(
    ui: &mut Ui,
    pal: &FluentPalette,
    state: &mut MemoryViewState,
    is_elevated: bool,
) -> MemoryAction {
    let mut action = MemoryAction::None;

    // Header
    ui.horizontal(|ui| {
        ui.label(
            egui::RichText::new("内存优化")
                .size(22.0)
                .strong()
                .color(pal.text_primary),
        );
        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
            if win_btn_accent(
                ui,
                pal,
                "mem_clean_btn",
                Some((IconKind::Sparkles, IconMotion::Pop)),
                if state.cleaning { "清理中..." } else { "清理内存" },
                !state.cleaning,
            )
            .clicked()
            {
                action = MemoryAction::CleanMemory(state.options.clone());
            }
            if win_btn(
                ui,
                pal,
                "mem_refresh_btn",
                Some((IconKind::Refresh, IconMotion::Spin)),
                if state.loading { "刷新中..." } else { "刷新" },
            )
            .clicked()
                && !state.loading
            {
                action = MemoryAction::Refresh;
            }
        });
    });

    ui.add_space(10.0);

    // Admin prompt banner if not elevated
    if !is_elevated {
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
                        egui::RichText::new("释放系统文件缓存、备用内存列表与合并内存页需要管理员权限")
                            .size(12.0)
                            .color(pal.text_primary),
                    );
                    ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                        if win_btn_accent(
                            ui,
                            pal,
                            "mem_admin_btn",
                            Some((IconKind::ShieldCheck, IconMotion::Pop)),
                            "开启管理员权限",
                            true,
                        )
                        .clicked()
                        {
                            action = MemoryAction::EnableAdmin;
                        }
                    });
                });
            });
        ui.add_space(10.0);
    }

    egui::ScrollArea::vertical()
        .id_salt("memory_view_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            // Static summary card (NO curve, NO default polling)
            if let Some(ref snap) = state.snapshot {
                win_card(ui, pal, Margin::symmetric(18, 14), |ui| {
                    ui.horizontal(|ui| {
                        let (ir, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
                        paint_icon(ui.painter(), ir.center(), 15.0, IconKind::Memory, pal.accent_text, 1.6);
                        ui.add_space(4.0);
                        ui.label(
                            egui::RichText::new("物理内存")
                                .size(13.5)
                                .strong()
                                .color(pal.text_primary),
                        );
                        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                            ui.label(
                                egui::RichText::new(format!(
                                    "{} / {}",
                                    format_bytes(snap.phys_used_bytes),
                                    format_bytes(snap.phys_total_bytes)
                                ))
                                .size(12.0)
                                .monospace()
                                .color(pal.text_secondary),
                            );
                            ui.add_space(8.0);
                            let pct_col = if snap.phys_percent >= 85.0 {
                                pal.danger
                            } else if snap.phys_percent >= 70.0 {
                                pal.warning
                            } else {
                                pal.text_primary
                            };
                            ui.label(
                                egui::RichText::new(format!("{:.0}%", snap.phys_percent))
                                    .size(24.0)
                                    .strong()
                                    .color(pct_col),
                            );
                        });
                    });

                    ui.add_space(12.0);
                    let col_w = ((ui.available_width() - 28.0) / 3.0).floor().max(150.0);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 14.0;

                        // Col 1: Physical RAM
                        ui.allocate_ui_with_layout(
                            vec2(col_w, 34.0),
                            egui::Layout::top_down(Align::LEFT),
                            |ui| {
                                ui.horizontal(|ui| {
                                    ui.label(egui::RichText::new("物理内存").size(11.5).color(pal.text_secondary));
                                    ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                                        ui.label(
                                            egui::RichText::new(format!("可用 {}", format_bytes(snap.phys_free_bytes)))
                                                .size(11.5)
                                                .monospace()
                                                .color(pal.text_primary),
                                        );
                                    });
                                });
                                ui.add_space(4.0);
                                win_progress_bar(
                                    ui,
                                    pal,
                                    Id::new("mem_pb_phys"),
                                    (snap.phys_percent / 100.0) as f32,
                                    pal.accent,
                                );
                            },
                        );

                        // Col 2: Commit Virtual Memory
                        ui.allocate_ui_with_layout(
                            vec2(col_w, 34.0),
                            egui::Layout::top_down(Align::LEFT),
                            |ui| {
                                ui.horizontal(|ui| {
                                    ui.label(egui::RichText::new("提交虚拟内存").size(11.5).color(pal.text_secondary));
                                    ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                                        ui.label(
                                            egui::RichText::new(format!(
                                                "{} / {}",
                                                format_bytes(snap.page_used_bytes),
                                                format_bytes(snap.page_total_bytes)
                                            ))
                                            .size(11.5)
                                            .monospace()
                                            .color(pal.text_primary),
                                        );
                                    });
                                });
                                ui.add_space(4.0);
                                win_progress_bar(
                                    ui,
                                    pal,
                                    Id::new("mem_pb_page"),
                                    (snap.page_percent / 100.0) as f32,
                                    pal.accent,
                                );
                            },
                        );

                        // Col 3: System File Cache & OS counts
                        ui.allocate_ui_with_layout(
                            vec2(col_w, 34.0),
                            egui::Layout::top_down(Align::LEFT),
                            |ui| {
                                ui.horizontal(|ui| {
                                    ui.label(egui::RichText::new("系统文件缓存").size(11.5).color(pal.text_secondary));
                                    ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                                        ui.label(
                                            egui::RichText::new(format_bytes(snap.system_cache_bytes))
                                                .size(11.5)
                                                .monospace()
                                                .color(pal.text_primary),
                                        );
                                    });
                                });
                                ui.add_space(4.0);
                                ui.horizontal(|ui| {
                                    ui.label(
                                        egui::RichText::new(format!(
                                            "进程 {}   线程 {}   句柄 {}",
                                            snap.process_count, snap.thread_count, snap.handle_count
                                        ))
                                        .size(11.0)
                                        .color(pal.text_tertiary),
                                    );
                                });
                            },
                        );
                    });
                });
            }

            ui.add_space(10.0);

            // Middle 2-column grid: Left = Cleaning Regions, Right = Auto-Clean + Cleaning History
            let gap = 12.0;
            let half_w = ((ui.available_width() - gap) * 0.5).floor().max(260.0);
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = gap;

                // Left: 6 Cleaning Regions
                ui.allocate_ui_with_layout(
                    vec2(half_w, 250.0),
                    egui::Layout::top_down(Align::LEFT),
                    |ui| {
                        win_card(ui, pal, Margin::symmetric(16, 14), |ui| {
                            ui.set_min_width(half_w - 34.0);
                            ui.label(
                                egui::RichText::new("清理区域")
                                    .size(13.0)
                                    .strong()
                                    .color(pal.text_primary),
                            );
                            ui.add_space(10.0);

                            region_row(ui, pal, "工作集", false, &mut state.options.working_sets);
                            region_row(ui, pal, "系统文件缓存", true, &mut state.options.system_file_cache);
                            region_row(ui, pal, "备用内存列表", true, &mut state.options.standby_list);
                            region_row(ui, pal, "低优先级备用列表", true, &mut state.options.standby_list_low);
                            region_row(ui, pal, "已修改页列表", true, &mut state.options.modified_page_list);
                            region_row(ui, pal, "内存页合并", true, &mut state.options.combine_memory_lists);
                        });
                    },
                );

                // Right: Auto-Clean + Persistent History
                ui.allocate_ui_with_layout(
                    vec2(half_w, 250.0),
                    egui::Layout::top_down(Align::LEFT),
                    |ui| {
                        win_card(ui, pal, Margin::symmetric(16, 12), |ui| {
                            ui.set_min_width(half_w - 34.0);
                            ui.horizontal(|ui| {
                                ui.label(
                                    egui::RichText::new(format!(
                                        "超阈值自动清理 ({}%)",
                                        state.auto_threshold_pct
                                    ))
                                    .size(12.5)
                                    .color(pal.text_primary),
                                );
                                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                                    win_toggle_switch(
                                        ui,
                                        pal,
                                        Id::new("mem_sw_thresh"),
                                        &mut state.auto_threshold_enabled,
                                    );
                                });
                            });
                            ui.add_space(4.0);
                            ui.spacing_mut().slider_width = (half_w - 50.0).max(140.0);
                            ui.add(
                                egui::Slider::new(&mut state.auto_threshold_pct, 60..=95)
                                    .show_value(false),
                            );
                            ui.add_space(8.0);
                            ui.horizontal(|ui| {
                                ui.label(
                                    egui::RichText::new("定时清理")
                                        .size(12.5)
                                        .color(pal.text_primary),
                                );
                                ui.add_space(6.0);
                                for mins in [15u32, 30, 60] {
                                    let active = state.auto_interval_mins == mins;
                                    let (r, resp) =
                                        ui.allocate_exact_size(vec2(38.0, 24.0), Sense::click());
                                    let bg = if active {
                                        pal.accent
                                    } else if resp.hovered() {
                                        pal.control_bg_hover
                                    } else {
                                        pal.control_bg
                                    };
                                    let fg = if active { pal.accent_on } else { pal.text_primary };
                                    ui.painter().rect(
                                        r,
                                        CornerRadius::same(4),
                                        bg,
                                        Stroke::new(1.0, if active { pal.accent } else { pal.control_border }),
                                        egui::StrokeKind::Inside,
                                    );
                                    ui.painter().text(
                                        r.center(),
                                        egui::Align2::CENTER_CENTER,
                                        format!("{}m", mins),
                                        FontId::proportional(11.5),
                                        fg,
                                    );
                                    if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                        state.auto_interval_mins = mins;
                                    }
                                }
                                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                                    win_toggle_switch(
                                        ui,
                                        pal,
                                        Id::new("mem_sw_interval"),
                                        &mut state.auto_interval_enabled,
                                    );
                                });
                            });
                        });

                        ui.add_space(10.0);

                        // Persistent Cleaning History Card
                        win_card(ui, pal, Margin::symmetric(16, 12), |ui| {
                            ui.set_min_width(half_w - 34.0);
                            ui.horizontal(|ui| {
                                ui.label(
                                    egui::RichText::new("清理记录")
                                        .size(13.0)
                                        .strong()
                                        .color(pal.text_primary),
                                );
                                if state.history.total_freed_bytes > 0 {
                                    ui.label(
                                        egui::RichText::new(format!(
                                            "累计释放 {}",
                                            format_bytes(state.history.total_freed_bytes)
                                        ))
                                        .size(11.5)
                                        .color(pal.success),
                                    );
                                }
                                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                                    if !state.history.logs.is_empty() {
                                        let r = ui.add(
                                            egui::Label::new(
                                                egui::RichText::new("清空")
                                                    .size(11.5)
                                                    .color(pal.text_secondary),
                                            )
                                            .sense(Sense::click()),
                                        );
                                        if r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                            action = MemoryAction::ClearHistory;
                                        }
                                    }
                                });
                            });
                            ui.add_space(8.0);
                            if state.history.logs.is_empty() {
                                ui.vertical_centered(|ui| {
                                    ui.add_space(16.0);
                                    ui.label(
                                        egui::RichText::new("暂无记录")
                                            .size(12.0)
                                            .color(pal.text_tertiary),
                                    );
                                    ui.add_space(16.0);
                                });
                            } else {
                                egui::ScrollArea::vertical()
                                    .id_salt("mem_hist_scroll")
                                    .max_height(88.0)
                                    .show(ui, |ui| {
                                        for entry in state.history.logs.iter().take(12) {
                                            ui.horizontal(|ui| {
                                                let freed_u = entry.freed_bytes.max(0) as u64;
                                                ui.label(
                                                    egui::RichText::new(format!(
                                                        "-{}",
                                                        format_bytes(freed_u)
                                                    ))
                                                    .size(12.0)
                                                    .monospace()
                                                    .strong()
                                                    .color(pal.success),
                                                );
                                                ui.label(
                                                    egui::RichText::new(format!(
                                                        "{:.0}% -> {:.0}%",
                                                        entry.before_percent, entry.after_percent
                                                    ))
                                                    .size(11.5)
                                                    .color(pal.text_secondary),
                                                );
                                                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                                                    ui.label(
                                                        egui::RichText::new(&entry.timestamp)
                                                            .size(11.0)
                                                            .monospace()
                                                            .color(pal.text_tertiary),
                                                    );
                                                });
                                            });
                                        }
                                    });
                            }
                        });
                    },
                );
            });

            ui.add_space(10.0);

            // Top 8 high-memory processes
            win_card(ui, pal, Margin::same(0), |ui| {
                Frame::new().inner_margin(Margin::symmetric(16, 10)).show(ui, |ui| {
                    ui.label(
                        egui::RichText::new("高占用进程")
                            .size(13.0)
                            .strong()
                            .color(pal.text_primary),
                    );
                });
                let w = ui.available_width();
                for (i, proc_item) in state.processes.iter().enumerate() {
                    let (r, resp) = ui.allocate_exact_size(vec2(w, 36.0), Sense::hover());
                    if resp.hovered() {
                        ui.painter().rect_filled(r, 0.0, pal.subtle_hover);
                    }
                    ui.painter().line_segment(
                        [pos2(r.left() + 14.0, r.top()), pos2(r.right() - 14.0, r.top())],
                        Stroke::new(1.0, pal.divider),
                    );
                    ui.painter().text(
                        pos2(r.left() + 16.0, r.center().y),
                        egui::Align2::LEFT_CENTER,
                        &proc_item.name,
                        FontId::proportional(12.5),
                        pal.text_primary,
                    );
                    ui.painter().text(
                        pos2(r.left() + 210.0, r.center().y),
                        egui::Align2::LEFT_CENTER,
                        format!("PID {}", proc_item.pid),
                        FontId::monospace(11.0),
                        pal.text_tertiary,
                    );
                    ui.painter().text(
                        pos2(r.right() - 88.0, r.center().y),
                        egui::Align2::RIGHT_CENTER,
                        format_bytes(proc_item.working_set_bytes),
                        FontId::monospace(12.0),
                        pal.text_primary,
                    );

                    // Release button
                    let btn_rect = egui::Rect::from_center_size(
                        pos2(r.right() - 42.0, r.center().y),
                        vec2(52.0, 24.0),
                    );
                    let bresp = ui.interact(
                        btn_rect,
                        ui.make_persistent_id(("mem_trim", proc_item.pid, i)),
                        Sense::click(),
                    );
                    ui.painter().rect(
                        btn_rect,
                        CornerRadius::same(4),
                        if bresp.hovered() {
                            pal.control_bg_hover
                        } else {
                            pal.control_bg
                        },
                        Stroke::new(1.0, pal.control_border),
                        egui::StrokeKind::Inside,
                    );
                    ui.painter().text(
                        btn_rect.center(),
                        egui::Align2::CENTER_CENTER,
                        "释放",
                        FontId::proportional(11.5),
                        pal.text_primary,
                    );
                    if bresp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        action = MemoryAction::TrimProcess {
                            pid: proc_item.pid,
                            name: proc_item.name.clone(),
                        };
                    }
                }
            });
        });

    action
}

fn region_row(ui: &mut Ui, pal: &FluentPalette, label: &str, needs_admin: bool, checked: &mut bool) {
    ui.horizontal(|ui| {
        win_checkbox(ui, pal, checked);
        ui.add_space(6.0);
        ui.label(egui::RichText::new(label).size(12.5).color(pal.text_primary));
        if needs_admin {
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                let (sr, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                paint_icon(ui.painter(), sr.center(), 12.0, IconKind::Shield, pal.warning, 1.4);
            });
        }
    });
    ui.add_space(6.0);
}
