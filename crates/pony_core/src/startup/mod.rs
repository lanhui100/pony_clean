//! 开机自启动项管理：枚举非 Windows 系统的第三方自启动应用，支持关闭/重新打开。
//!
//! 数据来源（Windows）：
//! - 注册表 `Run` 键：HKCU（用户级）、HKLM 与 Wow6432Node（机器级）
//! - 启动文件夹：用户级（%APPDATA%\...\Startup）、公共级（%ProgramData%\...\Startup）
//!
//! 禁用（关闭但保留、可再打开）机制：
//! - 注册表项：值移动到 `Run\PonyCleanDisabled` 子键（子键不会被系统执行）
//! - 启动文件夹项：文件重命名为 `.disabled.` 后缀（扩展名改变，不再执行）
//!
//! Windows 系统自带的启动项（路径位于系统目录 / Microsoft 目录，或名称含
//! microsoft / windows / onedrive 等）会被过滤，只返回第三方应用。
//! 其他工具遗留的 `xxx_disabled` Run 值会被识别为对应应用的"已关闭"形态。

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// 自启动项来源
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum StartupSource {
    /// 当前用户注册表 Run 键（HKCU），用户级可直接修改
    RegistryUser,
    /// 本机注册表 Run 键（HKLM / Wow6432Node），修改需要管理员权限
    RegistryMachine,
    /// 用户启动文件夹
    FolderUser,
    /// 公共启动文件夹，修改需要管理员权限
    FolderMachine,
}

/// 一个第三方开机自启动项
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct StartupItem {
    /// 显示名称（注册表值名 / 启动文件夹文件名去扩展名）
    pub name: String,
    /// 启动命令（注册表来源；快捷方式来源为空）
    pub command: String,
    /// 解析出的可执行文件路径（尽力解析，可能为空）
    pub exe_path: String,
    /// 来源
    pub source: StartupSource,
    /// 关闭该项是否需要管理员权限
    pub requires_admin: bool,
    /// 是否处于启用状态（false = 已关闭，可通过开关重新打开）
    pub enabled: bool,
    /// 应用微缩图标（ICO data URL，如 data:image/x-icon;base64,...）
    pub icon: Option<String>,
    /// 存储位置的实际名称（与 name 不同时才有值，如遗留的 `xxx_disabled` 值 / 完整文件名）。
    /// 序列化时省略 `None`；反序列化时缺失则视为 `None`（否则 list → invoke 回传会
    /// 因缺字段报 `invalid args`）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reg_name: Option<String>,
    /// 原始值是否为 REG_EXPAND_SZ（恢复时保留类型，避免环境变量不展开）。
    /// 序列化时省略 `false`；反序列化时缺失则视为 `false`。
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub expand_sz: bool,
}

/// 枚举当前全部第三方开机自启动项（含已关闭项，过滤 Windows 系统项）。
///
/// 任一来源读取失败时静默跳过（如 HKLM 无权限），不阻断整体结果。
pub fn list_startup_items() -> Vec<StartupItem> {
    #[cfg(target_os = "windows")]
    {
        platform::list()
    }
    #[cfg(not(target_os = "windows"))]
    {
        Vec::new()
    }
}

/// 关闭一个开机自启动项（禁用但保留，可随时重新打开）；失败时返回人类可读的原因。
///
/// 注册表项：值移动到 `Run\PonyCleanDisabled` 子键（该子键不会被系统执行）；
/// 启动文件夹项：文件重命名为 `.disabled.` 后缀（扩展名改变，不再执行）。
pub fn disable_startup_item(item: &StartupItem) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        platform::disable(item)
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = item;
        Err("当前平台不支持".to_string())
    }
}

/// 重新打开一个已关闭的开机自启动项；失败时返回人类可读的原因。
pub fn enable_startup_item(item: &StartupItem) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        platform::enable(item)
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = item;
        Err("当前平台不支持".to_string())
    }
}

/// 提权子进程动作
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartupAction {
    /// 关闭开机自启动
    Disable,
    /// 重新打开开机自启动
    Enable,
}

impl StartupAction {
    /// 命令行动作名（`--elevated-startup` 子进程参数）
    pub fn as_str(self) -> &'static str {
        match self {
            StartupAction::Disable => "disable",
            StartupAction::Enable => "enable",
        }
    }

    /// 从命令行动作名解析
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "disable" => Some(StartupAction::Disable),
            "enable" => Some(StartupAction::Enable),
            _ => None,
        }
    }
}

/// 以管理员权限执行关闭/打开一个系统级自启动项（自动提权子进程，触发 UAC 确认）。
///
/// 适用场景：HKLM 注册表 / 公共启动文件夹等需要管理员权限的项，在当前进程
/// 无管理员权限时直接操作会失败。本函数通过 `ShellExecuteW("runas")` 启动
/// 当前可执行文件的隐藏子进程（`--elevated-startup` 模式），由子进程
/// 以管理员身份执行并把结果写入临时文件，本进程轮询等待结果。
///
/// 用户取消 UAC 或超时（30s）时返回错误。
pub fn startup_item_elevated(action: StartupAction, item: &StartupItem) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        platform::elevated_run(action, item)
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (action, item);
        Err("当前平台不支持".to_string())
    }
}

/// 提权子进程入口：按动作解码请求并执行，把结果写入结果文件（`--elevated-startup` 模式）。
///
/// 返回进程退出码（0 = 成功，非 0 = 失败），供主进程等待时读取。
pub fn run_elevated_startup(action: &str, b64_request: &str, result_file: &str) -> i32 {
    #[cfg(target_os = "windows")]
    {
        platform::run_elevated_startup(action, b64_request, result_file)
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (action, b64_request, result_file);
        1
    }
}

/* ═══════════ 跨平台纯函数（可单测） ═══════════ */

/// 设置 PonyClean 自身开机自启（HKCU Run 键）
#[cfg(windows)]
pub fn set_app_autostart(enabled: bool) -> Result<(), String> {
    use winreg::RegKey;
    use winreg::enums::HKEY_CURRENT_USER;

    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let (key, _) = hkcu
        .create_subkey(r"Software\Microsoft\Windows\CurrentVersion\Run")
        .map_err(|e| format!("打开 Run 键失败: {e}"))?;

    if enabled {
        let exe = std::env::current_exe().map_err(|e| format!("获取程序路径失败: {e}"))?;
        let cmd = format!("\"{}\"", exe.to_string_lossy());
        key.set_value("PonyClean", &cmd)
            .map_err(|e| format!("写入自启失败: {e}"))?;
    } else {
        match key.delete_value("PonyClean") {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("删除自启失败: {e}")),
        }
    }
    Ok(())
}

/// 非 Windows 平台占位实现
#[cfg(not(windows))]
pub fn set_app_autostart(_enabled: bool) -> Result<(), String> {
    Ok(())
}

mod helpers;
#[cfg(target_os = "windows")]
mod platform;
#[cfg(test)]
mod tests;

#[allow(unused_imports)]
pub(in crate::startup) use self::helpers::*;
