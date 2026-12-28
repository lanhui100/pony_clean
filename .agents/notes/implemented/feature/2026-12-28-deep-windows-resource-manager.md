# Agent Note: Deep Windows CPU, Memory & Disk Resource Manager

Status: implemented

## Problem

Windows 笔记本在日常多任务（浏览器多标签 + Electron 应用 + IDE）下经常出现物理内存占用突破 90%、系统卡顿和磁盘空间吃紧的问题。当前 PonyClean v0.6.4 的资源管理能力偏浅：

1. **内存管理仅支持手动全局 `EmptyWorkingSet`**：缺少物理内存/提交内存（Commit Charge）/内核分页与非分页池/系统缓存的深度分解视图；缺少按阈值自动触发的后台内存守护（且需保护前台活动窗口，避免误裁剪正在使用的应用）；缺少针对单个进程或同名应用组（如 Chrome/Edge/VSCode 几十个子进程）的定向内存释放。
2. **CPU 调度能力单一**：除直接结束进程外，无法对高占用后台程序启用 Windows 原生能效模式（EcoQoS）或调整进程优先级，也不支持在面板内快速查看与切换 Windows 电源计划。
3. **磁盘监控仅展示 C 盘**：`SystemSummary` 仅上报 C 盘容量，未涵盖其他本地固定分区（D/E 盘等），且内置清理目标尚未覆盖 DirectX/GPU 着色器缓存、Windows 蓝屏小转储及现代开发工具（pnpm / uv）缓存。

## Decision

在保持 `crates/pony_core` 零 Tauri 依赖、`SystemSummary` / `PonyConfig` 向后兼容（新增字段全部 `#[serde(default)]`）的前提下，将 PonyClean 升级为深度 Windows CPU / 内存 / 硬盘资源管理工具：

1. **深度内存诊断与自动内存守护（`crates/pony_core/src/memory.rs`、`crates/pony_core/src/cleaner/mod.rs`）**：
   - 新增 `MemoryBreakdown`（物理已用/可用/总量、Commit 已用/上限、Swap/分页文件、内核分页池/非分页池、系统缓存、压力等级 `MemoryPressure`：`Normal`/`Elevated`/`High`/`Critical`），Windows 下通过 `GlobalMemoryStatusEx` 与 `GetPerformanceInfo` 零子进程采集，非 Windows 平台回退 `sysinfo`。
   - 新增 `TrimOptions` 与 `trim_with_options` / `trim_single_process` / `trim_processes_by_name`：支持前台窗口保护（Windows 通过 `GetForegroundWindow` + `GetWindowThreadProcessId` 排除当前焦点进程）、最小工作集门槛、自定义白名单及受保护系统进程守卫。
   - 新增 `MemoryGuardConfig`（持久化在 `PonyConfig.memory_guard`）与 `AutoMemoryGuard` 状态机：集成至 `monitor::start_shared` 后台采样循环，连续 2 个周期超过阈值（默认 85%）且满足冷却期（默认 180 秒）时自动执行带前台保护的工作集整理，并记录累计释放统计 `AutoTrimStats`。
2. **Windows CPU 调度与电源计划（`crates/pony_core/src/process_ctrl.rs`）**：
   - 新增 `is_protected_process` 系统关键进程防线（拒绝 kill / 降级 / 节流 `System`/`csrss`/`lsass`/`winlogon`/`dwm`/`explorer` 等）。
   - 新增 `set_efficiency_mode(pid, enabled)`（Win32 `SetProcessInformation(ProcessPowerThrottling)` EcoQoS + `SetPriorityClass`）与 `set_process_priority(pid, ProcessPriority)`（不含 `Realtime` 档位防锁死系统）。
   - 新增 `get_active_power_plan` / `set_power_plan`（`powrprof.dll` 原生 `PowerGetActiveScheme` / `PowerSetActiveScheme`，支持节能 / 平衡 / 高性能）。
3. **监控遥测扩展与多分区/缓存增强（`crates/pony_core/src/monitor.rs`、`crates/pony_core/src/cleaner/targets.rs`）**：
   - `SystemSummary` 扩展 `memory_breakdown`、`cpu_detail`（逻辑/物理核心数、当前频率 MHz）、`disk_volumes`（全部本地固定卷容量与介质类型 SSD/HDD）、`auto_trim`（自动内存守护遥测）及 `power_plan`（当前电源计划）。
   - 新增 6 个高频 Windows 缓存清理目标（DirectX Shader Cache、NVIDIA DXCache/GLCache、AMD DxCache、Windows Minidump、pnpm store、uv cache），同步更新 `crates/pony_core/tests/integration_cleaner.rs`。
4. **Tauri IPC、AI 诊断与前端控制中心升级（`src-tauri/src/commands/`、`frontend/src/`）**：
   - 新增 Tauri 命令 `trim_process`、`trim_processes_by_name`、`set_process_efficiency_mode`、`set_process_priority`、`get_power_plan`、`set_power_plan`，配置保存时热更新 `AutoMemoryGuard` 参数。
   - `ai.rs` 的 L0 `get_system_snapshot` 注入内存分解与 Top 应用内存聚合，使 AI 操作员可直接定位 90%+ 内存占用根因（关联 `.agents/notes/implemented/architecture/2026-12-07-bounded-hitl-ai-operator-architecture.md`）。
   - `MonitorPanel.vue` 增加内存压力与自动守护状态条、电源计划快切、**按应用聚合 / 按进程展开**切换（聚合 Chrome/Edge/VSCode 多进程总内存）及单应用释放内存 / EcoQoS 快捷操作；`SpacePanel.vue` 增加多分区容量总览；`SettingsPanel.vue` 增加自动内存守护配置卡片。

## Alternatives considered

1. **调用外部 `powercfg.exe` / PowerShell 脚本管理电源计划与进程优先级**：
   - 落选理由：每轮轮询或操作拉起子进程会造成明显的 CPU 尖峰、控制台闪烁风险以及高延迟；采用 Win32 `extern "system"` FFI（`powrprof.dll` / `kernel32.dll` / `psapi.dll` / `user32.dll`）零子进程、毫秒级响应且与项目现有 `pdh.dll` 做法一致。
2. **在前端 Vue 轮询层触发自动内存整理**：
   - 落选理由：胶囊收起或 WebView 处于后台节流状态时 `setInterval` 不可靠，且多窗口（capsule + island）易引发重复触发；将 `AutoMemoryGuard` 状态机内置于 `pony_core::monitor` 后台线程，单一真源、确定性防抖且可完整单元测试。
3. **无条件强制清空 Windows Standby List（`NtSetSystemInformation`）**：
   - 落选理由：清空 Standby List 需要 `SeProfileSingleProcessPrivilege`（管理员权限），普通权限运行会持续失败且过度清空会导致冷启动磁盘抖动；采用无需提权的 `EmptyWorkingSet` + 前台窗口排除 + EcoQoS 组合，开箱即用、零 UAC 弹窗、对前台体验零打扰。

## Consequences

- **向后兼容**：`SystemSummary` 与 `PonyConfig` 新增字段均使用 `#[serde(default)]`，旧配置文件与旧版前端 JSON 可无缝反序列化。
- **可测试性**：`memory`、`process_ctrl`、`monitor` 的核心判定逻辑（压力分级、防抖与冷却、受保护进程白名单、应用聚合与优先级映射）在非 Windows CI/Linux 环境均可完整运行单元测试；Win32 API 调用路径由 Windows CI 构建校验。
- **风险与约束**：`set_efficiency_mode` 在 Windows 10 旧版本（< 21H2）若 `SetProcessInformation` 返回不支持错误，将优雅降级为仅调整进程优先级（`BELOW_NORMAL_PRIORITY_CLASS`），不会向用户报错中断操作。
