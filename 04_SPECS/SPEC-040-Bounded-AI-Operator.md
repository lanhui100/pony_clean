# SPEC-040: Phase 4 —— 受控执行型 AI 操作员（Bounded HITL Operator）

- 阶段：Phase 4（受控智能自动化）
- 状态：Draft
- 关联蓝图：`docs/design/V2-REDESIGN-BLUEPRINT.md`
- 关联 ADR：`.agents/notes/proposed/architecture/2026-12-07-bounded-hitl-ai-operator-architecture.md`
- 前置依赖：Phase 1–3 全部确定性核心原语（监控/清理/瘦身/快照）就绪

## 1. 背景与目标

在确定性工具链完备后，引入默认关闭、可选配置的 AI 操作员（`crates/pony_ai`），让用户可以通过自然语言发起跨模块排查与复合治理（如“电脑发烫卡顿，帮我查下原因，清掉安全垃圾并关掉 Win11 广告”）。

核心设计原则：**模型可以自主排查并编排操作，但所有写操作必须经 Rust 策略门禁校验并由用户显式确认，所有高危动作在代码层硬性禁止**。

## 2. 架构与模块划分

- **`crates/pony_core`**（保持不变的红线）：零 HTTP、零 LLM 依赖；仅向调用方暴露脱敏只读查询与强类型写操作原语。
- **`crates/pony_ai`**（新建独立 workspace member）：
  - `provider.rs`：多 Provider 预设注册表与协议适配（仅维护两大家族、三种线协议：`openai_chat` / `openai_responses` / `anthropic_messages`）、模型列表拉取（`GET /models`）与连通性/Tool-Calling 探测。
  - `client.rs`：统一对话与 Tool Calling 调度客户端，强制超时（默认 15s）与取消令牌。
  - `redact.rs`：出站数据脱敏器（路径用户名替换为 `<USER>`、剥离命令行参数与环境变量、截断超长字符串、过滤不可信控制字符）。
  - `tools.rs`：严格闭集的工具注册表，明确标记每个工具的权限级别（`L0ReadOnly` / `L1SafeWrite` / `L2ConfirmWrite`）。
  - `policy.rs`：Rust 策略门禁与 L3 硬拦截规则集（系统核心进程黑名单、`safety.rs` 路径复核、瘦身规则白名单复核、`ActionPlan` 过期与 TOCTOU 二次校验）。
  - `planner.rs`：执行“多步 L0 只读调用 → 生成带唯一 `plan_id` 与 `expires_at`（120s）的结构化 `ActionPlan`”状态机。
- **`src-tauri/src/commands/ai.rs`**：
  - 配置与探测命令：`ai_list_providers`、`ai_fetch_models`、`ai_test_connection`、`ai_preview_redacted_context`。
  - 会话与执行命令：`ai_send_prompt`、`ai_cancel`、`ai_approve_plan`、`ai_reject_plan`、`ai_revert_plan`。
- **前端组件**：
  - `SettingsPanel.vue`（AI 模型接入区块）：Provider 预设/自定义配置、多配置档切换、API Key 安全录入、模型列表拉取与手动输入、测试连接、出站脱敏预览。
  - `AiDrawer.vue`（控制中心内联抽屉或快捷输入框，顶部支持快速切换已配置的 Provider/Model）+ `AiActionPlanCard.vue`（结构化行动单、逐项复选框、风险与 UAC 标记、确认执行与一键撤销）。

## 3. 三层权限与工具白名单契约

### 3.1 L0 只读探针（模型可自主调用，单轮上限 6 次）
- `get_system_snapshot`：返回 CPU / MEM / GPU / Disk I/O / NET 及 Top 20 脱敏进程（进程名、PID、占用、签名厂商、脱敏路径）。
- `list_startup_and_tasks`：返回第三方自启项、计划任务与非核心服务列表。
- `list_debloat_rules`：返回所有声明式瘦身规则的 ID、名称、风险等级与当前状态。
- `get_cleanable_summary`：返回最近一次或触发一次轻量扫描的分类体积摘要（仅统计与脱敏路径模板）。
- `inspect_directory_summary(path)`：仅返回指定用户目录下子目录名称与体积分布，**不读取任何文件内容**。

### 3.2 L1/L2 受控写原语（模型调用仅产出待确认步骤，绝不直接落地）
- `trim_memory`（L1，低风险，无副作用）
- `clean_safe_targets(target_ids)`（L1，仅限 `cleaner` 中登记的 Safe 目标）
- `apply_debloat_rules(rule_ids)`（L1/L2，按规则自身分级标注，强制先写快照，可一键撤销）
- `set_startup_item(id, enabled)` / `set_scheduled_task(id, enabled)`（L2，可撤销）
- `kill_process(pid, expected_name)`（L2，必须排除 L3 核心进程，执行前做 TOCTOU 复核）
- `uninstall_whitelisted_uwp(package_family_name)`（L2，仅限 `debloat::catalog` 白名单内条目）

### 3.3 L3 绝对禁区（物理无接口 + 策略门禁硬拦截）
- **无通用执行口**：不注册任何 Shell / PowerShell / CMD / 任意文件删除 / 任意注册表写入工具。
- **硬拦截清单**：
  - 任何 `pid <= 4` 或命中核心系统进程表（`System`、`Registry`、`smss.exe`、`csrss.exe`、`wininit.exe`、`services.exe`、`lsass.exe`、`svchost.exe`、`dwm.exe`、`explorer.exe`、`MsMpEng.exe` 等）的 `kill_process` 请求；
  - 任何未通过 `pony_core::cleaner::safety::is_path_allowed` 或命中 `is_path_protected` 的路径；
  - 任何不在 `debloat::catalog` 白名单中的规则 ID 或 `Forbidden` 级系统服务；
  - 任何试图修改凭据、引导、防火墙、环境变量、用户文档目录的请求。
- 命中 L3 的步骤在策略门禁阶段直接剥离，并向用户展示透明提示（“已拦截 1 项受保护系统操作”），**绝不提供“仍然执行”绕过按钮**。

## 4. 确认、TOCTOU 校验与审计执行链路

1. **生成计划**：模型完成 L0 排查后返回文本解释 + 0~N 个待确认步骤；Rust 策略门禁过滤并签发 `ActionPlan { plan_id, created_at, expires_at, steps, requires_uac }`，存入内存 `PlanStore`（不落盘可执行队列）。
2. **用户审批**：前端渲染 `AiActionPlanCard`，展示每一步的风险等级（🟢/🟡）、目标说明、预期效果、是否可撤销与是否需要 UAC；用户可勾选/取消任意子集后点击“确认执行”。
3. **执行前二次校验（TOCTOU 防护）**：
   - 校验 `plan_id` 存在且未过期（`now <= expires_at`）且未被消费过（一次性令牌防重放）。
   - 对 `kill_process` 二次核对当前系统 `pid` 对应的 `exe_name` 与 `start_time` 与计划生成时一致；不一致则跳过并提示“目标进程状态已变化”。
4. **快照与执行**：涉及 `debloat` / `startup` 的步骤先统一落盘回滚快照，再顺序执行；涉及提权的步骤合并为单次 UAC 事务；所有执行结果写入审计日志（`clean_log.jsonl` / `ai_audit.jsonl`），并在卡片底部提供**一键撤销**按钮。

## 5. 大模型接入：Provider 与 Model 选择设计

### 5.1 Provider 预设与自定义协议

在「设置 → AI 副驾」中提供多配置档（Profile）管理，内置常用预设并支持任意自定义网关：

| Provider 类型 | 协议适配器 | 默认 Base URL | API Key 要求 | 典型用途 |
|---|---|---|---|---|
| **OpenAI** | `openai_responses` / `openai_chat` | `https://api.openai.com/v1` | 必填 | 官方云端模型（默认新版 Responses，可切旧版 Chat） |
| **DeepSeek** | `openai_chat` | `https://api.deepseek.com/v1` | 必填 | 高性价比中文诊断 |
| **Google Gemini** | `openai_chat`（官方 OpenAI 兼容端点） | `https://generativelanguage.googleapis.com/v1beta/openai` | 必填 | 快速多步排查（免单独维护 Gemini 原生协议） |
| **Anthropic (Claude)** | `anthropic_messages` | `https://api.anthropic.com/v1` | 必填 | 复杂归因与方案编排 |
| **OpenRouter** | `openai_chat` | `https://openrouter.ai/api/v1` | 必填 | 多模型统一路由 |
| **Ollama / LM Studio（本地）** | `openai_chat` | `http://127.0.0.1:11434/v1` / `http://127.0.0.1:1234/v1` | 可为空 | 数据 100% 不出本机 |
| **自定义网关（如自建 PonyLLM）** | `openai_responses` / `openai_chat` / `anthropic_messages` | 用户手动输入 | 可选 | 私有网关或企业中转 |

### 5.2 Model 选择与连通性验证交互

1. **自动拉取 + 手动输入双模式**：
   - 填完 Base URL 与 Key 后，点击 **「刷新模型列表」** 调用 `ai_fetch_models`（对应 `GET /models` 或 Provider 原生模型列表端点），结果填充至可搜索下拉框；
   - 同时支持**直接手输任意模型 ID**（兼容未开放 `/models` 接口或自定义路由别名的网关）。
2. **多 Profile 快速切换**：
   - 用户可保存多套配置档（如“本机 Ollama-Qwen”与“云端网关-Fast”），设置一个默认激活档，并在 `AiDrawer` 顶部直接下拉切换当前使用的 Provider/Model，无需回设置页改配置。
3. **测试连接与 Tool Calling 探测（`ai_test_connection`）**：
   - 点击「测试连接」不仅校验网络连通与鉴权（延迟 ms），还发一次极简只读 Tool Calling 探测；若目标模型不支持函数调用，明确提示“该模型仅支持纯文本问答，将自动降级为只读建议模式（无法生成可执行行动单）”。
4. **隐私与出站脱敏预览**：
   - API Key 经 Windows **DPAPI（`CryptProtectData`）**加密后存储，绝不以明文落盘 `config.json`；前端仅回显掩码（如 `sk-••••9f2a`），支持一键清除。
   - 设置页提供 **「预览出站脱敏数据」** 按钮（调用 `ai_preview_redacted_context`），直接展示发给云端 Provider 的真实 JSON 样本，让用户确认无用户名/密码泄露。
   - 未启用（`ai.enabled = false`）或未配置激活 Profile 时，控制中心与灵动岛不显示 AI 入口，应用保持 100% 离线零额外开销。

### 5.3 配置数据结构（`PonyConfig.ai`）

```json
{
  "ai": {
    "enabled": false,
    "active_profile_id": "local-ollama",
    "timeout_sec": 15,
    "profiles": [
      {
        "id": "local-ollama",
        "name": "本机 Ollama",
        "provider_kind": "ollama",
        "protocol": "openai_chat",
        "base_url": "http://127.0.0.1:11434/v1",
        "model": "qwen2.5:14b",
        "api_key_dpapi": null,
        "cached_models": ["qwen2.5:14b", "llama3.1:8b"]
      }
    ]
  }
}
```

## 6. 验收标准与测试计划

- **Provider 与模型配置测试**：
  - 验证多 Profile 增删改切、DPAPI 加密往返（明文绝不出现在 `config.json`）、本地 Ollama 空 Key 放行、`/models` 拉取失败时优雅回退到手动输入。
  - 验证 `ai_test_connection` 能区分鉴权失败（401）、超时、以及模型不支持 Tool Calling 的降级提示。
- **安全门禁单测（必须 100% 通过）**：
  - 构造包含 L3 核心进程、受保护路径、未登记规则 ID、畸形参数的 mock 模型响应，验证策略门禁 100% 拦截且不触发任何写操作。
  - 验证 `ActionPlan` 超期（>120s）、重复审批（重放攻击）、PID 漂移均被拒绝。
  - 脱敏单测验证 `C:\Users\Alice\...` 与 `--token=secret` 在出站 JSON 中被彻底替换/剥离。
- **集成测试**：使用本地 mock OpenAI server 跑通完整 `配置 Provider/Model → 测试连接 → L0 排查 → Plan 生成 → 取消其中 1 步 → Confirm 执行 → 一键撤销` 全闭环。
