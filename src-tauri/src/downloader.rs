use crate::system::{app_data_dir, default_download_dir};
use chrono::Utc;
use futures_util::StreamExt;
use parking_lot::RwLock;
use reqwest::header::{HeaderMap, HeaderName, HeaderValue, CONTENT_DISPOSITION, RANGE, USER_AGENT};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};
use url::Url;
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum DownloadStatus {
    Queued,
    Probing,
    Downloading,
    Paused,
    Completed,
    Failed,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChunkState {
    pub index: usize,
    pub start: u64,
    pub end: u64,
    pub downloaded: u64,
    pub done: bool,
    pub active: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DownloadTask {
    pub id: String,
    pub url: String,
    pub filename: String,
    pub save_path: String,
    pub category: String,
    pub total_bytes: u64,
    pub downloaded_bytes: u64,
    pub speed_bps: u64,
    pub eta_seconds: Option<u64>,
    pub threads: usize,
    pub supports_range: bool,
    pub status: DownloadStatus,
    pub error: Option<String>,
    pub created_at: String,
    pub completed_at: Option<String>,
    pub speed_limit_kbps: u64,
    pub referer: Option<String>,
    pub sha256: Option<String>,
    pub chunks: Vec<ChunkState>,
    pub speed_history: Vec<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProbeResult {
    pub url: String,
    pub filename: String,
    pub total_bytes: u64,
    pub supports_range: bool,
    pub content_type: String,
    pub category: String,
    pub suggested_dir: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NewDownloadRequest {
    pub url: String,
    pub filename: Option<String>,
    pub save_dir: Option<String>,
    pub threads: Option<usize>,
    pub speed_limit_kbps: Option<u64>,
    pub referer: Option<String>,
    pub auto_categorize: Option<bool>,
}

pub struct DownloadManager {
    pub tasks: Arc<RwLock<Vec<DownloadTask>>>,
    controls: Arc<RwLock<HashMap<String, Arc<AtomicBool>>>>,
    client: reqwest::Client,
    store_path: PathBuf,
    on_complete_hook: Arc<RwLock<Option<Arc<dyn Fn(&str) + Send + Sync>>>>,
}

impl DownloadManager {
    pub fn new() -> Self {
        let client = reqwest::Client::builder()
            .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) OmniForge/1.0")
            .connect_timeout(Duration::from_secs(20))
            .pool_max_idle_per_host(32)
            .build()
            .expect("failed to build reqwest client");

        let store_path = app_data_dir().join("downloads.json");
        let mut loaded: Vec<DownloadTask> = fs::read_to_string(&store_path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();

        // Any previously running task becomes Paused on restart so user can cleanly resume
        for t in &mut loaded {
            if matches!(t.status, DownloadStatus::Downloading | DownloadStatus::Probing | DownloadStatus::Queued) {
                t.status = DownloadStatus::Paused;
                t.speed_bps = 0;
                t.eta_seconds = None;
                for c in &mut t.chunks {
                    c.active = false;
                }
            }
        }

        Self {
            tasks: Arc::new(RwLock::new(loaded)),
            controls: Arc::new(RwLock::new(HashMap::new())),
            client,
            store_path,
            on_complete_hook: Arc::new(RwLock::new(None)),
        }
    }

    pub fn set_on_complete_hook(&self, hook: Arc<dyn Fn(&str) + Send + Sync>) {
        *self.on_complete_hook.write() = Some(hook);
    }

    pub fn list_tasks(&self) -> Vec<DownloadTask> {
        self.tasks.read().clone()
    }

    fn persist(&self) {
        let snapshot = self.tasks.read().clone();
        if let Ok(json) = serde_json::to_string_pretty(&snapshot) {
            let _ = fs::write(&self.store_path, json);
        }
    }

    pub async fn probe_url(&self, raw_url: &str, referer: Option<String>) -> Result<ProbeResult, String> {
        let parsed = Url::parse(raw_url.trim()).map_err(|e| format!("无效链接: {e}"))?;
        let mut headers = HeaderMap::new();
        if let Some(ref rf) = referer {
            if let Ok(val) = HeaderValue::from_str(rf) {
                headers.insert(HeaderName::from_static("referer"), val);
            }
        }

        let mut total_bytes = 0u64;
        let mut supports_range = false;
        let mut content_type = "application/octet-stream".to_string();
        let mut filename = filename_from_url(&parsed);

        // Try HEAD first
        if let Ok(resp) = self.client.head(parsed.clone()).headers(headers.clone()).send().await {
            if resp.status().is_success() {
                if let Some(cd) = resp.headers().get(CONTENT_DISPOSITION).and_then(|v| v.to_str().ok()) {
                    if let Some(parsed_name) = parse_content_disposition(cd) {
                        filename = parsed_name;
                    }
                }
                if let Some(ct) = resp.headers().get("content-type").and_then(|v| v.to_str().ok()) {
                    content_type = ct.split(';').next().unwrap_or(ct).trim().to_string();
                }
                if let Some(ar) = resp.headers().get("accept-ranges").and_then(|v| v.to_str().ok()) {
                    supports_range = ar.to_lowercase().contains("bytes");
                }
                total_bytes = resp.content_length().unwrap_or(0);
            }
        }

        // Fallback Range GET bytes=0-0 if HEAD lacked size or range info
        if total_bytes == 0 || !supports_range {
            let mut rheaders = headers.clone();
            rheaders.insert(RANGE, HeaderValue::from_static("bytes=0-0"));
            if let Ok(resp) = self.client.get(parsed.clone()).headers(rheaders).send().await {
                if resp.status().as_u16() == 206 {
                    supports_range = true;
                    if let Some(cr) = resp.headers().get("content-range").and_then(|v| v.to_str().ok()) {
                        if let Some(total_str) = cr.rsplit('/').next() {
                            if let Ok(sz) = total_str.trim().parse::<u64>() {
                                total_bytes = sz;
                            }
                        }
                    }
                } else if resp.status().is_success() && total_bytes == 0 {
                    total_bytes = resp.content_length().unwrap_or(0);
                }
                if let Some(cd) = resp.headers().get(CONTENT_DISPOSITION).and_then(|v| v.to_str().ok()) {
                    if let Some(parsed_name) = parse_content_disposition(cd) {
                        filename = parsed_name;
                    }
                }
            }
        }

        filename = sanitize_filename(&filename);
        let category = categorize_filename(&filename);
        let suggested_dir = default_download_dir().join(&category);

        Ok(ProbeResult {
            url: parsed.to_string(),
            filename,
            total_bytes,
            supports_range,
            content_type,
            category,
            suggested_dir: suggested_dir.to_string_lossy().to_string(),
        })
    }

    pub async fn add_task(
        self: &Arc<Self>,
        app: AppHandle,
        req: NewDownloadRequest,
    ) -> Result<DownloadTask, String> {
        let probe = self.probe_url(&req.url, req.referer.clone()).await?;
        let filename = req
            .filename
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(sanitize_filename)
            .unwrap_or_else(|| probe.filename.clone());

        let category = categorize_filename(&filename);
        let base_dir = req
            .save_dir
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                if req.auto_categorize.unwrap_or(true) {
                    default_download_dir().join(&category)
                } else {
                    default_download_dir()
                }
            });
        fs::create_dir_all(&base_dir).map_err(|e| format!("创建保存目录失败: {e}"))?;

        let save_path = unique_file_path(&base_dir.join(&filename));
        let final_name = save_path
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or(filename);

        let requested_threads = req.threads.unwrap_or(8).clamp(1, 32);
        let effective_threads = if probe.supports_range && probe.total_bytes >= 256 * 1024 {
            requested_threads
        } else {
            1
        };

        let chunks = build_chunks(probe.total_bytes, effective_threads, probe.supports_range);
        let task = DownloadTask {
            id: Uuid::new_v4().to_string(),
            url: probe.url,
            filename: final_name,
            save_path: save_path.to_string_lossy().to_string(),
            category,
            total_bytes: probe.total_bytes,
            downloaded_bytes: 0,
            speed_bps: 0,
            eta_seconds: None,
            threads: effective_threads,
            supports_range: probe.supports_range,
            status: DownloadStatus::Queued,
            error: None,
            created_at: Utc::now().format("%Y-%m-%d %H:%M:%S").to_string(),
            completed_at: None,
            speed_limit_kbps: req.speed_limit_kbps.unwrap_or(0),
            referer: req.referer,
            sha256: None,
            chunks,
            speed_history: Vec::new(),
        };

        let id = task.id.clone();
        self.tasks.write().insert(0, task.clone());
        self.persist();
        self.emit_tasks(&app);

        self.start_task(app, &id)?;
        Ok(task)
    }

    pub fn start_task(self: &Arc<Self>, app: AppHandle, task_id: &str) -> Result<(), String> {
        let snapshot = {
            let mut list = self.tasks.write();
            let Some(t) = list.iter_mut().find(|x| x.id == task_id) else {
                return Err("下载任务不存在".into());
            };
            if t.status == DownloadStatus::Downloading {
                return Ok(());
            }
            if t.status == DownloadStatus::Completed {
                return Ok(());
            }
            t.status = DownloadStatus::Downloading;
            t.error = None;
            t.clone()
        };

        let cancel_flag = Arc::new(AtomicBool::new(false));
        self.controls
            .write()
            .insert(task_id.to_string(), cancel_flag.clone());
        self.persist();
        self.emit_tasks(&app);

        let mgr = Arc::clone(self);
        let id = task_id.to_string();
        tokio::spawn(async move {
            mgr.run_download_task(app, id, snapshot, cancel_flag).await;
        });

        Ok(())
    }

    pub fn pause_task(&self, app: &AppHandle, task_id: &str) -> Result<(), String> {
        if let Some(flag) = self.controls.write().remove(task_id) {
            flag.store(true, Ordering::SeqCst);
        }
        {
            let mut list = self.tasks.write();
            if let Some(t) = list.iter_mut().find(|x| x.id == task_id) {
                if matches!(t.status, DownloadStatus::Downloading | DownloadStatus::Queued | DownloadStatus::Probing) {
                    t.status = DownloadStatus::Paused;
                    t.speed_bps = 0;
                    t.eta_seconds = None;
                    for c in &mut t.chunks {
                        c.active = false;
                    }
                }
            }
        }
        self.persist();
        self.emit_tasks(app);
        Ok(())
    }

    pub fn remove_task(&self, app: &AppHandle, task_id: &str, delete_file: bool) -> Result<(), String> {
        if let Some(flag) = self.controls.write().remove(task_id) {
            flag.store(true, Ordering::SeqCst);
        }
        let removed = {
            let mut list = self.tasks.write();
            if let Some(pos) = list.iter().position(|x| x.id == task_id) {
                Some(list.remove(pos))
            } else {
                None
            }
        };
        if delete_file {
            if let Some(t) = removed {
                let _ = fs::remove_file(&t.save_path);
            }
        }
        self.persist();
        self.emit_tasks(app);
        Ok(())
    }

    pub fn pause_all(&self, app: &AppHandle) {
        let active_ids: Vec<String> = self
            .tasks
            .read()
            .iter()
            .filter(|t| matches!(t.status, DownloadStatus::Downloading | DownloadStatus::Queued))
            .map(|t| t.id.clone())
            .collect();
        for id in active_ids {
            let _ = self.pause_task(app, &id);
        }
    }

    pub fn resume_all(self: &Arc<Self>, app: AppHandle) {
        let paused_ids: Vec<String> = self
            .tasks
            .read()
            .iter()
            .filter(|t| matches!(t.status, DownloadStatus::Paused | DownloadStatus::Failed))
            .map(|t| t.id.clone())
            .collect();
        for id in paused_ids {
            let _ = self.start_task(app.clone(), &id);
        }
    }

    pub fn clear_completed(&self, app: &AppHandle) {
        self.tasks
            .write()
            .retain(|t| t.status != DownloadStatus::Completed);
        self.persist();
        self.emit_tasks(app);
    }

    pub fn compute_task_sha256(&self, app: &AppHandle, task_id: &str) -> Result<String, String> {
        let path = {
            let list = self.tasks.read();
            list.iter()
                .find(|x| x.id == task_id)
                .map(|x| x.save_path.clone())
                .ok_or_else(|| "任务不存在".to_string())?
        };
        let mut f = File::open(&path).map_err(|e| format!("打开文件失败: {e}"))?;
        let mut hasher = Sha256::new();
        let mut buf = [0u8; 65536];
        loop {
            let n = f.read(&mut buf).map_err(|e| e.to_string())?;
            if n == 0 {
                break;
            }
            hasher.update(&buf[..n]);
        }
        let digest = hex::encode(hasher.finalize());
        {
            let mut list = self.tasks.write();
            if let Some(t) = list.iter_mut().find(|x| x.id == task_id) {
                t.sha256 = Some(digest.clone());
            }
        }
        self.persist();
        self.emit_tasks(app);
        Ok(digest)
    }

    fn emit_tasks(&self, app: &AppHandle) {
        let snapshot = self.tasks.read().clone();
        let _ = app.emit("download-tasks-updated", &snapshot);
    }

    async fn run_download_task(
        self: Arc<Self>,
        app: AppHandle,
        task_id: String,
        snapshot: DownloadTask,
        cancel: Arc<AtomicBool>,
    ) {
        let save_path = PathBuf::from(&snapshot.save_path);
        if let Some(parent) = save_path.parent() {
            let _ = fs::create_dir_all(parent);
        }

        // Pre-allocate target file for concurrent random-offset writes
        let file_init = OpenOptions::new()
            .create(true)
            .write(true)
            .read(true)
            .open(&save_path)
            .and_then(|f| {
                if snapshot.total_bytes > 0 && f.metadata()?.len() < snapshot.total_bytes {
                    f.set_len(snapshot.total_bytes)?;
                }
                Ok(())
            });

        if let Err(e) = file_init {
            self.fail_task(&app, &task_id, format!("无法初始化目标文件: {e}"));
            return;
        }

        let chunks_shared = Arc::new(RwLock::new(snapshot.chunks.clone()));
        let bytes_counter = Arc::new(AtomicU64::new(
            snapshot.chunks.iter().map(|c| c.downloaded).sum(),
        ));
        let done_signal = Arc::new(AtomicBool::new(false));

        // Background reporter for smooth UI progress & speed curve
        let reporter_mgr = Arc::clone(&self);
        let reporter_app = app.clone();
        let reporter_id = task_id.clone();
        let reporter_chunks = Arc::clone(&chunks_shared);
        let reporter_bytes = Arc::clone(&bytes_counter);
        let reporter_done = Arc::clone(&done_signal);
        let reporter_cancel = Arc::clone(&cancel);
        let reporter_handle = tokio::spawn(async move {
            let mut last_bytes = reporter_bytes.load(Ordering::Relaxed);
            let mut last_tick = Instant::now();
            while !reporter_done.load(Ordering::Relaxed) && !reporter_cancel.load(Ordering::Relaxed) {
                tokio::time::sleep(Duration::from_millis(350)).await;
                let now_bytes = reporter_bytes.load(Ordering::Relaxed);
                let dt = last_tick.elapsed().as_secs_f64().max(0.05);
                let delta = now_bytes.saturating_sub(last_bytes);
                let speed = (delta as f64 / dt) as u64;
                last_bytes = now_bytes;
                last_tick = Instant::now();

                {
                    let mut list = reporter_mgr.tasks.write();
                    if let Some(t) = list.iter_mut().find(|x| x.id == reporter_id) {
                        t.downloaded_bytes = now_bytes;
                        t.speed_bps = speed;
                        t.chunks = reporter_chunks.read().clone();
                        if t.total_bytes > 0 && speed > 0 {
                            let rem = t.total_bytes.saturating_sub(now_bytes);
                            t.eta_seconds = Some(rem / speed);
                        } else {
                            t.eta_seconds = None;
                        }
                        t.speed_history.push(speed);
                        if t.speed_history.len() > 40 {
                            t.speed_history.remove(0);
                        }
                    }
                }
                reporter_mgr.emit_tasks(&reporter_app);
            }
        });

        let mut handles = Vec::new();
        let num_active = snapshot.chunks.iter().filter(|c| !c.done).count().max(1);
        let per_chunk_limit_bps = if snapshot.speed_limit_kbps > 0 {
            (snapshot.speed_limit_kbps * 1024) / num_active as u64
        } else {
            0
        };

        for chunk in snapshot.chunks.iter().cloned() {
            if chunk.done {
                continue;
            }
            let client = self.client.clone();
            let url = snapshot.url.clone();
            let referer = snapshot.referer.clone();
            let path = save_path.clone();
            let supports_range = snapshot.supports_range;
            let cancel_c = Arc::clone(&cancel);
            let chunks_c = Arc::clone(&chunks_shared);
            let counter_c = Arc::clone(&bytes_counter);

            handles.push(tokio::spawn(async move {
                download_single_chunk(
                    client,
                    url,
                    referer,
                    path,
                    chunk,
                    supports_range,
                    per_chunk_limit_bps,
                    cancel_c,
                    chunks_c,
                    counter_c,
                )
                .await
            }));
        }

        let mut first_err: Option<String> = None;
        for h in handles {
            match h.await {
                Ok(Ok(())) => {}
                Ok(Err(e)) => {
                    if first_err.is_none() {
                        first_err = Some(e);
                    }
                }
                Err(e) => {
                    if first_err.is_none() {
                        first_err = Some(format!("下载协程异常: {e}"));
                    }
                }
            }
        }

        done_signal.store(true, Ordering::SeqCst);
        let _ = reporter_handle.await;
        self.controls.write().remove(&task_id);

        if cancel.load(Ordering::SeqCst) {
            let final_chunks = chunks_shared.read().clone();
            let total_dl: u64 = final_chunks.iter().map(|c| c.downloaded).sum();
            {
                let mut list = self.tasks.write();
                if let Some(t) = list.iter_mut().find(|x| x.id == task_id) {
                    t.status = DownloadStatus::Paused;
                    t.downloaded_bytes = total_dl;
                    t.speed_bps = 0;
                    t.eta_seconds = None;
                    t.chunks = final_chunks;
                    for c in &mut t.chunks {
                        c.active = false;
                    }
                }
            }
            self.persist();
            self.emit_tasks(&app);
            return;
        }

        if let Some(err) = first_err {
            self.fail_task(&app, &task_id, err);
            return;
        }

        // Completed!
        let final_chunks = chunks_shared.read().clone();
        let total_dl = bytes_counter.load(Ordering::Relaxed);
        let completed_path = {
            let mut list = self.tasks.write();
            if let Some(t) = list.iter_mut().find(|x| x.id == task_id) {
                t.status = DownloadStatus::Completed;
                t.downloaded_bytes = if t.total_bytes > 0 { t.total_bytes } else { total_dl };
                if t.total_bytes == 0 {
                    t.total_bytes = total_dl;
                }
                t.speed_bps = 0;
                t.eta_seconds = Some(0);
                t.completed_at = Some(Utc::now().format("%Y-%m-%d %H:%M:%S").to_string());
                t.chunks = final_chunks;
                for c in &mut t.chunks {
                    c.active = false;
                    c.done = true;
                }
                Some(t.save_path.clone())
            } else {
                None
            }
        };
        self.persist();
        self.emit_tasks(&app);

        if let Some(path) = completed_path {
            if let Some(hook) = self.on_complete_hook.read().as_ref() {
                hook(&path);
            }
        }
    }

    fn fail_task(&self, app: &AppHandle, task_id: &str, err: String) {
        {
            let mut list = self.tasks.write();
            if let Some(t) = list.iter_mut().find(|x| x.id == task_id) {
                t.status = DownloadStatus::Failed;
                t.error = Some(err);
                t.speed_bps = 0;
                t.eta_seconds = None;
                for c in &mut t.chunks {
                    c.active = false;
                }
            }
        }
        self.persist();
        self.emit_tasks(app);
    }
}

async fn download_single_chunk(
    client: reqwest::Client,
    url: String,
    referer: Option<String>,
    save_path: PathBuf,
    chunk: ChunkState,
    supports_range: bool,
    limit_bps: u64,
    cancel: Arc<AtomicBool>,
    chunks_shared: Arc<RwLock<Vec<ChunkState>>>,
    counter: Arc<AtomicU64>,
) -> Result<(), String> {
    let mut downloaded_so_far = chunk.downloaded;
    let max_retries = 3u32;
    let mut attempt = 0u32;

    loop {
        if cancel.load(Ordering::Relaxed) {
            return Ok(());
        }
        let current_pos = chunk.start + downloaded_so_far;
        if chunk.end > 0 && current_pos > chunk.end {
            break;
        }

        let res = download_chunk_once(
            &client,
            &url,
            referer.as_deref(),
            &save_path,
            chunk.index,
            current_pos,
            chunk.end,
            supports_range,
            limit_bps,
            &cancel,
            &chunks_shared,
            &counter,
            &mut downloaded_so_far,
        )
        .await;

        match res {
            Ok(()) => break,
            Err(e) => {
                if cancel.load(Ordering::Relaxed) {
                    return Ok(());
                }
                attempt += 1;
                if !supports_range || attempt > max_retries {
                    let mut g = chunks_shared.write();
                    if let Some(c) = g.get_mut(chunk.index) {
                        c.active = false;
                    }
                    return Err(e);
                }
                // Exponential backoff before retrying from exact written byte offset
                tokio::time::sleep(Duration::from_secs(1u64 << (attempt - 1))).await;
            }
        }
    }

    {
        let mut g = chunks_shared.write();
        if let Some(c) = g.get_mut(chunk.index) {
            c.active = false;
            if !cancel.load(Ordering::Relaxed) {
                c.done = true;
            }
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn download_chunk_once(
    client: &reqwest::Client,
    url: &str,
    referer: Option<&str>,
    save_path: &Path,
    chunk_index: usize,
    start_pos: u64,
    end_pos: u64,
    supports_range: bool,
    limit_bps: u64,
    cancel: &Arc<AtomicBool>,
    chunks_shared: &Arc<RwLock<Vec<ChunkState>>>,
    counter: &Arc<AtomicU64>,
    downloaded_so_far: &mut u64,
) -> Result<(), String> {
    {
        let mut g = chunks_shared.write();
        if let Some(c) = g.get_mut(chunk_index) {
            c.active = true;
        }
    }

    let mut req = client.get(url).header(
        USER_AGENT,
        "Mozilla/5.0 (Windows NT 10.0; Win64; x64) OmniForge/1.0",
    );
    if let Some(rf) = referer {
        if !rf.trim().is_empty() {
            req = req.header("Referer", rf);
        }
    }
    if supports_range && end_pos > 0 {
        req = req.header(RANGE, format!("bytes={}-{}", start_pos, end_pos));
    }

    let resp = req
        .send()
        .await
        .map_err(|e| format!("分片 #{} 请求失败: {e}", chunk_index + 1))?;

    if !resp.status().is_success() && resp.status().as_u16() != 206 {
        return Err(format!(
            "分片 #{} HTTP 状态错误: {}",
            chunk_index + 1,
            resp.status()
        ));
    }

    let mut file = OpenOptions::new()
        .write(true)
        .open(save_path)
        .map_err(|e| format!("分片 #{} 打开文件失败: {e}", chunk_index + 1))?;
    file.seek(SeekFrom::Start(start_pos))
        .map_err(|e| format!("分片 #{} Seek 失败: {e}", chunk_index + 1))?;

    let mut stream = resp.bytes_stream();
    let mut window_start = Instant::now();
    let mut window_bytes = 0u64;

    while let Some(item) = stream.next().await {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        let bytes = item.map_err(|e| format!("分片 #{} 读取流中断: {e}", chunk_index + 1))?;
        file.write_all(&bytes)
            .map_err(|e| format!("分片 #{} 写入磁盘失败: {e}", chunk_index + 1))?;

        let len = bytes.len() as u64;
        *downloaded_so_far += len;
        counter.fetch_add(len, Ordering::Relaxed);
        {
            let mut g = chunks_shared.write();
            if let Some(c) = g.get_mut(chunk_index) {
                c.downloaded = *downloaded_so_far;
            }
        }

        if limit_bps > 0 {
            window_bytes += len;
            let expected_secs = window_bytes as f64 / limit_bps as f64;
            let actual_secs = window_start.elapsed().as_secs_f64();
            if expected_secs > actual_secs {
                let sleep_ms = ((expected_secs - actual_secs) * 1000.0) as u64;
                tokio::time::sleep(Duration::from_millis(sleep_ms.min(500))).await;
            }
            if window_start.elapsed() >= Duration::from_secs(1) {
                window_start = Instant::now();
                window_bytes = 0;
            }
        }
    }

    let _ = file.flush();
    Ok(())
}

fn build_chunks(total_bytes: u64, threads: usize, supports_range: bool) -> Vec<ChunkState> {
    if !supports_range || total_bytes == 0 || threads <= 1 {
        return vec![ChunkState {
            index: 0,
            start: 0,
            end: total_bytes.saturating_sub(1),
            downloaded: 0,
            done: false,
            active: false,
        }];
    }
    let chunk_size = total_bytes / threads as u64;
    let mut chunks = Vec::with_capacity(threads);
    for i in 0..threads {
        let start = i as u64 * chunk_size;
        let end = if i == threads - 1 {
            total_bytes - 1
        } else {
            (i as u64 + 1) * chunk_size - 1
        };
        chunks.push(ChunkState {
            index: i,
            start,
            end,
            downloaded: 0,
            done: false,
            active: false,
        });
    }
    chunks
}

fn filename_from_url(url: &Url) -> String {
    url.path_segments()
        .and_then(|s| s.last())
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
        .unwrap_or_else(|| format!("download_{}.bin", Utc::now().timestamp()))
}

fn parse_content_disposition(header: &str) -> Option<String> {
    for part in header.split(';') {
        let p = part.trim();
        if let Some(rest) = p.strip_prefix("filename*=") {
            let val = rest.trim_matches('"');
            if let Some((_, encoded)) = val.split_once("''") {
                return Some(percent_decode_utf8(encoded));
            }
        } else if let Some(rest) = p.strip_prefix("filename=") {
            let val = rest.trim_matches('"').trim();
            if !val.is_empty() {
                return Some(val.to_string());
            }
        }
    }
    None
}

fn percent_decode_utf8(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(s) = std::str::from_utf8(&bytes[i + 1..i + 3]) {
                if let Ok(b) = u8::from_str_radix(s, 16) {
                    out.push(b);
                    i += 3;
                    continue;
                }
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

fn sanitize_filename(name: &str) -> String {
    let invalid = ['<', '>', ':', '"', '/', '\\', '|', '?', '*'];
    let cleaned: String = name
        .chars()
        .map(|c| if invalid.contains(&c) || c.is_control() { '_' } else { c })
        .collect();
    let trimmed = cleaned.trim().trim_end_matches('.');
    if trimmed.is_empty() {
        "download.bin".to_string()
    } else {
        trimmed.to_string()
    }
}

pub fn categorize_filename(filename: &str) -> String {
    let ext = Path::new(filename)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();
    match ext.as_str() {
        "zip" | "rar" | "7z" | "tar" | "gz" | "xz" | "bz2" | "zst" => "压缩包",
        "mp4" | "mkv" | "avi" | "mov" | "webm" | "flv" | "ts" | "m4v" => "视频",
        "mp3" | "flac" | "wav" | "aac" | "ogg" | "m4a" => "音频",
        "exe" | "msi" | "msix" | "iso" | "img" | "dmg" | "appimage" => "程序与镜像",
        "pdf" | "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "txt" | "md" | "epub" => "文档",
        _ => "其他",
    }
    .to_string()
}

fn unique_file_path(path: &Path) -> PathBuf {
    if !path.exists() {
        return path.to_path_buf();
    }
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "file".into());
    let ext = path
        .extension()
        .map(|s| format!(".{}", s.to_string_lossy()))
        .unwrap_or_default();
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    for i in 1..1000 {
        let candidate = parent.join(format!("{} ({}){}", stem, i, ext));
        if !candidate.exists() {
            return candidate;
        }
    }
    path.to_path_buf()
}

/// 生成 64-bit 浏览器 Native Messaging 桥接清单
pub fn export_browser_bridge_manifest() -> Result<String, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let manifest = serde_json::json!({
        "name": "com.omniforge.downloader",
        "description": "OmniForge 64-bit Rust Native Messaging Bridge (Zero Kernel Driver)",
        "type": "stdio",
        "path": exe.to_string_lossy(),
        "allowed_origins": [
            "chrome-extension://omniforge-browser-extension-id/"
        ]
    });
    let out_path = app_data_dir().join("com.omniforge.downloader.json");
    let text = serde_json::to_string_pretty(&manifest).map_err(|e| e.to_string())?;
    fs::write(&out_path, &text).map_err(|e| e.to_string())?;
    Ok(out_path.to_string_lossy().to_string())
}
