# Agent Note: Proactive local sentinel engine, three-tier autonomy mode & consumer-friendly UX overhaul (v1.0.0)

Status: implemented

## Problem

在完成 [2026-12-28-deep-windows-resource-manager.md](2026-12-28-deep-windows-resource-manager.md)、[2026-12-28-auto-ecoqos-memory-trend-and-self-trim.md](2026-12-28-auto-ecoqos-memory-trend-and-self-trim.md) 与 [2026-12-28-auto-power-switching-and-system-footprint.md](2026-12-28-auto-power-switching-and-system-footprint.md) 后，PonyClean 已具备扎实的底层 Windows 资源调度能力，但面向普通 Windows 用户存在两大体验障碍：

1. **缺乏主动哨兵与自动护航闭环**：高内存、单个软件内存暴涨、后台进程持续发热、拔电仍停留在高性能模式、C 盘空间告急等异常发生时，系统只会静默记录指标，没有主动用人话提醒用户或在安全边界内自动代劳。
2. **界面术语过重、设置项平铺**：设置页平铺大量阈值、冷却秒数、白名单、EcoQoS、提交内存等技术参数，普通用户看不懂也不敢调，缺少一键可理解的“管家模式”抽象。

## Decision

作为“主动式 AI 桌面管家”演进的 Phase 1（v1.0.0），在零新增外部依赖、零 LLM 额外消耗的前提下，落地本地哨兵引擎、三档自主权模型与普通用户去术语化界面升级：

1. **本地零 Token 哨兵与三档管家策略**（`crates/pony_core/src/sentinel.rs`、`crates/pony_core/src/lib.rs`、`crates/pony_core/src/cleaner/mod.rs`）：
   - 新增 `AgentAutonomyMode`（`AutoSafe` 省心自动托管 [默认] / `NotifyOnly` 仅提醒我 / `Silent` 静默勿扰）与持久化配置 `AgentPolicyConfig`（挂载在 `PonyConfig.agent_policy`，带 `#[serde(default)]`），包含 `mode`、`fullscreen_dnd`（默认 `true`）、`daily_llm_limit`（默认 `10`，供 Phase 2 主动 LLM 唤醒使用）与 `ignored_apps` 免打扰列表。
   - 新增 Windows 原生全屏/演示免打扰检测 `is_fullscreen_or_busy()`：调用 `shell32.dll` 的 `SHQueryUserNotificationState`，当用户处于全屏游戏（`QUNS_RUNNING_D3D_FULL_SCREEN`）、全屏应用（`QUNS_BUSY`）或演示模式（`QUNS_PRESENTATION_MODE`）时自动暂停打扰。
   - 新增 `SentinelEngine` 纯逻辑状态机，持续监测 5 类高频异常（持续高内存、单应用内存持续发胖、后台高 CPU 发热、拔电低电高性能、C 盘空间告急），内置连续周期防抖、分事件冷却期与忽略名单过滤：
     - 在 `AutoSafe` 模式下，对 L1 低风险可逆异常（后台持续高 CPU → 自动开启 EcoQoS；拔电低电高性能 → 自动切节能计划）直接静默处置并生成可追溯回执；
     - 所有活动提醒与最近 20 条管家动态通过 `SystemSummary.active_alert` 与 `SystemSummary.recent_activities`（均带 `#[serde(default)]`）回传前端。

2. **监控循环与 Tauri 交互闭环**（`crates/pony_core/src/monitor.rs`、`src-tauri/src/commands/monitor.rs`、`src-tauri/src/commands/config.rs`、`src-tauri/src/main.rs`）：
   - `monitor::start_shared` 每周期推进 `SentinelEngine`；`MonitorCommand` 新增 `UpdateAgentPolicy` 与 `DismissSentinelAlert`。
   - 新增 Tauri 命令 `dismiss_sentinel_alert(id, ignore_app)`：支持用户一键忽略当前提醒，或把目标应用永久加入 `agent_policy.ignored_apps`（同步持久化到 `config.json` 并热更新）。

3. **全面“去术语化”与渐进式前端体验**（`frontend/src/views/SettingsPanel.vue`、`frontend/src/views/MonitorPanel.vue`、`frontend/src/components/AiDrawer.vue`、`frontend/src/types/ipc.ts`、`frontend/src/composables/useMonitor.ts`）：
   - **设置页极简化**：顶部新增「电脑管家模式」三选一卡片（省心自动 / 仅提醒我 / 勿扰模式）与全屏免打扰开关；将「自动内存守护」「自动后台节能」「插电/电池自动切电源」等专业参数统一收进默认折叠的「高级自动化参数」面板，避免压迫普通用户。
   - **监控页与 AI 首页人话化**：展示活动管家提醒横幅（人话标题 + 一键处理 / 忽略 / 别管此应用），优化指标与徽章文案（如「提交」→「内存压力」，「+XXM↑」→「变胖 +XXM」）；在 `AiDrawer.vue` 顶部呈现「今日管家动态」卡片并升级更贴近口语的快捷指令。

## Alternatives considered

1. **在 Phase 1 直接把每次监控异常都发给 LLM 处理**：未配置 API Key 的普通用户完全无法享受主动提醒与自动护航，且未经本地哨兵防抖过滤会造成高延迟与不可控的 Token 费用。落选；先在 Phase 1 建成确定性本地哨兵 + 三档自主权 + 管家动态与 UI 闭环，Phase 2 再在此事件总线上按需接入 LLM 深度诊断。
2. **彻底删除设置页里的详细阈值与白名单配置**：进阶用户和开发者仍需要微调触发百分比、白名单和后台节能列表。落选；采用“渐进式披露”——首屏只展示 3 档傻瓜式管家模式，全部细节参数收进默认折叠的「高级自动化参数」区块。
3. **默认设为 `Silent` 静默模式**：会让大部分普通用户装完后感受不到任何主动保护，违背“帮 90% 高内存笔记本自动减负”的定位。落选；默认设为 `AutoSafe`（只自动执行 L1 可逆低风险操作，L2 严格人工确认，且支持全屏勿扰与一键忽略）。

## Consequences

- **向后兼容**：`PonyConfig.agent_policy`、`SystemSummary.active_alert` 与 `SystemSummary.recent_activities` 均带 `#[serde(default)]`，旧配置文件与旧快照无缝兼容。
- **为 Phase 2 铺平道路**：`SentinelAlert` 与 `AgentPolicyConfig.daily_llm_limit` 已定义完毕，下一阶段（v1.1.0）可直接把哨兵事件接入 `pony_ai` 进行按需 LLM 归因与多步行动单生成。
