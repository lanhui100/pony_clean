//! 配置漂移检测：比对用户期望启用的瘦身规则与系统当前真实状态，
//! 识别被 Windows 累积更新或外部程序重置回默认值的规则项。

use super::catalog::{find_rule, is_rule_forbidden};
use super::model::{DriftItem, RuleApplyState};
use super::{SystemBackend, detect_rule_status};

/// 对比期望启用的规则 ID 列表与当前系统状态，返回发生漂移的规则列表。
///
/// - 若某条规则因当前 OS Build 不适用（`NotApplicable`），不会误报为漂移。
/// - 若某条规则当前为 `NotApplied` / `Partial` / `Error`，则输出为 `DriftItem`。
pub fn check_drift(desired_rule_ids: &[String], backend: &dyn SystemBackend) -> Vec<DriftItem> {
    let mut drifted = Vec::new();

    for rule_id in desired_rule_ids {
        let Some(rule) = find_rule(rule_id) else {
            continue;
        };
        if is_rule_forbidden(&rule) {
            continue;
        }

        let status = detect_rule_status(&rule, backend);
        match status.state {
            RuleApplyState::Applied | RuleApplyState::NotApplicable => {}
            RuleApplyState::NotApplied | RuleApplyState::Partial | RuleApplyState::Error => {
                let reason = status.detail.unwrap_or_else(|| match status.state {
                    RuleApplyState::NotApplied => {
                        "规则配置已被系统更新或外部修改重置为默认状态".to_string()
                    }
                    RuleApplyState::Partial => {
                        "规则部分目标已被重置，需要重新应用以保持完整生效".to_string()
                    }
                    RuleApplyState::Error => "检测规则当前状态时发生错误".to_string(),
                    _ => String::new(),
                });
                drifted.push(DriftItem {
                    rule_id: rule.id,
                    rule_name: rule.name,
                    category: rule.category,
                    risk: rule.risk,
                    requires_admin: rule.requires_admin,
                    expected_applied: true,
                    current_state: status.state,
                    reason,
                });
            }
        }
    }

    drifted
}
