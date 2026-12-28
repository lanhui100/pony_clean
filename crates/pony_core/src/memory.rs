//! 深度内存诊断、定向工作集释放与自动内存守护。
//!
//! - **诊断**：Windows 侧通过 `GlobalMemoryStatusEx` + `GetPerformanceInfo` 零子进程采集
//!   物理内存、提交内存（Commit Charge）、系统缓存与内核分页/非分页池，并输出压力等级。
//! - **释放**：对非关键进程调用 `EmptyWorkingSet` 释放物理内存工作集，支持前台窗口保护、
//!   最小内存门槛、自定义白名单以及单进程 / 同名应用组定向释放。
//! - **自动守护**：[`AutoMemoryGuard`] 在后台监控循环中连续 2 周期超阈值且满足冷却期后
//!   自动触发带前台保护的整理，防止 Windows 笔记本长期处于 90%+ 内存高压状态。

use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use sysinfo::{Pid, System};

/// 自动内存守护连续超阈值触发周期数（防瞬时毛刺）
pub const AUTO_GUARD_CONSECUTIVE_CYCLES: u32 = 2;

/// 内存压力等级
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MemoryPressure {
    /// 正常（物理 <70% 且 Commit <75%）
    #[default]
    Normal,
    /// 偏高（物理 70–82% 或 Commit 75–85%）
    Elevated,
    /// 紧张（物理 82–90% 或 Commit 85–92%）
    High,
    /// 危急（物理 ≥90% 或 Commit ≥92%）
    Critical,
}

impl MemoryPressure {
    /// 按物理内存与提交内存占比判定当前内存压力等级
    pub fn classify(physical_used_pct: f32, commit_used_pct: f32) -> Self {
        if physical_used_pct >= 90.0 || commit_used_pct >= 92.0 {
            Self::Critical
        } else if physical_used_pct >= 82.0 || commit_used_pct >= 85.0 {
            Self::High
        } else if physical_used_pct >= 70.0 || commit_used_pct >= 75.0 {
            Self::Elevated
        } else {
            Self::Normal
        }
    }
}

/// 深度内存分解快照（单位均为 MB）
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct MemoryBreakdown {
    pub physical_used_mb: f64,
    pub physical_available_mb: f64,
    pub physical_total_mb: f64,
    pub physical_used_pct: f32,
    /// 提交内存（Commit Charge：物理内存 + 分页文件已承诺量）
    pub commit_used_mb: f64,
    pub commit_limit_mb: f64,
    pub commit_used_pct: f32,
    /// 分页文件 / Swap 占用
    pub swap_used_mb: f64,
    pub swap_total_mb: f64,
    /// 系统缓存（Standby / File Cache）
    pub system_cache_mb: f64,
    /// 内核分页池
    pub kernel_paged_mb: f64,
    /// 内核非分页池
    pub kernel_nonpaged_mb: f64,
    /// 综合内存压力等级
    pub pressure: MemoryPressure,
}

fn default_guard_enabled() -> bool {
    true
}

fn default_guard_threshold_pct() -> u8 {
    85
}

fn default_guard_cooldown_secs() -> u64 {
    180
}

fn default_guard_exclude_foreground() -> bool {
    true
}

fn default_guard_min_process_mb() -> u64 {
    50
}

/// 自动内存守护配置（持久化在 `PonyConfig.memory_guard`）
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryGuardConfig {
    /// 是否启用自动内存守护（默认 true）
    #[serde(default = "default_guard_enabled")]
    pub enabled: bool,
    /// 触发自动整理的物理内存占用阈值（%，范围 65..=98，默认 85）
    #[serde(default = "default_guard_threshold_pct")]
    pub threshold_pct: u8,
    /// 两次自动整理之间的最小冷却时长（秒，范围 30..=3600，默认 180）
    #[serde(default = "default_guard_cooldown_secs")]
    pub cooldown_secs: u64,
    /// 跳过当前前台活动窗口对应进程（默认 true，避免打断正在使用的应用）
    #[serde(default = "default_guard_exclude_foreground")]
    pub exclude_foreground: bool,
    /// 仅整理物理内存 ≥ 该门槛的进程（MB，范围 0..=2048，默认 50）
    #[serde(default = "default_guard_min_process_mb")]
    pub min_process_mb: u64,
    /// 永不自动整理的进程名白名单（不区分大小写，如 `obs64.exe`）
    #[serde(default)]
    pub whitelist: Vec<String>,
}

impl Default for MemoryGuardConfig {
    fn default() -> Self {
        Self {
            enabled: default_guard_enabled(),
            threshold_pct: default_guard_threshold_pct(),
            cooldown_secs: default_guard_cooldown_secs(),
            exclude_foreground: default_guard_exclude_foreground(),
            min_process_mb: default_guard_min_process_mb(),
            whitelist: Vec::new(),
        }
    }
}

impl MemoryGuardConfig {
    /// 钳制边界值并清理空白白名单条目，防止手改配置文件异常值
    pub fn sanitized(&self) -> Self {
        Self {
            enabled: self.enabled,
            threshold_pct: self.threshold_pct.clamp(65, 98),
            cooldown_secs: self.cooldown_secs.clamp(30, 3600),
            exclude_foreground: self.exclude_foreground,
            min_process_mb: self.min_process_mb.clamp(0, 2048),
            whitelist: self
                .whitelist
                .iter()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect(),
        }
    }

    /// 转换为执行期 [`TrimOptions`]
    pub fn to_trim_options(&self) -> TrimOptions {
        let cfg = self.sanitized();
        TrimOptions {
            exclude_foreground: cfg.exclude_foreground,
            min_process_mb: cfg.min_process_mb,
            whitelist: cfg.whitelist,
        }
    }
}

/// 工作集整理选项
#[derive(Clone, Debug, Default)]
pub struct TrimOptions {
    /// 是否跳过前台活动窗口对应 PID
    pub exclude_foreground: bool,
    /// 仅整理内存 ≥ `min_process_mb` 的进程（0 表示不限）
    pub min_process_mb: u64,
    /// 进程名白名单（不区分大小写）
    pub whitelist: Vec<String>,
}

/// 自动内存守护运行态统计（随 `SystemSummary` 上报给前端）
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct AutoTrimStats {
    pub enabled: bool,
    pub threshold_pct: u8,
    pub trigger_count: u64,
    pub total_freed_mb: f64,
    pub last_freed_mb: f64,
    #[serde(default)]
    pub last_triggered_epoch_secs: Option<u64>,
}

/// 自动内存守护状态机（内置于 `monitor` 后台线程）
#[derive(Clone, Debug)]
pub struct AutoMemoryGuard {
    config: MemoryGuardConfig,
    high_streak: u32,
    last_trim_at: Option<Instant>,
    stats: AutoTrimStats,
}

impl AutoMemoryGuard {
    /// 使用指定配置构造自动内存守护器
    pub fn new(config: MemoryGuardConfig) -> Self {
        let cfg = config.sanitized();
        let stats = AutoTrimStats {
            enabled: cfg.enabled,
            threshold_pct: cfg.threshold_pct,
            ..AutoTrimStats::default()
        };
        Self {
            config: cfg,
            high_streak: 0,
            last_trim_at: None,
            stats,
        }
    }

    /// 热更新守护配置（保留已累计的释放统计与冷却记录）
    pub fn update_config(&mut self, config: MemoryGuardConfig) {
        let cfg = config.sanitized();
        self.stats.enabled = cfg.enabled;
        self.stats.threshold_pct = cfg.threshold_pct;
        if !cfg.enabled {
            self.high_streak = 0;
        }
        self.config = cfg;
    }

    /// 获取当前守护配置
    pub fn config(&self) -> &MemoryGuardConfig {
        &self.config
    }

    /// 获取当前自动守护遥测统计
    pub fn stats(&self) -> AutoTrimStats {
        self.stats.clone()
    }

    /// 评估当前周期内存占比是否应触发自动整理（可注入时间戳，便于确定性单测）
    pub fn should_trigger_at(&mut self, mem_used_pct: f32, now: Instant) -> bool {
        if !self.config.enabled || !mem_used_pct.is_finite() {
            self.high_streak = 0;
            return false;
        }
        if mem_used_pct < f32::from(self.config.threshold_pct) {
            self.high_streak = 0;
            return false;
        }
        if let Some(last) = self.last_trim_at
            && now.saturating_duration_since(last) < Duration::from_secs(self.config.cooldown_secs)
        {
            return false;
        }
        self.high_streak = self.high_streak.saturating_add(1);
        self.high_streak >= AUTO_GUARD_CONSECUTIVE_CYCLES
    }

    /// 记录一次自动整理完成
    pub fn record_trim_at(&mut self, freed_mb: f64, now: Instant, epoch_secs: u64) {
        let clean_freed = if freed_mb.is_finite() && freed_mb > 0.0 {
            freed_mb
        } else {
            0.0
        };
        self.high_streak = 0;
        self.last_trim_at = Some(now);
        self.stats.trigger_count = self.stats.trigger_count.saturating_add(1);
        self.stats.last_freed_mb = clean_freed;
        self.stats.total_freed_mb += clean_freed;
        self.stats.last_triggered_epoch_secs = Some(epoch_secs);
    }

    /// 若满足触发条件则在当前 `System` 上执行一次自动整理，返回整理结果
    pub fn maybe_run(&mut self, system: &mut System, mem_used_pct: f32) -> Option<TrimResult> {
        let now = Instant::now();
        if !self.should_trigger_at(mem_used_pct, now) {
            return None;
        }
        let opts = self.config.to_trim_options();
        let res = trim_with_options(system, &opts);
        let epoch_secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        self.record_trim_at(res.freed_mb, now, epoch_secs);
        Some(res)
    }
}

/// 内存整理结果
#[derive(Clone, Debug, Default, Serialize)]
pub struct TrimResult {
    pub attempted: usize,
    pub success: usize,
    pub failed: usize,
    pub skipped: usize,
    /// 整理前后系统物理内存使用差值（MB，负值钳制为 0）
    pub freed_mb: f64,
}

/// 系统关键进程 PID（System Idle 0 / System 4 / Registry 8 等），跳过整理
fn is_critical_pid(pid: u32) -> bool {
    pid <= 8
}

/// 判断进程名是否在白名单内（不区分大小写，自动兼容带或不带 `.exe` 后缀）
fn matches_name_list(name: &str, list: &[String]) -> bool {
    let lower = name.trim().to_ascii_lowercase();
    let lower_stem = lower.strip_suffix(".exe").unwrap_or(&lower);
    list.iter().any(|entry| {
        let target = entry.trim().to_ascii_lowercase();
        if target.is_empty() {
            return false;
        }
        let target_stem = target.strip_suffix(".exe").unwrap_or(&target);
        lower == target || lower_stem == target_stem
    })
}

/// 获取当前前台焦点窗口对应的进程 PID（Windows 原生 API，非 Windows 返回 `None`）
#[cfg(target_os = "windows")]
pub fn get_foreground_pid() -> Option<u32> {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetForegroundWindow() -> isize;
        fn GetWindowThreadProcessId(hwnd: isize, lpdw_process_id: *mut u32) -> u32;
    }
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd == 0 {
            return None;
        }
        let mut pid: u32 = 0;
        let _ = GetWindowThreadProcessId(hwnd, &mut pid);
        if pid > 0 { Some(pid) } else { None }
    }
}

/// 非 Windows 平台占位：返回 `None`
#[cfg(not(target_os = "windows"))]
pub fn get_foreground_pid() -> Option<u32> {
    None
}

/// 采集深度内存分解信息（Windows 走 `GlobalMemoryStatusEx` + `GetPerformanceInfo`，非 Windows 走 `sysinfo`）
pub fn collect_memory_breakdown(system: &System) -> MemoryBreakdown {
    const MB: f64 = 1024.0 * 1024.0;
    let swap_used_mb = system.used_swap() as f64 / MB;
    let swap_total_mb = system.total_swap() as f64 / MB;

    #[cfg(target_os = "windows")]
    {
        if let Some(mut breakdown) = collect_windows_memory_breakdown(swap_used_mb, swap_total_mb) {
            breakdown.pressure =
                MemoryPressure::classify(breakdown.physical_used_pct, breakdown.commit_used_pct);
            return breakdown;
        }
    }

    let physical_total_mb = system.total_memory() as f64 / MB;
    let physical_used_mb = system.used_memory() as f64 / MB;
    let physical_available_mb = (physical_total_mb - physical_used_mb).max(0.0);
    let physical_used_pct = if physical_total_mb > 0.0 {
        ((physical_used_mb / physical_total_mb) * 100.0).clamp(0.0, 100.0) as f32
    } else {
        0.0
    };
    let commit_used_mb = physical_used_mb + swap_used_mb;
    let commit_limit_mb = physical_total_mb + swap_total_mb;
    let commit_used_pct = if commit_limit_mb > 0.0 {
        ((commit_used_mb / commit_limit_mb) * 100.0).clamp(0.0, 100.0) as f32
    } else {
        0.0
    };
    let pressure = MemoryPressure::classify(physical_used_pct, commit_used_pct);

    MemoryBreakdown {
        physical_used_mb,
        physical_available_mb,
        physical_total_mb,
        physical_used_pct,
        commit_used_mb,
        commit_limit_mb,
        commit_used_pct,
        swap_used_mb,
        swap_total_mb,
        system_cache_mb: 0.0,
        kernel_paged_mb: 0.0,
        kernel_nonpaged_mb: 0.0,
        pressure,
    }
}

#[cfg(target_os = "windows")]
fn collect_windows_memory_breakdown(
    swap_used_mb: f64,
    swap_total_mb: f64,
) -> Option<MemoryBreakdown> {
    const MB: f64 = 1024.0 * 1024.0;

    #[repr(C)]
    struct MemoryStatusEx {
        dw_length: u32,
        dw_memory_load: u32,
        ull_total_phys: u64,
        ull_avail_phys: u64,
        ull_total_page_file: u64,
        ull_avail_page_file: u64,
        ull_total_virtual: u64,
        ull_avail_virtual: u64,
        ull_avail_extended_virtual: u64,
    }

    #[repr(C)]
    struct PerformanceInformation {
        cb: u32,
        commit_total: usize,
        commit_limit: usize,
        commit_peak: usize,
        physical_total: usize,
        physical_available: usize,
        system_cache: usize,
        kernel_total: usize,
        kernel_paged: usize,
        kernel_nonpaged: usize,
        page_size: usize,
        handle_count: u32,
        process_count: u32,
        thread_count: u32,
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GlobalMemoryStatusEx(lp_buffer: *mut MemoryStatusEx) -> i32;
    }

    #[link(name = "psapi")]
    unsafe extern "system" {
        fn GetPerformanceInfo(
            p_performance_information: *mut PerformanceInformation,
            cb: u32,
        ) -> i32;
    }

    let mut mem_status = MemoryStatusEx {
        dw_length: std::mem::size_of::<MemoryStatusEx>() as u32,
        dw_memory_load: 0,
        ull_total_phys: 0,
        ull_avail_phys: 0,
        ull_total_page_file: 0,
        ull_avail_page_file: 0,
        ull_total_virtual: 0,
        ull_avail_virtual: 0,
        ull_avail_extended_virtual: 0,
    };

    let status_ok = unsafe { GlobalMemoryStatusEx(&mut mem_status) } != 0;
    if !status_ok || mem_status.ull_total_phys == 0 {
        return None;
    }

    let physical_total_mb = mem_status.ull_total_phys as f64 / MB;
    let physical_available_mb = mem_status.ull_avail_phys as f64 / MB;
    let physical_used_mb = (physical_total_mb - physical_available_mb).max(0.0);
    let physical_used_pct =
        ((physical_used_mb / physical_total_mb) * 100.0).clamp(0.0, 100.0) as f32;

    let mut commit_used_mb = mem_status
        .ull_total_page_file
        .saturating_sub(mem_status.ull_avail_page_file) as f64
        / MB;
    let mut commit_limit_mb = mem_status.ull_total_page_file as f64 / MB;
    let mut system_cache_mb = 0.0;
    let mut kernel_paged_mb = 0.0;
    let mut kernel_nonpaged_mb = 0.0;

    let mut perf = PerformanceInformation {
        cb: std::mem::size_of::<PerformanceInformation>() as u32,
        commit_total: 0,
        commit_limit: 0,
        commit_peak: 0,
        physical_total: 0,
        physical_available: 0,
        system_cache: 0,
        kernel_total: 0,
        kernel_paged: 0,
        kernel_nonpaged: 0,
        page_size: 0,
        handle_count: 0,
        process_count: 0,
        thread_count: 0,
    };

    if unsafe { GetPerformanceInfo(&mut perf, perf.cb) } != 0 && perf.page_size > 0 {
        let page_bytes = perf.page_size as f64;
        if perf.commit_limit > 0 {
            commit_used_mb = (perf.commit_total as f64 * page_bytes) / MB;
            commit_limit_mb = (perf.commit_limit as f64 * page_bytes) / MB;
        }
        system_cache_mb = (perf.system_cache as f64 * page_bytes) / MB;
        kernel_paged_mb = (perf.kernel_paged as f64 * page_bytes) / MB;
        kernel_nonpaged_mb = (perf.kernel_nonpaged as f64 * page_bytes) / MB;
    }

    let commit_used_pct = if commit_limit_mb > 0.0 {
        ((commit_used_mb / commit_limit_mb) * 100.0).clamp(0.0, 100.0) as f32
    } else {
        0.0
    };

    Some(MemoryBreakdown {
        physical_used_mb,
        physical_available_mb,
        physical_total_mb,
        physical_used_pct,
        commit_used_mb,
        commit_limit_mb,
        commit_used_pct,
        swap_used_mb,
        swap_total_mb,
        system_cache_mb,
        kernel_paged_mb,
        kernel_nonpaged_mb,
        pressure: MemoryPressure::Normal,
    })
}

/// 判断进程是否应跳过（系统关键进程 / 当前进程 / 会话 0 系统服务 / 前台窗口 / 门槛 / 白名单）
fn should_skip_with_options(
    system: &System,
    pid: u32,
    opts: &TrimOptions,
    foreground_pid: Option<u32>,
) -> bool {
    if is_critical_pid(pid) || pid == std::process::id() {
        return true;
    }
    if opts.exclude_foreground && foreground_pid == Some(pid) {
        return true;
    }
    if let Some(p) = system.process(Pid::from_u32(pid)) {
        // 会话 0 为系统服务会话，整理无收益且大概率无权限
        if p.session_id().is_some_and(|sid| sid.as_u32() == 0) {
            return true;
        }
        if opts.min_process_mb > 0 {
            let proc_mb = p.memory() / (1024 * 1024);
            if proc_mb < opts.min_process_mb {
                return true;
            }
        }
        if !opts.whitelist.is_empty() && matches_name_list(p.name(), &opts.whitelist) {
            return true;
        }
    }
    false
}

/// 对单个进程调用 `EmptyWorkingSet` 释放工作集
#[cfg(target_os = "windows")]
fn trim_process(pid: u32) -> Result<(), String> {
    use windows::Win32::System::ProcessStatus::EmptyWorkingSet;
    use windows::Win32::System::Threading::{
        OpenProcess, PROCESS_QUERY_INFORMATION, PROCESS_SET_QUOTA,
    };

    let access = PROCESS_QUERY_INFORMATION | PROCESS_SET_QUOTA;
    let handle = unsafe { OpenProcess(access, false, pid) };
    if handle.is_err() {
        return Err(format!("无法打开进程 {pid}"));
    }
    let handle = handle.unwrap();
    let result = unsafe { EmptyWorkingSet(handle) };
    let _ = unsafe { windows::Win32::Foundation::CloseHandle(handle) };
    result.map_err(|e| format!("EmptyWorkingSet 失败 {pid}: {e}"))
}

#[cfg(not(target_os = "windows"))]
fn trim_process(pid: u32) -> Result<(), String> {
    let _ = pid;
    Err("内存整理仅支持 Windows".into())
}

/// 按选项整理非关键进程的工作集，返回整理统计
pub fn trim_with_options(system: &mut System, opts: &TrimOptions) -> TrimResult {
    let before = system.used_memory();
    let mut result = TrimResult::default();
    let fg_pid = if opts.exclude_foreground {
        get_foreground_pid()
    } else {
        None
    };

    let pids: Vec<u32> = system.processes().keys().map(|p| p.as_u32()).collect();
    for pid in pids {
        if should_skip_with_options(system, pid, opts, fg_pid) {
            result.skipped += 1;
            continue;
        }
        result.attempted += 1;
        match trim_process(pid) {
            Ok(()) => result.success += 1,
            Err(_) => result.failed += 1,
        }
    }

    system.refresh_memory();
    let after = system.used_memory();
    result.freed_mb = before.saturating_sub(after) as f64 / (1024.0 * 1024.0);
    result
}

/// 整理所有非关键进程的工作集，返回整理统计
pub fn trim_all(system: &mut System) -> TrimResult {
    trim_with_options(system, &TrimOptions::default())
}

/// 定向整理单个进程的工作集
pub fn trim_single_process(system: &mut System, pid: u32) -> Result<TrimResult, String> {
    if is_critical_pid(pid) || pid == std::process::id() {
        return Err(format!("进程 {pid} 为受保护进程，已跳过整理"));
    }
    let before = system.used_memory();
    let mut result = TrimResult {
        attempted: 1,
        ..TrimResult::default()
    };
    trim_process(pid)?;
    result.success = 1;
    system.refresh_memory();
    let after = system.used_memory();
    result.freed_mb = before.saturating_sub(after) as f64 / (1024.0 * 1024.0);
    Ok(result)
}

/// 定向整理同名应用组（如所有 `chrome.exe` / `msedge.exe` / `Code.exe` 子进程）的工作集
pub fn trim_processes_by_name(system: &mut System, target_name: &str) -> TrimResult {
    let target_lower = target_name.trim().to_ascii_lowercase();
    if target_lower.is_empty() {
        return TrimResult::default();
    }
    let before = system.used_memory();
    let mut result = TrimResult::default();

    let pids: Vec<u32> = system
        .processes()
        .iter()
        .filter(|(_, p)| p.name().to_ascii_lowercase() == target_lower)
        .map(|(pid, _)| pid.as_u32())
        .collect();

    for pid in pids {
        if is_critical_pid(pid) || pid == std::process::id() {
            result.skipped += 1;
            continue;
        }
        result.attempted += 1;
        match trim_process(pid) {
            Ok(()) => result.success += 1,
            Err(_) => result.failed += 1,
        }
    }

    system.refresh_memory();
    let after = system.used_memory();
    result.freed_mb = before.saturating_sub(after) as f64 / (1024.0 * 1024.0);
    result
}

/// 查询单个进程的私有提交内存（Private Bytes，单位 MB）
///
/// Windows 下通过 `GetProcessMemoryInfo` 读取 `PROCESS_MEMORY_COUNTERS_EX.PrivateUsage`，
/// 反映进程独占提交内存（相较于工作集更能定位真正耗尽 Commit Limit 的元凶）；
/// 非 Windows 平台或权限不足时返回 `None`。
#[cfg(target_os = "windows")]
pub fn query_process_private_mb(pid: u32) -> Option<f64> {
    if is_critical_pid(pid) {
        return None;
    }
    const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
    const MB: f64 = 1024.0 * 1024.0;

    #[repr(C)]
    struct ProcessMemoryCountersEx {
        cb: u32,
        page_fault_count: u32,
        peak_working_set_size: usize,
        working_set_size: usize,
        quota_peak_paged_pool_usage: usize,
        quota_paged_pool_usage: usize,
        quota_peak_non_paged_pool_usage: usize,
        quota_non_paged_pool_usage: usize,
        pagefile_usage: usize,
        peak_pagefile_usage: usize,
        private_usage: usize,
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn OpenProcess(dw_desired_access: u32, b_inherit_handle: i32, dw_process_id: u32) -> isize;
        fn CloseHandle(h_object: isize) -> i32;
    }

    #[link(name = "psapi")]
    unsafe extern "system" {
        fn GetProcessMemoryInfo(
            process: isize,
            ppsmem_counters: *mut ProcessMemoryCountersEx,
            cb: u32,
        ) -> i32;
    }

    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle == 0 {
            return None;
        }
        let mut counters = ProcessMemoryCountersEx {
            cb: std::mem::size_of::<ProcessMemoryCountersEx>() as u32,
            page_fault_count: 0,
            peak_working_set_size: 0,
            working_set_size: 0,
            quota_peak_paged_pool_usage: 0,
            quota_paged_pool_usage: 0,
            quota_peak_non_paged_pool_usage: 0,
            quota_non_paged_pool_usage: 0,
            pagefile_usage: 0,
            peak_pagefile_usage: 0,
            private_usage: 0,
        };
        let ok = GetProcessMemoryInfo(handle, &mut counters, counters.cb) != 0;
        let _ = CloseHandle(handle);
        if ok && counters.private_usage > 0 {
            Some(counters.private_usage as f64 / MB)
        } else {
            None
        }
    }
}

/// 非 Windows 平台占位：返回 `None`
#[cfg(not(target_os = "windows"))]
pub fn query_process_private_mb(pid: u32) -> Option<f64> {
    let _ = pid;
    None
}

/// 温和裁剪当前进程自身的工作集，降低面板隐藏静默期的物理内存常驻占用
#[cfg(target_os = "windows")]
pub fn trim_self_working_set() -> bool {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentProcess() -> isize;
    }
    #[link(name = "psapi")]
    unsafe extern "system" {
        fn EmptyWorkingSet(h_process: isize) -> i32;
    }
    unsafe { EmptyWorkingSet(GetCurrentProcess()) != 0 }
}

/// 非 Windows 平台占位：返回 `false`
#[cfg(not(target_os = "windows"))]
pub fn trim_self_working_set() -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_critical_pid_skip() {
        assert!(is_critical_pid(0));
        assert!(is_critical_pid(4));
        assert!(is_critical_pid(8));
        assert!(!is_critical_pid(9));
        assert!(!is_critical_pid(1234));
    }

    #[test]
    fn test_should_skip_self() {
        let system = sysinfo::System::new();
        assert!(should_skip_with_options(
            &system,
            std::process::id(),
            &TrimOptions::default(),
            None
        ));
    }

    #[test]
    fn test_should_skip_foreground_pid() {
        let system = sysinfo::System::new();
        let opts = TrimOptions {
            exclude_foreground: true,
            ..TrimOptions::default()
        };
        assert!(should_skip_with_options(&system, 4321, &opts, Some(4321)));
        assert!(!should_skip_with_options(&system, 4321, &opts, Some(9999)));
    }

    #[test]
    fn test_should_skip_missing_pid() {
        // 不存在的 PID 不应被跳过（会走 OpenProcess 失败路径）
        let system = sysinfo::System::new();
        assert!(!should_skip_with_options(
            &system,
            999_999,
            &TrimOptions::default(),
            None
        ));
    }

    #[test]
    fn test_memory_pressure_classification() {
        assert_eq!(MemoryPressure::classify(45.0, 50.0), MemoryPressure::Normal);
        assert_eq!(
            MemoryPressure::classify(72.0, 60.0),
            MemoryPressure::Elevated
        );
        assert_eq!(
            MemoryPressure::classify(65.0, 78.0),
            MemoryPressure::Elevated
        );
        assert_eq!(MemoryPressure::classify(84.0, 70.0), MemoryPressure::High);
        assert_eq!(MemoryPressure::classify(75.0, 88.0), MemoryPressure::High);
        assert_eq!(
            MemoryPressure::classify(91.0, 70.0),
            MemoryPressure::Critical
        );
        assert_eq!(
            MemoryPressure::classify(80.0, 93.0),
            MemoryPressure::Critical
        );
    }

    #[test]
    fn test_memory_guard_config_sanitized_clamps() {
        let raw = MemoryGuardConfig {
            enabled: true,
            threshold_pct: 10,
            cooldown_secs: 5,
            exclude_foreground: true,
            min_process_mb: 99_999,
            whitelist: vec!["  chrome.exe ".into(), "".into(), "   ".into()],
        };
        let s = raw.sanitized();
        assert_eq!(s.threshold_pct, 65);
        assert_eq!(s.cooldown_secs, 30);
        assert_eq!(s.min_process_mb, 2048);
        assert_eq!(s.whitelist, vec!["chrome.exe"]);
    }

    #[test]
    fn test_auto_memory_guard_streak_and_cooldown() {
        let cfg = MemoryGuardConfig {
            enabled: true,
            threshold_pct: 85,
            cooldown_secs: 180,
            exclude_foreground: true,
            min_process_mb: 50,
            whitelist: vec![],
        };
        let mut guard = AutoMemoryGuard::new(cfg);
        let t0 = Instant::now();

        // 第 1 次超阈值：仅累积 streak，不触发
        assert!(!guard.should_trigger_at(88.0, t0));
        // 中途回落：重置 streak
        assert!(!guard.should_trigger_at(80.0, t0 + Duration::from_secs(2)));
        // 再次连续 2 次超阈值：第 2 次触发
        assert!(!guard.should_trigger_at(90.0, t0 + Duration::from_secs(4)));
        assert!(guard.should_trigger_at(91.0, t0 + Duration::from_secs(6)));

        guard.record_trim_at(512.5, t0 + Duration::from_secs(6), 1_700_000_000);
        assert_eq!(guard.stats().trigger_count, 1);
        assert!((guard.stats().total_freed_mb - 512.5).abs() < 0.01);

        // 冷却期内即使 95% 也不触发
        assert!(!guard.should_trigger_at(95.0, t0 + Duration::from_secs(100)));
        assert!(!guard.should_trigger_at(95.0, t0 + Duration::from_secs(150)));

        // 冷却期结束后需再次连续 2 周期触发
        assert!(!guard.should_trigger_at(92.0, t0 + Duration::from_secs(190)));
        assert!(guard.should_trigger_at(93.0, t0 + Duration::from_secs(192)));
    }

    #[test]
    fn test_matches_name_list_case_and_exe_insensitive() {
        let list = vec!["OBS64.exe".to_string(), "code".to_string()];
        assert!(matches_name_list("obs64.exe", &list));
        assert!(matches_name_list("obs64", &list));
        assert!(matches_name_list("Code.exe", &list));
        assert!(!matches_name_list("chrome.exe", &list));
    }

    #[test]
    fn test_collect_memory_breakdown_basic() {
        let mut sys = System::new();
        sys.refresh_memory();
        let b = collect_memory_breakdown(&sys);
        assert!(b.physical_total_mb >= 0.0);
        assert!(b.physical_used_pct >= 0.0 && b.physical_used_pct <= 100.0);
    }

    #[test]
    fn test_trim_single_process_rejects_critical_and_self() {
        let mut sys = System::new();
        assert!(trim_single_process(&mut sys, 0).is_err());
        assert!(trim_single_process(&mut sys, 4).is_err());
        assert!(trim_single_process(&mut sys, std::process::id()).is_err());
    }
}
