import { invoke } from "@tauri-apps/api/core";
import {
  Check,
  CheckCircle2,
  ChevronDown,
  ChevronRight,
  FolderOpen,
  Loader2,
  ScanSearch,
  Shield,
  Trash2,
} from "lucide-react";
import { useMemo, useState } from "react";
import {
  CleanExecutionReport,
  CleanupRule,
  RuleScanResult,
  formatBytes,
} from "../types";

interface CleanerViewProps {
  rules: CleanupRule[];
  scanMap: Record<string, RuleScanResult>;
  scanning: boolean;
  onScanAll: () => void;
  onCleanedRules: (cleanedIds: string[]) => void;
  onNotify: (msg: string, tone?: "info" | "success" | "error") => void;
}

const LEVEL_BADGE: Record<number, { label: string; className: string }> = {
  3: { label: "安全", className: "win-pill-safe" },
  2: { label: "推荐", className: "win-pill-rec" },
  1: { label: "进阶", className: "win-pill-adv" },
};

export function CleanerView({
  rules,
  scanMap,
  scanning,
  onScanAll,
  onCleanedRules,
  onNotify,
}: CleanerViewProps) {
  const [selectedIds, setSelectedIds] = useState<Set<string>>(
    () => new Set(rules.filter((r) => r.level >= 2).map((r) => r.id))
  );
  const [activeGroup, setActiveGroup] = useState<string>("全部");
  const [expandedRule, setExpandedRule] = useState<string | null>(null);
  const [cleaning, setCleaning] = useState(false);
  const [lastReport, setLastReport] = useState<CleanExecutionReport | null>(null);

  const groups = useMemo(() => {
    const map = new Map<string, number>();
    for (const r of rules) {
      map.set(r.group, (map.get(r.group) ?? 0) + 1);
    }
    return [["全部", rules.length] as const, ...Array.from(map.entries())];
  }, [rules]);

  const filteredRules = useMemo(() => {
    if (activeGroup === "全部") return rules;
    return rules.filter((r) => r.group === activeGroup);
  }, [rules, activeGroup]);

  const selectedBytes = useMemo(() => {
    let sum = 0;
    for (const id of selectedIds) {
      sum += scanMap[id]?.reclaimable_bytes ?? 0;
    }
    return sum;
  }, [selectedIds, scanMap]);

  const toggleRule = (id: string) => {
    setSelectedIds((prev) => {
      const next = new Set(prev);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
  };

  const selectRecommended = () => {
    setSelectedIds(new Set(rules.filter((r) => r.level >= 2).map((r) => r.id)));
  };

  const selectNone = () => setSelectedIds(new Set());

  const handleManualScan = () => {
    setLastReport(null);
    onScanAll();
  };

  const handleExecuteClean = async () => {
    const targetIds = Array.from(selectedIds);
    if (targetIds.length === 0) return;
    setCleaning(true);
    try {
      const report = await invoke<CleanExecutionReport>("execute_cleanup", {
        selectedIds: targetIds,
      });
      setLastReport(report);

      // Keep rules visible, simply uncheck the cleaned ones and zero their scanned bytes — never auto-rescan
      setSelectedIds((prev) => {
        const next = new Set(prev);
        for (const id of targetIds) next.delete(id);
        return next;
      });
      if (expandedRule && targetIds.includes(expandedRule)) {
        setExpandedRule(null);
      }

      onCleanedRules(targetIds);
      onNotify(`已释放 ${formatBytes(report.total_freed_bytes)}`, "success");
    } catch (e) {
      onNotify(String(e), "error");
    } finally {
      setCleaning(false);
    }
  };

  return (
    <div className="h-full flex flex-col overflow-hidden">
      {/* Header */}
      <div
        className="px-6 h-14 shrink-0 flex items-center justify-between gap-3 border-b"
        style={{ borderColor: "var(--divider)" }}
      >
        <h1 className="text-[18px] font-semibold tracking-tight">空间清理</h1>

        <button
          onClick={handleManualScan}
          disabled={scanning}
          className="win-btn-accent px-4 h-8 text-xs flex items-center gap-1.5 cursor-pointer"
        >
          {scanning ? (
            <Loader2 className="w-3.5 h-3.5 animate-spin" />
          ) : (
            <ScanSearch className="w-3.5 h-3.5" />
          )}
          <span>{scanning ? "扫描中" : "扫描"}</span>
        </button>
      </div>

      {/* Split Layout */}
      <div className="flex-1 flex overflow-hidden">
        {/* Category List */}
        <aside
          className="w-44 shrink-0 p-2.5 overflow-y-auto flex flex-col justify-between border-r"
          style={{ borderColor: "var(--divider)" }}
        >
          <div className="space-y-0.5">
            {groups.map(([grp, count]) => (
              <button
                key={grp}
                data-active={activeGroup === grp}
                onClick={() => setActiveGroup(grp)}
                className="win-nav-item w-full h-8 px-3 flex items-center justify-between text-xs cursor-pointer"
              >
                <span className="truncate">{grp}</span>
                <span
                  className="text-[11px] tabular-nums"
                  style={{ color: "var(--text-tertiary)" }}
                >
                  {count}
                </span>
              </button>
            ))}
          </div>

          <div
            className="pt-2.5 mt-2.5 border-t flex items-center justify-between px-2 text-[11px]"
            style={{ borderColor: "var(--divider)", color: "var(--text-secondary)" }}
          >
            <button onClick={selectRecommended} className="hover:underline cursor-pointer">
              推荐项
            </button>
            <button onClick={selectNone} className="hover:underline cursor-pointer">
              全不选
            </button>
          </div>
        </aside>

        {/* Rules List */}
        <div className="flex-1 flex flex-col overflow-hidden">
          <div className="flex-1 overflow-y-auto p-4 space-y-1.5">
            {lastReport && (
              <div
                className="win-card px-4 py-2.5 flex items-center justify-between text-xs mb-2"
                style={{ color: "var(--success)" }}
              >
                <span className="inline-flex items-center gap-2 font-medium">
                  <CheckCircle2 className="w-4 h-4" />
                  已释放 {formatBytes(lastReport.total_freed_bytes)} · {lastReport.total_deleted_files} 项
                </span>
                <button
                  onClick={() => setLastReport(null)}
                  style={{ color: "var(--text-tertiary)" }}
                  className="hover:underline cursor-pointer"
                >
                  关闭
                </button>
              </div>
            )}

            {filteredRules.map((rule) => {
              const checked = selectedIds.has(rule.id);
              const scan = scanMap[rule.id];
              const expanded = expandedRule === rule.id;
              const lvl = LEVEL_BADGE[rule.level] ?? LEVEL_BADGE[2];

              return (
                <div key={rule.id} className="win-card overflow-hidden">
                  <div
                    className="px-4 py-2.5 flex items-center gap-3"
                    title={rule.warning || rule.description}
                  >
                    <button
                      onClick={() => toggleRule(rule.id)}
                      className="w-[18px] h-[18px] rounded-[6px] flex items-center justify-center shrink-0 transition cursor-pointer"
                      style={{
                        background: checked ? "var(--accent)" : "transparent",
                        border: checked
                          ? "1px solid var(--accent)"
                          : "1px solid var(--input-border-bottom)",
                        color: "var(--accent-on)",
                      }}
                    >
                      {checked && <Check className="w-3 h-3 stroke-[3]" />}
                    </button>

                    <div
                      onClick={() => toggleRule(rule.id)}
                      className="flex-1 min-w-0 cursor-pointer"
                    >
                      <div className="flex items-center gap-2">
                        <span className="text-[13px] font-medium truncate">{rule.name}</span>
                        <span
                          className={`${lvl.className} px-1.5 py-[1px] rounded text-[11px] font-medium leading-4 shrink-0`}
                        >
                          {lvl.label}
                        </span>
                        {rule.requires_admin && (
                          <Shield
                            className="w-3.5 h-3.5 shrink-0"
                            style={{ color: "var(--warning)" }}
                          />
                        )}
                      </div>
                      <div
                        className="text-[11.5px] truncate mt-0.5"
                        style={{ color: "var(--text-tertiary)" }}
                      >
                        {rule.description}
                      </div>
                    </div>

                    <div className="shrink-0 flex items-center gap-2">
                      <span
                        className="text-xs font-medium tabular-nums"
                        style={{
                          color:
                            scan?.status === "cleaned"
                              ? "var(--success)"
                              : (scan?.reclaimable_bytes ?? 0) > 0
                              ? "var(--text-primary)"
                              : "var(--text-tertiary)",
                        }}
                      >
                        {scan
                          ? scan.status === "cleaned"
                            ? "已清理"
                            : scan.status === "estimated"
                            ? "系统项"
                            : formatBytes(scan.reclaimable_bytes)
                          : "—"}
                      </span>

                      {scan && scan.samples.length > 0 ? (
                        <button
                          onClick={() => setExpandedRule(expanded ? null : rule.id)}
                          className="p-1 rounded hover:bg-black/10 dark:hover:bg-white/10 cursor-pointer"
                          style={{ color: "var(--text-secondary)" }}
                        >
                          {expanded ? (
                            <ChevronDown className="w-3.5 h-3.5" />
                          ) : (
                            <ChevronRight className="w-3.5 h-3.5" />
                          )}
                        </button>
                      ) : (
                        <span className="w-5" />
                      )}
                    </div>
                  </div>

                  {expanded && scan && scan.samples.length > 0 && (
                    <div
                      className="px-11 py-2 border-t space-y-1 max-h-44 overflow-y-auto"
                      style={{ borderColor: "var(--divider)" }}
                    >
                      {scan.samples.map((s) => (
                        <div
                          key={s.path}
                          className="flex items-center justify-between gap-3 text-[11px] py-1 px-2 rounded hover:bg-black/5 dark:hover:bg-white/5 group"
                        >
                          <span
                            className="truncate font-mono"
                            style={{ color: "var(--text-secondary)" }}
                          >
                            {s.path}
                          </span>
                          <div className="flex items-center gap-2 shrink-0">
                            <span className="tabular-nums">{formatBytes(s.size_bytes)}</span>
                            <button
                              onClick={() => invoke("open_in_explorer", { path: s.path })}
                              className="opacity-0 group-hover:opacity-100 cursor-pointer"
                              style={{ color: "var(--accent-text)" }}
                            >
                              <FolderOpen className="w-3.5 h-3.5" />
                            </button>
                          </div>
                        </div>
                      ))}
                    </div>
                  )}
                </div>
              );
            })}
          </div>

          {/* Bottom Bar */}
          <div
            className="px-5 h-12 shrink-0 border-t flex items-center justify-between"
            style={{ borderColor: "var(--divider)" }}
          >
            <div className="flex items-center gap-4 text-xs tabular-nums">
              <span style={{ color: "var(--text-secondary)" }}>{selectedIds.size} 项</span>
              <span className="font-semibold">{formatBytes(selectedBytes)}</span>
            </div>

            <button
              onClick={handleExecuteClean}
              disabled={cleaning || selectedIds.size === 0}
              className="win-btn-accent px-4 h-8 text-xs flex items-center gap-1.5 cursor-pointer"
            >
              {cleaning ? (
                <Loader2 className="w-3.5 h-3.5 animate-spin" />
              ) : (
                <Trash2 className="w-3.5 h-3.5" />
              )}
              <span>{cleaning ? "清理中" : "清理"}</span>
            </button>
          </div>
        </div>
      </div>
    </div>
  );
}
