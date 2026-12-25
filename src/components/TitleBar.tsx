import { getCurrentWindow } from "@tauri-apps/api/window";
import { Minus, Moon, Square, Sun, X } from "lucide-react";

interface TitleBarProps {
  isDark: boolean;
  onToggleTheme: () => void;
}

export function TitleBar({ isDark, onToggleTheme }: TitleBarProps) {
  const win = getCurrentWindow();

  return (
    <header
      data-tauri-drag-region
      className="h-10 shrink-0 flex items-center justify-between pl-3.5 select-none"
    >
      {/* Left Fluent App Icon + Title */}
      <div data-tauri-drag-region className="flex items-center gap-2.5">
        <svg
          width="18"
          height="18"
          viewBox="0 0 32 32"
          fill="none"
          className="shrink-0"
          aria-hidden="true"
        >
          <defs>
            <linearGradient id="of-bg" x1="3" y1="2" x2="29" y2="30" gradientUnits="userSpaceOnUse">
              <stop offset="0%" stopColor="#1ca0ff" />
              <stop offset="100%" stopColor="#0447b8" />
            </linearGradient>
          </defs>
          <path
            d="M16 2 C25.8 2 30 6.2 30 16 C30 25.8 25.8 30 16 30 C6.2 30 2 25.8 2 16 C2 6.2 6.2 2 16 2 Z"
            fill="url(#of-bg)"
          />
          <polygon
            points="17.5,8.5 24,12.2 24,19.8 17.5,23.5 11,19.8 11,12.2"
            fill="#6edbff"
            fillOpacity="0.4"
          />
          <path
            fillRule="evenodd"
            clipRule="evenodd"
            d="M15 7.5L22.5 11.8V20.2L15 24.5L7.5 20.2V11.8L15 7.5ZM15 11.4L11 13.7V18.3L15 20.6L19 18.3V13.7L15 11.4Z"
            fill="#ffffff"
            fillOpacity="0.96"
          />
          <polygon points="15,13.3 17.7,16 15,18.7 12.3,16" fill="#8beeff" />
        </svg>
        <span
          data-tauri-drag-region
          className="text-[12px] font-medium tracking-tight"
          style={{ color: "var(--text-primary)" }}
        >
          OmniForge
        </span>
      </div>

      {/* Right Theme Switch + Native 46x40 Caption Buttons */}
      <div className="flex items-center">
        <button
          onClick={onToggleTheme}
          className="win-caption-btn cursor-pointer"
          title={isDark ? "切换浅色模式" : "切换深色模式"}
          aria-label="切换主题"
        >
          {isDark ? <Sun className="w-3.5 h-3.5" /> : <Moon className="w-3.5 h-3.5" />}
        </button>

        <button
          onClick={() => win.minimize()}
          className="win-caption-btn cursor-pointer"
          aria-label="最小化"
        >
          <Minus className="w-3.5 h-3.5 stroke-[1.5]" />
        </button>
        <button
          onClick={() => win.toggleMaximize()}
          className="win-caption-btn cursor-pointer"
          aria-label="最大化"
        >
          <Square className="w-3 h-3 stroke-[1.5]" />
        </button>
        <button
          onClick={() => win.close()}
          className="win-caption-btn win-caption-close cursor-pointer"
          title="隐藏到系统托盘"
          aria-label="隐藏到系统托盘"
        >
          <X className="w-3.5 h-3.5 stroke-[1.6]" />
        </button>
      </div>
    </header>
  );
}
