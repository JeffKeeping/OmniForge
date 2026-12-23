import {
  Clock,
  Copy,
  HardDrive,
  RefreshCw,
  Shield,
  Thermometer,
} from "lucide-react";
import { useEffect, useState } from "react";
import { PhysicalDiskHealth, formatBytes } from "../types";

interface DiskHealthViewProps {
  disks: PhysicalDiskHealth[];
  onRefresh: () => void;
  refreshing: boolean;
  onRelaunchAdmin: () => void;
  onNotify: (msg: string, tone?: "info" | "success" | "error") => void;
}

function formatDataGb(gb: number | null): string {
  if (gb === null || gb === undefined) return "—";
  if (gb >= 1024) return `${(gb / 1024).toFixed(2)} TB`;
  return `${gb.toFixed(1)} GB`;
}

function statusMeta(status: string): { label: string; color: string } {
  switch (status) {
    case "good":
      return { label: "良好", color: "var(--success)" };
    case "caution":
      return { label: "警告", color: "var(--warning)" };
    case "bad":
      return { label: "危险", color: "var(--danger)" };
    default:
      return { label: "未知", color: "var(--text-tertiary)" };
  }
}

export function DiskHealthView({
  disks,
  onRefresh,
  refreshing,
  onRelaunchAdmin,
  onNotify,
}: DiskHealthViewProps) {
  const [selectedIdx, setSelectedIdx] = useState<number>(0);

  useEffect(() => {
    if (disks.length > 0 && !disks.some((d) => d.disk_index === selectedIdx)) {
      setSelectedIdx(disks[0].disk_index);
    }
  }, [disks, selectedIdx]);

  // Auto-refresh temperature & SMART every 15s while this view is open
  useEffect(() => {
    const timer = setInterval(onRefresh, 15_000);
    return () => clearInterval(timer);
  }, [onRefresh]);

  const activeDisk = disks.find((d) => d.disk_index === selectedIdx) ?? disks[0] ?? null;

  const handleCopyReport = async () => {
    if (!activeDisk) return;
    const lines = [
      `OmniForge 磁盘健康报告`,
      `型号: ${activeDisk.model}`,
      `容量: ${formatBytes(activeDisk.capacity_bytes)} (${activeDisk.interface_type})`,
      `固件: ${activeDisk.firmware} | 序列号: ${activeDisk.serial}`,
      `分区: ${activeDisk.drive_letters.join(" ") || "-"}`,
      `健康度: ${statusMeta(activeDisk.health_status).label} ${activeDisk.health_percent ?? "-"}%`,
      `温度: ${activeDisk.temperature_c ?? "-"} °C`,
      `通电: ${activeDisk.power_on_hours ?? "-"} 小时 / ${activeDisk.power_cycles ?? "-"} 次`,
      `总读取: ${formatDataGb(activeDisk.host_reads_gb)} | 总写入: ${formatDataGb(activeDisk.host_writes_gb)}`,
      ``,
      `--- SMART 属性 ---`,
      ...activeDisk.attributes.map(
        (a) => `${a.id} | ${a.name} | ${a.display_value} | RAW=${a.raw_value}`
      ),
    ];
    try {
      await navigator.clipboard.writeText(lines.join("\n"));
      onNotify("已复制诊断报告", "success");
    } catch {
      onNotify("复制失败", "error");
    }
  };

  return (
    <div className="h-full flex flex-col overflow-hidden">
      {/* Header */}
      <div
        className="px-6 h-14 shrink-0 border-b flex items-center justify-between gap-3"
        style={{ borderColor: "var(--divider)" }}
      >
        <h1 className="text-[18px] font-semibold tracking-tight">磁盘健康</h1>

        <div className="flex items-center gap-2">
          {activeDisk && (
            <button
              onClick={handleCopyReport}
              className="win-btn px-3 h-8 text-xs flex items-center gap-1.5 cursor-pointer"
            >
              <Copy className="w-3.5 h-3.5" />
              <span>复制报告</span>
            </button>
          )}
          <button
            onClick={onRefresh}
            disabled={refreshing}
            className="win-btn px-3 h-8 text-xs flex items-center gap-1.5 cursor-pointer"
          >
            <RefreshCw className={`w-3.5 h-3.5 ${refreshing ? "animate-spin" : ""}`} />
            <span>刷新</span>
          </button>
        </div>
      </div>

      {/* Physical Disk Selector Strip */}
      {disks.length > 0 && (
        <div
          className="px-6 py-2.5 border-b flex items-center gap-2 overflow-x-auto"
          style={{ borderColor: "var(--divider)" }}
        >
          {disks.map((d) => {
            const active = activeDisk?.disk_index === d.disk_index;
            const st = statusMeta(d.health_status);
            return (
              <button
                key={d.disk_index}
                onClick={() => setSelectedIdx(d.disk_index)}
                className="win-card px-3.5 py-2 flex items-center gap-3 text-left cursor-pointer shrink-0"
                style={active ? { borderColor: "var(--accent)" } : undefined}
              >
                <span
                  className="w-2 h-2 rounded-full shrink-0"
                  style={{ background: st.color }}
                />
                <div>
                  <div className="text-xs font-medium flex items-center gap-2">
                    <span>
                      {d.drive_letters.length > 0 ? d.drive_letters.join(" ") : `Disk ${d.disk_index}`}
                    </span>
                    {d.temperature_c !== null && (
                      <span className="tabular-nums" style={{ color: "var(--accent-text)" }}>
                        {d.temperature_c} °C
                      </span>
                    )}
                  </div>
                  <div
                    className="text-[11px] truncate max-w-[180px]"
                    style={{ color: "var(--text-tertiary)" }}
                  >
                    {d.model}
                  </div>
                </div>
              </button>
            );
          })}
        </div>
      )}

      {/* Disk Details */}
      <div className="flex-1 overflow-y-auto p-6 space-y-5 max-w-6xl">
        {!activeDisk ? (
          <div
            className="h-64 flex flex-col items-center justify-center gap-2.5"
            style={{ color: "var(--text-tertiary)" }}
          >
            <HardDrive className="w-7 h-7 stroke-[1.4]" />
            <span className="text-xs">未检测到物理磁盘</span>
          </div>
        ) : (
          <>
            {/* Top Status Hero Grid */}
            <div className="grid grid-cols-1 md:grid-cols-3 gap-3">
              <div className="win-card p-4 flex items-center justify-between">
                <div>
                  <div className="text-xs" style={{ color: "var(--text-secondary)" }}>
                    健康状态
                  </div>
                  <div
                    className="text-2xl font-semibold mt-2 tabular-nums"
                    style={{ color: statusMeta(activeDisk.health_status).color }}
                  >
                    {statusMeta(activeDisk.health_status).label}
                    {activeDisk.health_percent !== null && ` ${activeDisk.health_percent}%`}
                  </div>
                </div>
                <HardDrive className="w-6 h-6 stroke-[1.5]" style={{ color: "var(--text-tertiary)" }} />
              </div>

              <div className="win-card p-4 flex items-center justify-between">
                <div>
                  <div className="text-xs" style={{ color: "var(--text-secondary)" }}>
                    温度
                  </div>
                  <div
                    className="text-2xl font-semibold mt-2 tabular-nums"
                    style={{
                      color:
                        activeDisk.temperature_c !== null && activeDisk.temperature_c >= 65
                          ? "var(--danger)"
                          : "var(--accent-text)",
                    }}
                  >
                    {activeDisk.temperature_c !== null ? `${activeDisk.temperature_c} °C` : "—"}
                  </div>
                  {activeDisk.temp_sensors_c.length > 0 && (
                    <div
                      className="text-[11px] tabular-nums mt-0.5"
                      style={{ color: "var(--text-tertiary)" }}
                    >
                      {activeDisk.temp_sensors_c.map((t, i) => `S${i + 1} ${t}°C`).join(" · ")}
                    </div>
                  )}
                </div>
                <Thermometer
                  className="w-6 h-6 stroke-[1.5]"
                  style={{ color: "var(--text-tertiary)" }}
                />
              </div>

              <div className="win-card p-4 flex items-center justify-between">
                <div>
                  <div className="text-xs" style={{ color: "var(--text-secondary)" }}>
                    通电时间 / 次数
                  </div>
                  <div className="text-xl font-semibold mt-2 tabular-nums">
                    {activeDisk.power_on_hours !== null
                      ? `${activeDisk.power_on_hours} 小时`
                      : "—"}
                  </div>
                  {activeDisk.power_cycles !== null && (
                    <div
                      className="text-[11px] tabular-nums mt-0.5"
                      style={{ color: "var(--text-tertiary)" }}
                    >
                      {activeDisk.power_cycles} 次
                      {activeDisk.avg_daily_write_gb !== null &&
                        ` · 日均写入 ${activeDisk.avg_daily_write_gb} GB`}
                    </div>
                  )}
                </div>
                <Clock className="w-6 h-6 stroke-[1.5]" style={{ color: "var(--text-tertiary)" }} />
              </div>
            </div>

            {/* Hardware Spec Grid */}
            <div className="win-card p-4 grid grid-cols-2 md:grid-cols-4 gap-y-3 gap-x-4 text-xs">
              <div>
                <div style={{ color: "var(--text-tertiary)" }}>型号</div>
                <div className="font-medium mt-0.5 truncate" title={activeDisk.model}>
                  {activeDisk.model}
                </div>
              </div>
              <div>
                <div style={{ color: "var(--text-tertiary)" }}>容量 / 接口</div>
                <div className="font-medium mt-0.5 tabular-nums">
                  {formatBytes(activeDisk.capacity_bytes)} · {activeDisk.interface_type}
                </div>
              </div>
              <div>
                <div style={{ color: "var(--text-tertiary)" }}>固件</div>
                <div className="font-mono mt-0.5">{activeDisk.firmware}</div>
              </div>
              <div>
                <div style={{ color: "var(--text-tertiary)" }}>序列号</div>
                <div className="font-mono mt-0.5 truncate" title={activeDisk.serial}>
                  {activeDisk.serial}
                </div>
              </div>
              <div>
                <div style={{ color: "var(--text-tertiary)" }}>总读取量</div>
                <div className="font-medium mt-0.5 tabular-nums">
                  {formatDataGb(activeDisk.host_reads_gb)}
                </div>
              </div>
              <div>
                <div style={{ color: "var(--text-tertiary)" }}>总写入量</div>
                <div className="font-medium mt-0.5 tabular-nums">
                  {formatDataGb(activeDisk.host_writes_gb)}
                </div>
              </div>
              <div>
                <div style={{ color: "var(--text-tertiary)" }}>可用备用空间</div>
                <div className="font-medium mt-0.5 tabular-nums">
                  {activeDisk.available_spare !== null ? `${activeDisk.available_spare}%` : "—"}
                </div>
              </div>
              <div>
                <div style={{ color: "var(--text-tertiary)" }}>异常断电 / 错误</div>
                <div className="font-medium mt-0.5 tabular-nums">
                  {activeDisk.unsafe_shutdowns !== null
                    ? `${activeDisk.unsafe_shutdowns} / ${activeDisk.media_errors ?? 0}`
                    : "—"}
                </div>
              </div>
            </div>

            {!activeDisk.smart_available && activeDisk.requires_admin_for_smart && (
              <div className="win-card p-4 flex items-center justify-between gap-4">
                <div className="flex items-center gap-2.5 text-xs">
                  <Shield className="w-4 h-4 shrink-0" style={{ color: "var(--warning)" }} />
                  <span>读取完整温度与 SMART 属性需要管理员权限</span>
                </div>
                <button
                  onClick={onRelaunchAdmin}
                  className="win-btn-accent px-3.5 h-8 text-xs shrink-0 cursor-pointer"
                >
                  管理员模式
                </button>
              </div>
            )}

            {/* SMART Attributes Table */}
            {activeDisk.attributes.length > 0 && (
              <div className="win-card overflow-hidden">
                <table className="w-full text-left border-collapse text-xs">
                  <thead
                    className="border-b"
                    style={{
                      background: "var(--table-head-bg)",
                      borderColor: "var(--divider)",
                      color: "var(--text-secondary)",
                    }}
                  >
                    <tr>
                      <th className="py-2.5 px-4 font-medium w-[8%]">ID</th>
                      <th className="py-2.5 px-3 font-medium w-[34%]">属性</th>
                      <th className="py-2.5 px-3 font-medium w-[28%]">数值</th>
                      <th className="py-2.5 px-3 font-medium text-right w-[10%]">当前</th>
                      <th className="py-2.5 px-4 font-medium text-right w-[20%]">原始值</th>
                    </tr>
                  </thead>
                  <tbody>
                    {activeDisk.attributes.map((attr) => {
                      const st = statusMeta(attr.status);
                      return (
                        <tr
                          key={attr.id}
                          className="border-b last:border-b-0"
                          style={{ borderColor: "var(--divider)" }}
                        >
                          <td className="py-2 px-4 font-mono" style={{ color: "var(--text-tertiary)" }}>
                            {attr.id}
                          </td>
                          <td className="py-2 px-3">
                            <span className="inline-flex items-center gap-2">
                              <span
                                className="w-1.5 h-1.5 rounded-full shrink-0"
                                style={{ background: st.color }}
                              />
                              <span>{attr.name}</span>
                            </span>
                          </td>
                          <td className="py-2 px-3 tabular-nums font-medium">{attr.display_value}</td>
                          <td
                            className="py-2 px-3 text-right tabular-nums"
                            style={{ color: "var(--text-secondary)" }}
                          >
                            {attr.current !== null ? attr.current : "—"}
                          </td>
                          <td
                            className="py-2 px-4 text-right font-mono text-[11px]"
                            style={{ color: "var(--text-tertiary)" }}
                          >
                            {attr.raw_value}
                          </td>
                        </tr>
                      );
                    })}
                  </tbody>
                </table>
              </div>
            )}
          </>
        )}
      </div>
    </div>
  );
}
