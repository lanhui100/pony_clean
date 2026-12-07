# PonyClean 架构

## 技术栈

| 层 | 技术 | 说明 |
|---|---|---|
| 桌面壳 | Tauri 2 | WebView + Rust 后端（Windows x64 / ARM64 NSIS） |
| 前端 | Vue 3.5 + TypeScript | 双窗口灵动岛 SPA，shadcn-vue 设计系统 |
| 前端构建 | Vite 8.1 + TailwindCSS 4 | `vue-tsc --noEmit` 类型检查 + Vite 打包 |
| 后端 | Rust 2024（`pony_core` 库，MSRV 1.89） | 进程/网络监控、磁盘扫描、安全清理、自启管理、内存整理 |
| IPC | Tauri `invoke` + `emit`/`listen` | 请求响应 + 流式进度事件，共享类型真源位于 `frontend/src/types/ipc.ts` |

## 模块依赖关系

```
frontend/src/              (Vue 3 双窗口 SPA: capsule + island)
    │  types/ipc.ts        (前后端共享 IPC 类型唯一真源)
    │  composables/        (useMonitor, useCleaner, useDisk, useUpdater, useWindowMorph, useBufferedStream)
    │  views/              (MonitorPanel, SpacePanel, StartupPanel, SettingsPanel)
    ▼  Tauri IPC (invoke / listen)
src-tauri/src/             (Tauri 2 薄壳 + Win32 窗口管理)
    ├── main.rs            (入口、托盘与状态托管、命令注册)
    └── commands/
          ├── monitor.rs   (get_processes, kill_process, trim_memory, get_process_icon)
          ├── cleaner.rs   (start_scan, cancel_scan, execute_clean, empty_recycle_bin, get_clean_logs)
          ├── disk.rs      (start_user_scan, cancel_disk_scan, delete_large_files)
          ├── startup.rs   (list_startup_items, enable_startup_item, disable_startup_item)
          ├── config.rs    (get_config, set_config — 委托 pony_core)
          └── window/      (mod, region, commands, tests — Win32 HWND/Region/DWM 与窗口命令)
    ▼  单向 Rust crate 依赖
crates/pony_core/src/      (纯 Rust 业务核心库，零 Tauri 依赖)
    ├── lib.rs             (库入口与模块导出)
    ├── cleaner/           (mod, targets, safety, scan, delete, log, tests)
    ├── disk.rs            (大文件 Top-K 与目录占用分析)
    ├── monitor.rs         (sysinfo 轮询 + 共享快照 + kill)
    ├── netmon.rs          (网络吞吐速率与公网连通质量探测)
    ├── memory.rs          (EmptyWorkingSet 内存整理)
    ├── startup/           (mod, helpers, platform, tests — Windows 启动项与自启管理)
    ├── icon.rs            (#[cfg(windows)] exe 图标提取 PNG/Base64)
    └── walk.rs            (jwalk 共享 Rayon 线程池封装)
```

## 核心数据流

- **进程与网络监控**：`monitor::start_shared` 在独立线程周期采样并写入 `Arc<RwLock<Option<Snapshot>>>`；前端 `useMonitor` 轮询 `get_processes`，`kill_process` 通过 channel 发往监控线程执行。
- **垃圾扫描与清理**：`start_scan` 在 `spawn_blocking` 中调用 `pony_core::cleaner::start_scan`，经 `mpsc` 转为 `scan-progress` / `scan-items` / `scan-done` / `scan-warning` / `scan-error` 事件推送至前端；`execute_clean` 经 `is_path_protected` 与 `is_path_allowed` 双重防线校验后删除并写入 `%LOCALAPPDATA%\PonyClean\clean_log.jsonl`。
- **空间分析**：`start_user_scan` 单次并行遍历用户目录，推送 `disk-user-progress`、`disk-large-files`、`disk-dir-usage` 与 `disk-user-done`。
- **统一配置**：应用配置与清理配置统一由 `pony_core::cleaner::PonyConfig` 持久化至 `%LOCALAPPDATA%\PonyClean\config.json`，前端通过 `get_config` / `set_config` 单一入口读写；保存时同步调用 `pony_core::startup::set_app_autostart` 更新 `HKCU\Software\Microsoft\Windows\CurrentVersion\Run\PonyClean`。

## 项目地图

| 目录 / 文件 | 职责 |
|---|---|
| `frontend/src/App.vue` | 双窗口路由分发（`capsule` / `island`） |
| `frontend/src/types/ipc.ts` | 前端 IPC 类型唯一真源 |
| `frontend/src/lib/format.ts` | 体积/日期/路径格式化工具 |
| `frontend/src/views/MonitorPanel.vue` | 进程列表、搜索、排序、Kill 与内存整理 |
| `frontend/src/views/SpacePanel.vue` | 垃圾清理、大文件与目录占用分析主视图 |
| `frontend/src/components/SpaceConfirmDialogs.vue` | 清理、大文件删除与回收站清空确认弹窗 |
| `frontend/src/views/StartupPanel.vue` | Windows 开机启动项管理 |
| `frontend/src/views/SettingsPanel.vue` | 阈值、自启、更新与自定义清理规则设置 |
| `frontend/src/composables/` | Tauri IPC 与窗口形态状态机封装 |
| `src-tauri/src/` | Tauri 壳层、Win32 窗口控制与命令适配 |
| `crates/pony_core/` | 纯业务核心库与集成测试（`crates/pony_core/tests/`） |
| `.meta/` & `.agents/` | ponygo 工程治理门禁、文档分层契约与 ADR 决策树 |
| `docs/` | 架构地图、文档标准（`docs/AGENTS.md`）与发版指南 |

## 关键技术约束

- **壳层与核心解耦**：`crates/pony_core` 零 Tauri 依赖，纯业务逻辑与 Windows 注册表/文件操作均归属核心库。
- **异步与阻塞隔离**：CPU 与磁盘 I/O 密集操作统一经 `tokio::task::spawn_blocking` 调度，前端 WebView 主线程永不阻塞。
- **删除安全红线**：`cleaner/safety.rs` 强制执行 `is_path_protected` + `is_path_allowed` 双重路径防线，拒绝越权删除。
- **测试隔离**：集成测试 `TestEnv` 通过全局 `ENV_LOCK` 互斥锁串行隔离环境变量并在 `Drop` 时自动恢复。
