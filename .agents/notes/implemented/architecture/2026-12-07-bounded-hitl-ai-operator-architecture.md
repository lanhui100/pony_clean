# Agent Note: Bounded Human-in-the-Loop AI Operator Architecture

Status: implemented

## Problem

在进程监控、空间分析与 Win11 瘦身场景中，纯规则引擎存在天然盲区：用户面对陌生进程名、未知 `AppData` 缓存目录、或复合优化诉求（例如“我只写代码和玩 Steam，帮我把卡顿查一下并关掉没用的 Win11 广告与后台”）时，仍需自行理解专业术语并跨多个 Tab 手动逐项勾选。

另一方面，如果直接引入自由执行型 LLM Agent（赋予 Shell/PowerShell/任意文件删除权限），模型幻觉或恶意文件名引发的 Prompt Injection 可能导致误删用户数据或破坏系统稳定性，违背 PonyClean 长期坚持的安全红线（见 `crates/pony_core/src/cleaner/safety.rs` 与 `docs/DESIGN.md` ADR-004/ADR-008）。

## Decision

引入独立、默认关闭的可选 AI 编排层（建议新建 `crates/pony_ai`，`pony_core` 保持纯离线零网络依赖），定位为**受控执行型操作员（Bounded HITL Operator）**，详细设计见 `docs/design/V2-REDESIGN-BLUEPRINT.md` 与 `04_SPECS/SPEC-040-Bounded-AI-Operator.md`：

1. **三层能力权限模型（Rust 强类型硬约束）**
   - **L0 只读探针（自主调用）**：模型可多步调用只读工具获取当前系统事实（脱敏后的进程/CPU/MEM/GPU/磁盘快照、启动项与计划任务列表、瘦身规则状态、目录体积摘要），不产生任何系统副作用。
   - **L1/L2 受控变更（强制挂起 + 用户确认）**：仅开放预注册的强类型动作原语（如 `trim_memory`、`kill_process`、`clean_targets`、`apply_debloat_rules`、`set_startup_item`、`set_scheduled_task`、`uninstall_whitelisted_uwp`）。模型调用写工具时不会直接执行，而是生成带短有效期（默认 120s）的 `ActionPlan` 推送给前端确认卡片；用户可逐项取消勾选，显式确认后由 Rust 执行层落盘快照并执行。
   - **L3 高危禁区（物理无接口 + 策略层硬拦截）**：不提供任何 Shell/PowerShell/CMD/任意路径写入接口；策略门禁硬性禁止终止系统核心进程（`csrss`/`lsass`/`dwm`/`explorer`/`MsMpEng` 等）、禁止触碰 `safety.rs` 受保护路径、禁止停用安全/更新/网络/存储核心服务、禁止修改账号/凭据/引导/防火墙配置。命中 L3 直接剔除，不向用户展示确认按钮。
2. **TOCTOU 二次校验与可逆审计**
   - 用户点击确认到真正执行之间，对易漂移目标做二次核验（如终止进程前复核 `pid + exe_name + start_time`，防止 PID 复用误杀；删除路径复核 `safety.rs` 双重防线与文件占用）。
   - 所有由 AI 触发并经用户确认的变更与手动操作共用同一套审计日志与 `debloat_snapshots` 回滚机制，并在结果卡片提供一键撤销入口。
3. **多 Provider / Model 选择与隐私脱敏**
   - 在设置页提供多配置档（Profile）管理：协议层收敛为两大协议家族（`openai_responses` 新版 / `openai_chat` 旧版 + `anthropic_messages`），前端提供 OpenAI、DeepSeek、Google Gemini（走官方 OpenAI 兼容端点）、Anthropic、OpenRouter、本地 Ollama / LM Studio 及自定义网关预设；支持点击拉取 `/models` 列表下拉选择或手动输入自定义模型 ID，并在 AI 抽屉顶部一键切换配置档。
   - 提供「测试连接」校验连通性、鉴权与 Tool Calling 支持度（不支持函数调用的模型自动降级为只读建议模式）；API Key 通过 Windows DPAPI 加密存储，本地模型允许空 Key。
   - Rust 层出站前统一脱敏：将路径中的真实用户名替换为 `<USER>`，默认剥离命令行敏感参数与环境变量，绝不读取用户文档正文，并提供设置页“脱敏数据预览”。未启用时功能完全隐藏，核心桌面组件 100% 离线可用。

## Alternatives considered

1. **纯文本问答副驾（Advisory-only，不提供执行能力）**：安全性最高，但用户看完建议后仍需手动跨面板寻找进程与勾选十几项开关，交互割裂、自动化收益低；落选。
2. **赋予模型受限 PowerShell / 注册表执行工具，仅靠 Prompt 约束与弹窗确认**：普通用户难以审阅复杂 PowerShell 脚本的真实副作用，且 Prompt 约束无法抵御幻觉与注入攻击，风险不可控；落选。
3. **绑定单一云端厂商 SDK 或内置硬编码模型列表**：无法适配用户自建网关（如 OpenAI 兼容代理）与本地隐私模型（Ollama/LM Studio），且新模型上线即过时；落选。

## Consequences

### Acceptance & Verification

- `pony_core` 保持零 LLM/HTTP 依赖；未启用 AI 配置时应用启动、监控、清理、瘦身全部功能零退化。
- 支持多 Provider Profile 管理、`/models` 拉取与手动模型输入、DPAPI 加密存储 API Key，以及连通性与 Tool Calling 探测。
- 策略门禁单元测试覆盖全部 L3 禁区拦截（系统核心进程、受保护路径、未登记规则 ID、超期 `ActionPlan`、PID 漂移），拒绝率 100%。
- 任何 L1/L2 动作在未经前端显式 `approve(plan_id, selected_steps)` 前绝不触发系统写操作；确认执行后完整写入审计日志与可逆快照。
- 出站脱敏测试验证真实用户名、命令行 Token/密码不会出现在发送给模型的 payload 中。

### Known Risks & Mitigations

- **外部字符串触发 Prompt Injection（如恶意文件名或进程描述诱导模型推荐错误动作）**：缓解：系统采集字段在 Prompt 中严格作为不可信数据块隔离；且因 L1/L2 仅限白名单安全动作 + L3 硬拦截 + 用户二次确认，最坏影响被锁死在合法白名单范围内。
- **部分本地小模型或中转模型对 Tool Calling 遵循不稳定**：缓解：通过「测试连接」预先探测函数调用能力；运行期对非法参数/畸形 JSON 严格校验并自动降级为只读建议文本，绝不放行未通过校验的动作。
- **云端模型响应慢或网络不可用影响桌面组件流畅度**：缓解：独立异步任务执行，强制短超时与取消按钮，任何网络/模型错误均优雅降级，不阻塞监控与本地操作。
