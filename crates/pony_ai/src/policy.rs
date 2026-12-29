//! Rust 策略门禁与 L3 绝对禁区硬拦截规则集。
//!
//! 所有模型发起的写工具调用都必须先通过 `PolicyGate` 校验；
//! 命中 L3 红线的请求会被直接剥离并记录透明拦截原因，绝不提供任何“强制绕过”选项。

use crate::client::ModelToolCall;
use crate::tools::{PlannedOperation, TOOL_INSPECT_DIRECTORY_SUMMARY, ToolTier, find_tool};
use pony_core::cleaner::{SafetyLevel, default_targets, is_path_protected};
use pony_core::debloat::catalog::{
    builtin_rules, find_rule, is_appx_forbidden, is_rule_forbidden, is_task_forbidden,
};
use pony_core::debloat::model::{DebloatRisk, RuleTarget};
use serde::{Deserialize, Serialize};
use std::path::Path;

/// L3 核心系统进程黑名单（大小写不敏感，比对时自动规范化 `.exe` 后缀）
pub const L3_CORE_PROCESSES: &[&str] = &[
    "System",
    "Registry",
    "Idle",
    "System Idle Process",
    "smss.exe",
    "csrss.exe",
    "wininit.exe",
    "winlogon.exe",
    "services.exe",
    "lsass.exe",
    "lsm.exe",
    "svchost.exe",
    "dwm.exe",
    "explorer.exe",
    "MsMpEng.exe",
    "NisSrv.exe",
    "SecurityHealthService.exe",
    "SgrmBroker.exe",
    "Memory Compression",
    "fontdrvhost.exe",
    "sihost.exe",
    "ctfmon.exe",
    "audiodg.exe",
    "WmiPrvSE.exe",
    "spoolsv.exe",
    "TrustedInstaller.exe",
    "TiWorker.exe",
    "SearchIndexer.exe",
    "conhost.exe",
    "RuntimeBroker.exe",
    "ShellExperienceHost.exe",
    "StartMenuExperienceHost.exe",
    "TextInputHost.exe",
    "Taskmgr.exe",
];

/// 受保护的启动项名称关键词（防止停用系统安全或基础壳层）
const FORBIDDEN_STARTUP_TOKENS: &[&str] = &[
    "securityhealth",
    "windefend",
    "msmpeng",
    "windows defender",
    "explorer.exe",
    "ctfmon",
];

/// 策略拦截原因码
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum PolicyBlockCode {
    UnregisteredTool,
    InvalidArguments,
    CoreSystemProcess,
    ProtectedPath,
    UnlistedCleanTarget,
    NonSafeCleanTarget,
    UnlistedDebloatRule,
    ForbiddenDebloatRule,
    ForbiddenScheduledTask,
    UnlistedOrForbiddenUwp,
    ForbiddenSystemModification,
}

/// 策略拦截详情
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct PolicyViolation {
    pub tool_name: String,
    pub reason_code: PolicyBlockCode,
    pub message: String,
}

/// 通过策略门禁校验后的受控写动作
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct ValidatedAction {
    pub tool_name: String,
    pub tier: ToolTier,
    pub title: String,
    pub description: String,
    pub reversible: bool,
    pub requires_uac: bool,
    pub operation: PlannedOperation,
}

/// 策略门禁评估结论
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PolicyDecision {
    Allowed(ValidatedAction),
    Blocked(PolicyViolation),
}

fn normalize_proc_name(name: &str) -> String {
    let trimmed = name.trim().to_ascii_lowercase();
    trimmed.strip_suffix(".exe").unwrap_or(&trimmed).to_string()
}

/// 检查目标进程是否属于 L3 核心系统进程（`pid <= 4` 或命中核心系统进程表）
pub fn is_core_system_process(pid: u32, name: &str) -> bool {
    if pid <= 4 {
        return true;
    }
    let norm = normalize_proc_name(name);
    if norm.is_empty() {
        return true;
    }
    L3_CORE_PROCESSES
        .iter()
        .any(|core| normalize_proc_name(core) == norm)
}

/// 检查路径是否命中 `pony_core::cleaner::safety::is_path_protected` 或敏感系统/文档目录
pub fn is_path_blocked(path: &Path) -> bool {
    let raw = path.to_string_lossy();
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return true;
    }
    if is_path_protected(path) {
        return true;
    }
    // 额外防御：禁止修改引导、凭据、防火墙或用户核心文档目录
    let normalized = trimmed.replace('/', "\\").to_ascii_lowercase();
    let sensitive_fragments = [
        "\\windows\\system32\\config",
        "\\windows\\system32\\drivers",
        "\\microsoft\\credentials",
        "\\microsoft\\protect",
        "\\boot\\",
        "\\efi\\",
    ];
    if sensitive_fragments.iter().any(|f| normalized.contains(f)) {
        return true;
    }
    // 禁止对 Unix 根目录或关键系统目录操作
    matches!(
        trimmed.trim_end_matches('/'),
        "" | "/" | "/etc" | "/boot" | "/usr" | "/bin" | "/sbin" | "/sys" | "/proc"
    )
}

/// Rust 策略门禁
#[derive(Clone, Debug, Default)]
pub struct PolicyGate;

impl PolicyGate {
    pub fn new() -> Self {
        Self
    }

    /// 校验 L0 只读工具调用（特别对 `inspect_directory_summary` 复核路径安全）
    pub fn validate_read_call(&self, call: &ModelToolCall) -> Result<(), PolicyViolation> {
        let Some(spec) = find_tool(&call.name) else {
            return Err(PolicyViolation {
                tool_name: call.name.clone(),
                reason_code: PolicyBlockCode::UnregisteredTool,
                message: format!("拒绝未注册工具 `{}`", call.name),
            });
        };
        if spec.tier != ToolTier::L0ReadOnly {
            return Err(PolicyViolation {
                tool_name: call.name.clone(),
                reason_code: PolicyBlockCode::ForbiddenSystemModification,
                message: format!("工具 `{}` 不是只读探针，禁止自动执行", call.name),
            });
        }
        if call.name == TOOL_INSPECT_DIRECTORY_SUMMARY {
            let path_str = call
                .arguments
                .get("path")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .unwrap_or("");
            if path_str.is_empty() || is_path_blocked(Path::new(path_str)) {
                return Err(PolicyViolation {
                    tool_name: call.name.clone(),
                    reason_code: PolicyBlockCode::ProtectedPath,
                    message: format!("已拦截对受保护路径 `{path_str}` 的目录检查请求"),
                });
            }
        }
        Ok(())
    }

    /// 校验并转换模型提议的 L1/L2 写工具调用；任何 L3 违规直接硬拦截
    pub fn evaluate_write_call(&self, call: &ModelToolCall) -> PolicyDecision {
        let Some(spec) = find_tool(&call.name) else {
            return PolicyDecision::Blocked(PolicyViolation {
                tool_name: call.name.clone(),
                reason_code: PolicyBlockCode::UnregisteredTool,
                message: format!("已拦截未注册的高危/未知工具 `{}`", call.name),
            });
        };

        if spec.tier == ToolTier::L0ReadOnly {
            return PolicyDecision::Blocked(PolicyViolation {
                tool_name: call.name.clone(),
                reason_code: PolicyBlockCode::InvalidArguments,
                message: format!("只读工具 `{}` 不应进入写操作行动单", call.name),
            });
        }

        let op = match PlannedOperation::parse(&call.name, &call.arguments) {
            Ok(op) => op,
            Err(err) => {
                return PolicyDecision::Blocked(PolicyViolation {
                    tool_name: call.name.clone(),
                    reason_code: PolicyBlockCode::InvalidArguments,
                    message: format!("参数校验失败：{err}"),
                });
            }
        };

        match op {
            PlannedOperation::TrimMemory => PolicyDecision::Allowed(ValidatedAction {
                tool_name: call.name.clone(),
                tier: ToolTier::L1SafeWrite,
                title: "释放闲置内存".into(),
                description: "对当前用户态闲置工作集执行安全内存整理，无数据副作用。".into(),
                reversible: true,
                requires_uac: false,
                operation: PlannedOperation::TrimMemory,
            }),

            PlannedOperation::TrimAppMemory { app_name } => {
                if pony_core::process_ctrl::is_protected_process(1000, &app_name) {
                    return PolicyDecision::Blocked(PolicyViolation {
                        tool_name: call.name.clone(),
                        reason_code: PolicyBlockCode::CoreSystemProcess,
                        message: format!("受保护的系统关键进程 `{app_name}` 禁止整理内存"),
                    });
                }
                PolicyDecision::Allowed(ValidatedAction {
                    tool_name: call.name.clone(),
                    tier: ToolTier::L1SafeWrite,
                    title: format!("释放 {app_name} 闲置内存"),
                    description: format!(
                        "定向整理同名应用 `{app_name}` 全部进程的工作集，不关闭应用也不影响数据。"
                    ),
                    reversible: true,
                    requires_uac: false,
                    operation: PlannedOperation::TrimAppMemory { app_name },
                })
            }

            PlannedOperation::SetProcessEfficiencyMode {
                pid,
                expected_name,
                enabled,
            } => {
                if pony_core::process_ctrl::is_protected_process(pid, &expected_name) {
                    return PolicyDecision::Blocked(PolicyViolation {
                        tool_name: call.name.clone(),
                        reason_code: PolicyBlockCode::CoreSystemProcess,
                        message: format!(
                            "受保护的系统关键进程 `{expected_name}` (PID {pid}) 禁止调整能效模式"
                        ),
                    });
                }
                let action_label = if enabled {
                    "开启能效模式（EcoQoS）"
                } else {
                    "恢复正常调度模式"
                };
                PolicyDecision::Allowed(ValidatedAction {
                    tool_name: call.name.clone(),
                    tier: ToolTier::L1SafeWrite,
                    title: format!("为 {expected_name} {action_label}"),
                    description: format!(
                        "对进程 `{expected_name}` (PID {pid}) {action_label}，可随时切回，无数据风险。"
                    ),
                    reversible: true,
                    requires_uac: false,
                    operation: PlannedOperation::SetProcessEfficiencyMode {
                        pid,
                        expected_name,
                        enabled,
                    },
                })
            }

            PlannedOperation::SetPowerPlan { plan } => {
                let label = match plan.as_str() {
                    "power_saver" => "节能模式",
                    "balanced" => "平衡模式",
                    "high_performance" => "高性能模式",
                    _ => {
                        return PolicyDecision::Blocked(PolicyViolation {
                            tool_name: call.name.clone(),
                            reason_code: PolicyBlockCode::InvalidArguments,
                            message: format!(
                                "不支持的电源计划 `{plan}`，仅允许 power_saver / balanced / high_performance"
                            ),
                        });
                    }
                };
                PolicyDecision::Allowed(ValidatedAction {
                    tool_name: call.name.clone(),
                    tier: ToolTier::L1SafeWrite,
                    title: format!("切换系统电源计划为{label}"),
                    description: format!("通过 Windows 原生电源 API 切换至{label}，可随时切回。"),
                    reversible: true,
                    requires_uac: false,
                    operation: PlannedOperation::SetPowerPlan { plan },
                })
            }

            PlannedOperation::AddAgentIgnoreApp { app_name } => {
                if pony_core::process_ctrl::is_protected_process(1000, &app_name) {
                    return PolicyDecision::Blocked(PolicyViolation {
                        tool_name: call.name.clone(),
                        reason_code: PolicyBlockCode::CoreSystemProcess,
                        message: format!(
                            "核心系统进程 `{app_name}` 本身受保护，无需加入免打扰列表"
                        ),
                    });
                }
                PolicyDecision::Allowed(ValidatedAction {
                    tool_name: call.name.clone(),
                    tier: ToolTier::L1SafeWrite,
                    title: format!("将 {app_name} 加入管家免打扰名单"),
                    description: format!(
                        "此后管家不再对 `{app_name}` 弹出高占用提醒或自动降速，可在设置页随时移除。"
                    ),
                    reversible: true,
                    requires_uac: false,
                    operation: PlannedOperation::AddAgentIgnoreApp { app_name },
                })
            }

            PlannedOperation::EnableAutoEcoForApp { app_name, enabled } => {
                if pony_core::process_ctrl::is_protected_process(1000, &app_name) {
                    return PolicyDecision::Blocked(PolicyViolation {
                        tool_name: call.name.clone(),
                        reason_code: PolicyBlockCode::CoreSystemProcess,
                        message: format!("受保护的系统关键进程 `{app_name}` 禁止加入后台省电规则"),
                    });
                }
                let action_label = if enabled {
                    "加入后台自动省电规则"
                } else {
                    "移出后台自动省电规则"
                };
                PolicyDecision::Allowed(ValidatedAction {
                    tool_name: call.name.clone(),
                    tier: ToolTier::L1SafeWrite,
                    title: format!("将 {app_name} {action_label}"),
                    description: format!(
                        "更新自动后台节能（EcoQoS）规则：`{app_name}` 切后台自动省电、切回前台秒恢复。"
                    ),
                    reversible: true,
                    requires_uac: false,
                    operation: PlannedOperation::EnableAutoEcoForApp { app_name, enabled },
                })
            }

            PlannedOperation::CleanSafeTargets { target_ids } => {
                let catalog = default_targets();
                let mut descriptions = Vec::new();
                for tid in &target_ids {
                    let Some(target) = catalog.iter().find(|t| t.id == *tid) else {
                        return PolicyDecision::Blocked(PolicyViolation {
                            tool_name: call.name.clone(),
                            reason_code: PolicyBlockCode::UnlistedCleanTarget,
                            message: format!("清理目标 `{tid}` 不在 cleaner 白名单中"),
                        });
                    };
                    if target.level != SafetyLevel::Safe {
                        return PolicyDecision::Blocked(PolicyViolation {
                            tool_name: call.name.clone(),
                            reason_code: PolicyBlockCode::NonSafeCleanTarget,
                            message: format!(
                                "清理目标 `{tid}` 风险等级为 {:?}，AI 仅允许操作 Safe 目标",
                                target.level
                            ),
                        });
                    }
                    if is_path_protected(Path::new(&target.path)) {
                        return PolicyDecision::Blocked(PolicyViolation {
                            tool_name: call.name.clone(),
                            reason_code: PolicyBlockCode::ProtectedPath,
                            message: format!("清理目标 `{tid}` 命中受保护系统路径"),
                        });
                    }
                    descriptions.push(target.description.clone());
                }

                PolicyDecision::Allowed(ValidatedAction {
                    tool_name: call.name.clone(),
                    tier: ToolTier::L1SafeWrite,
                    title: format!("清理 {} 项安全垃圾", target_ids.len()),
                    description: descriptions.join("、"),
                    reversible: false,
                    requires_uac: false,
                    operation: PlannedOperation::CleanSafeTargets { target_ids },
                })
            }

            PlannedOperation::ApplyDebloatRules { rule_ids } => {
                let mut requires_uac = false;
                let mut has_confirm = false;
                let mut names = Vec::new();

                for rid in &rule_ids {
                    let Some(rule) = find_rule(rid) else {
                        return PolicyDecision::Blocked(PolicyViolation {
                            tool_name: call.name.clone(),
                            reason_code: PolicyBlockCode::UnlistedDebloatRule,
                            message: format!("瘦身规则 `{rid}` 不在 debloat::catalog 白名单中"),
                        });
                    };
                    if rule.risk == DebloatRisk::Forbidden || is_rule_forbidden(&rule) {
                        return PolicyDecision::Blocked(PolicyViolation {
                            tool_name: call.name.clone(),
                            reason_code: PolicyBlockCode::ForbiddenDebloatRule,
                            message: format!("瘦身规则 `{rid}` 命中 Forbidden 系统红线"),
                        });
                    }
                    if rule.requires_admin {
                        requires_uac = true;
                    }
                    if rule.risk == DebloatRisk::Confirm {
                        has_confirm = true;
                    }
                    names.push(rule.name);
                }

                let tier = if has_confirm {
                    ToolTier::L2ConfirmWrite
                } else {
                    ToolTier::L1SafeWrite
                };

                PolicyDecision::Allowed(ValidatedAction {
                    tool_name: call.name.clone(),
                    tier,
                    title: format!("应用 {} 项 Win11 瘦身规则", rule_ids.len()),
                    description: format!("{}（执行前自动落盘回滚快照）", names.join("、")),
                    reversible: true,
                    requires_uac,
                    operation: PlannedOperation::ApplyDebloatRules { rule_ids },
                })
            }

            PlannedOperation::SetStartupItem { id, enabled } => {
                let lower = id.to_ascii_lowercase();
                if FORBIDDEN_STARTUP_TOKENS
                    .iter()
                    .any(|tok| lower.contains(tok))
                    || is_path_protected(Path::new(&id))
                {
                    return PolicyDecision::Blocked(PolicyViolation {
                        tool_name: call.name.clone(),
                        reason_code: PolicyBlockCode::ForbiddenSystemModification,
                        message: format!("已拦截对受保护系统启动项 `{id}` 的修改"),
                    });
                }

                let verb = if enabled { "启用" } else { "禁用" };
                PolicyDecision::Allowed(ValidatedAction {
                    tool_name: call.name.clone(),
                    tier: ToolTier::L2ConfirmWrite,
                    title: format!("{verb}自启项 `{id}`"),
                    description: format!("将第三方开机自启项 `{id}` 设为{verb}（可一键撤销）"),
                    reversible: true,
                    requires_uac: false,
                    operation: PlannedOperation::SetStartupItem { id, enabled },
                })
            }

            PlannedOperation::SetScheduledTask { id, enabled } => {
                if is_task_forbidden(&id) {
                    return PolicyDecision::Blocked(PolicyViolation {
                        tool_name: call.name.clone(),
                        reason_code: PolicyBlockCode::ForbiddenScheduledTask,
                        message: format!("已拦截对受保护系统计划任务 `{id}` 的修改"),
                    });
                }

                let verb = if enabled { "启用" } else { "禁用" };
                PolicyDecision::Allowed(ValidatedAction {
                    tool_name: call.name.clone(),
                    tier: ToolTier::L2ConfirmWrite,
                    title: format!("{verb}计划任务 `{id}`"),
                    description: format!("将计划任务 `{id}` 设为{verb}（可撤销）"),
                    reversible: true,
                    requires_uac: true,
                    operation: PlannedOperation::SetScheduledTask { id, enabled },
                })
            }

            PlannedOperation::KillProcess { pid, expected_name } => {
                if is_core_system_process(pid, &expected_name) {
                    return PolicyDecision::Blocked(PolicyViolation {
                        tool_name: call.name.clone(),
                        reason_code: PolicyBlockCode::CoreSystemProcess,
                        message: format!("已拦截终止核心系统进程 `{expected_name}` (PID {pid})"),
                    });
                }

                PolicyDecision::Allowed(ValidatedAction {
                    tool_name: call.name.clone(),
                    tier: ToolTier::L2ConfirmWrite,
                    title: format!("结束进程 `{expected_name}` (PID {pid})"),
                    description: "执行前将二次核对 PID、进程名与启动时间以防止误杀".into(),
                    reversible: false,
                    requires_uac: false,
                    operation: PlannedOperation::KillProcess { pid, expected_name },
                })
            }

            PlannedOperation::UninstallWhitelistedUwp {
                package_family_name,
            } => {
                if is_appx_forbidden(&package_family_name) {
                    return PolicyDecision::Blocked(PolicyViolation {
                        tool_name: call.name.clone(),
                        reason_code: PolicyBlockCode::UnlistedOrForbiddenUwp,
                        message: format!("已拦截卸载核心系统 UWP 组件 `{package_family_name}`"),
                    });
                }

                let whitelisted = builtin_rules().into_iter().any(|rule| {
                    rule.risk != DebloatRisk::Forbidden
                        && !is_rule_forbidden(&rule)
                        && rule.targets.iter().any(|t| match t {
                            RuleTarget::AppxPackage {
                                package_family_name: pfn,
                                ..
                            } => pfn.eq_ignore_ascii_case(&package_family_name),
                            _ => false,
                        })
                });

                if !whitelisted {
                    return PolicyDecision::Blocked(PolicyViolation {
                        tool_name: call.name.clone(),
                        reason_code: PolicyBlockCode::UnlistedOrForbiddenUwp,
                        message: format!(
                            "UWP 应用 `{package_family_name}` 不在 debloat::catalog 卸载白名单中"
                        ),
                    });
                }

                PolicyDecision::Allowed(ValidatedAction {
                    tool_name: call.name.clone(),
                    tier: ToolTier::L2ConfirmWrite,
                    title: format!("卸载白名单 UWP 应用 `{package_family_name}`"),
                    description: "卸载预装 UWP 应用（后续可从 Microsoft Store 重新安装）".into(),
                    reversible: true,
                    requires_uac: false,
                    operation: PlannedOperation::UninstallWhitelistedUwp {
                        package_family_name,
                    },
                })
            }
        }
    }
}
