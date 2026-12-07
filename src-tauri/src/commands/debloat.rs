//! Win11 声明式瘦身、快照回滚与配置漂移检测 Tauri IPC 命令层。
//!
//! 职责：
//! - 封装 `pony_core::debloat` 引擎为异步 Tauri 命令（避免阻塞前端 UI 线程）；
//! - 按权限作用域拆分 `UserScope`（当前进程直接执行）与 `AdminScope`（按需单次 UAC 提权事务）；
//! - 提供 `--elevated-tx <path>` 提权子进程入口 `run_elevated_tx_entry`，供 `main.rs` 早期分发调用。

use pony_core::debloat::{
    RealBackend, apply_rules,
    catalog::{builtin_rules, find_rule},
    detect_rule_status,
    drift::check_drift,
    model::{
        ApplyReport, DebloatCategory, DebloatRisk, DebloatSnapshot, DriftItem, OriginalTargetState,
        PrivilegeScope, RegistryHive, RollbackReport, RuleApplyState,
    },
    rollback_rule, rollback_snapshot,
    snapshot::SnapshotStore,
    split_rules_by_scope,
};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use tauri::{AppHandle, Emitter};

/// 前端展示用的声明式规则与当前系统检测状态聚合视图
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DebloatRuleItem {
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
    pub applied: bool,
    pub state: RuleApplyState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

/// 单次 UAC 提权事务的具体动作
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ElevatedTxAction {
    Apply {
        rule_ids: Vec<String>,
        label: String,
    },
    RollbackSnapshot {
        snapshot_id: String,
    },
    RollbackRule {
        rule_id: String,
    },
}

/// 写入临时文件的提权事务描述符（`--elevated-tx <path>` 读取）
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ElevatedTxFile {
    pub action: ElevatedTxAction,
    pub snapshot_path: String,
    pub result_path: String,
}

/// 提权子进程写回的事务执行结果
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum ElevatedTxResult {
    ApplyOk { report: ApplyReport },
    RollbackOk { report: RollbackReport },
    Error { message: String },
}

/// 枚举全部内置声明式瘦身规则及其在当前系统上的实时生效状态。
#[tauri::command]
pub async fn list_debloat_rules() -> Result<Vec<DebloatRuleItem>, String> {
    tokio::task::spawn_blocking(|| {
        let backend = RealBackend;
        builtin_rules()
            .into_iter()
            .map(|rule| {
                let status = detect_rule_status(&rule, &backend);
                DebloatRuleItem {
                    id: rule.id,
                    name: rule.name,
                    description: rule.description,
                    impact_note: rule.impact_note,
                    category: rule.category,
                    risk: rule.risk,
                    scope: rule.scope,
                    requires_admin: rule.requires_admin,
                    min_os_build: rule.min_os_build,
                    max_os_build: rule.max_os_build,
                    applied: status.applied,
                    state: status.state,
                    detail: status.detail,
                }
            })
            .collect()
    })
    .await
    .map_err(|e| format!("枚举瘦身规则任务异常: {e}"))
}

/// 批量应用指定的瘦身规则 ID。
///
/// 策略：
/// - `UserScope` 规则在当前进程直接执行（无需 UAC）；
/// - `AdminScope` 规则在当前已是管理员时直接执行，否则通过单次 UAC 提权事务（`--elevated-tx`）执行；
/// - 两段报告合并返回给前端。
#[tauri::command]
pub async fn apply_debloat_rules(
    rule_ids: Vec<String>,
    label: Option<String>,
) -> Result<ApplyReport, String> {
    tokio::task::spawn_blocking(move || {
        if rule_ids.is_empty() {
            return Ok(ApplyReport {
                snapshot_id: None,
                snapshot_ids: Vec::new(),
                applied_count: 0,
                skipped_count: 0,
                failed_count: 0,
                outcomes: Vec::new(),
            });
        }

        let batch_label = label
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("瘦身优化")
            .to_string();

        let (user_scope, admin_scope) =
            split_rules_by_scope(&rule_ids).map_err(|e| e.to_string())?;

        let backend = RealBackend;
        let store = SnapshotStore::default_store();

        let mut merged = ApplyReport {
            snapshot_id: None,
            snapshot_ids: Vec::new(),
            applied_count: 0,
            skipped_count: 0,
            failed_count: 0,
            outcomes: Vec::new(),
        };

        if !user_scope.is_empty() {
            let user_report = apply_rules(&user_scope, &batch_label, &backend, &store)
                .map_err(|e| e.to_string())?;
            merge_apply_report(&mut merged, user_report);
        }

        if !admin_scope.is_empty() {
            let admin_report = if is_process_elevated() {
                apply_rules(&admin_scope, &batch_label, &backend, &store)
                    .map_err(|e| e.to_string())?
            } else {
                match dispatch_elevated_tx(
                    ElevatedTxAction::Apply {
                        rule_ids: admin_scope,
                        label: batch_label,
                    },
                    &store,
                )? {
                    ElevatedTxResult::ApplyOk { report } => report,
                    ElevatedTxResult::Error { message } => return Err(message),
                    ElevatedTxResult::RollbackOk { .. } => {
                        return Err("提权子进程返回了不匹配的事务结果类型".to_string());
                    }
                }
            };
            merge_apply_report(&mut merged, admin_report);
        }

        Ok(merged)
    })
    .await
    .map_err(|e| format!("应用瘦身规则任务异常: {e}"))?
}

/// 按批次快照 ID 一键回滚该批次内全部规则（含按需单次 UAC 提权）。
#[tauri::command]
pub async fn rollback_debloat_snapshot(snapshot_id: String) -> Result<RollbackReport, String> {
    tokio::task::spawn_blocking(move || {
        let store = SnapshotStore::default_store();
        let snap = store
            .get_snapshot(&snapshot_id)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("未找到对应的瘦身快照: {snapshot_id}"))?;

        let needs_admin = snapshot_requires_admin(&snap);
        if needs_admin && !is_process_elevated() {
            match dispatch_elevated_tx(ElevatedTxAction::RollbackSnapshot { snapshot_id }, &store)?
            {
                ElevatedTxResult::RollbackOk { report } => Ok(report),
                ElevatedTxResult::Error { message } => Err(message),
                ElevatedTxResult::ApplyOk { .. } => {
                    Err("提权子进程返回了不匹配的事务结果类型".to_string())
                }
            }
        } else {
            rollback_snapshot(&snapshot_id, &RealBackend, &store).map_err(|e| e.to_string())
        }
    })
    .await
    .map_err(|e| format!("回滚瘦身快照任务异常: {e}"))?
}

/// 单条规则独立还原：查找最近一次未回滚快照条目并恢复原值（含按需单次 UAC 提权）。
#[tauri::command]
pub async fn rollback_debloat_rule(rule_id: String) -> Result<RollbackReport, String> {
    tokio::task::spawn_blocking(move || {
        let store = SnapshotStore::default_store();
        let needs_admin = find_rule(&rule_id)
            .map(|r| r.requires_admin)
            .unwrap_or(false);

        if needs_admin && !is_process_elevated() {
            match dispatch_elevated_tx(ElevatedTxAction::RollbackRule { rule_id }, &store)? {
                ElevatedTxResult::RollbackOk { report } => Ok(report),
                ElevatedTxResult::Error { message } => Err(message),
                ElevatedTxResult::ApplyOk { .. } => {
                    Err("提权子进程返回了不匹配的事务结果类型".to_string())
                }
            }
        } else {
            rollback_rule(&rule_id, &RealBackend, &store).map_err(|e| e.to_string())
        }
    })
    .await
    .map_err(|e| format!("单条规则还原任务异常: {e}"))?
}

/// 枚举全部历史瘦身快照（按创建时间倒序，最新在前）。
#[tauri::command]
pub async fn list_debloat_snapshots() -> Result<Vec<DebloatSnapshot>, String> {
    tokio::task::spawn_blocking(|| {
        let store = SnapshotStore::default_store();
        let mut snapshots = store.load_all().map_err(|e| e.to_string())?;
        snapshots.reverse();
        Ok(snapshots)
    })
    .await
    .map_err(|e| format!("读取瘦身快照任务异常: {e}"))?
}

/// 检测期望生效规则的配置漂移；若发现漂移项，同时向前端推送 `debloat-drift-detected` 事件。
#[tauri::command]
pub async fn check_debloat_drift(
    app: AppHandle,
    desired_rule_ids: Vec<String>,
) -> Result<Vec<DriftItem>, String> {
    let drifted = tokio::task::spawn_blocking(move || check_drift(&desired_rule_ids, &RealBackend))
        .await
        .map_err(|e| format!("漂移检测任务异常: {e}"))?;

    if !drifted.is_empty() {
        let _ = app.emit("debloat-drift-detected", &drifted);
    }

    Ok(drifted)
}

/* ═══════════ 按需单次 UAC 提权事务桥接（`--elevated-tx <path>`） ═══════════ */

/// 命令行提权子进程入口：`pony_clean.exe --elevated-tx <tx_path>`。
///
/// 供 `src-tauri/src/main.rs` 在启动早期参数分发时调用：
/// - 校验所有待执行规则均属于编译期白名单且不触碰 `Forbidden` 红线；
/// - 执行事务并将结果原子写回 `result_path`；
/// - 返回进程退出码（`0` = 成功，非 `0` = 失败）。
/// - 非 Windows 平台优雅返回明确提示并退出码为 `1`。
pub fn run_elevated_tx_entry(tx_path: &str) -> i32 {
    #[cfg(not(target_os = "windows"))]
    {
        let msg =
            "当前平台（非 Windows）不支持 --elevated-tx 管理员提权事务，请在 Windows 环境下运行"
                .to_string();
        eprintln!("[PonyClean] {msg}");
        if let Ok(raw) = std::fs::read_to_string(tx_path)
            && let Ok(tx) = serde_json::from_str::<ElevatedTxFile>(&raw)
        {
            let _ = write_tx_result(
                &PathBuf::from(&tx.result_path),
                &ElevatedTxResult::Error { message: msg },
            );
        }
        1
    }

    #[cfg(target_os = "windows")]
    {
        let raw = match std::fs::read_to_string(tx_path) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("[PonyClean] 读取提权事务文件失败: {e}");
                return 1;
            }
        };

        let tx: ElevatedTxFile = match serde_json::from_str(&raw) {
            Ok(v) => v,
            Err(e) => {
                eprintln!("[PonyClean] 解析提权事务文件失败: {e}");
                return 1;
            }
        };

        let result_path = PathBuf::from(&tx.result_path);
        let store = SnapshotStore::new(PathBuf::from(&tx.snapshot_path));
        let backend = RealBackend;

        let outcome = execute_elevated_action(tx.action, &backend, &store);
        let exit_code = match &outcome {
            ElevatedTxResult::ApplyOk { .. } | ElevatedTxResult::RollbackOk { .. } => 0,
            ElevatedTxResult::Error { .. } => 1,
        };

        if let Err(e) = write_tx_result(&result_path, &outcome) {
            eprintln!("[PonyClean] 写入提权事务结果失败: {e}");
            return 1;
        }

        exit_code
    }
}

#[cfg(target_os = "windows")]
use pony_core::debloat::catalog::is_rule_forbidden;

#[cfg(target_os = "windows")]
fn execute_elevated_action(
    action: ElevatedTxAction,
    backend: &RealBackend,
    store: &SnapshotStore,
) -> ElevatedTxResult {
    match action {
        ElevatedTxAction::Apply { rule_ids, label } => {
            // 二次白名单与红线硬校验：确保提权子进程只执行编译期声明的合法规则
            for id in &rule_ids {
                match find_rule(id) {
                    Some(rule) if !is_rule_forbidden(&rule) => {}
                    Some(rule) => {
                        return ElevatedTxResult::Error {
                            message: format!("拒绝执行触及系统红线的规则: {}", rule.id),
                        };
                    }
                    None => {
                        return ElevatedTxResult::Error {
                            message: format!("拒绝执行未知或不在白名单内的规则: {id}"),
                        };
                    }
                }
            }
            match apply_rules(&rule_ids, &label, backend, store) {
                Ok(report) => ElevatedTxResult::ApplyOk { report },
                Err(e) => ElevatedTxResult::Error {
                    message: e.to_string(),
                },
            }
        }
        ElevatedTxAction::RollbackSnapshot { snapshot_id } => {
            match rollback_snapshot(&snapshot_id, backend, store) {
                Ok(report) => ElevatedTxResult::RollbackOk { report },
                Err(e) => ElevatedTxResult::Error {
                    message: e.to_string(),
                },
            }
        }
        ElevatedTxAction::RollbackRule { rule_id } => {
            match rollback_rule(&rule_id, backend, store) {
                Ok(report) => ElevatedTxResult::RollbackOk { report },
                Err(e) => ElevatedTxResult::Error {
                    message: e.to_string(),
                },
            }
        }
    }
}

fn write_tx_result(result_path: &PathBuf, result: &ElevatedTxResult) -> Result<(), String> {
    let json =
        serde_json::to_string_pretty(result).map_err(|e| format!("序列化提权事务结果失败: {e}"))?;
    let tmp_path = result_path.with_extension("json.tmp");
    std::fs::write(&tmp_path, json).map_err(|e| format!("写入临时结果文件失败: {e}"))?;
    std::fs::rename(&tmp_path, result_path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp_path);
        format!("原子提交结果文件失败: {e}")
    })
}

fn merge_apply_report(target: &mut ApplyReport, part: ApplyReport) {
    for sid in part.snapshot_ids {
        if !target.snapshot_ids.contains(&sid) {
            target.snapshot_ids.push(sid);
        }
    }
    if let Some(sid) = part.snapshot_id {
        if !target.snapshot_ids.contains(&sid) {
            target.snapshot_ids.push(sid.clone());
        }
        target.snapshot_id = Some(sid);
    }
    target.applied_count += part.applied_count;
    target.skipped_count += part.skipped_count;
    target.failed_count += part.failed_count;
    target.outcomes.extend(part.outcomes);
}

fn snapshot_requires_admin(snap: &DebloatSnapshot) -> bool {
    if snap
        .rule_ids
        .iter()
        .any(|id| find_rule(id).map(|r| r.requires_admin).unwrap_or(false))
    {
        return true;
    }
    snap.entries.iter().any(|entry| {
        entry.targets.iter().any(|t| match t {
            OriginalTargetState::Registry { hive, .. } => *hive == RegistryHive::Hklm,
            OriginalTargetState::Service { .. } | OriginalTargetState::ScheduledTask { .. } => true,
            OriginalTargetState::AppxPackage { .. } => false,
        })
    })
}

#[cfg(target_os = "windows")]
#[link(name = "shell32")]
unsafe extern "system" {
    fn ShellExecuteW(
        hwnd: isize,
        lp_operation: *const u16,
        lp_file: *const u16,
        lp_parameters: *const u16,
        lp_directory: *const u16,
        n_show_cmd: i32,
    ) -> isize;
    fn IsUserAnAdmin() -> i32;
}

fn is_process_elevated() -> bool {
    #[cfg(target_os = "windows")]
    {
        unsafe { IsUserAnAdmin() != 0 }
    }
    #[cfg(not(target_os = "windows"))]
    {
        false
    }
}

/// 将需要管理员权限的瘦身/回滚事务通过单次 UAC 提权子进程执行并等待结果。
#[cfg(target_os = "windows")]
fn dispatch_elevated_tx(
    action: ElevatedTxAction,
    store: &SnapshotStore,
) -> Result<ElevatedTxResult, String> {
    const ELEVATED_TX_FLAG: &str = "--elevated-tx";
    const ELEVATED_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(60);
    const SW_HIDE: i32 = 0;

    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let token = format!("{}_{}", std::process::id(), nanos);

    let tx_dir = std::env::temp_dir().join("PonyCleanElevatedTx");
    std::fs::create_dir_all(&tx_dir).map_err(|e| format!("创建提权事务目录失败: {e}"))?;

    let tx_file = tx_dir.join(format!("tx_{token}.json"));
    let result_file = tx_dir.join(format!("tx_{token}_result.json"));

    let tx = ElevatedTxFile {
        action,
        snapshot_path: store.path().to_string_lossy().into_owned(),
        result_path: result_file.to_string_lossy().into_owned(),
    };
    let tx_json =
        serde_json::to_string_pretty(&tx).map_err(|e| format!("序列化提权事务失败: {e}"))?;
    std::fs::write(&tx_file, tx_json).map_err(|e| format!("写入提权事务文件失败: {e}"))?;

    let exe = std::env::current_exe().map_err(|e| {
        let _ = std::fs::remove_file(&tx_file);
        format!("获取主程序路径失败: {e}")
    })?;
    let tx_file_str = tx_file.to_string_lossy().into_owned();
    let params = format!("{ELEVATED_TX_FLAG} \"{tx_file_str}\"");

    let verb_wide: Vec<u16> = "runas".encode_utf16().chain(std::iter::once(0)).collect();
    let exe_wide: Vec<u16> = exe
        .to_string_lossy()
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let params_wide: Vec<u16> = params.encode_utf16().chain(std::iter::once(0)).collect();

    let code = unsafe {
        ShellExecuteW(
            0,
            verb_wide.as_ptr(),
            exe_wide.as_ptr(),
            params_wide.as_ptr(),
            std::ptr::null(),
            SW_HIDE,
        )
    };

    if code <= 32 {
        let _ = std::fs::remove_file(&tx_file);
        if code == 1223 || std::io::Error::last_os_error().raw_os_error() == Some(1223) {
            return Err("未获得管理员授权，操作已取消".to_string());
        }
        return Err(format!("启动管理员提权进程失败（错误码 {code}）"));
    }

    let deadline = std::time::Instant::now() + ELEVATED_TIMEOUT;
    loop {
        if result_file.exists() {
            break;
        }
        if std::time::Instant::now() >= deadline {
            let _ = std::fs::remove_file(&tx_file);
            return Err("等待管理员授权或执行超时，请重试".to_string());
        }
        std::thread::sleep(std::time::Duration::from_millis(200));
    }

    let parsed = std::fs::read_to_string(&result_file)
        .map_err(|e| format!("读取提权事务结果失败: {e}"))
        .and_then(|raw| {
            serde_json::from_str::<ElevatedTxResult>(&raw)
                .map_err(|e| format!("解析提权事务结果失败: {e}"))
        });

    let _ = std::fs::remove_file(&tx_file);
    let _ = std::fs::remove_file(&result_file);
    parsed
}

/// 非 Windows 平台：优雅返回明确提示，不崩溃、不静默失败。
#[cfg(not(target_os = "windows"))]
fn dispatch_elevated_tx(
    _action: ElevatedTxAction,
    _store: &SnapshotStore,
) -> Result<ElevatedTxResult, String> {
    Err("当前平台（非 Windows）不支持管理员提权瘦身事务，请在 Windows 11 环境下执行".to_string())
}
