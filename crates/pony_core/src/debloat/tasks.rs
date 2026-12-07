//! Windows Task Scheduler 计划任务状态查询、停用与恢复。
//!
//! - `#[cfg(windows)]` 使用系统原生 `schtasks.exe`（静默 `CREATE_NO_WINDOW`）进行查询与启停，
//!   不依赖任何外部 PowerShell `.ps1` 脚本。
//! - `#[cfg(not(windows))]` 提供安全 stub。

use super::catalog::is_task_forbidden;
use super::model::DebloatError;

/// 校验计划任务路径是否合法且未触及 Forbidden 红线
pub fn ensure_task_allowed(task_path: &str) -> Result<(), DebloatError> {
    if is_task_forbidden(task_path) {
        return Err(DebloatError::ForbiddenTarget(format!(
            "ScheduledTask: {task_path}"
        )));
    }
    if task_path.contains('\0') || task_path.contains('"') || task_path.contains('\n') {
        return Err(DebloatError::InvalidOperation(format!(
            "非法的计划任务路径: {task_path}"
        )));
    }
    Ok(())
}

#[cfg(windows)]
mod platform {
    use super::DebloatError;
    use std::os::windows::process::CommandExt;
    use std::process::Command;

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    pub fn query_enabled(task_path: &str) -> Result<Option<bool>, DebloatError> {
        let output = Command::new("schtasks.exe")
            .args(["/Query", "/TN", task_path, "/FO", "LIST"])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map_err(|e| DebloatError::Backend(format!("执行 schtasks.exe 查询失败: {e}")))?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            if stderr.contains("cannot find") || stderr.contains("找不到") {
                return Ok(None);
            }
            return Err(DebloatError::Backend(format!(
                "查询计划任务 {task_path} 失败: {}",
                stderr.trim()
            )));
        }

        let stdout = String::from_utf8_lossy(&output.stdout);
        for line in stdout.lines() {
            let trimmed = line.trim();
            if let Some((_, val)) = trimmed.split_once(':') {
                let v = val.trim().to_ascii_lowercase();
                if v == "disabled" || v == "已禁用" {
                    return Ok(Some(false));
                }
                if v == "ready"
                    || v == "running"
                    || v == "就绪"
                    || v == "正在运行"
                    || v == "enabled"
                    || v == "已启用"
                {
                    return Ok(Some(true));
                }
            }
        }
        Ok(Some(true))
    }

    pub fn set_enabled(task_path: &str, enabled: bool) -> Result<(), DebloatError> {
        let flag = if enabled { "/ENABLE" } else { "/DISABLE" };
        let output = Command::new("schtasks.exe")
            .args(["/Change", "/TN", task_path, flag])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map_err(|e| DebloatError::Backend(format!("执行 schtasks.exe 修改失败: {e}")))?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(DebloatError::Backend(format!(
                "修改计划任务 {task_path} 失败: {}",
                stderr.trim()
            )));
        }
        Ok(())
    }
}

#[cfg(not(windows))]
mod platform {
    use super::DebloatError;

    pub fn query_enabled(_task_path: &str) -> Result<Option<bool>, DebloatError> {
        Err(DebloatError::UnsupportedPlatform(
            "非 Windows 平台不支持查询计划任务".into(),
        ))
    }

    pub fn set_enabled(_task_path: &str, _enabled: bool) -> Result<(), DebloatError> {
        Err(DebloatError::UnsupportedPlatform(
            "非 Windows 平台不支持修改计划任务".into(),
        ))
    }
}

/// 查询真实系统计划任务是否处于启用状态（不存在返回 `Ok(None)`）
pub fn query_system_task(task_path: &str) -> Result<Option<bool>, DebloatError> {
    platform::query_enabled(task_path)
}

/// 启用或停用真实系统计划任务（内置 Forbidden 红线校验）
pub fn set_system_task_enabled(task_path: &str, enabled: bool) -> Result<(), DebloatError> {
    ensure_task_allowed(task_path)?;
    platform::set_enabled(task_path, enabled)
}
