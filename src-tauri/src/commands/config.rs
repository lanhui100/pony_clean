use crate::commands::monitor::MonitorState;
use pony_core::cleaner::{self, PonyConfig};
use pony_core::monitor::MonitorCommand;
use tauri::State;

/// 读取统一配置（唯一真源：%LOCALAPPDATA%\PonyClean\config.json）
#[tauri::command]
pub fn get_config() -> Result<PonyConfig, String> {
    Ok(cleaner::load_config())
}

/// 保存统一配置，同步 PonyClean 开机自启状态，并热更新后台自动内存守护配置
#[tauri::command]
pub fn set_config(
    config: PonyConfig,
    monitor_state: State<'_, MonitorState>,
) -> Result<(), String> {
    cleaner::save_config(&config)?;
    if let Some(ref tx) = monitor_state.cmd_tx {
        let _ = tx.send(MonitorCommand::UpdateMemoryGuard {
            config: config.memory_guard.clone(),
        });
        let _ = tx.send(MonitorCommand::UpdateAutoEco {
            config: config.auto_eco.clone(),
        });
        let _ = tx.send(MonitorCommand::UpdateAutoPower {
            config: config.auto_power.clone(),
        });
        let _ = tx.send(MonitorCommand::UpdateAgentPolicy {
            config: config.agent_policy.clone(),
        });
    }
    pony_core::startup::set_app_autostart(config.autostart)
}
