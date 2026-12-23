use crate::core::downloader::{DownloadStatus, DownloadTask, NewDownloadRequest, ProbeResult};
use crate::core::system::{
    default_download_dir, format_bytes, format_eta, format_speed, open_in_explorer,
    write_clipboard_text,
};
use crate::ui::icons::{paint_icon, IconKind, IconMotion};
use crate::ui::theme::FluentPalette;
use crate::ui::widgets::{win_btn, win_btn_accent, win_card, win_modal};
use egui::{pos2, vec2, Align, Color32, CornerRadius, FontId, Frame, Id, Margin, Rect, Sense, Stroke, Ui};

pub enum DownloaderAction {
    None,
    ProbeUrl { url: String, referer: Option<String> },
    CreateSingle(NewDownloadRequest),
    CreateBatch {
        urls: Vec<String>,
        save_dir: Option<String>,
        threads: usize,
        referer: Option<String>,
    },
    PauseTask(String),
    ResumeTask(String),
    RemoveTask { id: String, delete_file: bool },
    PauseAll,
    ResumeAll,
    ClearCompleted,
    ComputeSha256(String),
    ExportBrowserBridge,
    Toast(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DlPivot {
    All,
    Active,
    Completed,
    Video,
    Archive,
    Program,
    Document,
    Audio,
    Other,
}

impl DlPivot {
    fn label(self) -> &'static str {
        match self {
            DlPivot::All => "全部",
            DlPivot::Active => "下载中",
            DlPivot::Completed => "已完成",
            DlPivot::Video => "视频",
            DlPivot::Archive => "压缩包",
            DlPivot::Program => "程序与镜像",
            DlPivot::Document => "文档",
            DlPivot::Audio => "音频",
            DlPivot::Other => "其他",
        }
    }

    fn matches(self, t: &DownloadTask) -> bool {
        match self {
            DlPivot::All => true,
            DlPivot::Active => matches!(
                t.status,
                DownloadStatus::Queued | DownloadStatus::Probing | DownloadStatus::Downloading
            ),
            DlPivot::Completed => t.status == DownloadStatus::Completed,
            DlPivot::Video => t.category == "视频",
            DlPivot::Archive => t.category == "压缩包",
            DlPivot::Program => t.category == "程序与镜像",
            DlPivot::Document => t.category == "文档",
            DlPivot::Audio => t.category == "音频",
            DlPivot::Other => t.category == "其他",
        }
    }
}

pub struct DownloaderViewState {
    pub pivot: DlPivot,
    pub clipboard_watch: bool,
    pub last_clipboard_url: String,
    pub last_clip_check_at: f64,

    // New Download Modal
    pub modal_open: bool,
    pub modal_opened_at: f64,
    pub batch_mode: bool,
    pub url_input: String,
    pub batch_input: String,
    pub filename_input: String,
    pub save_dir_input: String,
    pub referer_input: String,
    pub threads_input: usize,
    pub speed_limit_kbps: u64,
    pub probing: bool,
    pub probe_result: Option<ProbeResult>,
    pub probe_error: Option<String>,
}

impl Default for DownloaderViewState {
    fn default() -> Self {
        Self {
            pivot: DlPivot::All,
            clipboard_watch: false,
            last_clipboard_url: String::new(),
            last_clip_check_at: 0.0,
            modal_open: false,
            modal_opened_at: 0.0,
            batch_mode: false,
            url_input: String::new(),
            batch_input: String::new(),
            filename_input: String::new(),
            save_dir_input: default_download_dir().to_string_lossy().to_string(),
            referer_input: String::new(),
            threads_input: 16,
            speed_limit_kbps: 0,
            probing: false,
            probe_result: None,
            probe_error: None,
        }
    }
}

impl DownloaderViewState {
    pub fn open_new_modal(&mut self, ctx: &egui::Context, prefill_url: Option<String>) {
        self.modal_open = true;
        self.modal_opened_at = ctx.input(|i| i.time);
        self.batch_mode = false;
        self.probe_result = None;
        self.probe_error = None;
        if let Some(u) = prefill_url {
            self.url_input = u;
        }
    }

    pub fn apply_probe(&mut self, res: Result<ProbeResult, String>) {
        self.probing = false;
        match res {
            Ok(p) => {
                if self.filename_input.trim().is_empty() {
                    self.filename_input = p.filename.clone();
                }
                if self.referer_input.trim().is_empty() {
                    if let Some(ref r) = p.effective_referer {
                        self.referer_input = r.clone();
                    }
                }
                self.probe_result = Some(p);
                self.probe_error = None;
            }
            Err(e) => {
                self.probe_error = Some(e);
            }
        }
    }
}

pub fn render_downloader(
    ui: &mut Ui,
    pal: &FluentPalette,
    state: &mut DownloaderViewState,
    tasks: &[DownloadTask],
) -> DownloaderAction {
    let mut action = DownloaderAction::None;

    let active_count = tasks
        .iter()
        .filter(|t| matches!(t.status, DownloadStatus::Downloading | DownloadStatus::Probing | DownloadStatus::Queued))
        .count();
    let total_speed: u64 = tasks
        .iter()
        .filter(|t| t.status == DownloadStatus::Downloading)
        .map(|t| t.speed_bps)
        .sum();
    let has_completed = tasks.iter().any(|t| t.status == DownloadStatus::Completed);

    // Header
    ui.horizontal(|ui| {
        ui.label(
            egui::RichText::new("高速下载")
                .size(22.0)
                .strong()
                .color(pal.text_primary),
        );
        if total_speed > 0 {
            ui.add_space(8.0);
            ui.label(
                egui::RichText::new(format_speed(total_speed))
                    .size(13.0)
                    .monospace()
                    .strong()
                    .color(pal.accent_text),
            );
        }

        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
            if win_btn_accent(
                ui,
                pal,
                "dl_new",
                Some((IconKind::Plus, IconMotion::Pop)),
                "新建",
                true,
            )
            .clicked()
            {
                state.open_new_modal(ui.ctx(), None);
            }

            if win_btn(
                ui,
                pal,
                "dl_bridge",
                Some((IconKind::Globe, IconMotion::Pop)),
                "浏览器桥接",
            )
            .clicked()
            {
                action = DownloaderAction::ExportBrowserBridge;
            }

            let clip_label = if state.clipboard_watch {
                "剪贴板: 开"
            } else {
                "剪贴板"
            };
            if win_btn(
                ui,
                pal,
                "dl_clip",
                Some((IconKind::Clipboard, IconMotion::Pop)),
                clip_label,
            )
            .clicked()
            {
                state.clipboard_watch = !state.clipboard_watch;
            }

            if has_completed
                && win_btn(ui, pal, "dl_clear_done", None, "清理已完成").clicked()
            {
                action = DownloaderAction::ClearCompleted;
            }

            if active_count > 0 {
                if win_btn(
                    ui,
                    pal,
                    "dl_pause_all",
                    Some((IconKind::Pause, IconMotion::None)),
                    "",
                )
                .on_hover_text("全部暂停")
                .clicked()
                {
                    action = DownloaderAction::PauseAll;
                }
            } else if !tasks.is_empty() {
                if win_btn(
                    ui,
                    pal,
                    "dl_resume_all",
                    Some((IconKind::Play, IconMotion::None)),
                    "",
                )
                .on_hover_text("全部继续")
                .clicked()
                {
                    action = DownloaderAction::ResumeAll;
                }
            }
        });
    });

    ui.add_space(8.0);

    // Category Pivot Strip
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 14.0;
        let pivots = [
            DlPivot::All,
            DlPivot::Active,
            DlPivot::Completed,
            DlPivot::Video,
            DlPivot::Archive,
            DlPivot::Program,
            DlPivot::Document,
            DlPivot::Audio,
            DlPivot::Other,
        ];
        for pv in pivots {
            let active = state.pivot == pv;
            let font = FontId::proportional(12.5);
            let galley = ui.painter().layout_no_wrap(
                pv.label().to_string(),
                font,
                if active { pal.text_primary } else { pal.text_secondary },
            );
            let (rect, resp) = ui.allocate_exact_size(vec2(galley.size().x + 4.0, 26.0), Sense::click());
            ui.painter().galley(
                pos2(rect.left() + 2.0, rect.center().y - galley.size().y * 0.5 - 1.0),
                galley,
                if active { pal.text_primary } else { pal.text_secondary },
            );
            if active {
                ui.painter().rect_filled(
                    Rect::from_min_size(pos2(rect.left(), rect.bottom() - 2.5), vec2(rect.width(), 2.5)),
                    CornerRadius::same(2),
                    pal.accent,
                );
            }
            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                state.pivot = pv;
            }
        }
    });
    let (sep_r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().line_segment(
        [sep_r.left_top(), sep_r.right_top()],
        Stroke::new(1.0, pal.divider),
    );
    ui.add_space(10.0);

    let visible: Vec<&DownloadTask> = tasks.iter().filter(|t| state.pivot.matches(t)).collect();

    if visible.is_empty() {
        win_card(ui, pal, Margin::same(40), |ui| {
            ui.vertical_centered(|ui| {
                let (ir, _) = ui.allocate_exact_size(vec2(32.0, 32.0), Sense::hover());
                paint_icon(ui.painter(), ir.center(), 26.0, IconKind::Download, pal.text_tertiary, 1.5);
                ui.add_space(8.0);
                ui.label(
                    egui::RichText::new("暂无下载任务")
                        .size(14.0)
                        .color(pal.text_secondary),
                );
                ui.add_space(4.0);
                ui.label(
                    egui::RichText::new("点击右上角「新建」支持 64 线程动态分片、断点续传与批量链接导入")
                        .size(12.0)
                        .color(pal.text_tertiary),
                );
            });
        });
    } else {
        egui::ScrollArea::vertical()
            .id_salt("downloader_tasks_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for task in visible {
                    render_task_card(ui, pal, task, &mut action);
                    ui.add_space(8.0);
                }
            });
    }

    // New Download Modal
    if state.modal_open {
        let mut close_modal = false;
        let dismissed = win_modal(
            ui.ctx(),
            pal,
            Id::new("dl_new_modal"),
            state.modal_opened_at,
            540.0,
            "新建下载任务",
            |ui| {
                // Single / Batch toggle
                ui.horizontal(|ui| {
                    for (is_batch, lbl) in [(false, "单链接下载"), (true, "批量下载")] {
                        let active = state.batch_mode == is_batch;
                        let (r, resp) = ui.allocate_exact_size(vec2(92.0, 26.0), Sense::click());
                        ui.painter().rect(
                            r,
                            CornerRadius::same(4),
                            if active { pal.accent_subtle } else { Color32::TRANSPARENT },
                            Stroke::new(1.0, if active { pal.accent } else { pal.control_border }),
                            egui::StrokeKind::Inside,
                        );
                        ui.painter().text(
                            r.center(),
                            egui::Align2::CENTER_CENTER,
                            lbl,
                            FontId::proportional(12.0),
                            if active { pal.accent_text } else { pal.text_secondary },
                        );
                        if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                            state.batch_mode = is_batch;
                        }
                    }
                });

                ui.add_space(10.0);

                if !state.batch_mode {
                    ui.label(egui::RichText::new("下载链接 (HTTP / HTTPS)").size(12.0).color(pal.text_secondary));
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut state.url_input)
                                .hint_text("https://example.com/file.zip")
                                .desired_width(ui.available_width() - 78.0),
                        );
                        if win_btn(
                            ui,
                            pal,
                            "dl_probe",
                            None,
                            if state.probing { "探测..." } else { "探测" },
                        )
                        .clicked()
                            && !state.probing
                            && !state.url_input.trim().is_empty()
                        {
                            state.probing = true;
                            let r = state.referer_input.trim();
                            action = DownloaderAction::ProbeUrl {
                                url: state.url_input.trim().to_string(),
                                referer: if r.is_empty() { None } else { Some(r.to_string()) },
                            };
                        }
                    });

                    if let Some(ref p) = state.probe_result {
                        ui.add_space(4.0);
                        ui.label(
                            egui::RichText::new(format!(
                                "已探测: {} · {} · {}",
                                p.filename,
                                if p.total_bytes > 0 {
                                    format_bytes(p.total_bytes)
                                } else {
                                    "未知大小".into()
                                },
                                if p.supports_range {
                                    "支持多线程分片"
                                } else {
                                    "单线程流"
                                }
                            ))
                            .size(11.5)
                            .color(pal.success),
                        );
                    } else if let Some(ref err) = state.probe_error {
                        ui.add_space(4.0);
                        ui.label(egui::RichText::new(err).size(11.5).color(pal.danger));
                    }

                    ui.add_space(8.0);
                    ui.label(egui::RichText::new("文件名（留空自动识别）").size(12.0).color(pal.text_secondary));
                    ui.add_space(4.0);
                    ui.add(
                        egui::TextEdit::singleline(&mut state.filename_input)
                            .hint_text("自动从 URL 或响应头获取")
                            .desired_width(ui.available_width()),
                    );
                } else {
                    ui.label(egui::RichText::new("批量链接（每行一条 URL）").size(12.0).color(pal.text_secondary));
                    ui.add_space(4.0);
                    ui.add(
                        egui::TextEdit::multiline(&mut state.batch_input)
                            .desired_rows(4)
                            .desired_width(ui.available_width())
                            .hint_text("https://...\nhttps://..."),
                    );
                }

                ui.add_space(8.0);
                ui.label(egui::RichText::new("保存目录").size(12.0).color(pal.text_secondary));
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut state.save_dir_input)
                            .desired_width(ui.available_width() - 78.0),
                    );
                    if win_btn(ui, pal, "dl_pick_dir", Some((IconKind::Folder, IconMotion::Pop)), "浏览").clicked() {
                        if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                            state.save_dir_input = dir.to_string_lossy().to_string();
                        }
                    }
                });

                ui.add_space(8.0);
                ui.label(
                    egui::RichText::new("来源页面 Referer（可选，用于防盗链 CDN 鉴权）")
                        .size(12.0)
                        .color(pal.text_secondary),
                );
                ui.add_space(4.0);
                ui.add(
                    egui::TextEdit::singleline(&mut state.referer_input)
                        .hint_text("留空即可，403 时引擎将自动回退尝试来源页")
                        .desired_width(ui.available_width()),
                );

                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("并发线程:").size(12.0).color(pal.text_secondary));
                    for n in [4usize, 8, 16, 32, 64] {
                        let active = state.threads_input == n;
                        let (r, resp) = ui.allocate_exact_size(vec2(38.0, 24.0), Sense::click());
                        ui.painter().rect(
                            r,
                            CornerRadius::same(4),
                            if active { pal.accent } else { pal.control_bg },
                            Stroke::new(1.0, if active { pal.accent } else { pal.control_border }),
                            egui::StrokeKind::Inside,
                        );
                        ui.painter().text(
                            r.center(),
                            egui::Align2::CENTER_CENTER,
                            n.to_string(),
                            FontId::monospace(11.5),
                            if active { pal.accent_on } else { pal.text_primary },
                        );
                        if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                            state.threads_input = n;
                        }
                    }
                });

                ui.add_space(16.0);
                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                    let can_go = if state.batch_mode {
                        state.batch_input.lines().any(|l| l.trim().starts_with("http"))
                    } else {
                        state.url_input.trim().starts_with("http")
                    };
                    if win_btn_accent(
                        ui,
                        pal,
                        "dl_modal_go",
                        Some((IconKind::Download, IconMotion::NudgeDown)),
                        "开始下载",
                        can_go,
                    )
                    .clicked()
                    {
                        let save_dir = if state.save_dir_input.trim().is_empty() {
                            None
                        } else {
                            Some(state.save_dir_input.trim().to_string())
                        };
                        let referer = if state.referer_input.trim().is_empty() {
                            None
                        } else {
                            Some(state.referer_input.trim().to_string())
                        };
                        if state.batch_mode {
                            let urls: Vec<String> = state
                                .batch_input
                                .lines()
                                .map(|l| l.trim().to_string())
                                .filter(|l| l.starts_with("http"))
                                .collect();
                            action = DownloaderAction::CreateBatch {
                                urls,
                                save_dir,
                                threads: state.threads_input,
                                referer,
                            };
                            state.batch_input.clear();
                        } else {
                            action = DownloaderAction::CreateSingle(NewDownloadRequest {
                                url: state.url_input.trim().to_string(),
                                filename: if state.filename_input.trim().is_empty() {
                                    None
                                } else {
                                    Some(state.filename_input.trim().to_string())
                                },
                                save_dir,
                                threads: Some(state.threads_input),
                                speed_limit_kbps: Some(state.speed_limit_kbps),
                                referer,
                                auto_categorize: Some(true),
                            });
                            state.url_input.clear();
                            state.filename_input.clear();
                        }
                        close_modal = true;
                    }
                    if win_btn(ui, pal, "dl_modal_cancel", None, "取消").clicked() {
                        close_modal = true;
                    }
                });
            },
        );
        if dismissed || close_modal {
            state.modal_open = false;
        }
    }

    action
}

fn render_task_card(
    ui: &mut Ui,
    pal: &FluentPalette,
    task: &DownloadTask,
    action: &mut DownloaderAction,
) {
    let pct = if task.total_bytes > 0 {
        ((task.downloaded_bytes as f64 / task.total_bytes as f64) * 100.0).min(100.0)
    } else if task.status == DownloadStatus::Completed {
        100.0
    } else {
        0.0
    };

    win_card(ui, pal, Margin::symmetric(16, 12), |ui| {
        ui.horizontal(|ui| {
            // Left: filename + meta + error
            ui.vertical(|ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new(&task.filename)
                            .size(13.5)
                            .strong()
                            .color(pal.text_primary),
                    );
                    ui.label(
                        egui::RichText::new(format!("{} 线程", task.threads))
                            .size(11.5)
                            .color(pal.text_tertiary),
                    );
                    if task.status == DownloadStatus::Downloading {
                        ui.label(
                            egui::RichText::new(format!(
                                "{} · 剩余 {}",
                                format_speed(task.speed_bps),
                                format_eta(task.eta_seconds)
                            ))
                            .size(11.5)
                            .monospace()
                            .color(pal.accent_text),
                        );
                    } else if task.status == DownloadStatus::Completed {
                        ui.label(egui::RichText::new("已完成").size(11.5).color(pal.success));
                    } else if let Some(ref err) = task.error {
                        ui.label(egui::RichText::new(err).size(11.5).color(pal.danger));
                    }
                });
                if let Some(ref hash) = task.sha256 {
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new(format!("SHA-256: {}", hash))
                                .size(10.5)
                                .monospace()
                                .color(pal.text_tertiary),
                        );
                        if ui
                            .add(egui::Label::new(egui::RichText::new("复制").size(10.5).color(pal.accent_text)).sense(Sense::click()))
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                        {
                            let _ = write_clipboard_text(hash);
                            *action = DownloaderAction::Toast("SHA-256 校验值已复制".into());
                        }
                    });
                }
            });

            // Right: progress summary + action buttons
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                if win_btn(
                    ui,
                    pal,
                    &format!("dl_del_{}", task.id),
                    Some((IconKind::Trash, IconMotion::Swing)),
                    "",
                )
                .on_hover_text("移除任务")
                .clicked()
                {
                    *action = DownloaderAction::RemoveTask {
                        id: task.id.clone(),
                        delete_file: false,
                    };
                }

                if task.status == DownloadStatus::Completed {
                    if win_btn(
                        ui,
                        pal,
                        &format!("dl_open_{}", task.id),
                        Some((IconKind::Folder, IconMotion::Pop)),
                        "",
                    )
                    .on_hover_text("打开所在目录")
                    .clicked()
                    {
                        let _ = open_in_explorer(&task.save_path);
                    }
                    if task.sha256.is_none()
                        && win_btn(ui, pal, &format!("dl_sha_{}", task.id), None, "SHA256").clicked()
                    {
                        *action = DownloaderAction::ComputeSha256(task.id.clone());
                    }
                } else if matches!(
                    task.status,
                    DownloadStatus::Downloading | DownloadStatus::Probing | DownloadStatus::Queued
                ) {
                    if win_btn(
                        ui,
                        pal,
                        &format!("dl_pause_{}", task.id),
                        Some((IconKind::Pause, IconMotion::None)),
                        "",
                    )
                    .on_hover_text("暂停")
                    .clicked()
                    {
                        *action = DownloaderAction::PauseTask(task.id.clone());
                    }
                } else if win_btn(
                    ui,
                    pal,
                    &format!("dl_play_{}", task.id),
                    Some((IconKind::Play, IconMotion::None)),
                    "",
                )
                .on_hover_text("继续下载")
                .clicked()
                {
                    *action = DownloaderAction::ResumeTask(task.id.clone());
                }

                ui.add_space(6.0);
                ui.label(
                    egui::RichText::new(format!(
                        "{:.0}%  {} / {}",
                        pct,
                        format_bytes(task.downloaded_bytes),
                        if task.total_bytes > 0 {
                            format_bytes(task.total_bytes)
                        } else {
                            "—".into()
                        }
                    ))
                    .size(11.5)
                    .monospace()
                    .color(pal.text_secondary),
                );
            });
        });

        ui.add_space(8.0);

        // Multi-chunk visual progress track
        let bar_w = ui.available_width();
        let (bar_rect, _) = ui.allocate_exact_size(vec2(bar_w, 6.0), Sense::hover());
        ui.painter()
            .rect_filled(bar_rect, CornerRadius::same(3), pal.track_bg);

        let fill_col = match task.status {
            DownloadStatus::Completed => pal.success,
            DownloadStatus::Failed => pal.danger,
            _ => pal.accent,
        };

        if !task.chunks.is_empty() && task.total_bytes > 0 {
            let total_f = task.total_bytes as f32;
            for ch in &task.chunks {
                if ch.downloaded == 0 {
                    continue;
                }
                let x0 = bar_rect.left() + (ch.start as f32 / total_f) * bar_w;
                let x1 = bar_rect.left() + (((ch.start + ch.downloaded).min(ch.end + 1)) as f32 / total_f) * bar_w;
                if x1 > x0 {
                    let seg_col = if ch.done {
                        fill_col
                    } else if ch.active {
                        Color32::from_rgb(
                            (fill_col.r() as u16 + 24).min(255) as u8,
                            (fill_col.g() as u16 + 24).min(255) as u8,
                            (fill_col.b() as u16 + 24).min(255) as u8,
                        )
                    } else {
                        fill_col
                    };
                    ui.painter().rect_filled(
                        Rect::from_min_max(pos2(x0, bar_rect.top()), pos2(x1.max(x0 + 1.5), bar_rect.bottom())),
                        CornerRadius::same(2),
                        seg_col,
                    );
                }
            }
        } else if pct > 0.0 {
            ui.painter().rect_filled(
                Rect::from_min_size(bar_rect.min, vec2((bar_w * (pct as f32 / 100.0)).max(4.0), 6.0)),
                CornerRadius::same(3),
                fill_col,
            );
        }
    });
}
