# OmniForge

面向 Windows 11 的现代化原生系统工具套件，基于 **Rust + Tauri v2 + React / Tailwind CSS** 构建。遵循 Windows 11 Fluent 2 设计语言，集成原生 DWM Mica / Acrylic 材质、系统主题与强调色自适应、平滑微动效，以及覆盖全部模块的 Windows 11 风格系统托盘右键弹出菜单。

---

## 核心特性

- **原生 Windows 11 视觉体验**：无边框自绘标题栏、DWM Mica 磨砂侧边栏、明暗双主题一键切换、平滑滑动导航指示条与卡片悬停微动效。
- **Rust 高性能底层引擎**：系统清理、应用卸载、NVMe / SATA S.M.A.R.T. 检测、NT 内核内存释放、64 线程高速下载与 NTFS MFT 全盘搜索全部由 Rust 调用 Win32 / NT 原生 API 实现。
- **低占用与零冗余轮询**：默认关闭后台定时轮询；离开文件搜索页或点击关闭隐藏至托盘时自动卸载内存索引并修剪进程工作集。
- **静默管理员权限通道**：点击侧边栏「开启管理员权限」自动注册计划任务通道，后续启动无需重复确认。

---

## 功能界面与详细介绍

### 1. 概览（Overview）

以三列 Windows 11 卡片矩阵直观汇总空间清理、已安装应用数、主硬盘温度与健康度、物理内存占用、下载队列及全盘索引规模，支持快捷键直达（`Alt+1` ~ `Alt+7`，`Ctrl+K` 快速搜索）。

![概览](docs/preview.png)

---

### 2. 空间清理（Space Cleaner）

内置 18 项常用系统与应用清理规则，按类别分组展示，并在每项规则名称旁标注清晰的 **安全 / 推荐 / 进阶** 彩色分级徽章与说明，彻底剔除高风险破坏性项。

- Rayon 多线程并行扫描，支持展开查看命中样本路径并跳转资源管理器
- 清理完成后自动取消已清理项勾选并归零待释放统计，不重复触发自动扫描

![空间清理](docs/cleaner.png)

---

### 3. 应用卸载（Application Uninstaller）

枚举 64 位 / 32 位注册表应用、最近安装项、Microsoft Store 应用、系统组件与隐藏组件，实时提取并缓存 Windows 原生应用图标。

- 非阻塞启动内置卸载程序，自动监听卸载注册表项移除并弹出「卸载完成：扫描残留 / 取消」引导
- 深度残留扫描与强制删除引擎覆盖安装目录、AppData、ProgramData、开始菜单与注册表残留，支持一键结束占用进程与 `MoveFileExW` 重启删除调度

![应用卸载](docs/uninstaller.png)

---

### 4. 磁盘健康（Disk Health / S.M.A.R.T.）

直接通过 Win32 `IOCTL_STORAGE_QUERY_PROPERTY` 读取物理磁盘 NVMe Health Log Page `0x02` 与 SATA S.M.A.R.T. 指标。

- 实时展示健康度百分比、多传感器温度、通电时长与次数、固件/序列号、累计读写量、日均写入量及异常断电统计
- 完整 S.M.A.R.T. 属性明细表，支持一键复制纯文本诊断报告

![磁盘健康](docs/disk_health.png)

---

### 5. 内存优化（Memory Optimizer）

基于 NT 内核 `NtSetSystemInformation` 实现工作集、系统文件缓存、备用内存列表、低优先级备用列表、已修改页列表与内存页合并 6 大区域释放。

- 默认零后台轮询、无冗余实时曲线，支持可选的超阈值自动清理与定时清理（15m / 30m / 60m）
- 清理记录持久化保存至本地，切换界面与重启软件均不丢失，支持一键清空及高占用进程单点释放

![内存优化](docs/memory.png)

---

### 6. 高速下载（Multi-Thread Downloader）

高并发 HTTP/1.1 多独立 TCP 拥塞窗口分片引擎（最高 64 线程），结合动态任务窃取（Work-Stealing）、512 KB 异步合并写缓冲、NTFS 稀疏文件预分配与断点续传持久化。

- 内置 `403` 防盗链智能 `Referer` 自动回退恢复机制
- 支持单链接探测、批量导入、分类筛选、剪贴板链接监听、SHA-256 校验与浏览器桥接清单导出

![高速下载](docs/downloader.png)

---

### 7. 文件搜索（Instant File Search）

基于 NTFS MFT 直接枚举与 32 字节紧凑条目 + 连续字符串 Arena（`index_v3.bin`），轻松承载 50 万+ 文件索引并实现毫秒级瞬时关键词高亮检索。

- 支持区分大小写（`Aa`）、正则表达式（`.*`）、盘符筛选与快捷条件标签
- 右键菜单直达：打开文件、复制文件地址、删除文件（移入回收站）、查看属性

![文件搜索](docs/search.png)

---

### 8. Windows 11 系统托盘弹出菜单（Fluent Tray Flyout）

关闭主窗口自动隐藏至系统托盘并释放工作集；右键点击托盘图标弹出 Windows 11 Fluent 2 圆角 Acrylic 菜单，涵盖全部 7 个模块跳转、快捷键提示、「快速清理内存」与「退出 OmniForge」。

![系统托盘菜单](docs/tray_menu.png)

---

## 下载与安装

前往 [Releases](https://github.com/JeffKeeping/OmniForge/releases/latest) 下载 `OmniForge_1.0.3_x64-setup.exe`（Windows 10 / 11 x64），双击运行即可完成安装。

### 从源码构建

需要 Windows x64、Rust 工具链（MSVC）、Node.js 与 `pnpm`：

```powershell
git clone https://github.com/JeffKeeping/OmniForge.git
cd OmniForge
pnpm install
pnpm tauri build --bundles nsis
```

---

## 技术栈

- **核心后端**：Rust（Edition 2021）、Tauri v2、`windows 0.58`（Win32 / NT / DWM API）、`tokio`、`rayon`、`reqwest`、`jwalk`、`window-vibrancy`
- **桌面界面**：React 19、TypeScript、Tailwind CSS v4、`lucide-react`、Windows 11 Fluent 2 设计语言

## License

MIT
