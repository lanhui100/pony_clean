use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use std::fmt;
use std::sync::{Arc, RwLock, mpsc};
use std::thread;
use std::time::{Duration, Instant};
use sysinfo::Disks;
use sysinfo::Pid;
use sysinfo::System;
use tokio::sync::oneshot;

/// 环形历史缓冲区默认容量（30 个采样点，约 60–90 秒趋势）
pub const HISTORY_CAPACITY: usize = 30;

/// 告警连续超阈值触发周期数（SPEC-039 §3）
pub const DEFAULT_ALERT_CONSECUTIVE_CYCLES: u32 = 3;

/// 告警「忽略」后的冷却时长（30 分钟，SPEC-039 §3）
pub const DEFAULT_ALERT_COOLDOWN: Duration = Duration::from_secs(30 * 60);

/// 磁盘 I/O 差分采样最小时间地板（防命令打断 recv_timeout 导致瞬时尖峰）
const MIN_DISK_SAMPLE_INTERVAL: Duration = Duration::from_millis(250);

/// 固定容量环形历史缓冲区（先进先出，最旧在前、最新在后）
#[derive(Clone, Debug)]
pub struct RingBuffer<T, const N: usize> {
    buf: VecDeque<T>,
}

impl<T, const N: usize> Default for RingBuffer<T, N> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T, const N: usize> RingBuffer<T, N> {
    pub fn new() -> Self {
        Self {
            buf: VecDeque::with_capacity(N),
        }
    }

    pub fn push(&mut self, value: T) {
        if N == 0 {
            return;
        }
        if self.buf.len() == N {
            self.buf.pop_front();
        }
        self.buf.push_back(value);
    }

    pub fn len(&self) -> usize {
        self.buf.len()
    }

    pub fn is_empty(&self) -> bool {
        self.buf.is_empty()
    }

    pub const fn capacity(&self) -> usize {
        N
    }

    pub fn clear(&mut self) {
        self.buf.clear();
    }
}

impl<T: Clone, const N: usize> RingBuffer<T, N> {
    pub fn to_vec(&self) -> Vec<T> {
        self.buf.iter().cloned().collect()
    }
}

/// 进程级磁盘 I/O 累积基线记录
#[derive(Clone, Debug)]
struct DiskIoBaseline {
    name: String,
    total_read_bytes: u64,
    total_written_bytes: u64,
}

/// 进程磁盘 I/O 速率采样器（按采样周期差分计算，防进程重启/PID 复用/计数回绕溢出）
#[derive(Debug, Default)]
pub struct DiskIoSampler {
    last_sample: Option<Instant>,
    baselines: HashMap<u32, DiskIoBaseline>,
    last_rates: HashMap<u32, (u64, u64)>,
}

impl DiskIoSampler {
    pub fn new() -> Self {
        Self::default()
    }

    /// 计算单个进程的磁盘读写速率（B/s），防计数重置/回绕溢出
    pub fn compute_rate_bps(prev_total: u64, curr_total: u64, elapsed: Duration) -> u64 {
        let nanos = elapsed.as_nanos();
        if nanos == 0 {
            return 0;
        }
        let delta = curr_total.saturating_sub(prev_total);
        if delta == 0 {
            return 0;
        }
        let bps = (u128::from(delta) * 1_000_000_000u128) / nanos;
        u64::try_from(bps).unwrap_or(u64::MAX)
    }

    /// 基于给定时间戳与进程累积读写快照批量计算本周期的 `(read_bps, write_bps)`
    ///
    /// 返回 `(进程级映射, 系统总读 B/s, 系统总写 B/s)`。
    /// - 首次见到的 PID 或同名校验不一致（PID 复用）仅记录基线，返回 `(0, 0)`；
    /// - 采样间隔不足 [`MIN_DISK_SAMPLE_INTERVAL`] 时沿用上次速率，不更新基线；
    /// - 已退出的 PID 自动清理，避免长时间运行内存泄漏。
    pub fn sample_at(
        &mut self,
        now: Instant,
        entries: &[(u32, String, u64, u64)],
    ) -> (HashMap<u32, (u64, u64)>, u64, u64) {
        let Some(prev_instant) = self.last_sample else {
            self.last_sample = Some(now);
            self.baselines.clear();
            for (pid, name, total_read, total_written) in entries {
                self.baselines.insert(
                    *pid,
                    DiskIoBaseline {
                        name: name.clone(),
                        total_read_bytes: *total_read,
                        total_written_bytes: *total_written,
                    },
                );
            }
            self.last_rates.clear();
            return (HashMap::new(), 0, 0);
        };

        let elapsed = now.saturating_duration_since(prev_instant);
        if elapsed < MIN_DISK_SAMPLE_INTERVAL {
            let mut total_r = 0u64;
            let mut total_w = 0u64;
            for (pid, _, _, _) in entries {
                if let Some(&(r, w)) = self.last_rates.get(pid) {
                    total_r = total_r.saturating_add(r);
                    total_w = total_w.saturating_add(w);
                }
            }
            return (self.last_rates.clone(), total_r, total_w);
        }

        let mut next_baselines = HashMap::with_capacity(entries.len());
        let mut rates = HashMap::with_capacity(entries.len());
        let mut total_read_bps = 0u64;
        let mut total_write_bps = 0u64;

        for (pid, name, curr_read, curr_written) in entries {
            let (read_bps, write_bps) = match self.baselines.get(pid) {
                Some(prev) if prev.name == *name => (
                    Self::compute_rate_bps(prev.total_read_bytes, *curr_read, elapsed),
                    Self::compute_rate_bps(prev.total_written_bytes, *curr_written, elapsed),
                ),
                // 新进程或 PID 被不同进程复用：以当前值为新基线，避免假尖峰
                _ => (0, 0),
            };

            total_read_bps = total_read_bps.saturating_add(read_bps);
            total_write_bps = total_write_bps.saturating_add(write_bps);
            rates.insert(*pid, (read_bps, write_bps));
            next_baselines.insert(
                *pid,
                DiskIoBaseline {
                    name: name.clone(),
                    total_read_bytes: *curr_read,
                    total_written_bytes: *curr_written,
                },
            );
        }

        self.last_sample = Some(now);
        self.baselines = next_baselines;
        self.last_rates = rates.clone();

        (rates, total_read_bps, total_write_bps)
    }

    /// 从 `sysinfo::System` 采样当前所有进程的磁盘 I/O 速率
    pub fn sample_system(&mut self, system: &System) -> (HashMap<u32, (u64, u64)>, u64, u64) {
        let entries: Vec<(u32, String, u64, u64)> = system
            .processes()
            .iter()
            .map(|(&pid, proc_info)| {
                let usage = proc_info.disk_usage();
                (
                    pid.as_u32(),
                    proc_info.name().to_string(),
                    usage.total_read_bytes,
                    usage.total_written_bytes,
                )
            })
            .collect();
        self.sample_at(Instant::now(), &entries)
    }
}

/// 告警连续周期防抖器（供灵动岛 `live-alert` 复用，SPEC-039 §3）
///
/// - 同一目标连续超出阈值 `required_cycles`（默认 3）个采样周期才返回 `true`；
/// - 任一周期回落到阈值以下立即清空连续计数，过滤瞬时毛刺；
/// - 调用 [`AlertDebouncer::dismiss`] 后在 `cooldown`（默认 30 分钟）内持续静默。
#[derive(Debug, Clone)]
pub struct AlertDebouncer {
    required_cycles: u32,
    cooldown: Duration,
    streaks: HashMap<String, u32>,
    dismissed_until: HashMap<String, Instant>,
}

impl Default for AlertDebouncer {
    fn default() -> Self {
        Self::new()
    }
}

impl AlertDebouncer {
    pub fn new() -> Self {
        Self::with_config(DEFAULT_ALERT_CONSECUTIVE_CYCLES, DEFAULT_ALERT_COOLDOWN)
    }

    pub fn with_config(required_cycles: u32, cooldown: Duration) -> Self {
        Self {
            required_cycles: required_cycles.max(1),
            cooldown,
            streaks: HashMap::new(),
            dismissed_until: HashMap::new(),
        }
    }

    /// 记录当前周期的阈值判定结果，返回是否应当触发告警
    pub fn record(&mut self, key: &str, exceeded: bool) -> bool {
        self.record_at(key, exceeded, Instant::now())
    }

    /// 可注入时间戳的 [`Self::record`]，便于确定性单元测试
    pub fn record_at(&mut self, key: &str, exceeded: bool, now: Instant) -> bool {
        if let Some(&until) = self.dismissed_until.get(key) {
            if now < until {
                self.streaks.remove(key);
                return false;
            }
            self.dismissed_until.remove(key);
        }

        if !exceeded {
            self.streaks.remove(key);
            return false;
        }

        let count = self.streaks.entry(key.to_string()).or_insert(0);
        *count = count.saturating_add(1);
        *count >= self.required_cycles
    }

    /// 用户点击「忽略」后进入冷却期（默认 30 分钟内不再触发）
    pub fn dismiss(&mut self, key: &str) {
        self.dismiss_at(key, Instant::now());
    }

    /// 可注入时间戳的 [`Self::dismiss`]
    pub fn dismiss_at(&mut self, key: &str, now: Instant) {
        self.streaks.remove(key);
        self.dismissed_until
            .insert(key.to_string(), now + self.cooldown);
    }

    /// 查询目标当前是否处于忽略冷却期内
    pub fn is_dismissed_at(&self, key: &str, now: Instant) -> bool {
        self.dismissed_until
            .get(key)
            .is_some_and(|&until| now < until)
    }

    /// 获取目标当前已累积的连续超阈值周期数
    pub fn streak(&self, key: &str) -> u32 {
        self.streaks.get(key).copied().unwrap_or(0)
    }

    /// 清理已过期的冷却记录
    pub fn prune_expired_at(&mut self, now: Instant) {
        self.dismissed_until.retain(|_, &mut until| now < until);
    }
}

/// GPU 占用采样器
///
/// - Windows：通过 PDH 复用查询句柄采集 `\GPU Engine(*engtype_3D)\Utilization Percentage`；
///   无独显、虚拟机或计数器不可用时优雅返回 `None`，绝不 panic。
/// - 非 Windows：恒返回 `None`。
#[cfg(windows)]
mod gpu {
    use std::ptr;

    const ERROR_SUCCESS: u32 = 0;
    const PDH_MORE_DATA: u32 = 0x8000_07D2;
    const PDH_FMT_DOUBLE: u32 = 0x0000_0200;
    const PDH_CSTATUS_VALID_DATA: u32 = 0x0000_0000;
    const PDH_CSTATUS_NEW_DATA: u32 = 0x0000_0001;

    #[repr(C)]
    struct PdhFmtCounterValue {
        c_status: u32,
        double_value: f64,
    }

    #[repr(C)]
    struct PdhFmtCounterValueItemW {
        sz_name: *mut u16,
        fmt_value: PdhFmtCounterValue,
    }

    #[link(name = "pdh")]
    unsafe extern "system" {
        fn PdhOpenQueryW(
            sz_data_source: *const u16,
            dw_user_data: usize,
            ph_query: *mut isize,
        ) -> u32;
        fn PdhAddEnglishCounterW(
            h_query: isize,
            sz_full_counter_path: *const u16,
            dw_user_data: usize,
            ph_counter: *mut isize,
        ) -> u32;
        fn PdhCollectQueryData(h_query: isize) -> u32;
        fn PdhGetFormattedCounterArrayW(
            h_counter: isize,
            dw_format: u32,
            lpdw_buffer_size: *mut u32,
            lpdw_item_count: *mut u32,
            item_buffer: *mut PdhFmtCounterValueItemW,
        ) -> u32;
        fn PdhCloseQuery(h_query: isize) -> u32;
    }

    pub struct GpuSampler {
        query: isize,
        counter: isize,
        primed: bool,
    }

    impl GpuSampler {
        pub fn new() -> Self {
            let mut query: isize = 0;
            let mut counter: isize = 0;
            let path: Vec<u16> = "\\GPU Engine(*engtype_3D)\\Utilization Percentage\0"
                .encode_utf16()
                .collect();

            unsafe {
                if PdhOpenQueryW(ptr::null(), 0, &mut query) != ERROR_SUCCESS || query == 0 {
                    return Self {
                        query: 0,
                        counter: 0,
                        primed: false,
                    };
                }
                if PdhAddEnglishCounterW(query, path.as_ptr(), 0, &mut counter) != ERROR_SUCCESS
                    || counter == 0
                {
                    let _ = PdhCloseQuery(query);
                    return Self {
                        query: 0,
                        counter: 0,
                        primed: false,
                    };
                }
                // 首帧预热采集（PDH 速率类计数器需两次采集才出有效值）
                let primed = PdhCollectQueryData(query) == ERROR_SUCCESS;
                Self {
                    query,
                    counter,
                    primed,
                }
            }
        }

        pub fn sample(&mut self) -> Option<f32> {
            if self.query == 0 || self.counter == 0 {
                return None;
            }
            unsafe {
                if PdhCollectQueryData(self.query) != ERROR_SUCCESS {
                    return None;
                }
                if !self.primed {
                    self.primed = true;
                    return None;
                }

                let mut buf_size: u32 = 0;
                let mut item_count: u32 = 0;
                let status = PdhGetFormattedCounterArrayW(
                    self.counter,
                    PDH_FMT_DOUBLE,
                    &mut buf_size,
                    &mut item_count,
                    ptr::null_mut(),
                );
                if status != PDH_MORE_DATA || buf_size == 0 {
                    return None;
                }

                let mut raw_buf = vec![0u8; buf_size as usize];
                let status = PdhGetFormattedCounterArrayW(
                    self.counter,
                    PDH_FMT_DOUBLE,
                    &mut buf_size,
                    &mut item_count,
                    raw_buf.as_mut_ptr().cast::<PdhFmtCounterValueItemW>(),
                );
                if status != ERROR_SUCCESS || item_count == 0 {
                    return None;
                }

                let items = std::slice::from_raw_parts(
                    raw_buf.as_ptr().cast::<PdhFmtCounterValueItemW>(),
                    item_count as usize,
                );
                let mut sum = 0.0f64;
                let mut any_valid = false;
                for item in items {
                    let st = item.fmt_value.c_status;
                    if (st == PDH_CSTATUS_VALID_DATA || st == PDH_CSTATUS_NEW_DATA)
                        && item.fmt_value.double_value.is_finite()
                        && item.fmt_value.double_value >= 0.0
                    {
                        sum += item.fmt_value.double_value;
                        any_valid = true;
                    }
                }
                if !any_valid {
                    return None;
                }
                Some((sum.clamp(0.0, 100.0)) as f32)
            }
        }
    }

    impl Drop for GpuSampler {
        fn drop(&mut self) {
            if self.query != 0 {
                unsafe {
                    let _ = PdhCloseQuery(self.query);
                }
            }
        }
    }
}

#[cfg(not(windows))]
mod gpu {
    pub struct GpuSampler;

    impl GpuSampler {
        pub fn new() -> Self {
            Self
        }

        pub fn sample(&mut self) -> Option<f32> {
            None
        }
    }
}

fn deserialize_net_quality<'de, D>(
    deserializer: D,
) -> Result<Option<crate::netmon::NetQuality>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let opt = Option::<String>::deserialize(deserializer)?;
    match opt.as_deref() {
        None => Ok(None),
        Some("good") => Ok(Some(crate::netmon::NetQuality::Good)),
        Some("poor") => Ok(Some(crate::netmon::NetQuality::Poor)),
        Some("offline") => Ok(Some(crate::netmon::NetQuality::Offline)),
        Some(other) => Err(serde::de::Error::unknown_variant(
            other,
            &["good", "poor", "offline"],
        )),
    }
}

/// 进程信息快照
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ProcessInfo {
    pub pid: u32,
    pub name: String,
    pub cpu: f32,
    pub mem_mb: f64,
    pub status: String,
    /// 可执行文件路径（用于提取图标），可能为 None（系统进程等）
    pub exe_path: Option<String>,
    /// 进程磁盘读取速率（B/s，基于 `sysinfo::Process::disk_usage()` 差分计算）
    #[serde(default)]
    pub disk_read_bps: u64,
    /// 进程磁盘写入速率（B/s，基于 `sysinfo::Process::disk_usage()` 差分计算）
    #[serde(default)]
    pub disk_write_bps: u64,
}

/// 系统级聚合指标
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SystemSummary {
    pub cpu_total: f32,
    pub mem_used_mb: f64,
    pub mem_total_mb: f64,
    pub process_count: usize,
    pub disk_used_gb: f64,
    pub disk_total_gb: f64,
    /// 网络下行速率（B/s，全部非回环接口合计）
    #[serde(default)]
    pub net_down_bps: f64,
    /// 网络上行速率（B/s）
    #[serde(default)]
    pub net_up_bps: f64,
    /// 公网连通质量；None = 尚未完成首次探测（前端显示「检测中」）
    #[serde(default, deserialize_with = "deserialize_net_quality")]
    pub net_quality: Option<crate::netmon::NetQuality>,
    /// 最优探测延迟（毫秒）；未就绪或全失败时为 None
    #[serde(default)]
    pub net_latency_ms: Option<u32>,
    /// GPU 总占用百分比（0–100）；无独显/不支持环境为 None
    #[serde(default)]
    pub gpu_usage_pct: Option<f32>,
    /// 系统磁盘总读取速率（B/s）
    #[serde(default)]
    pub disk_read_bps: u64,
    /// 系统磁盘总写入速率（B/s）
    #[serde(default)]
    pub disk_write_bps: u64,
    /// 最近 30 个采样点的 CPU 占用历史（%）
    #[serde(default)]
    pub cpu_history: Vec<f32>,
    /// 最近 30 个采样点的内存占用历史（%）
    #[serde(default)]
    pub mem_history: Vec<f32>,
    /// 最近 30 个采样点的 GPU 占用历史（%）
    #[serde(default)]
    pub gpu_history: Vec<f32>,
    /// 最近 30 个采样点的磁盘总 I/O 吞吐历史（读+写 B/s）
    #[serde(default)]
    pub disk_io_history: Vec<u64>,
}

/// 完整快照：系统摘要 + 进程列表（按 CPU 降序）
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Snapshot {
    pub summary: SystemSummary,
    pub processes: Vec<ProcessInfo>,
}

/// 监控后台命令
#[derive(Debug)]
pub enum MonitorCommand {
    Kill {
        pid: u32,
        name: String,
        resp: oneshot::Sender<Result<(), String>>,
    },
    Trim {
        resp: oneshot::Sender<Result<crate::memory::TrimResult, String>>,
    },
    Shutdown,
}

/// 30 点历史环形缓冲集合（用于采样循环维护趋势曲线）
struct HistoryBuffers {
    cpu: RingBuffer<f32, HISTORY_CAPACITY>,
    mem: RingBuffer<f32, HISTORY_CAPACITY>,
    gpu: RingBuffer<f32, HISTORY_CAPACITY>,
    disk_io: RingBuffer<u64, HISTORY_CAPACITY>,
}

impl HistoryBuffers {
    fn new() -> Self {
        Self {
            cpu: RingBuffer::new(),
            mem: RingBuffer::new(),
            gpu: RingBuffer::new(),
            disk_io: RingBuffer::new(),
        }
    }

    fn record(
        &mut self,
        cpu_total: f32,
        mem_used_mb: f64,
        mem_total_mb: f64,
        gpu_usage_pct: Option<f32>,
        disk_read_bps: u64,
        disk_write_bps: u64,
    ) {
        self.cpu.push(cpu_total);
        let mem_pct = if mem_total_mb > 0.0 {
            ((mem_used_mb / mem_total_mb) * 100.0).clamp(0.0, 100.0) as f32
        } else {
            0.0
        };
        self.mem.push(mem_pct);
        if let Some(gpu) = gpu_usage_pct {
            self.gpu.push(gpu.clamp(0.0, 100.0));
        }
        self.disk_io
            .push(disk_read_bps.saturating_add(disk_write_bps));
    }
}

/// 按 CPU 降序排列进程列表
pub fn sort_processes(procs: &mut [ProcessInfo]) {
    procs.sort_by(|a, b| match (a.cpu.is_nan(), b.cpu.is_nan()) {
        (true, true) => std::cmp::Ordering::Equal,
        (true, false) => std::cmp::Ordering::Greater,
        (false, true) => std::cmp::Ordering::Less,
        _ => b
            .cpu
            .partial_cmp(&a.cpu)
            .unwrap_or(std::cmp::Ordering::Equal),
    });
}

/// 按 pid + name 双重校验后 kill 进程
///
/// 使用 `&System` 而非 `&mut System`，因为 sysinfo 的 process() 和
/// process.kill() 均只需要不可变引用。
pub fn kill_process(system: &sysinfo::System, pid: u32, expected_name: &str) -> Result<(), String> {
    let pid = Pid::from_u32(pid);
    match system.process(pid) {
        None => Err(format!("Process {pid} not found")),
        Some(process) => {
            let actual_name = process.name();
            if actual_name != expected_name {
                return Err(format!(
                    "PID {pid} has changed: expected '{expected_name}', actual '{actual_name}'"
                ));
            }
            if !process.kill() {
                return Err(format!("Failed to kill process {pid} ({expected_name})"));
            }
            Ok(())
        }
    }
}

/// 启动网络探测线程并返回共享健康状态（SPEC-032）
///
/// 探测线程随进程生命周期运行（JoinHandle 立即分离，进程退出自动回收）。
/// 必须在监控循环**进入前**调用，保证首帧快照 `net_quality=None`。
fn spawn_probe() -> Arc<RwLock<Option<crate::netmon::NetHealth>>> {
    let state = Arc::new(RwLock::new(None));
    // JoinHandle 丢弃即分离：探测线程随进程生命周期运行，进程退出自动回收
    let _ = crate::netmon::start_probe(Arc::clone(&state));
    state
}

/// 读取网络健康状态：锁取值后立刻 drop，不与 snapshot 写锁嵌套持有；
/// 锁中毒时静默降级为「未就绪」（沿用项目 `if let Ok(guard)` 容错模式）
fn read_net_health(
    probe_state: &RwLock<Option<crate::netmon::NetHealth>>,
) -> (Option<crate::netmon::NetQuality>, Option<u32>) {
    match probe_state.read() {
        Ok(guard) => guard
            .as_ref()
            .map_or((None, None), |h| (Some(h.quality), h.latency_ms)),
        Err(_) => (None, None),
    }
}

/// 采集单周期完整快照（`start` 与 `start_shared` 共用）
fn collect_snapshot(
    system: &System,
    disks: &mut Disks,
    net_sampler: &mut crate::netmon::ThroughputSampler,
    probe_state: &RwLock<Option<crate::netmon::NetHealth>>,
    gpu_sampler: &mut gpu::GpuSampler,
    disk_io_sampler: &mut DiskIoSampler,
    history: &mut HistoryBuffers,
) -> Snapshot {
    // 处理 NaN：sysinfo 在进程退出等边界情况可能返回 NaN
    let cpu_total = system.global_cpu_info().cpu_usage();
    let cpu_total = if cpu_total.is_nan() { 0.0 } else { cpu_total };

    // 归一化：sysinfo 的 process.cpu_usage() 返回跨所有核心的累加值
    // （最高 num_cpus × 100%），除以核心数使其与 global_cpu 同为 0-100% 刻度
    let num_cpus = system.cpus().len().max(1) as f32;

    // 获取 C 盘信息
    disks.refresh_list();
    let (disk_used_gb, disk_total_gb) = disks
        .list()
        .iter()
        .find(|d| {
            let mp = d.mount_point().to_string_lossy();
            mp == "C:" || mp == "C:\\" || mp.starts_with("C:\\")
        })
        .map(|d| {
            let total = d.total_space() as f64;
            let available = d.available_space() as f64;
            let used = if total > 0.0 { total - available } else { 0.0 };
            (used / 1_073_741_824.0, total / 1_073_741_824.0)
        })
        .unwrap_or((0.0, 0.0));

    // 网络吞吐与健康状态（采样器内部含 500ms 间隔地板防噪声尖峰）
    let (net_down_bps, net_up_bps) = net_sampler.sample();
    let (net_quality, net_latency_ms) = read_net_health(probe_state);

    // GPU 与磁盘 I/O（SPEC-039）
    let gpu_usage_pct = gpu_sampler.sample();
    let (proc_disk_rates, disk_read_bps, disk_write_bps) = disk_io_sampler.sample_system(system);

    let mem_used_mb = system.used_memory() as f64 / (1024.0 * 1024.0);
    let mem_total_mb = system.total_memory() as f64 / (1024.0 * 1024.0);

    history.record(
        cpu_total,
        mem_used_mb,
        mem_total_mb,
        gpu_usage_pct,
        disk_read_bps,
        disk_write_bps,
    );

    let summary = SystemSummary {
        cpu_total,
        mem_used_mb,
        mem_total_mb,
        process_count: system.processes().len(),
        disk_used_gb,
        disk_total_gb,
        net_down_bps,
        net_up_bps,
        net_quality,
        net_latency_ms,
        gpu_usage_pct,
        disk_read_bps,
        disk_write_bps,
        cpu_history: history.cpu.to_vec(),
        mem_history: history.mem.to_vec(),
        gpu_history: history.gpu.to_vec(),
        disk_io_history: history.disk_io.to_vec(),
    };

    let count = system.processes().len();
    let mut processes = Vec::with_capacity(count);
    for (&pid, process) in system.processes().iter() {
        let pid_u32 = pid.as_u32();
        let (p_read_bps, p_write_bps) = proc_disk_rates.get(&pid_u32).copied().unwrap_or((0, 0));
        processes.push(ProcessInfo {
            pid: pid_u32,
            name: process.name().to_string(),
            cpu: (if process.cpu_usage().is_nan() {
                0.0
            } else {
                process.cpu_usage()
            }) / num_cpus,
            mem_mb: process.memory() as f64 / (1024.0 * 1024.0),
            status: format!("{:?}", process.status()),
            exe_path: process.exe().map(|p| p.to_string_lossy().to_string()),
            disk_read_bps: p_read_bps,
            disk_write_bps: p_write_bps,
        });
    }

    sort_processes(&mut processes);
    Snapshot { summary, processes }
}

/// 启动进程监控任务（独立后台线程）
///
/// # CPU 首次采样说明
/// sysinfo 的 cpu_usage() 是两次 refresh 间的平均值，首轮始终为 0。
/// start() 内部会先做哑刷新，等待一个间隔后才开始正式轮询。
///
/// # 网络探测线程生命周期（SPEC-032）
/// 每次调用会拉起一条随**进程**存活的网络探测线程（Shutdown 不停它）。
/// 请勿在长驻进程内反复调用本函数；Tauri 壳层应使用 [`start_shared`]。
///
/// 使用 std::thread 而非 tokio::spawn，避免阻塞 tokio 工作线程。
/// UI 侧通过 std::sync::mpsc::Sender::try_send() 非阻塞发送命令。
#[must_use]
pub fn start(
    tx: mpsc::Sender<Snapshot>,
) -> (mpsc::Sender<MonitorCommand>, std::thread::JoinHandle<()>) {
    let (cmd_tx, cmd_rx) = mpsc::channel::<MonitorCommand>();

    let handle = std::thread::spawn(move || {
        let mut system = System::new();
        let mut first_run = true;
        let mut disks = Disks::new();
        // 网络监控（SPEC-032）：探测线程 + 吞吐采样器均在进入循环前初始化，
        // 保证首帧 net_quality=None / bps=0.0
        let probe_state = spawn_probe();
        let mut net_sampler = crate::netmon::ThroughputSampler::new();
        let mut gpu_sampler = gpu::GpuSampler::new();
        let mut disk_io_sampler = DiskIoSampler::new();
        let mut history = HistoryBuffers::new();

        loop {
            // 500ms 子间隔轮询，避免 Shutdown 响应延迟过长
            for _ in 0..10 {
                match cmd_rx.recv_timeout(Duration::from_millis(500)) {
                    Ok(cmd) => {
                        if handle_command(Some(cmd), &mut system) {
                            return;
                        }
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                    Err(mpsc::RecvTimeoutError::Disconnected) => return,
                }
            }

            system.refresh_cpu();
            system.refresh_processes();
            system.refresh_memory();

            // 首次 refresh 的 CPU 值为 0，先建立磁盘 I/O 基线后跳过
            if first_run {
                let _ = disk_io_sampler.sample_system(&system);
                first_run = false;
                continue;
            }

            let snap = collect_snapshot(
                &system,
                &mut disks,
                &mut net_sampler,
                &probe_state,
                &mut gpu_sampler,
                &mut disk_io_sampler,
                &mut history,
            );
            let _ = tx.send(snap);
        }
    });

    (cmd_tx, handle)
}

/// 处理命令，返回 true 表示应当退出
fn handle_command(cmd: Option<MonitorCommand>, system: &mut sysinfo::System) -> bool {
    match cmd {
        Some(MonitorCommand::Kill { pid, name, resp }) => {
            let result = kill_process(system, pid, &name);
            if let Err(e) = resp.send(result) {
                tracing::warn!("Failed to send kill result: receiver dropped ({:?})", e);
            }
            false
        }
        Some(MonitorCommand::Trim { resp }) => {
            let result = crate::memory::trim_all(system);
            if let Err(e) = resp.send(Ok(result)) {
                tracing::warn!("Failed to send trim result: receiver dropped ({:?})", e);
            }
            false
        }
        Some(MonitorCommand::Shutdown) | None => true,
    }
}

/// 以共享状态模式启动监控（Tauri 后端路径）
///
/// 每个监控循环周期把最新 [`Snapshot`] 写入 `snapshot`；网络健康状态由内部
/// 探测线程维护（随进程存活，见 [`start`] 的生命周期说明）。
pub fn start_shared(
    snapshot: Arc<RwLock<Option<Snapshot>>>,
) -> (mpsc::Sender<MonitorCommand>, thread::JoinHandle<()>) {
    let (cmd_tx, cmd_rx) = mpsc::channel::<MonitorCommand>();
    let handle = thread::spawn(move || {
        let mut system = System::new();
        let mut disks = Disks::new();
        // 网络监控（SPEC-032）：探测线程 + 吞吐采样器均在进入循环前初始化，
        // 保证首帧 net_quality=None / bps=0.0（本路径无 first_run 跳过）
        let probe_state = spawn_probe();
        let mut net_sampler = crate::netmon::ThroughputSampler::new();
        let mut gpu_sampler = gpu::GpuSampler::new();
        let mut disk_io_sampler = DiskIoSampler::new();
        let mut history = HistoryBuffers::new();
        loop {
            match cmd_rx.recv_timeout(Duration::from_millis(2000)) {
                Ok(cmd) => {
                    if handle_command(Some(cmd), &mut system) {
                        return;
                    }
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => return,
            }

            system.refresh_cpu();
            system.refresh_processes();
            system.refresh_memory();

            let snap = collect_snapshot(
                &system,
                &mut disks,
                &mut net_sampler,
                &probe_state,
                &mut gpu_sampler,
                &mut disk_io_sampler,
                &mut history,
            );
            if let Ok(mut guard) = snapshot.write() {
                *guard = Some(snap);
            }
        }
    });
    (cmd_tx, handle)
}

impl fmt::Display for ProcessInfo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{:>6}  {:<30} {:>6.1}% {:>8.1}MB  {}",
            self.pid, self.name, self.cpu, self.mem_mb, self.status,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_process(pid: u32, name: &str, cpu: f32, mem_mb: f64) -> ProcessInfo {
        ProcessInfo {
            pid,
            name: name.into(),
            cpu,
            mem_mb,
            status: "Running".into(),
            exe_path: None,
            disk_read_bps: 0,
            disk_write_bps: 0,
        }
    }

    #[test]
    fn test_summary_net_fields_serialized() {
        // SPEC-032 + SPEC-039 契约：全部新旧键恒存在；未就绪时可空字段为字面 null
        let s = SystemSummary {
            cpu_total: 1.0,
            mem_used_mb: 1.0,
            mem_total_mb: 2.0,
            process_count: 1,
            disk_used_gb: 1.0,
            disk_total_gb: 2.0,
            net_down_bps: 0.0,
            net_up_bps: 0.0,
            net_quality: None,
            net_latency_ms: None,
            gpu_usage_pct: None,
            disk_read_bps: 0,
            disk_write_bps: 0,
            cpu_history: vec![],
            mem_history: vec![],
            gpu_history: vec![],
            disk_io_history: vec![],
        };
        let v = serde_json::to_value(&s).unwrap();
        for key in [
            "net_down_bps",
            "net_up_bps",
            "net_quality",
            "net_latency_ms",
            "gpu_usage_pct",
            "disk_read_bps",
            "disk_write_bps",
            "cpu_history",
            "mem_history",
            "gpu_history",
            "disk_io_history",
        ] {
            assert!(v.get(key).is_some(), "missing key {key}");
        }
        assert_eq!(v["net_quality"], serde_json::Value::Null);
        assert_eq!(v["net_latency_ms"], serde_json::Value::Null);
        assert_eq!(v["gpu_usage_pct"], serde_json::Value::Null);
    }

    #[test]
    fn test_serde_backward_compatibility_defaults() {
        // 旧版 JSON 缺少 SPEC-039 全部新增字段，反序列化应通过 #[serde(default)] 优雅回退
        let legacy_summary_json = serde_json::json!({
            "cpu_total": 24.5,
            "mem_used_mb": 4096.0,
            "mem_total_mb": 16384.0,
            "process_count": 120,
            "disk_used_gb": 100.0,
            "disk_total_gb": 500.0,
            "net_down_bps": 1024.0,
            "net_up_bps": 512.0,
            "net_quality": "good",
            "net_latency_ms": 28
        });
        let summary: SystemSummary = serde_json::from_value(legacy_summary_json).unwrap();
        assert_eq!(summary.gpu_usage_pct, None);
        assert_eq!(summary.disk_read_bps, 0);
        assert_eq!(summary.disk_write_bps, 0);
        assert!(summary.cpu_history.is_empty());
        assert!(summary.mem_history.is_empty());
        assert!(summary.gpu_history.is_empty());
        assert!(summary.disk_io_history.is_empty());
        assert_eq!(summary.net_quality, Some(crate::netmon::NetQuality::Good));
        assert_eq!(summary.net_latency_ms, Some(28));

        let legacy_proc_json = serde_json::json!({
            "pid": 42,
            "name": "worker.exe",
            "cpu": 12.5,
            "mem_mb": 128.0,
            "status": "Run",
            "exe_path": null
        });
        let proc_info: ProcessInfo = serde_json::from_value(legacy_proc_json).unwrap();
        assert_eq!(proc_info.disk_read_bps, 0);
        assert_eq!(proc_info.disk_write_bps, 0);
    }

    #[test]
    fn test_ring_buffer_30_point_boundaries() {
        let mut rb: RingBuffer<u32, HISTORY_CAPACITY> = RingBuffer::new();
        assert!(rb.is_empty());
        assert_eq!(rb.len(), 0);
        assert_eq!(rb.capacity(), 30);

        // 填满 30 个点
        for i in 1..=30 {
            rb.push(i);
        }
        assert_eq!(rb.len(), 30);
        assert_eq!(rb.to_vec().first().copied(), Some(1));
        assert_eq!(rb.to_vec().last().copied(), Some(30));

        // 再推入 5 个点：最旧 1..=5 应被淘汰，保留 6..=35
        for i in 31..=35 {
            rb.push(i);
        }
        assert_eq!(rb.len(), 30);
        let expected: Vec<u32> = (6..=35).collect();
        assert_eq!(rb.to_vec(), expected);

        // 容量为 0 的退化边界不应 panic
        let mut empty_rb: RingBuffer<u32, 0> = RingBuffer::new();
        empty_rb.push(99);
        assert!(empty_rb.is_empty());
    }

    #[test]
    fn test_disk_io_diff_and_overflow_safety() {
        // 纯速率计算：正常差分
        assert_eq!(
            DiskIoSampler::compute_rate_bps(1_000, 5_000, Duration::from_secs(2)),
            2_000
        );
        // 计数回绕/重启（curr < prev）：saturating_sub 防下溢返回 0
        assert_eq!(
            DiskIoSampler::compute_rate_bps(10_000, 2_000, Duration::from_secs(2)),
            0
        );
        // 零间隔：防除零返回 0
        assert_eq!(
            DiskIoSampler::compute_rate_bps(0, 1_000_000, Duration::ZERO),
            0
        );
        // 极大增量 + 极短间隔：饱和至 u64::MAX 不 panic
        assert_eq!(
            DiskIoSampler::compute_rate_bps(0, u64::MAX, Duration::from_nanos(1)),
            u64::MAX
        );

        let mut sampler = DiskIoSampler::new();
        let t0 = Instant::now();

        // 第 1 次采样：建立基线，全部速率应为 0
        let (rates0, total_r0, total_w0) = sampler.sample_at(
            t0,
            &[
                (100, "chrome.exe".into(), 10_000, 20_000),
                (200, "code.exe".into(), 50_000, 10_000),
            ],
        );
        assert!(rates0.is_empty());
        assert_eq!((total_r0, total_w0), (0, 0));

        // 第 2 次采样（+2s）：正常差分计算
        let t1 = t0 + Duration::from_secs(2);
        let (rates1, total_r1, total_w1) = sampler.sample_at(
            t1,
            &[
                (100, "chrome.exe".into(), 14_000, 26_000), // +4000 / 2s = 2000, +6000 / 2s = 3000
                (200, "code.exe".into(), 50_000, 12_000),   // 0, +2000 / 2s = 1000
            ],
        );
        assert_eq!(rates1.get(&100), Some(&(2_000, 3_000)));
        assert_eq!(rates1.get(&200), Some(&(0, 1_000)));
        assert_eq!(total_r1, 2_000);
        assert_eq!(total_w1, 4_000);

        // 第 3 次采样（+2s）：PID 100 计数回退（重启）+ PID 200 被新进程复用
        let t2 = t1 + Duration::from_secs(2);
        let (rates2, total_r2, total_w2) = sampler.sample_at(
            t2,
            &[
                (100, "chrome.exe".into(), 1_000, 500),        // 回退 → (0, 0)
                (200, "notepad.exe".into(), 999_999, 888_888), // 同 PID 换进程名 → (0, 0)
            ],
        );
        assert_eq!(rates2.get(&100), Some(&(0, 0)));
        assert_eq!(rates2.get(&200), Some(&(0, 0)));
        assert_eq!((total_r2, total_w2), (0, 0));

        // 间隔不足 MIN_DISK_SAMPLE_INTERVAL 时不产生尖峰
        let t3 = t2 + Duration::from_millis(50);
        let (_, total_r3, total_w3) =
            sampler.sample_at(t3, &[(100, "chrome.exe".into(), 100_000, 100_000)]);
        assert_eq!((total_r3, total_w3), (0, 0));
    }

    #[test]
    fn test_alert_debouncer_3_cycles_and_cooldown() {
        let mut debouncer = AlertDebouncer::new();
        let t0 = Instant::now();
        let key = "1234:heavy.exe";

        // 连续 2 个周期超阈值不触发，第 3 个周期才触发
        assert!(!debouncer.record_at(key, true, t0));
        assert_eq!(debouncer.streak(key), 1);
        assert!(!debouncer.record_at(key, true, t0 + Duration::from_secs(2)));
        assert_eq!(debouncer.streak(key), 2);
        assert!(debouncer.record_at(key, true, t0 + Duration::from_secs(4)));
        assert_eq!(debouncer.streak(key), 3);

        // 中途回落会重置连续计数，过滤瞬时毛刺
        assert!(!debouncer.record_at(key, false, t0 + Duration::from_secs(6)));
        assert_eq!(debouncer.streak(key), 0);
        assert!(!debouncer.record_at(key, true, t0 + Duration::from_secs(8)));
        assert_eq!(debouncer.streak(key), 1);

        // 用户点击「忽略」后进入 30 分钟冷却期
        let t_dismiss = t0 + Duration::from_secs(10);
        debouncer.dismiss_at(key, t_dismiss);
        assert!(debouncer.is_dismissed_at(key, t_dismiss + Duration::from_secs(60)));
        assert_eq!(debouncer.streak(key), 0);

        // 冷却期内连续 3+ 次超阈值均应被静默抑制
        for i in 1..=5 {
            assert!(!debouncer.record_at(key, true, t_dismiss + Duration::from_secs(i * 60),));
        }

        // 刚好满 30 分钟后恢复检测，需要重新连续 3 个周期才再次触发
        let t_after = t_dismiss + DEFAULT_ALERT_COOLDOWN;
        assert!(!debouncer.is_dismissed_at(key, t_after));
        assert!(!debouncer.record_at(key, true, t_after));
        assert!(!debouncer.record_at(key, true, t_after + Duration::from_secs(2)));
        assert!(debouncer.record_at(key, true, t_after + Duration::from_secs(4)));
    }

    #[test]
    fn test_gpu_sampler_does_not_panic() {
        let mut sampler = gpu::GpuSampler::new();
        let reading = sampler.sample();
        if let Some(pct) = reading {
            assert!((0.0..=100.0).contains(&pct));
        }
    }

    #[test]
    fn test_kill_process_not_found() {
        let system = sysinfo::System::new();
        let result = kill_process(&system, 999_999, "test");
        assert!(result.is_err());
        assert!(result.unwrap_err().contains("not found"));
    }

    #[test]
    fn test_kill_process_error_format() {
        let system = sysinfo::System::new();
        let result = kill_process(&system, 999_999, "test");
        let err = result.unwrap_err();
        assert!(err.contains("999999"), "error should mention PID");
        assert!(
            err.contains("not found"),
            "error should mention 'not found'"
        );
    }

    #[test]
    fn test_cpu_descending_sort() {
        let mut processes = vec![
            sample_process(3, "medium", 50.0, 150.0),
            sample_process(1, "low", 10.0, 100.0),
            sample_process(2, "high", 90.0, 200.0),
        ];
        sort_processes(&mut processes);
        assert_eq!(processes[0].name, "high");
        assert_eq!(processes[1].name, "medium");
        assert_eq!(processes[2].name, "low");
    }

    #[test]
    fn test_sort_equal_cpu_preserves_pid_order() {
        let mut processes = vec![
            sample_process(2, "b", 50.0, 100.0),
            sample_process(1, "a", 50.0, 100.0),
        ];
        sort_processes(&mut processes);
        assert_eq!(processes[0].pid, 2);
        assert_eq!(processes[1].pid, 1);
    }

    #[test]
    fn test_process_info_display() {
        let p = sample_process(1234, "test.exe", 45.5, 256.0);
        let s = p.to_string();
        assert!(s.contains("1234"));
        assert!(s.contains("test.exe"));
        assert!(s.contains("45.5%"));
        assert!(s.contains("256.0MB"));
        assert!(s.contains("Running"));
    }
}
