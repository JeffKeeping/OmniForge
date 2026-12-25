use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DriveInfo {
    pub letter: String,
    pub root: String,
    pub label: String,
    pub fs_type: String,
    pub drive_type: String,
    pub total_bytes: u64,
    pub free_bytes: u64,
    pub used_bytes: u64,
    pub used_percent: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SystemOverview {
    pub os_name: String,
    pub os_version: String,
    pub arch: String,
    pub cpu_cores: usize,
    pub is_elevated: bool,
    pub app_data_dir: String,
    pub default_download_dir: String,
    pub drives: Vec<DriveInfo>,
    pub total_disk_bytes: u64,
    pub free_disk_bytes: u64,
}

pub fn app_data_dir() -> PathBuf {
    let base = dirs::data_local_dir().unwrap_or_else(|| PathBuf::from("."));
    let dir = base.join("OmniForge");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

pub fn default_download_dir() -> PathBuf {
    let dir = dirs::download_dir()
        .unwrap_or_else(|| app_data_dir().join("Downloads"))
        .join("OmniForge");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

#[cfg(windows)]
pub fn is_elevated() -> bool {
    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::Security::{
        GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY,
    };
    use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    unsafe {
        let mut token = HANDLE::default();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_err() {
            return false;
        }
        let mut elevation = TOKEN_ELEVATION::default();
        let mut size = 0u32;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            Some((&mut elevation as *mut TOKEN_ELEVATION).cast()),
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut size,
        )
        .is_ok();
        let _ = CloseHandle(token);
        ok && elevation.TokenIsElevated != 0
    }
}

#[cfg(not(windows))]
pub fn is_elevated() -> bool {
    false
}

#[cfg(windows)]
pub fn relaunch_as_admin() -> Result<(), String> {
    launch_self_elevated_with_arg(None)
}

#[cfg(windows)]
pub fn launch_self_elevated_with_arg(arg: Option<&str>) -> Result<(), String> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    let exe = std::env::current_exe().map_err(|e| format!("无法获取当前程序路径: {e}"))?;
    let verb: Vec<u16> = OsStr::new("runas").encode_wide().chain(Some(0)).collect();
    let file: Vec<u16> = exe.as_os_str().encode_wide().chain(Some(0)).collect();
    let params_w: Vec<u16> = arg
        .map(|a| OsStr::new(a).encode_wide().chain(Some(0)).collect())
        .unwrap_or_default();
    unsafe {
        let res = ShellExecuteW(
            None,
            PCWSTR(verb.as_ptr()),
            PCWSTR(file.as_ptr()),
            if params_w.is_empty() {
                PCWSTR::null()
            } else {
                PCWSTR(params_w.as_ptr())
            },
            PCWSTR::null(),
            SW_SHOWNORMAL,
        );
        if res.0 as isize <= 32 {
            return Err("提权启动被取消或失败".to_string());
        }
    }
    Ok(())
}

#[cfg(not(windows))]
pub fn relaunch_as_admin() -> Result<(), String> {
    Err("仅支持 Windows 平台".to_string())
}

#[cfg(not(windows))]
pub fn launch_self_elevated_with_arg(_arg: Option<&str>) -> Result<(), String> {
    Err("仅支持 Windows 平台".to_string())
}

const SKIP_UAC_TASK_NAME: &str = "OmniForge_SkipUAC";

fn skip_uac_flag_path() -> PathBuf {
    app_data_dir().join("skip_uac.flag")
}

#[cfg(windows)]
fn current_user_sid_string() -> Option<String> {
    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::Security::{GetTokenInformation, TokenUser, SID, TOKEN_QUERY, TOKEN_USER};
    use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    unsafe {
        let mut token = HANDLE::default();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_err() {
            return None;
        }
        let mut needed = 0u32;
        let _ = GetTokenInformation(token, TokenUser, None, 0, &mut needed);
        if needed == 0 {
            let _ = CloseHandle(token);
            return None;
        }
        let mut buf = vec![0u8; needed as usize];
        let ok = GetTokenInformation(
            token,
            TokenUser,
            Some(buf.as_mut_ptr().cast()),
            needed,
            &mut needed,
        )
        .is_ok();
        let _ = CloseHandle(token);
        if !ok {
            return None;
        }
        let tu = &*(buf.as_ptr() as *const TOKEN_USER);
        let sid_ptr = tu.User.Sid.0 as *const SID;
        if sid_ptr.is_null() {
            return None;
        }
        let sid = &*sid_ptr;
        let mut authority: u64 = 0;
        for b in sid.IdentifierAuthority.Value {
            authority = (authority << 8) | (b as u64);
        }
        let sub_count = sid.SubAuthorityCount as usize;
        let subs = std::slice::from_raw_parts(sid.SubAuthority.as_ptr(), sub_count);
        let mut out = format!("S-{}-{}", sid.Revision, authority);
        for &sub in subs {
            out.push('-');
            out.push_str(&sub.to_string());
        }
        Some(out)
    }
}

fn xml_escape(input: &str) -> String {
    input
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

/// Registers an elevated Windows Scheduled Task (`OmniForge_SkipUAC`) for the current user
/// so future launches automatically run as Administrator with zero UAC prompts (even on battery).
#[cfg(windows)]
pub fn install_skip_uac_task() -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x08000000;

    if !is_elevated() {
        return Err("创建永久免 UAC 授权需要管理员权限".into());
    }
    let exe = std::env::current_exe().map_err(|e| format!("无法获取程序路径: {e}"))?;
    let exe_str = exe.to_string_lossy().to_string();
    let user_id = current_user_sid_string()
        .or_else(|| std::env::var("USERNAME").ok())
        .ok_or_else(|| "无法获取当前用户标识".to_string())?;

    let xml = format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo>
    <Description>OmniForge elevated startup without UAC prompt</Description>
  </RegistrationInfo>
  <Principals>
    <Principal id="Author">
      <UserId>{uid}</UserId>
      <LogonType>InteractiveToken</LogonType>
      <RunLevel>HighestAvailable</RunLevel>
    </Principal>
  </Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <AllowHardTerminate>true</AllowHardTerminate>
    <StartWhenAvailable>false</StartWhenAvailable>
    <RunOnlyIfNetworkAvailable>false</RunOnlyIfNetworkAvailable>
    <AllowStartOnDemand>true</AllowStartOnDemand>
    <Enabled>true</Enabled>
    <Hidden>false</Hidden>
    <RunOnlyIfIdle>false</RunOnlyIfIdle>
    <WakeToRun>false</WakeToRun>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <Priority>7</Priority>
  </Settings>
  <Actions Context="Author">
    <Exec>
      <Command>{cmd}</Command>
      <Arguments>--elevated-launch</Arguments>
    </Exec>
  </Actions>
</Task>"#,
        uid = xml_escape(&user_id),
        cmd = xml_escape(&exe_str),
    );

    let tmp_xml = std::env::temp_dir().join(format!("omniforge_skipuac_{}.xml", std::process::id()));
    let mut utf16_bytes = Vec::with_capacity(2 + xml.len() * 2);
    utf16_bytes.extend_from_slice(&[0xFF, 0xFE]); // UTF-16LE BOM required by Task Scheduler XML
    for unit in xml.encode_utf16() {
        utf16_bytes.extend_from_slice(&unit.to_le_bytes());
    }
    std::fs::write(&tmp_xml, &utf16_bytes).map_err(|e| format!("写入任务配置失败: {e}"))?;

    let output = Command::new("schtasks.exe")
        .args([
            "/Create",
            "/TN",
            SKIP_UAC_TASK_NAME,
            "/XML",
            &tmp_xml.to_string_lossy(),
            "/F",
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .output();
    let _ = std::fs::remove_file(&tmp_xml);

    let output = output.map_err(|e| format!("调用任务计划程序失败: {e}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(if stderr.is_empty() {
            "注册免 UAC 计划任务失败".into()
        } else {
            format!("注册免 UAC 计划任务失败: {stderr}")
        });
    }

    let _ = std::fs::write(skip_uac_flag_path(), &exe_str);
    Ok(())
}

#[cfg(not(windows))]
pub fn install_skip_uac_task() -> Result<(), String> {
    Err("仅支持 Windows 平台".into())
}

#[cfg(windows)]
pub fn uninstall_skip_uac_task() -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x08000000;

    let _ = std::fs::remove_file(skip_uac_flag_path());
    let output = Command::new("schtasks.exe")
        .args(["/Delete", "/TN", SKIP_UAC_TASK_NAME, "/F"])
        .creation_flags(CREATE_NO_WINDOW)
        .output();
    if let Ok(out) = output {
        if !out.status.success() && !is_elevated() {
            return Err("取消永久授权需要管理员权限".into());
        }
    }
    Ok(())
}

#[cfg(not(windows))]
pub fn uninstall_skip_uac_task() -> Result<(), String> {
    Ok(())
}

/// Checks if permanent Skip-UAC elevation is active for the current executable path.
#[cfg(windows)]
pub fn is_skip_uac_enabled() -> bool {
    let Ok(recorded) = std::fs::read_to_string(skip_uac_flag_path()) else {
        return false;
    };
    let Ok(cur) = std::env::current_exe() else {
        return false;
    };
    recorded
        .trim()
        .eq_ignore_ascii_case(&cur.to_string_lossy())
}

#[cfg(not(windows))]
pub fn is_skip_uac_enabled() -> bool {
    false
}

/// Early startup router (called before creating any window):
/// - Handles `--install-skip-uac` / `--uninstall-skip-uac` flags.
/// - If non-elevated AND Skip-UAC is enabled for this exe, triggers the scheduled task silently
///   (zero UAC prompt!) and returns `true` so the non-elevated stub exits immediately.
#[cfg(windows)]
pub fn route_permanent_admin_on_startup() -> bool {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x08000000;

    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--install-skip-uac") {
        if is_elevated() {
            let _ = install_skip_uac_task();
        }
        return false;
    }
    if args.iter().any(|a| a == "--uninstall-skip-uac") {
        let _ = uninstall_skip_uac_task();
        return false;
    }
    if is_elevated()
        || args.iter().any(|a| a == "--elevated-launch" || a == "--no-elevate")
        || !is_skip_uac_enabled()
    {
        return false;
    }

    match Command::new("schtasks.exe")
        .args(["/Run", "/TN", SKIP_UAC_TASK_NAME])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
    {
        Ok(out) if out.status.success() => true,
        _ => {
            // Task missing/broken externally -> clean stale flag and continue normal launch
            let _ = std::fs::remove_file(skip_uac_flag_path());
            false
        }
    }
}

#[cfg(not(windows))]
pub fn route_permanent_admin_on_startup() -> bool {
    false
}

/// Process-wide Windows single-instance mutex + instant loopback wake bridge.
/// Guarantees at most ONE OmniForge process and ONE system tray icon exist at any time.
pub struct SingleInstanceGuard {
    #[cfg(windows)]
    mutex_handle: isize,
}

impl SingleInstanceGuard {
    pub fn release(&mut self) {
        let _ = std::fs::remove_file(instance_port_path());
        #[cfg(windows)]
        if self.mutex_handle != 0 {
            unsafe {
                let _ = windows::Win32::Foundation::CloseHandle(
                    windows::Win32::Foundation::HANDLE(self.mutex_handle as *mut std::ffi::c_void),
                );
            }
            self.mutex_handle = 0;
        }
    }
}

impl Drop for SingleInstanceGuard {
    fn drop(&mut self) {
        self.release();
    }
}

fn instance_port_path() -> PathBuf {
    app_data_dir().join("instance.port")
}

pub fn notify_existing_instance_to_show() -> bool {
    use std::io::Write;
    use std::net::{SocketAddr, TcpStream};
    use std::time::Duration;

    let Ok(raw) = std::fs::read_to_string(instance_port_path()) else {
        return false;
    };
    let Ok(port) = raw.trim().parse::<u16>() else {
        return false;
    };
    let addr: SocketAddr = ([127, 0, 0, 1], port).into();
    if let Ok(mut stream) = TcpStream::connect_timeout(&addr, Duration::from_millis(300)) {
        let _ = stream.write_all(b"SHOW\n");
        let _ = stream.flush();
        return true;
    }
    false
}

pub fn start_wake_listener<F>(on_wake: F)
where
    F: Fn() + Send + 'static,
{
    use std::io::Read;
    use std::net::TcpListener;

    if let Ok(listener) = TcpListener::bind(("127.0.0.1", 0)) {
        if let Ok(addr) = listener.local_addr() {
            let _ = std::fs::write(instance_port_path(), addr.port().to_string());
        }
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let mut s = stream;
                let mut buf = [0u8; 16];
                let _ = s.read(&mut buf);
                on_wake();
            }
        });
    }
}

/// Attempts to acquire the single-instance mutex.
/// Returns `Some(guard)` if this process is the primary instance, or `None` if an existing
/// instance is already running (after signalling it to show its main window).
pub fn acquire_single_instance(wait_for_handoff: bool) -> Option<SingleInstanceGuard> {
    acquire_named_mutex("Local\\OmniForge_SingleInstance_Mutex_v1", wait_for_handoff, true)
}

#[cfg(windows)]
pub fn acquire_named_mutex(
    mutex_name: &str,
    wait_for_handoff: bool,
    notify_on_busy: bool,
) -> Option<SingleInstanceGuard> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{
        CloseHandle, GetLastError, ERROR_ACCESS_DENIED, ERROR_ALREADY_EXISTS,
    };
    use windows::Win32::System::Threading::CreateMutexW;

    let name: Vec<u16> = OsStr::new(mutex_name)
        .encode_wide()
        .chain(Some(0))
        .collect();

    let attempts = if wait_for_handoff { 25 } else { 1 };
    for i in 0..attempts {
        unsafe {
            match CreateMutexW(None, false, PCWSTR(name.as_ptr())) {
                Ok(handle) => {
                    let err = GetLastError();
                    if err == ERROR_ALREADY_EXISTS {
                        let _ = CloseHandle(handle);
                    } else {
                        return Some(SingleInstanceGuard {
                            mutex_handle: handle.0 as isize,
                        });
                    }
                }
                Err(e) => {
                    // ERROR_ACCESS_DENIED means an elevated instance already owns the mutex
                    let code = e.code().0 as u32 & 0xFFFF;
                    if code != ERROR_ACCESS_DENIED.0 && code != ERROR_ALREADY_EXISTS.0 {
                        // Unexpected error — don't block startup
                        return Some(SingleInstanceGuard { mutex_handle: 0 });
                    }
                }
            }
        }
        if i + 1 < attempts {
            std::thread::sleep(std::time::Duration::from_millis(80));
        }
    }

    if notify_on_busy {
        let _ = notify_existing_instance_to_show();
    }
    None
}

#[cfg(not(windows))]
pub fn acquire_named_mutex(
    _mutex_name: &str,
    _wait_for_handoff: bool,
    _notify_on_busy: bool,
) -> Option<SingleInstanceGuard> {
    Some(SingleInstanceGuard {})
}

#[cfg(windows)]
pub fn force_foreground_window(hwnd_raw: isize) {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{
        AllowSetForegroundWindow, SetForegroundWindow, ShowWindow, ASFW_ANY, SW_SHOW,
    };
    unsafe {
        let hwnd = HWND(hwnd_raw as *mut std::ffi::c_void);
        let _ = AllowSetForegroundWindow(ASFW_ANY);
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
    }
}

#[cfg(not(windows))]
pub fn force_foreground_window(_hwnd_raw: isize) {}

#[cfg(windows)]
pub fn list_drives() -> Vec<DriveInfo> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::Storage::FileSystem::{
        GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives, GetVolumeInformationW,
    };

    let mask = unsafe { GetLogicalDrives() };
    let mut out = Vec::new();
    for i in 0..26u8 {
        if (mask & (1 << i)) == 0 {
            continue;
        }
        let letter = (b'A' + i) as char;
        let root = format!("{}:\\", letter);
        let wide: Vec<u16> = OsStr::new(&root).encode_wide().chain(Some(0)).collect();
        let dtype_code = unsafe { GetDriveTypeW(PCWSTR(wide.as_ptr())) };
        let drive_type = match dtype_code {
            2 => "Removable",
            3 => "Fixed",
            4 => "Network",
            5 => "CD-ROM",
            6 => "RAMDisk",
            _ => continue,
        };
        if dtype_code == 5 {
            continue;
        }

        let mut vol_name = [0u16; 260];
        let mut fs_name = [0u16; 64];
        let ok_vol = unsafe {
            GetVolumeInformationW(
                PCWSTR(wide.as_ptr()),
                Some(&mut vol_name),
                None,
                None,
                None,
                Some(&mut fs_name),
            )
            .is_ok()
        };
        let label = if ok_vol {
            let len = vol_name.iter().position(|&c| c == 0).unwrap_or(0);
            String::from_utf16_lossy(&vol_name[..len])
        } else {
            String::new()
        };
        let fs_type = if ok_vol {
            let len = fs_name.iter().position(|&c| c == 0).unwrap_or(0);
            String::from_utf16_lossy(&fs_name[..len])
        } else {
            "Unknown".to_string()
        };

        let mut free_avail = 0u64;
        let mut total_bytes = 0u64;
        let mut total_free = 0u64;
        let ok_space = unsafe {
            GetDiskFreeSpaceExW(
                PCWSTR(wide.as_ptr()),
                Some(&mut free_avail),
                Some(&mut total_bytes),
                Some(&mut total_free),
            )
            .is_ok()
        };
        if !ok_space || total_bytes == 0 {
            continue;
        }
        let used_bytes = total_bytes.saturating_sub(total_free);
        let used_percent = (used_bytes as f64 / total_bytes as f64) * 100.0;

        out.push(DriveInfo {
            letter: letter.to_string(),
            root,
            label: if label.is_empty() {
                "本地磁盘".to_string()
            } else {
                label
            },
            fs_type,
            drive_type: drive_type.to_string(),
            total_bytes,
            free_bytes: total_free,
            used_bytes,
            used_percent,
        });
    }
    out
}

#[cfg(not(windows))]
pub fn list_drives() -> Vec<DriveInfo> {
    Vec::new()
}

pub fn get_system_overview() -> SystemOverview {
    let drives = list_drives();
    let total_disk_bytes = drives.iter().map(|d| d.total_bytes).sum();
    let free_disk_bytes = drives.iter().map(|d| d.free_bytes).sum();

    let (os_name, os_version) = read_windows_version();
    SystemOverview {
        os_name,
        os_version,
        arch: std::env::consts::ARCH.to_string(),
        cpu_cores: std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(4),
        is_elevated: is_elevated(),
        app_data_dir: app_data_dir().to_string_lossy().to_string(),
        default_download_dir: default_download_dir().to_string_lossy().to_string(),
        drives,
        total_disk_bytes,
        free_disk_bytes,
    }
}

fn read_windows_version() -> (String, String) {
    let product = read_registry_sz(
        r"HKEY_LOCAL_MACHINE\SOFTWARE\Microsoft\Windows NT\CurrentVersion",
        "ProductName",
    )
    .unwrap_or_else(|| "Windows".to_string());
    let display = read_registry_sz(
        r"HKEY_LOCAL_MACHINE\SOFTWARE\Microsoft\Windows NT\CurrentVersion",
        "DisplayVersion",
    )
    .unwrap_or_default();
    let build = read_registry_sz(
        r"HKEY_LOCAL_MACHINE\SOFTWARE\Microsoft\Windows NT\CurrentVersion",
        "CurrentBuildNumber",
    )
    .unwrap_or_default();
    let build_num: u32 = build.parse().unwrap_or(0);
    let fixed_product = if build_num >= 22000 {
        product.replace("Windows 10", "Windows 11")
    } else {
        product
    };
    let ver = if display.is_empty() {
        format!("Build {}", build)
    } else {
        format!("{} (Build {})", display, build)
    };
    (fixed_product, ver)
}

#[cfg(windows)]
pub fn read_registry_sz(full_key: &str, value_name: &str) -> Option<String> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::System::Registry::{
        RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CLASSES_ROOT, HKEY_CURRENT_USER,
        HKEY_LOCAL_MACHINE, HKEY_USERS, KEY_READ, REG_EXPAND_SZ, REG_SZ, REG_VALUE_TYPE,
    };

    let normalized = full_key.trim().replace('/', "\\");
    let (root_str, subkey) = normalized.split_once('\\')?;
    let root_hkey: HKEY = match root_str.to_uppercase().as_str() {
        "HKEY_LOCAL_MACHINE" | "HKLM" => HKEY_LOCAL_MACHINE,
        "HKEY_CURRENT_USER" | "HKCU" => HKEY_CURRENT_USER,
        "HKEY_CLASSES_ROOT" | "HKCR" => HKEY_CLASSES_ROOT,
        "HKEY_USERS" | "HKU" => HKEY_USERS,
        _ => return None,
    };

    let sub_wide: Vec<u16> = OsStr::new(subkey).encode_wide().chain(Some(0)).collect();
    let val_wide: Vec<u16> = OsStr::new(value_name)
        .encode_wide()
        .chain(Some(0))
        .collect();

    unsafe {
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(root_hkey, PCWSTR(sub_wide.as_ptr()), 0, KEY_READ, &mut hkey).is_err() {
            return None;
        }
        let mut rtype = REG_VALUE_TYPE::default();
        let mut size = 0u32;
        let query_sz = RegQueryValueExW(
            hkey,
            PCWSTR(val_wide.as_ptr()),
            None,
            Some(&mut rtype),
            None,
            Some(&mut size),
        );
        if query_sz.is_err() || size == 0 {
            let _ = RegCloseKey(hkey);
            return None;
        }
        let mut buf = vec![0u8; size as usize];
        let ok = RegQueryValueExW(
            hkey,
            PCWSTR(val_wide.as_ptr()),
            None,
            Some(&mut rtype),
            Some(buf.as_mut_ptr()),
            Some(&mut size),
        )
        .is_ok();
        let _ = RegCloseKey(hkey);
        if !ok {
            return None;
        }
        if rtype == REG_SZ || rtype == REG_EXPAND_SZ {
            let u16s: Vec<u16> = buf
                .chunks_exact(2)
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .collect();
            let end = u16s.iter().position(|&c| c == 0).unwrap_or(u16s.len());
            let raw = String::from_utf16_lossy(&u16s[..end]);
            return Some(expand_env_vars(&raw));
        }
        None
    }
}

#[cfg(not(windows))]
pub fn read_registry_sz(_full_key: &str, _value_name: &str) -> Option<String> {
    None
}

pub fn expand_env_vars(input: &str) -> String {
    let mut out = input.to_string();
    let sys_drive = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".to_string());
    let sys_root = std::env::var("SystemRoot").unwrap_or_else(|_| format!("{}\\Windows", sys_drive));
    let program_data =
        std::env::var("ProgramData").unwrap_or_else(|_| format!("{}\\ProgramData", sys_drive));
    let program_files =
        std::env::var("ProgramFiles").unwrap_or_else(|_| format!("{}\\Program Files", sys_drive));
    let program_files_x86 = std::env::var("ProgramFiles(x86)")
        .unwrap_or_else(|_| format!("{}\\Program Files (x86)", sys_drive));
    let temp = std::env::var("TEMP").unwrap_or_else(|_| std::env::temp_dir().to_string_lossy().to_string());
    let local_app = std::env::var("LOCALAPPDATA").unwrap_or_default();
    let app_data = std::env::var("APPDATA").unwrap_or_default();
    let user_profile = std::env::var("USERPROFILE").unwrap_or_default();

    let pairs = [
        ("%SystemDrive%", sys_drive.as_str()),
        ("%SystemRoot%", sys_root.as_str()),
        ("%WinDir%", sys_root.as_str()),
        ("%System%", &format!("{}\\System32", sys_root)),
        ("%ProgramData%", program_data.as_str()),
        ("%ProgramFiles%", program_files.as_str()),
        ("%ProgramFiles(x86)%", program_files_x86.as_str()),
        ("%Temp%", temp.as_str()),
        ("%TMP%", temp.as_str()),
        ("%LocalAppData%", local_app.as_str()),
        ("%AppData%", app_data.as_str()),
        ("%UserProfile%", user_profile.as_str()),
    ];

    for (k, v) in pairs {
        if !v.is_empty() {
            // Case-insensitive replacement
            let lower_k = k.to_lowercase();
            loop {
                let lower_out = out.to_lowercase();
                if let Some(pos) = lower_out.find(&lower_k) {
                    out.replace_range(pos..pos + k.len(), v);
                } else {
                    break;
                }
            }
        }
    }
    out
}

pub fn open_in_explorer(path: &str) -> Result<(), String> {
    let p = Path::new(path);
    if !p.exists() {
        return Err(format!("路径不存在: {}", path));
    }
    #[cfg(windows)]
    {
        if p.is_dir() {
            Command::new("explorer.exe")
                .arg(path)
                .spawn()
                .map_err(|e| e.to_string())?;
        } else {
            Command::new("explorer.exe")
                .args(["/select,", path])
                .spawn()
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    }
    #[cfg(not(windows))]
    {
        Err("仅支持 Windows".to_string())
    }
}

pub fn open_file_default(path: &str) -> Result<(), String> {
    let p = Path::new(path);
    if !p.exists() {
        return Err(format!("文件不存在: {}", path));
    }
    #[cfg(windows)]
    {
        use std::ffi::OsStr;
        use std::os::windows::ffi::OsStrExt;
        use windows::core::PCWSTR;
        use windows::Win32::UI::Shell::ShellExecuteW;
        use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

        let op: Vec<u16> = OsStr::new("open").encode_wide().chain(Some(0)).collect();
        let file: Vec<u16> = OsStr::new(path).encode_wide().chain(Some(0)).collect();
        unsafe {
            let res = ShellExecuteW(
                None,
                PCWSTR(op.as_ptr()),
                PCWSTR(file.as_ptr()),
                PCWSTR::null(),
                PCWSTR::null(),
                SW_SHOWNORMAL,
            );
            if res.0 as isize <= 32 {
                return Err(format!("打开失败 (code={})", res.0 as isize));
            }
        }
        Ok(())
    }
    #[cfg(not(windows))]
    {
        Err("仅支持 Windows".to_string())
    }
}

#[cfg(windows)]
pub fn read_clipboard_text() -> Option<String> {
    use windows::Win32::System::DataExchange::{
        CloseClipboard, GetClipboardData, OpenClipboard,
    };
    use windows::Win32::System::Memory::{GlobalLock, GlobalUnlock};
    const CF_UNICODETEXT: u32 = 13;

    unsafe {
        if OpenClipboard(None).is_err() {
            return None;
        }
        let result = (|| {
            let handle = GetClipboardData(CF_UNICODETEXT).ok()?;
            let ptr = GlobalLock(windows::Win32::Foundation::HGLOBAL(handle.0)) as *const u16;
            if ptr.is_null() {
                return None;
            }
            let mut len = 0usize;
            while len < 4096 && *ptr.add(len) != 0 {
                len += 1;
            }
            let slice = std::slice::from_raw_parts(ptr, len);
            let s = String::from_utf16_lossy(slice);
            let _ = GlobalUnlock(windows::Win32::Foundation::HGLOBAL(handle.0));
            Some(s)
        })();
        let _ = CloseClipboard();
        result
    }
}

#[cfg(not(windows))]
pub fn read_clipboard_text() -> Option<String> {
    None
}

#[cfg(windows)]
pub fn empty_recycle_bin() -> Result<(), String> {
    use windows::core::PCWSTR;
    use windows::Win32::UI::Shell::{
        SHEmptyRecycleBinW, SHERB_NOCONFIRMATION, SHERB_NOPROGRESSUI, SHERB_NOSOUND,
    };
    unsafe {
        let hr = SHEmptyRecycleBinW(
            None,
            PCWSTR::null(),
            SHERB_NOCONFIRMATION | SHERB_NOPROGRESSUI | SHERB_NOSOUND,
        );
        if hr.is_ok() {
            Ok(())
        } else {
            // E_UNEXPECTED (-2147418113) is returned when recycle bin is already empty
            Ok(())
        }
    }
}

#[cfg(not(windows))]
pub fn empty_recycle_bin() -> Result<(), String> {
    Ok(())
}

/// 弹出 Windows 原生文件属性窗口
#[cfg(windows)]
pub fn show_file_properties(path: &str) -> Result<(), String> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_INVOKEIDLIST, SHELLEXECUTEINFOW};
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOW;

    if !Path::new(path).exists() {
        return Err(format!("路径不存在: {}", path));
    }
    let verb: Vec<u16> = OsStr::new("properties").encode_wide().chain(Some(0)).collect();
    let file: Vec<u16> = OsStr::new(path).encode_wide().chain(Some(0)).collect();
    let mut info = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_INVOKEIDLIST,
        lpVerb: PCWSTR(verb.as_ptr()),
        lpFile: PCWSTR(file.as_ptr()),
        nShow: SW_SHOW.0,
        ..Default::default()
    };
    unsafe {
        ShellExecuteExW(&mut info).map_err(|e| format!("打开属性窗口失败: {e}"))
    }
}

#[cfg(not(windows))]
pub fn show_file_properties(_path: &str) -> Result<(), String> {
    Err("仅支持 Windows".into())
}

/// 将文件或文件夹安全移入回收站（支持撤销）
#[cfg(windows)]
pub fn trash_file(path: &str) -> Result<(), String> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::UI::Shell::{
        SHFileOperationW, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT, FO_DELETE,
        SHFILEOPSTRUCTW,
    };

    if !Path::new(path).exists() {
        return Err(format!("路径不存在: {}", path));
    }
    // Double-null terminated UTF-16 string required by SHFileOperationW
    let mut wide: Vec<u16> = OsStr::new(path).encode_wide().collect();
    wide.push(0);
    wide.push(0);

    let flags = FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_SILENT | FOF_NOERRORUI;
    let mut op = SHFILEOPSTRUCTW {
        wFunc: FO_DELETE,
        pFrom: PCWSTR(wide.as_ptr()),
        fFlags: flags.0 as u16,
        ..Default::default()
    };

    let code = unsafe { SHFileOperationW(&mut op) };
    if code == 0 && !op.fAnyOperationsAborted.as_bool() {
        Ok(())
    } else {
        Err(format!("删除失败 (错误码 {})", code))
    }
}

#[cfg(not(windows))]
pub fn trash_file(path: &str) -> Result<(), String> {
    std::fs::remove_file(path).map_err(|e| e.to_string())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WindowsThemeInfo {
    pub is_dark: bool,
    pub accent_hex: String,
    pub accent_light_hex: String,
    pub supports_mica: bool,
}

pub fn windows_build_number() -> u32 {
    #[cfg(windows)]
    {
        read_registry_sz(
            r"HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion",
            "CurrentBuildNumber",
        )
        .and_then(|s| s.trim().parse::<u32>().ok())
        .unwrap_or(0)
    }
    #[cfg(not(windows))]
    {
        0
    }
}

pub fn is_transparency_enabled() -> bool {
    #[cfg(windows)]
    {
        read_registry_dword(
            r"HKCU\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize",
            "EnableTransparency",
        )
        .unwrap_or(1)
            != 0
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// True only on Windows 11 (Build >= 22000) with OS Transparency Effects enabled.
/// Windows 10 (Build < 22000) does not support DWM Mica and must render an opaque Fluent surface.
pub fn supports_win11_mica() -> bool {
    windows_build_number() >= 22000 && is_transparency_enabled()
}

#[cfg(windows)]
fn read_registry_dword(full_key: &str, value_name: &str) -> Option<u32> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::System::Registry::{
        RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE,
        KEY_READ, REG_DWORD, REG_VALUE_TYPE,
    };

    let normalized = full_key.trim().replace('/', "\\");
    let (root_str, subkey) = normalized.split_once('\\')?;
    let root_hkey: HKEY = match root_str.to_uppercase().as_str() {
        "HKEY_LOCAL_MACHINE" | "HKLM" => HKEY_LOCAL_MACHINE,
        "HKEY_CURRENT_USER" | "HKCU" => HKEY_CURRENT_USER,
        _ => return None,
    };

    let sub_wide: Vec<u16> = OsStr::new(subkey).encode_wide().chain(Some(0)).collect();
    let val_wide: Vec<u16> = OsStr::new(value_name).encode_wide().chain(Some(0)).collect();

    unsafe {
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(root_hkey, PCWSTR(sub_wide.as_ptr()), 0, KEY_READ, &mut hkey).is_err() {
            return None;
        }
        let mut rtype = REG_VALUE_TYPE::default();
        let mut data = 0u32;
        let mut size = std::mem::size_of::<u32>() as u32;
        let ok = RegQueryValueExW(
            hkey,
            PCWSTR(val_wide.as_ptr()),
            None,
            Some(&mut rtype),
            Some((&mut data as *mut u32).cast()),
            Some(&mut size),
        )
        .is_ok();
        let _ = RegCloseKey(hkey);
        if ok && rtype == REG_DWORD {
            Some(data)
        } else {
            None
        }
    }
}

#[cfg(not(windows))]
fn read_registry_dword(_full_key: &str, _value_name: &str) -> Option<u32> {
    None
}

pub fn get_windows_theme() -> WindowsThemeInfo {
    let apps_light = read_registry_dword(
        r"HKCU\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize",
        "AppsUseLightTheme",
    )
    .unwrap_or(0);
    let is_dark = apps_light == 0;

    // DWM AccentColor is stored as ABGR (0xAABBGGRR)
    let (r, g, b) = if let Some(abgr) =
        read_registry_dword(r"HKCU\Software\Microsoft\Windows\DWM", "AccentColor")
    {
        (
            (abgr & 0xFF) as u8,
            ((abgr >> 8) & 0xFF) as u8,
            ((abgr >> 16) & 0xFF) as u8,
        )
    } else {
        // Default Windows 11 Fluent Blue
        (0x00, 0x78, 0xD4)
    };

    // Lighter tint for dark-mode Fluent AccentTextFillColor / AccentFillColorDefault
    let lr = (r as f32 + (255.0 - r as f32) * 0.36).min(255.0) as u8;
    let lg = (g as f32 + (255.0 - g as f32) * 0.36).min(255.0) as u8;
    let lb = (b as f32 + (255.0 - b as f32) * 0.36).min(255.0) as u8;

    WindowsThemeInfo {
        is_dark,
        accent_hex: format!("#{:02x}{:02x}{:02x}", r, g, b),
        accent_light_hex: format!("#{:02x}{:02x}{:02x}", lr, lg, lb),
        supports_mica: supports_win11_mica(),
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LiveMetrics {
    pub cpu_percent: f64,
    pub mem_used_bytes: u64,
    pub mem_total_bytes: u64,
    pub mem_percent: f64,
    pub uptime_seconds: u64,
}

#[cfg(windows)]
pub fn get_live_metrics() -> LiveMetrics {
    use std::sync::Mutex;
    use windows::Win32::Foundation::FILETIME;
    use windows::Win32::System::SystemInformation::{
        GetTickCount64, GlobalMemoryStatusEx, MEMORYSTATUSEX,
    };
    use windows::Win32::System::Threading::GetSystemTimes;

    static PREV_CPU: Mutex<Option<(u64, u64, u64)>> = Mutex::new(None);

    fn ft_to_u64(ft: FILETIME) -> u64 {
        ((ft.dwHighDateTime as u64) << 32) | (ft.dwLowDateTime as u64)
    }

    let mut cpu_percent = 0.0;
    unsafe {
        let mut idle = FILETIME::default();
        let mut kernel = FILETIME::default();
        let mut user = FILETIME::default();
        if GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)).is_ok() {
            let i = ft_to_u64(idle);
            let k = ft_to_u64(kernel);
            let u = ft_to_u64(user);
            if let Ok(mut guard) = PREV_CPU.lock() {
                if let Some((pi, pk, pu)) = *guard {
                    let di = i.saturating_sub(pi);
                    let dk = k.saturating_sub(pk);
                    let du = u.saturating_sub(pu);
                    let total = dk.saturating_add(du);
                    if total > 0 {
                        let busy = total.saturating_sub(di);
                        cpu_percent = ((busy as f64 / total as f64) * 100.0).clamp(0.0, 100.0);
                    }
                }
                *guard = Some((i, k, u));
            }
        }
    }

    let mut mem_total = 0u64;
    let mut mem_used = 0u64;
    let mut mem_pct = 0.0;
    unsafe {
        let mut ms = MEMORYSTATUSEX {
            dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
            ..Default::default()
        };
        if GlobalMemoryStatusEx(&mut ms).is_ok() {
            mem_total = ms.ullTotalPhys;
            mem_used = ms.ullTotalPhys.saturating_sub(ms.ullAvailPhys);
            mem_pct = ms.dwMemoryLoad as f64;
        }
    }

    let uptime_seconds = unsafe { GetTickCount64() / 1000 };

    LiveMetrics {
        cpu_percent,
        mem_used_bytes: mem_used,
        mem_total_bytes: mem_total,
        mem_percent: mem_pct,
        uptime_seconds,
    }
}

#[cfg(not(windows))]
pub fn get_live_metrics() -> LiveMetrics {
    LiveMetrics {
        cpu_percent: 0.0,
        mem_used_bytes: 0,
        mem_total_bytes: 0,
        mem_percent: 0.0,
        uptime_seconds: 0,
    }
}

/// 将已释放的堆内存工作集归还给 Windows，避免任务管理器虚高
#[cfg(windows)]
pub fn trim_current_process_working_set() {
    use windows::Win32::System::ProcessStatus::EmptyWorkingSet;
    use windows::Win32::System::Threading::GetCurrentProcess;
    unsafe {
        let _ = EmptyWorkingSet(GetCurrentProcess());
    }
}

#[cfg(not(windows))]
pub fn trim_current_process_working_set() {}

/// Apply authentic Windows 11 rounded corners, immersive dark/light mode, and Mica glass backdrop.
#[cfg(windows)]
pub fn apply_win11_mica(hwnd_raw: isize, is_dark: bool) {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Graphics::Dwm::{
        DwmExtendFrameIntoClientArea, DwmSetWindowAttribute, DWMWINDOWATTRIBUTE,
    };
    use windows::Win32::UI::Controls::MARGINS;

    let hwnd = HWND(hwnd_raw as *mut core::ffi::c_void);
    if hwnd.0.is_null() {
        return;
    }
    unsafe {
        // DWMWA_USE_IMMERSIVE_DARK_MODE (20)
        let dark_val: i32 = if is_dark { 1 } else { 0 };
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWINDOWATTRIBUTE(20),
            (&dark_val as *const i32).cast(),
            std::mem::size_of::<i32>() as u32,
        );
        // DWMWA_WINDOW_CORNER_PREFERENCE (33) = DWMWCP_ROUND (2)
        let corner: i32 = 2;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWINDOWATTRIBUTE(33),
            (&corner as *const i32).cast(),
            std::mem::size_of::<i32>() as u32,
        );
        // Extend glass frame into entire client area so Mica renders behind transparent canvas
        let margins = MARGINS {
            cxLeftWidth: -1,
            cxRightWidth: -1,
            cyTopHeight: -1,
            cyBottomHeight: -1,
        };
        let _ = DwmExtendFrameIntoClientArea(hwnd, &margins);
        // DWMWA_SYSTEMBACKDROP_TYPE (38) = DWMSBT_MAINWINDOW (2 = Mica)
        let backdrop: i32 = 2;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWINDOWATTRIBUTE(38),
            (&backdrop as *const i32).cast(),
            std::mem::size_of::<i32>() as u32,
        );
    }
}

#[cfg(not(windows))]
pub fn apply_win11_mica(_hwnd_raw: isize, _is_dark: bool) {}

/// Apply Windows 11 Acrylic flyout backdrop + rounded corners to the system tray popup window.
/// On Windows 10 (Build < 22000), skips unsupported DWM backdrop attributes so opaque CSS renders cleanly.
#[cfg(windows)]
pub fn apply_win11_flyout_backdrop(hwnd_raw: isize, is_dark: bool) {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Graphics::Dwm::{
        DwmExtendFrameIntoClientArea, DwmSetWindowAttribute, DWMWINDOWATTRIBUTE,
    };
    use windows::Win32::UI::Controls::MARGINS;

    let hwnd = HWND(hwnd_raw as *mut core::ffi::c_void);
    if hwnd.0.is_null() {
        return;
    }
    let build = windows_build_number();
    unsafe {
        let dark_val: i32 = if is_dark { 1 } else { 0 };
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWINDOWATTRIBUTE(20),
            (&dark_val as *const i32).cast(),
            std::mem::size_of::<i32>() as u32,
        );
        if build >= 22000 {
            let corner: i32 = 2; // DWMWCP_ROUND
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWINDOWATTRIBUTE(33),
                (&corner as *const i32).cast(),
                std::mem::size_of::<i32>() as u32,
            );
            if build >= 22621 && is_transparency_enabled() {
                let margins = MARGINS {
                    cxLeftWidth: -1,
                    cxRightWidth: -1,
                    cyTopHeight: -1,
                    cyBottomHeight: -1,
                };
                let _ = DwmExtendFrameIntoClientArea(hwnd, &margins);
                let backdrop: i32 = 3; // DWMSBT_TRANSIENTWINDOW (Acrylic flyout)
                let _ = DwmSetWindowAttribute(
                    hwnd,
                    DWMWINDOWATTRIBUTE(38),
                    (&backdrop as *const i32).cast(),
                    std::mem::size_of::<i32>() as u32,
                );
            }
        }
    }
}

#[cfg(not(windows))]
pub fn apply_win11_flyout_backdrop(_hwnd_raw: isize, _is_dark: bool) {}

/// Returns ((cursor_x, cursor_y), (work_left, work_top, work_right, work_bottom)) in physical pixels,
/// using the active monitor's work area (excluding taskbar) so tray flyouts anchor reliably on any monitor.
#[cfg(windows)]
pub fn get_cursor_and_work_area() -> ((i32, i32), (i32, i32, i32, i32)) {
    use windows::Win32::Foundation::{POINT, RECT};
    use windows::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTONEAREST,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        GetCursorPos, SystemParametersInfoW, SPI_GETWORKAREA, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
    };

    let mut pt = POINT::default();
    let mut rc = RECT {
        left: 0,
        top: 0,
        right: 1920,
        bottom: 1040,
    };
    unsafe {
        let _ = GetCursorPos(&mut pt);
        let hmon = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !hmon.is_invalid() && GetMonitorInfoW(hmon, &mut mi).as_bool() {
            rc = mi.rcWork;
        } else {
            let _ = SystemParametersInfoW(
                SPI_GETWORKAREA,
                0,
                Some((&mut rc as *mut RECT).cast()),
                SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
            );
        }
    }
    ((pt.x, pt.y), (rc.left, rc.top, rc.right, rc.bottom))
}

#[cfg(not(windows))]
pub fn get_cursor_and_work_area() -> ((i32, i32), (i32, i32, i32, i32)) {
    ((800, 600), (0, 0, 1920, 1040))
}

#[cfg(windows)]
pub fn write_clipboard_text(text: &str) -> Result<(), String> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
    };
    use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
    const CF_UNICODETEXT: u32 = 13;

    let wide: Vec<u16> = OsStr::new(text).encode_wide().chain(Some(0)).collect();
    let byte_len = wide.len() * std::mem::size_of::<u16>();

    unsafe {
        OpenClipboard(None).map_err(|e| format!("打开剪贴板失败: {e}"))?;
        let res = (|| -> Result<(), String> {
            let _ = EmptyClipboard();
            let hmem = GlobalAlloc(GMEM_MOVEABLE, byte_len)
                .map_err(|e| format!("分配剪贴板内存失败: {e}"))?;
            let ptr = GlobalLock(hmem) as *mut u16;
            if ptr.is_null() {
                return Err("锁定剪贴板内存失败".into());
            }
            std::ptr::copy_nonoverlapping(wide.as_ptr(), ptr, wide.len());
            let _ = GlobalUnlock(hmem);
            SetClipboardData(CF_UNICODETEXT, HANDLE(hmem.0))
                .map_err(|e| format!("写入剪贴板失败: {e}"))?;
            Ok(())
        })();
        let _ = CloseClipboard();
        res
    }
}

#[cfg(not(windows))]
pub fn write_clipboard_text(_text: &str) -> Result<(), String> {
    Err("仅支持 Windows".into())
}

pub fn read_clipboard_url() -> Option<String> {
    let text = read_clipboard_text()?;
    let trimmed = text.trim();
    if (trimmed.starts_with("http://") || trimmed.starts_with("https://"))
        && !trimmed.contains('\n')
        && trimmed.len() < 2048
    {
        Some(trimmed.to_string())
    } else {
        None
    }
}

pub fn format_bytes(bytes: u64) -> String {
    if bytes == 0 {
        return "0 B".to_string();
    }
    const UNITS: &[&str] = &["B", "KB", "MB", "GB", "TB"];
    let mut val = bytes as f64;
    let mut idx = 0usize;
    while val >= 1024.0 && idx < UNITS.len() - 1 {
        val /= 1024.0;
        idx += 1;
    }
    if idx == 0 || val >= 100.0 {
        format!("{:.0} {}", val, UNITS[idx])
    } else {
        format!("{:.2} {}", val, UNITS[idx])
    }
}

pub fn format_speed(bps: u64) -> String {
    if bps == 0 {
        "0 B/s".to_string()
    } else {
        format!("{}/s", format_bytes(bps))
    }
}

pub fn format_eta(seconds: Option<u64>) -> String {
    let Some(secs) = seconds else {
        return "--".to_string();
    };
    if secs == 0 {
        return "完成".to_string();
    }
    let h = secs / 3600;
    let m = (secs % 3600) / 60;
    let s = secs % 60;
    if h > 0 {
        format!("{}h {}m", h, m)
    } else if m > 0 {
        format!("{}m {}s", m, s)
    } else {
        format!("{}s", s)
    }
}

pub fn format_uptime(seconds: u64) -> String {
    let d = seconds / 86400;
    let h = (seconds % 86400) / 3600;
    let m = (seconds % 3600) / 60;
    if d > 0 {
        format!("{}天 {}小时", d, h)
    } else if h > 0 {
        format!("{}小时 {}分", h, m)
    } else {
        format!("{}分钟", m)
    }
}

pub fn format_timestamp(ts: i64) -> String {
    if ts <= 0 {
        return "-".to_string();
    }
    if let Some(dt) = chrono::DateTime::from_timestamp(ts, 0) {
        dt.with_timezone(&chrono::Local)
            .format("%Y-%m-%d %H:%M")
            .to_string()
    } else {
        "-".to_string()
    }
}
