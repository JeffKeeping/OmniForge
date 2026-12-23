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

### 2. 应用卸载与深度残留清理
- 直接枚举 Windows 64 位、32 位（WOW6432Node）、当前用户注册表卸载项以及按需读取 Microsoft Store / MSIX 商店应用，通过 Win32 `ExtractIconExW` / `SHGetFileInfoW` + GDI 并行提取并缓存原生应用图标，支持按应用程序、最近安装、商店应用、系统组件与隐藏组件分类检索。
- 支持标准卸载、静默卸载与强制删除痕迹；启动内置卸载程序后非阻塞监测注册表条目变更，卸载完毕自动刷新列表并弹出「扫描残留 / 取消」确认框，深度扫描安装目录、AppData/LocalAppData/ProgramData、桌面与开始菜单快捷方式、软件注册表键、自启动项与 MUI 缓存。
- 自动检测安装目录下的运行中占用进程并提供一键终止；无法即时删除的占用文件自动调用 `MoveFileExW(MOVEFILE_DELAY_UNTIL_REBOOT)` 安排重启删除；支持一键定位安装目录与直接跳转注册表编辑器（`regedit`）。

### 3. 磁盘健康 (NVMe / SATA SMART)
- 纯 Rust 直接通过 Win32 `IOCTL_STORAGE_QUERY_PROPERTY`（NVMe Health Log Page `0x02`）与 `IOCTL_STORAGE_PREDICT_FAILURE`（SATA SMART）直读物理硬盘硬件传感器，无需第三方内核驱动。
- 展示磁盘健康状态与剩余寿命（%）、主控与多点温度传感器（°C）、通电时间/次数、累计读/写入量与日均写入估算、异常断电计数及完整 SMART 原始属性表，支持手动刷新与一键复制硬件诊断报告。

### 4. 内存优化
- 通过 `GlobalMemoryStatusEx`、`GetPerformanceInfo` 与 `ntdll.dll!NtSetSystemInformation` 实现深度系统内存管理。
- 支持 6 大内存区域清理（工作集、系统文件缓存、备用内存列表、低优先级备用列表、已修改页列表、物理内存页合并）、可选超阈值/定时自动清理、清理记录统计及高占用进程工作集单独释放；默认无后台常驻轮询。

### 5. 多线程高速下载
- 纯用户态 `Tokio + Reqwest (rustls)` 多 TCP 连接池引擎，零内核网络驱动，彻底避免内核隔离冲突。
- 支持最高 **64 线程**独立 TCP 连接并行 HTTP Range 分片、**动态任务窃取**（空闲线程实时切分慢分片消除尾段卡顿）、512 KB 异步合并写盘与 NTFS 稀疏瞬时预分配、跨域名重定向 Referer 保护与 **403 防盗链智能 Referer 自动回退**、断点续传持久化、断流重试、单任务限速、批量入队、剪贴板链接嗅探、SHA-256 校验及 64-bit 浏览器 Native Messaging 桥接清单导出。

### 6. 瞬时文件搜索
- 管理员模式下调用 Win32 `DeviceIoControl(FSCTL_ENUM_USN_DATA / FSCTL_QUERY_USN_JOURNAL)` 毫秒级直读 NTFS 主文件表（MFT）；标准权限下自动无缝降级为多线程并行遍历。
- **紧凑 Arena 持久化与按需卸载**：采用无每条堆分配的紧凑 `index_v3.bin` 存储格式，启动时不加载索引，进入搜索页按需秒开，离开搜索页或最小化至托盘时自动卸载并归还工作集内存。
- 支持高级组合查询语法（多词 AND、`ext:`、`size:>100mb`、`path:`、`folder:`、`file:`、`!排除词`、正则与大小写敏感）、关键字高亮、键盘快捷导航（`↑/↓/Enter/Delete/Ctrl+C`）及原生右键菜单（打开文件、复制文件地址、安全删除至回收站、呼出 Windows 原生属性窗）。

### 7. 原生 Windows 11 Fluent 2 设计与系统托盘
- 真 **Mica** 云母背板，自动读取 Windows 注册表 `AppsUseLightTheme` 与 `DWM\AccentColor`，启动即同步系统浅色/深色主题与系统强调色，支持顶栏一键切换。
- **点击关闭按钮隐藏至系统托盘（隐藏的图标）**：保留后台极低内存待命（主进程约 4–5 MB），单击托盘图标瞬时恢复窗口，右键支持快速清理内存与彻底退出。
- 原生 `PerMonitorV2` 高分屏渲染、`longPathAware` 长路径支持（突破 260 字符限制）。

---

## 技术架构

```text
OmniForge
├── src/                         # React 19 + TypeScript + Tailwind CSS v4 (Fluent 2 / WinUI 3 Tokens)
│   ├── App.tsx                  # NavigationView 壳层与全局状态
│   └── components/
│       ├── TitleBar.tsx         # 无边框自定义标题栏与原生 46x40 Win11 窗口控件
│       ├── DashboardView.tsx    # 6 大核心模块概览
│       ├── CleanerView.tsx      # 空间清理工作台
│       ├── UninstallerView.tsx  # 应用卸载与残留清理向导
│       ├── DiskHealthView.tsx   # NVMe / SATA SMART 硬件健康监控
│       ├── MemoryView.tsx       # 6 区域内存清理与进程瘦身
│       ├── DownloaderView.tsx   # 多线程分片与批量下载管理
│       └── SearchView.tsx       # 瞬时文件搜索、高亮与原生右键菜单
└── src-tauri/                   # Rust 后端 (Tauri v2 + windows 0.58 + tokio + rayon + reqwest)
    └── src/
        ├── cleaner.rs           # 并行扫描清理 + 空目录回收 + 系统组件维护
        ├── uninstaller.rs       # 注册表三路枚举、Store 应用管理、深度残留扫描与重启延迟删除
        ├── disk_health.rs       # IOCTL NVMe Log Page 0x02 & SATA SMART 直读解析
        ├── mem_reduct.rs        # NtSetSystemInformation 内存列表清理 + Top 进程工作集管理
        ├── downloader.rs        # 独立多 TCP 64 线程动态窃取、403 智能 Referer、稀疏预分配与 SHA-256
        ├── indexer.rs           # NTFS MFT 枚举 + 紧凑 Arena 持久化 + 按需加载卸载
        └── system.rs            # Windows 主题/强调色、UAC 提权、Shell 属性弹窗与工作集归还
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
