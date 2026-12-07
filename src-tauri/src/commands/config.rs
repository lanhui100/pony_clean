use pony_core::cleaner::{self, PonyConfig};

/// 读取统一配置（唯一真源：%LOCALAPPDATA%\PonyClean\config.json）
#[tauri::command]
pub fn get_config() -> Result<PonyConfig, String> {
    Ok(cleaner::load_config())
}

/// 保存统一配置并同步 PonyClean 开机自启状态
#[tauri::command]
pub fn set_config(config: PonyConfig) -> Result<(), String> {
    cleaner::save_config(&config)?;
    pony_core::startup::set_app_autostart(config.autostart)
}
