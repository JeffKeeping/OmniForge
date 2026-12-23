use crate::system::{app_data_dir, default_download_dir};
use chrono::Utc;
use futures_util::StreamExt;
use parking_lot::{Mutex, RwLock};
use reqwest::header::{
    HeaderMap, HeaderName, HeaderValue, ACCEPT, ACCEPT_ENCODING, CONTENT_DISPOSITION, RANGE,
    USER_AGENT,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};
use tokio::io::{AsyncSeekExt, AsyncWriteExt};
use url::Url;
use uuid::Uuid;

const BROWSER_UA: &str =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";
const WRITE_BUF_SIZE: usize = 512 * 1024; // 512 KB per-worker write coalescing buffer
const MIN_CHUNK_BYTES: u64 = 256 * 1024;
const MIN_STEAL_REMAINING: u64 = 1024 * 1024; // Split active chunks with >= 1 MB remaining
const MAX_DYNAMIC_CHUNKS: usize = 128;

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

/// Lock-free atomic chunk descriptor for hot-path progress updates and dynamic work-stealing.
struct LiveChunk {
    index: usize,
    start: u64,
    end: AtomicU64,
    downloaded: AtomicU64,
    active: AtomicBool,
    done: AtomicBool,
}

impl LiveChunk {
    fn from_state(c: &ChunkState) -> Self {
        Self {
            index: c.index,
            start: c.start,
            end: AtomicU64::new(c.end),
            downloaded: AtomicU64::new(c.downloaded),
            active: AtomicBool::new(c.active),
            done: AtomicBool::new(c.done),
        }
    }

    fn to_state(&self) -> ChunkState {
        ChunkState {
            index: self.index,
            start: self.start,
            end: self.end.load(Ordering::Acquire),
            downloaded: self.downloaded.load(Ordering::Acquire),
            done: self.done.load(Ordering::Acquire),
            active: self.active.load(Ordering::Acquire),
        }
    }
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
    pub effective_referer: Option<String>,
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
    /// Multi-socket HTTP/1.1 client so every Range worker opens its own independent TCP congestion window.
    h1_client: reqwest::Client,
    /// Auto-negotiated HTTP/1.1 + HTTP/2 client for probing & fallback on HTTP/2-only origins.
    auto_client: reqwest::Client,
    store_path: PathBuf,
    on_complete_hook: Arc<RwLock<Option<Arc<dyn Fn(&str) + Send + Sync>>>>,
}

fn build_h1_client() -> reqwest::Client {
    reqwest::Client::builder()
        .http1_only()
        .referer(false)
        .user_agent(BROWSER_UA)
        .tcp_nodelay(true)
        .tcp_keepalive(Duration::from_secs(30))
        .connect_timeout(Duration::from_secs(12))
        .read_timeout(Duration::from_secs(20))
        .pool_max_idle_per_host(64)
        .no_gzip()
        .no_brotli()
        .no_deflate()
        .build()
        .expect("failed to build HTTP/1.1 download client")
}

fn build_auto_client() -> reqwest::Client {
    reqwest::Client::builder()
        .referer(false)
        .user_agent(BROWSER_UA)
        .tcp_nodelay(true)
        .tcp_keepalive(Duration::from_secs(30))
        .connect_timeout(Duration::from_secs(12))
        .read_timeout(Duration::from_secs(20))
        .pool_max_idle_per_host(64)
        .no_gzip()
        .no_brotli()
        .no_deflate()
        .build()
        .expect("failed to build auto download client")
}

/// Marks a newly pre-allocated NTFS file sparse so random-offset concurrent writes at the tail
/// never stall waiting for Windows to synchronously zero-fill gigabytes of disk space.
#[cfg(windows)]
fn mark_file_sparse(file: &File) {
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::Ioctl::FSCTL_SET_SPARSE;
    use windows::Win32::System::IO::DeviceIoControl;

    let mut returned = 0u32;
    unsafe {
        let _ = DeviceIoControl(
            HANDLE(file.as_raw_handle()),
            FSCTL_SET_SPARSE,
            None,
            0,
            None,
            0,
            Some(&mut returned),
            None,
        );
    }
}

#[cfg(not(windows))]
fn mark_file_sparse(_file: &File) {}

impl DownloadManager {
    pub fn new() -> Self {
        let h1_client = build_h1_client();
        let auto_client = build_auto_client();

        let store_path = app_data_dir().join("downloads.json");
        let mut loaded: Vec<DownloadTask> = fs::read_to_string(&store_path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();

        for t in &mut loaded {
            if matches!(
                t.status,
                DownloadStatus::Downloading | DownloadStatus::Probing | DownloadStatus::Queued
            ) {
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
            h1_client,
            auto_client,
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

    /// Resolves final redirected CDN URL once before launching N workers so all N sockets connect
    /// straight to the edge CDN without N redundant redirect round-trips.
    async fn resolve_effective_url(&self, raw_url: &str, referer: Option<&str>) -> String {
        let mut headers = HeaderMap::new();
        headers.insert(ACCEPT, HeaderValue::from_static("*/*"));
        headers.insert(ACCEPT_ENCODING, HeaderValue::from_static("identity"));
        headers.insert(RANGE, HeaderValue::from_static("bytes=0-0"));
        if let Some(rf) = referer {
            if !rf.trim().is_empty() {
                if let Ok(val) = HeaderValue::from_str(rf.trim()) {
                    headers.insert(HeaderName::from_static("referer"), val);
                }
            }
        }
        if let Ok(resp) = self.h1_client.get(raw_url).headers(headers).send().await {
            if resp.status().is_success() || resp.status().as_u16() == 206 {
                return resp.url().to_string();
            }
        }
        raw_url.to_string()
    }

    pub async fn probe_url(
        &self,
        raw_url: &str,
        referer: Option<String>,
    ) -> Result<ProbeResult, String> {
        let parsed = Url::parse(raw_url.trim()).map_err(|e| format!("无效链接: {e}"))?;
        let user_referer = referer
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string());

        let mut total_bytes = 0u64;
        let mut supports_range = false;
        let mut content_type = "application/octet-stream".to_string();
        let mut filename = filename_from_url(&parsed);
        let mut effective_referer = user_referer.clone();

        let make_headers = |rf: Option<&str>, with_range: bool| -> HeaderMap {
            let mut h = HeaderMap::new();
            h.insert(ACCEPT, HeaderValue::from_static("*/*"));
            h.insert(ACCEPT_ENCODING, HeaderValue::from_static("identity"));
            if with_range {
                h.insert(RANGE, HeaderValue::from_static("bytes=0-0"));
            }
            if let Some(r) = rf {
                if let Ok(val) = HeaderValue::from_str(r) {
                    h.insert(HeaderName::from_static("referer"), val);
                }
            }
            h
        };

        let send_probe = |url: Url, rf: Option<&str>, with_range: bool| {
            let h1 = self.h1_client.clone();
            let auto = self.auto_client.clone();
            let headers = make_headers(rf, with_range);
            async move {
                match h1.get(url.clone()).headers(headers.clone()).send().await {
                    Ok(r) => Ok(r),
                    Err(_) => auto.get(url).headers(headers).send().await,
                }
            }
        };

        // 1. Single-RTT Range probe (bytes=0-0)
        let mut final_url = parsed.clone();
        let mut range_resp = send_probe(parsed.clone(), effective_referer.as_deref(), true).await.ok();

        // 2. Smart anti-hotlink 403 auto-recovery when user left Referer blank:
        //    e.g. cn.download.nvidia.com -> cn.download.nvidia.cn requires Referer: https://www.nvidia.cn/
        if let Some(ref resp) = range_resp {
            final_url = resp.url().clone();
            if resp.status().as_u16() == 403 && user_referer.is_none() {
                for cand in smart_referer_candidates(&parsed, &final_url) {
                    if let Ok(retry_resp) = send_probe(final_url.clone(), Some(&cand), true).await {
                        let st = retry_resp.status().as_u16();
                        if st == 206 || (200..300).contains(&st) {
                            effective_referer = Some(cand);
                            range_resp = Some(retry_resp);
                            break;
                        }
                    }
                }
            }
        }

        if let Some(resp) = range_resp {
            if resp.status().as_u16() == 206 {
                supports_range = true;
                if let Some(cr) = resp
                    .headers()
                    .get("content-range")
                    .and_then(|v| v.to_str().ok())
                {
                    if let Some(total_str) = cr.rsplit('/').next() {
                        if let Ok(sz) = total_str.trim().parse::<u64>() {
                            total_bytes = sz;
                        }
                    }
                }
            } else if resp.status().is_success() {
                total_bytes = resp.content_length().unwrap_or(0);
                if let Some(ar) = resp
                    .headers()
                    .get("accept-ranges")
                    .and_then(|v| v.to_str().ok())
                {
                    supports_range = ar.to_ascii_lowercase().contains("bytes");
                }
            }

            if let Some(ct) = resp
                .headers()
                .get("content-type")
                .and_then(|v| v.to_str().ok())
            {
                content_type = ct.split(';').next().unwrap_or(ct).trim().to_string();
            }
            if let Some(cd) = resp
                .headers()
                .get(CONTENT_DISPOSITION)
                .and_then(|v| v.to_str().ok())
            {
                if let Some(parsed_name) = parse_content_disposition(cd) {
                    filename = parsed_name;
                }
            } else {
                let final_name = filename_from_url(resp.url());
                if !final_name.starts_with("download_") {
                    filename = final_name;
                }
            }
        }

        // 3. Fallback HEAD if Range GET didn't yield file size
        if total_bytes == 0 {
            let head_headers = make_headers(effective_referer.as_deref(), false);
            if let Ok(resp) = self
                .auto_client
                .head(final_url)
                .headers(head_headers)
                .send()
                .await
            {
                if resp.status().is_success() {
                    if let Some(cd) = resp
                        .headers()
                        .get(CONTENT_DISPOSITION)
                        .and_then(|v| v.to_str().ok())
                    {
                        if let Some(parsed_name) = parse_content_disposition(cd) {
                            filename = parsed_name;
                        }
                    }
                    if let Some(ct) = resp
                        .headers()
                        .get("content-type")
                        .and_then(|v| v.to_str().ok())
                    {
                        content_type = ct.split(';').next().unwrap_or(ct).trim().to_string();
                    }
                    if let Some(ar) = resp
                        .headers()
                        .get("accept-ranges")
                        .and_then(|v| v.to_str().ok())
                    {
                        if ar.to_ascii_lowercase().contains("bytes") {
                            supports_range = true;
                        }
                    }
                    total_bytes = resp.content_length().unwrap_or(0);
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
            effective_referer,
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

        let requested_threads = req.threads.unwrap_or(16).clamp(1, 64);
        let max_by_size = (probe.total_bytes / MIN_CHUNK_BYTES).max(1) as usize;
        let effective_threads = if probe.supports_range && probe.total_bytes >= MIN_CHUNK_BYTES * 2 {
            requested_threads.min(max_by_size)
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
            referer: probe.effective_referer.or(req.referer),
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
            if t.status == DownloadStatus::Downloading || t.status == DownloadStatus::Completed {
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
        // Use tauri::async_runtime::spawn so sync Tauri commands NEVER panic with "no Tokio reactor"!
        tauri::async_runtime::spawn(async move {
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
                if matches!(
                    t.status,
                    DownloadStatus::Downloading | DownloadStatus::Queued | DownloadStatus::Probing
                ) {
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

    pub fn remove_task(
        &self,
        app: &AppHandle,
        task_id: &str,
        delete_file: bool,
    ) -> Result<(), String> {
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
        let mut buf = vec![0u8; 256 * 1024];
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
        mut snapshot: DownloadTask,
        cancel: Arc<AtomicBool>,
    ) {
        // Re-probe failed/unprobed tasks on resume (recovers from 403 anti-hotlink via smart Referer
        // and upgrades previously-1-thread failed tasks to full multi-thread Range chunks!)
        if snapshot.total_bytes == 0 || (snapshot.downloaded_bytes == 0 && !snapshot.supports_range) {
            if let Ok(probe) = self.probe_url(&snapshot.url, snapshot.referer.clone()).await {
                if probe.total_bytes > 0 {
                    let target_threads = if snapshot.threads > 1 { snapshot.threads } else { 16 };
                    let max_by_size = (probe.total_bytes / MIN_CHUNK_BYTES).max(1) as usize;
                    let eff_threads = if probe.supports_range && probe.total_bytes >= MIN_CHUNK_BYTES * 2 {
                        target_threads.clamp(1, 64).min(max_by_size)
                    } else {
                        1
                    };
                    let new_chunks = build_chunks(probe.total_bytes, eff_threads, probe.supports_range);
                    snapshot.total_bytes = probe.total_bytes;
                    snapshot.supports_range = probe.supports_range;
                    snapshot.threads = eff_threads;
                    snapshot.chunks = new_chunks.clone();
                    if probe.effective_referer.is_some() {
                        snapshot.referer = probe.effective_referer.clone();
                    }

                    {
                        let mut list = self.tasks.write();
                        if let Some(t) = list.iter_mut().find(|x| x.id == task_id) {
                            t.total_bytes = snapshot.total_bytes;
                            t.supports_range = snapshot.supports_range;
                            t.threads = snapshot.threads;
                            t.chunks = new_chunks;
                            t.referer = snapshot.referer.clone();
                        }
                    }
                    self.persist();
                    self.emit_tasks(&app);
                }
            }
        }

        let save_path = PathBuf::from(&snapshot.save_path);
        if let Some(parent) = save_path.parent() {
            let _ = fs::create_dir_all(parent);
        }

        // Pre-allocate target file with NTFS sparse flag so tail writes start instantly with zero-fill avoidance
        let file_init = OpenOptions::new()
            .create(true)
            .write(true)
            .read(true)
            .open(&save_path)
            .and_then(|f| {
                mark_file_sparse(&f);
                if snapshot.total_bytes > 0 && f.metadata()?.len() < snapshot.total_bytes {
                    f.set_len(snapshot.total_bytes)?;
                }
                Ok(())
            });

        if let Err(e) = file_init {
            self.fail_task(&app, &task_id, format!("无法初始化目标文件: {e}"));
            return;
        }

        // Resolve final redirected CDN edge URL once so all worker sockets bypass origin redirects
        let effective_url = if snapshot.supports_range && snapshot.threads > 1 {
            self.resolve_effective_url(&snapshot.url, snapshot.referer.as_deref())
                .await
        } else {
            snapshot.url.clone()
        };

        let live_chunks: Arc<RwLock<Vec<Arc<LiveChunk>>>> = Arc::new(RwLock::new(
            snapshot
                .chunks
                .iter()
                .map(|c| Arc::new(LiveChunk::from_state(c)))
                .collect(),
        ));
        let steal_lock = Arc::new(Mutex::new(()));
        let bytes_counter = Arc::new(AtomicU64::new(
            snapshot.chunks.iter().map(|c| c.downloaded).sum(),
        ));
        let done_signal = Arc::new(AtomicBool::new(false));

        // Background UI speed & progress reporter (reads lock-free atomics every 350ms)
        let reporter_mgr = Arc::clone(&self);
        let reporter_app = app.clone();
        let reporter_id = task_id.clone();
        let reporter_chunks = Arc::clone(&live_chunks);
        let reporter_bytes = Arc::clone(&bytes_counter);
        let reporter_done = Arc::clone(&done_signal);
        let reporter_cancel = Arc::clone(&cancel);
        let reporter_handle = tauri::async_runtime::spawn(async move {
            let mut last_bytes = reporter_bytes.load(Ordering::Relaxed);
            let mut last_tick = Instant::now();
            while !reporter_done.load(Ordering::Relaxed)
                && !reporter_cancel.load(Ordering::Relaxed)
            {
                tokio::time::sleep(Duration::from_millis(350)).await;
                let now_bytes = reporter_bytes.load(Ordering::Relaxed);
                let dt = last_tick.elapsed().as_secs_f64().max(0.05);
                let delta = now_bytes.saturating_sub(last_bytes);
                let speed = (delta as f64 / dt) as u64;
                last_bytes = now_bytes;
                last_tick = Instant::now();

                let chunk_states: Vec<ChunkState> = {
                    let g = reporter_chunks.read();
                    g.iter().map(|c| c.to_state()).collect()
                };

                {
                    let mut list = reporter_mgr.tasks.write();
                    if let Some(t) = list.iter_mut().find(|x| x.id == reporter_id) {
                        t.downloaded_bytes = now_bytes;
                        t.speed_bps = speed;
                        t.chunks = chunk_states;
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

        let initial_chunks: Vec<Arc<LiveChunk>> = {
            let g = live_chunks.read();
            g.iter()
                .filter(|c| !c.done.load(Ordering::Acquire))
                .cloned()
                .collect()
        };
        let worker_count = initial_chunks.len().max(1);
        let per_worker_limit_bps = if snapshot.speed_limit_kbps > 0 {
            (snapshot.speed_limit_kbps * 1024) / worker_count as u64
        } else {
            0
        };

        let mut handles = Vec::with_capacity(initial_chunks.len());
        for first_chunk in initial_chunks {
            let h1_client = self.h1_client.clone();
            let auto_client = self.auto_client.clone();
            let eff_url = effective_url.clone();
            let orig_url = snapshot.url.clone();
            let referer = snapshot.referer.clone();
            let path = save_path.clone();
            let supports_range = snapshot.supports_range;
            let cancel_c = Arc::clone(&cancel);
            let chunks_c = Arc::clone(&live_chunks);
            let steal_c = Arc::clone(&steal_lock);
            let counter_c = Arc::clone(&bytes_counter);

            handles.push(tauri::async_runtime::spawn(async move {
                run_worker_with_stealing(
                    h1_client,
                    auto_client,
                    eff_url,
                    orig_url,
                    referer,
                    path,
                    first_chunk,
                    supports_range,
                    per_worker_limit_bps,
                    cancel_c,
                    chunks_c,
                    steal_c,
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

        let final_chunks: Vec<ChunkState> = {
            let g = live_chunks.read();
            g.iter().map(|c| c.to_state()).collect()
        };

        if cancel.load(Ordering::SeqCst) {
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

        let total_dl = bytes_counter.load(Ordering::Relaxed);
        let completed_path = {
            let mut list = self.tasks.write();
            if let Some(t) = list.iter_mut().find(|x| x.id == task_id) {
                t.status = DownloadStatus::Completed;
                t.downloaded_bytes = if t.total_bytes > 0 {
                    t.total_bytes
                } else {
                    total_dl
                };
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

/// Atomically splits the largest active chunk in half so idle workers immediately help finish slow tails.
fn try_steal_chunk(
    chunks: &RwLock<Vec<Arc<LiveChunk>>>,
    steal_lock: &Mutex<()>,
) -> Option<Arc<LiveChunk>> {
    let _guard = steal_lock.lock();
    let mut list = chunks.write();
    if list.len() >= MAX_DYNAMIC_CHUNKS {
        return None;
    }

    let mut best_idx: Option<usize> = None;
    let mut best_rem: u64 = 0;
    let mut best_pos: u64 = 0;
    let mut best_end: u64 = 0;

    for (idx, c) in list.iter().enumerate() {
        if c.done.load(Ordering::Acquire) {
            continue;
        }
        let end = c.end.load(Ordering::Acquire);
        if end == 0 {
            continue;
        }
        let pos = c.start + c.downloaded.load(Ordering::Acquire);
        if pos > end {
            continue;
        }
        let rem = end - pos + 1;
        if rem >= MIN_STEAL_REMAINING && rem > best_rem {
            best_rem = rem;
            best_idx = Some(idx);
            best_pos = pos;
            best_end = end;
        }
    }

    let target_idx = best_idx?;
    // Align split point to 4 KiB while leaving >= 512 KiB margin ahead of the original worker
    let raw_mid = best_pos + (best_rem / 2);
    let mid = (raw_mid & !4095).max(best_pos + 512 * 1024);
    if mid > best_end {
        return None;
    }

    // Shrink victim chunk's upper bound first so it stops cleanly at mid - 1
    list[target_idx].end.store(mid - 1, Ordering::Release);

    let new_index = list.len();
    let stolen = Arc::new(LiveChunk {
        index: new_index,
        start: mid,
        end: AtomicU64::new(best_end),
        downloaded: AtomicU64::new(0),
        active: AtomicBool::new(true),
        done: AtomicBool::new(false),
    });
    list.push(Arc::clone(&stolen));
    Some(stolen)
}

#[allow(clippy::too_many_arguments)]
async fn run_worker_with_stealing(
    h1_client: reqwest::Client,
    auto_client: reqwest::Client,
    effective_url: String,
    original_url: String,
    referer: Option<String>,
    save_path: PathBuf,
    initial_chunk: Arc<LiveChunk>,
    supports_range: bool,
    limit_bps: u64,
    cancel: Arc<AtomicBool>,
    chunks: Arc<RwLock<Vec<Arc<LiveChunk>>>>,
    steal_lock: Arc<Mutex<()>>,
    counter: Arc<AtomicU64>,
) -> Result<(), String> {
    let mut current_chunk = initial_chunk;

    loop {
        if cancel.load(Ordering::Relaxed) {
            return Ok(());
        }

        download_live_chunk(
            &h1_client,
            &auto_client,
            &effective_url,
            &original_url,
            referer.as_deref(),
            &save_path,
            &current_chunk,
            supports_range,
            limit_bps,
            &cancel,
            &counter,
        )
        .await?;

        if !supports_range || cancel.load(Ordering::Relaxed) {
            break;
        }

        // Work-stealing: immediately grab half of the slowest remaining active chunk!
        if let Some(stolen) = try_steal_chunk(&chunks, &steal_lock) {
            current_chunk = stolen;
        } else {
            break;
        }
    }

    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn download_live_chunk(
    h1_client: &reqwest::Client,
    auto_client: &reqwest::Client,
    effective_url: &str,
    original_url: &str,
    referer: Option<&str>,
    save_path: &Path,
    chunk: &Arc<LiveChunk>,
    supports_range: bool,
    limit_bps: u64,
    cancel: &Arc<AtomicBool>,
    counter: &Arc<AtomicU64>,
) -> Result<(), String> {
    let mut downloaded_so_far = chunk.downloaded.load(Ordering::Acquire);
    let max_retries = 5u32;
    let mut attempt = 0u32;
    let mut use_auto_fallback = false;

    loop {
        if cancel.load(Ordering::Relaxed) {
            chunk.active.store(false, Ordering::Release);
            return Ok(());
        }
        let end_now = chunk.end.load(Ordering::Acquire);
        let current_pos = chunk.start + downloaded_so_far;
        if supports_range && end_now > 0 && current_pos > end_now {
            break;
        }

        let target_url = if attempt == 0 {
            effective_url
        } else {
            original_url
        };
        let active_client = if use_auto_fallback {
            auto_client
        } else {
            h1_client
        };

        let res = download_chunk_once(
            active_client,
            target_url,
            referer,
            save_path,
            chunk,
            current_pos,
            supports_range,
            limit_bps,
            cancel,
            counter,
            &mut downloaded_so_far,
        )
        .await;

        match res {
            Ok(()) => break,
            Err((e, try_auto)) => {
                if cancel.load(Ordering::Relaxed) {
                    chunk.active.store(false, Ordering::Release);
                    return Ok(());
                }
                if try_auto {
                    use_auto_fallback = true;
                }
                attempt += 1;
                if !supports_range || attempt > max_retries {
                    chunk.active.store(false, Ordering::Release);
                    return Err(e);
                }
                let backoff_ms = (500u64 << (attempt - 1).min(3)).min(4000);
                tokio::time::sleep(Duration::from_millis(backoff_ms)).await;
            }
        }
    }

    chunk.active.store(false, Ordering::Release);
    if !cancel.load(Ordering::Relaxed) {
        chunk.done.store(true, Ordering::Release);
    }
    Ok(())
}

async fn flush_write_buf(file: &mut tokio::fs::File, buf: &mut Vec<u8>) -> Result<(), String> {
    if buf.is_empty() {
        return Ok(());
    }
    file.write_all(buf)
        .await
        .map_err(|e| format!("写入磁盘失败: {e}"))?;
    buf.clear();
    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn download_chunk_once(
    client: &reqwest::Client,
    url: &str,
    referer: Option<&str>,
    save_path: &Path,
    chunk: &Arc<LiveChunk>,
    start_pos: u64,
    supports_range: bool,
    limit_bps: u64,
    cancel: &Arc<AtomicBool>,
    counter: &Arc<AtomicU64>,
    downloaded_so_far: &mut u64,
) -> Result<(), (String, bool)> {
    chunk.active.store(true, Ordering::Release);

    let initial_end = chunk.end.load(Ordering::Acquire);
    let mut req = client
        .get(url)
        .header(USER_AGENT, BROWSER_UA)
        .header(ACCEPT, "*/*")
        .header(ACCEPT_ENCODING, "identity");
    if let Some(rf) = referer {
        if !rf.trim().is_empty() {
            req = req.header("Referer", rf.trim());
        }
    }
    if supports_range && initial_end > 0 {
        req = req.header(RANGE, format!("bytes={}-{}", start_pos, initial_end));
    }

    let resp = req
        .send()
        .await
        .map_err(|e| (format!("分片 #{} 请求失败: {e}", chunk.index + 1), true))?;

    let status = resp.status();
    if supports_range && start_pos > 0 && status.as_u16() == 200 {
        return Err((
            format!("分片 #{} 服务器忽略了 Range 偏移 (返回 200)", chunk.index + 1),
            false,
        ));
    }
    if !status.is_success() && status.as_u16() != 206 {
        let try_auto = matches!(status.as_u16(), 426 | 505 | 400);
        return Err((
            format!("分片 #{} HTTP 状态错误: {}", chunk.index + 1, status),
            try_auto,
        ));
    }

    let mut file = tokio::fs::OpenOptions::new()
        .write(true)
        .open(save_path)
        .await
        .map_err(|e| (format!("分片 #{} 打开文件失败: {e}", chunk.index + 1), false))?;
    file.seek(std::io::SeekFrom::Start(start_pos))
        .await
        .map_err(|e| (format!("分片 #{} 定位文件失败: {e}", chunk.index + 1), false))?;

    let mut write_buf: Vec<u8> = Vec::with_capacity(WRITE_BUF_SIZE + 64 * 1024);
    let mut stream = resp.bytes_stream();
    let mut window_start = Instant::now();
    let mut window_bytes = 0u64;

    while let Some(item) = stream.next().await {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        let bytes = match item {
            Ok(b) => b,
            Err(e) => {
                let _ = flush_write_buf(&mut file, &mut write_buf).await;
                return Err((format!("分片 #{} 读取流中断: {e}", chunk.index + 1), false));
            }
        };

        let cur_offset = chunk.start + *downloaded_so_far;
        let slice: &[u8] = if supports_range {
            let allowed_end = chunk.end.load(Ordering::Acquire);
            if allowed_end > 0 {
                if cur_offset > allowed_end {
                    break;
                }
                let max_take = (allowed_end - cur_offset + 1).min(bytes.len() as u64) as usize;
                &bytes[..max_take]
            } else {
                &bytes
            }
        } else {
            &bytes
        };

        if slice.is_empty() {
            break;
        }

        write_buf.extend_from_slice(slice);
        let len = slice.len() as u64;
        *downloaded_so_far += len;
        chunk.downloaded.store(*downloaded_so_far, Ordering::Release);
        counter.fetch_add(len, Ordering::Relaxed);

        if write_buf.len() >= WRITE_BUF_SIZE {
            flush_write_buf(&mut file, &mut write_buf)
                .await
                .map_err(|e| (format!("分片 #{} {e}", chunk.index + 1), false))?;
        }

        if supports_range {
            let allowed_end = chunk.end.load(Ordering::Acquire);
            if allowed_end > 0 && chunk.start + *downloaded_so_far > allowed_end {
                break;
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

    flush_write_buf(&mut file, &mut write_buf)
        .await
        .map_err(|e| (format!("分片 #{} {e}", chunk.index + 1), false))?;
    Ok(())
}

fn registrable_domain(host: &str) -> String {
    let parts: Vec<&str> = host.split('.').filter(|s| !s.is_empty()).collect();
    if parts.len() <= 2 {
        return host.to_string();
    }
    let last_two = format!("{}.{}", parts[parts.len() - 2], parts[parts.len() - 1]).to_ascii_lowercase();
    let multi_part_tld = matches!(
        last_two.as_str(),
        "com.cn"
            | "net.cn"
            | "org.cn"
            | "gov.cn"
            | "edu.cn"
            | "co.uk"
            | "co.jp"
            | "com.hk"
            | "com.tw"
            | "com.au"
            | "com.sg"
    );
    if multi_part_tld && parts.len() >= 3 {
        parts[parts.len() - 3..].join(".")
    } else {
        parts[parts.len() - 2..].join(".")
    }
}

fn smart_referer_candidates(orig_url: &Url, final_url: &Url) -> Vec<String> {
    let mut out = Vec::new();
    let mut push_unique = |s: String| {
        if !out.contains(&s) {
            out.push(s);
        }
    };
    for u in [final_url, orig_url] {
        if let Some(host) = u.host_str() {
            let root = registrable_domain(host);
            push_unique(format!("https://www.{}/", root));
        }
    }
    for u in [final_url, orig_url] {
        if let Some(host) = u.host_str() {
            push_unique(format!("{}://{}/", u.scheme(), host));
            let root = registrable_domain(host);
            push_unique(format!("https://{}/", root));
        }
    }
    out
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
        .map(percent_decode_utf8)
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
        .map(|c| {
            if invalid.contains(&c) || c.is_control() {
                '_'
            } else {
                c
            }
        })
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
        "pdf" | "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "txt" | "md" | "epub" => {
            "文档"
        }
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

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn test_multi_tcp_dynamic_work_stealing_sha256_exact() {
        // 8 MiB deterministic payload
        let total_len: usize = 8 * 1024 * 1024;
        let payload: Arc<Vec<u8>> = Arc::new(
            (0..total_len)
                .map(|i| ((i.wrapping_mul(31) ^ (i >> 7)) & 0xFF) as u8)
                .collect(),
        );
        let expected_hash = hex::encode(Sha256::digest(&*payload));

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let srv_payload = Arc::clone(&payload);

        // Local HTTP/1.1 Range server that artificially throttles chunk 0 (start == 0)
        // to force dynamic work-stealing by faster workers!
        tokio::spawn(async move {
            while let Ok((mut sock, _)) = listener.accept().await {
                let data = Arc::clone(&srv_payload);
                tokio::spawn(async move {
                    let mut req_buf = vec![0u8; 4096];
                    let n = match sock.read(&mut req_buf).await {
                        Ok(n) if n > 0 => n,
                        _ => return,
                    };
                    let req_str = String::from_utf8_lossy(&req_buf[..n]);
                    let mut range_start = 0usize;
                    let mut range_end = data.len() - 1;
                    for line in req_str.lines() {
                        if let Some(rest) = line.to_ascii_lowercase().strip_prefix("range: bytes=") {
                            if let Some((a, b)) = rest.trim().split_once('-') {
                                range_start = a.parse().unwrap_or(0);
                                range_end = b.parse().unwrap_or(data.len() - 1).min(data.len() - 1);
                            }
                        }
                    }
                    let slice = &data[range_start..=range_end];
                    let header = format!(
                        "HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\nContent-Range: bytes {}-{}/{}\r\nConnection: close\r\n\r\n",
                        slice.len(),
                        range_start,
                        range_end,
                        data.len()
                    );
                    if sock.write_all(header.as_bytes()).await.is_err() {
                        return;
                    }
                    let slow = range_start == 0;
                    for blk in slice.chunks(64 * 1024) {
                        if slow {
                            tokio::time::sleep(Duration::from_millis(8)).await;
                        }
                        if sock.write_all(blk).await.is_err() {
                            break;
                        }
                    }
                });
            }
        });

        let tmp_file = std::env::temp_dir().join(format!("omniforge_dl_test_{}.bin", Uuid::new_v4()));
        {
            let f = OpenOptions::new()
                .create(true)
                .write(true)
                .open(&tmp_file)
                .unwrap();
            mark_file_sparse(&f);
            f.set_len(total_len as u64).unwrap();
        }

        let initial = build_chunks(total_len as u64, 4, true);
        let live_chunks: Arc<RwLock<Vec<Arc<LiveChunk>>>> = Arc::new(RwLock::new(
            initial.iter().map(|c| Arc::new(LiveChunk::from_state(c))).collect(),
        ));
        let steal_lock = Arc::new(Mutex::new(()));
        let cancel = Arc::new(AtomicBool::new(false));
        let counter = Arc::new(AtomicU64::new(0));
        let h1 = build_h1_client();
        let auto = build_auto_client();
        let url = format!("http://{}/test.bin", addr);

        let start = Instant::now();
        let mut handles = Vec::new();
        for c in live_chunks.read().iter().cloned() {
            handles.push(tokio::spawn(run_worker_with_stealing(
                h1.clone(),
                auto.clone(),
                url.clone(),
                url.clone(),
                None,
                tmp_file.clone(),
                c,
                true,
                0,
                Arc::clone(&cancel),
                Arc::clone(&live_chunks),
                Arc::clone(&steal_lock),
                Arc::clone(&counter),
            )));
        }
        for h in handles {
            h.await.unwrap().unwrap();
        }
        let elapsed_ms = start.elapsed().as_millis();
        let final_chunk_count = live_chunks.read().len();

        let disk_bytes = fs::read(&tmp_file).unwrap();
        let _ = fs::remove_file(&tmp_file);

        assert_eq!(disk_bytes.len(), total_len);
        let actual_hash = hex::encode(Sha256::digest(&disk_bytes));
        println!(
            "Downloaded 8 MiB in {} ms | chunks grew 4 -> {} via work-stealing | SHA-256 matched!",
            elapsed_ms, final_chunk_count
        );
        assert_eq!(actual_hash, expected_hash);
        assert!(final_chunk_count > 4, "expected dynamic work-stealing to split slow chunk 0");
    }

    #[test]
    fn test_smart_referer_candidates_generation() {
        let orig = Url::parse("https://cn.download.nvidia.com/nvapp/client/11.0.9.603/x64/NVIDIA_app_v11.0.9.603_x64.exe").unwrap();
        let fin = Url::parse("https://cn.download.nvidia.cn/nvapp/client/11.0.9.603/x64/NVIDIA_app_v11.0.9.603_x64.exe").unwrap();
        let cands = smart_referer_candidates(&orig, &fin);
        assert_eq!(cands[0], "https://www.nvidia.cn/");
        assert_eq!(cands[1], "https://www.nvidia.com/");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    #[ignore]
    async fn test_live_nvidia_probe_and_multi_tcp_speed() {
        let mgr = DownloadManager::new();
        let url = "https://cn.download.nvidia.com/nvapp/client/11.0.9.603/x64/NVIDIA_app_v11.0.9.603_x64.exe";
        let probe = mgr.probe_url(url, None).await.unwrap();
        println!(
            "LIVE PROBE: name={} size={} supports_range={} auto_referer={:?}",
            probe.filename, probe.total_bytes, probe.supports_range, probe.effective_referer
        );
        assert!(probe.total_bytes > 100_000_000);
        assert!(probe.supports_range);
        assert!(probe.effective_referer.is_some());

        // Download first 16 MiB across 16 parallel TCP sockets to measure live throughput!
        let sample_bytes: u64 = 16 * 1024 * 1024;
        let tmp_file = std::env::temp_dir().join(format!("omniforge_nv_live_{}.bin", Uuid::new_v4()));
        {
            let f = OpenOptions::new().create(true).write(true).open(&tmp_file).unwrap();
            mark_file_sparse(&f);
            f.set_len(sample_bytes).unwrap();
        }
        let eff_url = mgr
            .resolve_effective_url(url, probe.effective_referer.as_deref())
            .await;
        let initial = build_chunks(sample_bytes, 16, true);
        let live_chunks: Arc<RwLock<Vec<Arc<LiveChunk>>>> = Arc::new(RwLock::new(
            initial.iter().map(|c| Arc::new(LiveChunk::from_state(c))).collect(),
        ));
        let steal_lock = Arc::new(Mutex::new(()));
        let cancel = Arc::new(AtomicBool::new(false));
        let counter = Arc::new(AtomicU64::new(0));

        let start = Instant::now();
        let mut handles = Vec::new();
        for c in live_chunks.read().iter().cloned() {
            handles.push(tokio::spawn(run_worker_with_stealing(
                mgr.h1_client.clone(),
                mgr.auto_client.clone(),
                eff_url.clone(),
                url.to_string(),
                probe.effective_referer.clone(),
                tmp_file.clone(),
                c,
                true,
                0,
                Arc::clone(&cancel),
                Arc::clone(&live_chunks),
                Arc::clone(&steal_lock),
                Arc::clone(&counter),
            )));
        }
        for h in handles {
            h.await.unwrap().unwrap();
        }
        let secs = start.elapsed().as_secs_f64();
        let got = counter.load(Ordering::Relaxed);
        let mbps = (got as f64 / (1024.0 * 1024.0)) / secs;
        let _ = fs::remove_file(&tmp_file);
        println!(
            "LIVE NVIDIA 16-TCP DOWNLOAD: {:.2} MiB in {:.2}s => {:.2} MB/s (chunks={})",
            got as f64 / (1024.0 * 1024.0),
            secs,
            mbps,
            live_chunks.read().len()
        );
        assert_eq!(got, sample_bytes);
    }
}
