import { invoke } from "@tauri-apps/api/core";
import {
  AlertTriangle,
  ArrowDown,
  ArrowUp,
  Check,
  CheckCircle2,
  Database,
  File,
  Folder,
  FolderOpen,
  KeyRound,
  Loader2,
  Package,
  RefreshCw,
  Search,
  Trash2,
  X,
} from "lucide-react";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  InstalledApp,
  LeftoverCleanReport,
  LeftoverCleanTarget,
  LeftoverScanResult,
  UninstallExecResult,
  formatBytes,
} from "../types";

interface UninstallerViewProps {
  apps: InstalledApp[];
  loading: boolean;
  onRefresh: () => Promise<void>;
  onNotify: (msg: string, tone?: "info" | "success" | "error") => void;
}

type CategoryTab = "app" | "recent" | "store" | "system" | "hidden";
type SortCol = "name" | "publisher" | "size" | "date";

interface ContextMenuState {
  x: number;
  y: number;
  app: InstalledApp;
}

const CATEGORY_TABS: { id: CategoryTab; label: string }[] = [
  { id: "app", label: "应用程序" },
  { id: "recent", label: "最近安装" },
  { id: "store", label: "商店应用" },
  { id: "system", label: "系统组件" },
  { id: "hidden", label: "隐藏组件" },
];

export function UninstallerView({
  apps,
  loading,
  onRefresh,
  onNotify,
}: UninstallerViewProps) {
  const [catTab, setCatTab] = useState<CategoryTab>("app");
  const [storeApps, setStoreApps] = useState<InstalledApp[]>([]);
  const [storeLoaded, setStoreLoaded] = useState(false);
  const [loadingStore, setLoadingStore] = useState(false);

  const [query, setQuery] = useState("");
  const [sortBy, setSortBy] = useState<SortCol>("name");
  const [sortDesc, setSortDesc] = useState(false);
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [ctxMenu, setCtxMenu] = useState<ContextMenuState | null>(null);
  const [iconMap, setIconMap] = useState<Record<string, string>>({});
  const requestedIconsRef = useRef<Set<string>>(new Set());

  // Non-blocking uninstall watcher + post-uninstall confirmation modal + Leftover Wizard modal state
  const [pendingScanApp, setPendingScanApp] = useState<InstalledApp | null>(null);
  const [promptScanApp, setPromptScanApp] = useState<InstalledApp | null>(null);
  const [busyApp, setBusyApp] = useState<InstalledApp | null>(null);
  const [busyStage, setBusyStage] = useState<"scanning" | "cleaning" | null>(null);
  const [wizardScan, setWizardScan] = useState<LeftoverScanResult | null>(null);
  const [checkedIds, setCheckedIds] = useState<Set<string>>(new Set());
  const [wizardReport, setWizardReport] = useState<LeftoverCleanReport | null>(null);

  const loadStoreApps = useCallback(
    async (force = false) => {
      if (storeLoaded && !force) return;
      setLoadingStore(true);
      try {
        const list = await invoke<InstalledApp[]>("list_store_apps");
        setStoreApps(list);
        setStoreLoaded(true);
      } catch (e) {
        onNotify(String(e), "error");
      } finally {
        setLoadingStore(false);
      }
    },
    [storeLoaded, onNotify]
  );

  useEffect(() => {
    if (catTab === "store" && !storeLoaded) {
      loadStoreApps(false);
    }
  }, [catTab, storeLoaded, loadStoreApps]);

  useEffect(() => {
    const close = () => setCtxMenu(null);
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") setCtxMenu(null);
    };
    window.addEventListener("click", close);
    window.addEventListener("scroll", close, true);
    window.addEventListener("keydown", onKey);
    return () => {
      window.removeEventListener("click", close);
      window.removeEventListener("scroll", close, true);
      window.removeEventListener("keydown", onKey);
    };
  }, []);

  const counts = useMemo(() => {
    let appCnt = 0;
    let recentCnt = 0;
    let sysCnt = 0;
    let hidCnt = 0;
    for (const a of apps) {
      if (a.category === "app") appCnt++;
      else if (a.category === "system") sysCnt++;
      else if (a.category === "hidden") hidCnt++;
      if (a.is_recent && a.category === "app") recentCnt++;
    }
    return {
      app: appCnt,
      recent: recentCnt,
      store: storeApps.length,
      system: sysCnt,
      hidden: hidCnt,
    };
  }, [apps, storeApps]);

  const visibleApps = useMemo(() => {
    const source =
      catTab === "store"
        ? storeApps
        : catTab === "recent"
        ? apps.filter((a) => a.is_recent && a.category === "app")
        : apps.filter((a) => a.category === catTab);

    const q = query.trim().toLowerCase();
    const filtered = q
      ? source.filter(
          (a) =>
            a.name.toLowerCase().includes(q) ||
            a.publisher.toLowerCase().includes(q) ||
            a.version.toLowerCase().includes(q)
        )
      : source.slice();

    filtered.sort((a, b) => {
      let ord = 0;
      if (sortBy === "size") ord = a.size_bytes - b.size_bytes;
      else if (sortBy === "date") ord = a.install_timestamp - b.install_timestamp;
      else if (sortBy === "publisher")
        ord = a.publisher.toLowerCase().localeCompare(b.publisher.toLowerCase());
      else ord = a.name.toLowerCase().localeCompare(b.name.toLowerCase());
      return sortDesc ? -ord : ord;
    });
    return filtered;
  }, [apps, storeApps, catTab, query, sortBy, sortDesc]);

  const selectedApp = useMemo(
    () => visibleApps.find((a) => a.id === selectedId) ?? null,
    [visibleApps, selectedId]
  );

  // Lazily extract native Win32/Store icons for currently visible apps in parallel batches
  useEffect(() => {
    const missing = visibleApps.filter((a) => !requestedIconsRef.current.has(a.id));
    if (missing.length === 0) return;
    for (const a of missing) requestedIconsRef.current.add(a.id);

    let active = true;
    (async () => {
      const batchSize = 40;
      for (let i = 0; i < missing.length; i += batchSize) {
        if (!active) break;
        const chunk = missing.slice(i, i + batchSize).map((a) => ({
          id: a.id,
          name: a.name,
          icon_source: a.icon_source,
          install_location: a.install_location,
          uninstall_string: a.uninstall_string,
          is_store_app: a.is_store_app,
        }));
        try {
          const map = await invoke<Record<string, string>>("get_app_icons", {
            requests: chunk,
          });
          if (active && Object.keys(map).length > 0) {
            setIconMap((prev) => ({ ...prev, ...map }));
          }
        } catch {
          // ignore
        }
      }
    })();

    return () => {
      active = false;
    };
  }, [visibleApps]);

  // Lightweight registry-key check ONLY while an uninstaller was just launched:
  // the moment the app removes its Uninstall registry entry, refresh the list immediately
  // and pop up the "扫描残留 / 取消" confirmation modal (never hangs on stray child processes).
  useEffect(() => {
    if (!pendingScanApp || pendingScanApp.is_store_app || !pendingScanApp.registry_key) {
      return;
    }
    const target = pendingScanApp;
    let disposed = false;
    let checking = false;
    const startedAt = Date.now();

    const checkDone = async () => {
      if (disposed || checking) return;
      if (Date.now() - startedAt > 10 * 60 * 1000) {
        setPendingScanApp(null);
        return;
      }
      checking = true;
      try {
        const stillPresent = await invoke<boolean>("is_uninstall_entry_present", {
          registryKey: target.registry_key,
        });
        if (!disposed && !stillPresent) {
          disposed = true;
          setPendingScanApp(null);
          // Brief settle delay so final folder cleanup flushes before refreshing & prompting
          await new Promise((r) => setTimeout(r, 450));
          await onRefresh();
          setSelectedId((cur) => (cur === target.id ? null : cur));
          setPromptScanApp(target);
        }
      } catch {
        // ignore
      } finally {
        checking = false;
      }
    };

    const timer = setInterval(checkDone, 900);
    window.addEventListener("focus", checkDone);
    return () => {
      disposed = true;
      clearInterval(timer);
      window.removeEventListener("focus", checkDone);
    };
  }, [pendingScanApp, onRefresh]);

  const handleSort = (col: SortCol) => {
    if (sortBy === col) setSortDesc((d) => !d);
    else {
      setSortBy(col);
      setSortDesc(col === "size" || col === "date");
    }
  };

  const handleRefreshAll = async () => {
    if (catTab === "store") {
      await loadStoreApps(true);
    } else {
      await onRefresh();
    }
  };

  const openLeftoverScan = async (app: InstalledApp) => {
    setBusyApp(app);
    setBusyStage("scanning");
    setWizardScan(null);
    setWizardReport(null);
    try {
      const scan = await invoke<LeftoverScanResult>("scan_app_leftovers", { app });
      setWizardScan(scan);
      const initial = new Set<string>();
      for (const it of scan.fs_items) if (it.selected) initial.add(it.id);
      for (const it of scan.reg_items) if (it.selected) initial.add(it.id);
      setCheckedIds(initial);
    } catch (e) {
      onNotify(String(e), "error");
      setBusyApp(null);
    } finally {
      setBusyStage(null);
    }
  };

  const handleUninstall = async (app: InstalledApp, quiet = false) => {
    setCtxMenu(null);
    try {
      const res = await invoke<UninstallExecResult>("run_app_uninstall", {
        app,
        quiet,
      });
      if (res.cancelled) {
        onNotify(res.message, "info");
        return;
      }
      if (app.is_store_app) {
        onNotify(res.message, "success");
        await loadStoreApps(true);
        return;
      }
      // Non-blocking: monitor target registry entry removal, then auto-refresh & prompt "扫描残留 / 取消"
      setPendingScanApp(app);
      onNotify(`已启动「${app.name}」卸载程序`, "info");
    } catch (e) {
      onNotify(String(e), "error");
      await onRefresh();
    }
  };

  const handleScanPendingLeftovers = async () => {
    if (!pendingScanApp) return;
    const target = pendingScanApp;
    setPendingScanApp(null);
    await onRefresh();
    await openLeftoverScan(target);
  };

  const handleConfirmScanLeftovers = async () => {
    if (!promptScanApp) return;
    const target = promptScanApp;
    setPromptScanApp(null);
    await openLeftoverScan(target);
  };

  const handleForceRemove = async (app: InstalledApp) => {
    setCtxMenu(null);
    await openLeftoverScan(app);
  };

  const handleKillProcesses = async () => {
    if (!wizardScan || !busyApp) return;
    const pids = wizardScan.running_processes.map((p) => p.pid);
    try {
      const killed = await invoke<number>("terminate_app_processes", { pids });
      onNotify(`已终止 ${killed} 个占用进程`, "success");
      await openLeftoverScan(busyApp);
    } catch (e) {
      onNotify(String(e), "error");
    }
  };

  const handleCleanLeftovers = async () => {
    if (!wizardScan) return;
    const targets: LeftoverCleanTarget[] = [];
    for (const it of wizardScan.fs_items) {
      if (checkedIds.has(it.id)) targets.push({ kind: it.kind, path: it.path });
    }
    for (const it of wizardScan.reg_items) {
      if (checkedIds.has(it.id)) targets.push({ kind: it.kind, path: it.path });
    }
    if (targets.length === 0) return;

    setBusyStage("cleaning");
    try {
      const report = await invoke<LeftoverCleanReport>("clean_app_leftovers", {
        targets,
      });
      setWizardReport(report);
      const parts: string[] = [];
      if (report.deleted_fs > 0) parts.push(`${report.deleted_fs} 项文件`);
      if (report.deleted_reg > 0) parts.push(`${report.deleted_reg} 项注册表`);
      if (report.scheduled_reboot_fs > 0)
        parts.push(`${report.scheduled_reboot_fs} 项重启后删除`);
      onNotify(
        `残留清理完成${parts.length ? `：${parts.join(" · ")}` : ""}`,
        "success"
      );
      await onRefresh();
    } catch (e) {
      onNotify(String(e), "error");
    } finally {
      setBusyStage(null);
    }
  };

  const handleRemoveEntryOnly = async (app: InstalledApp) => {
    setCtxMenu(null);
    if (!app.registry_key) return;
    try {
      await invoke("remove_uninstall_entry", { registryKey: app.registry_key });
      onNotify("已移除注册表卸载条目", "success");
      if (selectedId === app.id) setSelectedId(null);
      await onRefresh();
    } catch (e) {
      onNotify(String(e), "error");
    }
  };

  const handleJumpReg = async (app: InstalledApp) => {
    setCtxMenu(null);
    try {
      await invoke("jump_to_registry_key", { registryKey: app.registry_key });
    } catch (e) {
      onNotify(String(e), "error");
    }
  };

  const handleOpenFolder = async (app: InstalledApp) => {
    setCtxMenu(null);
    if (!app.install_location) return;
    try {
      await invoke("open_in_explorer", { path: app.install_location });
    } catch (e) {
      onNotify(String(e), "error");
    }
  };

  const toggleLeftover = (id: string) => {
    setCheckedIds((prev) => {
      const next = new Set(prev);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
  };

  const closeWizard = () => {
    if (busyStage === "cleaning") return;
    setBusyApp(null);
    setWizardScan(null);
    setWizardReport(null);
  };

  const handleRowContextMenu = (e: React.MouseEvent, app: InstalledApp) => {
    e.preventDefault();
    e.stopPropagation();
    setSelectedId(app.id);
    const menuW = 180;
    const menuH = 220;
    const x = Math.min(e.clientX, window.innerWidth - menuW - 8);
    const y = Math.min(e.clientY, window.innerHeight - menuH - 8);
    setCtxMenu({ x, y, app });
  };

  const isBusyLoading = catTab === "store" ? loadingStore : loading;

  return (
    <div className="h-full flex flex-col overflow-hidden">
      {/* Header */}
      <div
        className="px-6 h-14 shrink-0 border-b flex items-center justify-between gap-3"
        style={{ borderColor: "var(--divider)" }}
      >
        <div className="flex items-baseline gap-3">
          <h1 className="text-[18px] font-semibold tracking-tight">应用卸载</h1>
          <span
            className="text-xs tabular-nums"
            style={{ color: "var(--text-tertiary)" }}
          >
            {visibleApps.length} 项
          </span>
        </div>

        <div className="flex items-center gap-2">
          <div className="relative w-56">
            <Search
              className="w-3.5 h-3.5 absolute left-2.5 top-1/2 -translate-y-1/2 pointer-events-none"
              style={{ color: "var(--text-tertiary)" }}
            />
            <input
              value={query}
              onChange={(e) => setQuery(e.target.value)}
              placeholder="搜索应用…"
              className="win-input w-full pl-8 pr-7 h-8 text-xs"
            />
            {query && (
              <button
                onClick={() => setQuery("")}
                className="absolute right-1.5 top-1/2 -translate-y-1/2 p-0.5 rounded hover:bg-black/10 dark:hover:bg-white/10 cursor-pointer"
                style={{ color: "var(--text-tertiary)" }}
              >
                <X className="w-3.5 h-3.5" />
              </button>
            )}
          </div>

          <button
            onClick={handleRefreshAll}
            disabled={isBusyLoading}
            className="win-btn px-3 h-8 text-xs flex items-center gap-1.5 cursor-pointer"
          >
            <RefreshCw className={`w-3.5 h-3.5 ${isBusyLoading ? "animate-spin" : ""}`} />
            <span>刷新</span>
          </button>
        </div>
      </div>

      {/* Fluent Pivot Category Tabs */}
      <div
        className="px-6 border-b flex items-center gap-5 overflow-x-auto shrink-0"
        style={{ borderColor: "var(--divider)" }}
      >
        {CATEGORY_TABS.map((t) => {
          const active = catTab === t.id;
          const cnt = counts[t.id];
          return (
            <button
              key={t.id}
              onClick={() => {
                setCatTab(t.id);
                setSelectedId(null);
              }}
              className="relative py-2.5 text-xs whitespace-nowrap transition cursor-pointer flex items-center gap-1.5"
              style={{
                color: active ? "var(--text-primary)" : "var(--text-secondary)",
                fontWeight: active ? 600 : 400,
              }}
            >
              <span>{t.label}</span>
              {(t.id !== "store" || storeLoaded) && (
                <span
                  className="text-[11px] tabular-nums"
                  style={{ color: "var(--text-tertiary)" }}
                >
                  {cnt}
                </span>
              )}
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

      {/* Non-blocking Post-Uninstall Leftover Scan Bar */}
      {pendingScanApp && (
        <div
          className="px-6 py-2.5 border-b flex items-center justify-between gap-3 shrink-0"
          style={{
            borderColor: "var(--divider)",
            background: "var(--subtle-active)",
          }}
        >
          <div className="min-w-0 flex items-center gap-2.5 text-xs">
            {iconMap[pendingScanApp.id] && (
              <img
                src={iconMap[pendingScanApp.id]}
                alt=""
                className="w-4 h-4 shrink-0 object-contain"
                draggable={false}
              />
            )}
            <span className="truncate">
              已启动 <span className="font-medium">{pendingScanApp.name}</span> 卸载程序，卸载完成后可扫描残留
            </span>
          </div>
          <div className="flex items-center gap-2 shrink-0">
            <button
              onClick={handleScanPendingLeftovers}
              className="win-btn-accent px-3 h-7 text-xs cursor-pointer"
            >
              扫描残留
            </button>
            <button
              onClick={() => {
                setPendingScanApp(null);
                onRefresh();
              }}
              className="win-btn px-2.5 h-7 text-xs cursor-pointer"
            >
              关闭
            </button>
          </div>
        </div>
      )}

      {/* Applications DataGrid */}
      <div className="flex-1 overflow-auto">
        {isBusyLoading && visibleApps.length === 0 ? (
          <div
            className="h-full flex flex-col items-center justify-center gap-2.5"
            style={{ color: "var(--text-secondary)" }}
          >
            <Loader2 className="w-5 h-5 animate-spin" style={{ color: "var(--accent)" }} />
            <span className="text-xs">正在读取已安装应用…</span>
          </div>
        ) : visibleApps.length === 0 ? (
          <div
            className="h-full flex flex-col items-center justify-center gap-2.5"
            style={{ color: "var(--text-tertiary)" }}
          >
            <Package className="w-7 h-7 stroke-[1.4]" />
            <span className="text-xs">暂无匹配应用</span>
          </div>
        ) : (
          <table className="w-full text-left border-collapse text-xs">
            <thead
              className="sticky top-0 z-10 border-b select-none backdrop-blur-md"
              style={{
                background: "var(--table-head-bg)",
                borderColor: "var(--divider)",
                color: "var(--text-secondary)",
              }}
            >
              <tr>
                <th
                  onClick={() => handleSort("name")}
                  className="py-2 px-5 font-medium cursor-pointer w-[38%]"
                >
                  <span className="inline-flex items-center gap-1">
                    程序名称
                    {sortBy === "name" &&
                      (sortDesc ? (
                        <ArrowDown className="w-3 h-3" />
                      ) : (
                        <ArrowUp className="w-3 h-3" />
                      ))}
                  </span>
                </th>
                <th
                  onClick={() => handleSort("publisher")}
                  className="py-2 px-3 font-medium cursor-pointer w-[24%]"
                >
                  <span className="inline-flex items-center gap-1">
                    发行商
                    {sortBy === "publisher" &&
                      (sortDesc ? (
                        <ArrowDown className="w-3 h-3" />
                      ) : (
                        <ArrowUp className="w-3 h-3" />
                      ))}
                  </span>
                </th>
                <th className="py-2 px-3 font-medium w-[14%]">版本</th>
                <th
                  onClick={() => handleSort("size")}
                  className="py-2 px-3 font-medium cursor-pointer text-right w-[11%]"
                >
                  <span className="inline-flex items-center gap-1 justify-end">
                    大小
                    {sortBy === "size" &&
                      (sortDesc ? (
                        <ArrowDown className="w-3 h-3" />
                      ) : (
                        <ArrowUp className="w-3 h-3" />
                      ))}
                  </span>
                </th>
                <th
                  onClick={() => handleSort("date")}
                  className="py-2 px-5 font-medium cursor-pointer text-right w-[13%]"
                >
                  <span className="inline-flex items-center gap-1 justify-end">
                    安装日期
                    {sortBy === "date" &&
                      (sortDesc ? (
                        <ArrowDown className="w-3 h-3" />
                      ) : (
                        <ArrowUp className="w-3 h-3" />
                      ))}
                  </span>
                </th>
              </tr>
            </thead>
            <tbody>
              {visibleApps.map((app) => {
                const isSel = selectedId === app.id;
                return (
                  <tr
                    key={app.id}
                    onClick={() => setSelectedId(app.id)}
                    onContextMenu={(e) => handleRowContextMenu(e, app)}
                    className="border-b transition select-none cursor-default hover:bg-black/[0.03] dark:hover:bg-white/[0.03]"
                    style={{
                      borderColor: "var(--divider)",
                      background: isSel ? "var(--subtle-active)" : undefined,
                    }}
                  >
                    <td className="py-2 px-5">
                      <div className="flex items-center gap-2.5 min-w-0">
                        {iconMap[app.id] ? (
                          <img
                            src={iconMap[app.id]}
                            alt=""
                            className="w-4 h-4 shrink-0 object-contain rounded-[2px]"
                            draggable={false}
                          />
                        ) : (
                          <Package
                            className="w-4 h-4 shrink-0"
                            style={{
                              color: app.is_store_app
                                ? "var(--accent-text)"
                                : "var(--text-tertiary)",
                            }}
                          />
                        )}
                        <span className="truncate font-medium">{app.name}</span>
                        {app.is_32bit && (
                          <span
                            className="text-[10px] px-1 py-0.2 rounded shrink-0"
                            style={{
                              background: "var(--track-bg)",
                              color: "var(--text-tertiary)",
                            }}
                          >
                            32位
                          </span>
                        )}
                      </div>
                    </td>
                    <td
                      className="py-2.5 px-3 truncate max-w-0"
                      style={{ color: "var(--text-secondary)" }}
                    >
                      {app.publisher || "—"}
                    </td>
                    <td
                      className="py-2.5 px-3 font-mono text-[11px] truncate max-w-0"
                      style={{ color: "var(--text-tertiary)" }}
                    >
                      {app.version || "—"}
                    </td>
                    <td
                      className="py-2.5 px-3 text-right tabular-nums"
                      style={{ color: "var(--text-secondary)" }}
                    >
                      {app.size_bytes > 0 ? formatBytes(app.size_bytes) : "—"}
                    </td>
                    <td
                      className="py-2.5 px-5 text-right tabular-nums text-[11px]"
                      style={{ color: "var(--text-tertiary)" }}
                    >
                      {app.install_date || "—"}
                    </td>
                  </tr>
                );
              })}
            </tbody>
          </table>
        )}
      </div>

      {/* Bottom Action Bar */}
      {selectedApp && (
        <div
          className="px-5 h-12 shrink-0 border-t flex items-center justify-between gap-4"
          style={{ borderColor: "var(--divider)" }}
        >
          <div className="min-w-0 flex items-center gap-3 text-xs">
            <span className="font-medium truncate max-w-[240px]">{selectedApp.name}</span>
            {selectedApp.install_location && (
              <span
                className="font-mono text-[11px] truncate"
                style={{ color: "var(--text-tertiary)" }}
              >
                {selectedApp.install_location}
              </span>
            )}
          </div>

          <div className="flex items-center gap-1.5 shrink-0">
            {selectedApp.install_location && (
              <button
                onClick={() => handleOpenFolder(selectedApp)}
                className="win-btn px-2.5 h-8 text-xs flex items-center gap-1.5 cursor-pointer"
                title="定位安装目录"
              >
                <FolderOpen className="w-3.5 h-3.5" />
                <span>目录</span>
              </button>
            )}
            {selectedApp.registry_key && (
              <button
                onClick={() => handleJumpReg(selectedApp)}
                className="win-btn px-2.5 h-8 text-xs flex items-center gap-1.5 cursor-pointer"
                title="打开注册表位置"
              >
                <KeyRound className="w-3.5 h-3.5" />
                <span>注册表</span>
              </button>
            )}
            {!selectedApp.is_store_app && (
              <button
                onClick={() => handleForceRemove(selectedApp)}
                className="win-btn px-3 h-8 text-xs flex items-center gap-1.5 cursor-pointer"
                style={{ color: "var(--danger)" }}
              >
                <Trash2 className="w-3.5 h-3.5" />
                <span>强制删除</span>
              </button>
            )}
            {selectedApp.can_uninstall && (
              <button
                onClick={() => handleUninstall(selectedApp, false)}
                className="win-btn-accent px-4 h-8 text-xs flex items-center gap-1.5 cursor-pointer"
              >
                <span>卸载</span>
              </button>
            )}
          </div>
        </div>
      )}

      {/* Native Win11 Fluent Context Menu */}
      {ctxMenu && (
        <div
          onClick={(e) => e.stopPropagation()}
          onContextMenu={(e) => e.preventDefault()}
          className="fixed z-50 w-48 py-1.5 rounded-lg shadow-xl border select-none"
          style={{
            left: ctxMenu.x,
            top: ctxMenu.y,
            background: "var(--modal-bg)",
            borderColor: "var(--card-border)",
          }}
        >
          {ctxMenu.app.can_uninstall && (
            <button
              onClick={() => handleUninstall(ctxMenu.app, false)}
              className="w-full px-3 h-8 flex items-center gap-2.5 text-xs hover:bg-black/[0.06] dark:hover:bg-white/[0.07] transition cursor-pointer"
            >
              <Trash2 className="w-3.5 h-3.5" style={{ color: "var(--accent-text)" }} />
              <span>卸载</span>
            </button>
          )}
          {!ctxMenu.app.is_store_app && ctxMenu.app.quiet_uninstall_string && (
            <button
              onClick={() => handleUninstall(ctxMenu.app, true)}
              className="w-full px-3 h-8 flex items-center gap-2.5 text-xs hover:bg-black/[0.06] dark:hover:bg-white/[0.07] transition cursor-pointer"
            >
              <Trash2 className="w-3.5 h-3.5" style={{ color: "var(--text-secondary)" }} />
              <span>静默卸载</span>
            </button>
          )}
          {!ctxMenu.app.is_store_app && (
            <button
              onClick={() => handleForceRemove(ctxMenu.app)}
              className="w-full px-3 h-8 flex items-center gap-2.5 text-xs hover:bg-black/[0.06] dark:hover:bg-white/[0.07] transition cursor-pointer"
              style={{ color: "var(--danger)" }}
            >
              <AlertTriangle className="w-3.5 h-3.5" />
              <span>强制删除痕迹</span>
            </button>
          )}

          <div className="my-1 border-t" style={{ borderColor: "var(--divider)" }} />

          {ctxMenu.app.install_location && (
            <button
              onClick={() => handleOpenFolder(ctxMenu.app)}
              className="w-full px-3 h-8 flex items-center gap-2.5 text-xs hover:bg-black/[0.06] dark:hover:bg-white/[0.07] transition cursor-pointer"
            >
              <FolderOpen className="w-3.5 h-3.5" style={{ color: "var(--text-secondary)" }} />
              <span>定位安装目录</span>
            </button>
          )}
          {ctxMenu.app.registry_key && (
            <button
              onClick={() => handleJumpReg(ctxMenu.app)}
              className="w-full px-3 h-8 flex items-center gap-2.5 text-xs hover:bg-black/[0.06] dark:hover:bg-white/[0.07] transition cursor-pointer"
            >
              <KeyRound className="w-3.5 h-3.5" style={{ color: "var(--text-secondary)" }} />
              <span>查看注册表条目</span>
            </button>
          )}
          {!ctxMenu.app.is_store_app && ctxMenu.app.registry_key && (
            <button
              onClick={() => handleRemoveEntryOnly(ctxMenu.app)}
              className="w-full px-3 h-8 flex items-center gap-2.5 text-xs hover:bg-black/[0.06] dark:hover:bg-white/[0.07] transition cursor-pointer"
            >
              <X className="w-3.5 h-3.5" style={{ color: "var(--text-secondary)" }} />
              <span>仅删除列表条目</span>
            </button>
          )}
        </div>
      )}

      {/* Post-Uninstall Confirmation Dialog ("扫描残留" / "取消") */}
      {promptScanApp && (
        <div className="fixed inset-0 z-50 bg-black/45 flex items-center justify-center p-4">
          <div
            className="rounded-lg w-full max-w-md shadow-2xl border overflow-hidden"
            style={{
              background: "var(--modal-bg)",
              borderColor: "var(--card-border)",
            }}
          >
            <div
              className="px-5 h-12 border-b flex items-center justify-between gap-3"
              style={{ borderColor: "var(--divider)" }}
            >
              <div className="min-w-0 flex items-center gap-2.5">
                {iconMap[promptScanApp.id] && (
                  <img
                    src={iconMap[promptScanApp.id]}
                    alt=""
                    className="w-4 h-4 shrink-0 object-contain"
                    draggable={false}
                  />
                )}
                <h2 className="text-sm font-semibold truncate">卸载完成</h2>
              </div>
              <button
                onClick={() => setPromptScanApp(null)}
                className="p-1 rounded hover:bg-black/10 dark:hover:bg-white/10 cursor-pointer"
                style={{ color: "var(--text-secondary)" }}
              >
                <X className="w-4 h-4" />
              </button>
            </div>

            <div className="px-5 py-4 text-xs leading-relaxed" style={{ color: "var(--text-secondary)" }}>
              <span className="font-medium" style={{ color: "var(--text-primary)" }}>
                {promptScanApp.name}
              </span>{" "}
              已完成卸载，是否立即扫描残留文件与注册表项？
            </div>

            <div
              className="px-5 h-12 border-t flex items-center justify-end gap-2"
              style={{ borderColor: "var(--divider)" }}
            >
              <button
                onClick={() => setPromptScanApp(null)}
                className="win-btn px-4 h-8 text-xs cursor-pointer"
              >
                取消
              </button>
              <button
                onClick={handleConfirmScanLeftovers}
                className="win-btn-accent px-4 h-8 text-xs cursor-pointer"
              >
                扫描残留
              </button>
            </div>
          </div>
        </div>
      )}

      {/* Fluent Uninstall & Leftover Cleanup Wizard Modal */}
      {busyApp && (
        <div className="fixed inset-0 z-50 bg-black/45 flex items-center justify-center p-4">
          <div
            className="rounded-lg w-full max-w-2xl max-h-[82vh] flex flex-col shadow-2xl border overflow-hidden"
            style={{
              background: "var(--modal-bg)",
              borderColor: "var(--card-border)",
            }}
          >
            {/* Modal Header */}
            <div
              className="px-5 h-13 shrink-0 border-b flex items-center justify-between gap-3"
              style={{ borderColor: "var(--divider)" }}
            >
              <div className="min-w-0 flex items-center gap-2.5">
                {iconMap[busyApp.id] && (
                  <img
                    src={iconMap[busyApp.id]}
                    alt=""
                    className="w-4 h-4 shrink-0 object-contain"
                    draggable={false}
                  />
                )}
                <h2 className="text-sm font-semibold truncate">
                  残留清理 · {busyApp.name}
                </h2>
              </div>
              <button
                onClick={closeWizard}
                disabled={busyStage === "cleaning"}
                className="p-1 rounded hover:bg-black/10 dark:hover:bg-white/10 cursor-pointer"
                style={{ color: "var(--text-secondary)" }}
              >
                <X className="w-4 h-4" />
              </button>
            </div>

            {/* Modal Body */}
            <div className="flex-1 overflow-y-auto p-5 space-y-4 text-xs">
              {busyStage === "scanning" && (
                <div className="py-12 flex flex-col items-center justify-center gap-3">
                  <Loader2 className="w-6 h-6 animate-spin" style={{ color: "var(--accent)" }} />
                  <span>正在深度扫描文件系统与注册表残留…</span>
                </div>
              )}

              {wizardReport && (
                <div
                  className="win-card p-4 flex items-center justify-between gap-3"
                  style={{ color: "var(--success)" }}
                >
                  <div className="flex items-center gap-2.5">
                    <CheckCircle2 className="w-4 h-4 shrink-0" />
                    <span>
                      已清理 {wizardReport.deleted_fs} 项文件（
                      {formatBytes(wizardReport.freed_bytes)}）、{wizardReport.deleted_reg}{" "}
                      项注册表
                      {wizardReport.scheduled_reboot_fs > 0 &&
                        ` · ${wizardReport.scheduled_reboot_fs} 项占用文件已安排重启删除`}
                    </span>
                  </div>
                </div>
              )}

              {!busyStage && wizardScan && !wizardReport && (
                <>
                  {/* Running Processes Warning */}
                  {wizardScan.running_processes.length > 0 && (
                    <div
                      className="win-card p-3.5 flex items-center justify-between gap-3"
                      style={{ borderColor: "var(--warning)" }}
                    >
                      <div className="min-w-0 space-y-1">
                        <div
                          className="flex items-center gap-1.5 font-medium"
                          style={{ color: "var(--warning)" }}
                        >
                          <AlertTriangle className="w-3.5 h-3.5 shrink-0" />
                          <span>
                            检测到 {wizardScan.running_processes.length} 个关联进程正在运行
                          </span>
                        </div>
                        <div
                          className="text-[11px] font-mono truncate"
                          style={{ color: "var(--text-secondary)" }}
                        >
                          {wizardScan.running_processes
                            .map((p) => `${p.name} (${p.pid})`)
                            .join(", ")}
                        </div>
                      </div>
                      <button
                        onClick={handleKillProcesses}
                        className="win-btn px-3 h-7 text-xs shrink-0 cursor-pointer"
                        style={{ color: "var(--danger)" }}
                      >
                        终止进程
                      </button>
                    </div>
                  )}

                  {wizardScan.fs_items.length === 0 && wizardScan.reg_items.length === 0 ? (
                    <div
                      className="py-10 flex flex-col items-center justify-center gap-2"
                      style={{ color: "var(--success)" }}
                    >
                      <CheckCircle2 className="w-6 h-6" />
                      <span>未发现残留文件或注册表条目</span>
                    </div>
                  ) : (
                    <>
                      {/* Filesystem Leftovers */}
                      {wizardScan.fs_items.length > 0 && (
                        <div className="space-y-2">
                          <div
                            className="flex items-center justify-between font-semibold"
                            style={{ color: "var(--text-secondary)" }}
                          >
                            <span>
                              文件系统 ({wizardScan.fs_items.length} 项 ·{" "}
                              {formatBytes(wizardScan.total_fs_bytes)})
                            </span>
                          </div>
                          <div className="win-card divide-y" style={{ borderColor: "var(--divider)" }}>
                            {wizardScan.fs_items.map((it) => {
                              const checked = checkedIds.has(it.id);
                              return (
                                <div
                                  key={it.id}
                                  onClick={() => toggleLeftover(it.id)}
                                  className="px-3.5 py-2 flex items-center gap-2.5 cursor-pointer select-none"
                                  style={{ borderColor: "var(--divider)" }}
                                >
                                  <span
                                    className="w-4 h-4 rounded-[3px] flex items-center justify-center shrink-0"
                                    style={{
                                      background: checked ? "var(--accent)" : "transparent",
                                      border: checked
                                        ? "1px solid var(--accent)"
                                        : "1px solid var(--input-border-bottom)",
                                      color: "var(--accent-on)",
                                    }}
                                  >
                                    {checked && <Check className="w-2.5 h-2.5 stroke-[3]" />}
                                  </span>
                                  {it.kind === "dir" ? (
                                    <Folder
                                      className="w-3.5 h-3.5 shrink-0"
                                      style={{ color: "var(--accent-text)" }}
                                    />
                                  ) : (
                                    <File
                                      className="w-3.5 h-3.5 shrink-0"
                                      style={{ color: "var(--text-tertiary)" }}
                                    />
                                  )}
                                  <span className="font-mono text-[11px] flex-1 break-all">
                                    {it.path}
                                  </span>
                                  <span
                                    className="text-[11px] shrink-0"
                                    style={{ color: "var(--text-tertiary)" }}
                                  >
                                    {it.reason}
                                  </span>
                                  <span className="tabular-nums shrink-0 font-medium">
                                    {formatBytes(it.size_bytes)}
                                  </span>
                                </div>
                              );
                            })}
                          </div>
                        </div>
                      )}

                      {/* Registry Leftovers */}
                      {wizardScan.reg_items.length > 0 && (
                        <div className="space-y-2">
                          <div
                            className="font-semibold"
                            style={{ color: "var(--text-secondary)" }}
                          >
                            注册表 ({wizardScan.reg_items.length} 项)
                          </div>
                          <div className="win-card divide-y" style={{ borderColor: "var(--divider)" }}>
                            {wizardScan.reg_items.map((it) => {
                              const checked = checkedIds.has(it.id);
                              return (
                                <div
                                  key={it.id}
                                  onClick={() => toggleLeftover(it.id)}
                                  className="px-3.5 py-2 flex items-center gap-2.5 cursor-pointer select-none"
                                  style={{ borderColor: "var(--divider)" }}
                                >
                                  <span
                                    className="w-4 h-4 rounded-[3px] flex items-center justify-center shrink-0"
                                    style={{
                                      background: checked ? "var(--accent)" : "transparent",
                                      border: checked
                                        ? "1px solid var(--accent)"
                                        : "1px solid var(--input-border-bottom)",
                                      color: "var(--accent-on)",
                                    }}
                                  >
                                    {checked && <Check className="w-2.5 h-2.5 stroke-[3]" />}
                                  </span>
                                  <Database
                                    className="w-3.5 h-3.5 shrink-0"
                                    style={{ color: "var(--warning)" }}
                                  />
                                  <span className="font-mono text-[11px] flex-1 break-all">
                                    {it.path}
                                  </span>
                                  <span
                                    className="text-[11px] shrink-0"
                                    style={{ color: "var(--text-tertiary)" }}
                                  >
                                    {it.reason}
                                  </span>
                                </div>
                              );
                            })}
                          </div>
                        </div>
                      )}
                    </>
                  )}
                </>
              )}
            </div>

            {/* Modal Footer */}
            <div
              className="px-5 h-13 shrink-0 border-t flex items-center justify-end gap-2"
              style={{ borderColor: "var(--divider)" }}
            >
              {wizardReport ||
              (!busyStage &&
                wizardScan &&
                wizardScan.fs_items.length === 0 &&
                wizardScan.reg_items.length === 0) ? (
                <button
                  onClick={closeWizard}
                  className="win-btn-accent px-4 h-8 text-xs cursor-pointer"
                >
                  完成
                </button>
              ) : (
                <>
                  <button
                    onClick={closeWizard}
                    disabled={busyStage === "cleaning"}
                    className="win-btn px-4 h-8 text-xs cursor-pointer"
                  >
                    取消
                  </button>
                  {wizardScan &&
                    (wizardScan.fs_items.length > 0 || wizardScan.reg_items.length > 0) && (
                      <button
                        onClick={handleCleanLeftovers}
                        disabled={busyStage === "cleaning" || checkedIds.size === 0}
                        className="win-btn-accent px-4 h-8 text-xs flex items-center gap-1.5 cursor-pointer"
                      >
                        {busyStage === "cleaning" && (
                          <Loader2 className="w-3.5 h-3.5 animate-spin" />
                        )}
                        <span>清理选中残留 ({checkedIds.size})</span>
                      </button>
                    )}
                </>
              )}
            </div>
          </div>
        </div>
      )}
    </div>
  );
}
