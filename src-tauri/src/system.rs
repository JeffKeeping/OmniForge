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
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    let exe = std::env::current_exe().map_err(|e| format!("无法获取当前程序路径: {e}"))?;
    let verb: Vec<u16> = OsStr::new("runas").encode_wide().chain(Some(0)).collect();
    let file: Vec<u16> = exe.as_os_str().encode_wide().chain(Some(0)).collect();
    unsafe {
        let res = ShellExecuteW(
            None,
            PCWSTR(verb.as_ptr()),
            PCWSTR(file.as_ptr()),
            PCWSTR::null(),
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
