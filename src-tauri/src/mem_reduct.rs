use crate::system::app_data_dir;
use chrono::Local;
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;
use std::sync::OnceLock;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MemoryHistoryStore {
    pub total_freed_bytes: u64,
    pub logs: Vec<MemoryCleanResult>,
}

fn history_path() -> PathBuf {
    app_data_dir().join("memory_history.json")
}

fn history_store() -> &'static RwLock<MemoryHistoryStore> {
    static STORE: OnceLock<RwLock<MemoryHistoryStore>> = OnceLock::new();
    STORE.get_or_init(|| {
        let loaded = fs::read_to_string(history_path())
            .ok()
            .and_then(|s| serde_json::from_str::<MemoryHistoryStore>(&s).ok())
            .unwrap_or_default();
        RwLock::new(loaded)
    })
}

fn persist_history(store: &MemoryHistoryStore) {
    if let Ok(json) = serde_json::to_string_pretty(store) {
        let _ = fs::write(history_path(), json);
    }
}

pub fn get_memory_history() -> MemoryHistoryStore {
    history_store().read().clone()
}

pub fn clear_memory_history() {
    let mut guard = history_store().write();
    guard.total_freed_bytes = 0;
    guard.logs.clear();
    persist_history(&guard);
}

fn record_clean_result(res: &MemoryCleanResult) {
    let mut guard = history_store().write();
    guard.total_freed_bytes = guard
        .total_freed_bytes
        .saturating_add(res.freed_bytes.max(0) as u64);
    guard.logs.insert(0, res.clone());
    if guard.logs.len() > 30 {
        guard.logs.truncate(30);
    }
    persist_history(&guard);
}

fn record_process_trim(proc_name: &str, freed: u64) {
    if freed == 0 {
        return;
    }
    let snap = get_memory_snapshot();
    let entry = MemoryCleanResult {
        freed_bytes: freed as i64,
        before_used_bytes: snap.phys_used_bytes.saturating_add(freed),
        after_used_bytes: snap.phys_used_bytes,
        before_percent: if snap.phys_total_bytes > 0 {
            ((snap.phys_used_bytes.saturating_add(freed)) as f64 / snap.phys_total_bytes as f64)
                * 100.0
        } else {
            snap.phys_percent
        },
        after_percent: snap.phys_percent,
        executed_steps: vec![proc_name.to_string()],
        timestamp: Local::now().format("%m-%d %H:%M:%S").to_string(),
        used_kernel_api: false,
    };
    record_clean_result(&entry);
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MemorySnapshot {
    pub phys_total_bytes: u64,
    pub phys_used_bytes: u64,
    pub phys_free_bytes: u64,
    pub phys_percent: f64,
    pub page_total_bytes: u64,
    pub page_used_bytes: u64,
    pub page_percent: f64,
    pub system_cache_bytes: u64,
    pub kernel_paged_bytes: u64,
    pub kernel_nonpaged_bytes: u64,
    pub process_count: u32,
    pub thread_count: u32,
    pub handle_count: u32,
    pub is_elevated: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MemoryCleanOptions {
    pub working_sets: bool,
    pub system_file_cache: bool,
    pub standby_list: bool,
    pub standby_list_low: bool,
    pub modified_page_list: bool,
    pub combine_memory_lists: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MemoryCleanResult {
    pub freed_bytes: i64,
    pub before_used_bytes: u64,
    pub after_used_bytes: u64,
    pub before_percent: f64,
    pub after_percent: f64,
    pub executed_steps: Vec<String>,
    pub timestamp: String,
    pub used_kernel_api: bool,
}

#[cfg(windows)]
pub fn get_memory_snapshot() -> MemorySnapshot {
    use windows::Win32::System::ProcessStatus::{GetPerformanceInfo, PERFORMANCE_INFORMATION};
    use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};

    let mut ms = MEMORYSTATUSEX {
        dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    let _ = unsafe { GlobalMemoryStatusEx(&mut ms) };

    let phys_total = ms.ullTotalPhys;
    let phys_free = ms.ullAvailPhys;
    let phys_used = phys_total.saturating_sub(phys_free);
    let phys_pct = if phys_total > 0 {
        (phys_used as f64 / phys_total as f64) * 100.0
    } else {
        ms.dwMemoryLoad as f64
    };

    let mut pi = PERFORMANCE_INFORMATION {
        cb: std::mem::size_of::<PERFORMANCE_INFORMATION>() as u32,
        ..Default::default()
    };
    let mut page_total = ms.ullTotalPageFile;
    let mut page_used = ms.ullTotalPageFile.saturating_sub(ms.ullAvailPageFile);
    let mut system_cache = 0u64;
    let mut kernel_paged = 0u64;
    let mut kernel_nonpaged = 0u64;
    let mut process_count = 0u32;
    let mut thread_count = 0u32;
    let mut handle_count = 0u32;

    if unsafe { GetPerformanceInfo(&mut pi, pi.cb) }.is_ok() {
        let ps = pi.PageSize as u64;
        page_total = (pi.CommitLimit as u64).saturating_mul(ps);
        page_used = (pi.CommitTotal as u64).saturating_mul(ps);
        system_cache = (pi.SystemCache as u64).saturating_mul(ps);
        kernel_paged = (pi.KernelPaged as u64).saturating_mul(ps);
        kernel_nonpaged = (pi.KernelNonpaged as u64).saturating_mul(ps);
        process_count = pi.ProcessCount;
        thread_count = pi.ThreadCount;
        handle_count = pi.HandleCount;
    }

    let page_pct = if page_total > 0 {
        (page_used as f64 / page_total as f64) * 100.0
    } else {
        0.0
    };

    MemorySnapshot {
        phys_total_bytes: phys_total,
        phys_used_bytes: phys_used,
        phys_free_bytes: phys_free,
        phys_percent: phys_pct,
        page_total_bytes: page_total,
        page_used_bytes: page_used,
        page_percent: page_pct,
        system_cache_bytes: system_cache,
        kernel_paged_bytes: kernel_paged,
        kernel_nonpaged_bytes: kernel_nonpaged,
        process_count,
        thread_count,
        handle_count,
        is_elevated: crate::system::is_elevated(),
    }
}

#[cfg(not(windows))]
pub fn get_memory_snapshot() -> MemorySnapshot {
    MemorySnapshot {
        phys_total_bytes: 0,
        phys_used_bytes: 0,
        phys_free_bytes: 0,
        phys_percent: 0.0,
        page_total_bytes: 0,
        page_used_bytes: 0,
        page_percent: 0.0,
        system_cache_bytes: 0,
        kernel_paged_bytes: 0,
        kernel_nonpaged_bytes: 0,
        process_count: 0,
        thread_count: 0,
        handle_count: 0,
        is_elevated: false,
    }
}

#[cfg(windows)]
fn enable_privilege(priv_name: &str) -> bool {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{CloseHandle, HANDLE, LUID};
    use windows::Win32::Security::{
        AdjustTokenPrivileges, LookupPrivilegeValueW, SE_PRIVILEGE_ENABLED, TOKEN_ADJUST_PRIVILEGES,
        TOKEN_PRIVILEGES, TOKEN_QUERY,
    };
    use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    let wide: Vec<u16> = OsStr::new(priv_name).encode_wide().chain(Some(0)).collect();
    unsafe {
        let mut token = HANDLE::default();
        if OpenProcessToken(
            GetCurrentProcess(),
            TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY,
            &mut token,
        )
        .is_err()
        {
            return false;
        }
        let mut luid = LUID::default();
        let ok_lookup = LookupPrivilegeValueW(PCWSTR::null(), PCWSTR(wide.as_ptr()), &mut luid).is_ok();
        let mut ok_adj = false;
        if ok_lookup {
            let mut tp = TOKEN_PRIVILEGES {
                PrivilegeCount: 1,
                ..Default::default()
            };
            tp.Privileges[0].Luid = luid;
            tp.Privileges[0].Attributes = SE_PRIVILEGE_ENABLED;
            ok_adj = AdjustTokenPrivileges(token, false, Some(&tp), 0, None, None).is_ok();
        }
        let _ = CloseHandle(token);
        ok_adj
    }
}

#[cfg(windows)]
fn trim_accessible_process_working_sets() -> u32 {
    use rayon::prelude::*;
    use std::sync::atomic::{AtomicU32, Ordering};
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };
    use windows::Win32::System::ProcessStatus::EmptyWorkingSet;
    use windows::Win32::System::Threading::{
        OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SET_QUOTA,
    };

    let self_pid = std::process::id();
    let mut pids: Vec<u32> = Vec::with_capacity(256);

    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return 0;
        };
        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        if Process32FirstW(snap, &mut entry).is_ok() {
            loop {
                let pid = entry.th32ProcessID;
                let parent_pid = entry.th32ParentProcessID;
                if pid > 4 && pid != self_pid && parent_pid != self_pid {
                    let end = entry
                        .szExeFile
                        .iter()
                        .position(|&c| c == 0)
                        .unwrap_or(entry.szExeFile.len());
                    let name = String::from_utf16_lossy(&entry.szExeFile[..end]).to_ascii_lowercase();
                    // Skip desktop compositor, audio engine, and critical UI hosts to prevent page-fault stutter
                    let is_protected_ui = matches!(
                        name.as_str(),
                        "dwm.exe"
                            | "csrss.exe"
                            | "audiodg.exe"
                            | "omniforge.exe"
                            | "textinputhost.exe"
                    );
                    if !is_protected_ui {
                        pids.push(pid);
                    }
                }
                if Process32NextW(snap, &mut entry).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snap);
    }

    let trimmed = AtomicU32::new(0);
    pids.into_par_iter().for_each(|pid| unsafe {
        if let Ok(h) = OpenProcess(
            PROCESS_SET_QUOTA | PROCESS_QUERY_LIMITED_INFORMATION,
            false,
            pid,
        ) {
            if EmptyWorkingSet(h).is_ok() {
                trimmed.fetch_add(1, Ordering::Relaxed);
            }
            let _ = CloseHandle(h);
        }
    });
    trimmed.load(Ordering::Relaxed)
}

#[cfg(windows)]
#[link(name = "ntdll")]
extern "system" {
    fn NtSetSystemInformation(
        system_information_class: i32,
        system_information: *mut std::ffi::c_void,
        system_information_length: u32,
    ) -> i32;
}

#[cfg(windows)]
#[repr(C)]
struct SystemFileCacheInformation {
    current_size: usize,
    peak_size: usize,
    page_fault_count: u32,
    minimum_working_set: usize,
    maximum_working_set: usize,
    current_size_including_transition_in_pages: usize,
    peak_size_including_transition_in_pages: usize,
    transition_repurpose_count: u32,
    flags: u32,
}

#[cfg(windows)]
#[repr(C)]
struct MemoryCombineInformationEx {
    handle: isize,
    pages_combined: usize,
    flags: u64,
}

/// 纯 Rust 实现深度系统内存清理（NT Native SystemMemoryListInformation / FileCache / Combine）
#[cfg(windows)]
pub fn clean_memory(opts: &MemoryCleanOptions) -> MemoryCleanResult {
    const SYSTEM_FILE_CACHE_INFORMATION: i32 = 21;
    const SYSTEM_MEMORY_LIST_INFORMATION: i32 = 80;
    const SYSTEM_COMBINE_PHYSICAL_MEMORY_INFORMATION: i32 = 130;

    const MEMORY_EMPTY_WORKING_SETS: i32 = 2;
    const MEMORY_FLUSH_MODIFIED_LIST: i32 = 3;
    const MEMORY_PURGE_STANDBY_LIST: i32 = 4;
    const MEMORY_PURGE_LOW_PRIORITY_STANDBY_LIST: i32 = 5;

    let before = get_memory_snapshot();
    let mut executed = Vec::new();
    let mut used_kernel_api = false;

    // Run memory clean at BELOW_NORMAL thread priority so foreground UI & DWM never hitch
    let prev_prio = unsafe {
        use windows::Win32::System::Threading::{
            GetCurrentThread, GetThreadPriority, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL,
        };
        let cur = GetCurrentThread();
        let prev = GetThreadPriority(cur);
        let _ = SetThreadPriority(cur, THREAD_PRIORITY_BELOW_NORMAL);
        prev
    };

    let _ = enable_privilege("SeProfileSingleProcessPrivilege");
    let _ = enable_privilege("SeIncreaseQuotaPrivilege");
    let _ = enable_privilege("SeDebugPrivilege");

    // 1. Working Sets: parallel per-process trim excluding dwm/audio/OmniForge UI (zero foreground page-fault storm)
    //    Falls back to NT global empty only if per-process trim touched 0 processes.
    if opts.working_sets {
        let trimmed = trim_accessible_process_working_sets();
        if trimmed > 0 {
            used_kernel_api = true;
            executed.push(format!("工作集 ({} 进程)", trimmed));
        } else {
            let mut cmd = MEMORY_EMPTY_WORKING_SETS;
            let status = unsafe {
                NtSetSystemInformation(
                    SYSTEM_MEMORY_LIST_INFORMATION,
                    (&mut cmd as *mut i32).cast(),
                    std::mem::size_of::<i32>() as u32,
                )
            };
            if status == 0 {
                used_kernel_api = true;
                executed.push("工作集".into());
            }
        }
    }

    // 2. System File Cache
    if opts.system_file_cache {
        let mut sfci = SystemFileCacheInformation {
            current_size: 0,
            peak_size: 0,
            page_fault_count: 0,
            minimum_working_set: usize::MAX,
            maximum_working_set: usize::MAX,
            current_size_including_transition_in_pages: 0,
            peak_size_including_transition_in_pages: 0,
            transition_repurpose_count: 0,
            flags: 0,
        };
        let status = unsafe {
            NtSetSystemInformation(
                SYSTEM_FILE_CACHE_INFORMATION,
                (&mut sfci as *mut SystemFileCacheInformation).cast(),
                std::mem::size_of::<SystemFileCacheInformation>() as u32,
            )
        };
        if status == 0 {
            used_kernel_api = true;
            executed.push("系统文件缓存".into());
        }
    }

    // 3. Modified Page List
    if opts.modified_page_list {
        let mut cmd = MEMORY_FLUSH_MODIFIED_LIST;
        let status = unsafe {
            NtSetSystemInformation(
                SYSTEM_MEMORY_LIST_INFORMATION,
                (&mut cmd as *mut i32).cast(),
                std::mem::size_of::<i32>() as u32,
            )
        };
        if status == 0 {
            used_kernel_api = true;
            executed.push("已修改页列表".into());
        }
    }

    // 4. Standby List (Full or Low Priority)
    if opts.standby_list {
        let mut cmd = MEMORY_PURGE_STANDBY_LIST;
        let status = unsafe {
            NtSetSystemInformation(
                SYSTEM_MEMORY_LIST_INFORMATION,
                (&mut cmd as *mut i32).cast(),
                std::mem::size_of::<i32>() as u32,
            )
        };
        if status == 0 {
            used_kernel_api = true;
            executed.push("备用内存列表".into());
        }
    } else if opts.standby_list_low {
        let mut cmd = MEMORY_PURGE_LOW_PRIORITY_STANDBY_LIST;
        let status = unsafe {
            NtSetSystemInformation(
                SYSTEM_MEMORY_LIST_INFORMATION,
                (&mut cmd as *mut i32).cast(),
                std::mem::size_of::<i32>() as u32,
            )
        };
        if status == 0 {
            used_kernel_api = true;
            executed.push("低优先级备用列表".into());
        }
    }

    // 5. Combine Physical Memory Lists (Win10/11 page deduplication)
    if opts.combine_memory_lists {
        let mut combine = MemoryCombineInformationEx {
            handle: 0,
            pages_combined: 0,
            flags: 0,
        };
        let status = unsafe {
            NtSetSystemInformation(
                SYSTEM_COMBINE_PHYSICAL_MEMORY_INFORMATION,
                (&mut combine as *mut MemoryCombineInformationEx).cast(),
                std::mem::size_of::<MemoryCombineInformationEx>() as u32,
            )
        };
        if status == 0 {
            used_kernel_api = true;
            executed.push("内存页合并".into());
        }
    }

    // Restore thread priority immediately
    unsafe {
        use windows::Win32::System::Threading::{
            GetCurrentThread, SetThreadPriority, THREAD_PRIORITY,
        };
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY(prev_prio));
    }

    // Minimal settle delay for Windows MM counters
    std::thread::sleep(std::time::Duration::from_millis(35));
    let after = get_memory_snapshot();
    let freed = (before.phys_used_bytes as i64) - (after.phys_used_bytes as i64);

    let result = MemoryCleanResult {
        freed_bytes: freed.max(0),
        before_used_bytes: before.phys_used_bytes,
        after_used_bytes: after.phys_used_bytes,
        before_percent: before.phys_percent,
        after_percent: after.phys_percent,
        executed_steps: executed,
        timestamp: Local::now().format("%m-%d %H:%M:%S").to_string(),
        used_kernel_api,
    };
    record_clean_result(&result);
    result
}

#[cfg(not(windows))]
pub fn clean_memory(_opts: &MemoryCleanOptions) -> MemoryCleanResult {
    MemoryCleanResult {
        freed_bytes: 0,
        before_used_bytes: 0,
        after_used_bytes: 0,
        before_percent: 0.0,
        after_percent: 0.0,
        executed_steps: Vec::new(),
        timestamp: Local::now().format("%H:%M:%S").to_string(),
        used_kernel_api: false,
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProcessMemoryItem {
    pub pid: u32,
    pub name: String,
    pub working_set_bytes: u64,
    pub private_bytes: u64,
}

#[cfg(windows)]
pub fn list_top_memory_processes(limit: usize) -> Vec<ProcessMemoryItem> {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };
    use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX};
    use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};

    let mut list = Vec::new();
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return list;
        };
        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        if Process32FirstW(snap, &mut entry).is_ok() {
            loop {
                let pid = entry.th32ProcessID;
                if pid > 4 {
                    if let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
                        let mut pmc = PROCESS_MEMORY_COUNTERS_EX {
                            cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
                            ..Default::default()
                        };
                        let ok = GetProcessMemoryInfo(
                            h,
                            (&mut pmc as *mut PROCESS_MEMORY_COUNTERS_EX).cast(),
                            pmc.cb,
                        )
                        .is_ok();
                        let _ = CloseHandle(h);
                        if ok && pmc.WorkingSetSize > 0 {
                            let len = entry
                                .szExeFile
                                .iter()
                                .position(|&c| c == 0)
                                .unwrap_or(entry.szExeFile.len());
                            let name = String::from_utf16_lossy(&entry.szExeFile[..len]);
                            list.push(ProcessMemoryItem {
                                pid,
                                name,
                                working_set_bytes: pmc.WorkingSetSize as u64,
                                private_bytes: pmc.PrivateUsage as u64,
                            });
                        }
                    }
                }
                if Process32NextW(snap, &mut entry).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snap);
    }

    list.sort_by(|a, b| b.working_set_bytes.cmp(&a.working_set_bytes));
    list.truncate(limit.clamp(1, 30));
    list
}

#[cfg(not(windows))]
pub fn list_top_memory_processes(_limit: usize) -> Vec<ProcessMemoryItem> {
    Vec::new()
}

#[cfg(windows)]
pub fn trim_single_process(pid: u32, proc_name: Option<&str>) -> Result<u64, String> {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::ProcessStatus::{
        EmptyWorkingSet, GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX,
    };
    use windows::Win32::System::Threading::{
        OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SET_QUOTA,
    };

    unsafe {
        let h = OpenProcess(
            PROCESS_SET_QUOTA | PROCESS_QUERY_LIMITED_INFORMATION,
            false,
            pid,
        )
        .map_err(|_| "无权释放该进程工作集（可能需要管理员权限）".to_string())?;

        let mut before = PROCESS_MEMORY_COUNTERS_EX {
            cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
            ..Default::default()
        };
        let _ = GetProcessMemoryInfo(h, (&mut before as *mut PROCESS_MEMORY_COUNTERS_EX).cast(), before.cb);

        let res = EmptyWorkingSet(h);

        let mut after = PROCESS_MEMORY_COUNTERS_EX {
            cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
            ..Default::default()
        };
        let _ = GetProcessMemoryInfo(h, (&mut after as *mut PROCESS_MEMORY_COUNTERS_EX).cast(), after.cb);
        let _ = CloseHandle(h);

        res.map_err(|e| format!("释放失败: {e}"))?;
        let freed = (before.WorkingSetSize as u64).saturating_sub(after.WorkingSetSize as u64);
        if let Some(name) = proc_name {
            record_process_trim(name, freed);
        }
        Ok(freed)
    }
}

#[cfg(not(windows))]
pub fn trim_single_process(_pid: u32, _proc_name: Option<&str>) -> Result<u64, String> {
    Err("仅支持 Windows".into())
}
