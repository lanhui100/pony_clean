//! Windows SCM 服务启动类型（StartType）查询、修改与恢复。
//!
//! - `#[cfg(windows)]` 使用 `windows::Win32::System::Services` 直接操作 SCM。
//! - `#[cfg(not(windows))]` 提供安全 stub。

use super::catalog::is_service_forbidden;
use super::model::{DebloatError, ServiceStartType};

/// 校验服务名是否触及 Forbidden 红线
pub fn ensure_service_allowed(service_name: &str) -> Result<(), DebloatError> {
    if is_service_forbidden(service_name) {
        return Err(DebloatError::ForbiddenTarget(format!(
            "Service: {service_name}"
        )));
    }
    Ok(())
}

#[cfg(windows)]
mod platform {
    use super::{DebloatError, ServiceStartType};
    use windows::Win32::Foundation::ERROR_SERVICE_DOES_NOT_EXIST;
    use windows::Win32::System::Services::{
        ChangeServiceConfigW, CloseServiceHandle, OpenSCManagerW, OpenServiceW,
        QUERY_SERVICE_CONFIGW, QueryServiceConfigW, SC_MANAGER_CONNECT, SERVICE_CHANGE_CONFIG,
        SERVICE_NO_CHANGE, SERVICE_QUERY_CONFIG, SERVICE_START_TYPE,
    };
    use windows::core::PCWSTR;

    fn to_wide_null(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    pub fn query_start_type(service_name: &str) -> Result<Option<ServiceStartType>, DebloatError> {
        let scm = unsafe { OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), SC_MANAGER_CONNECT) }
            .map_err(|e| DebloatError::Backend(format!("OpenSCManagerW 失败: {e}")))?;

        let wide_name = to_wide_null(service_name);
        let svc =
            match unsafe { OpenServiceW(scm, PCWSTR(wide_name.as_ptr()), SERVICE_QUERY_CONFIG) } {
                Ok(h) => h,
                Err(e) => {
                    unsafe {
                        let _ = CloseServiceHandle(scm);
                    }
                    if e.code() == ERROR_SERVICE_DOES_NOT_EXIST.to_hresult() {
                        return Ok(None);
                    }
                    return Err(DebloatError::Backend(format!(
                        "OpenServiceW({service_name}) 失败: {e}"
                    )));
                }
            };

        let mut needed: u32 = 0;
        let _ = unsafe { QueryServiceConfigW(svc, None, 0, &mut needed) };
        if needed == 0 {
            unsafe {
                let _ = CloseServiceHandle(svc);
                let _ = CloseServiceHandle(scm);
            }
            return Err(DebloatError::Backend(format!(
                "QueryServiceConfigW({service_name}) 未返回缓冲区大小"
            )));
        }

        let mut buf = vec![0u8; needed as usize];
        let res = unsafe {
            QueryServiceConfigW(
                svc,
                Some(buf.as_mut_ptr() as *mut QUERY_SERVICE_CONFIGW),
                needed,
                &mut needed,
            )
        };

        unsafe {
            let _ = CloseServiceHandle(svc);
            let _ = CloseServiceHandle(scm);
        }

        res.map_err(|e| {
            DebloatError::Backend(format!("QueryServiceConfigW({service_name}) 失败: {e}"))
        })?;

        let cfg = unsafe { &*(buf.as_ptr() as *const QUERY_SERVICE_CONFIGW) };
        let start_type = ServiceStartType::from_u32(cfg.dwStartType.0).ok_or_else(|| {
            DebloatError::Backend(format!(
                "服务 {service_name} 返回未知的 StartType: {}",
                cfg.dwStartType.0
            ))
        })?;
        Ok(Some(start_type))
    }

    pub fn set_start_type(
        service_name: &str,
        start_type: ServiceStartType,
    ) -> Result<(), DebloatError> {
        let scm = unsafe { OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), SC_MANAGER_CONNECT) }
            .map_err(|e| DebloatError::Backend(format!("OpenSCManagerW 失败: {e}")))?;

        let wide_name = to_wide_null(service_name);
        let svc =
            match unsafe { OpenServiceW(scm, PCWSTR(wide_name.as_ptr()), SERVICE_CHANGE_CONFIG) } {
                Ok(h) => h,
                Err(e) => {
                    unsafe {
                        let _ = CloseServiceHandle(scm);
                    }
                    return Err(DebloatError::Backend(format!(
                        "OpenServiceW({service_name}) 失败: {e}"
                    )));
                }
            };

        let res = unsafe {
            ChangeServiceConfigW(
                svc,
                windows::Win32::System::Services::ENUM_SERVICE_TYPE(SERVICE_NO_CHANGE),
                SERVICE_START_TYPE(start_type.as_u32()),
                windows::Win32::System::Services::SERVICE_ERROR(SERVICE_NO_CHANGE),
                PCWSTR::null(),
                PCWSTR::null(),
                None,
                PCWSTR::null(),
                PCWSTR::null(),
                PCWSTR::null(),
                PCWSTR::null(),
            )
        };

        unsafe {
            let _ = CloseServiceHandle(svc);
            let _ = CloseServiceHandle(scm);
        }

        res.map_err(|e| {
            DebloatError::Backend(format!("ChangeServiceConfigW({service_name}) 失败: {e}"))
        })
    }
}

#[cfg(not(windows))]
mod platform {
    use super::{DebloatError, ServiceStartType};

    pub fn query_start_type(_service_name: &str) -> Result<Option<ServiceStartType>, DebloatError> {
        Err(DebloatError::UnsupportedPlatform(
            "非 Windows 平台不支持查询 SCM 服务".into(),
        ))
    }

    pub fn set_start_type(
        _service_name: &str,
        _start_type: ServiceStartType,
    ) -> Result<(), DebloatError> {
        Err(DebloatError::UnsupportedPlatform(
            "非 Windows 平台不支持修改 SCM 服务".into(),
        ))
    }
}

/// 查询真实系统服务的当前 StartType（不存在返回 `Ok(None)`）
pub fn query_system_service(service_name: &str) -> Result<Option<ServiceStartType>, DebloatError> {
    platform::query_start_type(service_name)
}

/// 修改真实系统服务的 StartType（内置 Forbidden 红线校验）
pub fn set_system_service_start_type(
    service_name: &str,
    start_type: ServiceStartType,
) -> Result<(), DebloatError> {
    ensure_service_allowed(service_name)?;
    platform::set_start_type(service_name, start_type)
}
