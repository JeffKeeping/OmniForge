import { invoke } from "@tauri-apps/api/core";
import { Check, Loader2, MemoryStick, RefreshCw, Shield, Sparkles } from "lucide-react";
import { useCallback, useEffect, useRef, useState } from "react";
import {
  MemoryCleanOptions,
  MemoryCleanResult,
  MemoryHistoryStore,
  MemorySnapshot,
  ProcessMemoryItem,
  formatBytes,
} from "../types";

interface MemoryViewProps {
  history: MemoryHistoryStore;
  onHistoryChange: (next: MemoryHistoryStore) => void;
  onRelaunchAdmin: () => void;
  onNotify: (msg: string, tone?: "info" | "success" | "error") => void;
}

const DEFAULT_OPTS: MemoryCleanOptions = {
  working_sets: true,
  system_file_cache: true,
  standby_list: true,
  standby_list_low: false,
  modified_page_list: false,
  combine_memory_lists: false,
};

export function MemoryView({
  history,
  onHistoryChange,
  onRelaunchAdmin,
  onNotify,
}: MemoryViewProps) {
  const [snap, setSnap] = useState<MemorySnapshot | null>(null);
  const [topProcs, setTopProcs] = useState<ProcessMemoryItem[]>([]);
  const [opts, setOpts] = useState<MemoryCleanOptions>(DEFAULT_OPTS);
  const [cleaning, setCleaning] = useState(false);
  const [refreshing, setRefreshing] = useState(false);
  const logs = history.logs;
  const totalFreed = history.total_freed_bytes;

  // Auto-clean policies (off by default — zero background polling unless enabled)
  const [autoThresholdEnabled, setAutoThresholdEnabled] = useState(false);
  const [autoThresholdPct, setAutoThresholdPct] = useState(80);
  const [intervalEnabled, setIntervalEnabled] = useState(false);
  const [intervalMinutes, setIntervalMinutes] = useState(30);
  const lastAutoCleanRef = useRef<number>(0);

  const loadSnapshotAndProcs = useCallback(async () => {
    setRefreshing(true);
    try {
      const [s, list, hist] = await Promise.all([
        invoke<MemorySnapshot>("get_memory_snapshot"),
        invoke<ProcessMemoryItem[]>("list_top_memory_processes", { limit: 8 }),
        invoke<MemoryHistoryStore>("get_memory_history"),
      ]);
      setSnap(s);
      setTopProcs(list);
      onHistoryChange(hist);
    } catch {
      // ignore
    } finally {
      setRefreshing(false);
    }
  }, [onHistoryChange]);

  // One-shot load on view enter (no continuous polling)
  useEffect(() => {
    loadSnapshotAndProcs();
  }, [loadSnapshotAndProcs]);

  const runClean = useCallback(
    async (silent = false) => {
      if (cleaning) return;
      setCleaning(true);
      try {
        const res = await invoke<MemoryCleanResult>("clean_system_memory", {
          options: opts,
        });
        setSnap((prev) =>
          prev
            ? {
                ...prev,
                phys_used_bytes: res.after_used_bytes,
                phys_free_bytes: Math.max(0, prev.phys_total_bytes - res.after_used_bytes),
                phys_percent: res.after_percent,
              }
            : prev
        );
        if (!silent) {
          onNotify(`已释放 ${formatBytes(Math.max(0, res.freed_bytes))}`, "success");
        }
        setCleaning(false);
        // Refresh full snapshot & top processes in background without holding button disabled
        loadSnapshotAndProcs();
        return;
      } catch (e) {
        if (!silent) onNotify(String(e), "error");
      } finally {
        setCleaning(false);
      }
    },
    [cleaning, opts, onNotify, loadSnapshotAndProcs]
  );

  // Only check threshold when explicitly enabled by user
  useEffect(() => {
    if (!autoThresholdEnabled) return;
    const timer = setInterval(async () => {
      try {
        const s = await invoke<MemorySnapshot>("get_memory_snapshot");
        setSnap(s);
        if (
          s.phys_percent >= autoThresholdPct &&
          Date.now() - lastAutoCleanRef.current > 30_000
        ) {
          lastAutoCleanRef.current = Date.now();
          runClean(true);
        }
      } catch {
        // ignore
      }
    }, 5000);
    return () => clearInterval(timer);
  }, [autoThresholdEnabled, autoThresholdPct, runClean]);

  useEffect(() => {
    if (!intervalEnabled) return;
    const ms = Math.max(5, intervalMinutes) * 60 * 1000;
    const timer = setInterval(() => {
      runClean(true);
    }, ms);
    return () => clearInterval(timer);
  }, [intervalEnabled, intervalMinutes, runClean]);

  const handleTrimProcess = async (proc: ProcessMemoryItem) => {
    try {
      const freed = await invoke<number>("trim_process_memory", {
        pid: proc.pid,
        procName: proc.name,
      });
      onNotify(`${proc.name} 已释放 ${formatBytes(freed)}`, "success");
      await loadSnapshotAndProcs();
    } catch (e) {
      onNotify(String(e), "error");
    }
  };

  const handleClearHistory = async () => {
    try {
      const next = await invoke<MemoryHistoryStore>("clear_memory_history");
      onHistoryChange(next);
      onNotify("清理记录已清空", "info");
    } catch (e) {
      onNotify(String(e), "error");
    }
  };

  const toggleOpt = (key: keyof MemoryCleanOptions) => {
    setOpts((prev) => ({ ...prev, [key]: !prev[key] }));
  };

  const areaItems: {
    key: keyof MemoryCleanOptions;
    label: string;
    admin: boolean;
    heavy?: string;
  }[] = [
    { key: "working_sets", label: "工作集", admin: false },
    { key: "system_file_cache", label: "系统文件缓存", admin: true },
    { key: "standby_list", label: "备用内存列表", admin: true },
    { key: "standby_list_low", label: "低优先级备用列表", admin: true },
    {
      key: "modified_page_list",
      label: "已修改页列表",
      admin: true,
      heavy: "同步刷盘·较慢",
    },
    {
      key: "combine_memory_lists",
      label: "内存页合并",
      admin: true,
      heavy: "全内存扫描·较慢",
    },
  ];

  return (
    <div className="h-full flex flex-col overflow-hidden">
      {/* Header */}
      <div
        className="px-6 h-14 shrink-0 border-b flex items-center justify-between gap-3"
        style={{ borderColor: "var(--divider)" }}
      >
        <div className="flex items-baseline gap-3">
          <h1 className="text-[18px] font-semibold tracking-tight">内存优化</h1>
          {totalFreed > 0 && (
            <span className="text-xs tabular-nums" style={{ color: "var(--success)" }}>
              累计释放 {formatBytes(totalFreed)}
            </span>
          )}
        </div>

        <div className="flex items-center gap-2">
          <button
            onClick={loadSnapshotAndProcs}
            disabled={refreshing}
            className="win-btn px-3 h-8 text-xs flex items-center gap-1.5 cursor-pointer"
          >
            <RefreshCw className={`w-3.5 h-3.5 ${refreshing ? "animate-spin" : ""}`} />
            <span>刷新</span>
          </button>
          <button
            onClick={() => runClean(false)}
            disabled={cleaning}
            className="win-btn-accent px-4 h-8 text-xs flex items-center gap-1.5 cursor-pointer"
          >
            {cleaning ? (
              <Loader2 className="w-3.5 h-3.5 animate-spin" />
            ) : (
              <Sparkles className="w-3.5 h-3.5" />
            )}
            <span>{cleaning ? "清理中" : "清理内存"}</span>
          </button>
        </div>
      </div>

      {/* Main Content */}
      <div className="flex-1 overflow-y-auto p-6 space-y-5 max-w-5xl">
        {/* Static Memory Summary & Bars */}
        <div className="win-card p-5 space-y-4">
          <div className="flex items-center justify-between">
            <div className="flex items-center gap-2">
              <MemoryStick className="w-4 h-4" style={{ color: "var(--accent-text)" }} />
              <span className="text-sm font-medium">物理内存</span>
            </div>
            <div className="flex items-baseline gap-3 tabular-nums">
              <span className="text-2xl font-semibold">
                {snap ? `${snap.phys_percent.toFixed(0)}%` : "—"}
              </span>
              {snap && (
                <span className="text-xs" style={{ color: "var(--text-tertiary)" }}>
                  {formatBytes(snap.phys_used_bytes)} / {formatBytes(snap.phys_total_bytes)}
                </span>
              )}
            </div>
          </div>

          {snap && (
            <div
              className="grid grid-cols-1 md:grid-cols-3 gap-4 pt-2 border-t"
              style={{ borderColor: "var(--divider)" }}
            >
              <div className="space-y-1.5">
                <div className="flex justify-between text-xs tabular-nums">
                  <span style={{ color: "var(--text-secondary)" }}>物理内存</span>
                  <span>可用 {formatBytes(snap.phys_free_bytes)}</span>
                </div>
                <div className="h-1.5 rounded-full overflow-hidden" style={{ background: "var(--track-bg)" }}>
                  <div
                    className="h-full rounded-full transition-all duration-300"
                    style={{
                      width: `${Math.min(100, snap.phys_percent)}%`,
                      background: snap.phys_percent >= 85 ? "var(--danger)" : "var(--accent)",
                    }}
                  />
                </div>
              </div>

              <div className="space-y-1.5">
                <div className="flex justify-between text-xs tabular-nums">
                  <span style={{ color: "var(--text-secondary)" }}>提交虚拟内存</span>
                  <span>
                    {formatBytes(snap.page_used_bytes)} / {formatBytes(snap.page_total_bytes)}
                  </span>
                </div>
                <div className="h-1.5 rounded-full overflow-hidden" style={{ background: "var(--track-bg)" }}>
                  <div
                    className="h-full rounded-full transition-all duration-300"
                    style={{
                      width: `${Math.min(100, snap.page_percent)}%`,
                      background: "var(--accent)",
                    }}
                  />
                </div>
              </div>

              <div className="space-y-1.5">
                <div className="flex justify-between text-xs tabular-nums">
                  <span style={{ color: "var(--text-secondary)" }}>系统文件缓存</span>
                  <span>{formatBytes(snap.system_cache_bytes)}</span>
                </div>
                <div
                  className="flex justify-between text-[11px] tabular-nums"
                  style={{ color: "var(--text-tertiary)" }}
                >
                  <span>进程 {snap.process_count}</span>
                  <span>线程 {snap.thread_count}</span>
                  <span>句柄 {snap.handle_count.toLocaleString()}</span>
                </div>
              </div>
            </div>
          )}
        </div>

        {snap && !snap.is_elevated && (
          <div className="win-card p-3.5 flex items-center justify-between gap-4">
            <div className="flex items-center gap-2 text-xs">
              <Shield className="w-4 h-4 shrink-0" style={{ color: "var(--warning)" }} />
              <span>备用列表与系统文件缓存清理需要管理员权限</span>
            </div>
            <button
              onClick={onRelaunchAdmin}
              className="win-btn-accent px-3.5 h-7 text-xs shrink-0 cursor-pointer"
            >
              开启管理员权限
            </button>
          </div>
        )}

        {/* Cleaning Regions + Auto Policies */}
        <div className="grid grid-cols-1 md:grid-cols-2 gap-4">
          <div className="win-card p-4 space-y-2.5">
            <div className="text-xs font-semibold" style={{ color: "var(--text-secondary)" }}>
              清理区域
            </div>
            <div className="space-y-2">
              {areaItems.map((it) => {
                const checked = opts[it.key];
                return (
                  <div
                    key={it.key}
                    onClick={() => toggleOpt(it.key)}
                    className="flex items-center justify-between py-1 cursor-pointer select-none"
                  >
                    <div className="flex items-center gap-2.5">
                      <span
                        className="w-[18px] h-[18px] rounded-[6px] flex items-center justify-center shrink-0 transition"
                        style={{
                          background: checked ? "var(--accent)" : "transparent",
                          border: checked
                            ? "1px solid var(--accent)"
                            : "1px solid var(--input-border-bottom)",
                          color: "var(--accent-on)",
                        }}
                      >
                        {checked && <Check className="w-3 h-3 stroke-[3]" />}
                      </span>
                      <span className="text-[13px]">{it.label}</span>
                      {it.heavy && (
                        <span
                          className="win-pill-adv px-1.5 py-[1px] text-[10.5px] leading-4"
                          title={it.heavy}
                        >
                          深度
                        </span>
                      )}
                    </div>
                    {it.admin && (
                      <Shield className="w-3.5 h-3.5" style={{ color: "var(--warning)" }} />
                    )}
                  </div>
                );
              })}
            </div>
          </div>

          <div className="space-y-4">
            {/* Auto Clean Card (Threshold + Interval) */}
            <div className="win-card p-4 space-y-3.5">
              <div className="space-y-2">
                <div className="flex items-center justify-between">
                  <span className="text-xs font-semibold" style={{ color: "var(--text-secondary)" }}>
                    超阈值自动清理 ({autoThresholdPct}%)
                  </span>
                  <button
                    onClick={() => setAutoThresholdEnabled((v) => !v)}
                    role="switch"
                    aria-checked={autoThresholdEnabled}
                    className="w-10 h-5 rounded-full relative transition cursor-pointer"
                    style={{
                      background: autoThresholdEnabled ? "var(--accent)" : "transparent",
                      border: autoThresholdEnabled
                        ? "1px solid var(--accent)"
                        : "1px solid var(--input-border-bottom)",
                    }}
                  >
                    <span
                      className="block w-3 h-3 rounded-full absolute top-1/2 -translate-y-1/2 transition-all"
                      style={{
                        left: autoThresholdEnabled ? "22px" : "4px",
                        background: autoThresholdEnabled
                          ? "var(--accent-on)"
                          : "var(--text-secondary)",
                      }}
                    />
                  </button>
                </div>
                <input
                  type="range"
                  min={50}
                  max={95}
                  value={autoThresholdPct}
                  onChange={(e) => setAutoThresholdPct(Number(e.target.value))}
                  className="w-full"
                  style={{ accentColor: "var(--accent)" }}
                />
              </div>

              <div className="pt-2.5 border-t flex items-center justify-between gap-2" style={{ borderColor: "var(--divider)" }}>
                <div className="flex items-center gap-2 text-xs">
                  <span style={{ color: "var(--text-secondary)" }}>定时清理</span>
                  <div className="flex items-center gap-1">
                    {[15, 30, 60].map((m) => (
                      <button
                        key={m}
                        onClick={() => setIntervalMinutes(m)}
                        className={
                          intervalMinutes === m
                            ? "win-btn-accent px-2 h-6 text-[11px] cursor-pointer"
                            : "win-btn px-2 h-6 text-[11px] cursor-pointer"
                        }
                      >
                        {m}m
                      </button>
                    ))}
                  </div>
                </div>
                <button
                  onClick={() => setIntervalEnabled((v) => !v)}
                  role="switch"
                  aria-checked={intervalEnabled}
                  className="w-10 h-5 rounded-full relative transition cursor-pointer shrink-0"
                  style={{
                    background: intervalEnabled ? "var(--accent)" : "transparent",
                    border: intervalEnabled
                      ? "1px solid var(--accent)"
                      : "1px solid var(--input-border-bottom)",
                  }}
                >
                  <span
                    className="block w-3 h-3 rounded-full absolute top-1/2 -translate-y-1/2 transition-all"
                    style={{
                      left: intervalEnabled ? "22px" : "4px",
                      background: intervalEnabled
                        ? "var(--accent-on)"
                        : "var(--text-secondary)",
                    }}
                  />
                </button>
              </div>
            </div>

            {/* Clean History */}
            <div className="win-card p-4 space-y-2">
              <div className="flex items-center justify-between">
                <div className="text-xs font-semibold" style={{ color: "var(--text-secondary)" }}>
                  清理记录
                </div>
                {logs.length > 0 && (
                  <button
                    onClick={handleClearHistory}
                    className="text-[11px] hover:underline cursor-pointer"
                    style={{ color: "var(--text-tertiary)" }}
                  >
                    清空
                  </button>
                )}
              </div>
              {logs.length === 0 ? (
                <div className="text-xs py-3 text-center" style={{ color: "var(--text-tertiary)" }}>
                  暂无记录
                </div>
              ) : (
                <div className="space-y-1.5 max-h-32 overflow-y-auto">
                  {logs.map((l, idx) => (
                    <div
                      key={idx}
                      className="flex items-center justify-between text-xs py-1 border-t first:border-t-0 tabular-nums"
                      style={{ borderColor: "var(--divider)" }}
                    >
                      <span style={{ color: "var(--text-tertiary)" }}>{l.timestamp}</span>
                      <span style={{ color: "var(--text-secondary)" }}>
                        {l.before_percent.toFixed(0)}% → {l.after_percent.toFixed(0)}%
                      </span>
                      <span className="font-medium" style={{ color: "var(--success)" }}>
                        +{formatBytes(l.freed_bytes)}
                      </span>
                    </div>
                  ))}
                </div>
              )}
            </div>
          </div>
        </div>

        {/* Top Memory Consumers (per-process trim) */}
        {topProcs.length > 0 && (
          <div className="win-card overflow-hidden">
            <div
              className="px-4 py-2.5 border-b text-xs font-semibold"
              style={{ borderColor: "var(--divider)", color: "var(--text-secondary)" }}
            >
              高占用进程
            </div>
            <div className="divide-y" style={{ borderColor: "var(--divider)" }}>
              {topProcs.map((proc) => (
                <div
                  key={proc.pid}
                  className="px-4 py-2 flex items-center justify-between gap-3 text-xs group"
                  style={{ borderColor: "var(--divider)" }}
                >
                  <div className="min-w-0 flex items-center gap-2.5">
                    <span className="truncate font-medium">{proc.name}</span>
                    <span
                      className="text-[11px] font-mono tabular-nums"
                      style={{ color: "var(--text-tertiary)" }}
                    >
                      {proc.pid}
                    </span>
                  </div>
                  <div className="flex items-center gap-3 shrink-0 tabular-nums">
                    <span className="font-medium">{formatBytes(proc.working_set_bytes)}</span>
                    <button
                      onClick={() => handleTrimProcess(proc)}
                      className="win-btn px-2.5 h-6 text-[11px] cursor-pointer"
                    >
                      释放
                    </button>
                  </div>
                </div>
              ))}
            </div>
          </div>
        )}
      </div>
    </div>
  );
}
