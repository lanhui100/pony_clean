# Agent Note: Auto EcoQoS rules, memory growth trend, self-footprint reduction & tray/AI controls

Status: implemented

## Problem

在上一轮（[2026-12-28-deep-windows-resource-manager.md](2026-12-28-deep-windows-resource-manager.md)）落地了深度内存分解、自动内存守护、手动 EcoQoS 与电源计划切换之后，面向 Windows 笔记本高内存（90%+）与常驻省电场景仍存在五个明显缺口：

1. **手动 EcoQoS 不可持续**：用户在监控面板对后台应用点击能效模式后，进程重启即失效；且用户切回该应用到前台时不会自动恢复正常调度，容易影响前台响应。
2. **看不出“谁在悄悄涨内存”以及谁在吃提交内存**：`ProcessInfo` 仅暴露物理工作集（`mem_mb`），缺少 Windows 私有提交内存（Private Bytes）视角，也没有跨分钟级的应用内存增长趋势追踪，难以快速识别存在内存泄漏或持续膨胀的浏览器/Electron/IDE 应用。
3. **工具自身未区分前台展开与后台静默**：灵动岛收起时监控线程仍以固定 2 秒全频轮询，且未对自身工作集做闲置自裁剪，作为内存管理工具本身不够克制。
4. **高频救火路径偏长**：系统高内存卡顿时，用户仍需展开灵动岛再切到监控页才能执行释放内存或切换电源计划，缺少托盘右键一键直达。
5. **AI 助手尚未打通新调度原语**：AI 虽已能在快照里看到内存压力、电源计划与高内存应用，但还不能产出定向释放某应用内存、设置进程 EcoQoS 或切换电源计划的 L1 安全确认步骤。

## Decision

围绕“零子进程、受保护进程防线、向后兼容配置”三条红线，在 `pony_core`、`pony_ai`、`src-tauri` 与前端四层同步落地 v0.8.0 深度资源治理能力：

1. **进程私有提交内存与分钟级内存增长趋势**（`crates/pony_core/src/memory.rs`、`crates/pony_core/src/monitor.rs`）：
   - 在 `memory.rs` 新增 `query_process_private_mb(pid)`：Windows 下通过 `OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION)` + `K32GetProcessMemoryInfo` 读取 `PROCESS_MEMORY_COUNTERS_EX.PrivateUsage`（单位 MB），非 Windows 平台优雅回退为 `None`。仅在单周期中对 Top 25 高内存进程查询，兼顾精准度与极低 CPU 开销。
   - `ProcessInfo` 新增带 `#[serde(default)]` 的 `private_mb: Option<f64>`。
   - 在 `monitor.rs` 新增 `AppMemoryTrendTracker`（纯逻辑状态机，支持完整单元测试）：按规范化进程名聚合内存，每 15 秒记录一个采样点（滑动窗口 40 点 ≈ 10 分钟），输出 `AppMemoryTrend`（`name`、`current_mb`、`delta_mb`、`window_secs`、`is_growing`）。满足“窗口内净增 ≥ 50 MB 且最近半窗均高于前半窗”时标记 `is_growing = true`，挂载于 `SystemSummary.memory_trends`（`#[serde(default)]`）。

2. **自动 EcoQoS（后台静默节能）规则引擎**（`crates/pony_core/src/process_ctrl.rs`、`crates/pony_core/src/cleaner/mod.rs`、`crates/pony_core/src/monitor.rs`）：
   - 新增 `AutoEcoConfig`（持久化在 `PonyConfig.auto_eco`，带 `#[serde(default)]`）：包含 `enabled: bool`、`background_delay_secs: u64`（默认 30 秒，范围 5..=600）、`apps: Vec<String>`（进程名列表，如 `wechat.exe`、`code.exe`）。
   - 新增 `AutoEcoEngine` 状态机：集成至 `monitor::start_shared` 循环，实时跟踪前台 PID；当规则内应用的所有进程持续不在前台超过 `background_delay_secs` 时自动开启 EcoQoS（`set_efficiency_mode(..., true)`）；一旦该应用的任一进程切回前台，立即对同应用已节流 PID 恢复正常调度（`set_efficiency_mode(..., false)`）；核心系统进程与本进程受 `is_protected_process` 硬守卫保护。
   - 新增 `AutoEcoStats`（当前自动节流中的进程数与已配置的规则数），随 `SystemSummary.auto_eco`（`#[serde(default)]`）回传前端；配置更新通过 `MonitorCommand::UpdateAutoEco` 热生效。

3. **监控采样自适应降频与自身闲置工作集裁剪**（`crates/pony_core/src/monitor.rs`、`src-tauri/src/commands/monitor.rs`、`src-tauri/src/main.rs`）：
   - 新增 `MonitorCommand::SetPollingMode { active: bool }` 与对应 Tauri 命令 `set_monitor_active(active: bool)`：面板展开（`active = true`）时维持 2 秒采样，面板收起（`active = false`）时自动降频至 5 秒采样。
   - 面板收起且静默超过 60 秒后，监控线程对本进程调用一次 `memory::trim_self_working_set()`（Windows 下调用 `EmptyWorkingSet(GetCurrentProcess())`），将自身常驻物理内存压低，展开窗口后自动恢复。

4. **托盘右键快捷控制**（`src-tauri/src/main.rs`）：
   - 托盘菜单新增「一键释放内存」（异步触发 `MonitorCommand::Trim` 并通过系统通知/日志反馈释放量）、「电源计划：节能 / 平衡 / 高性能」快捷项（直接调用 `process_ctrl::set_power_plan`）以及「切换自动内存守护」开关。

5. **AI 助手新增 L1 安全写原语**（`crates/pony_ai/src/tools.rs`、`crates/pony_ai/src/policy.rs`、`src-tauri/src/commands/ai.rs`）：
   - 注册三个 L1 安全可逆工具：`trim_app_memory`（按应用名释放工作集）、`set_process_efficiency_mode`（开启/关闭指定进程 EcoQoS，受系统关键进程策略拒绝保护）、`set_power_plan`（切换节能/平衡/高性能电源计划）。
   - 全部沿用既有“L1 待确认方案卡片 → 用户点击执行”机制，不放开任何任意命令或破坏性操作；同时在 `build_system_snapshot_json` 中注入 `memory_trends` 与 `auto_eco` 状态，让 AI 能直接识别内存持续上涨的应用并给出针对性建议。

6. **前端交互升级**（`frontend/src/api/ipc.ts`、`frontend/src/composables/useMonitor.ts`、`frontend/src/views/MonitorPanel.vue`、`frontend/src/views/SettingsPanel.vue`）：
   - `MonitorPanel.vue`：应用行展示 Private Bytes（提交内存）提示与内存上涨趋势徽章（如 `+120MB ↑`），并支持一键把应用加入/移出「自动后台省电」规则（联动持久化配置）；组件挂载/卸载与窗口可见性变化时同步调用 `set_monitor_active`。
   - `SettingsPanel.vue`：新增「自动后台节能（Auto EcoQoS）」配置卡片，支持总开关、后台延迟秒数与受控应用列表增删。

## Alternatives considered

1. **对全部数百个进程每周期查询 `GetProcessMemoryInfo`**：在 Windows 笔记本上每 2 秒对 200+ 进程依次 `OpenProcess` + `K32GetProcessMemoryInfo` 会引入可观的内核句柄开关开销，与“自身极简减负”目标相悖。落选；改为仅对按工作集排名前 25 的进程采样 Private Bytes，既覆盖全部内存大户，又将单周期额外耗时控制在亚毫秒级。
2. **用 WMI / ETW 订阅窗口焦点变化来驱动自动 EcoQoS**：引入异步 COM/ETW 线程与复杂权限生命周期，且在非管理员权限下兼容性不佳。落选；在现有监控循环中直接调用零分配的 `GetForegroundWindow` + `GetWindowThreadProcessId` 判定前台进程，结构简单、零额外线程且完全可单测。
3. **默认对所有非前台应用自动启用 EcoQoS**：部分后台任务（如音频播放、录屏 OBS、本地编译/下载）被强制降到小核可能出现爆音或构建明显变慢。落选；采用显式应用列表（`auto_eco.apps`，用户可在监控列表一键添加，并在设置页随时调整），兼顾安全与可控。
4. **通过隐藏/销毁 WebView2 窗口来降自身内存**：销毁重建会导致点击胶囊展开灵动岛出现明显白屏冷启动延迟，破坏“桌面小组件即点即开”体验。落选；采用“收起降频（2s → 5s）+ 闲置 60s 温和裁剪自身工作集”的折中策略，兼顾低常驻内存与瞬时唤醒体验。

## Consequences

- **向后兼容**：`PonyConfig.auto_eco` 与 `SystemSummary` / `ProcessInfo` 全部新增字段均带 `#[serde(default)]`，旧配置文件与旧快照 JSON 无缝反序列化。
- **零额外第三方依赖**：私有提交内存查询、自身工作集裁剪均复用既有 `kernel32.dll` / `psapi` Win32 FFI，不增加 crate 依赖或二进制体积。
- **跨平台可测试性**：`AppMemoryTrendTracker` 与 `AutoEcoEngine` 均为纯 Rust 状态机（时间与回调可注入），在 Linux devbox 与 Windows CI 上均可完整运行确定性单元测试。
