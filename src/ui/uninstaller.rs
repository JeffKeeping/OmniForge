use crate::core::system::{format_bytes, open_in_explorer};
use crate::core::uninstaller::{
    InstalledApp, LeftoverCleanReport, LeftoverCleanTarget, LeftoverScanResult, RawRgbaIcon,
};
use crate::ui::icons::{paint_icon, IconKind, IconMotion};
use crate::ui::theme::FluentPalette;
use crate::ui::widgets::{
    win_btn, win_btn_accent, win_button_full, win_card, win_checkbox, win_modal, win_search_input,
};
use egui::{
    pos2, vec2, Align, Color32, ColorImage, CornerRadius, FontId, Frame, Id, Margin, Pos2, Rect,
    Sense, Stroke, TextureHandle, TextureOptions, Ui,
};
use std::collections::{HashMap, HashSet};

pub enum UninstallerAction {
    None,
    RefreshList,
    LoadStoreApps,
    RequestIcons(Vec<InstalledApp>),
    LaunchUninstall { app: InstalledApp, quiet: bool },
    ForceRemove(InstalledApp),
    ScanLeftovers(InstalledApp),
    TerminateProcesses(Vec<u32>),
    CleanLeftovers {
        app: InstalledApp,
        targets: Vec<LeftoverCleanTarget>,
    },
    JumpRegistry(String),
    RemoveRegistryEntry(String),
    Toast(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppPivot {
    Apps,
    Recent,
    Store,
    System,
    Hidden,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppSortKey {
    Name,
    Publisher,
    Version,
    Size,
    Date,
}

pub struct UninstallerViewState {
    pub apps: Vec<InstalledApp>,
    pub store_apps: Vec<InstalledApp>,
    pub store_loaded: bool,
    pub store_loading: bool,
    pub pivot: AppPivot,
    pub query: String,
    pub sort_key: AppSortKey,
    pub sort_desc: bool,
    pub selected_id: Option<String>,
    pub loading: bool,
    pub loaded_once: bool,
    pub icon_textures: HashMap<String, TextureHandle>,
    pub icon_requested: HashSet<String>,

    // Non-blocking uninstall completion watcher
    pub watched_uninstall: Option<InstalledApp>,
    pub last_watch_poll_at: f64,

    // Completion prompt modal ("卸载完成: 扫描残留 / 取消")
    pub completion_prompt_app: Option<InstalledApp>,
    pub completion_prompt_opened_at: f64,

    // Leftover Cleanup Wizard modal
    pub leftover_app: Option<InstalledApp>,
    pub leftover_scanning: bool,
    pub leftover_cleaning: bool,
    pub leftover_result: Option<LeftoverScanResult>,
    pub leftover_selected: HashSet<String>,
    pub leftover_report: Option<LeftoverCleanReport>,
    pub leftover_opened_at: f64,
    pub force_mode: bool,

    // Custom right-click context menu
    pub ctx_menu_app: Option<InstalledApp>,
    pub ctx_menu_pos: Pos2,
}

impl Default for UninstallerViewState {
    fn default() -> Self {
        Self {
            apps: Vec::new(),
            store_apps: Vec::new(),
            store_loaded: false,
            store_loading: false,
            pivot: AppPivot::Apps,
            query: String::new(),
            sort_key: AppSortKey::Name,
            sort_desc: false,
            selected_id: None,
            loading: false,
            loaded_once: false,
            icon_textures: HashMap::new(),
            icon_requested: HashSet::new(),
            watched_uninstall: None,
            last_watch_poll_at: 0.0,
            completion_prompt_app: None,
            completion_prompt_opened_at: 0.0,
            leftover_app: None,
            leftover_scanning: false,
            leftover_cleaning: false,
            leftover_result: None,
            leftover_selected: HashSet::new(),
            leftover_report: None,
            leftover_opened_at: 0.0,
            force_mode: false,
            ctx_menu_app: None,
            ctx_menu_pos: Pos2::ZERO,
        }
    }
}

impl UninstallerViewState {
    pub fn upload_rgba_icons(&mut self, ctx: &egui::Context, icons: HashMap<String, RawRgbaIcon>) {
        for (id, raw) in icons {
            if raw.rgba.len() == raw.width * raw.height * 4 && raw.width > 0 && raw.height > 0 {
                let img = ColorImage::from_rgba_unmultiplied([raw.width, raw.height], &raw.rgba);
                let tex = ctx.load_texture(format!("app_ic_{}", id), img, TextureOptions::LINEAR);
                self.icon_textures.insert(id, tex);
            }
        }
    }

    pub fn apply_leftover_scan(&mut self, res: LeftoverScanResult) {
        self.leftover_scanning = false;
        self.leftover_selected.clear();
        for it in &res.fs_items {
            if it.selected {
                self.leftover_selected.insert(it.id.clone());
            }
        }
        for it in &res.reg_items {
            if it.selected {
                self.leftover_selected.insert(it.id.clone());
            }
        }
        self.leftover_result = Some(res);
    }

    fn filtered_apps(&self) -> Vec<InstalledApp> {
        let q = self.query.trim().to_lowercase();
        let src: Vec<&InstalledApp> = match self.pivot {
            AppPivot::Apps => self.apps.iter().filter(|a| a.category == "app").collect(),
            AppPivot::Recent => self
                .apps
                .iter()
                .filter(|a| a.category == "app" && a.is_recent)
                .collect(),
            AppPivot::Store => self.store_apps.iter().collect(),
            AppPivot::System => self.apps.iter().filter(|a| a.category == "system").collect(),
            AppPivot::Hidden => self.apps.iter().filter(|a| a.category == "hidden").collect(),
        };

        let mut list: Vec<InstalledApp> = src
            .into_iter()
            .filter(|a| {
                q.is_empty()
                    || a.name.to_lowercase().contains(&q)
                    || a.publisher.to_lowercase().contains(&q)
                    || a.version.to_lowercase().contains(&q)
            })
            .cloned()
            .collect();

        list.sort_by(|a, b| {
            let ord = match self.sort_key {
                AppSortKey::Name => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
                AppSortKey::Publisher => a.publisher.to_lowercase().cmp(&b.publisher.to_lowercase()),
                AppSortKey::Version => a.version.cmp(&b.version),
                AppSortKey::Size => a.size_bytes.cmp(&b.size_bytes),
                AppSortKey::Date => a.install_date.cmp(&b.install_date),
            };
            if self.sort_desc {
                ord.reverse()
            } else {
                ord
            }
        });
        list
    }
}

pub fn render_uninstaller(
    ui: &mut Ui,
    pal: &FluentPalette,
    state: &mut UninstallerViewState,
) -> UninstallerAction {
    let mut action = UninstallerAction::None;

    let app_cnt = state.apps.iter().filter(|a| a.category == "app").count();
    let recent_cnt = state
        .apps
        .iter()
        .filter(|a| a.category == "app" && a.is_recent)
        .count();
    let store_cnt = state.store_apps.len();
    let sys_cnt = state.apps.iter().filter(|a| a.category == "system").count();
    let hidden_cnt = state.apps.iter().filter(|a| a.category == "hidden").count();

    let filtered = state.filtered_apps();

    // Header
    ui.horizontal(|ui| {
        ui.label(
            egui::RichText::new("应用卸载")
                .size(22.0)
                .strong()
                .color(pal.text_primary),
        );
        ui.add_space(6.0);
        ui.label(
            egui::RichText::new(format!("{} 项", filtered.len()))
                .size(12.5)
                .color(pal.text_secondary),
        );
        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
            if win_btn(
                ui,
                pal,
                "un_refresh",
                Some((IconKind::Refresh, IconMotion::Spin)),
                if state.loading { "刷新中..." } else { "刷新" },
            )
            .clicked()
                && !state.loading
            {
                action = UninstallerAction::RefreshList;
            }
            win_search_input(ui, pal, &mut state.query, "搜索应用...", 220.0);
        });
    });

    ui.add_space(8.0);

    // 5 Pivot Tabs
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 16.0;
        let pivots = [
            (AppPivot::Apps, "应用程序", Some(app_cnt)),
            (AppPivot::Recent, "最近安装", Some(recent_cnt)),
            (
                AppPivot::Store,
                "商店应用",
                if state.store_loaded { Some(store_cnt) } else { None },
            ),
            (AppPivot::System, "系统组件", Some(sys_cnt)),
            (AppPivot::Hidden, "隐藏组件", Some(hidden_cnt)),
        ];
        for (pv, title, cnt) in pivots {
            let active = state.pivot == pv;
            let text = match cnt {
                Some(n) => format!("{}  {}", title, n),
                None => title.to_string(),
            };
            let font = FontId::proportional(13.0);
            let galley = ui.painter().layout_no_wrap(
                text,
                font,
                if active { pal.text_primary } else { pal.text_secondary },
            );
            let (rect, resp) = ui.allocate_exact_size(vec2(galley.size().x + 6.0, 28.0), Sense::click());
            ui.painter().galley(
                pos2(rect.left() + 3.0, rect.center().y - galley.size().y * 0.5 - 1.0),
                galley,
                if active { pal.text_primary } else { pal.text_secondary },
            );
            if active {
                ui.painter().rect_filled(
                    Rect::from_min_size(pos2(rect.left() + 2.0, rect.bottom() - 2.5), vec2(rect.width() - 4.0, 2.5)),
                    CornerRadius::same(2),
                    pal.accent,
                );
            }
            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                state.pivot = pv;
                if pv == AppPivot::Store && !state.store_loaded && !state.store_loading {
                    action = UninstallerAction::LoadStoreApps;
                }
            }
        }
    });
    let (sep_r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().line_segment(
        [sep_r.left_top(), sep_r.right_top()],
        Stroke::new(1.0, pal.divider),
    );

    // Active uninstall banner (non-blocking)
    if let Some(watched) = state.watched_uninstall.clone() {
        ui.add_space(6.0);
        Frame::new()
            .fill(pal.accent_subtle)
            .stroke(Stroke::new(1.0, Color32::from_rgba_unmultiplied(pal.accent.r(), pal.accent.g(), pal.accent.b(), 80)))
            .corner_radius(CornerRadius::same(6))
            .inner_margin(Margin::symmetric(12, 7))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new(format!(
                            "已启动 {} 卸载程序，卸载完成后将自动提示清理残留",
                            watched.name
                        ))
                        .size(12.0)
                        .color(pal.text_primary),
                    );
                    ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                        if win_btn(ui, pal, "un_watch_close", None, "关闭").clicked() {
                            state.watched_uninstall = None;
                        }
                        if win_btn_accent(ui, pal, "un_watch_scan", None, "立即扫描残留", true).clicked() {
                            state.watched_uninstall = None;
                            state.force_mode = false;
                            action = UninstallerAction::ScanLeftovers(watched);
                        }
                    });
                });
            });
    }

    ui.add_space(6.0);

    // Lazy request missing native RGBA app icons for top visible apps
    if matches!(action, UninstallerAction::None) {
        let missing: Vec<InstalledApp> = filtered
            .iter()
            .take(60)
            .filter(|a| !state.icon_requested.contains(&a.id))
            .cloned()
            .collect();
        if !missing.is_empty() {
            for a in &missing {
                state.icon_requested.insert(a.id.clone());
            }
            action = UninstallerAction::RequestIcons(missing);
        }
    }

    // Table Area
    let bottom_h = 46.0;
    let table_h = (ui.available_height() - bottom_h - 8.0).max(180.0);
    let table_w = ui.available_width();

    win_card(ui, pal, Margin::same(0), |ui| {
        ui.set_min_size(vec2(table_w - 2.0, table_h));

        // Sortable Column Header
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
        let col_pub_x = hrect.left() + (hrect.width() * 0.43).max(260.0);
        let col_ver_x = hrect.left() + (hrect.width() * 0.66).max(420.0);
        let col_size_x = hrect.right() - 190.0;
        let col_date_x = hrect.right() - 96.0;

        let headers = [
            (AppSortKey::Name, "程序名称", col_name_x, col_pub_x - col_name_x - 8.0),
            (AppSortKey::Publisher, "发行商", col_pub_x, col_ver_x - col_pub_x - 8.0),
            (AppSortKey::Version, "版本", col_ver_x, col_size_x - col_ver_x - 8.0),
            (AppSortKey::Size, "大小", col_size_x, 86.0),
            (AppSortKey::Date, "安装日期", col_date_x, 88.0),
        ];

        for (key, label, x, w) in headers {
            let r = Rect::from_min_size(pos2(x, hrect.top()), vec2(w.max(40.0), 32.0));
            let resp = ui.interact(r, ui.make_persistent_id(("un_hdr", label)), Sense::click());
            let arrow = if state.sort_key == key {
                if state.sort_desc { " ↓" } else { " ↑" }
            } else {
                ""
            };
            ui.painter().text(
                pos2(x, hrect.center().y),
                egui::Align2::LEFT_CENTER,
                format!("{}{}", label, arrow),
                FontId::proportional(11.5),
                if state.sort_key == key {
                    pal.text_primary
                } else {
                    pal.text_secondary
                },
            );
            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                if state.sort_key == key {
                    state.sort_desc = !state.sort_desc;
                } else {
                    state.sort_key = key;
                    state.sort_desc = key == AppSortKey::Size || key == AppSortKey::Date;
                }
            }
        }

        // Virtualized scrollable rows
        let row_h = 36.0;
        egui::ScrollArea::vertical()
            .id_salt("uninstaller_table_scroll")
            .auto_shrink([false, false])
            .max_height((table_h - 34.0).max(120.0))
            .show_rows(ui, row_h, filtered.len(), |ui, row_range| {
                for idx in row_range {
                    let app = &filtered[idx];
                    let selected = state.selected_id.as_deref() == Some(app.id.as_str());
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

                    // Real Native App Icon (GPU TextureHandle) or crisp vector fallback
                    let icon_rect = Rect::from_center_size(pos2(col_name_x + 10.0, r.center().y), vec2(20.0, 20.0));
                    if let Some(tex) = state.icon_textures.get(&app.id) {
                        ui.painter().image(
                            tex.id(),
                            icon_rect,
                            Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)),
                            Color32::WHITE,
                        );
                    } else {
                        paint_icon(
                            ui.painter(),
                            icon_rect.center(),
                            14.0,
                            IconKind::Package,
                            pal.text_tertiary,
                            1.4,
                        );
                    }

                    let name_max_chars = ((col_pub_x - col_name_x - 78.0) / 7.5).max(12.0) as usize;
                    let name_txt = trunc(&app.name, name_max_chars);
                    let name_g = ui.painter().layout_no_wrap(
                        name_txt,
                        FontId::proportional(12.5),
                        pal.text_primary,
                    );
                    let name_w = name_g.size().x;
                    ui.painter().galley(
                        pos2(col_name_x + 28.0, r.center().y - name_g.size().y * 0.5),
                        name_g,
                        pal.text_primary,
                    );

                    if app.is_32bit {
                        let br = Rect::from_min_size(
                            pos2(col_name_x + 34.0 + name_w, r.center().y - 8.5),
                            vec2(30.0, 17.0),
                        );
                        if br.right() < col_pub_x - 6.0 {
                            ui.painter().rect_filled(br, CornerRadius::same(3), pal.subtle_active);
                            ui.painter().text(
                                br.center(),
                                egui::Align2::CENTER_CENTER,
                                "32位",
                                FontId::proportional(10.0),
                                pal.text_secondary,
                            );
                        }
                    }

                    let pub_max = ((col_ver_x - col_pub_x - 14.0) / 7.2).max(10.0) as usize;
                    ui.painter().text(
                        pos2(col_pub_x, r.center().y),
                        egui::Align2::LEFT_CENTER,
                        trunc(&app.publisher, pub_max),
                        FontId::proportional(12.0),
                        pal.text_secondary,
                    );
                    let ver_max = ((col_size_x - col_ver_x - 12.0) / 7.0).max(8.0) as usize;
                    ui.painter().text(
                        pos2(col_ver_x, r.center().y),
                        egui::Align2::LEFT_CENTER,
                        trunc(&app.version, ver_max),
                        FontId::monospace(11.5),
                        pal.text_secondary,
                    );
                    let size_txt = if app.size_bytes > 0 {
                        format_bytes(app.size_bytes)
                    } else {
                        "—".to_string()
                    };
                    ui.painter().text(
                        pos2(col_size_x, r.center().y),
                        egui::Align2::LEFT_CENTER,
                        size_txt,
                        FontId::monospace(11.5),
                        pal.text_secondary,
                    );
                    let date_txt = if app.install_date.is_empty() {
                        "—"
                    } else {
                        &app.install_date
                    };
                    ui.painter().text(
                        pos2(col_date_x, r.center().y),
                        egui::Align2::LEFT_CENTER,
                        date_txt,
                        FontId::monospace(11.5),
                        pal.text_tertiary,
                    );

                    if resp.clicked() {
                        state.selected_id = Some(app.id.clone());
                        state.ctx_menu_app = None;
                    }
                    if resp.double_clicked() && app.can_uninstall {
                        action = UninstallerAction::LaunchUninstall {
                            app: app.clone(),
                            quiet: false,
                        };
                    }
                    if resp.secondary_clicked() {
                        state.selected_id = Some(app.id.clone());
                        state.ctx_menu_app = Some(app.clone());
                        state.ctx_menu_pos = ui.ctx().pointer_interact_pos().unwrap_or(r.center());
                    }
                }
            });
    });

    ui.add_space(8.0);

    // Bottom Action Bar
    let selected_app = state
        .selected_id
        .as_deref()
        .and_then(|sid| filtered.iter().find(|a| a.id == sid))
        .cloned();

    ui.horizontal(|ui| {
        if let Some(ref app) = selected_app {
            ui.label(
                egui::RichText::new(trunc(&app.name, 28))
                    .size(12.5)
                    .strong()
                    .color(pal.text_primary),
            );
            if !app.install_location.is_empty() {
                ui.label(
                    egui::RichText::new(trunc(&app.install_location, 48))
                        .size(11.5)
                        .monospace()
                        .color(pal.text_tertiary),
                );
            }
        } else {
            ui.label(
                egui::RichText::new("选择任意应用可执行卸载、强制清理或查看安装目录与注册表")
                    .size(12.0)
                    .color(pal.text_tertiary),
            );
        }

        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
            let can_un = selected_app.as_ref().map(|a| a.can_uninstall).unwrap_or(false);
            if win_btn_accent(ui, pal, "un_btn_uninstall", None, "卸载", can_un).clicked() {
                if let Some(app) = selected_app.clone() {
                    action = UninstallerAction::LaunchUninstall { app, quiet: false };
                }
            }
            if win_button_full(
                ui,
                pal,
                "un_btn_force",
                Some((IconKind::Trash, IconMotion::Swing)),
                "强制删除",
                false,
                true,
                selected_app.is_some(),
                30.0,
            )
            .clicked()
            {
                if let Some(app) = selected_app.clone() {
                    state.force_mode = true;
                    action = UninstallerAction::ForceRemove(app);
                }
            }
            if win_button_full(
                ui,
                pal,
                "un_btn_reg",
                Some((IconKind::Key, IconMotion::Pop)),
                "注册表",
                false,
                false,
                selected_app
                    .as_ref()
                    .map(|a| !a.registry_key.is_empty())
                    .unwrap_or(false),
                30.0,
            )
            .clicked()
            {
                if let Some(app) = selected_app.clone() {
                    action = UninstallerAction::JumpRegistry(app.registry_key);
                }
            }
            if win_button_full(
                ui,
                pal,
                "un_btn_dir",
                Some((IconKind::Folder, IconMotion::Pop)),
                "目录",
                false,
                false,
                selected_app
                    .as_ref()
                    .map(|a| !a.install_location.is_empty())
                    .unwrap_or(false),
                30.0,
            )
            .clicked()
            {
                if let Some(app) = selected_app.clone() {
                    let _ = open_in_explorer(&app.install_location);
                }
            }
        });
    });

    // Right-click Fluent Context Menu
    if let Some(app) = state.ctx_menu_app.clone() {
        let mut close_menu = false;
        let menu_id = Id::new("uninstaller_ctx_menu");
        let resp = egui::Area::new(menu_id)
            .order(egui::Order::Foreground)
            .fixed_pos(state.ctx_menu_pos)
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
                        ui.set_width(176.0);
                        if ctx_row(ui, pal, "卸载程序", IconKind::Trash, false, app.can_uninstall) {
                            action = UninstallerAction::LaunchUninstall {
                                app: app.clone(),
                                quiet: false,
                            };
                            close_menu = true;
                        }
                        if ctx_row(
                            ui,
                            pal,
                            "静默卸载",
                            IconKind::Sparkles,
                            false,
                            !app.quiet_uninstall_string.is_empty(),
                        ) {
                            action = UninstallerAction::LaunchUninstall {
                                app: app.clone(),
                                quiet: true,
                            };
                            close_menu = true;
                        }
                        if ctx_row(ui, pal, "扫描残留", IconKind::Scan, false, true) {
                            state.force_mode = false;
                            action = UninstallerAction::ScanLeftovers(app.clone());
                            close_menu = true;
                        }
                        if ctx_row(
                            ui,
                            pal,
                            "打开安装目录",
                            IconKind::Folder,
                            false,
                            !app.install_location.is_empty(),
                        ) {
                            let _ = open_in_explorer(&app.install_location);
                            close_menu = true;
                        }
                        if ctx_row(
                            ui,
                            pal,
                            "在注册表中打开",
                            IconKind::Key,
                            false,
                            !app.registry_key.is_empty(),
                        ) {
                            action = UninstallerAction::JumpRegistry(app.registry_key.clone());
                            close_menu = true;
                        }
                        if ctx_row(
                            ui,
                            pal,
                            "移除失效条目",
                            IconKind::Close,
                            true,
                            !app.registry_key.is_empty(),
                        ) {
                            action = UninstallerAction::RemoveRegistryEntry(app.registry_key.clone());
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
            state.ctx_menu_app = None;
        }
    }

    // Completion Prompt Modal ("卸载完成: 扫描残留 / 取消")
    if let Some(app) = state.completion_prompt_app.clone() {
        let mut close_prompt = false;
        let dismissed = win_modal(
            ui.ctx(),
            pal,
            Id::new("un_complete_modal"),
            state.completion_prompt_opened_at,
            420.0,
            "卸载完成",
            |ui| {
                ui.label(
                    egui::RichText::new(format!(
                        "{} 已从系统中卸载。是否继续扫描并清理残留的文件与注册表项？",
                        app.name
                    ))
                    .size(13.0)
                    .color(pal.text_primary),
                );
                ui.add_space(18.0);
                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                    if win_btn_accent(ui, pal, "un_cp_scan", Some((IconKind::Scan, IconMotion::Pop)), "扫描残留", true)
                        .clicked()
                    {
                        close_prompt = true;
                        state.force_mode = false;
                        action = UninstallerAction::ScanLeftovers(app.clone());
                    }
                    if win_btn(ui, pal, "un_cp_cancel", None, "取消").clicked() {
                        close_prompt = true;
                    }
                });
            },
        );
        if dismissed || close_prompt {
            state.completion_prompt_app = None;
        }
    }

    // Leftover Cleanup Wizard Modal
    if let Some(app) = state.leftover_app.clone() {
        let title = if state.force_mode {
            format!("强制删除残留 — {}", app.name)
        } else {
            format!("残留扫描与清理 — {}", app.name)
        };
        let mut close_wizard = false;
        let dismissed = win_modal(
            ui.ctx(),
            pal,
            Id::new("un_leftover_modal"),
            state.leftover_opened_at,
            640.0,
            &title,
            |ui| {
                if state.leftover_scanning {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(
                            egui::RichText::new("正在深度扫描安装目录、AppData、ProgramData 与注册表残留...")
                                .size(13.0)
                                .color(pal.text_secondary),
                        );
                    });
                } else if let Some(ref rep) = state.leftover_report {
                    ui.label(
                        egui::RichText::new(format!(
                            "清理完成：删除文件/目录 {} 项（释放 {}）、重启后删除 {} 项、删除注册表 {} 项",
                            rep.deleted_fs,
                            format_bytes(rep.freed_bytes),
                            rep.scheduled_reboot_fs,
                            rep.deleted_reg
                        ))
                        .size(13.0)
                        .color(pal.success),
                    );
                    if !rep.failed_items.is_empty() {
                        ui.add_space(6.0);
                        ui.label(
                            egui::RichText::new(format!("{} 项因权限或占用跳过", rep.failed_items.len()))
                                .size(12.0)
                                .color(pal.warning),
                        );
                    }
                    ui.add_space(16.0);
                    ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                        if win_btn_accent(ui, pal, "un_lw_done", None, "完成", true).clicked() {
                            close_wizard = true;
                        }
                    });
                } else if let Some(ref res) = state.leftover_result.clone() {
                    // Running processes warning
                    if !res.running_processes.is_empty() {
                        Frame::new()
                            .fill(Color32::from_rgba_unmultiplied(pal.warning.r(), pal.warning.g(), pal.warning.b(), 24))
                            .corner_radius(CornerRadius::same(6))
                            .inner_margin(Margin::symmetric(10, 7))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.label(
                                        egui::RichText::new(format!(
                                            "检测到 {} 个相关进程正在运行，建议先结束进程",
                                            res.running_processes.len()
                                        ))
                                        .size(12.0)
                                        .color(pal.warning),
                                    );
                                    ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                                        if win_btn(ui, pal, "un_lw_kill", None, "结束进程").clicked() {
                                            let pids = res.running_processes.iter().map(|p| p.pid).collect();
                                            action = UninstallerAction::TerminateProcesses(pids);
                                        }
                                    });
                                });
                            });
                        ui.add_space(8.0);
                    }

                    let total_items = res.fs_items.len() + res.reg_items.len();
                    if total_items == 0 {
                        ui.label(
                            egui::RichText::new("未发现残留文件或注册表项，系统非常干净。")
                                .size(13.0)
                                .color(pal.success),
                        );
                    } else {
                        ui.label(
                            egui::RichText::new(format!(
                                "共发现 {} 项文件/目录 ({}) 与 {} 项注册表残留",
                                res.fs_items.len(),
                                format_bytes(res.total_fs_bytes),
                                res.reg_items.len()
                            ))
                            .size(12.0)
                            .color(pal.text_secondary),
                        );
                        ui.add_space(8.0);

                        egui::ScrollArea::vertical()
                            .id_salt("un_leftover_scroll")
                            .max_height(300.0)
                            .show(ui, |ui| {
                                for it in res.fs_items.iter().chain(res.reg_items.iter()) {
                                    let mut checked = state.leftover_selected.contains(&it.id);
                                    ui.horizontal(|ui| {
                                        if win_checkbox(ui, pal, &mut checked) {
                                            if checked {
                                                state.leftover_selected.insert(it.id.clone());
                                            } else {
                                                state.leftover_selected.remove(&it.id);
                                            }
                                        }
                                        let tag = match it.kind.as_str() {
                                            "dir" => "[目录]",
                                            "file" => "[文件]",
                                            _ => "[注册表]",
                                        };
                                        ui.label(egui::RichText::new(tag).size(11.0).color(pal.accent_text));
                                        ui.label(
                                            egui::RichText::new(trunc(&it.path, 58))
                                                .size(11.5)
                                                .monospace()
                                                .color(pal.text_primary),
                                        );
                                        if it.size_bytes > 0 {
                                            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                                                ui.label(
                                                    egui::RichText::new(format_bytes(it.size_bytes))
                                                        .size(11.0)
                                                        .monospace()
                                                        .color(pal.text_tertiary),
                                                );
                                            });
                                        }
                                    });
                                }
                            });
                    }

                    ui.add_space(14.0);
                    ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                        let sel_cnt = state.leftover_selected.len();
                        if win_btn_accent(
                            ui,
                            pal,
                            "un_lw_clean",
                            Some((IconKind::Trash, IconMotion::Swing)),
                            &if state.leftover_cleaning {
                                "清理中...".to_string()
                            } else {
                                format!("清理已选 ({})", sel_cnt)
                            },
                            sel_cnt > 0 && !state.leftover_cleaning,
                        )
                        .clicked()
                        {
                            let targets: Vec<LeftoverCleanTarget> = res
                                .fs_items
                                .iter()
                                .chain(res.reg_items.iter())
                                .filter(|it| state.leftover_selected.contains(&it.id))
                                .map(|it| LeftoverCleanTarget {
                                    kind: it.kind.clone(),
                                    path: it.path.clone(),
                                })
                                .collect();
                            action = UninstallerAction::CleanLeftovers {
                                app: app.clone(),
                                targets,
                            };
                        }
                        if win_btn(ui, pal, "un_lw_cancel", None, "取消").clicked() {
                            close_wizard = true;
                        }
                    });
                }
            },
        );
        if dismissed || close_wizard {
            state.leftover_app = None;
            state.leftover_result = None;
            state.leftover_report = None;
        }
    }

    action
}

fn ctx_row(
    ui: &mut Ui,
    pal: &FluentPalette,
    label: &str,
    icon: IconKind,
    danger: bool,
    enabled: bool,
) -> bool {
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), sense);
    if enabled && resp.hovered() {
        let bg = if danger {
            Color32::from_rgba_unmultiplied(pal.danger.r(), pal.danger.g(), pal.danger.b(), 26)
        } else {
            pal.subtle_hover
        };
        ui.painter().rect_filled(r, CornerRadius::same(4), bg);
    }
    let fg = if !enabled {
        pal.text_tertiary
    } else if danger {
        pal.danger
    } else {
        pal.text_primary
    };
    paint_icon(ui.painter(), pos2(r.left() + 16.0, r.center().y), 13.0, icon, fg, 1.45);
    ui.painter().text(
        pos2(r.left() + 34.0, r.center().y),
        egui::Align2::LEFT_CENTER,
        label,
        FontId::proportional(12.5),
        fg,
    );
    enabled && resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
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
