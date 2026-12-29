//! 严格闭集的工具注册表与强类型动作原语。
//!
//! 安全红线：
//! - 仅注册 5 个 L0 只读探针与受控白名单 L1/L2 写原语；
//! - **物理不注册**任何 Shell / PowerShell / CMD / 任意文件删除或写入 / 任意注册表修改工具。

use crate::AiError;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// 三层工具权限等级（L3 物理不存在于工具注册表中）
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum ToolTier {
    /// 只读探针：模型可自主调用（单轮上限 6 次）
    L0ReadOnly,
    /// 安全减负写原语：生成待确认步骤，低风险
    L1SafeWrite,
    /// 需显式确认写原语：生成待确认步骤，带风险与可撤销标记
    L2ConfirmWrite,
}

/// 工具 Schema 定义（供模型 Tool Calling 使用）
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct ToolSpec {
    pub name: String,
    pub description: String,
    pub tier: ToolTier,
    pub reversible: bool,
    pub parameters: Value,
}

/// L0 只读探针名称常量
pub const TOOL_GET_SYSTEM_SNAPSHOT: &str = "get_system_snapshot";
pub const TOOL_LIST_STARTUP_AND_TASKS: &str = "list_startup_and_tasks";
pub const TOOL_LIST_DEBLOAT_RULES: &str = "list_debloat_rules";
pub const TOOL_GET_CLEANABLE_SUMMARY: &str = "get_cleanable_summary";
pub const TOOL_INSPECT_DIRECTORY_SUMMARY: &str = "inspect_directory_summary";

/// L1/L2 受控写原语名称常量
pub const TOOL_TRIM_MEMORY: &str = "trim_memory";
pub const TOOL_TRIM_APP_MEMORY: &str = "trim_app_memory";
pub const TOOL_SET_PROCESS_EFFICIENCY_MODE: &str = "set_process_efficiency_mode";
pub const TOOL_SET_POWER_PLAN: &str = "set_power_plan";
pub const TOOL_ADD_AGENT_IGNORE_APP: &str = "add_agent_ignore_app";
pub const TOOL_ENABLE_AUTO_ECO_FOR_APP: &str = "enable_auto_eco_for_app";
pub const TOOL_CLEAN_SAFE_TARGETS: &str = "clean_safe_targets";
pub const TOOL_APPLY_DEBLOAT_RULES: &str = "apply_debloat_rules";
pub const TOOL_SET_STARTUP_ITEM: &str = "set_startup_item";
pub const TOOL_SET_SCHEDULED_TASK: &str = "set_scheduled_task";
pub const TOOL_KILL_PROCESS: &str = "kill_process";
pub const TOOL_UNINSTALL_WHITELISTED_UWP: &str = "uninstall_whitelisted_uwp";

/// 返回全部已注册的闭集工具定义（5 个 L0 + 受控 L1/L2 写原语）
pub fn builtin_tools() -> Vec<ToolSpec> {
    vec![
        // ================= L0 只读探针（5 个） =================
        ToolSpec {
            name: TOOL_GET_SYSTEM_SNAPSHOT.into(),
            description: "获取当前系统资源快照（CPU/内存/GPU/磁盘 I/O/网络及 Top 20 脱敏进程）"
                .into(),
            tier: ToolTier::L0ReadOnly,
            reversible: true,
            parameters: json!({
                "type": "object",
                "properties": {},
                "additionalProperties": false
            }),
        },
        ToolSpec {
            name: TOOL_LIST_STARTUP_AND_TASKS.into(),
            description: "列出第三方开机自启项、计划任务与非核心服务列表（脱敏）".into(),
            tier: ToolTier::L0ReadOnly,
            reversible: true,
            parameters: json!({
                "type": "object",
                "properties": {},
                "additionalProperties": false
            }),
        },
        ToolSpec {
            name: TOOL_LIST_DEBLOAT_RULES.into(),
            description: "列出全部声明式 Win11 瘦身规则的 ID、名称、风险等级与当前状态".into(),
            tier: ToolTier::L0ReadOnly,
            reversible: true,
            parameters: json!({
                "type": "object",
                "properties": {},
                "additionalProperties": false
            }),
        },
        ToolSpec {
            name: TOOL_GET_CLEANABLE_SUMMARY.into(),
            description: "获取可安全清理项的分类体积摘要（仅统计与脱敏路径模板）".into(),
            tier: ToolTier::L0ReadOnly,
            reversible: true,
            parameters: json!({
                "type": "object",
                "properties": {},
                "additionalProperties": false
            }),
        },
        ToolSpec {
            name: TOOL_INSPECT_DIRECTORY_SUMMARY.into(),
            description: "查看指定用户目录下子目录名称与体积分布（绝不读取任何文件内容）".into(),
            tier: ToolTier::L0ReadOnly,
            reversible: true,
            parameters: json!({
                "type": "object",
                "properties": {
                    "path": {
                        "type": "string",
                        "description": "要统计体积摘要的用户目录路径"
                    }
                },
                "required": ["path"],
                "additionalProperties": false
            }),
        },
        // ================= L1/L2 受控写原语（仅产出待确认步骤） =================
        ToolSpec {
            name: TOOL_TRIM_MEMORY.into(),
            description: "释放闲置工作集内存（低风险，无副作用）".into(),
            tier: ToolTier::L1SafeWrite,
            reversible: true,
            parameters: json!({
                "type": "object",
                "properties": {},
                "additionalProperties": false
            }),
        },
        ToolSpec {
            name: TOOL_TRIM_APP_MEMORY.into(),
            description: "定向释放指定应用名（如 chrome.exe / Code.exe）全部进程的工作集内存（低风险、不关闭应用）"
                .into(),
            tier: ToolTier::L1SafeWrite,
            reversible: true,
            parameters: json!({
                "type": "object",
                "properties": {
                    "app_name": {
                        "type": "string",
                        "description": "目标应用进程名（如 chrome.exe / WeChat.exe）"
                    }
                },
                "required": ["app_name"],
                "additionalProperties": false
            }),
        },
        ToolSpec {
            name: TOOL_SET_PROCESS_EFFICIENCY_MODE.into(),
            description: "为指定非核心进程开启或关闭 Windows 能效模式（EcoQoS），降低后台 CPU 与发热"
                .into(),
            tier: ToolTier::L1SafeWrite,
            reversible: true,
            parameters: json!({
                "type": "object",
                "properties": {
                    "pid": { "type": "integer", "minimum": 9, "description": "目标进程 PID" },
                    "expected_name": { "type": "string", "description": "预期进程名（如 WeChat.exe）" },
                    "enabled": { "type": "boolean", "description": "true 开启能效模式，false 恢复正常调度" }
                },
                "required": ["pid", "expected_name", "enabled"],
                "additionalProperties": false
            }),
        },
        ToolSpec {
            name: TOOL_SET_POWER_PLAN.into(),
            description: "切换 Windows 电源计划（power_saver 节能 / balanced 平衡 / high_performance 高性能）"
                .into(),
            tier: ToolTier::L1SafeWrite,
            reversible: true,
            parameters: json!({
                "type": "object",
                "properties": {
                    "plan": {
                        "type": "string",
                        "enum": ["power_saver", "balanced", "high_performance"],
                        "description": "目标电源计划"
                    }
                },
                "required": ["plan"],
                "additionalProperties": false
            }),
        },
        ToolSpec {
            name: TOOL_ADD_AGENT_IGNORE_APP.into(),
            description: "将指定非核心应用加入管家免打扰名单（此后不再对它弹窗或自动降速，可随时移除）"
                .into(),
            tier: ToolTier::L1SafeWrite,
            reversible: true,
            parameters: json!({
                "type": "object",
                "properties": {
                    "app_name": {
                        "type": "string",
                        "description": "应用进程名（如 obs64.exe / WeChat.exe）"
                    }
                },
                "required": ["app_name"],
                "additionalProperties": false
            }),
        },
        ToolSpec {
            name: TOOL_ENABLE_AUTO_ECO_FOR_APP.into(),
            description: "将指定非核心应用加入或移出「后台自动省电（Auto EcoQoS）」规则"
                .into(),
            tier: ToolTier::L1SafeWrite,
            reversible: true,
            parameters: json!({
                "type": "object",
                "properties": {
                    "app_name": {
                        "type": "string",
                        "description": "应用进程名（如 WeChat.exe / chrome.exe）"
                    },
                    "enabled": {
                        "type": "boolean",
                        "description": "true 加入后台自动省电，false 移出规则"
                    }
                },
                "required": ["app_name", "enabled"],
                "additionalProperties": false
            }),
        },
        ToolSpec {
            name: TOOL_CLEAN_SAFE_TARGETS.into(),
            description: "清理已在 cleaner 目录登记的 Safe 级别安全垃圾目标".into(),
            tier: ToolTier::L1SafeWrite,
            reversible: false,
            parameters: json!({
                "type": "object",
                "properties": {
                    "target_ids": {
                        "type": "array",
                        "items": { "type": "string" },
                        "minItems": 1,
                        "description": "Safe 级别清理目标 ID 列表"
                    }
                },
                "required": ["target_ids"],
                "additionalProperties": false
            }),
        },
        ToolSpec {
            name: TOOL_APPLY_DEBLOAT_RULES.into(),
            description: "应用白名单内的声明式 Win11 瘦身规则（强制先写回滚快照，可一键撤销）"
                .into(),
            tier: ToolTier::L2ConfirmWrite,
            reversible: true,
            parameters: json!({
                "type": "object",
                "properties": {
                    "rule_ids": {
                        "type": "array",
                        "items": { "type": "string" },
                        "minItems": 1,
                        "description": "debloat::catalog 中已登记的规则 ID 列表"
                    }
                },
                "required": ["rule_ids"],
                "additionalProperties": false
            }),
        },
        ToolSpec {
            name: TOOL_SET_STARTUP_ITEM.into(),
            description: "启用或禁用指定的第三方开机自启项（可撤销）".into(),
            tier: ToolTier::L2ConfirmWrite,
            reversible: true,
            parameters: json!({
                "type": "object",
                "properties": {
                    "id": { "type": "string", "description": "自启项唯一标识" },
                    "enabled": { "type": "boolean", "description": "是否启用" }
                },
                "required": ["id", "enabled"],
                "additionalProperties": false
            }),
        },
        ToolSpec {
            name: TOOL_SET_SCHEDULED_TASK.into(),
            description: "启用或禁用指定的非核心计划任务（可撤销）".into(),
            tier: ToolTier::L2ConfirmWrite,
            reversible: true,
            parameters: json!({
                "type": "object",
                "properties": {
                    "id": { "type": "string", "description": "计划任务路径或唯一标识" },
                    "enabled": { "type": "boolean", "description": "是否启用" }
                },
                "required": ["id", "enabled"],
                "additionalProperties": false
            }),
        },
        ToolSpec {
            name: TOOL_KILL_PROCESS.into(),
            description: "结束指定的非核心进程（执行前将进行 PID + 进程名 + 启动时间 TOCTOU 复核）"
                .into(),
            tier: ToolTier::L2ConfirmWrite,
            reversible: false,
            parameters: json!({
                "type": "object",
                "properties": {
                    "pid": { "type": "integer", "minimum": 5, "description": "目标进程 PID" },
                    "expected_name": { "type": "string", "description": "预期进程名（如 chrome.exe）" }
                },
                "required": ["pid", "expected_name"],
                "additionalProperties": false
            }),
        },
        ToolSpec {
            name: TOOL_UNINSTALL_WHITELISTED_UWP.into(),
            description:
                "卸载 debloat::catalog 白名单内的预装 UWP 应用（可从 Microsoft Store 重装）".into(),
            tier: ToolTier::L2ConfirmWrite,
            reversible: true,
            parameters: json!({
                "type": "object",
                "properties": {
                    "package_family_name": {
                        "type": "string",
                        "description": "白名单 UWP 应用的 PackageFamilyName"
                    }
                },
                "required": ["package_family_name"],
                "additionalProperties": false
            }),
        },
    ]
}

/// 仅返回 L0 只读工具列表（用于降级只读模式或探测）
pub fn read_only_tools() -> Vec<ToolSpec> {
    builtin_tools()
        .into_iter()
        .filter(|t| t.tier == ToolTier::L0ReadOnly)
        .collect()
}

/// 按名称查找已注册工具（未注册的一律返回 `None`）
pub fn find_tool(name: &str) -> Option<ToolSpec> {
    builtin_tools().into_iter().find(|t| t.name == name)
}

/// 经强类型解析后的受控写操作枚举
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PlannedOperation {
    TrimMemory,
    TrimAppMemory {
        app_name: String,
    },
    SetProcessEfficiencyMode {
        pid: u32,
        expected_name: String,
        enabled: bool,
    },
    SetPowerPlan {
        plan: String,
    },
    AddAgentIgnoreApp {
        app_name: String,
    },
    EnableAutoEcoForApp {
        app_name: String,
        enabled: bool,
    },
    CleanSafeTargets {
        target_ids: Vec<String>,
    },
    ApplyDebloatRules {
        rule_ids: Vec<String>,
    },
    SetStartupItem {
        id: String,
        enabled: bool,
    },
    SetScheduledTask {
        id: String,
        enabled: bool,
    },
    KillProcess {
        pid: u32,
        expected_name: String,
    },
    UninstallWhitelistedUwp {
        package_family_name: String,
    },
}

impl PlannedOperation {
    /// 从模型返回的工具名与 JSON 参数严格解析为强类型写操作
    pub fn parse(tool_name: &str, args: &Value) -> Result<Self, AiError> {
        match tool_name {
            TOOL_TRIM_MEMORY => Ok(PlannedOperation::TrimMemory),
            TOOL_TRIM_APP_MEMORY => {
                let app_name = parse_non_empty_string(args, "app_name")?;
                Ok(PlannedOperation::TrimAppMemory { app_name })
            }
            TOOL_SET_PROCESS_EFFICIENCY_MODE => {
                let pid_u64 = args
                    .get("pid")
                    .and_then(Value::as_u64)
                    .ok_or_else(|| AiError::PolicyRejected("缺少有效整数 pid".into()))?;
                let pid = u32::try_from(pid_u64)
                    .map_err(|_| AiError::PolicyRejected("pid 超出 u32 范围".into()))?;
                let expected_name = parse_non_empty_string(args, "expected_name")?;
                let enabled = args
                    .get("enabled")
                    .and_then(Value::as_bool)
                    .ok_or_else(|| AiError::PolicyRejected("缺少布尔字段 enabled".into()))?;
                Ok(PlannedOperation::SetProcessEfficiencyMode {
                    pid,
                    expected_name,
                    enabled,
                })
            }
            TOOL_SET_POWER_PLAN => {
                let plan = parse_non_empty_string(args, "plan")?;
                Ok(PlannedOperation::SetPowerPlan { plan })
            }
            TOOL_ADD_AGENT_IGNORE_APP => {
                let app_name = parse_non_empty_string(args, "app_name")?;
                Ok(PlannedOperation::AddAgentIgnoreApp { app_name })
            }
            TOOL_ENABLE_AUTO_ECO_FOR_APP => {
                let app_name = parse_non_empty_string(args, "app_name")?;
                let enabled = args
                    .get("enabled")
                    .and_then(Value::as_bool)
                    .ok_or_else(|| AiError::PolicyRejected("缺少布尔字段 enabled".into()))?;
                Ok(PlannedOperation::EnableAutoEcoForApp { app_name, enabled })
            }
            TOOL_CLEAN_SAFE_TARGETS => {
                let ids = parse_non_empty_string_list(args, "target_ids")?;
                Ok(PlannedOperation::CleanSafeTargets { target_ids: ids })
            }
            TOOL_APPLY_DEBLOAT_RULES => {
                let ids = parse_non_empty_string_list(args, "rule_ids")?;
                Ok(PlannedOperation::ApplyDebloatRules { rule_ids: ids })
            }
            TOOL_SET_STARTUP_ITEM => {
                let id = parse_non_empty_string(args, "id")?;
                let enabled = args
                    .get("enabled")
                    .and_then(Value::as_bool)
                    .ok_or_else(|| AiError::PolicyRejected("缺少布尔字段 enabled".into()))?;
                Ok(PlannedOperation::SetStartupItem { id, enabled })
            }
            TOOL_SET_SCHEDULED_TASK => {
                let id = parse_non_empty_string(args, "id")?;
                let enabled = args
                    .get("enabled")
                    .and_then(Value::as_bool)
                    .ok_or_else(|| AiError::PolicyRejected("缺少布尔字段 enabled".into()))?;
                Ok(PlannedOperation::SetScheduledTask { id, enabled })
            }
            TOOL_KILL_PROCESS => {
                let pid_u64 = args
                    .get("pid")
                    .and_then(Value::as_u64)
                    .ok_or_else(|| AiError::PolicyRejected("缺少有效整数 pid".into()))?;
                let pid = u32::try_from(pid_u64)
                    .map_err(|_| AiError::PolicyRejected("pid 超出 u32 范围".into()))?;
                let expected_name = parse_non_empty_string(args, "expected_name")?;
                Ok(PlannedOperation::KillProcess { pid, expected_name })
            }
            TOOL_UNINSTALL_WHITELISTED_UWP => {
                let package_family_name = parse_non_empty_string(args, "package_family_name")?;
                Ok(PlannedOperation::UninstallWhitelistedUwp {
                    package_family_name,
                })
            }
            other => Err(AiError::PolicyRejected(format!("未注册的写工具: {other}"))),
        }
    }

    pub const fn tool_name(&self) -> &'static str {
        match self {
            PlannedOperation::TrimMemory => TOOL_TRIM_MEMORY,
            PlannedOperation::TrimAppMemory { .. } => TOOL_TRIM_APP_MEMORY,
            PlannedOperation::SetProcessEfficiencyMode { .. } => TOOL_SET_PROCESS_EFFICIENCY_MODE,
            PlannedOperation::SetPowerPlan { .. } => TOOL_SET_POWER_PLAN,
            PlannedOperation::AddAgentIgnoreApp { .. } => TOOL_ADD_AGENT_IGNORE_APP,
            PlannedOperation::EnableAutoEcoForApp { .. } => TOOL_ENABLE_AUTO_ECO_FOR_APP,
            PlannedOperation::CleanSafeTargets { .. } => TOOL_CLEAN_SAFE_TARGETS,
            PlannedOperation::ApplyDebloatRules { .. } => TOOL_APPLY_DEBLOAT_RULES,
            PlannedOperation::SetStartupItem { .. } => TOOL_SET_STARTUP_ITEM,
            PlannedOperation::SetScheduledTask { .. } => TOOL_SET_SCHEDULED_TASK,
            PlannedOperation::KillProcess { .. } => TOOL_KILL_PROCESS,
            PlannedOperation::UninstallWhitelistedUwp { .. } => TOOL_UNINSTALL_WHITELISTED_UWP,
        }
    }
}

fn parse_non_empty_string(args: &Value, key: &str) -> Result<String, AiError> {
    let val = args
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| AiError::PolicyRejected(format!("缺少非空字符串参数 {key}")))?;
    Ok(val.to_string())
}

fn parse_non_empty_string_list(args: &Value, key: &str) -> Result<Vec<String>, AiError> {
    let arr = args
        .get(key)
        .and_then(Value::as_array)
        .ok_or_else(|| AiError::PolicyRejected(format!("缺少数组参数 {key}")))?;
    let mut out = Vec::with_capacity(arr.len());
    for item in arr {
        let s = item
            .as_str()
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .ok_or_else(|| AiError::PolicyRejected(format!("参数 {key} 包含非字符串或空项")))?;
        if !out.iter().any(|existing| existing == s) {
            out.push(s.to_string());
        }
    }
    if out.is_empty() {
        return Err(AiError::PolicyRejected(format!("参数 {key} 不能为空数组")));
    }
    Ok(out)
}
