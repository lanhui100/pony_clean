//! 声明式 Win11 瘦身与快照回滚引擎的核心数据模型。

use serde::{Deserialize, Serialize};
use std::fmt;

/// 瘦身规则的风险等级（延续 ADR-004 三级分级心智）
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum DebloatRisk {
    /// 安全减负：默认推荐，纯可逆开关，无系统核心依赖风险
    Safe,
    /// 进阶释放：默认不勾选，需展示副作用说明并由用户确认
    Confirm,
    /// 系统红线：代码层硬拒绝，禁止通过任何公开 API 修改
    Forbidden,
}

/// 瘦身规则所属分类
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum DebloatCategory {
    /// 系统界面、锁屏、开始菜单、资源管理器、搜索与浏览器广告/推荐
    AdsAndSuggestions,
    /// 诊断遥测级别、遥测服务与遥测计划任务
    Telemetry,
    /// AI 后台组件（Copilot / Recall / WSAIFabricSvc）与游戏录制覆盖层
    AiAndBackground,
    /// 白名单预装 UWP 应用（可从 Microsoft Store 重装）
    PreinstalledApps,
}

/// 执行规则所需的权限作用域
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum PrivilegeScope {
    /// 仅操作当前用户范围（HKCU / 当前用户 Appx），无需 UAC 提权
    UserScope,
    /// 涉及机器级资源（HKLM / SCM 服务 / 计划任务），需单次 UAC 提权
    AdminScope,
}

/// 注册表根键
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "UPPERCASE")]
pub enum RegistryHive {
    Hkcu,
    Hklm,
}

impl RegistryHive {
    pub fn as_str(self) -> &'static str {
        match self {
            RegistryHive::Hkcu => "HKCU",
            RegistryHive::Hklm => "HKLM",
        }
    }
}

/// 支持的注册表值类型与数据
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "type", content = "data", rename_all = "snake_case")]
pub enum RegistryValue {
    Dword(u32),
    Qword(u64),
    Sz(String),
    ExpandSz(String),
}

/// Windows 服务启动类型（对应 Win32 `SERVICE_START_TYPE`）
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum ServiceStartType {
    Boot,
    System,
    Auto,
    Demand,
    Disabled,
}

impl ServiceStartType {
    pub fn as_u32(self) -> u32 {
        match self {
            ServiceStartType::Boot => 0,
            ServiceStartType::System => 1,
            ServiceStartType::Auto => 2,
            ServiceStartType::Demand => 3,
            ServiceStartType::Disabled => 4,
        }
    }

    pub fn from_u32(raw: u32) -> Option<Self> {
        match raw {
            0 => Some(ServiceStartType::Boot),
            1 => Some(ServiceStartType::System),
            2 => Some(ServiceStartType::Auto),
            3 => Some(ServiceStartType::Demand),
            4 => Some(ServiceStartType::Disabled),
            _ => None,
        }
    }
}

/// 单条规则作用的系统目标
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RuleTarget {
    /// 注册表键值
    Registry {
        hive: RegistryHive,
        subkey: String,
        value_name: String,
        desired_value: RegistryValue,
    },
    /// Windows SCM 系统服务
    Service {
        service_name: String,
        desired_start_type: ServiceStartType,
    },
    /// Windows Task Scheduler 计划任务
    ScheduledTask {
        task_path: String,
        desired_enabled: bool,
    },
    /// 白名单预装 UWP 应用包
    AppxPackage {
        package_family_name: String,
        package_name_pattern: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        store_id: Option<String>,
        reinstall_hint: String,
    },
}

/// 声明式 Win11 瘦身规则定义
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct DebloatRule {
    pub id: String,
    pub name: String,
    pub description: String,
    pub impact_note: String,
    pub category: DebloatCategory,
    pub risk: DebloatRisk,
    pub scope: PrivilegeScope,
    pub requires_admin: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_os_build: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_os_build: Option<u32>,
    pub targets: Vec<RuleTarget>,
}

/// 规则在当前系统上的检测状态
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum RuleApplyState {
    /// 所有目标均已处于期望状态
    Applied,
    /// 尚未应用（全部目标未达到期望状态）
    NotApplied,
    /// 部分目标已生效、部分未生效（如系统更新重置了其中部分键值）
    Partial,
    /// 当前系统版本或环境不适用（如 OS Build 超出适用范围或组件不存在）
    NotApplicable,
    /// 检测时发生错误
    Error,
}

/// 规则当前生效状态快照（用于 UI 展示与漂移对比）
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct RuleStatus {
    pub rule_id: String,
    pub applied: bool,
    pub state: RuleApplyState,
    pub requires_admin: bool,
    pub risk: DebloatRisk,
    pub category: DebloatCategory,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

/// 修改前采集的单个目标原始状态（用于精确回滚）
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum OriginalTargetState {
    Registry {
        hive: RegistryHive,
        subkey: String,
        value_name: String,
        key_existed: bool,
        value_existed: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        previous_value: Option<RegistryValue>,
    },
    Service {
        service_name: String,
        existed: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        previous_start_type: Option<ServiceStartType>,
    },
    ScheduledTask {
        task_path: String,
        existed: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        previous_enabled: Option<bool>,
    },
    AppxPackage {
        package_family_name: String,
        package_name_pattern: String,
        was_installed: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        store_id: Option<String>,
        reinstall_hint: String,
    },
}

/// 单条规则的操作前快照条目
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct SnapshotEntry {
    pub rule_id: String,
    pub rule_name: String,
    pub captured_at: String,
    pub targets: Vec<OriginalTargetState>,
}

/// 一次批量瘦身操作的持久化快照记录
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct DebloatSnapshot {
    pub id: String,
    pub created_at: String,
    pub label: String,
    pub rule_ids: Vec<String>,
    pub entries: Vec<SnapshotEntry>,
    #[serde(default)]
    pub rolled_back: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rolled_back_at: Option<String>,
}

/// 单条规则的应用/回滚执行结果
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct RuleExecutionOutcome {
    pub rule_id: String,
    pub success: bool,
    pub skipped: bool,
    pub message: String,
}

/// 批量应用规则的汇总报告
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct ApplyReport {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snapshot_id: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub snapshot_ids: Vec<String>,
    pub applied_count: usize,
    pub skipped_count: usize,
    pub failed_count: usize,
    pub outcomes: Vec<RuleExecutionOutcome>,
}

/// 快照或单规则回滚的汇总报告
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct RollbackReport {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snapshot_id: Option<String>,
    pub restored_count: usize,
    pub skipped_count: usize,
    pub failed_count: usize,
    pub outcomes: Vec<RuleExecutionOutcome>,
}

/// 漂移检测发现的被外部重置的规则项
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct DriftItem {
    pub rule_id: String,
    pub rule_name: String,
    pub category: DebloatCategory,
    pub risk: DebloatRisk,
    pub requires_admin: bool,
    pub expected_applied: bool,
    pub current_state: RuleApplyState,
    pub reason: String,
}

/// 瘦身引擎统一错误类型
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DebloatError {
    ForbiddenTarget(String),
    RuleNotFound(String),
    SnapshotNotFound(String),
    SnapshotIo(String),
    Backend(String),
    UnsupportedPlatform(String),
    InvalidOperation(String),
}

impl fmt::Display for DebloatError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DebloatError::ForbiddenTarget(msg) => write!(f, "禁止操作受保护的系统红线目标: {msg}"),
            DebloatError::RuleNotFound(id) => write!(f, "未找到声明式瘦身规则: {id}"),
            DebloatError::SnapshotNotFound(id) => write!(f, "未找到对应的瘦身快照: {id}"),
            DebloatError::SnapshotIo(msg) => write!(f, "快照持久化失败（已中止变更）: {msg}"),
            DebloatError::Backend(msg) => write!(f, "底层系统操作失败: {msg}"),
            DebloatError::UnsupportedPlatform(msg) => write!(f, "当前平台不支持该操作: {msg}"),
            DebloatError::InvalidOperation(msg) => write!(f, "无效的瘦身操作: {msg}"),
        }
    }
}

impl std::error::Error for DebloatError {}
