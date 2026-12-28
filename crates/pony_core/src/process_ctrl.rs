//! Windows 进程调度控制与电源计划管理：能效模式（EcoQoS）、进程优先级、系统电源计划。
//!
//! 全部采用 Win32 原生 API（`kernel32.dll` / `powrprof.dll`），零子进程开销，
//! 内置关键系统进程防线（拒绝修改 `csrss`/`lsass`/`winlogon`/`dwm`/`explorer` 等核心进程）。

use serde::{Deserialize, Serialize};

/// 受保护的 Windows 核心系统进程名（小写，不可 kill / 降级 / 节流）
const PROTECTED_PROCESS_NAMES: &[&str] = &[
    "system",
    "system idle process",
    "registry",
    "memory compression",
    "secure system",
    "smss.exe",
    "csrss.exe",
    "wininit.exe",
    "winlogon.exe",
    "services.exe",
    "lsass.exe",
    "lsm.exe",
    "dwm.exe",
    "explorer.exe",
    "fontdrvhost.exe",
    "ntoskrnl.exe",
    "audiodg.exe",
    "msmpeng.exe",
];

/// 判断指定 PID / 进程名是否属于不可操作的核心系统进程或当前进程自身
pub fn is_protected_process(pid: u32, name: &str) -> bool {
    if pid <= 8 || pid == std::process::id() {
        return true;
    }
    let lower = name.trim().to_ascii_lowercase();
    PROTECTED_PROCESS_NAMES.contains(&lower.as_str())
}

/// 可安全调整的进程优先级档位（刻意不含 `Realtime`，避免锁死系统输入）
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProcessPriority {
    Idle,
    BelowNormal,
    Normal,
    AboveNormal,
    High,
}

impl ProcessPriority {
    /// 转换为 Win32 `SetPriorityClass` 对应的标志位常量
    pub const fn to_win32_class(self) -> u32 {
        match self {
            Self::Idle => 0x0000_0040,
            Self::BelowNormal => 0x0000_4000,
            Self::Normal => 0x0000_0020,
            Self::AboveNormal => 0x0000_8000,
            Self::High => 0x0000_0080,
        }
    }

    /// 面向用户的中文档位名称
    pub const fn display_zh(self) -> &'static str {
        match self {
            Self::Idle => "最低（空闲）",
            Self::BelowNormal => "低于正常",
            Self::Normal => "正常",
            Self::AboveNormal => "高于正常",
            Self::High => "高",
        }
    }
}

/// 能效模式（EcoQoS）操作结果
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct EcoQosResult {
    pub pid: u32,
    pub enabled: bool,
    /// `SetProcessInformation(ProcessPowerThrottling)` 是否成功生效
    pub eco_qos_applied: bool,
    /// 伴随的优先级调整是否成功生效
    pub priority_applied: bool,
    pub message: String,
}

/// Windows 电源计划分类
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PowerPlanKind {
    PowerSaver,
    #[default]
    Balanced,
    HighPerformance,
    UltimatePerformance,
    Custom,
    Unknown,
}

/// 当前电源计划摘要
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct PowerPlanInfo {
    pub kind: PowerPlanKind,
    pub label: String,
    #[serde(default)]
    pub guid: Option<String>,
}

/// 标准 Windows 电源计划 GUID（RFC 4122 字节序）
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct WinGuid {
    data1: u32,
    data2: u16,
    data3: u16,
    data4: [u8; 8],
}

impl WinGuid {
    const POWER_SAVER: Self = Self {
        data1: 0xa184_1308,
        data2: 0x3541,
        data3: 0x4fab,
        data4: [0xbc, 0x81, 0xf7, 0x15, 0x56, 0xf2, 0x0b, 0x4a],
    };
    const BALANCED: Self = Self {
        data1: 0x381b_4222,
        data2: 0xf694,
        data3: 0x41f0,
        data4: [0x96, 0x85, 0xff, 0x5b, 0xb2, 0x60, 0xdf, 0x2e],
    };
    const HIGH_PERFORMANCE: Self = Self {
        data1: 0x8c5e_7fda,
        data2: 0xe8bf,
        data3: 0x4a96,
        data4: [0x9a, 0x85, 0xa6, 0xe2, 0x3a, 0x8c, 0x63, 0x5c],
    };
    const ULTIMATE_PERFORMANCE: Self = Self {
        data1: 0xe9a4_2b02,
        data2: 0xd5df,
        data3: 0x448d,
        data4: [0xaa, 0x00, 0x03, 0xf1, 0x47, 0x49, 0xeb, 0x61],
    };

    fn from_kind(kind: PowerPlanKind) -> Option<Self> {
        match kind {
            PowerPlanKind::PowerSaver => Some(Self::POWER_SAVER),
            PowerPlanKind::Balanced => Some(Self::BALANCED),
            PowerPlanKind::HighPerformance => Some(Self::HIGH_PERFORMANCE),
            PowerPlanKind::UltimatePerformance => Some(Self::ULTIMATE_PERFORMANCE),
            PowerPlanKind::Custom | PowerPlanKind::Unknown => None,
        }
    }

    #[cfg_attr(not(target_os = "windows"), allow(dead_code))]
    fn to_kind(self) -> PowerPlanKind {
        if self == Self::POWER_SAVER {
            PowerPlanKind::PowerSaver
        } else if self == Self::BALANCED {
            PowerPlanKind::Balanced
        } else if self == Self::HIGH_PERFORMANCE {
            PowerPlanKind::HighPerformance
        } else if self == Self::ULTIMATE_PERFORMANCE {
            PowerPlanKind::UltimatePerformance
        } else {
            PowerPlanKind::Custom
        }
    }

    #[cfg_attr(not(target_os = "windows"), allow(dead_code))]
    fn to_canonical_string(self) -> String {
        format!(
            "{:08x}-{:04x}-{:04x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
            self.data1,
            self.data2,
            self.data3,
            self.data4[0],
            self.data4[1],
            self.data4[2],
            self.data4[3],
            self.data4[4],
            self.data4[5],
            self.data4[6],
            self.data4[7],
        )
    }
}

/// 返回电源计划的中文名称
pub const fn power_plan_label(kind: PowerPlanKind) -> &'static str {
    match kind {
        PowerPlanKind::PowerSaver => "节能",
        PowerPlanKind::Balanced => "平衡",
        PowerPlanKind::HighPerformance => "高性能",
        PowerPlanKind::UltimatePerformance => "卓越性能",
        PowerPlanKind::Custom => "自定义",
        PowerPlanKind::Unknown => "未知",
    }
}

/// 调整指定进程的 CPU 调度优先级
pub fn set_process_priority(
    pid: u32,
    expected_name: &str,
    priority: ProcessPriority,
) -> Result<String, String> {
    if is_protected_process(pid, expected_name) {
        return Err(format!(
            "受保护的系统进程不可调整优先级: {expected_name} ({pid})"
        ));
    }
    set_process_priority_impl(pid, priority)?;
    Ok(format!(
        "已将 {expected_name} 优先级调整为「{}」",
        priority.display_zh()
    ))
}

#[cfg(target_os = "windows")]
fn set_process_priority_impl(pid: u32, priority: ProcessPriority) -> Result<(), String> {
    const PROCESS_SET_INFORMATION: u32 = 0x0200;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn OpenProcess(dw_desired_access: u32, b_inherit_handle: i32, dw_process_id: u32) -> isize;
        fn SetPriorityClass(h_process: isize, dw_priority_class: u32) -> i32;
        fn CloseHandle(h_object: isize) -> i32;
    }

    unsafe {
        let handle = OpenProcess(PROCESS_SET_INFORMATION, 0, pid);
        if handle == 0 {
            return Err(format!("无法打开进程 {pid}（可能权限不足或已退出）"));
        }
        let ok = SetPriorityClass(handle, priority.to_win32_class()) != 0;
        let _ = CloseHandle(handle);
        if ok {
            Ok(())
        } else {
            Err(format!("设置进程 {pid} 优先级失败"))
        }
    }
}

#[cfg(not(target_os = "windows"))]
fn set_process_priority_impl(pid: u32, _priority: ProcessPriority) -> Result<(), String> {
    let _ = pid;
    Err("进程优先级调整仅支持 Windows".into())
}

/// 为指定进程开启或关闭 Windows 能效模式（EcoQoS + 低于正常优先级）
///
/// - 开启时：调用 `SetProcessInformation(ProcessPowerThrottling)` 启用 `EXECUTION_SPEED` 节流，
///   并将进程优先级降至 `BelowNormal`，减少后台 CPU/发热并促使系统回收闲置物理内存；
/// - 若旧版 Windows（< Win10 21H2）不支持 EcoQoS，优雅降级为仅调整优先级。
pub fn set_efficiency_mode(
    pid: u32,
    expected_name: &str,
    enabled: bool,
) -> Result<EcoQosResult, String> {
    if is_protected_process(pid, expected_name) {
        return Err(format!(
            "受保护的系统进程不可启用能效模式: {expected_name} ({pid})"
        ));
    }
    set_efficiency_mode_impl(pid, expected_name, enabled)
}

#[cfg(target_os = "windows")]
fn set_efficiency_mode_impl(
    pid: u32,
    expected_name: &str,
    enabled: bool,
) -> Result<EcoQosResult, String> {
    const PROCESS_SET_INFORMATION: u32 = 0x0200;
    const PROCESS_POWER_THROTTLING: i32 = 4;
    const PROCESS_POWER_THROTTLING_CURRENT_VERSION: u32 = 1;
    const PROCESS_POWER_THROTTLING_EXECUTION_SPEED: u32 = 0x1;

    #[repr(C)]
    struct ProcessPowerThrottlingState {
        version: u32,
        control_mask: u32,
        state_mask: u32,
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn OpenProcess(dw_desired_access: u32, b_inherit_handle: i32, dw_process_id: u32) -> isize;
        fn SetProcessInformation(
            h_process: isize,
            process_information_class: i32,
            process_information: *const std::ffi::c_void,
            process_information_size: u32,
        ) -> i32;
        fn SetPriorityClass(h_process: isize, dw_priority_class: u32) -> i32;
        fn CloseHandle(h_object: isize) -> i32;
    }

    unsafe {
        let handle = OpenProcess(PROCESS_SET_INFORMATION, 0, pid);
        if handle == 0 {
            return Err(format!("无法打开进程 {pid}（可能权限不足或已退出）"));
        }

        let state = ProcessPowerThrottlingState {
            version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
            control_mask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
            state_mask: if enabled {
                PROCESS_POWER_THROTTLING_EXECUTION_SPEED
            } else {
                0
            },
        };

        let eco_ok = SetProcessInformation(
            handle,
            PROCESS_POWER_THROTTLING,
            (&raw const state).cast(),
            std::mem::size_of::<ProcessPowerThrottlingState>() as u32,
        ) != 0;

        let target_priority = if enabled {
            ProcessPriority::BelowNormal
        } else {
            ProcessPriority::Normal
        };
        let prio_ok = SetPriorityClass(handle, target_priority.to_win32_class()) != 0;
        let _ = CloseHandle(handle);

        if !eco_ok && !prio_ok {
            return Err(format!("对 {expected_name} ({pid}) 切换能效模式失败"));
        }

        let message = if enabled {
            if eco_ok {
                format!("已为 {expected_name} 开启能效模式（EcoQoS）")
            } else {
                format!("已将 {expected_name} 降至低于正常优先级（当前系统不支持 EcoQoS）")
            }
        } else {
            format!("已恢复 {expected_name} 为正常调度模式")
        };

        Ok(EcoQosResult {
            pid,
            enabled,
            eco_qos_applied: eco_ok,
            priority_applied: prio_ok,
            message,
        })
    }
}

#[cfg(not(target_os = "windows"))]
fn set_efficiency_mode_impl(
    pid: u32,
    _expected_name: &str,
    _enabled: bool,
) -> Result<EcoQosResult, String> {
    let _ = pid;
    Err("能效模式（EcoQoS）仅支持 Windows".into())
}

/// 查询当前活动的 Windows 电源计划（非 Windows 返回 `Unknown`）
#[cfg(target_os = "windows")]
pub fn get_active_power_plan() -> PowerPlanInfo {
    #[link(name = "powrprof")]
    unsafe extern "system" {
        fn PowerGetActiveScheme(
            user_root_power_key: *const std::ffi::c_void,
            active_policy_guid: *mut *mut WinGuid,
        ) -> u32;
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn LocalFree(h_mem: *mut std::ffi::c_void) -> *mut std::ffi::c_void;
    }

    let mut guid_ptr: *mut WinGuid = std::ptr::null_mut();
    let status = unsafe { PowerGetActiveScheme(std::ptr::null(), &mut guid_ptr) };
    if status != 0 || guid_ptr.is_null() {
        return PowerPlanInfo {
            kind: PowerPlanKind::Unknown,
            label: power_plan_label(PowerPlanKind::Unknown).into(),
            guid: None,
        };
    }

    let guid = unsafe { *guid_ptr };
    unsafe {
        let _ = LocalFree(guid_ptr.cast());
    }
    let kind = guid.to_kind();
    PowerPlanInfo {
        kind,
        label: power_plan_label(kind).into(),
        guid: Some(guid.to_canonical_string()),
    }
}

/// 非 Windows 平台占位：返回 `Unknown`
#[cfg(not(target_os = "windows"))]
pub fn get_active_power_plan() -> PowerPlanInfo {
    PowerPlanInfo {
        kind: PowerPlanKind::Unknown,
        label: power_plan_label(PowerPlanKind::Unknown).into(),
        guid: None,
    }
}

/// 切换 Windows 电源计划（支持节能 / 平衡 / 高性能 / 卓越性能）
pub fn set_power_plan(kind: PowerPlanKind) -> Result<PowerPlanInfo, String> {
    let guid = WinGuid::from_kind(kind)
        .ok_or_else(|| "仅支持切换至节能、平衡、高性能或卓越性能计划".to_string())?;
    set_power_plan_impl(guid, kind)
}

#[cfg(target_os = "windows")]
fn set_power_plan_impl(guid: WinGuid, kind: PowerPlanKind) -> Result<PowerPlanInfo, String> {
    #[link(name = "powrprof")]
    unsafe extern "system" {
        fn PowerSetActiveScheme(
            user_root_power_key: *const std::ffi::c_void,
            scheme_guid: *const WinGuid,
        ) -> u32;
    }

    let status = unsafe { PowerSetActiveScheme(std::ptr::null(), &raw const guid) };
    if status == 0 {
        Ok(PowerPlanInfo {
            kind,
            label: power_plan_label(kind).into(),
            guid: Some(guid.to_canonical_string()),
        })
    } else {
        Err(format!(
            "切换电源计划「{}」失败（系统可能未启用该方案，错误码 {status}）",
            power_plan_label(kind)
        ))
    }
}

#[cfg(not(target_os = "windows"))]
fn set_power_plan_impl(_guid: WinGuid, _kind: PowerPlanKind) -> Result<PowerPlanInfo, String> {
    Err("电源计划切换仅支持 Windows".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_protected_process_guard() {
        assert!(is_protected_process(0, "System Idle Process"));
        assert!(is_protected_process(4, "System"));
        assert!(is_protected_process(std::process::id(), "pony_clean.exe"));
        assert!(is_protected_process(888, "csrss.exe"));
        assert!(is_protected_process(889, "LSASS.EXE"));
        assert!(is_protected_process(890, "explorer.exe"));
        assert!(!is_protected_process(1234, "chrome.exe"));
        assert!(!is_protected_process(5678, "Code.exe"));
    }

    #[test]
    fn test_priority_win32_constants() {
        assert_eq!(ProcessPriority::Idle.to_win32_class(), 0x0040);
        assert_eq!(ProcessPriority::BelowNormal.to_win32_class(), 0x4000);
        assert_eq!(ProcessPriority::Normal.to_win32_class(), 0x0020);
        assert_eq!(ProcessPriority::AboveNormal.to_win32_class(), 0x8000);
        assert_eq!(ProcessPriority::High.to_win32_class(), 0x0080);
    }

    #[test]
    fn test_power_plan_guid_roundtrip() {
        for kind in [
            PowerPlanKind::PowerSaver,
            PowerPlanKind::Balanced,
            PowerPlanKind::HighPerformance,
            PowerPlanKind::UltimatePerformance,
        ] {
            let guid = WinGuid::from_kind(kind).expect("standard kind must map to GUID");
            assert_eq!(guid.to_kind(), kind);
            assert_eq!(guid.to_canonical_string().len(), 36);
        }
        assert!(WinGuid::from_kind(PowerPlanKind::Custom).is_none());
        assert!(WinGuid::from_kind(PowerPlanKind::Unknown).is_none());
    }

    #[test]
    fn test_rejects_protected_process_operations() {
        assert!(set_process_priority(4, "System", ProcessPriority::Idle).is_err());
        assert!(set_efficiency_mode(500, "lsass.exe", true).is_err());
    }
}
