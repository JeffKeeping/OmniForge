import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import {
  Activity,
  Download,
  LayoutGrid,
  MemoryStick,
  PackageMinus,
  Search,
  Shield,
  ShieldCheck,
  Trash2,
} from "lucide-react";
import { useCallback, useEffect, useMemo, useState } from "react";
import { CleanerView } from "./components/CleanerView";
import { DashboardView } from "./components/DashboardView";
import { DiskHealthView } from "./components/DiskHealthView";
import { DownloaderView } from "./components/DownloaderView";
import { MemoryView } from "./components/MemoryView";
import { SearchView } from "./components/SearchView";
import { TitleBar } from "./components/TitleBar";
import { UninstallerView } from "./components/UninstallerView";
import {
  ActiveTab,
  CleanupRule,
  DownloadTask,
  IndexStatus,
  InstalledApp,
  LiveMetrics,
  MemoryCleanResult,
  MemoryHistoryStore,
  PhysicalDiskHealth,
  RuleScanResult,
  SystemOverview,
  WindowsThemeInfo,
  formatBytes,
} from "./types";

interface Toast {
  id: number;
  message: string;
  tone: "info" | "success" | "error";
}

export default function App() {
  const [tab, setTab] = useState<ActiveTab>("dashboard");
  const [isDark, setIsDark] = useState<boolean>(true);
  const [system, setSystem] = useState<SystemOverview | null>(null);
  const [metrics, setMetrics] = useState<LiveMetrics | null>(null);
  const [disks, setDisks] = useState<PhysicalDiskHealth[]>([]);
  const [refreshingDisks, setRefreshingDisks] = useState(false);
  const [installedApps, setInstalledApps] = useState<InstalledApp[]>([]);
  const [loadingApps, setLoadingApps] = useState(false);
  const [rules, setRules] = useState<CleanupRule[]>([]);
  const [scanMap, setScanMap] = useState<Record<string, RuleScanResult>>({});
  const [scanning, setScanning] = useState(false);
  const [downloads, setDownloads] = useState<DownloadTask[]>([]);
  const [indexStatus, setIndexStatus] = useState<IndexStatus | null>(null);
  const [memoryHistory, setMemoryHistory] = useState<MemoryHistoryStore>({
    total_freed_bytes: 0,
    logs: [],
  });
  const [toasts, setToasts] = useState<Toast[]>([]);

  const applyThemeDom = useCallback(
    (dark: boolean, accent?: string, accentLight?: string, supportsMica?: boolean) => {
      const root = document.documentElement;
      if (dark) root.classList.add("dark");
      else root.classList.remove("dark");
      if (supportsMica !== undefined) {
        if (supportsMica) root.classList.add("mica-active");
        else root.classList.remove("mica-active");
      }
      if (accent) root.style.setProperty("--win-accent", accent);
      if (accentLight) root.style.setProperty("--win-accent-light", accentLight);
    },
    []
  );

  const notify = useCallback((message: string, tone: "info" | "success" | "error" = "info") => {
    const id = Date.now() + Math.random();
    setToasts((prev) => [...prev.slice(-2), { id, message, tone }]);
    setTimeout(() => {
      setToasts((prev) => prev.filter((t) => t.id !== id));
    }, 3200);
  }, []);

  const refreshSystemOverview = useCallback(async () => {
    try {
      const sys = await invoke<SystemOverview>("get_system_overview");
      setSystem(sys);
    } catch {
      // ignore
    }
  }, []);

  const refreshDiskHealth = useCallback(async () => {
    setRefreshingDisks(true);
    try {
      const list = await invoke<PhysicalDiskHealth[]>("get_disk_health");
      setDisks(list);
    } catch (e) {
      notify(String(e), "error");
    } finally {
      setRefreshingDisks(false);
    }
  }, [notify]);

  const refreshInstalledApps = useCallback(async () => {
    setLoadingApps(true);
    try {
      const list = await invoke<InstalledApp[]>("list_installed_apps");
      setInstalledApps(list);
    } catch (e) {
      notify(String(e), "error");
    } finally {
      setLoadingApps(false);
    }
  }, [notify]);

  const loadBootstrap = useCallback(async () => {
    try {
      const [sys, live, theme, ruleList, dlList, idx, diskList, appList, memHist] = await Promise.all([
        invoke<SystemOverview>("get_system_overview"),
        invoke<LiveMetrics>("get_live_metrics"),
        invoke<WindowsThemeInfo>("get_windows_theme"),
        invoke<CleanupRule[]>("get_cleanup_rules"),
        invoke<DownloadTask[]>("list_downloads"),
        invoke<IndexStatus>("get_index_status"),
        invoke<PhysicalDiskHealth[]>("get_disk_health"),
        invoke<InstalledApp[]>("list_installed_apps"),
        invoke<MemoryHistoryStore>("get_memory_history"),
      ]);
      setSystem(sys);
      setMetrics(live);
      setIsDark(theme.is_dark);
      applyThemeDom(theme.is_dark, theme.accent_hex, theme.accent_light_hex, theme.supports_mica);
      setRules(ruleList);
      setDownloads(dlList);
      setIndexStatus(idx);
      setDisks(diskList);
      setInstalledApps(appList);
      setMemoryHistory(memHist);
    } catch (e) {
      applyThemeDom(true);
      notify(String(e), "error");
    }
  }, [applyThemeDom, notify]);

  useEffect(() => {
    loadBootstrap();
    const unlistenDl = listen<DownloadTask[]>("download-tasks-updated", (e) => {
      setDownloads(e.payload);
    });
    const unlistenIdx = listen<IndexStatus>("index-status-updated", (e) => {
      setIndexStatus(e.payload);
    });
    const unlistenTrayNav = listen<ActiveTab>("tray-navigate", (e) => {
      setTab(e.payload);
    });
    const unlistenMemHist = listen<MemoryHistoryStore>("memory-history-updated", (e) => {
      setMemoryHistory(e.payload);
    });
    const unlistenTrayMem = listen<MemoryCleanResult>("memory-cleaned-from-tray", (e) => {
      notify(`快速清理内存完成：已释放 ${formatBytes(Math.max(0, e.payload.freed_bytes))}`, "success");
    });
    const onKeyDown = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "k") {
        e.preventDefault();
        setTab("search");
      } else if (e.altKey) {
        const map: Record<string, ActiveTab> = {
          "1": "dashboard",
          "2": "cleaner",
          "3": "uninstaller",
          "4": "disk_health",
          "5": "memory",
          "6": "downloader",
          "7": "search",
        };
        if (map[e.key]) {
          e.preventDefault();
          setTab(map[e.key]);
        }
      }
    };
    // Suppress browser default right-click menu globally (except inside text inputs)
    const onGlobalContextMenu = (e: MouseEvent) => {
      const target = e.target as HTMLElement | null;
      const tag = target?.tagName?.toLowerCase();
      if (tag === "input" || tag === "textarea") return;
      e.preventDefault();
    };
    window.addEventListener("keydown", onKeyDown);
    window.addEventListener("contextmenu", onGlobalContextMenu);

    return () => {
      unlistenDl.then((f) => f());
      unlistenIdx.then((f) => f());
      unlistenTrayNav.then((f) => f());
      unlistenMemHist.then((f) => f());
      unlistenTrayMem.then((f) => f());
      window.removeEventListener("keydown", onKeyDown);
      window.removeEventListener("contextmenu", onGlobalContextMenu);
    };
  }, [loadBootstrap, notify]);

  // Sync active tab to backend (for Fluent tray menu highlight) & refresh dashboard snapshot
  useEffect(() => {
    invoke("set_active_tab", { tab }).catch(() => {});
    if (tab !== "dashboard") return;
    invoke<LiveMetrics>("get_live_metrics")
      .then(setMetrics)
      .catch(() => {});
  }, [tab]);

  const handleToggleTheme = async () => {
    const next = !isDark;
    setIsDark(next);
    applyThemeDom(next);
    try {
      const micaOk = await invoke<boolean>("set_window_theme", { dark: next });
      applyThemeDom(next, undefined, undefined, micaOk);
    } catch {
      // ignore
    }
  };

  const handleScanAll = useCallback(async () => {
    setScanning(true);
    try {
      const results = await invoke<RuleScanResult[]>("scan_cleanup_rules");
      const map: Record<string, RuleScanResult> = {};
      for (const r of results) map[r.rule_id] = r;
      setScanMap(map);
      notify("扫描完成", "success");
    } catch (e) {
      notify(String(e), "error");
    } finally {
      setScanning(false);
    }
  }, [notify]);

  const handleCleanedRules = useCallback(
    (cleanedIds: string[]) => {
      setScanMap((prev) => {
        const next = { ...prev };
        for (const id of cleanedIds) {
          next[id] = {
            rule_id: id,
            reclaimable_bytes: 0,
            file_count: 0,
            samples: [],
            status: "cleaned",
            note: "已清理",
          };
        }
        return next;
      });
      refreshSystemOverview();
    },
    [refreshSystemOverview]
  );

  const handleRelaunchAdmin = async () => {
    try {
      await invoke("relaunch_as_admin");
    } catch (e) {
      notify(String(e), "error");
    }
  };

  const reclaimableBytes = useMemo(
    () => Object.values(scanMap).reduce((a, b) => a + b.reclaimable_bytes, 0),
    [scanMap]
  );

  const activeDownloadCount = downloads.filter((d) => d.status === "downloading").length;

  const navItems: {
    id: ActiveTab;
    label: string;
    icon: typeof LayoutGrid;
    motion: string;
    badge?: string;
  }[] = [
    { id: "dashboard", label: "概览", icon: LayoutGrid, motion: "nav-mot-pop" },
    { id: "cleaner", label: "空间清理", icon: Trash2, motion: "nav-mot-swing" },
    { id: "uninstaller", label: "应用卸载", icon: PackageMinus, motion: "nav-mot-lift" },
    { id: "disk_health", label: "磁盘健康", icon: Activity, motion: "nav-mot-pop" },
    { id: "memory", label: "内存优化", icon: MemoryStick, motion: "nav-mot-pop" },
    {
      id: "downloader",
      label: "下载",
      icon: Download,
      motion: "nav-mot-down",
      badge: activeDownloadCount > 0 ? String(activeDownloadCount) : undefined,
    },
    { id: "search", label: "文件搜索", icon: Search, motion: "nav-mot-tilt" },
  ];

  return (
    <div className="h-screen w-screen flex flex-col overflow-hidden">
      <TitleBar isDark={isDark} onToggleTheme={handleToggleTheme} />

      <div className="flex-1 flex overflow-hidden">
        {/* Win11 NavigationView over Mica Backdrop */}
        <nav className="w-48 shrink-0 px-2 pb-2.5 pt-1 flex flex-col justify-between select-none">
          <div className="relative space-y-0.5">
            <span
              className="win-nav-pill"
              style={{
                transform: `translateY(${navItems.findIndex((x) => x.id === tab) * 38 + 10}px)`,
              }}
            />
            {navItems.map((item) => {
              const Icon = item.icon;
              const active = tab === item.id;
              return (
                <button
                  key={item.id}
                  data-active={active}
                  data-pill="external"
                  onClick={() => setTab(item.id)}
                  className={`win-nav-item ${item.motion} w-full h-9 px-3 flex items-center justify-between text-[13px] cursor-pointer`}
                >
                  <span className="flex items-center gap-3">
                    <Icon
                      className="win-nav-icon w-4 h-4 stroke-[1.7]"
                      style={active ? { color: "var(--accent-text)" } : undefined}
                    />
                    <span className="win-nav-label">{item.label}</span>
                  </span>
                  {item.badge && (
                    <span
                      className="px-1.5 py-0.5 rounded-full text-[10px] font-semibold tabular-nums"
                      style={{
                        background: "var(--accent)",
                        color: "var(--accent-on)",
                      }}
                    >
                      {item.badge}
                    </span>
                  )}
                </button>
              );
            })}
          </div>

          <div>
            {system?.is_elevated ? (
              <div
                className="h-9 px-3 flex items-center gap-3 text-[12px]"
                style={{ color: "var(--success)" }}
              >
                <ShieldCheck className="w-4 h-4 stroke-[1.7]" />
                <span>管理员</span>
              </div>
            ) : (
              <button
                onClick={handleRelaunchAdmin}
                className="win-nav-item nav-mot-pop w-full h-9 px-3 flex items-center gap-3 text-[13px] cursor-pointer"
              >
                <Shield className="win-nav-icon w-4 h-4 stroke-[1.7]" />
                <span className="win-nav-label">开启管理员权限</span>
              </button>
            )}
          </div>
        </nav>

        {/* Win11 Nested Rounded Layer Workspace (overflow-hidden prevents temporary scrollbar shift during page enter animation) */}
        <main className="win-layer flex-1 overflow-hidden">
          <div key={tab} className="h-full w-full win-page-enter">
          {tab === "dashboard" && (
            <DashboardView
              metrics={metrics}
              disks={disks}
              installedAppCount={installedApps.filter((a) => a.category === "app").length}
              downloads={downloads}
              indexStatus={indexStatus}
              reclaimableBytes={reclaimableBytes}
              onNavigate={setTab}
            />
          )}
          {tab === "cleaner" && (
            <CleanerView
              rules={rules}
              scanMap={scanMap}
              scanning={scanning}
              onScanAll={handleScanAll}
              onCleanedRules={handleCleanedRules}
              onNotify={notify}
            />
          )}
          {tab === "uninstaller" && (
            <UninstallerView
              apps={installedApps}
              loading={loadingApps}
              onRefresh={refreshInstalledApps}
              onNotify={notify}
            />
          )}
          {tab === "disk_health" && (
            <DiskHealthView
              disks={disks}
              onRefresh={refreshDiskHealth}
              refreshing={refreshingDisks}
              onRelaunchAdmin={handleRelaunchAdmin}
              onNotify={notify}
            />
          )}
          {tab === "memory" && (
            <MemoryView
              history={memoryHistory}
              onHistoryChange={setMemoryHistory}
              onRelaunchAdmin={handleRelaunchAdmin}
              onNotify={notify}
            />
          )}
          {tab === "downloader" && (
            <DownloaderView
              tasks={downloads}
              defaultDir={system?.default_download_dir ?? ""}
              onTasksChange={setDownloads}
              onNotify={notify}
            />
          )}
          {tab === "search" && (
            <SearchView
              indexStatus={indexStatus}
              drives={system?.drives ?? []}
              onNotify={notify}
            />
          )}
          </div>
        </main>
      </div>

      {/* Fluent Toast (floats clearly above 48px bottom action bars to prevent overlap) */}
      <div className="fixed bottom-16 right-5 z-50 flex flex-col items-end gap-1.5 w-[min(380px,calc(100vw-2.5rem))] pointer-events-none">
        {toasts.map((t) => (
          <div
            key={t.id}
            className="max-w-full px-3.5 py-2 rounded-[10px] text-xs leading-relaxed shadow-lg pointer-events-auto border break-all [overflow-wrap:anywhere] whitespace-pre-wrap"
            style={{
              background: "var(--modal-bg)",
              borderColor: "var(--card-border)",
              color:
                t.tone === "error"
                  ? "var(--danger)"
                  : t.tone === "success"
                  ? "var(--success)"
                  : "var(--text-primary)",
            }}
          >
            {t.message}
          </div>
        ))}
      </div>
    </div>
  );
}
