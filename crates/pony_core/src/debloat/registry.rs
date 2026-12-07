//! 注册表状态检测、写入与精确原值还原。
//!
//! - `#[cfg(windows)]` 使用 `winreg` 直接操作 Win32 注册表。
//! - `#[cfg(not(windows))]` 提供安全 stub，确保 Linux/macOS 下可编译与单测。

use super::catalog::is_registry_path_forbidden;
use super::model::{DebloatError, OriginalTargetState, RegistryHive, RegistryValue};

/// 读取注册表键值时的完整观测结果（用于 Snapshot-Before-Write）
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RegistryReadResult {
    /// 目标子键本身原本是否存在
    pub key_existed: bool,
    /// 目标值名原本是否存在
    pub value_existed: bool,
    /// 原值数据（仅在 `value_existed == true` 时为 `Some`）
    pub value: Option<RegistryValue>,
}

/// 校验注册表路径是否触及红线
pub fn ensure_registry_allowed(subkey: &str) -> Result<(), DebloatError> {
    if is_registry_path_forbidden(subkey) {
        return Err(DebloatError::ForbiddenTarget(format!("Registry: {subkey}")));
    }
    Ok(())
}

/// 从读取结果构造待持久化的注册表原始状态快照
pub fn build_original_state(
    hive: RegistryHive,
    subkey: &str,
    value_name: &str,
    read: RegistryReadResult,
) -> OriginalTargetState {
    OriginalTargetState::Registry {
        hive,
        subkey: subkey.to_string(),
        value_name: value_name.to_string(),
        key_existed: read.key_existed,
        value_existed: read.value_existed,
        previous_value: read.value,
    }
}

#[cfg(windows)]
mod platform {
    use super::{DebloatError, RegistryHive, RegistryReadResult, RegistryValue};
    use std::io::ErrorKind;
    use winreg::RegKey;
    use winreg::enums::{
        HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WRITE, REG_DWORD, REG_EXPAND_SZ,
        REG_QWORD, REG_SZ,
    };

    fn root_key(hive: RegistryHive) -> RegKey {
        match hive {
            RegistryHive::Hkcu => RegKey::predef(HKEY_CURRENT_USER),
            RegistryHive::Hklm => RegKey::predef(HKEY_LOCAL_MACHINE),
        }
    }

    pub fn read_value(
        hive: RegistryHive,
        subkey: &str,
        value_name: &str,
    ) -> Result<RegistryReadResult, DebloatError> {
        let root = root_key(hive);
        let key = match root.open_subkey_with_flags(subkey, KEY_READ) {
            Ok(k) => k,
            Err(e) if e.kind() == ErrorKind::NotFound => {
                return Ok(RegistryReadResult {
                    key_existed: false,
                    value_existed: false,
                    value: None,
                });
            }
            Err(e) => {
                return Err(DebloatError::Backend(format!(
                    "打开注册表键 {}\\{} 失败: {e}",
                    hive.as_str(),
                    subkey
                )));
            }
        };

        let raw = match key.get_raw_value(value_name) {
            Ok(v) => v,
            Err(e) if e.kind() == ErrorKind::NotFound => {
                return Ok(RegistryReadResult {
                    key_existed: true,
                    value_existed: false,
                    value: None,
                });
            }
            Err(e) => {
                return Err(DebloatError::Backend(format!(
                    "读取注册表值 {}\\{}\\{} 失败: {e}",
                    hive.as_str(),
                    subkey,
                    value_name
                )));
            }
        };

        let parsed = match raw.vtype {
            REG_DWORD => {
                let v: u32 = key
                    .get_value(value_name)
                    .map_err(|e| DebloatError::Backend(format!("解析 REG_DWORD 失败: {e}")))?;
                RegistryValue::Dword(v)
            }
            REG_QWORD => {
                let v: u64 = key
                    .get_value(value_name)
                    .map_err(|e| DebloatError::Backend(format!("解析 REG_QWORD 失败: {e}")))?;
                RegistryValue::Qword(v)
            }
            REG_SZ => {
                let v: String = key
                    .get_value(value_name)
                    .map_err(|e| DebloatError::Backend(format!("解析 REG_SZ 失败: {e}")))?;
                RegistryValue::Sz(v)
            }
            REG_EXPAND_SZ => {
                let v: String = key
                    .get_value(value_name)
                    .map_err(|e| DebloatError::Backend(format!("解析 REG_EXPAND_SZ 失败: {e}")))?;
                RegistryValue::ExpandSz(v)
            }
            other => {
                return Err(DebloatError::Backend(format!(
                    "暂不支持的注册表值类型: {other:?}"
                )));
            }
        };

        Ok(RegistryReadResult {
            key_existed: true,
            value_existed: true,
            value: Some(parsed),
        })
    }

    pub fn write_value(
        hive: RegistryHive,
        subkey: &str,
        value_name: &str,
        value: &RegistryValue,
    ) -> Result<(), DebloatError> {
        let root = root_key(hive);
        let (key, _) = root.create_subkey(subkey).map_err(|e| {
            DebloatError::Backend(format!(
                "创建或打开注册表键 {}\\{} 失败: {e}",
                hive.as_str(),
                subkey
            ))
        })?;

        match value {
            RegistryValue::Dword(v) => key.set_value(value_name, v),
            RegistryValue::Qword(v) => key.set_value(value_name, v),
            RegistryValue::Sz(s) => key.set_value(value_name, s),
            RegistryValue::ExpandSz(s) => {
                let mut wide: Vec<u16> = s.encode_utf16().collect();
                wide.push(0);
                let bytes: Vec<u8> = wide.into_iter().flat_map(|u| u.to_le_bytes()).collect();
                let raw = winreg::RegValue {
                    bytes,
                    vtype: REG_EXPAND_SZ,
                };
                key.set_raw_value(value_name, &raw)
            }
        }
        .map_err(|e| {
            DebloatError::Backend(format!(
                "写入注册表值 {}\\{}\\{} 失败: {e}",
                hive.as_str(),
                subkey,
                value_name
            ))
        })
    }

    pub fn delete_value(
        hive: RegistryHive,
        subkey: &str,
        value_name: &str,
        delete_key_if_empty: bool,
    ) -> Result<(), DebloatError> {
        let root = root_key(hive);
        let key = match root.open_subkey_with_flags(subkey, KEY_READ | KEY_WRITE) {
            Ok(k) => k,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(()),
            Err(e) => {
                return Err(DebloatError::Backend(format!(
                    "打开注册表键 {}\\{} 失败: {e}",
                    hive.as_str(),
                    subkey
                )));
            }
        };

        match key.delete_value(value_name) {
            Ok(()) => {}
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            Err(e) => {
                return Err(DebloatError::Backend(format!(
                    "删除注册表值 {}\\{}\\{} 失败: {e}",
                    hive.as_str(),
                    subkey,
                    value_name
                )));
            }
        }

        if delete_key_if_empty {
            let has_values = key.enum_values().next().is_some();
            let has_subkeys = key.enum_keys().next().is_some();
            drop(key);
            if !has_values && !has_subkeys {
                let _ = root.delete_subkey(subkey);
            }
        }
        Ok(())
    }
}

#[cfg(not(windows))]
mod platform {
    use super::{DebloatError, RegistryHive, RegistryReadResult, RegistryValue};

    pub fn read_value(
        _hive: RegistryHive,
        _subkey: &str,
        _value_name: &str,
    ) -> Result<RegistryReadResult, DebloatError> {
        Err(DebloatError::UnsupportedPlatform(
            "非 Windows 平台不支持直接读取注册表".into(),
        ))
    }

    pub fn write_value(
        _hive: RegistryHive,
        _subkey: &str,
        _value_name: &str,
        _value: &RegistryValue,
    ) -> Result<(), DebloatError> {
        Err(DebloatError::UnsupportedPlatform(
            "非 Windows 平台不支持直接写入注册表".into(),
        ))
    }

    pub fn delete_value(
        _hive: RegistryHive,
        _subkey: &str,
        _value_name: &str,
        _delete_key_if_empty: bool,
    ) -> Result<(), DebloatError> {
        Err(DebloatError::UnsupportedPlatform(
            "非 Windows 平台不支持直接删除注册表值".into(),
        ))
    }
}

/// 直接读取真实系统注册表值
pub fn read_system_registry(
    hive: RegistryHive,
    subkey: &str,
    value_name: &str,
) -> Result<RegistryReadResult, DebloatError> {
    platform::read_value(hive, subkey, value_name)
}

/// 直接写入真实系统注册表值（内置 Forbidden 红线校验）
pub fn write_system_registry(
    hive: RegistryHive,
    subkey: &str,
    value_name: &str,
    value: &RegistryValue,
) -> Result<(), DebloatError> {
    ensure_registry_allowed(subkey)?;
    platform::write_value(hive, subkey, value_name, value)
}

/// 直接删除真实系统注册表值（内置 Forbidden 红线校验）
pub fn delete_system_registry_value(
    hive: RegistryHive,
    subkey: &str,
    value_name: &str,
    delete_key_if_empty: bool,
) -> Result<(), DebloatError> {
    ensure_registry_allowed(subkey)?;
    platform::delete_value(hive, subkey, value_name, delete_key_if_empty)
}
