import { invoke } from "@tauri-apps/api/core";
import {
  ArrowDown,
  ArrowUp,
  Copy,
  ExternalLink,
  File,
  Folder,
  FolderOpen,
  HardDrive,
  Info,
  Loader2,
  RefreshCw,
  Search,
  Trash2,
  X,
} from "lucide-react";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  DriveInfo,
  IndexStatus,
  SearchItem,
  SearchResponse,
  formatBytes,
  formatTimestamp,
} from "../types";

interface SearchViewProps {
  indexStatus: IndexStatus | null;
  drives: DriveInfo[];
  onNotify: (msg: string, tone?: "info" | "success" | "error") => void;
}

interface ContextMenuState {
  x: number;
  y: number;
  item: SearchItem;
}

const QUICK_CHIPS = [
  { label: ">100MB", query: "size:>100mb " },
  { label: "视频", query: "ext:mp4;mkv;avi;mov;webm " },
  { label: "压缩包", query: "ext:zip;7z;rar;tar;gz " },
  { label: "安装包", query: "ext:exe;msi;iso " },
  { label: "文档", query: "ext:rs;ts;tsx;py;md;pdf " },
  { label: "文件夹", query: "folder: " },
];

function extractHighlightTerms(raw: string): string[] {
  return raw
    .trim()
    .split(/\s+/)
    .filter(
      (t) =>
        t.length >= 2 &&
        !t.startsWith("!") &&
        !t.startsWith("-") &&
        !t.includes(":")
    )
    .map((t) => t.replace(/^"|"$/g, ""));
}

function HighlightedName({ name, terms }: { name: string; terms: string[] }) {
  if (terms.length === 0) return <span className="truncate">{name}</span>;
  const escaped = terms.map((t) => t.replace(/[.*+?^${}()|[\]\\]/g, "\\$&"));
  const re = new RegExp(`(${escaped.join("|")})`, "gi");
  const parts = name.split(re);
  return (
    <span className="truncate">
      {parts.map((part, i) =>
        i % 2 === 1 ? (
          <mark
            key={i}
            className="rounded-xs px-0.5 font-medium"
            style={{
              background: "var(--accent-subtle)",
              color: "var(--accent-text)",
            }}
          >
            {part}
          </mark>
        ) : (
          <span key={i}>{part}</span>
        )
      )}
    </span>
  );
}

export function SearchView({ indexStatus, drives, onNotify }: SearchViewProps) {
  const [query, setQuery] = useState("");
  const [sortBy, setSortBy] = useState<"name" | "size" | "modified" | "path">("name");
  const [sortDesc, setSortDesc] = useState(false);
  const [caseSensitive, setCaseSensitive] = useState(false);
  const [useRegex, setUseRegex] = useState(false);
  const [limit, setLimit] = useState(250);
  const [result, setResult] = useState<SearchResponse | null>(null);
  const [selectedRoots, setSelectedRoots] = useState<string[]>([]);
  const [showIndexConfig, setShowIndexConfig] = useState(false);
  const [ctxMenu, setCtxMenu] = useState<ContextMenuState | null>(null);
  const [selectedPath, setSelectedPath] = useState<string | null>(null);
  const inputRef = useRef<HTMLInputElement>(null);
  const scrollRef = useRef<HTMLDivElement>(null);
  const [scrollTop, setScrollTop] = useState(0);
  const [viewportHeight, setViewportHeight] = useState(600);
  const firstRunRef = useRef(true);

  const ROW_HEIGHT = 34;
  const OVERSCAN = 10;

  const highlightTerms = useMemo(
    () => (useRegex ? [] : extractHighlightTerms(query)),
    [query, useRegex]
  );

  useEffect(() => {
    inputRef.current?.focus();
    const el = scrollRef.current;
    if (el) {
      setViewportHeight(el.clientHeight || 600);
      const ro = new ResizeObserver(() => {
        if (scrollRef.current) setViewportHeight(scrollRef.current.clientHeight || 600);
      });
      ro.observe(el);
      return () => {
        ro.disconnect();
        // Schedule delayed idle unload (90s) so quick tab switches stay instant while idle RAM stays minimal
        invoke("unload_file_index").catch(() => {});
      };
    }
    return () => {
      invoke("unload_file_index").catch(() => {});
    };
  }, []);

  // On a brand-new install with zero cached index, trigger one-time initial build when entering Search
  const autoBuildTriggeredRef = useRef(false);
  useEffect(() => {
    if (
      !autoBuildTriggeredRef.current &&
      indexStatus &&
      !indexStatus.indexing &&
      indexStatus.engine_mode === "IDLE" &&
      indexStatus.indexed_files === 0 &&
      indexStatus.indexed_dirs === 0
    ) {
      autoBuildTriggeredRef.current = true;
      invoke("rebuild_file_index", { roots: [] }).catch(() => {});
    }
  }, [indexStatus]);

  useEffect(() => {
    setLimit(250);
    setScrollTop(0);
    if (scrollRef.current) scrollRef.current.scrollTop = 0;
  }, [query, sortBy, sortDesc, caseSensitive, useRegex]);

  const runSearch = useCallback(async () => {
    try {
      const res = await invoke<SearchResponse>("search_files", {
        request: {
          query,
          sort_by: sortBy,
          sort_desc: sortDesc,
          case_sensitive: caseSensitive,
          use_regex: useRegex,
          limit,
          offset: 0,
        },
      });
      setResult(res);
    } catch (e) {
      console.error(e);
    }
  }, [query, sortBy, sortDesc, caseSensitive, useRegex, limit]);

  useEffect(() => {
    if (firstRunRef.current) {
      firstRunRef.current = false;
      runSearch();
      return;
    }
    const timer = setTimeout(() => {
      runSearch();
    }, 30);
    return () => clearTimeout(timer);
  }, [runSearch, indexStatus?.indexed_files, indexStatus?.indexed_dirs]);

  const handleOpenFile = useCallback(
    async (path: string) => {
      setCtxMenu(null);
      try {
        await invoke("open_file_default", { path });
      } catch (e) {
        onNotify(String(e), "error");
      }
    },
    [onNotify]
  );

  const handleCopyPath = useCallback(
    async (path: string) => {
      setCtxMenu(null);
      try {
        await navigator.clipboard.writeText(path);
        onNotify("已复制文件地址", "success");
      } catch {
        onNotify("复制失败", "error");
      }
    },
    [onNotify]
  );

  const handleDeleteFile = useCallback(
    async (path: string) => {
      setCtxMenu(null);
      try {
        await invoke("delete_indexed_file", { path });
        onNotify("已移入回收站", "success");
        runSearch();
      } catch (e) {
        onNotify(String(e), "error");
      }
    },
    [onNotify, runSearch]
  );

  const handleShowProperties = useCallback(
    async (path: string) => {
      setCtxMenu(null);
      try {
        await invoke("show_file_properties", { path });
      } catch (e) {
        onNotify(String(e), "error");
      }
    },
    [onNotify]
  );

  // Keyboard navigation & shortcuts (Up/Down/Enter/Delete/Ctrl+C)
  useEffect(() => {
    const closeMenu = () => setCtxMenu(null);
    window.addEventListener("click", closeMenu);
    window.addEventListener("scroll", closeMenu, true);

    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        setCtxMenu(null);
        return;
      }
      const items = result?.items ?? [];
      if (items.length === 0) return;
      const inInput = document.activeElement === inputRef.current;

      if (e.key === "ArrowDown" || e.key === "ArrowUp") {
        e.preventDefault();
        const curIdx = items.findIndex((it) => it.full_path === selectedPath);
        const nextIdx =
          e.key === "ArrowDown"
            ? Math.min(items.length - 1, curIdx + 1)
            : Math.max(0, curIdx <= 0 ? 0 : curIdx - 1);
        setSelectedPath(items[nextIdx].full_path);
      } else if (e.key === "Enter" && selectedPath) {
        e.preventDefault();
        handleOpenFile(selectedPath);
      } else if (e.key === "Delete" && selectedPath && !inInput) {
        e.preventDefault();
        handleDeleteFile(selectedPath);
      } else if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "c" && selectedPath && !inInput) {
        e.preventDefault();
        handleCopyPath(selectedPath);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => {
      window.removeEventListener("click", closeMenu);
      window.removeEventListener("scroll", closeMenu, true);
      window.removeEventListener("keydown", onKey);
    };
  }, [result, selectedPath, handleOpenFile, handleDeleteFile, handleCopyPath]);

  const handleSort = (col: "name" | "size" | "modified" | "path") => {
    if (sortBy === col) setSortDesc((d) => !d);
    else {
      setSortBy(col);
      setSortDesc(col === "size" || col === "modified");
    }
  };

  const handleRebuild = async (roots: string[] = []) => {
    try {
      await invoke("rebuild_file_index", { roots });
      setShowIndexConfig(false);
      onNotify("正在重建索引", "info");
    } catch (e) {
      onNotify(String(e), "error");
    }
  };

  const toggleRoot = (root: string) => {
    setSelectedRoots((prev) =>
      prev.includes(root) ? prev.filter((r) => r !== root) : [...prev, root]
    );
  };

  const handleRowContextMenu = (e: React.MouseEvent, item: SearchItem) => {
    e.preventDefault();
    e.stopPropagation();
    setSelectedPath(item.full_path);
    const menuW = 168;
    const menuH = 152;
    const x = Math.min(e.clientX, window.innerWidth - menuW - 8);
    const y = Math.min(e.clientY, window.innerHeight - menuH - 8);
    setCtxMenu({ x, y, item });
  };

  return (
    <div className="h-full flex flex-col overflow-hidden">
      {/* Top Search Toolbar */}
      <div
        className="px-5 py-3.5 border-b space-y-2.5"
        style={{ borderColor: "var(--divider)" }}
      >
        <div className="flex items-center gap-2">
          <div className="relative flex-1 flex items-center">
            <Search
              className="w-4 h-4 absolute left-3 pointer-events-none"
              style={{ color: "var(--text-tertiary)" }}
            />
            <input
              ref={inputRef}
              value={query}
              onChange={(e) => setQuery(e.target.value)}
              placeholder="搜索…"
              className="win-input w-full pl-9 pr-24 h-8 text-[13px]"
            />
            <div className="absolute right-1.5 flex items-center gap-0.5">
              {query && (
                <button
                  onClick={() => setQuery("")}
                  className="p-1 rounded hover:bg-black/10 dark:hover:bg-white/10 cursor-pointer"
                  style={{ color: "var(--text-tertiary)" }}
                >
                  <X className="w-3.5 h-3.5" />
                </button>
              )}
              <button
                onClick={() => setCaseSensitive((v) => !v)}
                title="区分大小写"
                className="px-1.5 h-6 rounded text-[11px] font-mono cursor-pointer transition"
                style={
                  caseSensitive
                    ? { background: "var(--accent)", color: "var(--accent-on)", fontWeight: 600 }
                    : { color: "var(--text-tertiary)" }
                }
              >
                Aa
              </button>
              <button
                onClick={() => setUseRegex((v) => !v)}
                title="正则"
                className="px-1.5 h-6 rounded text-[11px] font-mono cursor-pointer transition"
                style={
                  useRegex
                    ? { background: "var(--accent)", color: "var(--accent-on)", fontWeight: 600 }
                    : { color: "var(--text-tertiary)" }
                }
              >
                .*
              </button>
            </div>
          </div>

          <button
            onClick={() => setShowIndexConfig((v) => !v)}
            className="win-btn px-2.5 h-8 flex items-center cursor-pointer"
            style={
              showIndexConfig
                ? { borderColor: "var(--accent)", color: "var(--accent-text)" }
                : undefined
            }
            title="索引范围"
          >
            <HardDrive className="w-3.5 h-3.5" />
          </button>

          <button
            onClick={() => handleRebuild(selectedRoots)}
            disabled={indexStatus?.indexing}
            className="win-btn px-2.5 h-8 flex items-center cursor-pointer"
            title="强制重建索引"
          >
            {indexStatus?.indexing ? (
              <Loader2 className="w-3.5 h-3.5 animate-spin" style={{ color: "var(--accent)" }} />
            ) : (
              <RefreshCw className="w-3.5 h-3.5" />
            )}
          </button>
        </div>

        {/* Drive Picker */}
        {showIndexConfig && (
          <div className="flex flex-wrap items-center justify-between gap-2 pt-0.5 text-xs">
            <div className="flex flex-wrap items-center gap-1.5">
              {drives.map((d) => {
                const active = selectedRoots.includes(d.root);
                return (
                  <button
                    key={d.root}
                    onClick={() => toggleRoot(d.root)}
                    className={
                      active
                        ? "win-btn-accent px-2.5 h-7 cursor-pointer"
                        : "win-btn px-2.5 h-7 cursor-pointer"
                    }
                  >
                    {d.letter}:
                  </button>
                );
              })}
            </div>
            <button
              onClick={() => handleRebuild(selectedRoots)}
              className="win-btn px-3 h-7 cursor-pointer"
            >
              应用
            </button>
          </div>
        )}

        {/* Filter Chips & Live Sync Status */}
        <div className="flex items-center justify-between gap-2">
          <div className="flex flex-wrap items-center gap-1.5">
            {QUICK_CHIPS.map((chip) => (
              <button
                key={chip.label}
                onClick={() =>
                  setQuery((q) => (q.includes(chip.query.trim()) ? q : `${chip.query}${q}`))
                }
                className="win-btn px-2.5 h-6 text-[11px] cursor-pointer"
              >
                {chip.label}
              </button>
            ))}
          </div>

          <div
            className="flex items-center gap-3 text-[11px] tabular-nums shrink-0"
            style={{ color: "var(--text-tertiary)" }}
          >
            {result && (
              <>
                <span>
                  {result.total_matches.toLocaleString()} / {result.indexed_total.toLocaleString()}
                </span>
                <span>
                  {result.elapsed_us < 1000
                    ? `${result.elapsed_us} µs`
                    : `${(result.elapsed_us / 1000).toFixed(1)} ms`}
                </span>
              </>
            )}
          </div>
        </div>
      </div>

      {/* Virtualized Results DataGrid */}
      <div
        ref={scrollRef}
        onScroll={(e) => setScrollTop(e.currentTarget.scrollTop)}
        className="flex-1 overflow-auto"
      >
        {indexStatus?.indexing && (!result || result.indexed_total === 0) ? (
          <div
            className="h-full flex flex-col items-center justify-center gap-3"
            style={{ color: "var(--text-secondary)" }}
          >
            <Loader2 className="w-6 h-6 animate-spin" style={{ color: "var(--accent)" }} />
            <span className="text-xs">正在建立本地索引…</span>
          </div>
        ) : (
          <>
            {(() => {
              const allItems = result?.items ?? [];
              const startIdx = Math.max(0, Math.floor(scrollTop / ROW_HEIGHT) - OVERSCAN);
              const visibleCount = Math.ceil(viewportHeight / ROW_HEIGHT) + OVERSCAN * 2;
              const endIdx = Math.min(allItems.length, startIdx + visibleCount);
              const topPad = startIdx * ROW_HEIGHT;
              const bottomPad = Math.max(0, (allItems.length - endIdx) * ROW_HEIGHT);
              const visibleItems = allItems.slice(startIdx, endIdx);

              return (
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
                        className="py-2 px-5 font-medium cursor-pointer w-[32%]"
                      >
                        <span className="inline-flex items-center gap-1">
                          名称
                          {sortBy === "name" &&
                            (sortDesc ? <ArrowDown className="w-3 h-3" /> : <ArrowUp className="w-3 h-3" />)}
                        </span>
                      </th>
                      <th
                        onClick={() => handleSort("path")}
                        className="py-2 px-3 font-medium cursor-pointer w-[40%]"
                      >
                        <span className="inline-flex items-center gap-1">
                          路径
                          {sortBy === "path" &&
                            (sortDesc ? <ArrowDown className="w-3 h-3" /> : <ArrowUp className="w-3 h-3" />)}
                        </span>
                      </th>
                      <th
                        onClick={() => handleSort("size")}
                        className="py-2 px-3 font-medium cursor-pointer text-right w-[10%]"
                      >
                        <span className="inline-flex items-center gap-1 justify-end">
                          大小
                          {sortBy === "size" &&
                            (sortDesc ? <ArrowDown className="w-3 h-3" /> : <ArrowUp className="w-3 h-3" />)}
                        </span>
                      </th>
                      <th
                        onClick={() => handleSort("modified")}
                        className="py-2 px-3 font-medium cursor-pointer text-right w-[12%]"
                      >
                        <span className="inline-flex items-center gap-1 justify-end">
                          修改日期
                          {sortBy === "modified" &&
                            (sortDesc ? <ArrowDown className="w-3 h-3" /> : <ArrowUp className="w-3 h-3" />)}
                        </span>
                      </th>
                      <th className="py-2 px-4 w-[6%]" />
                    </tr>
                  </thead>
                  <tbody>
                    {topPad > 0 && (
                      <tr style={{ height: topPad }}>
                        <td colSpan={5} />
                      </tr>
                    )}
                    {visibleItems.map((item) => {
                      const isSelected = selectedPath === item.full_path;
                      return (
                        <tr
                          key={item.full_path}
                          onClick={() => setSelectedPath(item.full_path)}
                          onDoubleClick={() => handleOpenFile(item.full_path)}
                          onContextMenu={(e) => handleRowContextMenu(e, item)}
                          className="border-b group transition select-none"
                          style={{
                            height: ROW_HEIGHT,
                            borderColor: "var(--divider)",
                            background: isSelected ? "var(--subtle-active)" : undefined,
                          }}
                        >
                          <td className="py-1.5 px-5">
                            <div className="flex items-center gap-2 min-w-0">
                              {item.is_dir ? (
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
                              <HighlightedName name={item.name} terms={highlightTerms} />
                            </div>
                          </td>
                          <td
                            className="py-1.5 px-3 font-mono text-[11px] truncate max-w-0"
                            style={{ color: "var(--text-tertiary)" }}
                          >
                            {item.parent}
                          </td>
                          <td
                            className="py-1.5 px-3 text-right tabular-nums"
                            style={{ color: "var(--text-secondary)" }}
                          >
                            {item.is_dir ? "—" : formatBytes(item.size)}
                          </td>
                          <td
                            className="py-1.5 px-3 text-right tabular-nums text-[11px]"
                            style={{ color: "var(--text-tertiary)" }}
                          >
                            {formatTimestamp(item.modified_ts)}
                          </td>
                          <td className="py-1.5 px-4 text-right">
                            <button
                              onClick={(e) => {
                                e.stopPropagation();
                                invoke("open_in_explorer", { path: item.full_path });
                              }}
                              className="p-1 rounded opacity-0 group-hover:opacity-100 hover:bg-black/10 dark:hover:bg-white/10 cursor-pointer"
                              title="打开所在文件夹"
                            >
                              <FolderOpen className="w-3.5 h-3.5" />
                            </button>
                          </td>
                        </tr>
                      );
                    })}
                    {bottomPad > 0 && (
                      <tr style={{ height: bottomPad }}>
                        <td colSpan={5} />
                      </tr>
                    )}
                  </tbody>
                </table>
              );
            })()}

            {result && result.items.length < result.total_matches && (
              <div className="py-3 flex justify-center">
                <button
                  onClick={() => setLimit((n) => Math.min(n + 250, 2000))}
                  className="win-btn px-4 h-7 text-xs cursor-pointer"
                >
                  加载更多 ({result.items.length} / {result.total_matches.toLocaleString()})
                </button>
              </div>
            )}
          </>
        )}
      </div>

      {/* Native Win11 Fluent Context Menu */}
      {ctxMenu && (
        <div
          onClick={(e) => e.stopPropagation()}
          onContextMenu={(e) => e.preventDefault()}
          className="fixed z-50 w-44 py-1.5 rounded-lg shadow-xl border select-none"
          style={{
            left: ctxMenu.x,
            top: ctxMenu.y,
            background: "var(--modal-bg)",
            borderColor: "var(--card-border)",
          }}
        >
          <button
            onClick={() => handleOpenFile(ctxMenu.item.full_path)}
            className="w-full px-3 h-8 flex items-center gap-2.5 text-xs hover:bg-black/[0.06] dark:hover:bg-white/[0.07] transition cursor-pointer"
          >
            <ExternalLink className="w-3.5 h-3.5" style={{ color: "var(--text-secondary)" }} />
            <span>打开文件</span>
          </button>

          <button
            onClick={() => handleCopyPath(ctxMenu.item.full_path)}
            className="w-full px-3 h-8 flex items-center gap-2.5 text-xs hover:bg-black/[0.06] dark:hover:bg-white/[0.07] transition cursor-pointer"
          >
            <Copy className="w-3.5 h-3.5" style={{ color: "var(--text-secondary)" }} />
            <span>复制文件地址</span>
          </button>

          <div className="my-1 border-t" style={{ borderColor: "var(--divider)" }} />

          <button
            onClick={() => handleDeleteFile(ctxMenu.item.full_path)}
            className="w-full px-3 h-8 flex items-center gap-2.5 text-xs hover:bg-black/[0.06] dark:hover:bg-white/[0.07] transition cursor-pointer"
            style={{ color: "var(--danger)" }}
          >
            <Trash2 className="w-3.5 h-3.5" />
            <span>删除文件</span>
          </button>

          <button
            onClick={() => handleShowProperties(ctxMenu.item.full_path)}
            className="w-full px-3 h-8 flex items-center gap-2.5 text-xs hover:bg-black/[0.06] dark:hover:bg-white/[0.07] transition cursor-pointer"
          >
            <Info className="w-3.5 h-3.5" style={{ color: "var(--text-secondary)" }} />
            <span>查看属性</span>
          </button>
        </div>
      )}
    </div>
  );
}
