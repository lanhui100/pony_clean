# Agent Note: Event-driven proactive LLM diagnosis, L1 revert & preference learning tools (v1.1.0)

Status: implemented

## Problem

在 Phase 1（[2026-12-28-proactive-sentinel-and-consumer-ux.md](2026-12-28-proactive-sentinel-and-consumer-ux.md)）落地了本地零 Token 哨兵引擎与三档管家模式后，仍有两个关键闭环待打通：

1. **LLM 尚未接入哨兵事件链路**：已配置大模型的用户遇到内存飙升、单应用发胖或后台发热时，哨兵仅展示本地规则文案，无法按需唤醒 LLM 结合全量系统快照给出“人话根因分析 + 多步行动单”；同时缺乏每日主动调用次数预算门控以防 API 费用失控。
2. **自动护航动作缺少一键撤销，AI 缺少偏好学习原语**：哨兵在 `AutoSafe` 模式下自动对后台高耗电进程开启能效模式或切回节能计划后，用户在动态卡片中需要一个“一键撤销”出口；另外用户对 AI 管家说“以后别管 OBS”或“微信切后台就帮我省电”时，AI 还没有对应的 L1 偏好写入工具。

## Decision

作为“主动式 AI 桌面管家”演进的 Phase 2（v1.1.0），在既有安全门禁（`pony_ai::policy`）与闭集工具注册表下完成四项升级：

1. **每日主动 LLM 预算门控与 clippy 修复**（`crates/pony_core/src/sentinel.rs`）：
   - 修复 Windows `is_fullscreen_or_busy()` 的范围模式（`matches!(state, 2..=4)`），确保 Windows CI `clippy -D warnings` 全绿。
   - 新增纯逻辑 `DailyLlmBudget`（按 `epoch_secs / 86400` 跨日自动清零）：控制每日主动唤醒 LLM 的最大次数（读取 `AgentPolicyConfig.daily_llm_limit`，默认 10 次/天），并提供完整单元测试。

2. **AI 管家新增 2 个 L1 偏好学习工具**（`crates/pony_ai/src/tools.rs`、`crates/pony_ai/src/policy.rs`、`src-tauri/src/commands/ai.rs`）：
   - `add_agent_ignore_app { app_name }`：将指定应用写入 `config.agent_policy.ignored_apps` 并热更新至监控哨兵（拒绝核心系统进程名）。
   - `enable_auto_eco_for_app { app_name, enabled }`：将指定应用加入或移出 `config.auto_eco.apps` 并热更新至 `AutoEcoEngine`（拒绝核心系统进程名）。
   - 全部归类为 `L1SafeWrite`、`reversible: true`，走既有 `PlanStore` 确认卡片流程。

3. **事件驱动主动 LLM 诊断与 L1 护航一键撤销**（`src-tauri/src/commands/ai.rs`、`src-tauri/src/commands/monitor.rs`、`src-tauri/src/main.rs`）：
   - 在 `AiState` 中维护 `proactive_budget: Mutex<DailyLlmBudget>`，新增 Tauri 命令 `ai_diagnose_alert(alert: SentinelAlert)`：
     - 校验是否已配置模型以及当日主动额度是否充足；超额或未配置时返回明确的降级状态，不报错阻塞用户；
     - 通过后自动构造聚焦该异常事件的中文人话诊断提示词，复用 `run_planning_turn` + `PolicyGate` + `PlanStore` 生成人话结论与可执行 `ActionPlan`；并同步记录审计日志 `proactive_diagnose`。
   - 新增 Tauri 命令 `revert_sentinel_action(alert: SentinelAlert)`：支持对哨兵自动执行的 L1 护航动作一键撤销（`EnableEcoMode` → 恢复正常调度；`SwitchPowerPlan` → 恢复平衡模式）。

4. **前端主动诊断与一键撤销闭环**（`frontend/src/composables/useAi.ts`、`frontend/src/components/AiDrawer.vue`）：
   - `useAi.ts` 新增 `diagnoseAlert(alert)`，调用 `ai_diagnose_alert` 并把生成的人话诊断与行动单直接追加到 AI 管家会话流中。
   - `AiDrawer.vue` 的「近期管家动态」为自动处理项增加「撤销」按钮（调用 `revert_sentinel_action`），为待处理提醒增加「AI 诊断」按钮；同时在已配置模型且处于活跃态时，对新产生的未处理严重提醒支持自动静默触发一次 `diagnoseAlert`（严格按 `alert.id` 去重并受后端每日配额保护）。

## Alternatives considered

1. **在 Rust 监控线程内直接发起异步 HTTP 调用 LLM**：`monitor::start_shared` 运行在同步 `std::thread` 中，且不应耦合 `reqwest` / `pony_ai` 与 UI 会话状态。落选；保持 `pony_core` 零网络/LLM 依赖，由 Tauri 命令层 `ai_diagnose_alert` 桥接 `MonitorState` 与 `AiState`，前端会话流天然同步展示诊断结果与确认卡片。
2. **让 `ai_diagnose_alert` 绕过 `PlanStore` 直接自动执行所有 LLM 返回的动作**：会削弱既有 L2 人工确认与 TOCTOU 防线。落选；所有 LLM 产出的步骤一律经 `PolicyGate` 校验并签发带时效的 `ActionPlan` 卡片，用户一目了然且完全可控。

## Consequences

- **预算可控**：主动 LLM 调用严格受 `DailyLlmBudget`（默认 10 次/天）与 `alert.id` 去重双保险约束，手动对话不受限。
- **可逆透明**：哨兵自动执行的后台省电与节能切换均可在管家动态中一键撤销，增强普通用户的信任感。
