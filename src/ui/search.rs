use crate::core::indexer::{IndexStatus, SearchItem, SearchRequest, SearchResponse};
use crate::core::system::{
    format_bytes, format_timestamp, open_file_default, show_file_properties, trash_file,
    write_clipboard_text, DriveInfo,
};
use crate::ui::icons::{paint_icon, IconKind, IconMotion};
use crate::ui::theme::FluentPalette;
use crate::ui::widgets::{win_btn, win_card};
use egui::{
    pos2, vec2, Align, Color32, CornerRadius, FontId, Frame, Id, Margin, Pos2, Rect, Sense, Stroke,
    Ui,
};

pub enum SearchAction {
    None,
    ExecuteSearch(SearchRequest),
    RebuildIndex(Vec<String>),
    FileDeleted(String),
    Toast(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FilterChip {
    All,
    Folder,
    Doc,
    Image,
    Video,
    Archive,
    Exe,
}

impl FilterChip {
    fn label(self) -> &'static str {
        match self {
            FilterChip::All => "全部",
            FilterChip::Folder => "文件夹",
            FilterChip::Doc => "文档",
            FilterChip::Image => "图片",
            FilterChip::Video => "视频",
            FilterChip::Archive => "压缩包",
            FilterChip::Exe => "可执行",
        }
    }

    fn query_prefix(self) -> &'static str {
        match self {
            FilterChip::All => "",
            FilterChip::Folder => "folder: ",
            FilterChip::Doc => "ext:pdf;doc;docx;xls;xlsx;ppt;pptx;txt;md ",
            FilterChip::Image => "ext:png;jpg;jpeg;webp;gif;bmp;svg;ico ",
            FilterChip::Video => "ext:mp4;mkv;avi;mov;wmv;webm ",
            FilterChip::Archive => "ext:zip;7z;rar;tar;gz ",
            FilterChip::Exe => "ext:exe;msi;bat;cmd;ps1 ",
        }
    }
}

pub struct SearchViewState {
    pub query: String,
    pub case_sensitive: bool,
    pub use_regex: bool,
    pub chip: FilterChip,
    pub drive_filter: String, // "" = All drives, or "C:"
    pub sort_by: String,      // "name" | "path" | "size" | "modified"
    pub sort_desc: bool,
    pub response: Option<SearchResponse>,
    pub status: IndexStatus,
    pub selected_path: Option<String>,
    pub dirty: bool,
    pub focus_input_once: bool,

    // Right-click menu (exact 4 items requested by user: 打开文件, 复制文件地址, 删除文件, 查看属性)
    pub ctx_item: Option<SearchItem>,
    pub ctx_pos: Pos2,
}

impl Default for SearchViewState {
    fn default() -> Self {
        Self {
            query: String::new(),
            case_sensitive: false,
            use_regex: false,
            chip: FilterChip::All,
            drive_filter: String::new(),
            sort_by: "name".to_string(),
            sort_desc: false,
            response: None,
            status: IndexStatus {
                indexing: false,
                engine_mode: String::new(),
                indexed_files: 0,
                indexed_dirs: 0,
                indexed_roots: Vec::new(),
                last_build_ms: 0,
                watcher_active: false,
                message: String::new(),
            },
            selected_path: None,
            dirty: true,
            focus_input_once: false,
            ctx_item: None,
            ctx_pos: Pos2::ZERO,
        }
    }
}

impl SearchViewState {
    pub fn build_request(&self) -> SearchRequest {
        let mut q = String::new();
        if !self.drive_filter.is_empty() {
            q.push_str(&format!("path:{}\\ ", self.drive_filter));
        }
        q.push_str(self.chip.query_prefix());
        q.push_str(self.query.trim());

        SearchRequest {
            query: q.trim().to_string(),
            sort_by: self.sort_by.clone(),
            sort_desc: self.sort_desc,
            case_sensitive: self.case_sensitive,
            use_regex: self.use_regex,
            limit: 400,
            offset: 0,
        }
    }
}

pub fn render_search(
    ui: &mut Ui,
    pal: &FluentPalette,
    state: &mut SearchViewState,
    drives: &[DriveInfo],
) -> SearchAction {
    let mut action = SearchAction::None;

    // Header
    ui.horizontal(|ui| {
        ui.label(
            egui::RichText::new("文件搜索")
                .size(22.0)
                .strong()
                .color(pal.text_primary),
        );
        ui.add_space(6.0);
        let total_idx = state.status.indexed_files + state.status.indexed_dirs;
        if total_idx > 0 {
            ui.label(
                egui::RichText::new(format!("{} 项索引", format_count(total_idx)))
                    .size(12.0)
                    .color(pal.text_secondary),
            );
        }
        if let Some(ref r) = state.response {
            ui.label(
                egui::RichText::new(format!(
                    "· 匹配 {} 项 ({:.1} ms)",
                    format_count(r.total_matches),
                    r.elapsed_us as f64 / 1000.0
                ))
                .size(12.0)
                .color(pal.text_tertiary),
            );
        }

        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
            let lbl = if state.status.indexing {
                "索引中..."
            } else {
                "重建索引"
            };
            if win_btn(
                ui,
                pal,
                "sr_rebuild",
                Some((IconKind::Refresh, IconMotion::Spin)),
                lbl,
            )
            .clicked()
                && !state.status.indexing
            {
                let roots: Vec<String> = drives.iter().map(|d| d.root.clone()).collect();
                action = SearchAction::RebuildIndex(roots);
            }
        });
    });

    ui.add_space(10.0);

    // Search Bar + Aa + .* + Drive Selector
    ui.horizontal(|ui| {
        let bar_w = (ui.available_width() - 210.0).max(240.0);
        Frame::new()
            .fill(pal.input_bg)
            .stroke(Stroke::new(1.0, pal.control_border))
            .corner_radius(CornerRadius::same(5))
            .inner_margin(Margin::symmetric(10, 5))
            .show(ui, |ui| {
                ui.set_width(bar_w - 20.0);
                ui.horizontal(|ui| {
                    let (ir, _) = ui.allocate_exact_size(vec2(15.0, 20.0), Sense::hover());
                    paint_icon(ui.painter(), ir.center(), 13.5, IconKind::Search, pal.text_tertiary, 1.5);
                    let edit_w = ui.available_width() - if state.query.is_empty() { 4.0 } else { 22.0 };
                    let resp = ui.add(
                        egui::TextEdit::singleline(&mut state.query)
                            .hint_text("输入文件名、扩展名 (如 ext:pdf) 或路径关键词，支持瞬时搜索...")
                            .frame(false)
                            .desired_width(edit_w),
                    );
                    if state.focus_input_once {
                        resp.request_focus();
                        state.focus_input_once = false;
                    }
                    if resp.changed() {
                        state.dirty = true;
                    }
                    if !state.query.is_empty() {
                        let (xr, xresp) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::click());
                        paint_icon(ui.painter(), xr.center(), 10.0, IconKind::Close, pal.text_tertiary, 1.5);
                        if xresp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                            state.query.clear();
                            state.dirty = true;
                        }
                    }
                });
            });

        // Aa toggle
        if toggle_chip(ui, pal, "sr_case", "Aa", state.case_sensitive, "区分大小写") {
            state.case_sensitive = !state.case_sensitive;
            state.dirty = true;
        }
        // Regex toggle
        if toggle_chip(ui, pal, "sr_regex", ".*", state.use_regex, "正则表达式") {
            state.use_regex = !state.use_regex;
            state.dirty = true;
        }

        // Drive picker ComboBox
        let curr_drive = if state.drive_filter.is_empty() {
            "全部磁盘".to_string()
        } else {
            format!("{} 盘", state.drive_filter)
        };
        egui::ComboBox::from_id_salt("sr_drive_combo")
            .selected_text(curr_drive)
            .width(96.0)
            .show_ui(ui, |ui| {
                if ui.selectable_label(state.drive_filter.is_empty(), "全部磁盘").clicked() {
                    state.drive_filter.clear();
                    state.dirty = true;
                }
                for d in drives {
                    let key = format!("{}:", d.letter);
                    if ui
                        .selectable_label(state.drive_filter == key, format!("{} 盘", key))
                        .clicked()
                    {
                        state.drive_filter = key;
                        state.dirty = true;
                    }
                }
            });
    });

    ui.add_space(8.0);

    // Quick filter chips
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let chips = [
            FilterChip::All,
            FilterChip::Folder,
            FilterChip::Doc,
            FilterChip::Image,
            FilterChip::Video,
            FilterChip::Archive,
            FilterChip::Exe,
        ];
        for ch in chips {
            let active = state.chip == ch;
            let text = ch.label();
            let g = ui.painter().layout_no_wrap(
                text.to_string(),
                FontId::proportional(11.5),
                if active { pal.accent_on } else { pal.text_secondary },
            );
            let (r, resp) = ui.allocate_exact_size(vec2(g.size().x + 18.0, 24.0), Sense::click());
            ui.painter().rect(
                r,
                CornerRadius::same(12),
                if active {
                    pal.accent
                } else if resp.hovered() {
                    pal.subtle_hover
                } else {
                    pal.control_bg
                },
                Stroke::new(1.0, if active { pal.accent } else { pal.control_border }),
                egui::StrokeKind::Inside,
            );
            ui.painter().galley(
                pos2(r.center().x - g.size().x * 0.5, r.center().y - g.size().y * 0.5),
                g,
                if active { pal.accent_on } else { pal.text_secondary },
            );
            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                state.chip = ch;
                state.dirty = true;
            }
        }
    });

    ui.add_space(8.0);

    // Trigger immediate search when dirty
    if state.dirty && matches!(action, SearchAction::None) {
        state.dirty = false;
        action = SearchAction::ExecuteSearch(state.build_request());
    }

    // Results Table
    let table_w = ui.available_width();
    let table_h = ui.available_height().max(180.0);

    win_card(ui, pal, Margin::same(0), |ui| {
        ui.set_min_size(vec2(table_w - 2.0, table_h - 2.0));

        // Header
        let (hrect, _) = ui.allocate_exact_size(vec2(table_w - 2.0, 32.0), Sense::hover());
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

        let col_name_x = hrect.left() + 14.0;
        let col_path_x = hrect.left() + (hrect.width() * 0.34).max(220.0);
        let col_size_x = hrect.right() - 220.0;
        let col_mod_x = hrect.right() - 128.0;

        let cols = [
            ("name", "名称", col_name_x, col_path_x - col_name_x - 8.0),
            ("path", "路径", col_path_x, col_size_x - col_path_x - 8.0),
            ("size", "大小", col_size_x, 86.0),
            ("modified", "修改时间", col_mod_x, 120.0),
        ];

        for (key, lbl, x, w) in cols {
            let r = Rect::from_min_size(pos2(x, hrect.top()), vec2(w.max(40.0), 32.0));
            let resp = ui.interact(r, ui.make_persistent_id(("sr_hdr", key)), Sense::click());
            let arrow = if state.sort_by == key {
                if state.sort_desc { " ↓" } else { " ↑" }
            } else {
                ""
            };
            ui.painter().text(
                pos2(x, hrect.center().y),
                egui::Align2::LEFT_CENTER,
                format!("{}{}", lbl, arrow),
                FontId::proportional(11.5),
                if state.sort_by == key {
                    pal.text_primary
                } else {
                    pal.text_secondary
                },
            );
            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                if state.sort_by == key {
                    state.sort_desc = !state.sort_desc;
                } else {
                    state.sort_by = key.to_string();
                    state.sort_desc = key == "size" || key == "modified";
                }
                state.dirty = true;
            }
        }

        let items: Vec<SearchItem> = state
            .response
            .as_ref()
            .map(|r| r.items.clone())
            .unwrap_or_default();

        if items.is_empty() {
            Frame::new().inner_margin(Margin::same(36)).show(ui, |ui| {
                ui.vertical_centered(|ui| {
                    let msg = if state.status.indexing {
                        "正在建立全盘 NTFS 索引，请稍候..."
                    } else if state.status.indexed_files + state.status.indexed_dirs == 0 {
                        "尚未建立索引，点击右上角「重建索引」开始极速全盘扫描"
                    } else {
                        "未找到匹配的文件"
                    };
                    ui.label(egui::RichText::new(msg).size(13.0).color(pal.text_secondary));
                });
            });
        } else {
            let row_h = 32.0;
            egui::ScrollArea::vertical()
                .id_salt("search_results_scroll")
                .auto_shrink([false, false])
                .max_height((table_h - 36.0).max(120.0))
                .show_rows(ui, row_h, items.len(), |ui, row_range| {
                    for idx in row_range {
                        let item = &items[idx];
                        let selected = state.selected_path.as_deref() == Some(item.full_path.as_str());
                        let (r, resp) = ui.allocate_exact_size(vec2(table_w - 4.0, row_h), Sense::click());
                        if selected {
                            ui.painter().rect_filled(r, 0.0, pal.accent_subtle);
                        } else if resp.hovered() {
                            ui.painter().rect_filled(r, 0.0, pal.subtle_hover);
                        }
                        ui.painter().line_segment(
                            [pos2(r.left() + 10.0, r.bottom()), pos2(r.right() - 10.0, r.bottom())],
                            Stroke::new(1.0, pal.divider),
                        );

                        paint_icon(
                            ui.painter(),
                            pos2(col_name_x + 8.0, r.center().y),
                            13.0,
                            if item.is_dir { IconKind::Folder } else { IconKind::File },
                            if item.is_dir { pal.warning } else { pal.accent_text },
                            1.5,
                        );

                        let name_max = ((col_path_x - col_name_x - 36.0) / 7.2).max(12.0) as usize;
                        ui.painter().text(
                            pos2(col_name_x + 24.0, r.center().y),
                            egui::Align2::LEFT_CENTER,
                            trunc(&item.name, name_max),
                            FontId::proportional(12.5),
                            pal.text_primary,
                        );

                        let path_max = ((col_size_x - col_path_x - 16.0) / 6.8).max(12.0) as usize;
                        ui.painter().text(
                            pos2(col_path_x, r.center().y),
                            egui::Align2::LEFT_CENTER,
                            trunc(&item.parent, path_max),
                            FontId::proportional(11.5),
                            pal.text_tertiary,
                        );

                        let size_s = if item.is_dir {
                            "—".to_string()
                        } else {
                            format_bytes(item.size)
                        };
                        ui.painter().text(
                            pos2(col_size_x, r.center().y),
                            egui::Align2::LEFT_CENTER,
                            size_s,
                            FontId::monospace(11.5),
                            pal.text_secondary,
                        );

                        ui.painter().text(
                            pos2(col_mod_x, r.center().y),
                            egui::Align2::LEFT_CENTER,
                            format_timestamp(item.modified_ts),
                            FontId::monospace(11.0),
                            pal.text_tertiary,
                        );

                        if resp.clicked() {
                            state.selected_path = Some(item.full_path.clone());
                            state.ctx_item = None;
                        }
                        if resp.double_clicked() {
                            let _ = open_file_default(&item.full_path);
                        }
                        if resp.secondary_clicked() {
                            state.selected_path = Some(item.full_path.clone());
                            state.ctx_item = Some(item.clone());
                            state.ctx_pos = ui.ctx().pointer_interact_pos().unwrap_or(r.center());
                        }
                    }
                });
        }
    });

    // Right-click Context Menu (exact 4 items: 打开文件, 复制文件地址, 删除文件, 查看属性)
    if let Some(item) = state.ctx_item.clone() {
        let mut close_menu = false;
        let resp = egui::Area::new(Id::new("search_ctx_menu"))
            .order(egui::Order::Foreground)
            .fixed_pos(state.ctx_pos)
            .show(ui.ctx(), |ui| {
                Frame::new()
                    .fill(pal.flyout_bg)
                    .stroke(Stroke::new(1.0, pal.card_border))
                    .corner_radius(CornerRadius::same(8))
                    .shadow(egui::epaint::Shadow {
                        offset: [0, 8],
                        blur: 20,
                        spread: 0,
                        color: Color32::from_rgba_unmultiplied(0, 0, 0, if pal.is_dark { 110 } else { 42 }),
                    })
                    .inner_margin(Margin::symmetric(5, 5))
                    .show(ui, |ui| {
                        ui.set_width(164.0);
                        if ctx_row(ui, pal, "打开文件", IconKind::ExternalLink, false) {
                            let _ = open_file_default(&item.full_path);
                            close_menu = true;
                        }
                        if ctx_row(ui, pal, "复制文件地址", IconKind::Copy, false) {
                            let _ = write_clipboard_text(&item.full_path);
                            action = SearchAction::Toast("文件地址已复制到剪贴板".into());
                            close_menu = true;
                        }
                        if ctx_row(ui, pal, "删除文件", IconKind::Trash, true) {
                            match trash_file(&item.full_path) {
                                Ok(_) => {
                                    action = SearchAction::FileDeleted(item.full_path.clone());
                                }
                                Err(e) => {
                                    action = SearchAction::Toast(format!("删除失败: {}", e));
                                }
                            }
                            close_menu = true;
                        }
                        if ctx_row(ui, pal, "查看属性", IconKind::Info, false) {
                            let _ = show_file_properties(&item.full_path);
                            close_menu = true;
                        }
                    });
            });
        if ui.ctx().input(|i| {
            i.key_pressed(egui::Key::Escape)
                || (i.pointer.any_click() && !resp.response.rect.contains(i.pointer.interact_pos().unwrap_or_default()))
        }) {
            close_menu = true;
        }
        if close_menu {
            state.ctx_item = None;
        }
    }

    action
}

fn toggle_chip(
    ui: &mut Ui,
    pal: &FluentPalette,
    id: &str,
    label: &str,
    active: bool,
    tip: &str,
) -> bool {
    let (r, resp) = ui.allocate_exact_size(vec2(30.0, 28.0), Sense::click());
    ui.painter().rect(
        r,
        CornerRadius::same(4),
        if active {
            pal.accent_subtle
        } else if resp.hovered() {
            pal.control_bg_hover
        } else {
            pal.control_bg
        },
        Stroke::new(1.0, if active { pal.accent } else { pal.control_border }),
        egui::StrokeKind::Inside,
    );
    ui.painter().text(
        r.center(),
        egui::Align2::CENTER_CENTER,
        label,
        FontId::monospace(11.5),
        if active { pal.accent_text } else { pal.text_secondary },
    );
    let _ = id;
    resp.on_hover_text(tip)
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
}

fn ctx_row(ui: &mut Ui, pal: &FluentPalette, label: &str, icon: IconKind, danger: bool) -> bool {
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::click());
    if resp.hovered() {
        let bg = if danger {
            Color32::from_rgba_unmultiplied(pal.danger.r(), pal.danger.g(), pal.danger.b(), 26)
        } else {
            pal.subtle_hover
        };
        ui.painter().rect_filled(r, CornerRadius::same(4), bg);
    }
    let fg = if danger { pal.danger } else { pal.text_primary };
    paint_icon(ui.painter(), pos2(r.left() + 16.0, r.center().y), 13.0, icon, fg, 1.45);
    ui.painter().text(
        pos2(r.left() + 34.0, r.center().y),
        egui::Align2::LEFT_CENTER,
        label,
        FontId::proportional(12.5),
        fg,
    );
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

fn trunc(s: &str, max_chars: usize) -> String {
    let v: Vec<char> = s.chars().collect();
    if v.len() <= max_chars {
        s.to_string()
    } else {
        let mut o: String = v[..max_chars.saturating_sub(1)].iter().collect();
        o.push('…');
        o
    }
}

fn format_count(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, ch) in s.chars().rev().enumerate() {
        if i > 0 && i % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out.chars().rev().collect()
}
