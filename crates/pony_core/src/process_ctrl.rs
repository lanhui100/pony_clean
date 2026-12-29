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

fn default_auto_eco_enabled() -> bool {
    true
}

fn default_auto_eco_delay_secs() -> u64 {
    30
}

/// 自动后台能效模式（Auto EcoQoS）配置（持久化在 `PonyConfig.auto_eco`）
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutoEcoConfig {
    /// 是否启用自动后台能效模式（默认 true）
    #[serde(default = "default_auto_eco_enabled")]
    pub enabled: bool,
    /// 应用切到后台后延迟多少秒自动启用 EcoQoS（范围 5..=600，默认 30）
    #[serde(default = "default_auto_eco_delay_secs")]
    pub background_delay_secs: u64,
    /// 受控应用进程名列表（不区分大小写，如 `wechat.exe`、`Code.exe`）
    #[serde(default)]
    pub apps: Vec<String>,
}

impl Default for AutoEcoConfig {
    fn default() -> Self {
        Self {
            enabled: default_auto_eco_enabled(),
            background_delay_secs: default_auto_eco_delay_secs(),
            apps: Vec::new(),
        }
    }
}

impl AutoEcoConfig {
    /// 钳制边界值、去重并清理空白条目
    pub fn sanitized(&self) -> Self {
        let mut seen = std::collections::HashSet::new();
        let mut apps = Vec::new();
        for raw in &self.apps {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                continue;
            }
            let lower = trimmed.to_ascii_lowercase();
            if seen.insert(lower) {
                apps.push(trimmed.to_string());
            }
        }
        Self {
            enabled: self.enabled,
            background_delay_secs: self.background_delay_secs.clamp(5, 600),
            apps,
        }
    }
}

/// 自动后台能效模式运行态统计（随 `SystemSummary.auto_eco` 回传前端）
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct AutoEcoStats {
    pub enabled: bool,
    pub rule_count: usize,
    pub throttled_pids: usize,
    #[serde(default)]
    pub throttled_apps: Vec<String>,
}

/// 自动后台能效模式状态机：切后台超时自动开启 EcoQoS，切回前台立即恢复正常调度
#[derive(Debug)]
pub struct AutoEcoEngine {
    config: AutoEcoConfig,
    /// 各受控应用（小写名）最近一次进入后台的起始时间
    bg_since: std::collections::HashMap<String, std::time::Instant>,
    /// 当前已被本引擎开启 EcoQoS 的 PID -> 小写应用名
    throttled: std::collections::HashMap<u32, String>,
}

impl AutoEcoEngine {
    pub fn new(config: AutoEcoConfig) -> Self {
        Self {
            config: config.sanitized(),
            bg_since: std::collections::HashMap::new(),
            throttled: std::collections::HashMap::new(),
        }
    }

    pub fn update_config(&mut self, config: AutoEcoConfig) {
        self.config = config.sanitized();
    }

    pub fn config(&self) -> &AutoEcoConfig {
        &self.config
    }

    pub fn stats(&self) -> AutoEcoStats {
        let mut app_set: Vec<String> = self
            .throttled
            .values()
            .cloned()
            .collect::<std::collections::HashSet<_>>()
            .into_iter()
            .collect();
        app_set.sort();
        AutoEcoStats {
            enabled: self.config.enabled,
            rule_count: self.config.apps.len(),
            throttled_pids: self.throttled.len(),
            throttled_apps: app_set,
        }
    }

    /// 在真实系统监控循环中推进一个周期
    pub fn tick(&mut self, system: &sysinfo::System, foreground_pid: Option<u32>) {
        let procs: Vec<(u32, &str)> = system
            .processes()
            .iter()
            .map(|(pid, p)| (pid.as_u32(), p.name()))
            .collect();
        self.evaluate_with(
            std::time::Instant::now(),
            &procs,
            foreground_pid,
            |pid, name, enabled| set_efficiency_mode(pid, name, enabled).map(|_| ()),
        );
    }

    /// 纯逻辑状态推进（注入时间与调度回调，便于跨平台确定性单测）
    pub fn evaluate_with<F>(
        &mut self,
        now: std::time::Instant,
        processes: &[(u32, &str)],
        foreground_pid: Option<u32>,
        mut apply_eco: F,
    ) where
        F: FnMut(u32, &str, bool) -> Result<(), String>,
    {
        use std::collections::{HashMap, HashSet};

        let live_map: HashMap<u32, &str> = processes.iter().copied().collect();
        // 清理已退出 PID
        self.throttled.retain(|pid, _| live_map.contains_key(pid));

        // 停用或无规则时，恢复所有已节流进程
        if !self.config.enabled || self.config.apps.is_empty() {
            let to_restore: Vec<(u32, String)> = self.throttled.drain().collect();
            for (pid, app_lower) in to_restore {
                let raw_name = live_map.get(&pid).copied().unwrap_or(app_lower.as_str());
                let _ = apply_eco(pid, raw_name, false);
            }
            self.bg_since.clear();
            return;
        }

        let configured_apps: HashSet<String> = self
            .config
            .apps
            .iter()
            .map(|s| s.to_ascii_lowercase())
            .collect();

        // 若某应用已从规则中移除，立即恢复其已节流 PID
        let removed_pids: Vec<(u32, String)> = self
            .throttled
            .iter()
            .filter(|(_, app)| !configured_apps.contains(*app))
            .map(|(&pid, app)| (pid, app.clone()))
            .collect();
        for (pid, app_lower) in removed_pids {
            let raw_name = live_map.get(&pid).copied().unwrap_or(app_lower.as_str());
            let _ = apply_eco(pid, raw_name, false);
            self.throttled.remove(&pid);
        }
        self.bg_since.retain(|app, _| configured_apps.contains(app));

        let foreground_app: Option<String> = foreground_pid
            .and_then(|fg| live_map.get(&fg))
            .map(|name| name.to_ascii_lowercase());

        // 按规范化应用名分组非受保护进程
        let mut grouped: HashMap<String, Vec<(u32, &str)>> = HashMap::new();
        for &(pid, name) in processes {
            if is_protected_process(pid, name) {
                continue;
            }
            let lower = name.to_ascii_lowercase();
            if configured_apps.contains(&lower) {
                grouped.entry(lower).or_default().push((pid, name));
            }
        }

        let delay = std::time::Duration::from_secs(self.config.background_delay_secs);
        for app_lower in &configured_apps {
            let Some(app_procs) = grouped.get(app_lower) else {
                self.bg_since.remove(app_lower);
                continue;
            };

            if foreground_app.as_deref() == Some(app_lower.as_str()) {
                // 切回前台：重置后台计时并立即恢复该应用全部已节流进程
                self.bg_since.remove(app_lower);
                for &(pid, raw_name) in app_procs {
                    if self.throttled.remove(&pid).is_some() {
                        let _ = apply_eco(pid, raw_name, false);
                    }
                }
            } else {
                let since = *self.bg_since.entry(app_lower.clone()).or_insert(now);
                if now.saturating_duration_since(since) >= delay {
                    for &(pid, raw_name) in app_procs {
                        if !self.throttled.contains_key(&pid)
                            && apply_eco(pid, raw_name, true).is_ok()
                        {
                            self.throttled.insert(pid, app_lower.clone());
                        }
                    }
                }
            }
        }
    }
}

/// 笔记本供电与电池遥测快照（Windows 通过 `GetSystemPowerStatus` 零子进程采集）
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PowerStatus {
    /// 是否接通交流电：`Some(true)` = 插电，`Some(false)` = 电池供电，`None` = 未知
    #[serde(default)]
    pub on_ac_power: Option<bool>,
    /// 电池剩余电量百分比（0–100；台式机无电池或未知时为 `None`）
    #[serde(default)]
    pub battery_pct: Option<u8>,
    /// 是否正在充电
    #[serde(default)]
    pub is_charging: bool,
    /// 设备是否配备电池
    #[serde(default)]
    pub has_battery: bool,
}

/// 查询当前系统供电来源与电池电量（非 Windows 平台返回未知默认态）
#[cfg(target_os = "windows")]
pub fn get_power_status() -> PowerStatus {
    #[repr(C)]
    struct SystemPowerStatus {
        ac_line_status: u8,
        battery_flag: u8,
        battery_life_percent: u8,
        system_status_flag: u8,
        battery_life_time: u32,
        battery_full_life_time: u32,
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetSystemPowerStatus(lp_system_power_status: *mut SystemPowerStatus) -> i32;
    }

    let mut raw = SystemPowerStatus {
        ac_line_status: 255,
        battery_flag: 255,
        battery_life_percent: 255,
        system_status_flag: 0,
        battery_life_time: u32::MAX,
        battery_full_life_time: u32::MAX,
    };

    if unsafe { GetSystemPowerStatus(&mut raw) } == 0 {
        return PowerStatus::default();
    }

    let on_ac_power = match raw.ac_line_status {
        0 => Some(false),
        1 => Some(true),
        _ => None,
    };
    let has_battery = raw.battery_flag != 128 && raw.battery_flag != 255;
    let is_charging = has_battery && (raw.battery_flag & 8) != 0;
    let battery_pct = if has_battery && raw.battery_life_percent <= 100 {
        Some(raw.battery_life_percent)
    } else {
        None
    };

    PowerStatus {
        on_ac_power,
        battery_pct,
        is_charging,
        has_battery,
    }
}

/// 非 Windows 平台占位：返回未知默认态
#[cfg(not(target_os = "windows"))]
pub fn get_power_status() -> PowerStatus {
    PowerStatus::default()
}

fn default_on_battery_plan() -> PowerPlanKind {
    PowerPlanKind::PowerSaver
}

fn default_on_ac_plan() -> PowerPlanKind {
    PowerPlanKind::Balanced
}

/// 插电 / 电池自动切换电源计划配置（持久化在 `PonyConfig.auto_power`）
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutoPowerConfig {
    /// 是否启用插电/电池自动切换（默认 false，避免未经允许覆盖 OEM 电源方案）
    #[serde(default)]
    pub enabled: bool,
    /// 使用电池供电时自动切换的目标计划（默认节能）
    #[serde(default = "default_on_battery_plan")]
    pub on_battery_plan: PowerPlanKind,
    /// 接通交流电源时自动切换的目标计划（默认平衡）
    #[serde(default = "default_on_ac_plan")]
    pub on_ac_plan: PowerPlanKind,
}

impl Default for AutoPowerConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            on_battery_plan: default_on_battery_plan(),
            on_ac_plan: default_on_ac_plan(),
        }
    }
}

impl AutoPowerConfig {
    /// 规范化非法计划值，确保目标均为可切换标准 Windows 电源计划
    pub fn sanitized(&self) -> Self {
        let normalize = |kind: PowerPlanKind, fallback: PowerPlanKind| match kind {
            PowerPlanKind::PowerSaver
            | PowerPlanKind::Balanced
            | PowerPlanKind::HighPerformance
            | PowerPlanKind::UltimatePerformance => kind,
            _ => fallback,
        };
        Self {
            enabled: self.enabled,
            on_battery_plan: normalize(self.on_battery_plan, PowerPlanKind::PowerSaver),
            on_ac_plan: normalize(self.on_ac_plan, PowerPlanKind::Balanced),
        }
    }
}

/// 插电 / 电池自动切换电源计划状态机：仅在供电状态跃迁或配置变更后触发一次切换
#[derive(Debug)]
pub struct AutoPowerSwitcher {
    config: AutoPowerConfig,
    last_ac_state: Option<bool>,
}

impl AutoPowerSwitcher {
    pub fn new(config: AutoPowerConfig) -> Self {
        Self {
            config: config.sanitized(),
            last_ac_state: None,
        }
    }

    pub fn update_config(&mut self, config: AutoPowerConfig) {
        self.config = config.sanitized();
        self.last_ac_state = None;
    }

    /// 在真实系统监控循环中推进一个周期
    pub fn tick(&mut self, status: &PowerStatus) -> Option<PowerPlanKind> {
        self.evaluate_with(status, |kind| set_power_plan(kind).map(|_| ()))
    }

    /// 纯逻辑状态推进（注入切换回调，便于确定性单测）
    pub fn evaluate_with<F>(
        &mut self,
        status: &PowerStatus,
        mut apply_plan: F,
    ) -> Option<PowerPlanKind>
    where
        F: FnMut(PowerPlanKind) -> Result<(), String>,
    {
        if !self.config.enabled {
            return None;
        }
        let on_ac = status.on_ac_power?;
        if self.last_ac_state == Some(on_ac) {
            return None;
        }
        let target = if on_ac {
            self.config.on_ac_plan
        } else {
            self.config.on_battery_plan
        };
        self.last_ac_state = Some(on_ac);
        if apply_plan(target).is_ok() {
            Some(target)
        } else {
            None
        }
    }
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

    #[test]
    fn test_auto_eco_config_sanitized() {
        let cfg = AutoEcoConfig {
            enabled: true,
            background_delay_secs: 1,
            apps: vec![
                " WeChat.exe ".into(),
                "wechat.exe".into(),
                "".into(),
                "Code.exe".into(),
            ],
        }
        .sanitized();
        assert_eq!(cfg.background_delay_secs, 5);
        assert_eq!(cfg.apps, vec!["WeChat.exe", "Code.exe"]);
    }

    #[test]
    fn test_auto_eco_engine_throttles_after_delay_and_restores_on_foreground() {
        let cfg = AutoEcoConfig {
            enabled: true,
            background_delay_secs: 30,
            apps: vec!["WeChat.exe".into()],
        };
        let mut engine = AutoEcoEngine::new(cfg);
        let t0 = std::time::Instant::now();
        let procs = [
            (1001, "WeChat.exe"),
            (1002, "WeChat.exe"),
            (2000, "chrome.exe"),
        ];
        let mut actions: Vec<(u32, bool)> = Vec::new();

        // t=0: WeChat 在后台，开始计时但不立即节流
        engine.evaluate_with(t0, &procs, Some(2000), |pid, _, en| {
            actions.push((pid, en));
            Ok(())
        });
        assert!(actions.is_empty());
        assert_eq!(engine.stats().throttled_pids, 0);

        // t=29s: 未达 30s，仍不节流
        engine.evaluate_with(
            t0 + std::time::Duration::from_secs(29),
            &procs,
            Some(2000),
            |pid, _, en| {
                actions.push((pid, en));
                Ok(())
            },
        );
        assert!(actions.is_empty());

        // t=30s: 达到阈值，对两个 WeChat PID 开启 EcoQoS
        engine.evaluate_with(
            t0 + std::time::Duration::from_secs(30),
            &procs,
            Some(2000),
            |pid, _, en| {
                actions.push((pid, en));
                Ok(())
            },
        );
        assert_eq!(actions.len(), 2);
        assert!(actions.iter().all(|(_, en)| *en));
        assert_eq!(engine.stats().throttled_pids, 2);

        // t=35s: WeChat 切回前台，立即恢复正常调度
        actions.clear();
        engine.evaluate_with(
            t0 + std::time::Duration::from_secs(35),
            &procs,
            Some(1001),
            |pid, _, en| {
                actions.push((pid, en));
                Ok(())
            },
        );
        assert_eq!(actions.len(), 2);
        assert!(actions.iter().all(|(_, en)| !*en));
        assert_eq!(engine.stats().throttled_pids, 0);
    }

    #[test]
    fn test_auto_eco_engine_restores_when_disabled() {
        let cfg = AutoEcoConfig {
            enabled: true,
            background_delay_secs: 5,
            apps: vec!["discord.exe".into()],
        };
        let mut engine = AutoEcoEngine::new(cfg);
        let t0 = std::time::Instant::now();
        let procs = [(3001, "discord.exe"), (4000, "code.exe")];

        engine.evaluate_with(t0, &procs, Some(4000), |_, _, _| Ok(()));
        engine.evaluate_with(
            t0 + std::time::Duration::from_secs(6),
            &procs,
            Some(4000),
            |_, _, _| Ok(()),
        );
        assert_eq!(engine.stats().throttled_pids, 1);

        engine.update_config(AutoEcoConfig {
            enabled: false,
            background_delay_secs: 5,
            apps: vec!["discord.exe".into()],
        });
        let mut restored = Vec::new();
        engine.evaluate_with(
            t0 + std::time::Duration::from_secs(8),
            &procs,
            Some(4000),
            |pid, _, en| {
                restored.push((pid, en));
                Ok(())
            },
        );
        assert_eq!(restored, vec![(3001, false)]);
        assert_eq!(engine.stats().throttled_pids, 0);
    }

    #[test]
    fn test_auto_power_switcher_transitions_only_on_change() {
        let mut switcher = AutoPowerSwitcher::new(AutoPowerConfig {
            enabled: true,
            on_battery_plan: PowerPlanKind::PowerSaver,
            on_ac_plan: PowerPlanKind::HighPerformance,
        });
        let mut applied = Vec::new();
        let ac = PowerStatus {
            on_ac_power: Some(true),
            battery_pct: Some(85),
            is_charging: true,
            has_battery: true,
        };
        let batt = PowerStatus {
            on_ac_power: Some(false),
            battery_pct: Some(80),
            is_charging: false,
            has_battery: true,
        };

        // 首次识别为插电 -> 切高性能
        assert_eq!(
            switcher.evaluate_with(&ac, |k| {
                applied.push(k);
                Ok(())
            }),
            Some(PowerPlanKind::HighPerformance)
        );
        // 持续插电 -> 不重复触发
        assert_eq!(
            switcher.evaluate_with(&ac, |k| {
                applied.push(k);
                Ok(())
            }),
            None
        );
        // 拔电切电池 -> 切节能
        assert_eq!(
            switcher.evaluate_with(&batt, |k| {
                applied.push(k);
                Ok(())
            }),
            Some(PowerPlanKind::PowerSaver)
        );
        assert_eq!(
            applied,
            vec![PowerPlanKind::HighPerformance, PowerPlanKind::PowerSaver]
        );
    }

    #[test]
    fn test_auto_power_switcher_disabled_is_noop() {
        let mut switcher = AutoPowerSwitcher::new(AutoPowerConfig::default());
        let ac = PowerStatus {
            on_ac_power: Some(true),
            battery_pct: Some(100),
            is_charging: false,
            has_battery: true,
        };
        let mut called = false;
        assert_eq!(
            switcher.evaluate_with(&ac, |_| {
                called = true;
                Ok(())
            }),
            None
        );
        assert!(!called);
    }
}
