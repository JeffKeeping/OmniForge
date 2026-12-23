use crate::core::system::{app_data_dir, is_elevated, list_drives, trim_current_process_working_set};
use jwalk::WalkDir as JWalkDir;
use parking_lot::RwLock;
use rayon::prelude::*;
use regex::RegexBuilder;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{BufReader, BufWriter};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Instant, UNIX_EPOCH};

pub type RepaintCallback = Arc<dyn Fn() + Send + Sync>;

const FLAG_IS_DIR: u16 = 1;

/// Compact 32-byte entry with ZERO per-file heap allocations.
/// Filenames and unique parent directories are packed into two contiguous string arenas.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
struct CompactEntry {
    name_off: u32,
    name_len: u16,
    flags: u16,
    parent_id: u32,
    size: u64,
    modified_ts: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct IndexMeta {
    roots: Vec<String>,
    indexed_files: usize,
    indexed_dirs: usize,
    engine_mode: String,
    last_build_ms: u64,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct CompactIndexData {
    entries: Vec<CompactEntry>,
    name_arena: String,
    dir_arena: String,
    dir_spans: Vec<(u32, u16)>,
}

impl CompactIndexData {
    #[inline]
    fn entry_name(&self, e: &CompactEntry) -> &str {
        let start = e.name_off as usize;
        let end = start + e.name_len as usize;
        self.name_arena.get(start..end).unwrap_or("")
    }

    #[inline]
    fn entry_dir(&self, e: &CompactEntry) -> &str {
        if let Some(&(off, len)) = self.dir_spans.get(e.parent_id as usize) {
            let start = off as usize;
            let end = start + len as usize;
            self.dir_arena.get(start..end).unwrap_or("")
        } else {
            ""
        }
    }

    #[inline]
    fn is_dir(e: &CompactEntry) -> bool {
        (e.flags & FLAG_IS_DIR) != 0
    }

    fn counts(&self) -> (usize, usize) {
        let dirs = self.entries.iter().filter(|e| Self::is_dir(e)).count();
        let files = self.entries.len().saturating_sub(dirs);
        (files, dirs)
    }

    fn shrink_to_fit(&mut self) {
        self.entries.shrink_to_fit();
        self.name_arena.shrink_to_fit();
        self.dir_arena.shrink_to_fit();
        self.dir_spans.shrink_to_fit();
    }

    fn find_or_insert_dir(&mut self, dir: &str) -> Option<u32> {
        for (idx, &(off, len)) in self.dir_spans.iter().enumerate() {
            let s = self
                .dir_arena
                .get(off as usize..(off as usize + len as usize))
                .unwrap_or("");
            if s.eq_ignore_ascii_case(dir) {
                return Some(idx as u32);
            }
        }
        if dir.len() > u16::MAX as usize || self.dir_arena.len() + dir.len() > u32::MAX as usize {
            return None;
        }
        let off = self.dir_arena.len() as u32;
        self.dir_arena.push_str(dir);
        let id = self.dir_spans.len() as u32;
        self.dir_spans.push((off, dir.len() as u16));
        Some(id)
    }

    fn upsert_path(&mut self, full_path: &str) -> bool {
        let p = Path::new(full_path);
        let Ok(meta) = fs::metadata(p) else {
            return false;
        };
        let Some(name_os) = p.file_name() else {
            return false;
        };
        let name = name_os.to_string_lossy();
        let parent = p
            .parent()
            .map(|s| s.to_string_lossy())
            .unwrap_or_default();
        if is_ntfs_internal_meta(&name, &parent) {
            return false;
        }
        let is_dir = meta.is_dir();
        let size = if is_dir { 0 } else { meta.len() };
        let modified_ts = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);

        let Some(parent_id) = self.find_or_insert_dir(&parent) else {
            return false;
        };

        // Check existing entry
        let mut found_idx = None;
        for (idx, e) in self.entries.iter().enumerate() {
            if e.parent_id == parent_id && self.entry_name(e).eq_ignore_ascii_case(&name) {
                found_idx = Some(idx);
                break;
            }
        }
        if let Some(idx) = found_idx {
            self.entries[idx].size = size;
            self.entries[idx].modified_ts = modified_ts;
            self.entries[idx].flags = if is_dir { FLAG_IS_DIR } else { 0 };
            return true;
        }

        if name.len() > u16::MAX as usize || self.name_arena.len() + name.len() > u32::MAX as usize
        {
            return false;
        }
        let name_off = self.name_arena.len() as u32;
        self.name_arena.push_str(&name);
        self.entries.push(CompactEntry {
            name_off,
            name_len: name.len() as u16,
            flags: if is_dir { FLAG_IS_DIR } else { 0 },
            parent_id,
            size,
            modified_ts,
        });
        true
    }

    fn remove_path(&mut self, full_path: &str) -> bool {
        let p = Path::new(full_path);
        let Some(name_os) = p.file_name() else {
            return false;
        };
        let name = name_os.to_string_lossy();
        let parent = p
            .parent()
            .map(|s| s.to_string_lossy())
            .unwrap_or_default();

        let mut target_parent_id = None;
        for (idx, &(off, len)) in self.dir_spans.iter().enumerate() {
            let s = self
                .dir_arena
                .get(off as usize..(off as usize + len as usize))
                .unwrap_or("");
            if s.eq_ignore_ascii_case(&parent) {
                target_parent_id = Some(idx as u32);
                break;
            }
        }
        let Some(pid) = target_parent_id else {
            return false;
        };

        let mut removed = false;
        let mut i = 0;
        while i < self.entries.len() {
            let e = self.entries[i];
            if e.parent_id == pid && self.entry_name(&e).eq_ignore_ascii_case(&name) {
                self.entries.swap_remove(i);
                removed = true;
            } else {
                i += 1;
            }
        }
        removed
    }
}

struct CompactBuilder {
    data: CompactIndexData,
    dir_map: HashMap<String, u32>,
}

impl CompactBuilder {
    fn with_capacity(entry_cap: usize) -> Self {
        Self {
            data: CompactIndexData {
                entries: Vec::with_capacity(entry_cap),
                name_arena: String::with_capacity(entry_cap * 18),
                dir_arena: String::with_capacity((entry_cap / 8).max(1024) * 48),
                dir_spans: Vec::with_capacity((entry_cap / 8).max(1024)),
            },
            dir_map: HashMap::with_capacity((entry_cap / 8).max(1024)),
        }
    }

    fn intern_dir(&mut self, dir: &str) -> Option<u32> {
        if let Some(&id) = self.dir_map.get(dir) {
            return Some(id);
        }
        if dir.len() > u16::MAX as usize
            || self.data.dir_arena.len() + dir.len() > u32::MAX as usize
        {
            return None;
        }
        let off = self.data.dir_arena.len() as u32;
        self.data.dir_arena.push_str(dir);
        let id = self.data.dir_spans.len() as u32;
        self.data.dir_spans.push((off, dir.len() as u16));
        self.dir_map.insert(dir.to_string(), id);
        Some(id)
    }

    fn push(&mut self, name: &str, parent: &str, size: u64, modified_ts: i64, is_dir: bool) {
        if is_ntfs_internal_meta(name, parent) {
            return;
        }
        if name.len() > u16::MAX as usize
            || self.data.name_arena.len() + name.len() > u32::MAX as usize
        {
            return;
        }
        let Some(parent_id) = self.intern_dir(parent) else {
            return;
        };
        let name_off = self.data.name_arena.len() as u32;
        self.data.name_arena.push_str(name);
        self.data.entries.push(CompactEntry {
            name_off,
            name_len: name.len() as u16,
            flags: if is_dir { FLAG_IS_DIR } else { 0 },
            parent_id,
            size,
            modified_ts,
        });
    }

    fn finish(mut self) -> CompactIndexData {
        drop(self.dir_map);
        self.data.shrink_to_fit();
        self.data
    }
}

// Legacy v1/v2 formats kept solely for one-time transparent disk migration
#[derive(Deserialize)]
struct LegacyFileEntry {
    name: String,
    #[allow(dead_code)]
    name_lower: String,
    parent: String,
    #[allow(dead_code)]
    ext_lower: String,
    size: u64,
    modified_ts: i64,
    is_dir: bool,
    #[allow(dead_code)]
    drive: char,
}

#[derive(Deserialize)]
struct LegacyVolumeJournalState {
    #[allow(dead_code)]
    drive: char,
    #[allow(dead_code)]
    journal_id: u64,
    #[allow(dead_code)]
    next_usn: i64,
}

#[derive(Deserialize)]
struct LegacyIndexSnapshotV2 {
    roots: Vec<String>,
    #[allow(dead_code)]
    journals: Vec<LegacyVolumeJournalState>,
    entries: Vec<LegacyFileEntry>,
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
    if name.starts_with('$') {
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
    }
    if parent.contains('$') {
        let p = parent.to_ascii_lowercase();
        if p.contains("\\$rmmetadata") || p.contains("\\$extend") || p.contains("\\$txf") {
            return true;
        }
    }
    false
}

pub struct FileIndexer {
    data: Arc<RwLock<Option<CompactIndexData>>>,
    meta: Arc<RwLock<IndexMeta>>,
    status: Arc<RwLock<IndexStatus>>,
    pending_upserts: Arc<RwLock<Vec<String>>>,
    indexing_flag: Arc<AtomicBool>,
    meta_path: PathBuf,
    cache_v3_path: PathBuf,
    cache_v2_path: PathBuf,
    cache_v1_path: PathBuf,
}

impl FileIndexer {
    /// Zero-RAM startup: reads ONLY the tiny ~200-byte `index_meta.bin` header.
    /// The actual file index is loaded lazily only when the user opens File Search,
    /// and unloaded immediately when leaving File Search.
    pub fn new() -> Self {
        let dir = app_data_dir();
        let meta_path = dir.join("index_meta.bin");
        let cache_v3_path = dir.join("index_v3.bin");
        let cache_v2_path = dir.join("index_v2.bin");
        let cache_v1_path = dir.join("index_v1.bin");

        let mut meta = IndexMeta {
            roots: Vec::new(),
            indexed_files: 0,
            indexed_dirs: 0,
            engine_mode: "IDLE".to_string(),
            last_build_ms: 0,
        };
        let mut msg = "按需建立索引".to_string();

        if cache_v3_path.exists() {
            if let Ok(file) = File::open(&meta_path) {
                if let Ok(m) = bincode::deserialize_from::<_, IndexMeta>(BufReader::new(file)) {
                    meta = m;
                    msg = format!("已就绪（{} 条）", meta.indexed_files + meta.indexed_dirs);
                }
            }
        } else if cache_v2_path.exists() || cache_v1_path.exists() {
            meta.engine_mode = "LAZY_MIGRATE".to_string();
            msg = "本地索引待按需加载".to_string();
        }

        let status = IndexStatus {
            indexing: false,
            engine_mode: meta.engine_mode.clone(),
            indexed_files: meta.indexed_files,
            indexed_dirs: meta.indexed_dirs,
            indexed_roots: meta.roots.clone(),
            last_build_ms: meta.last_build_ms,
            watcher_active: false,
            message: msg,
        };

        Self {
            data: Arc::new(RwLock::new(None)),
            meta: Arc::new(RwLock::new(meta)),
            status: Arc::new(RwLock::new(status)),
            pending_upserts: Arc::new(RwLock::new(Vec::new())),
            indexing_flag: Arc::new(AtomicBool::new(false)),
            meta_path,
            cache_v3_path,
            cache_v2_path,
            cache_v1_path,
        }
    }

    pub fn get_status(&self) -> IndexStatus {
        self.status.read().clone()
    }

    fn save_data_and_meta(&self, data: &CompactIndexData, meta: &IndexMeta) {
        if let Ok(file) = File::create(&self.cache_v3_path) {
            let mut writer = BufWriter::with_capacity(64 * 1024, file);
            let _ = bincode::serialize_into(&mut writer, data);
        }
        if let Ok(file) = File::create(&self.meta_path) {
            let mut writer = BufWriter::new(file);
            let _ = bincode::serialize_into(&mut writer, meta);
        }
    }

    /// Lazily loads compact `index_v3.bin` into memory (or transparently migrates legacy v1/v2 once).
    fn ensure_loaded(&self, on_update: Option<&RepaintCallback>) {
        if self.data.read().is_some() {
            return;
        }

        let loaded_opt: Option<(CompactIndexData, Option<IndexMeta>)> =
            if self.cache_v3_path.exists() {
                File::open(&self.cache_v3_path)
                    .ok()
                    .and_then(|f| {
                        bincode::deserialize_from::<_, CompactIndexData>(BufReader::with_capacity(
                            64 * 1024,
                            f,
                        ))
                        .ok()
                    })
                    .map(|d| (d, None))
            } else if self.cache_v2_path.exists() {
                // One-time migration from legacy v2 snapshot -> compact v3 (~70% smaller)
                File::open(&self.cache_v2_path)
                    .ok()
                    .and_then(|f| {
                        bincode::deserialize_from::<_, LegacyIndexSnapshotV2>(
                            BufReader::with_capacity(64 * 1024, f),
                        )
                        .ok()
                    })
                    .map(|legacy| {
                        let mut builder = CompactBuilder::with_capacity(legacy.entries.len());
                        for e in legacy.entries {
                            builder.push(&e.name, &e.parent, e.size, e.modified_ts, e.is_dir);
                        }
                        let compact = builder.finish();
                        let (files, dirs) = compact.counts();
                        let meta = IndexMeta {
                            roots: if legacy.roots.is_empty() {
                                default_index_roots()
                            } else {
                                legacy.roots
                            },
                            indexed_files: files,
                            indexed_dirs: dirs,
                            engine_mode: "CACHED".to_string(),
                            last_build_ms: 0,
                        };
                        self.save_data_and_meta(&compact, &meta);
                        let _ = fs::remove_file(&self.cache_v2_path);
                        let _ = fs::remove_file(&self.cache_v1_path);
                        (compact, Some(meta))
                    })
            } else if self.cache_v1_path.exists() {
                File::open(&self.cache_v1_path)
                    .ok()
                    .and_then(|f| {
                        bincode::deserialize_from::<_, Vec<LegacyFileEntry>>(
                            BufReader::with_capacity(64 * 1024, f),
                        )
                        .ok()
                    })
                    .map(|legacy| {
                        let mut builder = CompactBuilder::with_capacity(legacy.len());
                        for e in legacy {
                            builder.push(&e.name, &e.parent, e.size, e.modified_ts, e.is_dir);
                        }
                        let compact = builder.finish();
                        let (files, dirs) = compact.counts();
                        let meta = IndexMeta {
                            roots: default_index_roots(),
                            indexed_files: files,
                            indexed_dirs: dirs,
                            engine_mode: "CACHED".to_string(),
                            last_build_ms: 0,
                        };
                        self.save_data_and_meta(&compact, &meta);
                        let _ = fs::remove_file(&self.cache_v1_path);
                        (compact, Some(meta))
                    })
            } else {
                None
            };

        if let Some((mut compact, migrated_meta)) = loaded_opt {
            let pending: Vec<String> = {
                let mut p = self.pending_upserts.write();
                std::mem::take(&mut *p)
            };
            let mut dirty = false;
            for path in pending {
                if compact.upsert_path(&path) {
                    dirty = true;
                }
            }

            let (files, dirs) = compact.counts();
            let mut m = migrated_meta.unwrap_or_else(|| self.meta.read().clone());
            m.indexed_files = files;
            m.indexed_dirs = dirs;
            if m.engine_mode.is_empty() || m.engine_mode == "LAZY_MIGRATE" {
                m.engine_mode = "CACHED".to_string();
            }
            if dirty {
                self.save_data_and_meta(&compact, &m);
            }

            *self.meta.write() = m.clone();
            {
                let mut st = self.status.write();
                st.indexed_files = files;
                st.indexed_dirs = dirs;
                st.indexed_roots = m.roots;
                st.engine_mode = m.engine_mode;
                st.watcher_active = false;
                st.message = format!("已就绪（{} 条）", files + dirs);
            }
            *self.data.write() = Some(compact);
            trim_current_process_working_set();
            if let Some(cb) = on_update {
                cb();
            }
        }
    }

    /// Drops the in-memory index when leaving File Search and returns freed RAM to Windows.
    pub fn unload(&self) {
        if self.indexing_flag.load(Ordering::SeqCst) {
            return;
        }
        let dropped = self.data.write().take();
        if dropped.is_some() {
            drop(dropped);
            trim_current_process_working_set();
        }
    }

    pub fn upsert_path(&self, full_path: &str) {
        let mut guard = self.data.write();
        if let Some(ref mut compact) = *guard {
            if compact.upsert_path(full_path) {
                let (files, dirs) = compact.counts();
                let mut m = self.meta.write();
                m.indexed_files = files;
                m.indexed_dirs = dirs;
                let mut st = self.status.write();
                st.indexed_files = files;
                st.indexed_dirs = dirs;
                self.save_data_and_meta(compact, &m);
            }
        } else {
            // Defer insertion until File Search loads the index
            let mut pending = self.pending_upserts.write();
            if pending.len() < 1024 {
                pending.push(full_path.to_string());
            }
        }
    }

    pub fn remove_path(&self, full_path: &str) {
        let mut guard = self.data.write();
        if let Some(ref mut compact) = *guard {
            if compact.remove_path(full_path) {
                let (files, dirs) = compact.counts();
                let mut m = self.meta.write();
                m.indexed_files = files;
                m.indexed_dirs = dirs;
                let mut st = self.status.write();
                st.indexed_files = files;
                st.indexed_dirs = dirs;
                self.save_data_and_meta(compact, &m);
            }
        }
    }

    pub fn rebuild_index(
        self: &Arc<Self>,
        on_update: Option<RepaintCallback>,
        custom_roots: Vec<String>,
    ) -> Result<(), String> {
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
            if let Some(ref cb) = on_update {
                cb();
            }

            // Release previous index before building to minimize peak RAM
            *indexer.data.write() = None;

            let mut builder = CompactBuilder::with_capacity(150_000);
            let mut used_mft = false;

            for root in &roots {
                let is_drive_root = root.len() <= 3 && root.ends_with('\\');
                if admin && is_drive_root {
                    if let Some(letter) = root.chars().next() {
                        if enumerate_ntfs_mft_into(letter, &mut builder).is_ok() {
                            used_mft = true;
                            continue;
                        }
                    }
                }
                parallel_walk_root_into(root, 350_000, &mut builder);
            }

            let compact = builder.finish();
            let (file_cnt, dir_cnt) = compact.counts();
            let elapsed_ms = start.elapsed().as_millis() as u64;
            let engine_mode = if used_mft {
                "NTFS_MFT".to_string()
            } else {
                "CACHED".to_string()
            };

            let meta = IndexMeta {
                roots: roots.clone(),
                indexed_files: file_cnt,
                indexed_dirs: dir_cnt,
                engine_mode: engine_mode.clone(),
                last_build_ms: elapsed_ms,
            };

            indexer.save_data_and_meta(&compact, &meta);
            let _ = fs::remove_file(&indexer.cache_v2_path);
            let _ = fs::remove_file(&indexer.cache_v1_path);

            *indexer.data.write() = Some(compact);
            *indexer.meta.write() = meta;
            indexer.pending_upserts.write().clear();

            {
                let mut st = indexer.status.write();
                st.indexing = false;
                st.engine_mode = engine_mode;
                st.indexed_files = file_cnt;
                st.indexed_dirs = dir_cnt;
                st.last_build_ms = elapsed_ms;
                st.watcher_active = false;
                st.message = format!("已就绪（{} 条）", file_cnt + dir_cnt);
            }

            indexer.indexing_flag.store(false, Ordering::SeqCst);
            trim_current_process_working_set();
            if let Some(ref cb) = on_update {
                cb();
            }
        });

        Ok(())
    }

    pub fn search(&self, on_update: Option<&RepaintCallback>, req: &SearchRequest) -> SearchResponse {
        let start = Instant::now();
        self.ensure_loaded(on_update);

        let guard = self.data.read();
        let Some(ref compact) = *guard else {
            return SearchResponse {
                items: Vec::new(),
                total_matches: 0,
                indexed_total: 0,
                elapsed_us: start.elapsed().as_micros() as u64,
            };
        };

        let entries = &compact.entries;
        let indexed_total = entries.len();
        let parsed = parse_search_query(&req.query, req.case_sensitive, req.use_regex);

        let mut matched_indices: Vec<usize> = (0..entries.len())
            .into_par_iter()
            .filter(|&i| matches_query(compact, &entries[i], &parsed))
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
                let ord = compact
                    .entry_dir(&entries[a])
                    .cmp(compact.entry_dir(&entries[b]));
                if req.sort_desc { ord.reverse() } else { ord }
            }),
            _ => matched_indices.par_sort_unstable_by(|&a, &b| {
                let na = compact.entry_name(&entries[a]);
                let nb = compact.entry_name(&entries[b]);
                let ord = cmp_ascii_case_insensitive(na, nb);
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
                let name = compact.entry_name(e);
                let parent = compact.entry_dir(e);
                let is_dir = CompactIndexData::is_dir(e);
                let full_path = if parent.ends_with('\\') {
                    format!("{}{}", parent, name)
                } else {
                    format!("{}\\{}", parent, name)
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
                            (if is_dir { 0 } else { m.len() }, ts)
                        })
                        .unwrap_or((e.size, e.modified_ts))
                } else {
                    (e.size, e.modified_ts)
                };

                SearchItem {
                    name: name.to_string(),
                    parent: parent.to_string(),
                    full_path,
                    ext: entry_ext(name, is_dir).to_ascii_lowercase(),
                    size,
                    modified_ts,
                    is_dir,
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

#[inline]
fn entry_ext(name: &str, is_dir: bool) -> &str {
    if is_dir {
        return "";
    }
    match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() => ext,
        _ => "",
    }
}

#[inline]
fn cmp_ascii_case_insensitive(a: &str, b: &str) -> std::cmp::Ordering {
    a.bytes()
        .map(|c| c.to_ascii_lowercase())
        .cmp(b.bytes().map(|c| c.to_ascii_lowercase()))
}

#[inline]
fn contains_case_insensitive(haystack: &str, needle_lower: &str) -> bool {
    let nb = needle_lower.as_bytes();
    if nb.is_empty() {
        return true;
    }
    let hb = haystack.as_bytes();
    if nb.len() > hb.len() {
        return false;
    }
    if haystack.is_ascii() && needle_lower.is_ascii() {
        let first = nb[0];
        let last = hb.len() - nb.len();
        let mut i = 0;
        while i <= last {
            if hb[i].to_ascii_lowercase() == first {
                let mut ok = true;
                let mut j = 1;
                while j < nb.len() {
                    if hb[i + j].to_ascii_lowercase() != nb[j] {
                        ok = false;
                        break;
                    }
                    j += 1;
                }
                if ok {
                    return true;
                }
            }
            i += 1;
        }
        return false;
    }
    haystack.to_lowercase().contains(needle_lower)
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
    drive: Option<u8>,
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
            if let Some(b) = rest.as_bytes().first() {
                pq.drive = Some(b.to_ascii_uppercase());
            }
        } else if let Some(rest) = token.strip_prefix("regex:") {
            pq.regex = RegexBuilder::new(rest)
                .case_insensitive(!case_sensitive)
                .build()
                .ok();
        } else if let Some(rest) = token.strip_prefix('!') {
            if !rest.is_empty() {
                pq.not_terms.push(if case_sensitive {
                    rest.to_string()
                } else {
                    rest.to_lowercase()
                });
            }
        } else if let Some(rest) = token.strip_prefix('-') {
            if !rest.is_empty() {
                pq.not_terms.push(if case_sensitive {
                    rest.to_string()
                } else {
                    rest.to_lowercase()
                });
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

fn matches_query(compact: &CompactIndexData, e: &CompactEntry, q: &ParsedQuery) -> bool {
    let is_dir = CompactIndexData::is_dir(e);
    if q.only_files && is_dir {
        return false;
    }
    if q.only_folders && !is_dir {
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
    if let Some(d) = q.drive {
        let dir = compact.entry_dir(e);
        if dir.as_bytes().first().map(|b| b.to_ascii_uppercase()) != Some(d) {
            return false;
        }
    }

    let name = compact.entry_name(e);

    if !q.exts.is_empty() {
        let ext = entry_ext(name, is_dir);
        if ext.is_empty() || !q.exts.iter().any(|x| ext.eq_ignore_ascii_case(x)) {
            return false;
        }
    }

    if !q.path_terms.is_empty() {
        let dir = compact.entry_dir(e);
        if !q
            .path_terms
            .iter()
            .all(|pt| contains_case_insensitive(dir, pt))
        {
            return false;
        }
    }

    if q.case_sensitive {
        for t in &q.terms {
            if !name.contains(t.as_str()) {
                return false;
            }
        }
        for nt in &q.not_terms {
            if name.contains(nt.as_str()) {
                return false;
            }
        }
    } else {
        for t in &q.terms {
            if !contains_case_insensitive(name, t) {
                return false;
            }
        }
        for nt in &q.not_terms {
            if contains_case_insensitive(name, nt) {
                return false;
            }
        }
    }

    if let Some(ref re) = q.regex {
        if !re.is_match(name) {
            return false;
        }
    }
    true
}

fn parallel_walk_root_into(root: &str, max_items: usize, builder: &mut CompactBuilder) {
    let mut count = 0usize;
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
        let name = entry.file_name.to_string_lossy();
        let parent = path
            .parent()
            .map(|p| p.to_string_lossy())
            .unwrap_or_else(|| std::borrow::Cow::Borrowed(root));
        let is_dir = entry.file_type.is_dir();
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

        builder.push(&name, &parent, size, modified_ts, is_dir);
        count += 1;
        if count >= max_items {
            break;
        }
    }
}

#[cfg(windows)]
fn enumerate_ntfs_mft_into(drive_letter: char, builder: &mut CompactBuilder) -> Result<(), String> {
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

    for node in nodes.values() {
        let parent =
            resolve_dir_path(node.parent_frn, &nodes, &mut dir_path_cache, &root_prefix, 0);
        builder.push(&node.name, &parent, 0, 0, node.is_dir);
    }

    Ok(())
}

#[cfg(not(windows))]
fn enumerate_ntfs_mft_into(_drive_letter: char, _builder: &mut CompactBuilder) -> Result<(), String> {
    Err("非 Windows 平台".into())
}
