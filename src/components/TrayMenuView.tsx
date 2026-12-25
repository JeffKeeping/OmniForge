import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import {
  Activity,
  Download,
  LayoutGrid,
  MemoryStick,
  PackageMinus,
  Power,
  Search,
  Sparkles,
  Trash2,
} from "lucide-react";
import { useCallback, useEffect, useState } from "react";
import { ActiveTab } from "../types";

interface TraySyncPayload {
  active_tab: string;
  is_dark: boolean;
  is_elevated: boolean;
  supports_mica: boolean;
  accent_hex: string;
  accent_light_hex: string;
}

const TRAY_MODULES: {
  id: ActiveTab;
  label: string;
  shortcut: string;
  motion: string;
  icon: typeof LayoutGrid;
}[] = [
  { id: "dashboard", label: "概览", shortcut: "Alt+1", motion: "nav-mot-pop", icon: LayoutGrid },
  { id: "cleaner", label: "空间清理", shortcut: "Alt+2", motion: "nav-mot-swing", icon: Trash2 },
  { id: "uninstaller", label: "应用卸载", shortcut: "Alt+3", motion: "nav-mot-lift", icon: PackageMinus },
  { id: "disk_health", label: "磁盘健康", shortcut: "Alt+4", motion: "nav-mot-pop", icon: Activity },
  { id: "memory", label: "内存优化", shortcut: "Alt+5", motion: "nav-mot-pop", icon: MemoryStick },
  { id: "downloader", label: "下载", shortcut: "Alt+6", motion: "nav-mot-down", icon: Download },
  { id: "search", label: "文件搜索", shortcut: "Alt+7", motion: "nav-mot-tilt", icon: Search },
];

export function TrayMenuView() {
  const [activeTab, setActiveTab] = useState<string>("dashboard");
  const [isElevated, setIsElevated] = useState<boolean>(false);

  const applySync = useCallback((p: TraySyncPayload) => {
    setActiveTab(p.active_tab || "dashboard");
    setIsElevated(!!p.is_elevated);
    const root = document.documentElement;
    root.classList.add("tray-root");
    if (p.is_dark) root.classList.add("dark");
    else root.classList.remove("dark");
    if (p.supports_mica) root.classList.add("mica-active");
    else root.classList.remove("mica-active");
    if (p.accent_hex) root.style.setProperty("--win-accent", p.accent_hex);
    if (p.accent_light_hex) root.style.setProperty("--win-accent-light", p.accent_light_hex);
  }, []);

  useEffect(() => {
    document.documentElement.classList.add("tray-root");
    invoke<TraySyncPayload>("tray_get_state").then(applySync).catch(() => {});
    const unlisten = listen<TraySyncPayload>("tray-sync", (e) => applySync(e.payload));
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        invoke("tray_hide_menu").catch(() => {});
      }
    };
    const onCtx = (e: MouseEvent) => e.preventDefault();
    window.addEventListener("keydown", onKey);
    window.addEventListener("contextmenu", onCtx);
    return () => {
      unlisten.then((f) => f());
      window.removeEventListener("keydown", onKey);
      window.removeEventListener("contextmenu", onCtx);
    };
  }, [applySync]);

  return (
    <div className="h-screen w-screen p-1 select-none bg-transparent">
      <div className="win-flyout-surface h-full w-full flex flex-col px-1.5 py-2 shadow-xl">
        {/* Header */}
        <div className="px-2.5 h-8 flex items-center justify-between shrink-0">
          <div className="flex items-center gap-2">
            <svg viewBox="0 0 24 24" className="w-[17px] h-[17px] shrink-0">
              <defs>
                <linearGradient id="ofTrayGrad" x1="0%" y1="0%" x2="100%" y2="100%">
                  <stop offset="0%" stopColor="#0078D4" />
                  <stop offset="100%" stopColor="#005A9E" />
                </linearGradient>
              </defs>
              <path
                d="M12 1.5 C19.35 1.5 22.5 4.65 22.5 12 C22.5 19.35 19.35 22.5 12 22.5 C4.65 22.5 1.5 19.35 1.5 12 C1.5 4.65 4.65 1.5 12 1.5 Z"
                fill="url(#ofTrayGrad)"
              />
              <path
                d="M12 5.4L17.6 8.6V15.4L12 18.6L6.4 15.4V8.6L12 5.4Z"
                fill="none"
                stroke="#FFFFFF"
                strokeWidth="1.9"
                strokeLinejoin="round"
              />
              <circle cx="12" cy="12" r="2.2" fill="#60CDFF" />
            </svg>
            <span className="text-[13px] font-semibold tracking-tight">OmniForge</span>
          </div>
          {isElevated && (
            <span
              className="win-pill-safe px-2 py-[1px] rounded-full text-[10.5px] font-medium"
            >
              管理员
            </span>
          )}
        </div>

        <div className="my-1.5 mx-2 h-px shrink-0" style={{ background: "var(--divider)" }} />

        {/* All 7 Modules */}
        <div className="space-y-0.5 flex-1">
          {TRAY_MODULES.map((m) => {
            const Icon = m.icon;
            const active = activeTab === m.id;
            return (
              <button
                key={m.id}
                data-active={active}
                onClick={() => invoke("tray_navigate", { tab: m.id })}
                className={`win-nav-item ${m.motion} w-full h-[34px] px-3 flex items-center justify-between text-[13px] cursor-pointer`}
              >
                <span className="flex items-center gap-2.5">
                  <Icon
                    className="win-nav-icon w-4 h-4 stroke-[1.7]"
                    style={active ? { color: "var(--accent-text)" } : undefined}
                  />
                  <span className="win-nav-label" style={active ? { color: "var(--accent-text)" } : undefined}>{m.label}</span>
                </span>
                <span
                  className="text-[11px] tabular-nums"
                  style={{ color: "var(--text-tertiary)" }}
                >
                  {m.shortcut}
                </span>
              </button>
            );
          })}
        </div>

        <div className="my-1.5 mx-2 h-px shrink-0" style={{ background: "var(--divider)" }} />

        {/* Quick Action */}
        <button
          onClick={() => invoke("tray_quick_clean_memory")}
          className="win-nav-item nav-mot-pop w-full h-[34px] px-3 flex items-center gap-2.5 text-[13px] cursor-pointer"
        >
          <Sparkles className="win-nav-icon w-4 h-4 stroke-[1.7]" />
          <span className="win-nav-label">快速清理内存</span>
        </button>

        <div className="my-1.5 mx-2 h-px shrink-0" style={{ background: "var(--divider)" }} />

        {/* Quit */}
        <button
          onClick={() => invoke("tray_quit_app")}
          className="w-full h-[34px] px-3 rounded-[8px] flex items-center gap-2.5 text-[13px] cursor-pointer transition-colors hover:bg-[rgba(196,43,28,0.12)]"
          style={{ color: "var(--text-primary)" }}
          onMouseEnter={(e) => {
            e.currentTarget.style.color = "var(--danger)";
          }}
          onMouseLeave={(e) => {
            e.currentTarget.style.color = "var(--text-primary)";
          }}
        >
          <Power className="w-4 h-4 stroke-[1.7]" />
          <span>退出 OmniForge</span>
        </button>
      </div>
    </div>
  );
}
