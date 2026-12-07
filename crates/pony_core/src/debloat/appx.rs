//! 白名单预装 UWP（Appx）应用检测与当前用户级安全卸载。
//!
//! 仅允许操作不在 `FORBIDDEN_APPX_PREFIXES` 红线内的白名单包，
//! 卸载前在快照中记录 `PackageFamilyName` 与 Microsoft Store 重装指引。

use super::catalog::is_appx_forbidden;
use super::model::DebloatError;

/// 校验 Appx 包名/家族名是否合法且未触及 Forbidden 红线
pub fn ensure_appx_allowed(
    package_family_name: &str,
    package_name_pattern: &str,
) -> Result<(), DebloatError> {
    if is_appx_forbidden(package_family_name) || is_appx_forbidden(package_name_pattern) {
        return Err(DebloatError::ForbiddenTarget(format!(
            "AppxPackage: {package_family_name}"
        )));
    }
    let valid_chars = |s: &str| {
        !s.is_empty()
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
    };
    if !valid_chars(package_family_name) || !valid_chars(package_name_pattern) {
        return Err(DebloatError::InvalidOperation(format!(
            "非法的 Appx 包标识: {package_family_name} / {package_name_pattern}"
        )));
    }
    Ok(())
}

#[cfg(windows)]
mod platform {
    use super::DebloatError;
    use std::os::windows::process::CommandExt;
    use std::process::Command;
    use winreg::RegKey;
    use winreg::enums::{HKEY_CURRENT_USER, KEY_READ};

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const PACKAGES_SUBKEY: &str = r"Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\Repository\Packages";

    pub fn is_installed(package_name_pattern: &str) -> Result<bool, DebloatError> {
        let root = RegKey::predef(HKEY_CURRENT_USER);
        let key = match root.open_subkey_with_flags(PACKAGES_SUBKEY, KEY_READ) {
            Ok(k) => k,
            Err(_) => return Ok(false),
        };
        let prefix = format!("{}_", package_name_pattern.to_ascii_lowercase());
        for name in key.enum_keys().flatten() {
            if name.to_ascii_lowercase().starts_with(&prefix) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    pub fn remove_package(package_name_pattern: &str) -> Result<(), DebloatError> {
        // 已通过 ensure_appx_allowed 严格校验为纯 [A-Za-z0-9._-] 标识
        let cmd = format!(
            "Get-AppxPackage -Name '{package_name_pattern}' | Remove-AppxPackage -ErrorAction Stop"
        );
        let output = Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-Command", &cmd])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map_err(|e| DebloatError::Backend(format!("调用 Appx 卸载命令失败: {e}")))?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(DebloatError::Backend(format!(
                "卸载 Appx 包 {package_name_pattern} 失败: {}",
                stderr.trim()
            )));
        }
        Ok(())
    }
}

#[cfg(not(windows))]
mod platform {
    use super::DebloatError;

    pub fn is_installed(_package_name_pattern: &str) -> Result<bool, DebloatError> {
        Err(DebloatError::UnsupportedPlatform(
            "非 Windows 平台不支持检测 Appx 包".into(),
        ))
    }

    pub fn remove_package(_package_name_pattern: &str) -> Result<(), DebloatError> {
        Err(DebloatError::UnsupportedPlatform(
            "非 Windows 平台不支持卸载 Appx 包".into(),
        ))
    }
}

/// 检测真实系统当前用户是否安装了指定 Appx 包
pub fn query_system_appx_installed(package_name_pattern: &str) -> Result<bool, DebloatError> {
    platform::is_installed(package_name_pattern)
}

/// 为当前用户卸载指定白名单 Appx 包（内置 Forbidden 红线校验）
pub fn remove_system_appx_package(
    package_family_name: &str,
    package_name_pattern: &str,
) -> Result<(), DebloatError> {
    ensure_appx_allowed(package_family_name, package_name_pattern)?;
    platform::remove_package(package_name_pattern)
}
