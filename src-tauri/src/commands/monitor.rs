use pony_core::monitor::{self, Snapshot};
use std::sync::{Arc, RwLock, mpsc};
use std::thread;
use tauri::State;

/// 提取进程 exe 的图标，返回 PNG base64 data URL。
/// 非 Windows 平台或提取失败返回 `None`。
#[tauri::command]
pub fn get_process_icon(exe_path: String) -> Option<String> {
    #[cfg(windows)]
    {
        pony_core::icon::extract_exe_icon_png(&exe_path)
    }
    #[cfg(not(windows))]
    {
        let _ = exe_path;
        None
    }
}

pub struct MonitorState {
    pub snapshot: Arc<RwLock<Option<Snapshot>>>,
    pub cmd_tx: Option<mpsc::Sender<monitor::MonitorCommand>>,
    pub thread: Option<thread::JoinHandle<()>>,
}

impl Drop for MonitorState {
    fn drop(&mut self) {
        if let Some(ref tx) = self.cmd_tx {
            let _ = tx.send(monitor::MonitorCommand::Shutdown);
        }
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }
}

#[tauri::command]
pub fn get_processes(state: State<'_, MonitorState>) -> Result<Snapshot, String> {
    let guard = state
        .snapshot
        .read()
        .map_err(|e| format!("Monitor lock poisoned: {e}"))?;
    guard.clone().ok_or_else(|| "No data yet".into())
}

#[tauri::command]
pub async fn kill_process(
    pid: u32,
    name: String,
    state: State<'_, MonitorState>,
) -> Result<(), String> {
    let cmd_tx = state.cmd_tx.as_ref().ok_or("Monitor not initialized")?;
    let (resp_tx, resp_rx) = tokio::sync::oneshot::channel();
    cmd_tx
        .send(monitor::MonitorCommand::Kill {
            pid,
            name,
            resp: resp_tx,
        })
        .map_err(|_| "Monitor channel disconnected".to_string())?;
    resp_rx
        .await
        .map_err(|_| "Kill response dropped".to_string())?
}

/// 整理所有非关键进程的工作集，释放物理内存
#[tauri::command]
pub async fn trim_memory(
    state: State<'_, MonitorState>,
) -> Result<pony_core::memory::TrimResult, String> {
    let cmd_tx = state.cmd_tx.as_ref().ok_or("Monitor not initialized")?;
    let (resp_tx, resp_rx) = tokio::sync::oneshot::channel();
    cmd_tx
        .send(monitor::MonitorCommand::Trim { resp: resp_tx })
        .map_err(|_| "Monitor channel disconnected".to_string())?;
    resp_rx
        .await
        .map_err(|_| "Trim response dropped".to_string())?
}

/// 定向整理单个进程的工作集
#[tauri::command]
pub async fn trim_process(
    pid: u32,
    state: State<'_, MonitorState>,
) -> Result<pony_core::memory::TrimResult, String> {
    let cmd_tx = state.cmd_tx.as_ref().ok_or("Monitor not initialized")?;
    let (resp_tx, resp_rx) = tokio::sync::oneshot::channel();
    cmd_tx
        .send(monitor::MonitorCommand::TrimProcess { pid, resp: resp_tx })
        .map_err(|_| "Monitor channel disconnected".to_string())?;
    resp_rx
        .await
        .map_err(|_| "TrimProcess response dropped".to_string())?
}

/// 定向整理同名应用组（如全部 chrome.exe / Code.exe 子进程）的工作集
#[tauri::command]
pub async fn trim_processes_by_name(
    name: String,
    state: State<'_, MonitorState>,
) -> Result<pony_core::memory::TrimResult, String> {
    let cmd_tx = state.cmd_tx.as_ref().ok_or("Monitor not initialized")?;
    let (resp_tx, resp_rx) = tokio::sync::oneshot::channel();
    cmd_tx
        .send(monitor::MonitorCommand::TrimByName {
            name,
            resp: resp_tx,
        })
        .map_err(|_| "Monitor channel disconnected".to_string())?;
    resp_rx
        .await
        .map_err(|_| "TrimByName response dropped".to_string())?
}

/// 为指定进程开启/关闭 Windows 能效模式（EcoQoS）
#[tauri::command]
pub async fn set_process_efficiency_mode(
    pid: u32,
    name: String,
    enabled: bool,
    state: State<'_, MonitorState>,
) -> Result<pony_core::process_ctrl::EcoQosResult, String> {
    let cmd_tx = state.cmd_tx.as_ref().ok_or("Monitor not initialized")?;
    let (resp_tx, resp_rx) = tokio::sync::oneshot::channel();
    cmd_tx
        .send(monitor::MonitorCommand::SetEfficiencyMode {
            pid,
            name,
            enabled,
            resp: resp_tx,
        })
        .map_err(|_| "Monitor channel disconnected".to_string())?;
    resp_rx
        .await
        .map_err(|_| "SetEfficiencyMode response dropped".to_string())?
}

/// 调整指定进程的 CPU 调度优先级
#[tauri::command]
pub async fn set_process_priority(
    pid: u32,
    name: String,
    priority: pony_core::process_ctrl::ProcessPriority,
    state: State<'_, MonitorState>,
) -> Result<String, String> {
    let cmd_tx = state.cmd_tx.as_ref().ok_or("Monitor not initialized")?;
    let (resp_tx, resp_rx) = tokio::sync::oneshot::channel();
    cmd_tx
        .send(monitor::MonitorCommand::SetProcessPriority {
            pid,
            name,
            priority,
            resp: resp_tx,
        })
        .map_err(|_| "Monitor channel disconnected".to_string())?;
    resp_rx
        .await
        .map_err(|_| "SetProcessPriority response dropped".to_string())?
}

/// 查询当前活动的 Windows 电源计划
#[tauri::command]
pub fn get_power_plan() -> pony_core::process_ctrl::PowerPlanInfo {
    pony_core::process_ctrl::get_active_power_plan()
}

/// 切换 Windows 电源计划
#[tauri::command]
pub fn set_power_plan(
    kind: pony_core::process_ctrl::PowerPlanKind,
) -> Result<pony_core::process_ctrl::PowerPlanInfo, String> {
    pony_core::process_ctrl::set_power_plan(kind)
}

/// 通知后台监控线程当前面板是否处于展开活跃态（收起时自动降频至 5s 并闲置自裁剪工作集）
#[tauri::command]
pub fn set_monitor_active(active: bool, state: State<'_, MonitorState>) -> Result<(), String> {
    if let Some(ref tx) = state.cmd_tx {
        let _ = tx.send(monitor::MonitorCommand::SetPollingMode { active });
    }
    Ok(())
}

/// 忽略当前哨兵提醒；若指定 `ignore_app`，同时将其持久化加入管家免打扰应用列表
#[tauri::command]
pub fn dismiss_sentinel_alert(
    id: String,
    ignore_app: Option<String>,
    state: State<'_, MonitorState>,
) -> Result<(), String> {
    if let Some(ref app) = ignore_app {
        let trimmed = app.trim();
        if !trimmed.is_empty() {
            let mut cfg = pony_core::cleaner::load_config();
            if !cfg.agent_policy.is_app_ignored(trimmed) {
                cfg.agent_policy.ignored_apps.push(trimmed.to_string());
                let _ = pony_core::cleaner::save_config(&cfg);
            }
        }
    }
    if let Some(ref tx) = state.cmd_tx {
        let _ = tx.send(monitor::MonitorCommand::DismissSentinelAlert { id, ignore_app });
    }
    Ok(())
}

/// 一键撤销哨兵自动执行的 L1 护航动作（如恢复进程正常调度或恢复平衡电源计划）
#[tauri::command]
pub async fn revert_sentinel_action(
    alert: pony_core::sentinel::SentinelAlert,
    state: State<'_, MonitorState>,
) -> Result<String, String> {
    match alert.action {
        pony_core::sentinel::SentinelAction::EnableEcoMode { pid, name } => {
            let cmd_tx = state.cmd_tx.as_ref().ok_or("Monitor not initialized")?;
            let (resp_tx, resp_rx) = tokio::sync::oneshot::channel();
            cmd_tx
                .send(monitor::MonitorCommand::SetEfficiencyMode {
                    pid,
                    name: name.clone(),
                    enabled: false,
                    resp: resp_tx,
                })
                .map_err(|_| "Monitor channel disconnected".to_string())?;
            let res = resp_rx
                .await
                .map_err(|_| "SetEfficiencyMode response dropped".to_string())??;
            Ok(res.message)
        }
        pony_core::sentinel::SentinelAction::SwitchPowerPlan { .. } => {
            let info = pony_core::process_ctrl::set_power_plan(
                pony_core::process_ctrl::PowerPlanKind::Balanced,
            )?;
            Ok(format!("已恢复为「{}」电源计划", info.label))
        }
        _ => Ok("该护航记录无需撤销".into()),
    }
}
