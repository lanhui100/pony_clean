//! 受控执行型 AI 操作员引擎（Bounded HITL Operator）。
//!
//! 职责边界：
//! - 独立于 `pony_core`（保持核心层零网络、零 LLM 依赖）；
//! - 收口三大线协议（`openai_chat` / `openai_responses` / `anthropic_messages`）；
//! - 出站前统一强脱敏；
//! - 物理闭集工具表 + Rust 策略门禁（L3 硬拦截）；
//! - 120s 一次性 `ActionPlan` 审批与执行前 TOCTOU 二次校验。

pub mod client;
pub mod planner;
pub mod policy;
pub mod provider;
pub mod redact;
pub mod tools;

#[cfg(test)]
mod tests;

use thiserror::Error;

/// `pony_ai` 统一错误类型
#[derive(Debug, Error)]
pub enum AiError {
    #[error("AI 功能未启用或未选择有效的配置档")]
    NotConfigured,

    #[error("配置无效: {0}")]
    InvalidConfig(String),

    #[error("鉴权失败 (HTTP {status}): {message}")]
    AuthFailed { status: u16, message: String },

    #[error("请求超时（超过 {timeout_sec}s）")]
    Timeout { timeout_sec: u64 },

    #[error("请求已取消")]
    Cancelled,

    #[error("网络请求失败: {0}")]
    Http(String),

    #[error("服务端返回错误 (HTTP {status}): {message}")]
    ApiError { status: u16, message: String },

    #[error("协议响应解析失败: {0}")]
    ProtocolParse(String),

    #[error("DPAPI 密钥保护失败: {0}")]
    SecretProtection(String),

    #[error("行动计划不存在: {0}")]
    PlanNotFound(String),

    #[error("行动计划已过期，请重新生成计划")]
    PlanExpired,

    #[error("行动计划已消费（拒绝重放）")]
    PlanAlreadyConsumed,

    #[error("审批步骤选择无效: {0}")]
    InvalidStepSelection(String),

    #[error("策略门禁拒绝: {0}")]
    PolicyRejected(String),
}

pub use client::{
    AiClient, ChatMessage, ChatRole, CompletionRequest, CompletionResponse, ModelToolCall,
};
pub use planner::{
    ActionPlan, ActionStep, ApprovedExecutionBatch, BlockedStepNotice, DEFAULT_PLAN_TTL_SECS,
    MAX_L0_CALLS_PER_TURN, PlanStore, PlanningOutcome, ProcessIdentity, ProcessInspector,
    ReadOnlyToolExecutor, ToctouSkip, run_planning_turn,
};
pub use policy::{
    L3_CORE_PROCESSES, PolicyBlockCode, PolicyDecision, PolicyGate, PolicyViolation,
    ValidatedAction, is_core_system_process,
};
pub use provider::{
    AiConfig, AiProfile, ConnectionTestResult, ModelsFetchResult, ProtocolKind, ProviderKind,
    ProviderPreset, SecretProtector, WindowsDpapiProtector, builtin_provider_presets, mask_api_key,
    preset_for,
};
pub use redact::{Redactor, preview_redacted_context};
pub use tools::{PlannedOperation, ToolSpec, ToolTier, builtin_tools, find_tool};
