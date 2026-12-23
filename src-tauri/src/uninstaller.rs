use crate::system::expand_env_vars;
use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};
use parking_lot::RwLock;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{Instant, SystemTime, UNIX_EPOCH};
use walkdir::WalkDir;

fn icon_cache() -> &'static RwLock<HashMap<String, Option<String>>> {
    static CACHE: OnceLock<RwLock<HashMap<String, Option<String>>>> = OnceLock::new();
    CACHE.get_or_init(|| RwLock::new(HashMap::new()))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InstalledApp {
    pub id: String,
    pub name: String,
    pub version: String,
    pub publisher: String,
    pub install_date: String,
    pub install_timestamp: i64,
    pub size_bytes: u64,
    pub install_location: String,
    pub icon_source: String,
    pub uninstall_string: String,
    pub quiet_uninstall_string: String,
    pub modify_path: String,
    pub url_info: String,
    pub registry_key: String,
    pub hive: String,
    pub subkey_name: String,
    pub category: String, // "app" | "system" | "hidden" | "store"
    pub is_32bit: bool,
    pub is_recent: bool,
    pub is_store_app: bool,
    pub is_msi: bool,
    pub can_uninstall: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LeftoverItem {
    pub id: String,
    pub kind: String, // "dir" | "file" | "reg_key" | "reg_value"
    pub path: String,
    pub size_bytes: u64,
    pub reason: String,
    pub selected: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RunningAppProcess {
    pub pid: u32,
    pub name: String,
    pub exe_path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LeftoverScanResult {
    pub app_id: String,
    pub app_name: String,
    pub fs_items: Vec<LeftoverItem>,
    pub reg_items: Vec<LeftoverItem>,
    pub running_processes: Vec<RunningAppProcess>,
    pub total_fs_bytes: u64,
    pub elapsed_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LeftoverCleanTarget {
    pub kind: String,
    pub path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LeftoverCleanReport {
    pub deleted_fs: usize,
    pub scheduled_reboot_fs: usize,
    pub deleted_reg: usize,
    pub failed_items: Vec<String>,
    pub freed_bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UninstallExecResult {
    pub exit_code: i32,
    pub launched: bool,
    pub cancelled: bool,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppIconRequest {
    pub id: String,
    pub name: String,
    pub icon_source: String,
    pub install_location: String,
    pub uninstall_string: String,
    pub is_store_app: bool,
}

/// Protected vendor/system names that must NEVER be matched as standalone leftover folder/key names
const GENERIC_PROTECTED_NAMES: &[&str] = &[
    "microsoft",
    "windows",
    "system",
    "system32",
    "syswow64",
    "common files",
    "program files",
    "program files (x86)",
    "programdata",
    "appdata",
    "local",
    "roaming",
    "locallow",
    "users",
    "public",
    "default",
    "temp",
    "tmp",
    "cache",
    "intel",
    "amd",
    "nvidia",
    "nvidia corporation",
    "google",
    "adobe",
    "apple",
    "mozilla",
    "oracle",
    "jetbrains",
    "valve",
    "tencent",
    "alibaba",
    "baidu",
    "bytedance",
    "huawei",
    "lenovo",
    "dell",
    "hp",
    "asus",
    "acer",
    "realtek",
    "qualcomm",
    "broadcom",
    "dotnet",
    "windowsapps",
    "packages",
    "classes",
    "policies",
    "registeredapplications",
    "uninstall",
    "installer",
    "desktop",
    "documents",
    "downloads",
    "start menu",
    "programs",
    "startup",
];

fn is_protected_token(token: &str) -> bool {
    let t = token.trim().to_ascii_lowercase();
    t.len() < 3 || GENERIC_PROTECTED_NAMES.contains(&t.as_str())
}

fn is_safe_app_dir(raw: &str) -> bool {
    let trimmed = raw.trim().trim_matches('"').trim_end_matches('\\');
    if trimmed.len() < 6 {
        return false;
    }
    let p = Path::new(trimmed);
    let comps: Vec<String> = p
        .components()
        .map(|c| c.as_os_str().to_string_lossy().to_ascii_lowercase())
        .collect();
    // Must have at least Prefix + Root + TopDir + SubDir (depth >= 4, e.g. C:\Program Files\MyApp)
    // OR custom 2nd-level dir outside Windows/Users (e.g. D:\MyApp is depth 3 if not a protected top dir)
    if comps.len() < 3 {
        return false;
    }
    let low = trimmed.to_ascii_lowercase();
    let sys_drive = std::env::var("SystemDrive")
        .unwrap_or_else(|_| "C:".into())
        .to_ascii_lowercase();
    let forbidden_prefixes = [
        format!("{}\\windows", sys_drive),
        format!("{}\\system volume information", sys_drive),
        format!("{}\\$recycle.bin", sys_drive),
    ];
    for fp in &forbidden_prefixes {
        if low == *fp || low.starts_with(&format!("{}\\", fp)) {
            return false;
        }
    }

    let exact_forbidden: Vec<String> = [
        "%ProgramFiles%",
        "%ProgramFiles(x86)%",
        "%ProgramData%",
        "%AppData%",
        "%LocalAppData%",
        "%UserProfile%",
        "%UserProfile%\\Desktop",
        "%UserProfile%\\Documents",
        "%UserProfile%\\Downloads",
        "%ProgramFiles%\\Common Files",
        "%ProgramFiles(x86)%\\Common Files",
        "%ProgramFiles%\\WindowsApps",
        "%ProgramData%\\Package Cache",
    ]
    .iter()
    .map(|s| {
        expand_env_vars(s)
            .trim_end_matches('\\')
            .to_ascii_lowercase()
    })
    .collect();

    if exact_forbidden.iter().any(|f| !f.is_empty() && low == *f) {
        return false;
    }

    if let Some(last) = p.file_name().map(|s| s.to_string_lossy().to_ascii_lowercase()) {
        if matches!(
            last.as_str(),
            "windows"
                | "system32"
                | "syswow64"
                | "program files"
                | "program files (x86)"
                | "programdata"
                | "users"
                | "appdata"
                | "roaming"
                | "local"
                | "locallow"
                | "common files"
                | "package cache"
                | "installer"
                | "desktop"
                | "downloads"
                | "documents"
                | "start menu"
                | "programs"
                | "startup"
        ) {
            return false;
        }
    }
    true
}

fn is_safe_delete_path(raw: &str) -> bool {
    let p = Path::new(raw);
    if p.is_file() {
        let low = raw.to_ascii_lowercase();
        let sys_root = expand_env_vars("%SystemRoot%").to_ascii_lowercase();
        return !low.starts_with(&format!("{}\\", sys_root));
    }
    is_safe_app_dir(raw)
}

fn extract_exe_from_command(cmd: &str) -> Option<String> {
    let s = cmd.trim();
    if s.is_empty() {
        return None;
    }
    if let Some(rest) = s.strip_prefix('"') {
        if let Some(end) = rest.find('"') {
            return Some(expand_env_vars(&rest[..end]));
        }
    }
    // Strip icon index suffix like `C:\foo\bar.exe,0`
    let before_comma = s.split(',').next().unwrap_or(s).trim();
    let lower = before_comma.to_ascii_lowercase();
    if let Some(pos) = lower.find(".exe") {
        let candidate = before_comma[..pos + 4].trim().trim_matches('"');
        return Some(expand_env_vars(candidate));
    }
    if let Some(pos) = lower.find(".msi") {
        let candidate = before_comma[..pos + 4].trim().trim_matches('"');
        return Some(expand_env_vars(candidate));
    }
    None
}

fn derive_install_dir(
    install_location: &str,
    display_icon: &str,
    uninstall_string: &str,
) -> String {
    let loc = expand_env_vars(install_location)
        .trim()
        .trim_matches('"')
        .trim_end_matches('\\')
        .to_string();
    if is_safe_app_dir(&loc) && Path::new(&loc).is_dir() {
        return loc;
    }

    for source in [display_icon, uninstall_string] {
        if let Some(exe) = extract_exe_from_command(source) {
            let low = exe.to_ascii_lowercase();
            if low.contains("msiexec.exe")
                || low.contains("rundll32.exe")
                || low.contains("cmd.exe")
                || low.contains("powershell.exe")
                || low.contains("\\windows\\installer\\")
            {
                continue;
            }
            let p = Path::new(&exe);
            if let Some(parent) = p.parent() {
                let ps = parent.to_string_lossy().trim_end_matches('\\').to_string();
                if is_safe_app_dir(&ps) && Path::new(&ps).is_dir() {
                    return ps;
                }
            }
        }
    }

    if is_safe_app_dir(&loc) {
        loc
    } else {
        String::new()
    }
}

fn parse_install_date(raw: &str, fallback_ts: i64) -> (String, i64) {
    let digits: String = raw.chars().filter(|c| c.is_ascii_digit()).collect();
    if digits.len() >= 8 {
        if let (Ok(y), Ok(m), Ok(d)) = (
            digits[0..4].parse::<i32>(),
            digits[4..6].parse::<u32>(),
            digits[6..8].parse::<u32>(),
        ) {
            if (1995..=2100).contains(&y) && (1..=12).contains(&m) && (1..=31).contains(&d) {
                let fmt = format!("{:04}-{:02}-{:02}", y, m, d);
                if let Some(dt) = chrono::NaiveDate::from_ymd_opt(y, m, d)
                    .and_then(|d| d.and_hms_opt(0, 0, 0))
                {
                    return (fmt, dt.and_utc().timestamp());
                }
                return (fmt, fallback_ts);
            }
        }
    }
    if fallback_ts > 0 {
        if let Some(dt) = chrono::DateTime::from_timestamp(fallback_ts, 0) {
            let local = dt.with_timezone(&chrono::Local);
            return (local.format("%Y-%m-%d").to_string(), fallback_ts);
        }
    }
    (String::new(), 0)
}

#[cfg(windows)]
fn filetime_to_unix(ft: windows::Win32::Foundation::FILETIME) -> i64 {
    let raw = ((ft.dwHighDateTime as u64) << 32) | (ft.dwLowDateTime as u64);
    const EPOCH_DIFF: u64 = 116_444_736_000_000_000;
    if raw > EPOCH_DIFF {
        ((raw - EPOCH_DIFF) / 10_000_000) as i64
    } else {
        0
    }
}

#[cfg(windows)]
fn reg_read_string(hkey: windows::Win32::System::Registry::HKEY, name: &str) -> String {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::System::Registry::{
        RegQueryValueExW, REG_EXPAND_SZ, REG_SZ, REG_VALUE_TYPE,
    };

    let wide: Vec<u16> = OsStr::new(name).encode_wide().chain(Some(0)).collect();
    let mut rtype = REG_VALUE_TYPE::default();
    let mut size = 0u32;
    unsafe {
        if RegQueryValueExW(
            hkey,
            PCWSTR(wide.as_ptr()),
            None,
            Some(&mut rtype),
            None,
            Some(&mut size),
        )
        .is_err()
            || size == 0
        {
            return String::new();
        }
        if rtype != REG_SZ && rtype != REG_EXPAND_SZ {
            return String::new();
        }
        let mut buf = vec![0u8; size as usize];
        if RegQueryValueExW(
            hkey,
            PCWSTR(wide.as_ptr()),
            None,
            Some(&mut rtype),
            Some(buf.as_mut_ptr()),
            Some(&mut size),
        )
        .is_err()
        {
            return String::new();
        }
        let u16s: Vec<u16> = buf
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        let end = u16s.iter().position(|&c| c == 0).unwrap_or(u16s.len());
        let raw = String::from_utf16_lossy(&u16s[..end]);
        if rtype == REG_EXPAND_SZ {
            expand_env_vars(&raw)
        } else {
            raw
        }
    }
}

#[cfg(windows)]
fn reg_read_dword(hkey: windows::Win32::System::Registry::HKEY, name: &str) -> Option<u32> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::System::Registry::{RegQueryValueExW, REG_DWORD, REG_VALUE_TYPE};

    let wide: Vec<u16> = OsStr::new(name).encode_wide().chain(Some(0)).collect();
    let mut rtype = REG_VALUE_TYPE::default();
    let mut val = 0u32;
    let mut size = std::mem::size_of::<u32>() as u32;
    unsafe {
        let ok = RegQueryValueExW(
            hkey,
            PCWSTR(wide.as_ptr()),
            None,
            Some(&mut rtype),
            Some((&mut val as *mut u32).cast()),
            Some(&mut size),
        )
        .is_ok();
        if ok && rtype == REG_DWORD {
            Some(val)
        } else {
            None
        }
    }
}

#[cfg(windows)]
pub fn list_installed_apps() -> Vec<InstalledApp> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows::core::{PCWSTR, PWSTR};
    use windows::Win32::Foundation::FILETIME;
    use windows::Win32::System::Registry::{
        RegCloseKey, RegEnumKeyExW, RegOpenKeyExW, RegQueryInfoKeyW, HKEY, HKEY_CURRENT_USER,
        HKEY_LOCAL_MACHINE, KEY_ENUMERATE_SUB_KEYS, KEY_QUERY_VALUE, KEY_READ, KEY_WOW64_32KEY,
        KEY_WOW64_64KEY, REG_SAM_FLAGS,
    };

    let sources: &[(HKEY, &str, &str, &str, REG_SAM_FLAGS, bool)] = &[
        (
            HKEY_LOCAL_MACHINE,
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall",
            "HKEY_LOCAL_MACHINE",
            "HKLM64",
            KEY_READ | KEY_WOW64_64KEY,
            false,
        ),
        (
            HKEY_LOCAL_MACHINE,
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall",
            "HKEY_LOCAL_MACHINE",
            "HKLM32",
            KEY_READ | KEY_WOW64_32KEY,
            true,
        ),
        (
            HKEY_CURRENT_USER,
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall",
            "HKEY_CURRENT_USER",
            "HKCU",
            KEY_READ,
            false,
        ),
    ];

    let now_ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let recent_cutoff = now_ts - 14 * 86400;

    let mut apps = Vec::with_capacity(256);
    let mut seen_ids = HashSet::new();

    for &(root_hkey, sub_path, root_display, hive_tag, sam, is_32bit) in sources {
        let sub_wide: Vec<u16> = OsStr::new(sub_path).encode_wide().chain(Some(0)).collect();
        let mut parent_key = HKEY::default();
        if unsafe { RegOpenKeyExW(root_hkey, PCWSTR(sub_wide.as_ptr()), 0, sam, &mut parent_key) }
            .is_err()
        {
            continue;
        }

        let mut index = 0u32;
        loop {
            let mut name_buf = [0u16; 260];
            let mut name_len = name_buf.len() as u32;
            let mut last_write = FILETIME::default();
            let res = unsafe {
                RegEnumKeyExW(
                    parent_key,
                    index,
                    PWSTR(name_buf.as_mut_ptr()),
                    &mut name_len,
                    None,
                    PWSTR::null(),
                    None,
                    Some(&mut last_write),
                )
            };
            index += 1;
            if res.is_err() {
                break;
            }
            let subkey_name = String::from_utf16_lossy(&name_buf[..name_len as usize]);
            let app_id = format!("{}::{}", hive_tag, subkey_name);
            if !seen_ids.insert(app_id.clone()) {
                continue;
            }

            let sk_wide: Vec<u16> = OsStr::new(&subkey_name)
                .encode_wide()
                .chain(Some(0))
                .collect();
            let mut item_key = HKEY::default();
            if unsafe {
                RegOpenKeyExW(
                    parent_key,
                    PCWSTR(sk_wide.as_ptr()),
                    0,
                    KEY_QUERY_VALUE | KEY_ENUMERATE_SUB_KEYS,
                    &mut item_key,
                )
            }
            .is_err()
            {
                continue;
            }

            let display_name = reg_read_string(item_key, "DisplayName").trim().to_string();
            if display_name.is_empty() {
                unsafe {
                    let _ = RegCloseKey(item_key);
                }
                continue;
            }

            let version = reg_read_string(item_key, "DisplayVersion").trim().to_string();
            let publisher = reg_read_string(item_key, "Publisher").trim().to_string();
            let install_date_raw = reg_read_string(item_key, "InstallDate");
            let install_loc_raw = reg_read_string(item_key, "InstallLocation");
            let display_icon = reg_read_string(item_key, "DisplayIcon");
            let uninstall_string = reg_read_string(item_key, "UninstallString").trim().to_string();
            let quiet_uninstall_string = reg_read_string(item_key, "QuietUninstallString")
                .trim()
                .to_string();
            let modify_path = reg_read_string(item_key, "ModifyPath").trim().to_string();
            let url_info = {
                let u = reg_read_string(item_key, "URLInfoAbout").trim().to_string();
                if u.is_empty() {
                    reg_read_string(item_key, "HelpLink").trim().to_string()
                } else {
                    u
                }
            };
            let parent_key_name = reg_read_string(item_key, "ParentKeyName");
            let release_type = reg_read_string(item_key, "ReleaseType").to_ascii_lowercase();
            let system_component = reg_read_dword(item_key, "SystemComponent").unwrap_or(0);
            let no_remove = reg_read_dword(item_key, "NoRemove").unwrap_or(0);
            let windows_installer = reg_read_dword(item_key, "WindowsInstaller").unwrap_or(0);
            let estimated_kb = reg_read_dword(item_key, "EstimatedSize").unwrap_or(0) as u64;

            let mut key_ft = last_write;
            let _ = unsafe {
                RegQueryInfoKeyW(
                    item_key,
                    PWSTR::null(),
                    None,
                    None,
                    None,
                    None,
                    None,
                    None,
                    None,
                    None,
                    None,
                    Some(&mut key_ft),
                )
            };
            unsafe {
                let _ = RegCloseKey(item_key);
            }

            let fallback_ts = filetime_to_unix(key_ft);
            let (install_date, install_timestamp) =
                parse_install_date(&install_date_raw, fallback_ts);

            let install_location =
                derive_install_dir(&install_loc_raw, &display_icon, &uninstall_string);

            let is_update = !parent_key_name.is_empty()
                || release_type.contains("update")
                || release_type.contains("hotfix")
                || subkey_name.starts_with("KB");

            let has_uninstall = !uninstall_string.is_empty() || !quiet_uninstall_string.is_empty();

            let category = if system_component == 1 || is_update {
                "system"
            } else if !has_uninstall || no_remove == 1 {
                "hidden"
            } else {
                "app"
            };

            let reg_display_sub = if is_32bit {
                r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall"
            } else {
                sub_path
            };
            let registry_key = format!(r"{}\{}\{}", root_display, reg_display_sub, subkey_name);
            let is_msi = windows_installer == 1
                || uninstall_string.to_ascii_lowercase().contains("msiexec");

            apps.push(InstalledApp {
                id: app_id,
                name: display_name,
                version,
                publisher,
                install_date,
                install_timestamp,
                size_bytes: estimated_kb.saturating_mul(1024),
                install_location,
                icon_source: display_icon.trim().to_string(),
                uninstall_string,
                quiet_uninstall_string,
                modify_path,
                url_info,
                registry_key,
                hive: hive_tag.to_string(),
                subkey_name,
                category: category.to_string(),
                is_32bit,
                is_recent: install_timestamp >= recent_cutoff && install_timestamp > 0,
                is_store_app: false,
                is_msi,
                can_uninstall: has_uninstall,
            });
        }

        unsafe {
            let _ = RegCloseKey(parent_key);
        }
    }

    apps.sort_by(|a, b| {
        a.name
            .to_ascii_lowercase()
            .cmp(&b.name.to_ascii_lowercase())
    });
    apps
}

#[cfg(not(windows))]
pub fn list_installed_apps() -> Vec<InstalledApp> {
    Vec::new()
}

/// Lists non-framework Windows Store / MSIX packages on demand (never blocks initial app load).
#[cfg(windows)]
pub fn list_store_apps() -> Result<Vec<InstalledApp>, String> {
    use std::os::windows::process::CommandExt;
    use std::process::Command;
    const CREATE_NO_WINDOW: u32 = 0x08000000;

    let ps_script = r#"
$ErrorActionPreference = 'SilentlyContinue'
$pkgs = Get-AppxPackage | Where-Object { -not $_.IsFramework -and -not $_.IsResourcePackage -and $_.SignatureKind -ne 'System' }
$out = foreach ($p in $pkgs) {
    $name = $p.Name
    $logo = ''
    if ($p.InstallLocation -and (Test-Path (Join-Path $p.InstallLocation 'AppxManifest.xml'))) {
        try {
            [xml]$m = Get-Content -LiteralPath (Join-Path $p.InstallLocation 'AppxManifest.xml') -Raw
            $dn = $m.Package.Properties.DisplayName
            if ($dn -and -not $dn.StartsWith('ms-resource:')) { $name = $dn }
            $logoRel = $m.Package.Properties.Logo
            if (-not $logoRel) { $logoRel = $m.Package.Applications.Application.VisualElements.Square44x44Logo }
            if ($logoRel) {
                $cand = Join-Path $p.InstallLocation $logoRel
                if (Test-Path $cand) { $logo = $cand }
                else {
                    $dir = Split-Path $cand -Parent
                    $base = [IO.Path]::GetFileNameWithoutExtension($cand)
                    $ext = [IO.Path]::GetExtension($cand)
                    if (Test-Path $dir) {
                        $hit = Get-ChildItem -LiteralPath $dir -Filter "$base*$ext" | Sort-Object Length -Descending | Select-Object -First 1
                        if ($hit) { $logo = $hit.FullName }
                    }
                }
            }
        } catch {}
    }
    [PSCustomObject]@{
        name = $name
        raw_name = $p.Name
        full_name = $p.PackageFullName
        version = [string]$p.Version
        publisher = ($p.Publisher -replace '^CN=([^,]+).*$','$1')
        location = [string]$p.InstallLocation
        logo = $logo
        non_removable = [bool]$p.NonRemovable
    }
}
if ($out) { $out | ConvertTo-Json -Depth 3 -Compress } else { '[]' }
"#;

    let output = Command::new("powershell.exe")
        .args([
            "-NoLogo",
            "-NoProfile",
            "-NonInteractive",
            "-WindowStyle",
            "Hidden",
            "-Command",
            ps_script,
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("查询商店应用失败: {e}"))?;

    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if stdout.is_empty() || stdout == "[]" {
        return Ok(Vec::new());
    }

    #[derive(Deserialize)]
    struct RawAppx {
        name: Option<String>,
        raw_name: Option<String>,
        full_name: Option<String>,
        version: Option<String>,
        publisher: Option<String>,
        location: Option<String>,
        logo: Option<String>,
        non_removable: Option<bool>,
    }

    let parsed: Vec<RawAppx> = if stdout.starts_with('[') {
        serde_json::from_str(&stdout).unwrap_or_default()
    } else {
        serde_json::from_str::<RawAppx>(&stdout)
            .map(|x| vec![x])
            .unwrap_or_default()
    };

    let mut apps: Vec<InstalledApp> = parsed
        .into_iter()
        .filter_map(|p| {
            let full_name = p.full_name?;
            let display = p
                .name
                .filter(|s| !s.trim().is_empty())
                .or(p.raw_name)
                .unwrap_or_else(|| full_name.clone());
            let loc = p.location.unwrap_or_default();
            let removable = !p.non_removable.unwrap_or(false);
            Some(InstalledApp {
                id: format!("STORE::{}", full_name),
                name: display,
                version: p.version.unwrap_or_default(),
                publisher: p.publisher.unwrap_or_default(),
                install_date: String::new(),
                install_timestamp: 0,
                size_bytes: 0,
                install_location: loc,
                icon_source: p.logo.unwrap_or_default(),
                uninstall_string: format!("Remove-AppxPackage -Package \"{}\"", full_name),
                quiet_uninstall_string: String::new(),
                modify_path: String::new(),
                url_info: String::new(),
                registry_key: String::new(),
                hive: "STORE".to_string(),
                subkey_name: full_name,
                category: "store".to_string(),
                is_32bit: false,
                is_recent: false,
                is_store_app: true,
                is_msi: false,
                can_uninstall: removable,
            })
        })
        .collect();

    apps.sort_by(|a, b| {
        a.name
            .to_ascii_lowercase()
            .cmp(&b.name.to_ascii_lowercase())
    });
    Ok(apps)
}

#[cfg(not(windows))]
pub fn list_store_apps() -> Result<Vec<InstalledApp>, String> {
    Ok(Vec::new())
}

fn split_cmd_exe_args(raw_cmd: &str) -> (String, String) {
    let s = expand_env_vars(raw_cmd.trim());
    if let Some(rest) = s.strip_prefix('"') {
        if let Some(end) = rest.find('"') {
            let exe = rest[..end].trim().to_string();
            let args = rest[end + 1..].trim().to_string();
            return (exe, args);
        }
    }
    let low = s.to_ascii_lowercase();
    for ext in [".exe", ".msi", ".bat", ".cmd"] {
        if let Some(pos) = low.find(ext) {
            let split_at = pos + ext.len();
            let exe = s[..split_at].trim().to_string();
            let args = s[split_at..].trim().to_string();
            return (exe, args);
        }
    }
    if let Some((a, b)) = s.split_once(' ') {
        (a.trim().to_string(), b.trim().to_string())
    } else {
        (s, String::new())
    }
}

/// Launches the built-in uninstaller without blocking on detached child processes.
#[cfg(windows)]
pub fn run_app_uninstall(app: &InstalledApp, quiet: bool) -> Result<UninstallExecResult, String> {
    if app.is_store_app {
        use std::os::windows::process::CommandExt;
        use std::process::Command;
        const CREATE_NO_WINDOW: u32 = 0x08000000;

        let safe_pkg = app.subkey_name.replace('\'', "''");
        let output = Command::new("powershell.exe")
            .args([
                "-NoLogo",
                "-NoProfile",
                "-NonInteractive",
                "-WindowStyle",
                "Hidden",
                "-Command",
                &format!("Remove-AppxPackage -Package '{}' -ErrorAction Stop", safe_pkg),
            ])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map_err(|e| format!("执行商店应用卸载失败: {e}"))?;

        let code = output.status.code().unwrap_or(-1);
        if output.status.success() {
            return Ok(UninstallExecResult {
                exit_code: 0,
                launched: true,
                cancelled: false,
                message: "已卸载商店应用".into(),
            });
        }
        let err = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(if err.is_empty() {
            format!("卸载失败 (code={})", code)
        } else {
            err
        });
    }

    let raw_cmd = if quiet && !app.quiet_uninstall_string.is_empty() {
        app.quiet_uninstall_string.clone()
    } else if !app.uninstall_string.is_empty() {
        app.uninstall_string.clone()
    } else {
        return Err("该程序没有内置卸载命令，可使用「强制删除」进行清理".into());
    };

    let (mut exe, mut args) = split_cmd_exe_args(&raw_cmd);
    if exe.to_ascii_lowercase().ends_with("msiexec.exe")
        || exe.eq_ignore_ascii_case("msiexec")
    {
        exe = "msiexec.exe".to_string();
        args = args.replace("/I{", "/X{").replace("/i{", "/X{");
        if quiet
            && !args.to_ascii_lowercase().contains("/qn")
            && !args.to_ascii_lowercase().contains("/quiet")
        {
            args.push_str(" /qn /norestart");
        }
    } else if exe.contains('\\') && !Path::new(&exe).exists() {
        return Err("卸载程序文件不存在（可能已卸载），已建议刷新列表或使用「强制删除」".into());
    }

    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::UI::Shell::{ShellExecuteExW, SHELLEXECUTEINFOW};
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    let file_w: Vec<u16> = OsStr::new(&exe).encode_wide().chain(Some(0)).collect();
    let args_w: Vec<u16> = OsStr::new(&args).encode_wide().chain(Some(0)).collect();

    let mut sei = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        lpFile: PCWSTR(file_w.as_ptr()),
        lpParameters: if args.is_empty() {
            PCWSTR::null()
        } else {
            PCWSTR(args_w.as_ptr())
        },
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };

    unsafe {
        if let Err(e) = ShellExecuteExW(&mut sei) {
            let code = e.code().0 as u32 & 0xFFFF;
            if code == 1223 {
                return Ok(UninstallExecResult {
                    exit_code: 1223,
                    launched: false,
                    cancelled: true,
                    message: "已取消卸载".into(),
                });
            }
            return Err(format!("启动卸载程序失败: {e}"));
        }
    }

    Ok(UninstallExecResult {
        exit_code: 0,
        launched: true,
        cancelled: false,
        message: "已启动卸载程序".into(),
    })
}

#[cfg(not(windows))]
pub fn run_app_uninstall(_app: &InstalledApp, _quiet: bool) -> Result<UninstallExecResult, String> {
    Err("仅支持 Windows".into())
}

// === NATIVE WIN32 APP ICON EXTRACTION ===

fn parse_icon_spec(raw: &str) -> Option<(String, i32)> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let (path_part, index) = if let Some((left, right)) = trimmed.rsplit_once(',') {
        if let Ok(idx) = right.trim().parse::<i32>() {
            (left.trim(), idx)
        } else {
            (trimmed, 0)
        }
    } else {
        (trimmed, 0)
    };
    let clean = expand_env_vars(path_part.trim_matches('"').trim());
    if clean.is_empty() {
        None
    } else {
        Some((clean, index))
    }
}

fn find_fallback_exe_in_dir(dir: &str, app_name: &str) -> Option<String> {
    if !is_safe_app_dir(dir) {
        return None;
    }
    let root = Path::new(dir);
    if !root.is_dir() {
        return None;
    }
    let name_tokens: Vec<String> = app_name
        .to_ascii_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|t| t.len() >= 2)
        .map(|s| s.to_string())
        .collect();

    let mut best: Option<(i32, u64, String)> = None;
    for entry in WalkDir::new(root).max_depth(2).into_iter().flatten() {
        if !entry.file_type().is_file() {
            continue;
        }
        let path = entry.path();
        let ext = path
            .extension()
            .map(|e| e.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        if ext != "exe" && ext != "ico" {
            continue;
        }
        let fname = path
            .file_stem()
            .map(|s| s.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        if fname.starts_with("unins")
            || fname.contains("uninstall")
            || fname.contains("crash")
            || fname.contains("vc_redist")
            || fname.contains("dxsetup")
            || fname == "update"
            || fname == "updater"
            || fname == "elevate"
        {
            continue;
        }
        let mut score = if ext == "exe" { 10 } else { 5 };
        if entry.depth() == 1 {
            score += 5;
        }
        if name_tokens.iter().any(|t| fname.contains(t.as_str())) {
            score += 20;
        }
        let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
        let path_str = path.to_string_lossy().to_string();
        if best
            .as_ref()
            .map(|(bs, bsz, _)| (score, size) > (*bs, *bsz))
            .unwrap_or(true)
        {
            best = Some((score, size, path_str));
        }
    }
    best.map(|(_, _, p)| p)
}

#[cfg(windows)]
fn hicon_to_png_data_url(hicon: windows::Win32::UI::WindowsAndMessaging::HICON) -> Option<String> {
    use windows::Win32::Graphics::Gdi::{
        CreateCompatibleDC, DeleteDC, DeleteObject, GetDIBits, GetObjectW, BITMAP, BITMAPINFO,
        BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HGDIOBJ,
    };
    use windows::Win32::UI::WindowsAndMessaging::{GetIconInfo, ICONINFO};

    if hicon.is_invalid() {
        return None;
    }

    unsafe {
        let mut info = ICONINFO::default();
        if GetIconInfo(hicon, &mut info).is_err() {
            return None;
        }

        let result = (|| -> Option<String> {
            let mut bm = BITMAP::default();
            let has_color = !info.hbmColor.is_invalid();
            let target_bmp = if has_color {
                info.hbmColor
            } else {
                info.hbmMask
            };
            if target_bmp.is_invalid() {
                return None;
            }
            let got = GetObjectW(
                HGDIOBJ(target_bmp.0),
                std::mem::size_of::<BITMAP>() as i32,
                Some((&mut bm as *mut BITMAP).cast()),
            );
            if got == 0 || bm.bmWidth <= 0 || bm.bmHeight <= 0 {
                return None;
            }
            let w = bm.bmWidth as usize;
            let h = if has_color {
                bm.bmHeight as usize
            } else {
                (bm.bmHeight as usize / 2).max(1)
            };
            if w > 256 || h > 256 {
                return None;
            }

            let hdc = CreateCompatibleDC(None);
            if hdc.is_invalid() {
                return None;
            }

            let mut bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w as i32,
                    biHeight: -(h as i32), // top-down
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };

            let mut pixels = vec![0u8; w * h * 4];
            let lines = GetDIBits(
                hdc,
                target_bmp,
                0,
                h as u32,
                Some(pixels.as_mut_ptr().cast()),
                &mut bmi,
                DIB_RGB_COLORS,
            );
            if lines == 0 {
                let _ = DeleteDC(hdc);
                return None;
            }

            // Legacy non-alpha icons store transparency in hbmMask
            let all_zero_alpha = pixels.chunks_exact(4).all(|px| px[3] == 0);
            if all_zero_alpha && has_color && !info.hbmMask.is_invalid() {
                let mut mask_pixels = vec![0u8; w * h * 4];
                let mlines = GetDIBits(
                    hdc,
                    info.hbmMask,
                    0,
                    h as u32,
                    Some(mask_pixels.as_mut_ptr().cast()),
                    &mut bmi,
                    DIB_RGB_COLORS,
                );
                if mlines > 0 {
                    for (px, mpx) in pixels.chunks_exact_mut(4).zip(mask_pixels.chunks_exact(4)) {
                        px[3] = if mpx[0] == 0 { 255 } else { 0 };
                    }
                } else {
                    for px in pixels.chunks_exact_mut(4) {
                        px[3] = 255;
                    }
                }
            }
            let _ = DeleteDC(hdc);

            // Convert BGRA -> RGBA
            for px in pixels.chunks_exact_mut(4) {
                px.swap(0, 2);
            }

            let mut png_bytes = Vec::with_capacity(2048);
            {
                let mut enc = png::Encoder::new(&mut png_bytes, w as u32, h as u32);
                enc.set_color(png::ColorType::Rgba);
                enc.set_depth(png::BitDepth::Eight);
                enc.set_compression(png::Compression::Fast);
                let mut writer = enc.write_header().ok()?;
                writer.write_image_data(&pixels).ok()?;
            }
            Some(format!("data:image/png;base64,{}", BASE64.encode(&png_bytes)))
        })();

        if !info.hbmColor.is_invalid() {
            let _ = DeleteObject(HGDIOBJ(info.hbmColor.0));
        }
        if !info.hbmMask.is_invalid() {
            let _ = DeleteObject(HGDIOBJ(info.hbmMask.0));
        }
        result
    }
}

#[cfg(windows)]
fn extract_icon_data_url_from_file(path: &str, index: i32) -> Option<String> {
    let p = Path::new(path);
    if !p.exists() {
        return None;
    }

    // Direct PNG/WebP/JPG/SVG logo (e.g. Microsoft Store apps)
    let ext = p
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    if ext == "png" {
        if let Ok(bytes) = fs::read(p) {
            if bytes.len() <= 512 * 1024 {
                return Some(format!("data:image/png;base64,{}", BASE64.encode(&bytes)));
            }
        }
    }

    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::Storage::FileSystem::FILE_FLAGS_AND_ATTRIBUTES;
    use windows::Win32::UI::Shell::{
        ExtractIconExW, SHGetFileInfoW, SHFILEINFOW, SHGFI_ICON, SHGFI_LARGEICON,
    };
    use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, HICON};

    let wide: Vec<u16> = OsStr::new(path).encode_wide().chain(Some(0)).collect();
    unsafe {
        let mut hicon = HICON::default();
        let count = ExtractIconExW(PCWSTR(wide.as_ptr()), index, Some(&mut hicon), None, 1);
        if count > 0 && !hicon.is_invalid() {
            let png = hicon_to_png_data_url(hicon);
            let _ = DestroyIcon(hicon);
            if png.is_some() {
                return png;
            }
        }

        // Fallback via Shell icon lookup (handles .ico, .exe without explicit index, etc.)
        let mut sfi = SHFILEINFOW::default();
        let res = SHGetFileInfoW(
            PCWSTR(wide.as_ptr()),
            FILE_FLAGS_AND_ATTRIBUTES(0),
            Some(&mut sfi),
            std::mem::size_of::<SHFILEINFOW>() as u32,
            SHGFI_ICON | SHGFI_LARGEICON,
        );
        if res != 0 && !sfi.hIcon.is_invalid() {
            let png = hicon_to_png_data_url(sfi.hIcon);
            let _ = DestroyIcon(sfi.hIcon);
            return png;
        }
    }
    None
}

#[cfg(windows)]
fn resolve_single_app_icon(req: &AppIconRequest) -> Option<String> {
    // 1. Explicit DisplayIcon or Store PNG logo
    if let Some((path, idx)) = parse_icon_spec(&req.icon_source) {
        if let Some(url) = extract_icon_data_url_from_file(&path, idx) {
            return Some(url);
        }
    }

    // 2. Main executable inside InstallLocation
    if let Some(exe) = find_fallback_exe_in_dir(&req.install_location, &req.name) {
        if let Some(url) = extract_icon_data_url_from_file(&exe, 0) {
            return Some(url);
        }
    }

    // 3. Executable from UninstallString (ignoring generic msiexec/cmd/powershell)
    if let Some(exe) = extract_exe_from_command(&req.uninstall_string) {
        let low = exe.to_ascii_lowercase();
        if !low.contains("msiexec") && !low.contains("cmd.exe") && !low.contains("powershell") {
            if let Some(url) = extract_icon_data_url_from_file(&exe, 0) {
                return Some(url);
            }
        }
    }

    None
}

#[cfg(windows)]
pub fn get_app_icons(requests: &[AppIconRequest]) -> HashMap<String, String> {
    let mut out = HashMap::with_capacity(requests.len());
    let mut missing = Vec::new();

    {
        let cache = icon_cache().read();
        for req in requests {
            if let Some(cached) = cache.get(&req.id) {
                if let Some(ref url) = cached {
                    out.insert(req.id.clone(), url.clone());
                }
            } else {
                missing.push(req);
            }
        }
    }

    if !missing.is_empty() {
        let resolved: Vec<(String, Option<String>)> = missing
            .into_par_iter()
            .map(|req| (req.id.clone(), resolve_single_app_icon(req)))
            .collect();

        let mut cache = icon_cache().write();
        for (id, icon_opt) in resolved {
            if let Some(ref url) = icon_opt {
                out.insert(id.clone(), url.clone());
            }
            cache.insert(id, icon_opt);
        }
    }

    out
}

#[cfg(not(windows))]
pub fn get_app_icons(_requests: &[AppIconRequest]) -> HashMap<String, String> {
    HashMap::new()
}

/// Finds running processes whose executable lives inside the target app's install directory.
#[cfg(windows)]
pub fn find_running_app_processes(install_dir: &str) -> Vec<RunningAppProcess> {
    if !is_safe_app_dir(install_dir) {
        return Vec::new();
    }
    let norm_dir = format!(
        "{}\\",
        install_dir.trim().trim_end_matches('\\').to_ascii_lowercase()
    );

    use windows::core::PWSTR;
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };
    use windows::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_FORMAT,
        PROCESS_QUERY_LIMITED_INFORMATION,
    };

    let mut out = Vec::new();
    let my_pid = std::process::id();

    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return out;
        };
        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        if Process32FirstW(snap, &mut entry).is_ok() {
            loop {
                let pid = entry.th32ProcessID;
                if pid > 4 && pid != my_pid {
                    if let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
                        let mut buf = [0u16; 520];
                        let mut len = buf.len() as u32;
                        let ok = QueryFullProcessImageNameW(
                            h,
                            PROCESS_NAME_FORMAT(0),
                            PWSTR(buf.as_mut_ptr()),
                            &mut len,
                        )
                        .is_ok();
                        let _ = CloseHandle(h);
                        if ok && len > 0 {
                            let exe_path = String::from_utf16_lossy(&buf[..len as usize]);
                            if exe_path.to_ascii_lowercase().starts_with(&norm_dir) {
                                let name_len = entry
                                    .szExeFile
                                    .iter()
                                    .position(|&c| c == 0)
                                    .unwrap_or(entry.szExeFile.len());
                                let name = String::from_utf16_lossy(&entry.szExeFile[..name_len]);
                                out.push(RunningAppProcess {
                                    pid,
                                    name,
                                    exe_path,
                                });
                            }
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
    out
}

#[cfg(not(windows))]
pub fn find_running_app_processes(_install_dir: &str) -> Vec<RunningAppProcess> {
    Vec::new()
}

#[cfg(windows)]
pub fn terminate_processes(pids: &[u32]) -> usize {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{OpenProcess, TerminateProcess, PROCESS_TERMINATE};

    let my_pid = std::process::id();
    let mut killed = 0usize;
    for &pid in pids {
        if pid <= 4 || pid == my_pid {
            continue;
        }
        unsafe {
            if let Ok(h) = OpenProcess(PROCESS_TERMINATE, false, pid) {
                if TerminateProcess(h, 1).is_ok() {
                    killed += 1;
                }
                let _ = CloseHandle(h);
            }
        }
    }
    killed
}

#[cfg(not(windows))]
pub fn terminate_processes(_pids: &[u32]) -> usize {
    0
}

fn calc_path_size(path: &Path) -> u64 {
    if path.is_file() {
        return fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    }
    WalkDir::new(path)
        .max_depth(8)
        .into_iter()
        .flatten()
        .filter(|e| e.file_type().is_file())
        .filter_map(|e| e.metadata().ok())
        .map(|m| m.len())
        .sum()
}

fn clean_app_tokens(app: &InstalledApp) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut push_if_safe = |s: &str| {
        let t = s.trim();
        if !is_protected_token(t)
            && !tokens.iter().any(|x: &String| x.eq_ignore_ascii_case(t))
        {
            tokens.push(t.to_string());
        }
    };

    push_if_safe(&app.name);

    // Strip trailing version / arch decorations like "FooBar 2.3.1 (64-bit)" -> "FooBar"
    let base_name = app
        .name
        .split(['(', '['])
        .next()
        .unwrap_or(&app.name)
        .trim();
    let stripped_ver: String = base_name
        .split_whitespace()
        .take_while(|w| {
            let trimmed = w.trim_start_matches(['v', 'V']);
            !(trimmed.chars().next().map(|c| c.is_ascii_digit()).unwrap_or(false)
                && trimmed.contains('.'))
        })
        .collect::<Vec<_>>()
        .join(" ");
    push_if_safe(&stripped_ver);

    if is_safe_app_dir(&app.install_location) {
        if let Some(folder) = Path::new(&app.install_location)
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
        {
            push_if_safe(&folder);
        }
    }
    tokens
}

#[cfg(windows)]
fn reg_key_exists(
    root: windows::Win32::System::Registry::HKEY,
    subkey: &str,
    sam: windows::Win32::System::Registry::REG_SAM_FLAGS,
) -> bool {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::System::Registry::{RegCloseKey, RegOpenKeyExW, HKEY};

    let wide: Vec<u16> = OsStr::new(subkey).encode_wide().chain(Some(0)).collect();
    let mut hk = HKEY::default();
    let ok = unsafe { RegOpenKeyExW(root, PCWSTR(wide.as_ptr()), 0, sam, &mut hk) }.is_ok();
    if ok {
        unsafe {
            let _ = RegCloseKey(hk);
        }
    }
    ok
}

#[cfg(windows)]
fn scan_reg_values_matching_dir(
    root: windows::Win32::System::Registry::HKEY,
    root_name: &str,
    subkey: &str,
    sam: windows::Win32::System::Registry::REG_SAM_FLAGS,
    install_dir_low: &str,
    reason: &str,
    out: &mut Vec<LeftoverItem>,
    seen: &mut HashSet<String>,
) {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows::core::{PCWSTR, PWSTR};
    use windows::Win32::System::Registry::{
        RegCloseKey, RegEnumValueW, RegOpenKeyExW, HKEY, REG_EXPAND_SZ, REG_SZ,
    };

    let wide: Vec<u16> = OsStr::new(subkey).encode_wide().chain(Some(0)).collect();
    let mut hk = HKEY::default();
    if unsafe { RegOpenKeyExW(root, PCWSTR(wide.as_ptr()), 0, sam, &mut hk) }.is_err() {
        return;
    }

    let mut idx = 0u32;
    loop {
        let mut name_buf = [0u16; 512];
        let mut name_len = name_buf.len() as u32;
        let mut vtype = 0u32;
        let mut data_buf = [0u8; 2048];
        let mut data_len = data_buf.len() as u32;
        let res = unsafe {
            RegEnumValueW(
                hk,
                idx,
                PWSTR(name_buf.as_mut_ptr()),
                &mut name_len,
                None,
                Some(&mut vtype),
                Some(data_buf.as_mut_ptr()),
                Some(&mut data_len),
            )
        };
        idx += 1;
        if res.is_err() {
            break;
        }
        let val_name = String::from_utf16_lossy(&name_buf[..name_len as usize]);
        let mut matched = val_name.to_ascii_lowercase().starts_with(install_dir_low);
        if !matched && (vtype == REG_SZ.0 || vtype == REG_EXPAND_SZ.0) && data_len >= 2 {
            let u16s: Vec<u16> = data_buf[..data_len as usize]
                .chunks_exact(2)
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .collect();
            let end = u16s.iter().position(|&c| c == 0).unwrap_or(u16s.len());
            let val_str = String::from_utf16_lossy(&u16s[..end]).to_ascii_lowercase();
            if val_str.contains(install_dir_low) {
                matched = true;
            }
        }
        if matched {
            let full = format!(r"{}\{}::{}", root_name, subkey, val_name);
            let k_low = full.to_ascii_lowercase();
            if seen.insert(k_low) {
                out.push(LeftoverItem {
                    id: format!("rv:{}", out.len()),
                    kind: "reg_value".into(),
                    path: full,
                    size_bytes: 0,
                    reason: reason.into(),
                    selected: true,
                });
            }
        }
    }

    unsafe {
        let _ = RegCloseKey(hk);
    }
}

/// Deep scan for leftover files, folders, shortcuts, and registry keys/values.
pub fn scan_app_leftovers(app: &InstalledApp) -> LeftoverScanResult {
    let start = Instant::now();
    let tokens = clean_app_tokens(app);
    let publisher_clean = app.publisher.trim();
    let publisher_usable = !is_protected_token(publisher_clean);

    let mut fs_candidates: Vec<(PathBuf, String, bool)> = Vec::new(); // (path, reason, is_dir)
    let mut seen_fs: HashSet<String> = HashSet::new();

    let mut add_fs = |p: PathBuf, reason: &str| {
        if !p.exists() {
            return;
        }
        let s = p.to_string_lossy().trim_end_matches('\\').to_string();
        if !is_safe_delete_path(&s) {
            return;
        }
        let low = s.to_ascii_lowercase();
        if seen_fs.insert(low) {
            let is_dir = p.is_dir();
            fs_candidates.push((p, reason.to_string(), is_dir));
        }
    };

    // 1. Primary install directory
    if is_safe_app_dir(&app.install_location) {
        let p = PathBuf::from(&app.install_location);
        if p.exists() {
            add_fs(p, "安装目录");
        }
    }

    // 2. AppData / LocalAppData / ProgramData / ProgramFiles matching exact tokens or <Publisher>\<Token>
    let base_roots: &[(&str, &str)] = &[
        ("%AppData%", "AppData 配置目录"),
        ("%LocalAppData%", "LocalAppData 缓存目录"),
        ("%ProgramData%", "ProgramData 数据目录"),
        ("%ProgramFiles%", "Program Files 残留目录"),
        ("%ProgramFiles(x86)%", "Program Files (x86) 残留目录"),
    ];

    for (env_base, reason) in base_roots {
        let root_path = PathBuf::from(expand_env_vars(env_base));
        if !root_path.is_dir() {
            continue;
        }
        for tok in &tokens {
            let direct = root_path.join(tok);
            if direct.exists() {
                add_fs(direct, reason);
            }
            if publisher_usable {
                let nested = root_path.join(publisher_clean).join(tok);
                if nested.exists() {
                    add_fs(nested, reason);
                }
            }
        }
    }

    // 3. Start Menu & Desktop shortcuts matching exact app tokens
    let shortcut_roots: &[(&str, &str)] = &[
        ("%AppData%\\Microsoft\\Windows\\Start Menu\\Programs", "开始菜单快捷方式"),
        ("%ProgramData%\\Microsoft\\Windows\\Start Menu\\Programs", "开始菜单快捷方式"),
        ("%UserProfile%\\Desktop", "桌面快捷方式"),
        ("C:\\Users\\Public\\Desktop", "公共桌面快捷方式"),
    ];
    for (env_base, reason) in shortcut_roots {
        let root_path = PathBuf::from(expand_env_vars(env_base));
        let Ok(rd) = fs::read_dir(&root_path) else {
            continue;
        };
        for entry in rd.flatten() {
            let fname = entry.file_name().to_string_lossy().to_string();
            let stem = fname
                .strip_suffix(".lnk")
                .or_else(|| fname.strip_suffix(".LNK"))
                .unwrap_or(&fname);
            let matched = tokens.iter().any(|t| stem.eq_ignore_ascii_case(t));
            if matched {
                add_fs(entry.path(), reason);
            }
        }
    }

    // Calculate sizes in parallel
    let fs_items: Vec<LeftoverItem> = fs_candidates
        .into_par_iter()
        .enumerate()
        .map(|(i, (path, reason, is_dir))| {
            let sz = calc_path_size(&path);
            LeftoverItem {
                id: format!("fs:{}", i),
                kind: if is_dir { "dir".into() } else { "file".into() },
                path: path.to_string_lossy().to_string(),
                size_bytes: sz,
                reason,
                selected: true,
            }
        })
        .collect();

    let total_fs_bytes: u64 = fs_items.iter().map(|i| i.size_bytes).sum();

    // 4. Registry Leftovers
    let mut reg_items: Vec<LeftoverItem> = Vec::new();
    let mut seen_reg: HashSet<String> = HashSet::new();

    #[cfg(windows)]
    {
        use windows::Win32::System::Registry::{
            HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_32KEY, KEY_WOW64_64KEY,
        };

        let mut check_reg_key = |root: windows::Win32::System::Registry::HKEY,
                                 root_name: &str,
                                 sub: &str,
                                 display_sub: &str,
                                 sam: windows::Win32::System::Registry::REG_SAM_FLAGS,
                                 reason: &str| {
            if reg_key_exists(root, sub, sam) {
                let full = format!(r"{}\{}", root_name, display_sub);
                if seen_reg.insert(full.to_ascii_lowercase()) {
                    reg_items.push(LeftoverItem {
                        id: format!("rk:{}", reg_items.len()),
                        kind: "reg_key".into(),
                        path: full,
                        size_bytes: 0,
                        reason: reason.into(),
                        selected: true,
                    });
                }
            }
        };

        // 4a. Original Uninstall entry if still left behind
        if !app.is_store_app && !app.subkey_name.is_empty() {
            match app.hive.as_str() {
                "HKLM64" => {
                    let sub = format!(
                        r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\{}",
                        app.subkey_name
                    );
                    check_reg_key(
                        HKEY_LOCAL_MACHINE,
                        "HKEY_LOCAL_MACHINE",
                        &sub,
                        &sub,
                        KEY_READ | KEY_WOW64_64KEY,
                        "卸载注册表条目",
                    );
                }
                "HKLM32" => {
                    let sub = format!(
                        r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\{}",
                        app.subkey_name
                    );
                    let disp = format!(
                        r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\{}",
                        app.subkey_name
                    );
                    check_reg_key(
                        HKEY_LOCAL_MACHINE,
                        "HKEY_LOCAL_MACHINE",
                        &sub,
                        &disp,
                        KEY_READ | KEY_WOW64_32KEY,
                        "卸载注册表条目 (32位)",
                    );
                }
                "HKCU" => {
                    let sub = format!(
                        r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\{}",
                        app.subkey_name
                    );
                    check_reg_key(
                        HKEY_CURRENT_USER,
                        "HKEY_CURRENT_USER",
                        &sub,
                        &sub,
                        KEY_READ,
                        "当前用户卸载条目",
                    );
                }
                _ => {}
            }
        }

        // 4b. Software config keys (HKCU\Software, HKLM\SOFTWARE, HKLM\SOFTWARE\WOW6432Node)
        for tok in &tokens {
            let sub = format!(r"Software\{}", tok);
            check_reg_key(
                HKEY_CURRENT_USER,
                "HKEY_CURRENT_USER",
                &sub,
                &sub,
                KEY_READ,
                "用户软件配置键",
            );
            let sub_lm = format!(r"SOFTWARE\{}", tok);
            check_reg_key(
                HKEY_LOCAL_MACHINE,
                "HKEY_LOCAL_MACHINE",
                &sub_lm,
                &sub_lm,
                KEY_READ | KEY_WOW64_64KEY,
                "系统软件配置键",
            );
            let disp_lm32 = format!(r"SOFTWARE\WOW6432Node\{}", tok);
            check_reg_key(
                HKEY_LOCAL_MACHINE,
                "HKEY_LOCAL_MACHINE",
                &sub_lm,
                &disp_lm32,
                KEY_READ | KEY_WOW64_32KEY,
                "系统软件配置键 (32位)",
            );

            if publisher_usable {
                let sub_p = format!(r"Software\{}\{}", publisher_clean, tok);
                check_reg_key(
                    HKEY_CURRENT_USER,
                    "HKEY_CURRENT_USER",
                    &sub_p,
                    &sub_p,
                    KEY_READ,
                    "厂商下用户配置键",
                );
                let sub_plm = format!(r"SOFTWARE\{}\{}", publisher_clean, tok);
                check_reg_key(
                    HKEY_LOCAL_MACHINE,
                    "HKEY_LOCAL_MACHINE",
                    &sub_plm,
                    &sub_plm,
                    KEY_READ | KEY_WOW64_64KEY,
                    "厂商下系统配置键",
                );
            }
        }

        // 4c. Startup Run values & MuiCache pointing inside InstallLocation
        if is_safe_app_dir(&app.install_location) {
            let dir_low = format!(
                "{}\\",
                app.install_location
                    .trim()
                    .trim_end_matches('\\')
                    .to_ascii_lowercase()
            );
            scan_reg_values_matching_dir(
                HKEY_CURRENT_USER,
                "HKEY_CURRENT_USER",
                r"Software\Microsoft\Windows\CurrentVersion\Run",
                KEY_READ,
                &dir_low,
                "当前用户自启动项",
                &mut reg_items,
                &mut seen_reg,
            );
            scan_reg_values_matching_dir(
                HKEY_LOCAL_MACHINE,
                "HKEY_LOCAL_MACHINE",
                r"SOFTWARE\Microsoft\Windows\CurrentVersion\Run",
                KEY_READ | KEY_WOW64_64KEY,
                &dir_low,
                "系统自启动项",
                &mut reg_items,
                &mut seen_reg,
            );
            scan_reg_values_matching_dir(
                HKEY_CURRENT_USER,
                "HKEY_CURRENT_USER",
                r"Software\Classes\Local Settings\Software\Microsoft\Windows\Shell\MuiCache",
                KEY_READ,
                &dir_low,
                "Shell MUI 缓存",
                &mut reg_items,
                &mut seen_reg,
            );
        }
    }

    let running_processes = find_running_app_processes(&app.install_location);

    LeftoverScanResult {
        app_id: app.id.clone(),
        app_name: app.name.clone(),
        fs_items,
        reg_items,
        running_processes,
        total_fs_bytes,
        elapsed_ms: start.elapsed().as_millis() as u64,
    }
}

#[cfg(windows)]
fn schedule_delete_on_reboot(path: &Path) -> bool {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::Storage::FileSystem::{MoveFileExW, MOVEFILE_DELAY_UNTIL_REBOOT};

    let wide: Vec<u16> = OsStr::new(path).encode_wide().chain(Some(0)).collect();
    unsafe { MoveFileExW(PCWSTR(wide.as_ptr()), PCWSTR::null(), MOVEFILE_DELAY_UNTIL_REBOOT).is_ok() }
}

#[cfg(not(windows))]
fn schedule_delete_on_reboot(_path: &Path) -> bool {
    false
}

fn clear_readonly_attr(path: &Path) {
    if let Ok(meta) = fs::metadata(path) {
        let mut perm = meta.permissions();
        if perm.readonly() {
            perm.set_readonly(false);
            let _ = fs::set_permissions(path, perm);
        }
    }
}

fn remove_fs_target(path: &Path) -> (bool, bool, u64) {
    // Returns (deleted_immediately, scheduled_for_reboot, freed_bytes)
    let size = calc_path_size(path);
    if path.is_file() {
        clear_readonly_attr(path);
        if fs::remove_file(path).is_ok() {
            return (true, false, size);
        }
        if schedule_delete_on_reboot(path) {
            return (false, true, 0);
        }
        return (false, false, 0);
    }

    // Directory: clear readonly flags and try full removal
    for entry in WalkDir::new(path).contents_first(true).into_iter().flatten() {
        clear_readonly_attr(entry.path());
    }
    if fs::remove_dir_all(path).is_ok() {
        return (true, false, size);
    }

    // Partial removal + schedule locked leftovers on reboot
    let mut freed = 0u64;
    let mut any_scheduled = false;
    for entry in WalkDir::new(path).contents_first(true).into_iter().flatten() {
        let ep = entry.path();
        if ep.is_file() {
            let fsz = entry.metadata().map(|m| m.len()).unwrap_or(0);
            if fs::remove_file(ep).is_ok() {
                freed += fsz;
            } else if schedule_delete_on_reboot(ep) {
                any_scheduled = true;
            }
        } else if ep.is_dir() && fs::remove_dir(ep).is_err() && schedule_delete_on_reboot(ep) {
            any_scheduled = true;
        }
    }
    if !path.exists() {
        (true, false, size)
    } else {
        (false, any_scheduled, freed)
    }
}

#[cfg(windows)]
fn parse_reg_root(full: &str) -> Option<(windows::Win32::System::Registry::HKEY, &str, bool)> {
    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
    let (root_str, rest) = full.split_once('\\')?;
    match root_str.to_ascii_uppercase().as_str() {
        "HKEY_LOCAL_MACHINE" | "HKLM" => {
            if let Some(stripped) = rest.strip_prefix("SOFTWARE\\WOW6432Node\\") {
                Some((HKEY_LOCAL_MACHINE, stripped, true))
            } else if let Some(stripped) = rest.strip_prefix("SOFTWARE\\Wow6432Node\\") {
                Some((HKEY_LOCAL_MACHINE, stripped, true))
            } else {
                Some((HKEY_LOCAL_MACHINE, rest, false))
            }
        }
        "HKEY_CURRENT_USER" | "HKCU" => Some((HKEY_CURRENT_USER, rest, false)),
        _ => None,
    }
}

#[cfg(windows)]
fn delete_registry_key_full(full_path: &str) -> Result<(), String> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::System::Registry::{
        RegCloseKey, RegDeleteTreeW, RegOpenKeyExW, HKEY, KEY_READ, KEY_WRITE, KEY_WOW64_32KEY,
        KEY_WOW64_64KEY,
    };

    let (root, rest, is_32) = parse_reg_root(full_path).ok_or("不支持的注册表根键")?;
    let subkey_actual = if is_32 {
        format!(r"SOFTWARE\{}", rest)
    } else {
        rest.to_string()
    };

    // Safety guard: never allow deleting hive root or top-level SOFTWARE/Uninstall
    let depth = subkey_actual.matches('\\').count();
    let low = subkey_actual.to_ascii_lowercase();
    if depth < 1
        || low == "software"
        || low == r"software\microsoft"
        || low == r"software\microsoft\windows"
        || low == r"software\microsoft\windows\currentversion"
        || low == r"software\microsoft\windows\currentversion\uninstall"
    {
        return Err(format!("拒绝删除受保护注册表键: {}", full_path));
    }

    let (parent_sub, leaf) = subkey_actual
        .rsplit_once('\\')
        .ok_or("无效注册表路径")?;

    let sam = if root == windows::Win32::System::Registry::HKEY_LOCAL_MACHINE {
        if is_32 {
            KEY_READ | KEY_WRITE | KEY_WOW64_32KEY
        } else {
            KEY_READ | KEY_WRITE | KEY_WOW64_64KEY
        }
    } else {
        KEY_READ | KEY_WRITE
    };

    let p_wide: Vec<u16> = OsStr::new(parent_sub)
        .encode_wide()
        .chain(Some(0))
        .collect();
    let l_wide: Vec<u16> = OsStr::new(leaf).encode_wide().chain(Some(0)).collect();

    unsafe {
        let mut parent_hk = HKEY::default();
        RegOpenKeyExW(root, PCWSTR(p_wide.as_ptr()), 0, sam, &mut parent_hk)
            .ok()
            .map_err(|e| format!("打开注册表失败: {e}"))?;
        let del_res = RegDeleteTreeW(parent_hk, PCWSTR(l_wide.as_ptr()));
        let _ = RegCloseKey(parent_hk);
        del_res.ok().map_err(|e| format!("删除注册表键失败: {e}"))
    }
}

#[cfg(windows)]
fn delete_registry_value_full(full_spec: &str) -> Result<(), String> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::System::Registry::{
        RegCloseKey, RegDeleteValueW, RegOpenKeyExW, HKEY, KEY_SET_VALUE, KEY_WOW64_32KEY,
        KEY_WOW64_64KEY,
    };

    let (key_part, val_name) = full_spec
        .split_once("::")
        .ok_or("无效注册表值格式")?;
    let (root, rest, is_32) = parse_reg_root(key_part).ok_or("不支持的注册表根键")?;
    let subkey_actual = if is_32 {
        format!(r"SOFTWARE\{}", rest)
    } else {
        rest.to_string()
    };
    let sam = if root == windows::Win32::System::Registry::HKEY_LOCAL_MACHINE {
        if is_32 {
            KEY_SET_VALUE | KEY_WOW64_32KEY
        } else {
            KEY_SET_VALUE | KEY_WOW64_64KEY
        }
    } else {
        KEY_SET_VALUE
    };

    let k_wide: Vec<u16> = OsStr::new(&subkey_actual)
        .encode_wide()
        .chain(Some(0))
        .collect();
    let v_wide: Vec<u16> = OsStr::new(val_name).encode_wide().chain(Some(0)).collect();

    unsafe {
        let mut hk = HKEY::default();
        RegOpenKeyExW(root, PCWSTR(k_wide.as_ptr()), 0, sam, &mut hk)
            .ok()
            .map_err(|e| format!("打开注册表失败: {e}"))?;
        let res = RegDeleteValueW(hk, PCWSTR(v_wide.as_ptr()));
        let _ = RegCloseKey(hk);
        res.ok().map_err(|e| format!("删除注册表值失败: {e}"))
    }
}

pub fn clean_leftovers(targets: &[LeftoverCleanTarget]) -> LeftoverCleanReport {
    let mut deleted_fs = 0usize;
    let mut scheduled_reboot_fs = 0usize;
    let mut deleted_reg = 0usize;
    let mut freed_bytes = 0u64;
    let mut failed_items = Vec::new();

    for t in targets {
        match t.kind.as_str() {
            "dir" | "file" => {
                if !is_safe_delete_path(&t.path) {
                    failed_items.push(format!("受保护路径已跳过: {}", t.path));
                    continue;
                }
                let p = Path::new(&t.path);
                if !p.exists() {
                    deleted_fs += 1;
                    continue;
                }
                let (del_now, sched, freed) = remove_fs_target(p);
                freed_bytes += freed;
                if del_now {
                    deleted_fs += 1;
                } else if sched {
                    scheduled_reboot_fs += 1;
                } else {
                    failed_items.push(t.path.clone());
                }
            }
            #[cfg(windows)]
            "reg_key" => match delete_registry_key_full(&t.path) {
                Ok(()) => deleted_reg += 1,
                Err(_) => failed_items.push(t.path.clone()),
            },
            #[cfg(windows)]
            "reg_value" => match delete_registry_value_full(&t.path) {
                Ok(()) => deleted_reg += 1,
                Err(_) => failed_items.push(t.path.clone()),
            },
            _ => {}
        }
    }

    LeftoverCleanReport {
        deleted_fs,
        scheduled_reboot_fs,
        deleted_reg,
        failed_items,
        freed_bytes,
    }
}

#[cfg(windows)]
pub fn is_uninstall_entry_present(registry_key: &str) -> bool {
    use windows::Win32::System::Registry::{
        HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_32KEY, KEY_WOW64_64KEY,
    };

    let Some((root, rest, is_32)) = parse_reg_root(registry_key) else {
        return false;
    };
    let subkey_actual = if is_32 {
        format!(r"SOFTWARE\{}", rest)
    } else {
        rest.to_string()
    };
    let sam = if root == HKEY_LOCAL_MACHINE {
        if is_32 {
            KEY_READ | KEY_WOW64_32KEY
        } else {
            KEY_READ | KEY_WOW64_64KEY
        }
    } else {
        KEY_READ
    };
    reg_key_exists(root, &subkey_actual, sam)
}

#[cfg(not(windows))]
pub fn is_uninstall_entry_present(_registry_key: &str) -> bool {
    false
}

#[cfg(windows)]
pub fn remove_uninstall_entry(registry_key: &str) -> Result<(), String> {
    if !registry_key
        .to_ascii_lowercase()
        .contains(r"\microsoft\windows\currentversion\uninstall\")
    {
        return Err("仅允许删除卸载列表注册表条目".into());
    }
    delete_registry_key_full(registry_key)
}

#[cfg(not(windows))]
pub fn remove_uninstall_entry(_registry_key: &str) -> Result<(), String> {
    Err("仅支持 Windows".into())
}

/// Opens Windows Registry Editor directly at the target application's registry key.
#[cfg(windows)]
pub fn jump_to_registry_key(registry_key: &str) -> Result<(), String> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::System::Registry::{
        RegCloseKey, RegCreateKeyExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE,
        REG_OPTION_NON_VOLATILE, REG_SZ,
    };
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    if registry_key.trim().is_empty() {
        return Err("该条目没有对应的注册表路径".into());
    }

    let sub_w: Vec<u16> = OsStr::new(r"Software\Microsoft\Windows\CurrentVersion\Applets\Regedit")
        .encode_wide()
        .chain(Some(0))
        .collect();
    let val_w: Vec<u16> = OsStr::new("LastKey")
        .encode_wide()
        .chain(Some(0))
        .collect();
    let data_w: Vec<u16> = OsStr::new(registry_key)
        .encode_wide()
        .chain(Some(0))
        .collect();

    unsafe {
        let mut hk = HKEY::default();
        if RegCreateKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(sub_w.as_ptr()),
            0,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            None,
            &mut hk,
            None,
        )
        .is_ok()
        {
            let bytes = std::slice::from_raw_parts(
                data_w.as_ptr().cast::<u8>(),
                data_w.len() * std::mem::size_of::<u16>(),
            );
            let _ = RegSetValueExW(hk, PCWSTR(val_w.as_ptr()), 0, REG_SZ, Some(bytes));
            let _ = RegCloseKey(hk);
        }

        let op_w: Vec<u16> = OsStr::new("open").encode_wide().chain(Some(0)).collect();
        let file_w: Vec<u16> = OsStr::new("regedit.exe")
            .encode_wide()
            .chain(Some(0))
            .collect();
        let arg_w: Vec<u16> = OsStr::new("-m").encode_wide().chain(Some(0)).collect();
        let res = ShellExecuteW(
            None,
            PCWSTR(op_w.as_ptr()),
            PCWSTR(file_w.as_ptr()),
            PCWSTR(arg_w.as_ptr()),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        );
        if res.0 as isize <= 32 {
            return Err("打开注册表编辑器失败".into());
        }
    }
    Ok(())
}

#[cfg(not(windows))]
pub fn jump_to_registry_key(_registry_key: &str) -> Result<(), String> {
    Err("仅支持 Windows".into())
}
