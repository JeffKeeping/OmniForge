# OmniForge

**100% Pure Rust** 原生 Windows 11 系统工具套件。基于原生 GPU 渲染（`eframe` / `egui`）与 Win32 / NT 内核 API 编写，彻底摆脱 WebView2 与前端运行时依赖，单文件体积 **6.67 MB**，安装包仅 **2.82 MB**，常驻内存实测低至 **14.4 MB**。

遵循 Windows 11 Fluent 2 设计语言，支持原生 DWM Mica / Acrylic 材质、系统主题自适应、圆角标题栏、平滑微动效，以及覆盖全部模块的 Windows 11 风格系统托盘右键弹出菜单。

---

## 核心优势（v2.0.0 纯 Rust 重构）

| 指标 | v1.x (WebView2 + React) | v2.0.0 (100% Pure Rust) |
| --- | --- | --- |
| 编程语言占比 | Rust ~59% / TS+CSS ~41% | **Rust ~99%** |
| 运行时依赖 | Microsoft Edge WebView2 | **零外部运行时依赖** |
| 常规待机私密工作集 (RAM) | ~74 MB（含 WebView2 进程组） | **14.4 MB** |
| 后台轮询开销 | 按需静默 | **默认零后台轮询** |
| Windows x64 安装包体积 | ~4.2 MB | **2.82 MB** |

---

## 功能界面与详细介绍

### 1. 概览（Overview）

采用 Windows 11 Fluent 2 三列卡片矩阵，支持悬停微抬升、图标微动效与快捷键直达（`Alt+1` ~ `Alt+7`，`Ctrl+K` 瞬时打开文件搜索），侧边栏内置流畅滑动指示条与一键开启管理员权限入口。

![概览](docs/preview.png)

---

### 2. 空间清理（Space Cleaner）

内置 18 项安全、推荐与进阶清理规则，覆盖系统与用户临时文件、回收站、错误报告与崩溃转储、缩略图与图标缓存、DirectX/GPU 着色器缓存、浏览器网页缓存、开发包管理器缓存、Windows 更新下载缓存与系统日志。

- 多线程 Rayon 并行扫描，支持按分类筛选与展开查看命中样本
- 彻底剔除高风险破坏性项，清理完成后自动取消已清理项勾选且不重复自动扫描

![空间清理](docs/cleaner.png)

---

### 3. 应用卸载（Application Uninstaller）

深度枚举 64 位 / 32 位注册表应用、最近安装项、Microsoft Store 应用、系统组件与隐藏组件，直接提取 Windows 原生应用图标并上传 GPU 纹理渲染。

- 非阻塞调用内置卸载程序，自动监听卸载注册表项消失并弹出「卸载完成：扫描残留 / 取消」引导
- 深度残留扫描与强制删除引擎：覆盖安装目录、AppData、ProgramData、开始菜单及注册表残留，支持占用进程一键结束与 `MoveFileExW` 重启删除调度

![应用卸载](docs/uninstaller.png)

---

### 4. 磁盘健康（Disk Health / S.M.A.R.T.）

直接通过 Win32 `IOCTL_STORAGE_QUERY_PROPERTY` 与底层协议查询读取物理磁盘 NVMe Health Log Page `0x02` 与 SATA S.M.A.R.T. 数据。

- 实时呈现健康度百分比、实时温度、通电时长、固件版本、序列号、累计读写量、日均写入量与异常断电次数
- 完整 S.M.A.R.T. 属性明细表，支持一键复制纯文本体检报告

![磁盘健康](docs/disk_health.png)

---

### 5. 内存优化（Memory Optimizer）

基于 Windows NT 内核 `NtSetSystemInformation`（`SystemMemoryListInformation` / `SystemFileCacheInformation` / `SystemCombinePhysicalMemoryInformation`）实现 6 大内存区域释放：工作集、系统文件缓存、备用内存列表、低优先级备用列表、已修改页列表与内存页合并。

- 默认关闭后台轮询，无冗余实时曲线，零闲置开销
- 支持可选的超阈值自动清理与定时清理（15m / 30m / 60m）
- 清理记录持久化保存至本地，跨页面切换与重启不丢失；支持针对高占用进程单独释放工作集

![内存优化](docs/memory.png)

---

### 6. 高速下载（Multi-Thread Downloader）

高并发 HTTP/1.1 多独立 TCP 拥塞窗口分片引擎（最高 64 线程），结合动态任务窃取（Work-Stealing）、512 KB 异步合并写缓冲、NTFS 稀疏文件预分配与断点续传状态持久化。

- 内置 `403` 防盗链智能 `Referer` 自动回退恢复机制
- 支持单链接探测、批量链接导入、分类筛选、剪贴板链接监听、SHA-256 完整性校验与浏览器 Native Messaging 桥接导出

![高速下载](docs/downloader.png)

---

### 7. 文件搜索（Instant File Search）

采用 NTFS MFT 直接枚举结合 32 字节紧凑条目 + 连续字符串 Arena（`index_v3.bin`），轻松承载 50 万+ 文件索引，实现毫秒级瞬时关键词、正则与扩展名检索。

- 按需懒加载索引，离开搜索页或最小化至托盘时自动卸载内存索引并修剪工作集
- 支持区分大小写（`Aa`）、正则表达式（`.*`）、盘符筛选、快捷类型标签及自定义右键菜单（打开文件 / 复制文件地址 / 删除文件 / 查看属性）

![文件搜索](docs/search.png)

---

### 8. Windows 11 系统托盘弹出菜单（Fluent Tray Flyout）

关闭主窗口自动隐藏至系统托盘并释放工作集；右键点击托盘图标弹出独立无边框 Windows 11 Fluent 2 圆角菜单，直接覆盖软件全部 7 个功能模块、快捷键提示、一键「快速清理内存」与安全退出入口。

![系统托盘菜单](docs/tray_menu.png)

---

## 下载与安装

前往 [Releases](https://github.com/JeffKeeping/OmniForge/releases/latest) 下载 `OmniForge_2.0.0_x64-setup.exe`（Windows 10 / 11 x64），双击运行即可完成安装。

### 从源码构建

需要 Windows x64 环境与 Rust 工具链（MSVC）：

```powershell
git clone https://github.com/JeffKeeping/OmniForge.git
cd OmniForge
cargo test
cargo build --release
```

生成单文件原生二进制位于 `target\release\omniforge.exe`。如需打包 Windows x64 NSIS 安装程序：

```powershell
makensis /INPUTCHARSET UTF8 installer\omniforge.nsi
```

---

## 技术栈

- **语言**：100% Rust（Edition 2021）
- **原生 UI 与渲染**：`eframe` / `egui 0.31`（OpenGL / glow）、自绘抗锯齿 Fluent 2 矢量图标、Windows 11 DWM Mica / Acrylic（`DwmSetWindowAttribute`）
- **异步与并发**：`tokio`、`rayon`、`reqwest`（`rustls` + HTTP/1.1 多连接分片）、`jwalk`、`parking_lot`
- **系统集成**：`windows 0.58`（Win32 / NT API）、`tray-icon`、`rfd`、Windows Task Scheduler 免 UAC 提权通道

## License

MIT
