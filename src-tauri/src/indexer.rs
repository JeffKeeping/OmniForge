use crate::system::{app_data_dir, is_elevated, list_drives};
use jwalk::WalkDir as JWalkDir;
use notify::{Config, Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use parking_lot::RwLock;
use rayon::prelude::*;
use regex::RegexBuilder;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, UNIX_EPOCH};
use tauri::{AppHandle, Emitter};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileEntry {
    pub name: String,
    pub name_lower: String,
    pub parent: String,
    pub ext_lower: String,
    pub size: u64,
    pub modified_ts: i64,
    pub is_dir: bool,
    pub drive: char,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct VolumeJournalState {
    drive: char,
    journal_id: u64,
    next_usn: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct IndexSnapshotV2 {
    roots: Vec<String>,
    journals: Vec<VolumeJournalState>,
    entries: Vec<FileEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchItem {
    pub name: String,
    pub parent: String,
    pub full_path: String,
    pub ext: String,
    pub size: u64,
    pub modified_ts: i64,
    pub is_dir: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchRequest {
    pub query: String,
    pub sort_by: String,
    pub sort_desc: bool,
    pub case_sensitive: bool,
    pub use_regex: bool,
    pub limit: usize,
    pub offset: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchResponse {
    pub items: Vec<SearchItem>,
    pub total_matches: usize,
    pub indexed_total: usize,
    pub elapsed_us: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IndexStatus {
    pub indexing: bool,
    pub engine_mode: String,
    pub indexed_files: usize,
    pub indexed_dirs: usize,
    pub indexed_roots: Vec<String>,
    pub last_build_ms: u64,
    pub watcher_active: bool,
    pub message: String,
}

fn is_ntfs_internal_meta(name: &str, parent: &str) -> bool {
    let n = name.to_ascii_lowercase();
    if matches!(
        n.as_str(),
        "$mft"
            | "$mftmirr"
            | "$logfile"
            | "$volume"
            | "$attrdef"
            | "$bitmap"
            | "$boot"
            | "$badclus"
            | "$secure"
            | "$upcase"
            | "$extend"
            | "$rmmetadata"
            | "$txf"
            | "$txflog"
            | "$tops"
            | "$objid"
            | "$quota"
            | "$reparse"
            | "$usnjrnl"
    ) || n.starts_with("$txflog")
    {
        return true;
    }
    let p = parent.to_ascii_lowercase();
    p.contains("\\$rmmetadata") || p.contains("\\$extend") || p.contains("\\$txf")
}

pub struct FileIndexer {
    entries: Arc<RwLock<Vec<FileEntry>>>,
    roots: Arc<RwLock<Vec<String>>>,
    journals: Arc<RwLock<Vec<VolumeJournalState>>>,
    status: Arc<RwLock<IndexStatus>>,
    indexing_flag: Arc<AtomicBool>,
    dirty_flag: Arc<AtomicBool>,
    watcher: Arc<RwLock<Option<RecommendedWatcher>>>,
    cache_path: PathBuf,
}

impl FileIndexer {
    pub fn new() -> Self {
        let cache_v2 = app_data_dir().join("index_v2.bin");
        let cache_v1 = app_data_dir().join("index_v1.bin");

        let mut entries = Vec::new();
        let mut roots = Vec::new();
        let mut journals = Vec::new();
        let mut mode = "IDLE".to_string();
        let mut msg = "首次启动自动建立索引中…".to_string();

        if let Ok(bytes) = fs::read(&cache_v2) {
            if let Ok(snap) = bincode::deserialize::<IndexSnapshotV2>(&bytes) {
                entries = snap.entries;
                roots = snap.roots;
                journals = snap.journals;
                mode = "LIVE_SYNC".to_string();
                msg = format!("已就绪（实时同步 {} 条记录）", entries.len());
            }
        } else if let Ok(bytes) = fs::read(&cache_v1) {
            if let Ok(mut old_entries) = bincode::deserialize::<Vec<FileEntry>>(&bytes) {
                old_entries.retain(|e| !is_ntfs_internal_meta(&e.name, &e.parent));
                entries = old_entries;
                roots = default_index_roots();
                mode = "LIVE_SYNC".to_string();
                msg = format!("已就绪（实时同步 {} 条记录）", entries.len());
            }
        }

        let dir_cnt = entries.iter().filter(|e| e.is_dir).count();
        let file_cnt = entries.len().saturating_sub(dir_cnt);

        Self {
            entries: Arc::new(RwLock::new(entries)),
            roots: Arc::new(RwLock::new(roots.clone())),
            journals: Arc::new(RwLock::new(journals)),
            status: Arc::new(RwLock::new(IndexStatus {
                indexing: false,
                engine_mode: mode,
                indexed_files: file_cnt,
                indexed_dirs: dir_cnt,
                indexed_roots: roots,
                last_build_ms: 0,
                watcher_active: false,
                message: msg,
            })),
            indexing_flag: Arc::new(AtomicBool::new(false)),
            dirty_flag: Arc::new(AtomicBool::new(false)),
            watcher: Arc::new(RwLock::new(None)),
            cache_path: cache_v2,
        }
    }

    /// 应用启动时自动执行：
    /// - 若已有本地持久化索引：不再重新全盘扫盘，直接启动实时增量监听并后台定期增量落盘！
    /// - 若首次运行索引为空：后台自动完成一次建库，之后终身增量同步。
    pub fn start_auto_sync(self: &Arc<Self>, app: AppHandle) {
        let has_entries = !self.entries.read().is_empty();
        if !has_entries {
            let _ = self.rebuild_index(app, Vec::new());
            return;
        }

        let roots = {
            let r = self.roots.read().clone();
            if r.is_empty() {
                default_index_roots()
            } else {
                r
            }
        };
        *self.roots.write() = roots.clone();

        let watcher_ok = self.start_watcher(&roots);
        {
            let mut st = self.status.write();
            st.indexed_roots = roots;
            st.watcher_active = watcher_ok;
            st.engine_mode = "LIVE_SYNC".to_string();
            st.message = if watcher_ok {
                "实时增量同步已启用".to_string()
            } else {
                "索引已就绪".to_string()
            };
        }
        let _ = app.emit("index-status-updated", self.get_status());

        // Background periodic debounced snapshot persistence so watcher changes survive restart
        let weak_self = Arc::downgrade(self);
        std::thread::spawn(move || loop {
            std::thread::sleep(Duration::from_secs(30));
            let Some(me) = weak_self.upgrade() else {
                break;
            };
            if me.dirty_flag.swap(false, Ordering::SeqCst) {
                me.save_snapshot();
            }
        });
    }

    fn save_snapshot(&self) {
        let snap = IndexSnapshotV2 {
            roots: self.roots.read().clone(),
            journals: self.journals.read().clone(),
            entries: self.entries.read().clone(),
        };
        if let Ok(bin) = bincode::serialize(&snap) {
            let _ = fs::write(&self.cache_path, bin);
        }
    }

    pub fn get_status(&self) -> IndexStatus {
        self.status.read().clone()
    }

    pub fn upsert_path(&self, full_path: &str) {
        let p = Path::new(full_path);
        let Ok(meta) = fs::metadata(p) else {
            return;
        };
        let Some(name) = p.file_name().map(|s| s.to_string_lossy().to_string()) else {
            return;
        };
        let parent = p
            .parent()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default();
        if is_ntfs_internal_meta(&name, &parent) {
            return;
        }
        let ext_lower = if meta.is_dir() {
            String::new()
        } else {
            p.extension()
                .map(|s| s.to_string_lossy().to_lowercase())
                .unwrap_or_default()
        };
        let modified_ts = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        let drive = full_path
            .chars()
            .next()
            .map(|c| c.to_ascii_uppercase())
            .unwrap_or('C');

        let entry = FileEntry {
            name_lower: name.to_lowercase(),
            name,
            parent,
            ext_lower,
            size: if meta.is_dir() { 0 } else { meta.len() },
            modified_ts,
            is_dir: meta.is_dir(),
            drive,
        };

        let mut list = self.entries.write();
        if let Some(existing) = list.iter_mut().find(|e| {
            e.name_lower == entry.name_lower && e.parent.eq_ignore_ascii_case(&entry.parent)
        }) {
            *existing = entry;
        } else {
            list.push(entry);
        }
        let dir_cnt = list.iter().filter(|e| e.is_dir).count();
        let mut st = self.status.write();
        st.indexed_dirs = dir_cnt;
        st.indexed_files = list.len().saturating_sub(dir_cnt);
        self.dirty_flag.store(true, Ordering::Relaxed);
    }

    pub fn remove_path(&self, full_path: &str) {
        let p = Path::new(full_path);
        let Some(name) = p.file_name().map(|s| s.to_string_lossy().to_lowercase()) else {
            return;
        };
        let parent = p
            .parent()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default();
        let mut list = self.entries.write();
        let before = list.len();
        list.retain(|e| !(e.name_lower == name && e.parent.eq_ignore_ascii_case(&parent)));
        if list.len() != before {
            let dir_cnt = list.iter().filter(|e| e.is_dir).count();
            let mut st = self.status.write();
            st.indexed_dirs = dir_cnt;
            st.indexed_files = list.len().saturating_sub(dir_cnt);
            self.dirty_flag.store(true, Ordering::Relaxed);
        }
    }

    pub fn rebuild_index(self: &Arc<Self>, app: AppHandle, custom_roots: Vec<String>) -> Result<(), String> {
        if self.indexing_flag.swap(true, Ordering::SeqCst) {
            return Err("索引正在构建中".into());
        }

        let indexer = Arc::clone(self);
        std::thread::spawn(move || {
            let start = Instant::now();
            let admin = is_elevated();
            let roots: Vec<String> = if !custom_roots.is_empty() {
                custom_roots
            } else {
                default_index_roots()
            };

            {
                let mut st = indexer.status.write();
                st.indexing = true;
                st.indexed_roots = roots.clone();
                st.message = "正在建立索引…".into();
            }
            let _ = app.emit("index-status-updated", indexer.get_status());

            let mut all_entries: Vec<FileEntry> = Vec::with_capacity(150_000);
            let mut journals: Vec<VolumeJournalState> = Vec::new();
            let mut used_mft = false;

            for root in &roots {
                let is_drive_root = root.len() <= 3 && root.ends_with('\\');
                if admin && is_drive_root {
                    if let Some(letter) = root.chars().next() {
                        if let Ok((mut mft_entries, jstate)) = enumerate_ntfs_mft(letter) {
                            used_mft = true;
                            all_entries.append(&mut mft_entries);
                            journals.push(jstate);
                            continue;
                        }
                    }
                }
                let mut walked = parallel_walk_root(root, 350_000);
                all_entries.append(&mut walked);
            }

            let dir_cnt = all_entries.iter().filter(|e| e.is_dir).count();
            let file_cnt = all_entries.len().saturating_sub(dir_cnt);
            let elapsed_ms = start.elapsed().as_millis() as u64;

            *indexer.entries.write() = all_entries;
            *indexer.roots.write() = roots.clone();
            *indexer.journals.write() = journals;
            indexer.save_snapshot();

            let watcher_ok = indexer.start_watcher(&roots);

            {
                let mut st = indexer.status.write();
                st.indexing = false;
                st.engine_mode = if used_mft {
                    "NTFS_MFT_LIVE".to_string()
                } else {
                    "LIVE_SYNC".to_string()
                };
                st.indexed_files = file_cnt;
                st.indexed_dirs = dir_cnt;
                st.last_build_ms = elapsed_ms;
                st.watcher_active = watcher_ok;
                st.message = format!("实时同步中（{} 条）", file_cnt + dir_cnt);
            }

            indexer.indexing_flag.store(false, Ordering::SeqCst);
            let _ = app.emit("index-status-updated", indexer.get_status());
        });

        Ok(())
    }

    fn start_watcher(self: &Arc<Self>, roots: &[String]) -> bool {
        let weak_entries = Arc::downgrade(&self.entries);
        let weak_status = Arc::downgrade(&self.status);
        let dirty = Arc::clone(&self.dirty_flag);

        let watcher_res = RecommendedWatcher::new(
            move |res: Result<Event, notify::Error>| {
                let Ok(event) = res else { return };
                let Some(entries_arc) = weak_entries.upgrade() else { return };
                match event.kind {
                    EventKind::Create(_) | EventKind::Modify(_) => {
                        for path in event.paths {
                            let Ok(meta) = fs::metadata(&path) else { continue };
                            let Some(name) = path.file_name().map(|s| s.to_string_lossy().to_string()) else {
                                continue;
                            };
                            let parent = path
                                .parent()
                                .map(|s| s.to_string_lossy().to_string())
                                .unwrap_or_default();
                            if is_ntfs_internal_meta(&name, &parent) {
                                continue;
                            }
                            let ext_lower = if meta.is_dir() {
                                String::new()
                            } else {
                                path.extension()
                                    .map(|s| s.to_string_lossy().to_lowercase())
                                    .unwrap_or_default()
                            };
                            let modified_ts = meta
                                .modified()
                                .ok()
                                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                                .map(|d| d.as_secs() as i64)
                                .unwrap_or(0);
                            let drive = parent.chars().next().unwrap_or('C').to_ascii_uppercase();
                            let entry = FileEntry {
                                name_lower: name.to_lowercase(),
                                name,
                                parent,
                                ext_lower,
                                size: if meta.is_dir() { 0 } else { meta.len() },
                                modified_ts,
                                is_dir: meta.is_dir(),
                                drive,
                            };
                            let mut list = entries_arc.write();
                            if let Some(ex) = list.iter_mut().find(|e| {
                                e.name_lower == entry.name_lower
                                    && e.parent.eq_ignore_ascii_case(&entry.parent)
                            }) {
                                *ex = entry;
                            } else {
                                list.push(entry);
                            }
                            dirty.store(true, Ordering::Relaxed);
                            if let Some(st_arc) = weak_status.upgrade() {
                                let mut st = st_arc.write();
                                st.indexed_files = list.iter().filter(|e| !e.is_dir).count();
                                st.indexed_dirs = list.len().saturating_sub(st.indexed_files);
                            }
                        }
                    }
                    EventKind::Remove(_) => {
                        for path in event.paths {
                            let Some(name) = path.file_name().map(|s| s.to_string_lossy().to_lowercase()) else {
                                continue;
                            };
                            let parent = path
                                .parent()
                                .map(|s| s.to_string_lossy().to_string())
                                .unwrap_or_default();
                            let mut list = entries_arc.write();
                            list.retain(|e| {
                                !(e.name_lower == name && e.parent.eq_ignore_ascii_case(&parent))
                            });
                            dirty.store(true, Ordering::Relaxed);
                        }
                    }
                    _ => {}
                }
            },
            Config::default(),
        );

        let Ok(mut w) = watcher_res else {
            return false;
        };

        let mut watched_any = false;
        for r in roots {
            let p = Path::new(r);
            if p.exists() && w.watch(p, RecursiveMode::Recursive).is_ok() {
                watched_any = true;
            }
        }
        *self.watcher.write() = Some(w);
        watched_any
    }

    pub fn search(&self, req: &SearchRequest) -> SearchResponse {
        let start = Instant::now();
        let entries = self.entries.read();
        let indexed_total = entries.len();

        let parsed = parse_search_query(&req.query, req.case_sensitive, req.use_regex);

        let mut matched_indices: Vec<usize> = (0..entries.len())
            .into_par_iter()
            .filter(|&i| matches_query(&entries[i], &parsed))
            .collect();

        let total_matches = matched_indices.len();

        match req.sort_by.as_str() {
            "size" => matched_indices.par_sort_unstable_by(|&a, &b| {
                let ord = entries[a].size.cmp(&entries[b].size);
                if req.sort_desc { ord.reverse() } else { ord }
            }),
            "modified" => matched_indices.par_sort_unstable_by(|&a, &b| {
                let ord = entries[a].modified_ts.cmp(&entries[b].modified_ts);
                if req.sort_desc { ord.reverse() } else { ord }
            }),
            "path" => matched_indices.par_sort_unstable_by(|&a, &b| {
                let ord = entries[a].parent.cmp(&entries[b].parent);
                if req.sort_desc { ord.reverse() } else { ord }
            }),
            _ => matched_indices.par_sort_unstable_by(|&a, &b| {
                let ord = entries[a].name_lower.cmp(&entries[b].name_lower);
                if req.sort_desc { ord.reverse() } else { ord }
            }),
        }

        let limit = req.limit.clamp(1, 2000);
        let offset = req.offset.min(total_matches);
        let items: Vec<SearchItem> = matched_indices
            .into_iter()
            .skip(offset)
            .take(limit)
            .map(|idx| {
                let e = &entries[idx];
                let full_path = if e.parent.ends_with('\\') {
                    format!("{}{}", e.parent, e.name)
                } else {
                    format!("{}\\{}", e.parent, e.name)
                };
                // On-demand stat for visible MFT rows so real file size & modified date always show
                let (size, modified_ts) = if e.modified_ts == 0 {
                    fs::metadata(&full_path)
                        .map(|m| {
                            let ts = m
                                .modified()
                                .ok()
                                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                                .map(|d| d.as_secs() as i64)
                                .unwrap_or(0);
                            (if e.is_dir { 0 } else { m.len() }, ts)
                        })
                        .unwrap_or((e.size, e.modified_ts))
                } else {
                    (e.size, e.modified_ts)
                };

                SearchItem {
                    name: e.name.clone(),
                    parent: e.parent.clone(),
                    full_path,
                    ext: e.ext_lower.clone(),
                    size,
                    modified_ts,
                    is_dir: e.is_dir,
                }
            })
            .collect();

        SearchResponse {
            items,
            total_matches,
            indexed_total,
            elapsed_us: start.elapsed().as_micros() as u64,
        }
    }
}

fn default_index_roots() -> Vec<String> {
    if is_elevated() {
        list_drives()
            .into_iter()
            .filter(|d| d.drive_type == "Fixed")
            .map(|d| d.root)
            .collect()
    } else {
        let mut r = Vec::new();
        if let Some(home) = dirs::home_dir() {
            r.push(home.to_string_lossy().to_string());
        }
        for d in list_drives() {
            if d.drive_type == "Fixed" && !d.letter.eq_ignore_ascii_case("C") {
                r.push(d.root);
            }
        }
        if r.is_empty() {
            r.push(r"C:\Users".to_string());
        }
        r
    }
}

struct ParsedQuery {
    terms: Vec<String>,
    not_terms: Vec<String>,
    exts: HashSet<String>,
    path_terms: Vec<String>,
    min_size: Option<u64>,
    max_size: Option<u64>,
    only_files: bool,
    only_folders: bool,
    drive: Option<char>,
    regex: Option<regex::Regex>,
    case_sensitive: bool,
}

fn parse_search_query(raw: &str, case_sensitive: bool, global_regex: bool) -> ParsedQuery {
    let mut pq = ParsedQuery {
        terms: Vec::new(),
        not_terms: Vec::new(),
        exts: HashSet::new(),
        path_terms: Vec::new(),
        min_size: None,
        max_size: None,
        only_files: false,
        only_folders: false,
        drive: None,
        regex: None,
        case_sensitive,
    };

    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return pq;
    }

    if global_regex {
        pq.regex = RegexBuilder::new(trimmed)
            .case_insensitive(!case_sensitive)
            .build()
            .ok();
        return pq;
    }

    for token in split_tokens(trimmed) {
        let low = token.to_lowercase();
        if low == "file:" {
            pq.only_files = true;
        } else if low == "folder:" || low == "dir:" {
            pq.only_folders = true;
        } else if let Some(rest) = low.strip_prefix("ext:") {
            for ext in rest.split([';', ',']) {
                let e = ext.trim().trim_start_matches('.');
                if !e.is_empty() {
                    pq.exts.insert(e.to_string());
                }
            }
        } else if let Some(rest) = low.strip_prefix("size:") {
            parse_size_filter(rest, &mut pq.min_size, &mut pq.max_size);
        } else if let Some(rest) = low.strip_prefix("path:") {
            if !rest.is_empty() {
                pq.path_terms.push(rest.to_string());
            }
        } else if let Some(rest) = low.strip_prefix("drive:") {
            if let Some(c) = rest.chars().next() {
                pq.drive = Some(c.to_ascii_uppercase());
            }
        } else if let Some(rest) = token.strip_prefix("regex:") {
            pq.regex = RegexBuilder::new(rest)
                .case_insensitive(!case_sensitive)
                .build()
                .ok();
        } else if let Some(rest) = token.strip_prefix('!') {
            if !rest.is_empty() {
                pq.not_terms
                    .push(if case_sensitive { rest.to_string() } else { rest.to_lowercase() });
            }
        } else if let Some(rest) = token.strip_prefix('-') {
            if !rest.is_empty() {
                pq.not_terms
                    .push(if case_sensitive { rest.to_string() } else { rest.to_lowercase() });
            }
        } else {
            pq.terms.push(if case_sensitive {
                token
            } else {
                token.to_lowercase()
            });
        }
    }

    pq
}

fn split_tokens(input: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_quotes = false;
    for ch in input.chars() {
        match ch {
            '"' => in_quotes = !in_quotes,
            ' ' | '\t' if !in_quotes => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
            }
            _ => cur.push(ch),
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

fn parse_size_filter(expr: &str, min_out: &mut Option<u64>, max_out: &mut Option<u64>) {
    if let Some((a, b)) = expr.split_once("..") {
        *min_out = parse_human_bytes(a);
        *max_out = parse_human_bytes(b);
    } else if let Some(rest) = expr.strip_prefix(">=") {
        *min_out = parse_human_bytes(rest);
    } else if let Some(rest) = expr.strip_prefix('>') {
        *min_out = parse_human_bytes(rest).map(|v| v.saturating_add(1));
    } else if let Some(rest) = expr.strip_prefix("<=") {
        *max_out = parse_human_bytes(rest);
    } else if let Some(rest) = expr.strip_prefix('<') {
        *max_out = parse_human_bytes(rest).map(|v| v.saturating_sub(1));
    }
}

fn parse_human_bytes(s: &str) -> Option<u64> {
    let s = s.trim().to_lowercase();
    let (num_part, mult) = if let Some(n) = s.strip_suffix("gb").or_else(|| s.strip_suffix('g')) {
        (n, 1024u64 * 1024 * 1024)
    } else if let Some(n) = s.strip_suffix("mb").or_else(|| s.strip_suffix('m')) {
        (n, 1024u64 * 1024)
    } else if let Some(n) = s.strip_suffix("kb").or_else(|| s.strip_suffix('k')) {
        (n, 1024u64)
    } else if let Some(n) = s.strip_suffix('b') {
        (n, 1u64)
    } else {
        (s.as_str(), 1u64)
    };
    let val: f64 = num_part.trim().parse().ok()?;
    Some((val * mult as f64) as u64)
}

fn matches_query(e: &FileEntry, q: &ParsedQuery) -> bool {
    if q.only_files && e.is_dir {
        return false;
    }
    if q.only_folders && !e.is_dir {
        return false;
    }
    if let Some(d) = q.drive {
        if e.drive != d {
            return false;
        }
    }
    if !q.exts.is_empty() && !q.exts.contains(&e.ext_lower) {
        return false;
    }
    if let Some(min) = q.min_size {
        if e.size < min {
            return false;
        }
    }
    if let Some(max) = q.max_size {
        if e.size > max {
            return false;
        }
    }
    if !q.path_terms.is_empty() {
        let p_low = e.parent.to_lowercase();
        if !q.path_terms.iter().all(|pt| p_low.contains(pt)) {
            return false;
        }
    }
    let hay = if q.case_sensitive {
        &e.name
    } else {
        &e.name_lower
    };
    for t in &q.terms {
        if !hay.contains(t) {
            return false;
        }
    }
    for nt in &q.not_terms {
        if hay.contains(nt) {
            return false;
        }
    }
    if let Some(ref re) = q.regex {
        if !re.is_match(&e.name) {
            return false;
        }
    }
    true
}

fn parallel_walk_root(root: &str, max_items: usize) -> Vec<FileEntry> {
    let drive = root.chars().next().unwrap_or('C').to_ascii_uppercase();
    let mut out = Vec::with_capacity(65_536);
    for entry in JWalkDir::new(root)
        .skip_hidden(false)
        .follow_links(false)
        .into_iter()
        .flatten()
    {
        if entry.depth == 0 {
            continue;
        }
        let path = entry.path();
        let name = entry.file_name.to_string_lossy().to_string();
        let parent = path
            .parent()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_else(|| root.to_string());
        if is_ntfs_internal_meta(&name, &parent) {
            continue;
        }
        let is_dir = entry.file_type.is_dir();
        let ext_lower = if is_dir {
            String::new()
        } else {
            path.extension()
                .map(|s| s.to_string_lossy().to_lowercase())
                .unwrap_or_default()
        };
        let (size, modified_ts) = entry
            .metadata()
            .map(|m| {
                let ts = m
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                    .map(|d| d.as_secs() as i64)
                    .unwrap_or(0);
                (if is_dir { 0 } else { m.len() }, ts)
            })
            .unwrap_or((0, 0));

        out.push(FileEntry {
            name_lower: name.to_lowercase(),
            name,
            parent,
            ext_lower,
            size,
            modified_ts,
            is_dir,
            drive,
        });
        if out.len() >= max_items {
            break;
        }
    }
    out
}

#[cfg(windows)]
fn enumerate_ntfs_mft(drive_letter: char) -> Result<(Vec<FileEntry>, VolumeJournalState), String> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{CloseHandle, GENERIC_READ};
    use windows::Win32::Storage::FileSystem::{
        CreateFileW, FILE_ATTRIBUTE_DIRECTORY, FILE_FLAG_BACKUP_SEMANTICS, FILE_SHARE_DELETE,
        FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
    };
    use windows::Win32::System::Ioctl::{
        FSCTL_ENUM_USN_DATA, FSCTL_QUERY_USN_JOURNAL, MFT_ENUM_DATA_V0, USN_JOURNAL_DATA_V0,
        USN_RECORD_V2,
    };
    use windows::Win32::System::IO::DeviceIoControl;

    let vol_path = format!(r"\\.\{}:", drive_letter);
    let wide: Vec<u16> = OsStr::new(&vol_path).encode_wide().chain(Some(0)).collect();

    let handle = unsafe {
        CreateFileW(
            PCWSTR(wide.as_ptr()),
            GENERIC_READ.0,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            None,
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS,
            None,
        )
        .map_err(|e| format!("打开卷 {} 失败: {e}", vol_path))?
    };

    let mut journal = USN_JOURNAL_DATA_V0::default();
    let mut bytes_ret = 0u32;
    let q_ok = unsafe {
        DeviceIoControl(
            handle,
            FSCTL_QUERY_USN_JOURNAL,
            None,
            0,
            Some((&mut journal as *mut USN_JOURNAL_DATA_V0).cast()),
            std::mem::size_of::<USN_JOURNAL_DATA_V0>() as u32,
            Some(&mut bytes_ret),
            None,
        )
        .is_ok()
    };

    if !q_ok {
        unsafe {
            let _ = CloseHandle(handle);
        }
        return Err("卷未启用 NTFS USN Journal".into());
    }

    struct RawNode {
        name: String,
        parent_frn: u64,
        is_dir: bool,
    }

    let mut nodes: HashMap<u64, RawNode> = HashMap::with_capacity(200_000);
    let mut med = MFT_ENUM_DATA_V0 {
        StartFileReferenceNumber: 0,
        LowUsn: 0,
        HighUsn: journal.NextUsn,
    };
    let mut buffer = vec![0u8; 64 * 1024];

    loop {
        let mut returned = 0u32;
        let ok = unsafe {
            DeviceIoControl(
                handle,
                FSCTL_ENUM_USN_DATA,
                Some((&med as *const MFT_ENUM_DATA_V0).cast()),
                std::mem::size_of::<MFT_ENUM_DATA_V0>() as u32,
                Some(buffer.as_mut_ptr().cast()),
                buffer.len() as u32,
                Some(&mut returned),
                None,
            )
            .is_ok()
        };
        if !ok || returned <= 8 {
            break;
        }
        let next_frn = u64::from_le_bytes(buffer[0..8].try_into().unwrap());
        let mut offset = 8usize;
        let limit = returned as usize;
        while offset + std::mem::size_of::<USN_RECORD_V2>() <= limit {
            let rec = unsafe { &*(buffer.as_ptr().add(offset) as *const USN_RECORD_V2) };
            let rec_len = rec.RecordLength as usize;
            if rec_len == 0 || offset + rec_len > limit {
                break;
            }
            if rec.MajorVersion == 2 {
                let name_off = offset + rec.FileNameOffset as usize;
                let name_bytes = rec.FileNameLength as usize;
                if name_off + name_bytes <= limit {
                    let u16s: Vec<u16> = buffer[name_off..name_off + name_bytes]
                        .chunks_exact(2)
                        .map(|c| u16::from_le_bytes([c[0], c[1]]))
                        .collect();
                    let name = String::from_utf16_lossy(&u16s);
                    let is_dir = (rec.FileAttributes & FILE_ATTRIBUTE_DIRECTORY.0) != 0;
                    nodes.insert(
                        rec.FileReferenceNumber,
                        RawNode {
                            name,
                            parent_frn: rec.ParentFileReferenceNumber,
                            is_dir,
                        },
                    );
                }
            }
            offset += rec_len;
        }
        med.StartFileReferenceNumber = next_frn;
    }

    unsafe {
        let _ = CloseHandle(handle);
    }

    let root_prefix = format!("{}:\\", drive_letter);
    let mut dir_path_cache: HashMap<u64, String> = HashMap::with_capacity(nodes.len() / 6 + 64);

    fn resolve_dir_path(
        frn: u64,
        nodes: &HashMap<u64, RawNode>,
        cache: &mut HashMap<u64, String>,
        root: &str,
        depth: u8,
    ) -> String {
        if depth > 64 {
            return root.to_string();
        }
        if let Some(cached) = cache.get(&frn) {
            return cached.clone();
        }
        let Some(node) = nodes.get(&frn) else {
            return root.to_string();
        };
        if node.parent_frn == frn {
            return root.to_string();
        }
        let parent_path = resolve_dir_path(node.parent_frn, nodes, cache, root, depth + 1);
        let full = if parent_path.ends_with('\\') {
            format!("{}{}", parent_path, node.name)
        } else {
            format!("{}\\{}", parent_path, node.name)
        };
        cache.insert(frn, full.clone());
        full
    }

    let mut entries = Vec::with_capacity(nodes.len());
    for (_, node) in &nodes {
        let parent = resolve_dir_path(node.parent_frn, &nodes, &mut dir_path_cache, &root_prefix, 0);
        if is_ntfs_internal_meta(&node.name, &parent) {
            continue;
        }
        let ext_lower = if node.is_dir {
            String::new()
        } else {
            Path::new(&node.name)
                .extension()
                .map(|s| s.to_string_lossy().to_lowercase())
                .unwrap_or_default()
        };
        entries.push(FileEntry {
            name_lower: node.name.to_lowercase(),
            name: node.name.clone(),
            parent,
            ext_lower,
            size: 0,
            modified_ts: 0,
            is_dir: node.is_dir,
            drive: drive_letter.to_ascii_uppercase(),
        });
    }

    let jstate = VolumeJournalState {
        drive: drive_letter.to_ascii_uppercase(),
        journal_id: journal.UsnJournalID,
        next_usn: journal.NextUsn,
    };

    Ok((entries, jstate))
}

#[cfg(not(windows))]
fn enumerate_ntfs_mft(_drive_letter: char) -> Result<(Vec<FileEntry>, VolumeJournalState), String> {
    Err("非 Windows 平台".into())
}
