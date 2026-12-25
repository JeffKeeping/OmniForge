export interface DriveInfo {
  letter: string;
  root: string;
  label: string;
  fs_type: string;
  drive_type: string;
  total_bytes: number;
  free_bytes: number;
  used_bytes: number;
  used_percent: number;
}

export interface SystemOverview {
  os_name: string;
  os_version: string;
  arch: string;
  cpu_cores: number;
  is_elevated: boolean;
  app_data_dir: string;
  default_download_dir: string;
  drives: DriveInfo[];
  total_disk_bytes: number;
  free_disk_bytes: number;
}

export interface LiveMetrics {
  cpu_percent: number;
  mem_used_bytes: number;
  mem_total_bytes: number;
  mem_percent: number;
  uptime_seconds: number;
}

export interface WindowsThemeInfo {
  is_dark: boolean;
  accent_hex: string;
  accent_light_hex: string;
  supports_mica: boolean;
}

export interface CleanupRule {
  id: string;
  name: string;
  group: string;
  description: string;
  warning: string | null;
  level: number;
  requires_admin: boolean;
  action: { type: string; [key: string]: unknown };
}

export interface MatchedSample {
  path: string;
  size_bytes: number;
}

export interface RuleScanResult {
  rule_id: string;
  reclaimable_bytes: number;
  file_count: number;
  samples: MatchedSample[];
  status: string;
  note: string;
}

export interface CleanExecutionItem {
  rule_id: string;
  rule_name: string;
  freed_bytes: number;
  deleted_files: number;
  skipped_files: number;
  success: boolean;
  message: string;
}

export interface CleanExecutionReport {
  total_freed_bytes: number;
  total_deleted_files: number;
  total_skipped_files: number;
  elapsed_ms: number;
  items: CleanExecutionItem[];
}

export interface SmartAttribute {
  id: string;
  name: string;
  current: number | null;
  worst: number | null;
  threshold: number | null;
  raw_value: string;
  display_value: string;
  status: "good" | "caution" | "bad" | string;
}

export interface PhysicalDiskHealth {
  disk_index: number;
  model: string;
  firmware: string;
  serial: string;
  interface_type: string;
  media_type: string;
  capacity_bytes: number;
  drive_letters: string[];
  health_status: "good" | "caution" | "bad" | "unknown" | string;
  health_percent: number | null;
  temperature_c: number | null;
  power_on_hours: number | null;
  power_cycles: number | null;
  host_reads_gb: number | null;
  host_writes_gb: number | null;
  unsafe_shutdowns: number | null;
  media_errors: number | null;
  available_spare: number | null;
  temp_sensors_c: number[];
  avg_daily_write_gb: number | null;
  smart_available: boolean;
  requires_admin_for_smart: boolean;
  attributes: SmartAttribute[];
}

export interface MemorySnapshot {
  phys_total_bytes: number;
  phys_used_bytes: number;
  phys_free_bytes: number;
  phys_percent: number;
  page_total_bytes: number;
  page_used_bytes: number;
  page_percent: number;
  system_cache_bytes: number;
  kernel_paged_bytes: number;
  kernel_nonpaged_bytes: number;
  process_count: number;
  thread_count: number;
  handle_count: number;
  is_elevated: boolean;
}

export interface MemoryCleanOptions {
  working_sets: boolean;
  system_file_cache: boolean;
  standby_list: boolean;
  standby_list_low: boolean;
  modified_page_list: boolean;
  combine_memory_lists: boolean;
}

export interface MemoryCleanResult {
  freed_bytes: number;
  before_used_bytes: number;
  after_used_bytes: number;
  before_percent: number;
  after_percent: number;
  executed_steps: string[];
  timestamp: string;
  used_kernel_api: boolean;
}

export interface MemoryHistoryStore {
  total_freed_bytes: number;
  logs: MemoryCleanResult[];
}

export interface ProcessMemoryItem {
  pid: number;
  name: string;
  working_set_bytes: number;
  private_bytes: number;
}

export interface ChunkState {
  index: number;
  start: number;
  end: number;
  downloaded: number;
  done: boolean;
  active: boolean;
}

export interface DownloadTask {
  id: string;
  url: string;
  filename: string;
  save_path: string;
  category: string;
  total_bytes: number;
  downloaded_bytes: number;
  speed_bps: number;
  eta_seconds: number | null;
  threads: number;
  supports_range: boolean;
  status: "queued" | "probing" | "downloading" | "paused" | "completed" | "failed";
  error: string | null;
  created_at: string;
  completed_at: string | null;
  speed_limit_kbps: number;
  referer: string | null;
  sha256: string | null;
  chunks: ChunkState[];
  speed_history: number[];
}

export interface ProbeResult {
  url: string;
  filename: string;
  total_bytes: number;
  supports_range: boolean;
  content_type: string;
  category: string;
  suggested_dir: string;
  effective_referer: string | null;
}

export interface SearchItem {
  name: string;
  parent: string;
  full_path: string;
  ext: string;
  size: number;
  modified_ts: number;
  is_dir: boolean;
}

export interface SearchResponse {
  items: SearchItem[];
  total_matches: number;
  indexed_total: number;
  elapsed_us: number;
}

export interface IndexStatus {
  indexing: boolean;
  engine_mode: string;
  indexed_files: number;
  indexed_dirs: number;
  indexed_roots: string[];
  last_build_ms: number;
  watcher_active: boolean;
  message: string;
}

export interface InstalledApp {
  id: string;
  name: string;
  version: string;
  publisher: string;
  install_date: string;
  install_timestamp: number;
  size_bytes: number;
  install_location: string;
  icon_source: string;
  uninstall_string: string;
  quiet_uninstall_string: string;
  modify_path: string;
  url_info: string;
  registry_key: string;
  hive: string;
  subkey_name: string;
  category: "app" | "system" | "hidden" | "store" | string;
  is_32bit: boolean;
  is_recent: boolean;
  is_store_app: boolean;
  is_msi: boolean;
  can_uninstall: boolean;
}

export interface LeftoverItem {
  id: string;
  kind: "dir" | "file" | "reg_key" | "reg_value" | string;
  path: string;
  size_bytes: number;
  reason: string;
  selected: boolean;
}

export interface RunningAppProcess {
  pid: number;
  name: string;
  exe_path: string;
}

export interface LeftoverScanResult {
  app_id: string;
  app_name: string;
  fs_items: LeftoverItem[];
  reg_items: LeftoverItem[];
  running_processes: RunningAppProcess[];
  total_fs_bytes: number;
  elapsed_ms: number;
}

export interface LeftoverCleanTarget {
  kind: string;
  path: string;
}

export interface LeftoverCleanReport {
  deleted_fs: number;
  scheduled_reboot_fs: number;
  deleted_reg: number;
  failed_items: string[];
  freed_bytes: number;
}

export interface UninstallExecResult {
  exit_code: number;
  launched: boolean;
  cancelled: boolean;
  message: string;
}

export type ActiveTab =
  | "dashboard"
  | "cleaner"
  | "uninstaller"
  | "downloader"
  | "search"
  | "disk_health"
  | "memory";

export function formatBytes(bytes: number): string {
  if (!bytes || bytes <= 0) return "0 B";
  const units = ["B", "KB", "MB", "GB", "TB"];
  const idx = Math.min(Math.floor(Math.log(bytes) / Math.log(1024)), units.length - 1);
  const val = bytes / Math.pow(1024, idx);
  return `${val >= 100 || idx === 0 ? val.toFixed(0) : val.toFixed(2)} ${units[idx]}`;
}

export function formatSpeed(bps: number): string {
  if (!bps || bps <= 0) return "0 B/s";
  return `${formatBytes(bps)}/s`;
}

export function formatEta(seconds: number | null): string {
  if (seconds === null || seconds === undefined || seconds < 0) return "--";
  if (seconds === 0) return "完成";
  const h = Math.floor(seconds / 3600);
  const m = Math.floor((seconds % 3600) / 60);
  const s = seconds % 60;
  if (h > 0) return `${h}h ${m}m`;
  if (m > 0) return `${m}m ${s}s`;
  return `${s}s`;
}

export function formatUptime(seconds: number): string {
  const d = Math.floor(seconds / 86400);
  const h = Math.floor((seconds % 86400) / 3600);
  const m = Math.floor((seconds % 3600) / 60);
  if (d > 0) return `${d}天 ${h}小时`;
  if (h > 0) return `${h}小时 ${m}分`;
  return `${m}分钟`;
}

export function formatTimestamp(ts: number): string {
  if (!ts) return "-";
  const d = new Date(ts * 1000);
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}`;
}
