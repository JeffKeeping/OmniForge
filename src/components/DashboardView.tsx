import {
  Activity,
  ChevronRight,
  Download,
  MemoryStick,
  PackageMinus,
  Search,
  Trash2,
} from "lucide-react";
import {
  ActiveTab,
  DownloadTask,
  IndexStatus,
  LiveMetrics,
  PhysicalDiskHealth,
  formatBytes,
  formatSpeed,
  formatUptime,
} from "../types";

interface DashboardViewProps {
  metrics: LiveMetrics | null;
  disks: PhysicalDiskHealth[];
  installedAppCount: number;
  downloads: DownloadTask[];
  indexStatus: IndexStatus | null;
  reclaimableBytes: number;
  onNavigate: (tab: ActiveTab) => void;
}

export function DashboardView({
  metrics,
  disks,
  installedAppCount,
  downloads,
  indexStatus,
  reclaimableBytes,
  onNavigate,
}: DashboardViewProps) {
  const activeDownloads = downloads.filter((d) => d.status === "downloading");
  const totalSpeed = activeDownloads.reduce((acc, d) => acc + d.speed_bps, 0);
  const indexedTotal = indexStatus
    ? indexStatus.indexed_files + indexStatus.indexed_dirs
    : 0;
  const primaryDisk = disks[0] ?? null;

  return (
    <div className="h-full overflow-y-auto">
    <div className="p-6 space-y-5 max-w-5xl mx-auto">
      {/* Clean Header */}
      <div className="flex items-baseline gap-3">
        <h1 className="text-[20px] font-semibold tracking-tight">概览</h1>
        {metrics && (
          <span
            className="text-xs tabular-nums"
            style={{ color: "var(--text-tertiary)" }}
          >
            已运行 {formatUptime(metrics.uptime_seconds)}
          </span>
        )}
      </div>

      {/* 5 Core Module Entry Cards */}
      <div className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-3 gap-3.5">
        <button
          onClick={() => onNavigate("cleaner")}
          className="win-card win-card-interactive p-5 text-left cursor-pointer group"
        >
          <div className="flex items-center justify-between">
            <span
              className="inline-flex items-center gap-2 text-xs font-medium"
              style={{ color: "var(--text-secondary)" }}
            >
              <Trash2 className="w-4 h-4 stroke-[1.7]" style={{ color: "var(--accent-text)" }} />
              空间清理
            </span>
            <ChevronRight
              className="w-4 h-4 opacity-40 group-hover:opacity-100 group-hover:translate-x-0.5 transition-all"
              style={{ color: "var(--text-secondary)" }}
            />
          </div>
          <div className="text-2xl font-semibold mt-4 tabular-nums tracking-tight">
            {reclaimableBytes > 0 ? formatBytes(reclaimableBytes) : "待扫描"}
          </div>
        </button>

        <button
          onClick={() => onNavigate("uninstaller")}
          className="win-card win-card-interactive p-5 text-left cursor-pointer group"
        >
          <div className="flex items-center justify-between">
            <span
              className="inline-flex items-center gap-2 text-xs font-medium"
              style={{ color: "var(--text-secondary)" }}
            >
              <PackageMinus
                className="w-4 h-4 stroke-[1.7]"
                style={{ color: "var(--accent-text)" }}
              />
              应用卸载
            </span>
            <ChevronRight
              className="w-4 h-4 opacity-40 group-hover:opacity-100 group-hover:translate-x-0.5 transition-all"
              style={{ color: "var(--text-secondary)" }}
            />
          </div>
          <div className="text-2xl font-semibold mt-4 tabular-nums tracking-tight">
            {installedAppCount} 项
          </div>
        </button>

        <button
          onClick={() => onNavigate("disk_health")}
          className="win-card win-card-interactive p-5 text-left cursor-pointer group"
        >
          <div className="flex items-center justify-between">
            <span
              className="inline-flex items-center gap-2 text-xs font-medium"
              style={{ color: "var(--text-secondary)" }}
            >
              <Activity className="w-4 h-4 stroke-[1.7]" style={{ color: "var(--accent-text)" }} />
              磁盘健康
            </span>
            <ChevronRight
              className="w-4 h-4 opacity-40 group-hover:opacity-100 group-hover:translate-x-0.5 transition-all"
              style={{ color: "var(--text-secondary)" }}
            />
          </div>
          <div className="text-2xl font-semibold mt-4 tabular-nums tracking-tight flex items-baseline gap-2.5">
            <span>
              {primaryDisk?.temperature_c !== null && primaryDisk?.temperature_c !== undefined
                ? `${primaryDisk.temperature_c} °C`
                : `${disks.length} 块硬盘`}
            </span>
            {primaryDisk?.health_percent !== null && primaryDisk?.health_percent !== undefined && (
              <span
                className="text-sm font-medium"
                style={{ color: "var(--success)" }}
              >
                {primaryDisk.health_percent}%
              </span>
            )}
          </div>
        </button>

        <button
          onClick={() => onNavigate("memory")}
          className="win-card win-card-interactive p-5 text-left cursor-pointer group"
        >
          <div className="flex items-center justify-between">
            <span
              className="inline-flex items-center gap-2 text-xs font-medium"
              style={{ color: "var(--text-secondary)" }}
            >
              <MemoryStick
                className="w-4 h-4 stroke-[1.7]"
                style={{ color: "var(--accent-text)" }}
              />
              内存优化
            </span>
            <ChevronRight
              className="w-4 h-4 opacity-40 group-hover:opacity-100 group-hover:translate-x-0.5 transition-all"
              style={{ color: "var(--text-secondary)" }}
            />
          </div>
          <div className="text-2xl font-semibold mt-4 tabular-nums tracking-tight flex items-baseline gap-2.5">
            <span>{metrics ? `${metrics.mem_percent.toFixed(0)}%` : "—"}</span>
            {metrics && (
              <span
                className="text-xs font-normal"
                style={{ color: "var(--text-tertiary)" }}
              >
                {formatBytes(metrics.mem_used_bytes)} / {formatBytes(metrics.mem_total_bytes)}
              </span>
            )}
          </div>
        </button>

        <button
          onClick={() => onNavigate("downloader")}
          className="win-card win-card-interactive p-5 text-left cursor-pointer group"
        >
          <div className="flex items-center justify-between">
            <span
              className="inline-flex items-center gap-2 text-xs font-medium"
              style={{ color: "var(--text-secondary)" }}
            >
              <Download className="w-4 h-4 stroke-[1.7]" style={{ color: "var(--accent-text)" }} />
              下载
            </span>
            <ChevronRight
              className="w-4 h-4 opacity-40 group-hover:opacity-100 group-hover:translate-x-0.5 transition-all"
              style={{ color: "var(--text-secondary)" }}
            />
          </div>
          <div className="text-2xl font-semibold mt-4 tabular-nums tracking-tight">
            {activeDownloads.length > 0
              ? formatSpeed(totalSpeed)
              : `${downloads.length} 项`}
          </div>
        </button>

        <button
          onClick={() => onNavigate("search")}
          className="win-card win-card-interactive p-5 text-left cursor-pointer group"
        >
          <div className="flex items-center justify-between">
            <span
              className="inline-flex items-center gap-2 text-xs font-medium"
              style={{ color: "var(--text-secondary)" }}
            >
              <Search className="w-4 h-4 stroke-[1.7]" style={{ color: "var(--accent-text)" }} />
              文件搜索
            </span>
            <ChevronRight
              className="w-4 h-4 opacity-40 group-hover:opacity-100 group-hover:translate-x-0.5 transition-all"
              style={{ color: "var(--text-secondary)" }}
            />
          </div>
          <div className="text-2xl font-semibold mt-4 tabular-nums tracking-tight">
            {indexedTotal > 0
              ? indexedTotal.toLocaleString()
              : indexStatus?.engine_mode === "LAZY_MIGRATE"
              ? "已缓存"
              : "待索引"}
          </div>
        </button>
      </div>
    </div>
    </div>
  );
}
