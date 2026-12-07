//! 声明式 Windows 11 瘦身、操作前快照回滚与配置漂移检测引擎。
//!
//! 架构特性：
//! - 零 Tauri 依赖，纯 Rust 跨平台可测；
//! - 通过 `SystemBackend` trait 解耦真实 Win32 操作与内存 `MockBackend`；
//! - 所有修改强制遵循 Snapshot-Before-Write，快照落盘失败则立即中止写入；
//! - 所有公开入口在代码层硬拒绝 `Forbidden` 红线服务与受保护注册表路径。

pub mod appx;
pub mod catalog;
pub mod drift;
pub mod model;
pub mod registry;
pub mod services;
pub mod snapshot;
pub mod tasks;

#[cfg(test)]
mod tests;

use catalog::{builtin_rules, find_rule, is_rule_forbidden, is_target_forbidden};
use model::{
    ApplyReport, DebloatError, DebloatRule, PrivilegeScope, RegistryHive, RegistryValue,
    RollbackReport, RuleApplyState, RuleExecutionOutcome, RuleStatus, RuleTarget, ServiceStartType,
};
use registry::RegistryReadResult;
use snapshot::{SnapshotStore, capture_snapshot, restore_target_state};
use std::collections::{HashMap, HashSet};
use std::sync::RwLock;
use std::sync::atomic::{AtomicUsize, Ordering};

/// 底层系统读写抽象（支持真实 Windows 后端与内存 MockBackend）
pub trait SystemBackend: Send + Sync {
    /// 当前 Windows OS Build 号（如 22631 / 26100）；返回 `None` 表示不限制 Build
    fn os_build(&self) -> Option<u32> {
        None
    }

    fn read_registry(
        &self,
        hive: RegistryHive,
        subkey: &str,
        value_name: &str,
    ) -> Result<RegistryReadResult, DebloatError>;

    fn write_registry(
        &self,
        hive: RegistryHive,
        subkey: &str,
        value_name: &str,
        value: &RegistryValue,
    ) -> Result<(), DebloatError>;

    fn delete_registry_value(
        &self,
        hive: RegistryHive,
        subkey: &str,
        value_name: &str,
        delete_key_if_empty: bool,
    ) -> Result<(), DebloatError>;

    fn query_service(&self, service_name: &str) -> Result<Option<ServiceStartType>, DebloatError>;

    fn set_service_start_type(
        &self,
        service_name: &str,
        start_type: ServiceStartType,
    ) -> Result<(), DebloatError>;

    fn query_task(&self, task_path: &str) -> Result<Option<bool>, DebloatError>;

    fn set_task_enabled(&self, task_path: &str, enabled: bool) -> Result<(), DebloatError>;

    fn query_appx_installed(&self, package_name_pattern: &str) -> Result<bool, DebloatError>;

    fn remove_appx_package(
        &self,
        package_family_name: &str,
        package_name_pattern: &str,
    ) -> Result<(), DebloatError>;
}

/// 真实系统后端（Windows 下调用 Win32 注册表 / SCM / schtasks / Appx；非 Windows 返回安全 stub）
#[derive(Clone, Copy, Debug, Default)]
pub struct RealBackend;

impl SystemBackend for RealBackend {
    fn os_build(&self) -> Option<u32> {
        #[cfg(windows)]
        {
            match registry::read_system_registry(
                RegistryHive::Hklm,
                r"SOFTWARE\Microsoft\Windows NT\CurrentVersion",
                "CurrentBuildNumber",
            ) {
                Ok(RegistryReadResult {
                    value: Some(RegistryValue::Sz(s)),
                    ..
                }) => s.trim().parse::<u32>().ok(),
                _ => None,
            }
        }
        #[cfg(not(windows))]
        {
            None
        }
    }

    fn read_registry(
        &self,
        hive: RegistryHive,
        subkey: &str,
        value_name: &str,
    ) -> Result<RegistryReadResult, DebloatError> {
        registry::read_system_registry(hive, subkey, value_name)
    }

    fn write_registry(
        &self,
        hive: RegistryHive,
        subkey: &str,
        value_name: &str,
        value: &RegistryValue,
    ) -> Result<(), DebloatError> {
        registry::write_system_registry(hive, subkey, value_name, value)
    }

    fn delete_registry_value(
        &self,
        hive: RegistryHive,
        subkey: &str,
        value_name: &str,
        delete_key_if_empty: bool,
    ) -> Result<(), DebloatError> {
        registry::delete_system_registry_value(hive, subkey, value_name, delete_key_if_empty)
    }

    fn query_service(&self, service_name: &str) -> Result<Option<ServiceStartType>, DebloatError> {
        services::query_system_service(service_name)
    }

    fn set_service_start_type(
        &self,
        service_name: &str,
        start_type: ServiceStartType,
    ) -> Result<(), DebloatError> {
        services::set_system_service_start_type(service_name, start_type)
    }

    fn query_task(&self, task_path: &str) -> Result<Option<bool>, DebloatError> {
        tasks::query_system_task(task_path)
    }

    fn set_task_enabled(&self, task_path: &str, enabled: bool) -> Result<(), DebloatError> {
        tasks::set_system_task_enabled(task_path, enabled)
    }

    fn query_appx_installed(&self, package_name_pattern: &str) -> Result<bool, DebloatError> {
        appx::query_system_appx_installed(package_name_pattern)
    }

    fn remove_appx_package(
        &self,
        package_family_name: &str,
        package_name_pattern: &str,
    ) -> Result<(), DebloatError> {
        appx::remove_system_appx_package(package_family_name, package_name_pattern)
    }
}

#[derive(Default)]
struct MockState {
    os_build: Option<u32>,
    /// (hive, normalized_lowercase_subkey) -> (lowercase_value_name -> RegistryValue)
    registry: HashMap<(RegistryHive, String), HashMap<String, RegistryValue>>,
    /// lowercase_service_name -> ServiceStartType
    services: HashMap<String, ServiceStartType>,
    /// lowercase_task_path -> enabled
    tasks: HashMap<String, bool>,
    /// lowercase_package_name_pattern
    appx_packages: HashSet<String>,
}

/// 纯内存系统后端，用于跨平台全量单元测试与干跑仿真
#[derive(Default)]
pub struct MockBackend {
    state: RwLock<MockState>,
    mutations: AtomicUsize,
}

impl MockBackend {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_os_build(os_build: u32) -> Self {
        let backend = Self::new();
        backend.set_os_build(Some(os_build));
        backend
    }

    pub fn set_os_build(&self, os_build: Option<u32>) {
        if let Ok(mut guard) = self.state.write() {
            guard.os_build = os_build;
        }
    }

    fn norm_subkey(subkey: &str) -> String {
        subkey
            .trim()
            .replace('/', "\\")
            .trim_start_matches('\\')
            .to_ascii_lowercase()
    }

    fn norm_task(task_path: &str) -> String {
        let s = task_path.trim().replace('/', "\\");
        let with_leading = if s.starts_with('\\') {
            s
        } else {
            format!("\\{s}")
        };
        with_leading.to_ascii_lowercase()
    }

    /// 预置一个存在的空注册表子键（不含任何值）
    pub fn seed_registry_key(&self, hive: RegistryHive, subkey: &str) {
        if let Ok(mut guard) = self.state.write() {
            guard
                .registry
                .entry((hive, Self::norm_subkey(subkey)))
                .or_default();
        }
    }

    /// 预置一个已存在的注册表键值
    pub fn seed_registry_value(
        &self,
        hive: RegistryHive,
        subkey: &str,
        value_name: &str,
        value: RegistryValue,
    ) {
        if let Ok(mut guard) = self.state.write() {
            guard
                .registry
                .entry((hive, Self::norm_subkey(subkey)))
                .or_default()
                .insert(value_name.to_ascii_lowercase(), value);
        }
    }

    /// 预置一个系统服务及其启动类型
    pub fn seed_service(&self, service_name: &str, start_type: ServiceStartType) {
        if let Ok(mut guard) = self.state.write() {
            guard
                .services
                .insert(service_name.trim().to_ascii_lowercase(), start_type);
        }
    }

    /// 预置一个计划任务及其启用状态
    pub fn seed_task(&self, task_path: &str, enabled: bool) {
        if let Ok(mut guard) = self.state.write() {
            guard.tasks.insert(Self::norm_task(task_path), enabled);
        }
    }

    /// 预置一个已安装的 UWP 包
    pub fn seed_appx(&self, package_name_pattern: &str) {
        if let Ok(mut guard) = self.state.write() {
            guard
                .appx_packages
                .insert(package_name_pattern.trim().to_ascii_lowercase());
        }
    }

    /// 检查注册表子键当前是否存在
    pub fn has_registry_key(&self, hive: RegistryHive, subkey: &str) -> bool {
        self.state
            .read()
            .map(|g| g.registry.contains_key(&(hive, Self::norm_subkey(subkey))))
            .unwrap_or(false)
    }

    /// 获取注册表当前值
    pub fn get_registry_value(
        &self,
        hive: RegistryHive,
        subkey: &str,
        value_name: &str,
    ) -> Option<RegistryValue> {
        self.state.read().ok().and_then(|g| {
            g.registry
                .get(&(hive, Self::norm_subkey(subkey)))
                .and_then(|m| m.get(&value_name.to_ascii_lowercase()))
                .cloned()
        })
    }

    /// 获取服务当前 StartType
    pub fn get_service(&self, service_name: &str) -> Option<ServiceStartType> {
        self.state.read().ok().and_then(|g| {
            g.services
                .get(&service_name.trim().to_ascii_lowercase())
                .copied()
        })
    }

    /// 获取计划任务当前启用状态
    pub fn get_task(&self, task_path: &str) -> Option<bool> {
        self.state
            .read()
            .ok()
            .and_then(|g| g.tasks.get(&Self::norm_task(task_path)).copied())
    }

    /// 检查 UWP 包当前是否已安装
    pub fn has_appx(&self, package_name_pattern: &str) -> bool {
        self.state
            .read()
            .map(|g| {
                g.appx_packages
                    .contains(&package_name_pattern.trim().to_ascii_lowercase())
            })
            .unwrap_or(false)
    }

    /// 返回自创建以来发生的实际写操作次数（用于验证快照失败时零变更）
    pub fn mutation_count(&self) -> usize {
        self.mutations.load(Ordering::SeqCst)
    }
}

impl SystemBackend for MockBackend {
    fn os_build(&self) -> Option<u32> {
        self.state.read().ok().and_then(|g| g.os_build)
    }

    fn read_registry(
        &self,
        hive: RegistryHive,
        subkey: &str,
        value_name: &str,
    ) -> Result<RegistryReadResult, DebloatError> {
        let guard = self
            .state
            .read()
            .map_err(|e| DebloatError::Backend(format!("MockBackend 锁异常: {e}")))?;
        let key = (hive, Self::norm_subkey(subkey));
        let Some(values) = guard.registry.get(&key) else {
            return Ok(RegistryReadResult {
                key_existed: false,
                value_existed: false,
                value: None,
            });
        };
        let val = values.get(&value_name.to_ascii_lowercase()).cloned();
        Ok(RegistryReadResult {
            key_existed: true,
            value_existed: val.is_some(),
            value: val,
        })
    }

    fn write_registry(
        &self,
        hive: RegistryHive,
        subkey: &str,
        value_name: &str,
        value: &RegistryValue,
    ) -> Result<(), DebloatError> {
        registry::ensure_registry_allowed(subkey)?;
        let mut guard = self
            .state
            .write()
            .map_err(|e| DebloatError::Backend(format!("MockBackend 锁异常: {e}")))?;
        guard
            .registry
            .entry((hive, Self::norm_subkey(subkey)))
            .or_default()
            .insert(value_name.to_ascii_lowercase(), value.clone());
        self.mutations.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }

    fn delete_registry_value(
        &self,
        hive: RegistryHive,
        subkey: &str,
        value_name: &str,
        delete_key_if_empty: bool,
    ) -> Result<(), DebloatError> {
        registry::ensure_registry_allowed(subkey)?;
        let mut guard = self
            .state
            .write()
            .map_err(|e| DebloatError::Backend(format!("MockBackend 锁异常: {e}")))?;
        let key = (hive, Self::norm_subkey(subkey));
        if let Some(values) = guard.registry.get_mut(&key) {
            values.remove(&value_name.to_ascii_lowercase());
            if delete_key_if_empty && values.is_empty() {
                guard.registry.remove(&key);
            }
            self.mutations.fetch_add(1, Ordering::SeqCst);
        }
        Ok(())
    }

    fn query_service(&self, service_name: &str) -> Result<Option<ServiceStartType>, DebloatError> {
        let guard = self
            .state
            .read()
            .map_err(|e| DebloatError::Backend(format!("MockBackend 锁异常: {e}")))?;
        Ok(guard
            .services
            .get(&service_name.trim().to_ascii_lowercase())
            .copied())
    }

    fn set_service_start_type(
        &self,
        service_name: &str,
        start_type: ServiceStartType,
    ) -> Result<(), DebloatError> {
        services::ensure_service_allowed(service_name)?;
        let mut guard = self
            .state
            .write()
            .map_err(|e| DebloatError::Backend(format!("MockBackend 锁异常: {e}")))?;
        let key = service_name.trim().to_ascii_lowercase();
        if !guard.services.contains_key(&key) {
            return Err(DebloatError::Backend(format!("服务 {service_name} 不存在")));
        }
        guard.services.insert(key, start_type);
        self.mutations.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }

    fn query_task(&self, task_path: &str) -> Result<Option<bool>, DebloatError> {
        let guard = self
            .state
            .read()
            .map_err(|e| DebloatError::Backend(format!("MockBackend 锁异常: {e}")))?;
        Ok(guard.tasks.get(&Self::norm_task(task_path)).copied())
    }

    fn set_task_enabled(&self, task_path: &str, enabled: bool) -> Result<(), DebloatError> {
        tasks::ensure_task_allowed(task_path)?;
        let mut guard = self
            .state
            .write()
            .map_err(|e| DebloatError::Backend(format!("MockBackend 锁异常: {e}")))?;
        let key = Self::norm_task(task_path);
        if !guard.tasks.contains_key(&key) {
            return Err(DebloatError::Backend(format!(
                "计划任务 {task_path} 不存在"
            )));
        }
        guard.tasks.insert(key, enabled);
        self.mutations.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }

    fn query_appx_installed(&self, package_name_pattern: &str) -> Result<bool, DebloatError> {
        let guard = self
            .state
            .read()
            .map_err(|e| DebloatError::Backend(format!("MockBackend 锁异常: {e}")))?;
        Ok(guard
            .appx_packages
            .contains(&package_name_pattern.trim().to_ascii_lowercase()))
    }

    fn remove_appx_package(
        &self,
        package_family_name: &str,
        package_name_pattern: &str,
    ) -> Result<(), DebloatError> {
        appx::ensure_appx_allowed(package_family_name, package_name_pattern)?;
        let mut guard = self
            .state
            .write()
            .map_err(|e| DebloatError::Backend(format!("MockBackend 锁异常: {e}")))?;
        if guard
            .appx_packages
            .remove(&package_name_pattern.trim().to_ascii_lowercase())
        {
            self.mutations.fetch_add(1, Ordering::SeqCst);
        }
        Ok(())
    }
}

/// 检查规则是否适用于当前 OS Build
pub fn is_rule_applicable_for_build(rule: &DebloatRule, os_build: Option<u32>) -> bool {
    let Some(build) = os_build else {
        return true;
    };
    if let Some(min) = rule.min_os_build
        && build < min
    {
        return false;
    }
    if let Some(max) = rule.max_os_build
        && build > max
    {
        return false;
    }
    true
}

/// 检测单条规则在当前系统上的生效状态
pub fn detect_rule_status(rule: &DebloatRule, backend: &dyn SystemBackend) -> RuleStatus {
    if is_rule_forbidden(rule) {
        return RuleStatus {
            rule_id: rule.id.clone(),
            applied: false,
            state: RuleApplyState::Error,
            requires_admin: rule.requires_admin,
            risk: rule.risk,
            category: rule.category,
            detail: Some("规则命中系统红线（Forbidden）".into()),
        };
    }

    let build = backend.os_build();
    if !is_rule_applicable_for_build(rule, build) {
        return RuleStatus {
            rule_id: rule.id.clone(),
            applied: false,
            state: RuleApplyState::NotApplicable,
            requires_admin: rule.requires_admin,
            risk: rule.risk,
            category: rule.category,
            detail: Some(format!("当前系统版本（Build {:?}）不适用该规则", build)),
        };
    }

    if rule.targets.is_empty() {
        return RuleStatus {
            rule_id: rule.id.clone(),
            applied: false,
            state: RuleApplyState::NotApplicable,
            requires_admin: rule.requires_admin,
            risk: rule.risk,
            category: rule.category,
            detail: Some("规则未定义目标".into()),
        };
    }

    let mut matched = 0usize;
    let mut applicable = 0usize;
    let mut mismatched_details = Vec::new();

    for target in &rule.targets {
        match check_target_applied(target, backend) {
            Ok(Some(true)) => {
                applicable += 1;
                matched += 1;
            }
            Ok(Some(false)) => {
                applicable += 1;
                mismatched_details.push(describe_target(target));
            }
            Ok(None) => {
                // 服务或计划任务在本机不存在，视为不适用
            }
            Err(e) => {
                return RuleStatus {
                    rule_id: rule.id.clone(),
                    applied: false,
                    state: RuleApplyState::Error,
                    requires_admin: rule.requires_admin,
                    risk: rule.risk,
                    category: rule.category,
                    detail: Some(e.to_string()),
                };
            }
        }
    }

    if applicable == 0 {
        return RuleStatus {
            rule_id: rule.id.clone(),
            applied: false,
            state: RuleApplyState::NotApplicable,
            requires_admin: rule.requires_admin,
            risk: rule.risk,
            category: rule.category,
            detail: Some("目标组件在当前系统不存在".into()),
        };
    }

    let (applied, state, detail) = if matched == applicable {
        (true, RuleApplyState::Applied, None)
    } else if matched == 0 {
        (
            false,
            RuleApplyState::NotApplied,
            Some(format!("未生效目标: {}", mismatched_details.join(", "))),
        )
    } else {
        (
            false,
            RuleApplyState::Partial,
            Some(format!(
                "部分生效（{matched}/{applicable}），待应用: {}",
                mismatched_details.join(", ")
            )),
        )
    };

    RuleStatus {
        rule_id: rule.id.clone(),
        applied,
        state,
        requires_admin: rule.requires_admin,
        risk: rule.risk,
        category: rule.category,
        detail,
    }
}

/// 枚举全部内置规则及其在当前系统上的检测状态
pub fn list_rule_statuses(backend: &dyn SystemBackend) -> Vec<RuleStatus> {
    builtin_rules()
        .iter()
        .map(|rule| detect_rule_status(rule, backend))
        .collect()
}

/// 按权限作用域将待执行规则 ID 拆分为 `(UserScope, AdminScope)`（供按需 UAC 提权通道使用）
pub fn split_rules_by_scope(
    rule_ids: &[String],
) -> Result<(Vec<String>, Vec<String>), DebloatError> {
    let mut user_scope = Vec::new();
    let mut admin_scope = Vec::new();

    for id in rule_ids {
        let rule = find_rule(id).ok_or_else(|| DebloatError::RuleNotFound(id.clone()))?;
        if is_rule_forbidden(&rule) {
            return Err(DebloatError::ForbiddenTarget(rule.id));
        }
        match rule.scope {
            PrivilegeScope::UserScope => user_scope.push(rule.id),
            PrivilegeScope::AdminScope => admin_scope.push(rule.id),
        }
    }

    Ok((user_scope, admin_scope))
}

/// 批量应用内置规则（强制 Snapshot-Before-Write 与幂等跳过）
pub fn apply_rules(
    rule_ids: &[String],
    label: &str,
    backend: &dyn SystemBackend,
    store: &SnapshotStore,
) -> Result<ApplyReport, DebloatError> {
    let mut resolved = Vec::with_capacity(rule_ids.len());
    let mut seen = HashSet::new();

    for id in rule_ids {
        if !seen.insert(id.clone()) {
            continue;
        }
        let rule = find_rule(id).ok_or_else(|| DebloatError::RuleNotFound(id.clone()))?;
        resolved.push(rule);
    }

    apply_resolved_rules(&resolved, label, backend, store)
}

/// 对已解析的规则切片执行校验、Snapshot-Before-Write 与写入（公开用于测试红线拦截与自定义规则校验）
pub fn apply_resolved_rules(
    rules: &[DebloatRule],
    label: &str,
    backend: &dyn SystemBackend,
    store: &SnapshotStore,
) -> Result<ApplyReport, DebloatError> {
    // 1. 红线硬校验：任何一条规则或目标触及 Forbidden 即整批拒绝
    for rule in rules {
        if is_rule_forbidden(rule) {
            return Err(DebloatError::ForbiddenTarget(format!(
                "规则 {} 触及系统红线",
                rule.id
            )));
        }
    }

    // 2. 预检状态：区分需执行项与幂等跳过/不适用项
    let mut to_apply: Vec<&DebloatRule> = Vec::new();
    let mut outcomes: Vec<RuleExecutionOutcome> = Vec::new();
    let mut skipped_count = 0usize;

    for rule in rules {
        let status = detect_rule_status(rule, backend);
        match status.state {
            RuleApplyState::Applied => {
                skipped_count += 1;
                outcomes.push(RuleExecutionOutcome {
                    rule_id: rule.id.clone(),
                    success: true,
                    skipped: true,
                    message: "规则已生效，幂等跳过".into(),
                });
            }
            RuleApplyState::NotApplicable => {
                skipped_count += 1;
                outcomes.push(RuleExecutionOutcome {
                    rule_id: rule.id.clone(),
                    success: true,
                    skipped: true,
                    message: status
                        .detail
                        .unwrap_or_else(|| "当前系统不适用，已跳过".into()),
                });
            }
            RuleApplyState::NotApplied | RuleApplyState::Partial | RuleApplyState::Error => {
                to_apply.push(rule);
            }
        }
    }

    if to_apply.is_empty() {
        return Ok(ApplyReport {
            snapshot_id: None,
            snapshot_ids: Vec::new(),
            applied_count: 0,
            skipped_count,
            failed_count: 0,
            outcomes,
        });
    }

    // 3. Snapshot-Before-Write：修改前采集原值并原子落盘；失败则立即中止，不做任何系统写入
    let snap = capture_snapshot(&to_apply, label, backend)?;
    let snapshot_id = snap.id.clone();
    store.append_snapshot(snap)?;

    // 4. 逐条应用目标变更
    let mut applied_count = 0usize;
    let mut failed_count = 0usize;

    for rule in to_apply {
        let mut rule_err: Option<String> = None;
        for target in &rule.targets {
            if let Err(e) = apply_target(target, backend) {
                rule_err = Some(e.to_string());
                break;
            }
        }
        if let Some(err) = rule_err {
            failed_count += 1;
            outcomes.push(RuleExecutionOutcome {
                rule_id: rule.id.clone(),
                success: false,
                skipped: false,
                message: err,
            });
        } else {
            applied_count += 1;
            outcomes.push(RuleExecutionOutcome {
                rule_id: rule.id.clone(),
                success: true,
                skipped: false,
                message: "已成功应用".into(),
            });
        }
    }

    Ok(ApplyReport {
        snapshot_id: Some(snapshot_id.clone()),
        snapshot_ids: vec![snapshot_id],
        applied_count,
        skipped_count,
        failed_count,
        outcomes,
    })
}

/// 按批次快照 ID 一键回滚该批次内全部规则
pub fn rollback_snapshot(
    snapshot_id: &str,
    backend: &dyn SystemBackend,
    store: &SnapshotStore,
) -> Result<RollbackReport, DebloatError> {
    let snap = store
        .get_snapshot(snapshot_id)?
        .ok_or_else(|| DebloatError::SnapshotNotFound(snapshot_id.to_string()))?;

    let mut restored_count = 0usize;
    let mut failed_count = 0usize;
    let mut outcomes = Vec::with_capacity(snap.entries.len());

    // 逆序回滚，降低目标间潜在依赖冲突
    for entry in snap.entries.iter().rev() {
        let mut messages = Vec::new();
        let mut err_msg: Option<String> = None;

        for target_state in entry.targets.iter().rev() {
            match restore_target_state(target_state, backend) {
                Ok(msg) => messages.push(msg),
                Err(e) => {
                    err_msg = Some(e.to_string());
                    break;
                }
            }
        }

        if let Some(err) = err_msg {
            failed_count += 1;
            outcomes.push(RuleExecutionOutcome {
                rule_id: entry.rule_id.clone(),
                success: false,
                skipped: false,
                message: err,
            });
        } else {
            restored_count += 1;
            outcomes.push(RuleExecutionOutcome {
                rule_id: entry.rule_id.clone(),
                success: true,
                skipped: false,
                message: messages.join("；"),
            });
        }
    }

    if failed_count == 0 {
        store.mark_rolled_back(snapshot_id)?;
    }

    Ok(RollbackReport {
        snapshot_id: Some(snapshot_id.to_string()),
        restored_count,
        skipped_count: 0,
        failed_count,
        outcomes,
    })
}

/// 单条规则独立还原：查找该规则最近一次未回滚的快照条目并恢复原值
pub fn rollback_rule(
    rule_id: &str,
    backend: &dyn SystemBackend,
    store: &SnapshotStore,
) -> Result<RollbackReport, DebloatError> {
    let Some((snapshot_id, entry)) = store.find_latest_entry_for_rule(rule_id)? else {
        return Err(DebloatError::SnapshotNotFound(format!(
            "规则 {rule_id} 没有可回滚的历史快照"
        )));
    };

    let mut messages = Vec::new();
    let mut err_msg: Option<String> = None;

    for target_state in entry.targets.iter().rev() {
        match restore_target_state(target_state, backend) {
            Ok(msg) => messages.push(msg),
            Err(e) => {
                err_msg = Some(e.to_string());
                break;
            }
        }
    }

    let (restored_count, failed_count, outcome) = if let Some(err) = err_msg {
        (
            0,
            1,
            RuleExecutionOutcome {
                rule_id: rule_id.to_string(),
                success: false,
                skipped: false,
                message: err,
            },
        )
    } else {
        (
            1,
            0,
            RuleExecutionOutcome {
                rule_id: rule_id.to_string(),
                success: true,
                skipped: false,
                message: messages.join("；"),
            },
        )
    };

    Ok(RollbackReport {
        snapshot_id: Some(snapshot_id),
        restored_count,
        skipped_count: 0,
        failed_count,
        outcomes: vec![outcome],
    })
}

/// 应用单个目标（内置红线校验）
pub fn apply_target(target: &RuleTarget, backend: &dyn SystemBackend) -> Result<(), DebloatError> {
    if is_target_forbidden(target) {
        return Err(DebloatError::ForbiddenTarget(describe_target(target)));
    }
    match target {
        RuleTarget::Registry {
            hive,
            subkey,
            value_name,
            desired_value,
        } => backend.write_registry(*hive, subkey, value_name, desired_value),
        RuleTarget::Service {
            service_name,
            desired_start_type,
        } => backend.set_service_start_type(service_name, *desired_start_type),
        RuleTarget::ScheduledTask {
            task_path,
            desired_enabled,
        } => backend.set_task_enabled(task_path, *desired_enabled),
        RuleTarget::AppxPackage {
            package_family_name,
            package_name_pattern,
            ..
        } => backend.remove_appx_package(package_family_name, package_name_pattern),
    }
}

/// 检查单个目标是否已处于期望状态；返回 `Ok(None)` 表示目标在当前系统不存在（不适用）
fn check_target_applied(
    target: &RuleTarget,
    backend: &dyn SystemBackend,
) -> Result<Option<bool>, DebloatError> {
    match target {
        RuleTarget::Registry {
            hive,
            subkey,
            value_name,
            desired_value,
        } => {
            let read = backend.read_registry(*hive, subkey, value_name)?;
            Ok(Some(read.value.as_ref() == Some(desired_value)))
        }
        RuleTarget::Service {
            service_name,
            desired_start_type,
        } => {
            let current = backend.query_service(service_name)?;
            Ok(current.map(|st| st == *desired_start_type))
        }
        RuleTarget::ScheduledTask {
            task_path,
            desired_enabled,
        } => {
            let current = backend.query_task(task_path)?;
            Ok(current.map(|en| en == *desired_enabled))
        }
        RuleTarget::AppxPackage {
            package_name_pattern,
            ..
        } => {
            let installed = backend.query_appx_installed(package_name_pattern)?;
            // 期望是卸载（未安装即为已生效）
            Ok(Some(!installed))
        }
    }
}

fn describe_target(target: &RuleTarget) -> String {
    match target {
        RuleTarget::Registry {
            hive,
            subkey,
            value_name,
            ..
        } => format!("{}\\{}\\{}", hive.as_str(), subkey, value_name),
        RuleTarget::Service { service_name, .. } => format!("Service:{service_name}"),
        RuleTarget::ScheduledTask { task_path, .. } => format!("Task:{task_path}"),
        RuleTarget::AppxPackage {
            package_family_name,
            ..
        } => format!("Appx:{package_family_name}"),
    }
}
