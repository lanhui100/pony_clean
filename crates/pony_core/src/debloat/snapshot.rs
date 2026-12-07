//! 操作前快照（Snapshot-Before-Write）采集、原子持久化与还原逻辑。
//!
//! 默认存储路径：`%LOCALAPPDATA%\PonyClean\debloat_snapshots.json`
//! 写入策略：先写入同目录唯一临时文件并 `sync_all`，再原子 `rename` 覆盖目标文件。
//! 若快照读取损坏或写入失败，必须返回错误并立即中止后续系统变更。

use super::SystemBackend;
use super::catalog::is_target_forbidden;
use super::model::{
    DebloatError, DebloatRule, DebloatSnapshot, OriginalTargetState, RuleTarget, SnapshotEntry,
};
use super::registry;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

pub const SNAPSHOT_FILE_NAME: &str = "debloat_snapshots.json";

static SNAPSHOT_SEQ: AtomicU64 = AtomicU64::new(1);

/// 生成单调不重复的快照 ID（不依赖外部 uuid crate）
pub fn generate_snapshot_id() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let seq = SNAPSHOT_SEQ.fetch_add(1, Ordering::Relaxed);
    format!("snap-{nanos}-{seq}")
}

/// 快照持久化存储管理器
#[derive(Clone, Debug)]
pub struct SnapshotStore {
    path: PathBuf,
}

impl SnapshotStore {
    /// 使用默认数据目录 `%LOCALAPPDATA%\PonyClean\debloat_snapshots.json`
    pub fn default_store() -> Self {
        Self {
            path: crate::cleaner::config_dir().join(SNAPSHOT_FILE_NAME),
        }
    }

    /// 使用自定义快照文件路径（便于单元测试与独立事务）
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// 加载全部历史快照。
    ///
    /// - 文件不存在：返回空列表 `Ok(vec![])`。
    /// - 文件存在但损坏/不可读：返回 `Err(DebloatError::SnapshotIo(_))`，绝不静默吞错。
    pub fn load_all(&self) -> Result<Vec<DebloatSnapshot>, DebloatError> {
        if !self.path.exists() {
            return Ok(Vec::new());
        }
        if self.path.is_dir() {
            return Err(DebloatError::SnapshotIo(format!(
                "快照路径是目录而非文件: {}",
                self.path.display()
            )));
        }
        let raw = fs::read_to_string(&self.path).map_err(|e| {
            DebloatError::SnapshotIo(format!("读取快照文件 {} 失败: {e}", self.path.display()))
        })?;
        if raw.trim().is_empty() {
            return Err(DebloatError::SnapshotIo(format!(
                "快照文件 {} 内容为空（疑似损坏）",
                self.path.display()
            )));
        }
        serde_json::from_str::<Vec<DebloatSnapshot>>(&raw).map_err(|e| {
            DebloatError::SnapshotIo(format!("解析快照 JSON 失败（文件可能已损坏）: {e}"))
        })
    }

    /// 原子保存全部快照：临时文件写入 + `sync_all` + `rename`。
    pub fn save_all(&self, snapshots: &[DebloatSnapshot]) -> Result<(), DebloatError> {
        if self.path.is_dir() {
            return Err(DebloatError::SnapshotIo(format!(
                "快照路径是目录，无法写入: {}",
                self.path.display()
            )));
        }
        let parent = self.path.parent().ok_or_else(|| {
            DebloatError::SnapshotIo(format!("快照路径缺少父目录: {}", self.path.display()))
        })?;
        fs::create_dir_all(parent).map_err(|e| {
            DebloatError::SnapshotIo(format!("创建快照目录 {} 失败: {e}", parent.display()))
        })?;

        let json = serde_json::to_string_pretty(snapshots)
            .map_err(|e| DebloatError::SnapshotIo(format!("序列化快照失败: {e}")))?;

        let seq = SNAPSHOT_SEQ.fetch_add(1, Ordering::Relaxed);
        let pid = std::process::id();
        let file_name = self
            .path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or(SNAPSHOT_FILE_NAME);
        let tmp_path = parent.join(format!(".{file_name}.{pid}.{seq}.tmp"));

        let write_result = (|| -> std::io::Result<()> {
            let mut file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&tmp_path)?;
            file.write_all(json.as_bytes())?;
            file.sync_all()?;
            Ok(())
        })();

        if let Err(e) = write_result {
            let _ = fs::remove_file(&tmp_path);
            return Err(DebloatError::SnapshotIo(format!(
                "写入临时快照文件 {} 失败: {e}",
                tmp_path.display()
            )));
        }

        if let Err(e) = atomic_replace(&tmp_path, &self.path) {
            let _ = fs::remove_file(&tmp_path);
            return Err(DebloatError::SnapshotIo(format!(
                "原子替换快照文件 {} 失败: {e}",
                self.path.display()
            )));
        }

        Ok(())
    }

    /// 追加并持久化一条新快照（先校验现有快照文件完整，再原子写入）。
    pub fn append_snapshot(&self, snapshot: DebloatSnapshot) -> Result<(), DebloatError> {
        let mut all = self.load_all()?;
        all.push(snapshot);
        self.save_all(&all)
    }

    /// 按快照 ID 查询快照
    pub fn get_snapshot(&self, snapshot_id: &str) -> Result<Option<DebloatSnapshot>, DebloatError> {
        let all = self.load_all()?;
        Ok(all.into_iter().find(|s| s.id == snapshot_id))
    }

    /// 查找指定规则最近一次尚未回滚的快照条目（返回 `(snapshot_id, SnapshotEntry)`）。
    pub fn find_latest_entry_for_rule(
        &self,
        rule_id: &str,
    ) -> Result<Option<(String, SnapshotEntry)>, DebloatError> {
        let all = self.load_all()?;
        for snap in all.into_iter().rev() {
            if snap.rolled_back {
                continue;
            }
            if let Some(entry) = snap.entries.into_iter().find(|e| e.rule_id == rule_id) {
                return Ok(Some((snap.id, entry)));
            }
        }
        Ok(None)
    }

    /// 将指定批次快照标记为已回滚
    pub fn mark_rolled_back(&self, snapshot_id: &str) -> Result<(), DebloatError> {
        let mut all = self.load_all()?;
        let Some(snap) = all.iter_mut().find(|s| s.id == snapshot_id) else {
            return Err(DebloatError::SnapshotNotFound(snapshot_id.to_string()));
        };
        snap.rolled_back = true;
        snap.rolled_back_at = Some(crate::cleaner::timestamp_now());
        self.save_all(&all)
    }
}

fn atomic_replace(tmp_path: &Path, target_path: &Path) -> std::io::Result<()> {
    match fs::rename(tmp_path, target_path) {
        Ok(()) => Ok(()),
        #[cfg(windows)]
        Err(_) if target_path.exists() => {
            // Windows 上若目标已存在，rename 可能报 AlreadyExists；回退为先删后改名
            fs::remove_file(target_path)?;
            fs::rename(tmp_path, target_path)
        }
        Err(e) => Err(e),
    }
}

/// 采集一组待变更规则的修改前系统状态快照
pub fn capture_snapshot(
    rules: &[&DebloatRule],
    label: &str,
    backend: &dyn SystemBackend,
) -> Result<DebloatSnapshot, DebloatError> {
    let now = crate::cleaner::timestamp_now();
    let mut entries = Vec::with_capacity(rules.len());
    let mut rule_ids = Vec::with_capacity(rules.len());

    for rule in rules {
        let mut target_states = Vec::with_capacity(rule.targets.len());
        for target in &rule.targets {
            if is_target_forbidden(target) {
                return Err(DebloatError::ForbiddenTarget(format!("{target:?}")));
            }
            let original = capture_target_state(target, backend)?;
            target_states.push(original);
        }
        rule_ids.push(rule.id.clone());
        entries.push(SnapshotEntry {
            rule_id: rule.id.clone(),
            rule_name: rule.name.clone(),
            captured_at: now.clone(),
            targets: target_states,
        });
    }

    Ok(DebloatSnapshot {
        id: generate_snapshot_id(),
        created_at: now,
        label: label.to_string(),
        rule_ids,
        entries,
        rolled_back: false,
        rolled_back_at: None,
    })
}

fn capture_target_state(
    target: &RuleTarget,
    backend: &dyn SystemBackend,
) -> Result<OriginalTargetState, DebloatError> {
    match target {
        RuleTarget::Registry {
            hive,
            subkey,
            value_name,
            ..
        } => {
            let read = backend.read_registry(*hive, subkey, value_name)?;
            Ok(registry::build_original_state(
                *hive, subkey, value_name, read,
            ))
        }
        RuleTarget::Service { service_name, .. } => {
            let start_type = backend.query_service(service_name)?;
            Ok(OriginalTargetState::Service {
                service_name: service_name.clone(),
                existed: start_type.is_some(),
                previous_start_type: start_type,
            })
        }
        RuleTarget::ScheduledTask { task_path, .. } => {
            let enabled = backend.query_task(task_path)?;
            Ok(OriginalTargetState::ScheduledTask {
                task_path: task_path.clone(),
                existed: enabled.is_some(),
                previous_enabled: enabled,
            })
        }
        RuleTarget::AppxPackage {
            package_family_name,
            package_name_pattern,
            store_id,
            reinstall_hint,
        } => {
            let installed = backend.query_appx_installed(package_name_pattern)?;
            Ok(OriginalTargetState::AppxPackage {
                package_family_name: package_family_name.clone(),
                package_name_pattern: package_name_pattern.clone(),
                was_installed: installed,
                store_id: store_id.clone(),
                reinstall_hint: reinstall_hint.clone(),
            })
        }
    }
}

/// 将单个目标还原到快照记录的原始状态；返回人类可读的还原说明。
pub fn restore_target_state(
    original: &OriginalTargetState,
    backend: &dyn SystemBackend,
) -> Result<String, DebloatError> {
    match original {
        OriginalTargetState::Registry {
            hive,
            subkey,
            value_name,
            key_existed,
            value_existed,
            previous_value,
        } => {
            registry::ensure_registry_allowed(subkey)?;
            if *value_existed {
                let prev = previous_value.as_ref().ok_or_else(|| {
                    DebloatError::InvalidOperation(format!(
                        "快照损坏：注册表值 {}\\{}\\{} 标记存在但缺少原值数据",
                        hive.as_str(),
                        subkey,
                        value_name
                    ))
                })?;
                backend.write_registry(*hive, subkey, value_name, prev)?;
                Ok(format!(
                    "已恢复注册表值 {}\\{}\\{}",
                    hive.as_str(),
                    subkey,
                    value_name
                ))
            } else {
                // 原先不存在该值：删除值；若原键也不存在，在键为空时连同子键一并删除
                let delete_empty_key = !*key_existed;
                backend.delete_registry_value(*hive, subkey, value_name, delete_empty_key)?;
                Ok(format!(
                    "已删除新增的注册表值 {}\\{}\\{}{}",
                    hive.as_str(),
                    subkey,
                    value_name,
                    if delete_empty_key {
                        "（并清理空子键）"
                    } else {
                        ""
                    }
                ))
            }
        }
        OriginalTargetState::Service {
            service_name,
            existed,
            previous_start_type,
        } => {
            super::services::ensure_service_allowed(service_name)?;
            if !*existed {
                return Ok(format!("服务 {service_name} 原本不存在，无需恢复"));
            }
            let prev = previous_start_type.ok_or_else(|| {
                DebloatError::InvalidOperation(format!(
                    "快照损坏：服务 {service_name} 缺少原 StartType"
                ))
            })?;
            backend.set_service_start_type(service_name, prev)?;
            Ok(format!("已恢复服务 {service_name} 启动类型为 {prev:?}"))
        }
        OriginalTargetState::ScheduledTask {
            task_path,
            existed,
            previous_enabled,
        } => {
            super::tasks::ensure_task_allowed(task_path)?;
            if !*existed {
                return Ok(format!("计划任务 {task_path} 原本不存在，无需恢复"));
            }
            let prev = previous_enabled.ok_or_else(|| {
                DebloatError::InvalidOperation(format!(
                    "快照损坏：计划任务 {task_path} 缺少原启用状态"
                ))
            })?;
            backend.set_task_enabled(task_path, prev)?;
            Ok(format!("已恢复计划任务 {task_path} 状态为 enabled={prev}"))
        }
        OriginalTargetState::AppxPackage {
            package_family_name,
            was_installed,
            reinstall_hint,
            ..
        } => {
            if !*was_installed {
                return Ok(format!(
                    "预装应用 {package_family_name} 原本未安装，无需恢复"
                ));
            }
            Ok(format!(
                "预装应用 {package_family_name} 已卸载，{reinstall_hint}"
            ))
        }
    }
}
