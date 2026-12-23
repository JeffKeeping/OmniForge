import { invoke } from "@tauri-apps/api/core";
import { open } from "@tauri-apps/plugin-dialog";
import {
  CheckCheck,
  Clipboard,
  Download,
  FileCheck,
  FolderOpen,
  Globe,
  Loader2,
  Pause,
  Play,
  Plus,
  Trash2,
  X,
} from "lucide-react";
import { useEffect, useMemo, useState } from "react";
import {
  DownloadTask,
  ProbeResult,
  formatBytes,
  formatEta,
  formatSpeed,
} from "../types";

interface DownloaderViewProps {
  tasks: DownloadTask[];
  defaultDir: string;
  onTasksChange: (tasks: DownloadTask[]) => void;
  onNotify: (msg: string, tone?: "info" | "success" | "error") => void;
}

const CATEGORIES = ["全部", "下载中", "已完成", "视频", "压缩包", "程序与镜像", "文档", "音频", "其他"];

function SpeedSparkline({ data }: { data: number[] }) {
  if (!data || data.length < 2) return null;
  const max = Math.max(...data, 1);
  const w = 96;
  const h = 22;
  const pts = data
    .map((v, i) => {
      const x = (i / (data.length - 1)) * w;
      const y = h - (v / max) * (h - 4) - 2;
      return `${x.toFixed(1)},${y.toFixed(1)}`;
    })
    .join(" ");
  return (
    <svg width={w} height={h} className="overflow-visible">
      <polyline
        fill="none"
        stroke="var(--accent)"
        strokeWidth="1.5"
        strokeLinecap="round"
        strokeLinejoin="round"
        points={pts}
      />
    </svg>
  );
}

export function DownloaderView({
  tasks,
  defaultDir,
  onTasksChange,
  onNotify,
}: DownloaderViewProps) {
  const [filterCat, setFilterCat] = useState("全部");
  const [showModal, setShowModal] = useState(false);
  const [modalMode, setModalMode] = useState<"single" | "batch">("single");
  const [clipboardWatch, setClipboardWatch] = useState(false);
  const [lastClipUrl, setLastClipUrl] = useState("");

  const [url, setUrl] = useState("");
  const [batchUrls, setBatchUrls] = useState("");
  const [filename, setFilename] = useState("");
  const [saveDir, setSaveDir] = useState(defaultDir);
  const [threads, setThreads] = useState(16);
  const [speedLimit, setSpeedLimit] = useState(0);
  const [referer, setReferer] = useState("");
  const [probing, setProbing] = useState(false);
  const [probeInfo, setProbeInfo] = useState<ProbeResult | null>(null);
  const [submitting, setSubmitting] = useState(false);

  useEffect(() => {
    if (!clipboardWatch) return;
    const timer = setInterval(async () => {
      try {
        const clip = await invoke<string | null>("read_clipboard_url");
        if (clip && clip !== lastClipUrl) {
          setLastClipUrl(clip);
          setUrl(clip);
          setModalMode("single");
          setShowModal(true);
          onNotify("已捕获剪贴板链接", "info");
        }
      } catch {
        // ignore
      }
    }, 1500);
    return () => clearInterval(timer);
  }, [clipboardWatch, lastClipUrl, onNotify]);

  const filteredTasks = useMemo(() => {
    return tasks.filter((t) => {
      if (filterCat === "全部") return true;
      if (filterCat === "下载中")
        return t.status === "downloading" || t.status === "queued" || t.status === "paused";
      if (filterCat === "已完成") return t.status === "completed";
      return t.category === filterCat;
    });
  }, [tasks, filterCat]);

  const aggregateSpeed = useMemo(
    () => tasks.filter((t) => t.status === "downloading").reduce((a, b) => a + b.speed_bps, 0),
    [tasks]
  );

  const hasActive = tasks.some((t) => t.status === "downloading" || t.status === "queued");
  const hasPaused = tasks.some((t) => t.status === "paused" || t.status === "failed");
  const hasCompleted = tasks.some((t) => t.status === "completed");

  const handlePickDir = async () => {
    try {
      const dir = await open({ directory: true, multiple: false });
      if (typeof dir === "string" && dir) setSaveDir(dir);
    } catch {
      // ignore
    }
  };

  const handleProbe = async () => {
    if (!url.trim()) return;
    setProbing(true);
    try {
      const info = await invoke<ProbeResult>("probe_download_url", {
        url: url.trim(),
        referer: referer.trim() || null,
      });
      setProbeInfo(info);
      setFilename(info.filename);
      setSaveDir(info.suggested_dir);
      if (!referer.trim() && info.effective_referer) {
        setReferer(info.effective_referer);
      }
    } catch (e) {
      onNotify(String(e), "error");
    } finally {
      setProbing(false);
    }
  };

  const handleCreateDownload = async () => {
    setSubmitting(true);
    try {
      if (modalMode === "batch") {
        const urls = batchUrls
          .split(/\r?\n/)
          .map((s) => s.trim())
          .filter((s) => s.startsWith("http://") || s.startsWith("https://"));
        if (urls.length === 0) return;
        const n = await invoke<number>("add_batch_downloads", {
          urls,
          saveDir: saveDir.trim() || null,
          threads,
        });
        setShowModal(false);
        setBatchUrls("");
        onNotify(`已添加 ${n} 个下载任务`, "success");
      } else {
        if (!url.trim()) return;
        await invoke<DownloadTask>("add_download_task", {
          request: {
            url: url.trim(),
            filename: filename.trim() || null,
            save_dir: saveDir.trim() || null,
            threads,
            speed_limit_kbps: speedLimit,
            referer: referer.trim() || null,
            auto_categorize: true,
          },
        });
        setShowModal(false);
        setUrl("");
        setFilename("");
        setProbeInfo(null);
      }
    } catch (e) {
      onNotify(String(e), "error");
    } finally {
      setSubmitting(false);
    }
  };

  const handleExportBridge = async () => {
    try {
      const path = await invoke<string>("export_browser_bridge");
      onNotify(`已导出: ${path}`, "success");
    } catch (e) {
      onNotify(String(e), "error");
    }
  };

  const handleVerifyHash = async (taskId: string) => {
    try {
      const hash = await invoke<string>("verify_download_sha256", { taskId });
      onNotify(`SHA-256: ${hash.slice(0, 16)}…`, "success");
    } catch (e) {
      onNotify(String(e), "error");
    }
  };

  const handleRemove = async (taskId: string, deleteFile: boolean) => {
    try {
      await invoke("remove_download_task", { taskId, deleteFile });
      const latest = await invoke<DownloadTask[]>("list_downloads");
      onTasksChange(latest);
    } catch (e) {
      onNotify(String(e), "error");
    }
  };

  return (
    <div className="h-full flex flex-col overflow-hidden">
      {/* CommandBar Header */}
      <div
        className="px-6 h-14 shrink-0 border-b flex items-center justify-between gap-3"
        style={{ borderColor: "var(--divider)" }}
      >
        <div className="flex items-center gap-3">
          <h1 className="text-[18px] font-semibold tracking-tight">下载</h1>
          {aggregateSpeed > 0 && (
            <span
              className="text-xs font-medium tabular-nums"
              style={{ color: "var(--accent-text)" }}
            >
              {formatSpeed(aggregateSpeed)}
            </span>
          )}
        </div>

        <div className="flex items-center gap-1.5">
          {hasActive && (
            <button
              onClick={() => invoke("pause_all_downloads")}
              className="win-btn px-2.5 h-8 text-xs flex items-center gap-1 cursor-pointer"
              title="全部暂停"
            >
              <Pause className="w-3.5 h-3.5" />
            </button>
          )}
          {hasPaused && (
            <button
              onClick={() => invoke("resume_all_downloads")}
              className="win-btn px-2.5 h-8 text-xs flex items-center gap-1 cursor-pointer"
              title="全部继续"
            >
              <Play className="w-3.5 h-3.5" />
            </button>
          )}
          {hasCompleted && (
            <button
              onClick={() => invoke("clear_completed_downloads")}
              className="win-btn px-2.5 h-8 text-xs flex items-center gap-1 cursor-pointer"
              title="清除已完成记录"
            >
              <CheckCheck className="w-3.5 h-3.5" />
            </button>
          )}

          <button
            onClick={() => setClipboardWatch((v) => !v)}
            className="win-btn px-3 h-8 text-xs flex items-center gap-1.5 cursor-pointer"
            style={
              clipboardWatch
                ? { borderColor: "var(--accent)", color: "var(--accent-text)" }
                : undefined
            }
          >
            <Clipboard className="w-3.5 h-3.5" />
            <span>剪贴板</span>
          </button>

          <button
            onClick={handleExportBridge}
            className="win-btn px-3 h-8 text-xs flex items-center gap-1.5 cursor-pointer"
          >
            <Globe className="w-3.5 h-3.5" />
            <span>浏览器桥接</span>
          </button>

          <button
            onClick={() => {
              setSaveDir(defaultDir);
              setShowModal(true);
            }}
            className="win-btn-accent px-3.5 h-8 text-xs flex items-center gap-1.5 cursor-pointer"
          >
            <Plus className="w-3.5 h-3.5" />
            <span>新建</span>
          </button>
        </div>
      </div>

      {/* Fluent Pivot Filter Tabs */}
      <div
        className="px-6 border-b flex items-center gap-4 overflow-x-auto"
        style={{ borderColor: "var(--divider)" }}
      >
        {CATEGORIES.map((cat) => {
          const active = filterCat === cat;
          return (
            <button
              key={cat}
              onClick={() => setFilterCat(cat)}
              className="relative py-2.5 text-xs whitespace-nowrap transition cursor-pointer"
              style={{
                color: active ? "var(--text-primary)" : "var(--text-secondary)",
                fontWeight: active ? 600 : 400,
              }}
            >
              {cat}
              {active && (
                <span
                  className="absolute left-0 right-0 bottom-0 h-[2px] rounded-full"
                  style={{ background: "var(--accent)" }}
                />
              )}
            </button>
          );
        })}
      </div>

      {/* Task List */}
      <div className="flex-1 overflow-y-auto p-5 space-y-2.5">
        {filteredTasks.length === 0 ? (
          <div
            className="h-full flex flex-col items-center justify-center gap-2.5"
            style={{ color: "var(--text-tertiary)" }}
          >
            <Download className="w-7 h-7 stroke-[1.4]" />
            <span className="text-xs">暂无任务</span>
          </div>
        ) : (
          filteredTasks.map((task) => {
            const pct =
              task.total_bytes > 0
                ? Math.min(100, (task.downloaded_bytes / task.total_bytes) * 100)
                : task.status === "completed"
                ? 100
                : 0;
            return (
              <div key={task.id} className="win-card p-4 space-y-3">
                <div className="flex items-center justify-between gap-4">
                  <div className="min-w-0 flex-1 flex items-center gap-2">
                    <span className="text-[13px] font-medium truncate">{task.filename}</span>
                    <span
                      className="text-[11px] tabular-nums shrink-0"
                      style={{ color: "var(--text-tertiary)" }}
                    >
                      {task.threads} 线程
                    </span>
                    {task.status === "failed" && (
                      <span
                        className="text-[11px] truncate"
                        style={{ color: "var(--danger)" }}
                      >
                        {task.error}
                      </span>
                    )}
                  </div>

                  <div className="flex items-center gap-3 shrink-0">
                    {task.status === "downloading" && (
                      <SpeedSparkline data={task.speed_history} />
                    )}
                    <div className="text-right tabular-nums text-xs">
                      <span className="font-medium">
                        {task.status === "downloading"
                          ? formatSpeed(task.speed_bps)
                          : `${pct.toFixed(0)}%`}
                      </span>
                      <span className="ml-2" style={{ color: "var(--text-tertiary)" }}>
                        {formatBytes(task.downloaded_bytes)} /{" "}
                        {task.total_bytes > 0 ? formatBytes(task.total_bytes) : "—"}
                        {task.status === "downloading" && ` · ${formatEta(task.eta_seconds)}`}
                      </span>
                    </div>

                    <div className="flex items-center gap-1">
                      {task.status === "downloading" ? (
                        <button
                          onClick={() => invoke("pause_download_task", { taskId: task.id })}
                          className="win-btn p-1.5 cursor-pointer"
                        >
                          <Pause className="w-3.5 h-3.5" />
                        </button>
                      ) : task.status !== "completed" ? (
                        <button
                          onClick={() => invoke("start_download_task", { taskId: task.id })}
                          className="win-btn p-1.5 cursor-pointer"
                        >
                          <Play className="w-3.5 h-3.5" />
                        </button>
                      ) : null}

                      {task.status === "completed" && (
                        <>
                          <button
                            onClick={() => handleVerifyHash(task.id)}
                            className="win-btn p-1.5 cursor-pointer"
                            title="SHA-256"
                          >
                            <FileCheck className="w-3.5 h-3.5" />
                          </button>
                          <button
                            onClick={() => invoke("open_in_explorer", { path: task.save_path })}
                            className="win-btn p-1.5 cursor-pointer"
                            title="打开位置"
                          >
                            <FolderOpen className="w-3.5 h-3.5" />
                          </button>
                        </>
                      )}

                      <button
                        onClick={() => handleRemove(task.id, false)}
                        className="win-btn p-1.5 cursor-pointer"
                      >
                        <Trash2 className="w-3.5 h-3.5" />
                      </button>
                    </div>
                  </div>
                </div>

                {/* Multi-chunk progress bar */}
                <div className="flex gap-0.5 h-1.5 w-full">
                  {task.chunks.map((c) => {
                    const cTotal = Math.max(1, c.end - c.start + 1);
                    const cPct = c.done ? 100 : Math.min(100, (c.downloaded / cTotal) * 100);
                    return (
                      <div
                        key={c.index}
                        className="flex-1 rounded-full overflow-hidden"
                        style={{ background: "var(--track-bg)" }}
                      >
                        <div
                          className="h-full transition-all duration-300"
                          style={{
                            width: `${cPct}%`,
                            background: c.done ? "var(--success)" : "var(--accent)",
                          }}
                        />
                      </div>
                    );
                  })}
                </div>
              </div>
            );
          })
        )}
      </div>

      {/* Fluent ContentDialog Modal (Single + Batch) */}
      {showModal && (
        <div className="fixed inset-0 z-50 bg-black/45 flex items-center justify-center p-4">
          <div
            className="rounded-lg w-full max-w-lg p-5 space-y-4 shadow-2xl border"
            style={{
              background: "var(--modal-bg)",
              borderColor: "var(--card-border)",
            }}
          >
            <div className="flex items-center justify-between">
              <div className="flex items-center gap-4">
                <h2 className="text-base font-semibold">新建下载</h2>
                <div className="flex items-center gap-1 text-xs">
                  {(
                    [
                      ["single", "单链"],
                      ["batch", "批量"],
                    ] as const
                  ).map(([m, label]) => (
                    <button
                      key={m}
                      onClick={() => setModalMode(m)}
                      className={
                        modalMode === m
                          ? "win-btn-accent px-2.5 h-6 text-[11px] cursor-pointer"
                          : "win-btn px-2.5 h-6 text-[11px] cursor-pointer"
                      }
                    >
                      {label}
                    </button>
                  ))}
                </div>
              </div>
              <button
                onClick={() => setShowModal(false)}
                className="p-1 rounded hover:bg-black/10 dark:hover:bg-white/10 cursor-pointer"
                style={{ color: "var(--text-secondary)" }}
              >
                <X className="w-4 h-4" />
              </button>
            </div>

            <div className="space-y-3 text-xs">
              {modalMode === "single" ? (
                <>
                  <div>
                    <label className="block mb-1" style={{ color: "var(--text-secondary)" }}>
                      链接
                    </label>
                    <div className="flex gap-2">
                      <input
                        value={url}
                        onChange={(e) => setUrl(e.target.value)}
                        placeholder="https://..."
                        className="win-input flex-1 px-2.5 h-8 font-mono"
                      />
                      <button
                        onClick={handleProbe}
                        disabled={probing || !url.trim()}
                        className="win-btn px-3 h-8 cursor-pointer"
                      >
                        {probing ? <Loader2 className="w-3.5 h-3.5 animate-spin" /> : "探测"}
                      </button>
                    </div>
                  </div>

                  {probeInfo && (
                    <div
                      className="flex items-center gap-4 text-[11px] tabular-nums"
                      style={{ color: "var(--text-secondary)" }}
                    >
                      <span>{probeInfo.total_bytes > 0 ? formatBytes(probeInfo.total_bytes) : "流"}</span>
                      <span>{probeInfo.supports_range ? "支持分片" : "单流"}</span>
                      <span>{probeInfo.category}</span>
                    </div>
                  )}

                  <div className="grid grid-cols-2 gap-3">
                    <div>
                      <label className="block mb-1" style={{ color: "var(--text-secondary)" }}>
                        文件名
                      </label>
                      <input
                        value={filename}
                        onChange={(e) => setFilename(e.target.value)}
                        className="win-input w-full px-2.5 h-8"
                      />
                    </div>
                    <div>
                      <label className="block mb-1" style={{ color: "var(--text-secondary)" }}>
                        Referer
                      </label>
                      <input
                        value={referer}
                        onChange={(e) => setReferer(e.target.value)}
                        className="win-input w-full px-2.5 h-8"
                      />
                    </div>
                  </div>
                </>
              ) : (
                <div>
                  <label className="block mb-1" style={{ color: "var(--text-secondary)" }}>
                    每行一个链接
                  </label>
                  <textarea
                    rows={5}
                    value={batchUrls}
                    onChange={(e) => setBatchUrls(e.target.value)}
                    placeholder={"https://example.com/file1.zip\nhttps://example.com/file2.zip"}
                    className="win-input w-full p-2.5 font-mono resize-none"
                  />
                </div>
              )}

              <div>
                <label className="block mb-1" style={{ color: "var(--text-secondary)" }}>
                  保存目录
                </label>
                <div className="flex gap-2">
                  <input
                    value={saveDir}
                    onChange={(e) => setSaveDir(e.target.value)}
                    className="win-input flex-1 px-2.5 h-8 font-mono"
                  />
                  <button
                    onClick={handlePickDir}
                    className="win-btn px-2.5 h-8 cursor-pointer"
                    title="浏览目录"
                  >
                    <FolderOpen className="w-3.5 h-3.5" />
                  </button>
                </div>
              </div>

              <div className="grid grid-cols-2 gap-4 pt-1">
                <div>
                  <div className="flex justify-between mb-1">
                    <span style={{ color: "var(--text-secondary)" }}>线程</span>
                    <span className="tabular-nums font-medium">{threads}</span>
                  </div>
                  <input
                    type="range"
                    min={1}
                    max={64}
                    value={threads}
                    onChange={(e) => setThreads(Number(e.target.value))}
                    className="w-full"
                    style={{ accentColor: "var(--accent)" }}
                  />
                </div>
                {modalMode === "single" && (
                  <div>
                    <label className="block mb-1" style={{ color: "var(--text-secondary)" }}>
                      限速 KB/s
                    </label>
                    <input
                      type="number"
                      min={0}
                      value={speedLimit}
                      onChange={(e) => setSpeedLimit(Math.max(0, Number(e.target.value)))}
                      className="win-input w-full px-2.5 h-8 tabular-nums"
                    />
                  </div>
                )}
              </div>
            </div>

            <div className="flex justify-end gap-2 pt-2">
              <button
                onClick={() => setShowModal(false)}
                className="win-btn px-4 h-8 text-xs cursor-pointer"
              >
                取消
              </button>
              <button
                onClick={handleCreateDownload}
                disabled={
                  submitting ||
                  (modalMode === "single" ? !url.trim() : !batchUrls.trim())
                }
                className="win-btn-accent px-4 h-8 text-xs flex items-center gap-1.5 cursor-pointer"
              >
                {submitting && <Loader2 className="w-3.5 h-3.5 animate-spin" />}
                <span>开始</span>
              </button>
            </div>
          </div>
        </div>
      )}
    </div>
  );
}
