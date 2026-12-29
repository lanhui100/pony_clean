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

/// 同步应用一键场景模式并热更新监控线程与 Windows 电源计划（供命令与托盘共用）
pub fn apply_scene_preset_sync(
    preset: pony_core::sentinel::ScenePreset,
    cmd_tx: Option<&std::sync::mpsc::Sender<MonitorCommand>>,
) -> Result<PonyConfig, String> {
    let mut cfg = cleaner::load_config();
    let target_plan = pony_core::sentinel::apply_scene_preset_to_config(preset, &mut cfg);
    cleaner::save_config(&cfg)?;
    if let Some(tx) = cmd_tx {
        let _ = tx.send(MonitorCommand::UpdateMemoryGuard {
            config: cfg.memory_guard.clone(),
        });
        let _ = tx.send(MonitorCommand::UpdateAutoEco {
            config: cfg.auto_eco.clone(),
        });
        let _ = tx.send(MonitorCommand::UpdateAgentPolicy {
            config: cfg.agent_policy.clone(),
        });
    }
    // 电源计划切换尽力而为（部分精简系统未启用高性能方案时不阻塞场景切换）
    let _ = pony_core::process_ctrl::set_power_plan(target_plan);
    Ok(cfg)
}

/// 一键切换场景模式（办公省电 / 高性能创作 / 游戏免打扰）
#[tauri::command]
pub fn apply_scene_preset(
    preset: pony_core::sentinel::ScenePreset,
    monitor_state: State<'_, MonitorState>,
) -> Result<PonyConfig, String> {
    apply_scene_preset_sync(preset, monitor_state.cmd_tx.as_ref())
}
