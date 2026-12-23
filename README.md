<div align="center">

<img src="src-tauri/icons/icon.png" width="88" height="88" alt="OmniForge Icon" />

# OmniForge

**现代 Windows 11 原生系统工具套件 · Modern Native Windows System Utility Suite**

基于 **Rust + Win32 原生 API + Tauri v2 + Fluent 2 (Mica)** 构建的轻量、高速、零内核驱动一体化桌面客户端。

![Rust](https://img.shields.io/badge/Rust-2021-orange?style=flat-square&logo=rust)
![Tauri](https://img.shields.io/badge/Tauri-v2-24C8DB?style=flat-square&logo=tauri)
![Platform](https://img.shields.io/badge/Platform-Windows%2010%2F11%20x64-0078D4?style=flat-square&logo=windows)
![License](https://img.shields.io/badge/License-MIT-green?style=flat-square)

<br />

<img src="docs/preview.png" alt="OmniForge Preview" width="900" />

</div>

---

## 核心特性

### 1. 空间清理
- 基于 `rayon` 多线程并行扫描系统临时文件、回收站、错误报告与崩溃转储、缩略图缓存、DirectX/NVIDIA/AMD 着色器缓存、浏览器缓存、应用商店缓存、系统更新缓存、传递优化缓存、过期 WinSxS 组件存储等 18 项安全清理规则。
- 彻底剔除高风险破坏性项；清理完成后自动清理空子目录、取消已清理项勾选并保留清晰状态反馈，不强制重复扫描。

### 2. 磁盘健康 (NVMe / SATA SMART)
- 纯 Rust 直接通过 Win32 `IOCTL_STORAGE_QUERY_PROPERTY`（NVMe Health Log Page `0x02`）与 `IOCTL_STORAGE_PREDICT_FAILURE`（SATA SMART）直读物理硬盘硬件传感器，无需第三方内核驱动。
- 实时展示磁盘健康状态与剩余寿命（%）、主控与多点温度传感器（°C）、通电时间/次数、累计读/写入量与日均写入估算、异常断电计数及完整 SMART 原始属性表，支持一键复制硬件诊断报告。

### 3. 内存优化
- 通过 `GlobalMemoryStatusEx`、`GetPerformanceInfo` 与 `ntdll.dll!NtSetSystemInformation` 实现深度系统内存管理。
- 支持 6 大内存区域清理（工作集、系统文件缓存、备用内存列表、低优先级备用列表、已修改页列表、物理内存页合并）、实时内存波形、超阈值自动清理与定时清理策略、清理记录统计。
- 内置高占用进程 Top 榜，支持针对单个进程温和释放工作集内存。

### 4. 多线程高速下载
- 纯用户态 `Tokio + Reqwest (HTTP/2 + rustls)` 引擎，零内核网络驱动，彻底避免内核隔离冲突。
- 支持最高 32 线程 HTTP Range 并发分片直写（免二次合并）、分片进度实时可视化、断点续传持久化、断流指数退避自动重试、单任务限速、批量多链接入队、剪贴板链接自动嗅探、SHA-256 校验及 64-bit 浏览器 Native Messaging 桥接清单导出。

### 5. 瞬时文件搜索
- 管理员模式下调用 Win32 `DeviceIoControl(FSCTL_ENUM_USN_DATA / FSCTL_QUERY_USN_JOURNAL)` 毫秒级直读 NTFS 主文件表（MFT）；标准权限下自动无缝降级为多线程并行遍历。
- **一次建库、持久实时增量同步**：启动时毫秒级加载本地二进制快照并常驻 `ReadDirectoryChangesW` 文件监听，自动增量同步变动与防抖落盘。
- 支持高级组合查询语法（多词 AND、`ext:`、`size:>100mb`、`path:`、`folder:`、`file:`、`!排除词`、正则与大小写敏感）、关键字高亮、键盘快捷导航（`↑/↓/Enter/Delete/Ctrl+C`）及原生右键菜单（打开文件、复制文件地址、安全删除至回收站、呼出 Windows 原生属性窗）。

### 6. 原生 Windows 11 Fluent 2 设计
- 真 **Mica** 云母背板，自动读取 Windows 注册表 `AppsUseLightTheme` 与 `DWM\AccentColor`，启动即同步系统浅色/深色主题与系统强调色，支持顶栏一键切换。
- 原生 `PerMonitorV2` 高分屏渲染、`longPathAware` 长路径支持（突破 260 字符限制）、单文件绿色便携（约 6.7 MB）。

---

## 技术架构

```text
OmniForge
├── src/                         # React 19 + TypeScript + Tailwind CSS v4 (Fluent 2 / WinUI 3 Tokens)
│   ├── App.tsx                  # NavigationView 壳层与全局状态
│   └── components/
│       ├── TitleBar.tsx         # 无边框自定义标题栏与原生 46x40 Win11 窗口控件
│       ├── DashboardView.tsx    # 核心模块概览
│       ├── CleanerView.tsx      # 空间清理工作台
│       ├── DiskHealthView.tsx   # NVMe / SATA SMART 硬件健康监控
│       ├── MemoryView.tsx       # 实时内存波形、6 区域清理与进程瘦身
│       ├── DownloaderView.tsx   # 多线程分片与批量下载管理
│       └── SearchView.tsx       # 瞬时文件搜索、高亮与原生右键菜单
└── src-tauri/                   # Rust 后端 (Tauri v2 + windows 0.58 + tokio + rayon + reqwest)
    └── src/
        ├── cleaner.rs           # 并行扫描清理 + 空目录回收 + 系统组件维护
        ├── disk_health.rs       # IOCTL NVMe Log Page 0x02 & SATA SMART 直读解析
        ├── mem_reduct.rs        # NtSetSystemInformation 内存列表清理 + Top 进程工作集管理
        ├── downloader.rs        # HTTP/2 多分片直写、指数退避重试、断点持久化与 SHA-256
        ├── indexer.rs           # NTFS MFT 枚举 + 快照持久化 + ReadDirectoryChangesW 实时增量同步
        └── system.rs            # Windows 主题/强调色、UAC 提权、Shell 属性弹窗与回收站 API
```

---

## 本地构建

### 环境要求
- Windows 10 / 11 (x64) + Edge WebView2 Runtime（Win11 已内置）
- Rust 1.80+ (`x86_64-pc-windows-msvc`)
- Node.js 20+ 与 `pnpm`

### 开发与打包

```powershell
# 安装前端依赖
pnpm install

# 开发模式（热重载）
pnpm tauri dev

# 构建独立单文件可执行程序（内嵌全部前端资源）
pnpm run build
cd src-tauri
cargo build --release --features custom-protocol

# 或生成 MSI / NSIS 安装包
pnpm tauri build
```

编译产物位于 `src-tauri/target/release/omniforge.exe`，双击即可直接运行；点击左下角「管理员模式」可解锁系统级组件清理、备用内存列表释放与 NTFS MFT 全盘直读。

---

## License

[MIT License](LICENSE)
