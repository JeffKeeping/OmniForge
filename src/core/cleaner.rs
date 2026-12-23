use crate::core::system::{empty_recycle_bin, expand_env_vars, is_elevated};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use walkdir::WalkDir;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum RuleAction {
    Paths {
        roots: Vec<String>,
        patterns: Vec<String>,
        dirs_only: bool,
    },
    RecycleBin,
    ComponentStore,
    EventLogs,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CleanupRule {
    pub id: String,
    pub name: String,
    pub group: String,
    pub description: String,
    pub warning: Option<String>,
    /// 3 = 安全, 2 = 推荐, 1 = 进阶（彻底剔除所有高风险红点清理项）
    pub level: u8,
    pub requires_admin: bool,
    pub action: RuleAction,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MatchedSample {
    pub path: String,
    pub size_bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RuleScanResult {
    pub rule_id: String,
    pub reclaimable_bytes: u64,
    pub file_count: u64,
    pub samples: Vec<MatchedSample>,
    pub status: String,
    pub note: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CleanExecutionItem {
    pub rule_id: String,
    pub rule_name: String,
    pub freed_bytes: u64,
    pub deleted_files: u64,
    pub skipped_files: u64,
    pub success: bool,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CleanExecutionReport {
    pub total_freed_bytes: u64,
    pub total_deleted_files: u64,
    pub total_skipped_files: u64,
    pub elapsed_ms: u64,
    pub items: Vec<CleanExecutionItem>,
}

pub fn builtin_rules() -> Vec<CleanupRule> {
    let user_profile = std::env::var("USERPROFILE").unwrap_or_else(|_| r"C:\Users\Default".into());
    let local_app = std::env::var("LOCALAPPDATA").unwrap_or_default();

    vec![
        CleanupRule {
            id: "win_user_temp".into(),
            name: "系统与用户临时文件".into(),
            group: "临时文件".into(),
            description: "清理用户 Temp 目录与系统 Temp 目录中的临时文件。".into(),
            warning: None,
            level: 3,
            requires_admin: false,
            action: RuleAction::Paths {
                roots: vec![
                    expand_env_vars("%Temp%"),
                    expand_env_vars("%SystemRoot%\\Temp"),
                ],
                patterns: vec![],
                dirs_only: false,
            },
        },
        CleanupRule {
            id: "win_recycle_bin".into(),
            name: "回收站".into(),
            group: "临时文件".into(),
            description: "清空所有本地磁盘的回收站内容。".into(),
            warning: None,
            level: 3,
            requires_admin: false,
            action: RuleAction::RecycleBin,
        },
        CleanupRule {
            id: "win_wer_reports".into(),
            name: "错误报告与崩溃转储".into(),
            group: "系统".into(),
            description: "清理 Windows 错误报告队列、CrashDumps 与内核转储文件。".into(),
            warning: None,
            level: 3,
            requires_admin: false,
            action: RuleAction::Paths {
                roots: vec![
                    format!("{}\\Microsoft\\Windows\\WER", local_app),
                    format!("{}\\CrashDumps", local_app),
                    expand_env_vars("%ProgramData%\\Microsoft\\Windows\\WER"),
                    expand_env_vars("%SystemRoot%\\LiveKernelReports"),
                    expand_env_vars("%SystemRoot%\\Minidump"),
                ],
                patterns: vec![],
                dirs_only: false,
            },
        },
        CleanupRule {
            id: "win_thumbnails".into(),
            name: "缩略图与图标缓存".into(),
            group: "缓存".into(),
            description: "清理资源管理器缩略图与图标数据库缓存。".into(),
            warning: None,
            level: 2,
            requires_admin: false,
            action: RuleAction::Paths {
                roots: vec![format!("{}\\Microsoft\\Windows\\Explorer", local_app)],
                patterns: vec!["thumbcache_*.db".into(), "iconcache_*.db".into()],
                dirs_only: false,
            },
        },
        CleanupRule {
            id: "gpu_shader_cache".into(),
            name: "图形着色器缓存".into(),
            group: "缓存".into(),
            description: "清理 DirectX、NVIDIA 与 AMD 图形着色器缓存。".into(),
            warning: None,
            level: 2,
            requires_admin: false,
            action: RuleAction::Paths {
                roots: vec![
                    format!("{}\\D3DSCache", local_app),
                    format!("{}\\NVIDIA\\DXCache", local_app),
                    format!("{}\\NVIDIA\\GLCache", local_app),
                    format!("{}\\AMD\\DxCache", local_app),
                ],
                patterns: vec![],
                dirs_only: false,
            },
        },
        CleanupRule {
            id: "browser_cache".into(),
            name: "浏览器网页与 GPU 缓存".into(),
            group: "缓存".into(),
            description: "清理 Edge 与 Chrome 缓存目录，保留登录态与书签。".into(),
            warning: None,
            level: 2,
            requires_admin: false,
            action: RuleAction::Paths {
                roots: vec![
                    format!("{}\\Microsoft\\Edge\\User Data\\Default\\Cache", local_app),
                    format!("{}\\Microsoft\\Edge\\User Data\\Default\\Code Cache", local_app),
                    format!("{}\\Microsoft\\Edge\\User Data\\Default\\GPUCache", local_app),
                    format!("{}\\Google\\Chrome\\User Data\\Default\\Cache", local_app),
                    format!("{}\\Google\\Chrome\\User Data\\Default\\Code Cache", local_app),
                    format!("{}\\Google\\Chrome\\User Data\\Default\\GPUCache", local_app),
                ],
                patterns: vec![],
                dirs_only: false,
            },
        },
        CleanupRule {
            id: "dev_package_caches".into(),
            name: "开发包管理器缓存".into(),
            group: "缓存".into(),
            description: "清理 pip、npm 与 NuGet 下载缓存。".into(),
            warning: None,
            level: 1,
            requires_admin: false,
            action: RuleAction::Paths {
                roots: vec![
                    format!("{}\\pip\\cache", local_app),
                    format!("{}\\npm-cache", local_app),
                    format!("{}\\NuGet\\v3-cache", local_app),
                    format!("{}\\.npm\\_cacache", user_profile),
                ],
                patterns: vec![],
                dirs_only: false,
            },
        },
        CleanupRule {
            id: "win_update_download".into(),
            name: "Windows 更新下载缓存".into(),
            group: "系统更新".into(),
            description: "清理已安装更新残留的安装包缓存。".into(),
            warning: None,
            level: 2,
            requires_admin: true,
            action: RuleAction::Paths {
                roots: vec![expand_env_vars("%SystemRoot%\\SoftwareDistribution\\Download")],
                patterns: vec![],
                dirs_only: false,
            },
        },
        CleanupRule {
            id: "win_delivery_opt".into(),
            name: "传递优化缓存".into(),
            group: "系统更新".into(),
            description: "清理 Windows 传递优化下载缓存。".into(),
            warning: None,
            level: 2,
            requires_admin: true,
            action: RuleAction::Paths {
                roots: vec![expand_env_vars(
                    "%SystemRoot%\\ServiceProfiles\\NetworkService\\AppData\\Local\\Microsoft\\Windows\\DeliveryOptimization\\Cache",
                )],
                patterns: vec![],
                dirs_only: false,
            },
        },
        CleanupRule {
            id: "win_logs".into(),
            name: "系统与安装日志".into(),
            group: "临时文件".into(),
            description: "清理系统 Logs 与 Panther 历史日志。".into(),
            warning: None,
            level: 3,
            requires_admin: true,
            action: RuleAction::Paths {
                roots: vec![
                    expand_env_vars("%SystemRoot%\\Logs"),
                    expand_env_vars("%SystemRoot%\\Panther"),
                ],
                patterns: vec!["*.log".into(), "*.etl".into(), "*.cab".into()],
                dirs_only: false,
            },
        },
        CleanupRule {
            id: "win_prefetch".into(),
            name: "预读取缓存".into(),
            group: "缓存".into(),
            description: "清理旧程序残留的 Prefetch 记录。".into(),
            warning: None,
            level: 1,
            requires_admin: true,
            action: RuleAction::Paths {
                roots: vec![expand_env_vars("%SystemRoot%\\Prefetch")],
                patterns: vec!["*.pf".into()],
                dirs_only: false,
            },
        },
        CleanupRule {
            id: "win_old_os".into(),
            name: "旧版 Windows 安装备份".into(),
            group: "系统更新".into(),
            description: "清理系统升级遗留的 Windows.old 目录。".into(),
            warning: Some("删除后无法回滚到上一版本 Windows。".into()),
            level: 2,
            requires_admin: true,
            action: RuleAction::Paths {
                roots: vec![expand_env_vars("%SystemDrive%\\Windows.old")],
                patterns: vec![],
                dirs_only: false,
            },
        },
        CleanupRule {
            id: "win_driver_extracts".into(),
            name: "驱动安装包解压残留".into(),
            group: "临时文件".into(),
            description: "清理显卡与芯片组驱动安装解压目录。".into(),
            warning: None,
            level: 2,
            requires_admin: false,
            action: RuleAction::Paths {
                roots: vec![
                    expand_env_vars("%SystemDrive%\\NVIDIA"),
                    expand_env_vars("%SystemDrive%\\AMD"),
                    expand_env_vars("%SystemDrive%\\Intel\\Logs"),
                ],
                patterns: vec![],
                dirs_only: false,
            },
        },
        CleanupRule {
            id: "component_store_cleanup".into(),
            name: "过期系统组件存储".into(),
            group: "系统".into(),
            description: "安全清理 WinSxS 中已被取代的旧组件。".into(),
            warning: None,
            level: 2,
            requires_admin: true,
            action: RuleAction::ComponentStore,
        },
        CleanupRule {
            id: "win_event_logs".into(),
            name: "系统事件日志".into(),
            group: "系统".into(),
            description: "清空应用、系统与安装事件日志通道。".into(),
            warning: None,
            level: 1,
            requires_admin: true,
            action: RuleAction::EventLogs,
        },
        CleanupRule {
            id: "win_store_cache".into(),
            name: "Microsoft Store 应用商店缓存".into(),
            group: "缓存".into(),
            description: "清理应用商店下载与界面本地缓存。".into(),
            warning: None,
            level: 3,
            requires_admin: false,
            action: RuleAction::Paths {
                roots: vec![format!(
                    "{}\\Packages\\Microsoft.WindowsStore_8wekyb3d8bbwe\\LocalCache",
                    local_app
                )],
                patterns: vec![],
                dirs_only: false,
            },
        },
        CleanupRule {
            id: "win_defender_history".into(),
            name: "安全中心扫描历史日志".into(),
            group: "临时文件".into(),
            description: "清理 Windows 安全中心过期的历史扫描日志。".into(),
            warning: None,
            level: 2,
            requires_admin: true,
            action: RuleAction::Paths {
                roots: vec![expand_env_vars(
                    "%ProgramData%\\Microsoft\\Windows Defender\\Scans\\History\\Results\\Resource",
                )],
                patterns: vec![],
                dirs_only: false,
            },
        },
        CleanupRule {
            id: "win_font_cache".into(),
            name: "系统字体缓存".into(),
            group: "缓存".into(),
            description: "清理 Windows 字体服务缓存，下次启动自动重建。".into(),
            warning: None,
            level: 2,
            requires_admin: true,
            action: RuleAction::Paths {
                roots: vec![expand_env_vars(
                    "%SystemRoot%\\ServiceProfiles\\LocalService\\AppData\\Local\\FontCache",
                )],
                patterns: vec!["*.dat".into()],
                dirs_only: false,
            },
        },
    ]
}

fn matches_any_pattern(file_name: &str, patterns: &[String]) -> bool {
    if patterns.is_empty() {
        return true;
    }
    let lower = file_name.to_lowercase();
    patterns.iter().any(|p| {
        let lp = p.to_lowercase();
        if let Ok(pat) = glob::Pattern::new(&lp) {
            pat.matches(&lower)
        } else {
            lower.contains(&lp)
        }
    })
}

pub fn scan_rules(rules: &[CleanupRule]) -> Vec<RuleScanResult> {
    let admin = is_elevated();
    rules
        .par_iter()
        .map(|rule| scan_single_rule(rule, admin))
        .collect()
}

fn scan_single_rule(rule: &CleanupRule, admin: bool) -> RuleScanResult {
    match &rule.action {
        RuleAction::Paths {
            roots,
            patterns,
            dirs_only,
        } => {
            let mut total_bytes = 0u64;
            let mut count = 0u64;
            let mut samples: Vec<MatchedSample> = Vec::new();
            let mut existing_roots = 0usize;

            for root in roots {
                let p = Path::new(root);
                if !p.exists() {
                    continue;
                }
                existing_roots += 1;
                if *dirs_only && !patterns.is_empty() {
                    if let Ok(rd) = fs::read_dir(p) {
                        for entry in rd.flatten() {
                            let fname = entry.file_name().to_string_lossy().to_string();
                            if entry.path().is_dir() && matches_any_pattern(&fname, patterns) {
                                let (sz, cnt) = dir_size_quick(&entry.path(), 5000);
                                total_bytes += sz;
                                count += cnt;
                                samples.push(MatchedSample {
                                    path: entry.path().to_string_lossy().to_string(),
                                    size_bytes: sz,
                                });
                            }
                        }
                    }
                    continue;
                }

                for entry in WalkDir::new(p)
                    .follow_links(false)
                    .max_depth(8)
                    .into_iter()
                    .flatten()
                {
                    if entry.file_type().is_file() {
                        let fname = entry.file_name().to_string_lossy();
                        if !matches_any_pattern(&fname, patterns) {
                            continue;
                        }
                        if let Ok(meta) = entry.metadata() {
                            let sz = meta.len();
                            total_bytes += sz;
                            count += 1;
                            if samples.len() < 40 {
                                samples.push(MatchedSample {
                                    path: entry.path().to_string_lossy().to_string(),
                                    size_bytes: sz,
                                });
                            } else if let Some((min_idx, min_item)) = samples
                                .iter()
                                .enumerate()
                                .min_by_key(|(_, s)| s.size_bytes)
                            {
                                if sz > min_item.size_bytes {
                                    samples[min_idx] = MatchedSample {
                                        path: entry.path().to_string_lossy().to_string(),
                                        size_bytes: sz,
                                    };
                                }
                            }
                        }
                    }
                }
            }

            samples.sort_by(|a, b| b.size_bytes.cmp(&a.size_bytes));
            samples.truncate(20);

            let status = if rule.requires_admin && !admin && count == 0 && existing_roots > 0 {
                "needs_admin"
            } else if count == 0 {
                "empty"
            } else {
                "ready"
            };
            let note = if status == "needs_admin" {
                "需要管理员权限".into()
            } else if count == 0 {
                "无需清理".into()
            } else {
                format!("{} 个项目", count)
            };

            RuleScanResult {
                rule_id: rule.id.clone(),
                reclaimable_bytes: total_bytes,
                file_count: count,
                samples,
                status: status.into(),
                note,
            }
        }
        RuleAction::RecycleBin => {
            let mut total = 0u64;
            let mut count = 0u64;
            for d in crate::core::system::list_drives() {
                if d.drive_type == "Fixed" {
                    let rb = PathBuf::from(&d.root).join("$Recycle.Bin");
                    let (sz, cnt) = dir_size_quick(&rb, 4000);
                    total += sz;
                    count += cnt;
                }
            }
            RuleScanResult {
                rule_id: rule.id.clone(),
                reclaimable_bytes: total,
                file_count: count,
                samples: vec![],
                status: if count > 0 { "ready" } else { "empty" }.into(),
                note: if count > 0 {
                    format!("{} 个项目", count)
                } else {
                    "已清空".into()
                },
            }
        }
        RuleAction::ComponentStore => RuleScanResult {
            rule_id: rule.id.clone(),
            reclaimable_bytes: 0,
            file_count: 1,
            samples: vec![],
            status: if admin { "estimated" } else { "needs_admin" }.into(),
            note: if admin { "就绪".into() } else { "需要管理员权限".into() },
        },
        RuleAction::EventLogs => RuleScanResult {
            rule_id: rule.id.clone(),
            reclaimable_bytes: 0,
            file_count: 1,
            samples: vec![],
            status: if admin { "estimated" } else { "needs_admin" }.into(),
            note: if admin { "就绪".into() } else { "需要管理员权限".into() },
        },
    }
}

fn dir_size_quick(path: &Path, max_files: usize) -> (u64, u64) {
    if !path.exists() {
        return (0, 0);
    }
    let mut bytes = 0u64;
    let mut count = 0u64;
    for entry in WalkDir::new(path).follow_links(false).into_iter().flatten() {
        if entry.file_type().is_file() {
            if let Ok(m) = entry.metadata() {
                bytes += m.len();
                count += 1;
                if count as usize >= max_files {
                    break;
                }
            }
        }
    }
    (bytes, count)
}

pub fn execute_cleanup(rules: &[CleanupRule], selected_ids: &[String]) -> CleanExecutionReport {
    let start = std::time::Instant::now();
    let selected_set: HashSet<&str> = selected_ids.iter().map(|s| s.as_str()).collect();
    let active_rules: Vec<&CleanupRule> = rules
        .iter()
        .filter(|r| selected_set.contains(r.id.as_str()))
        .collect();

    let mut items = Vec::new();
    let mut total_freed = 0u64;
    let mut total_deleted = 0u64;
    let mut total_skipped = 0u64;

    for rule in active_rules {
        let res = execute_single_rule(rule);
        total_freed += res.freed_bytes;
        total_deleted += res.deleted_files;
        total_skipped += res.skipped_files;
        items.push(res);
    }

    CleanExecutionReport {
        total_freed_bytes: total_freed,
        total_deleted_files: total_deleted,
        total_skipped_files: total_skipped,
        elapsed_ms: start.elapsed().as_millis() as u64,
        items,
    }
}

fn execute_single_rule(rule: &CleanupRule) -> CleanExecutionItem {
    match &rule.action {
        RuleAction::Paths {
            roots,
            patterns,
            dirs_only,
        } => {
            let freed = Arc::new(AtomicU64::new(0));
            let deleted = Arc::new(AtomicU64::new(0));
            let skipped = Arc::new(AtomicU64::new(0));

            for root in roots {
                let p = Path::new(root);
                if !p.exists() {
                    continue;
                }
                if *dirs_only && !patterns.is_empty() {
                    if let Ok(rd) = fs::read_dir(p) {
                        for entry in rd.flatten() {
                            let fname = entry.file_name().to_string_lossy().to_string();
                            if entry.path().is_dir() && matches_any_pattern(&fname, patterns) {
                                let (sz, cnt) = dir_size_quick(&entry.path(), 50000);
                                if fs::remove_dir_all(entry.path()).is_ok() {
                                    freed.fetch_add(sz, Ordering::Relaxed);
                                    deleted.fetch_add(cnt.max(1), Ordering::Relaxed);
                                } else {
                                    skipped.fetch_add(1, Ordering::Relaxed);
                                }
                            }
                        }
                    }
                    continue;
                }

                let files: Vec<PathBuf> = WalkDir::new(p)
                    .follow_links(false)
                    .max_depth(8)
                    .into_iter()
                    .flatten()
                    .filter(|e| {
                        e.file_type().is_file()
                            && matches_any_pattern(&e.file_name().to_string_lossy(), patterns)
                    })
                    .map(|e| e.into_path())
                    .collect();

                files.par_iter().for_each(|fp| {
                    let sz = fs::metadata(fp).map(|m| m.len()).unwrap_or(0);
                    if fs::remove_file(fp).is_ok() {
                        freed.fetch_add(sz, Ordering::Relaxed);
                        deleted.fetch_add(1, Ordering::Relaxed);
                    } else {
                        skipped.fetch_add(1, Ordering::Relaxed);
                    }
                });

                // Prune now-empty subdirectories bottom-up (never removes root itself)
                if patterns.is_empty() {
                    let mut dirs: Vec<PathBuf> = WalkDir::new(p)
                        .follow_links(false)
                        .max_depth(8)
                        .min_depth(1)
                        .into_iter()
                        .flatten()
                        .filter(|e| e.file_type().is_dir())
                        .map(|e| e.into_path())
                        .collect();
                    dirs.sort_by(|a, b| b.components().count().cmp(&a.components().count()));
                    for d in dirs {
                        let _ = fs::remove_dir(&d);
                    }
                }
            }

            let f = freed.load(Ordering::Relaxed);
            let d = deleted.load(Ordering::Relaxed);
            let s = skipped.load(Ordering::Relaxed);
            CleanExecutionItem {
                rule_id: rule.id.clone(),
                rule_name: rule.name.clone(),
                freed_bytes: f,
                deleted_files: d,
                skipped_files: s,
                success: true,
                message: format!("已清理 {} 个文件（跳过 {} 项）", d, s),
            }
        }
        RuleAction::RecycleBin => match empty_recycle_bin() {
            Ok(_) => CleanExecutionItem {
                rule_id: rule.id.clone(),
                rule_name: rule.name.clone(),
                freed_bytes: 0,
                deleted_files: 1,
                skipped_files: 0,
                success: true,
                message: "回收站已清空".into(),
            },
            Err(e) => CleanExecutionItem {
                rule_id: rule.id.clone(),
                rule_name: rule.name.clone(),
                freed_bytes: 0,
                deleted_files: 0,
                skipped_files: 1,
                success: false,
                message: e,
            },
        },
        RuleAction::ComponentStore => {
            if !is_elevated() {
                return CleanExecutionItem {
                    rule_id: rule.id.clone(),
                    rule_name: rule.name.clone(),
                    freed_bytes: 0,
                    deleted_files: 0,
                    skipped_files: 1,
                    success: false,
                    message: "需要管理员权限".into(),
                };
            }
            match Command::new("dism.exe")
                .args(["/Online", "/Cleanup-Image", "/StartComponentCleanup"])
                .output()
            {
                Ok(out) if out.status.success() => CleanExecutionItem {
                    rule_id: rule.id.clone(),
                    rule_name: rule.name.clone(),
                    freed_bytes: 0,
                    deleted_files: 1,
                    skipped_files: 0,
                    success: true,
                    message: "组件存储清理完成".into(),
                },
                Ok(out) => CleanExecutionItem {
                    rule_id: rule.id.clone(),
                    rule_name: rule.name.clone(),
                    freed_bytes: 0,
                    deleted_files: 0,
                    skipped_files: 1,
                    success: false,
                    message: format!("执行返回错误 ({})", out.status),
                },
                Err(e) => CleanExecutionItem {
                    rule_id: rule.id.clone(),
                    rule_name: rule.name.clone(),
                    freed_bytes: 0,
                    deleted_files: 0,
                    skipped_files: 1,
                    success: false,
                    message: format!("系统清理命令失败: {e}"),
                },
            }
        }
        RuleAction::EventLogs => {
            if !is_elevated() {
                return CleanExecutionItem {
                    rule_id: rule.id.clone(),
                    rule_name: rule.name.clone(),
                    freed_bytes: 0,
                    deleted_files: 0,
                    skipped_files: 1,
                    success: false,
                    message: "需要管理员权限".into(),
                };
            }
            let channels = ["Application", "System", "Setup"];
            let mut cleared = 0u64;
            for ch in channels {
                if Command::new("wevtutil.exe")
                    .args(["cl", ch])
                    .output()
                    .map(|o| o.status.success())
                    .unwrap_or(false)
                {
                    cleared += 1;
                }
            }
            CleanExecutionItem {
                rule_id: rule.id.clone(),
                rule_name: rule.name.clone(),
                freed_bytes: 0,
                deleted_files: cleared,
                skipped_files: 0,
                success: true,
                message: format!("已清空 {} 个日志通道", cleared),
            }
        }
    }
}
