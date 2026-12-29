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
    /// - 采样间隔不足 `MIN_DISK_SAMPLE_INTERVAL` 时沿用上次速率，不更新基线；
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
    /// 私有提交内存（Private Bytes，单位 MB；仅对 Top 高内存进程在 Windows 下采集）
    #[serde(default)]
    pub private_mb: Option<f64>,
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

/// 单个应用的内存增长趋势摘要（用于发现持续上涨 / 疑似内存泄漏大户）
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct AppMemoryTrend {
    /// 展示用进程名（保留首次出现的原始大小写）
    pub name: String,
    /// 当前聚合内存占用（MB）
    pub current_mb: f64,
    /// 相对观察窗口起点的内存净变化（MB，正值表示增长）
    pub delta_mb: f64,
    /// 实际观察窗口时长（秒）
    pub window_secs: u64,
    /// 是否判定为持续上涨（净增 ≥ 50 MB 且后半窗均值高于前半窗）
    pub is_growing: bool,
}

/// 应用级内存增长趋势追踪器（每 15 秒采样一次，滑动保留最近 40 点 ≈ 10 分钟）
#[derive(Debug)]
pub struct AppMemoryTrendTracker {
    sample_interval: Duration,
    max_points: usize,
    last_sample: Option<Instant>,
    /// 小写应用名 -> (展示名, 时间序列 (Instant, mem_mb))
    series: HashMap<String, (String, VecDeque<(Instant, f64)>)>,
    /// 最近一次计算出的趋势列表（按增长量降序）
    cached_trends: Vec<AppMemoryTrend>,
}

impl Default for AppMemoryTrendTracker {
    fn default() -> Self {
        Self::new()
    }
}

impl AppMemoryTrendTracker {
    pub fn new() -> Self {
        Self {
            sample_interval: Duration::from_secs(15),
            max_points: 40,
            last_sample: None,
            series: HashMap::new(),
            cached_trends: Vec::new(),
        }
    }

    /// 供监控循环按周期喂入进程列表；未到采样间隔时返回缓存结果，避免高频分配
    pub fn sample(&mut self, now: Instant, processes: &[(String, f64)]) -> Vec<AppMemoryTrend> {
        if let Some(prev) = self.last_sample
            && now.saturating_duration_since(prev) < self.sample_interval
        {
            return self.cached_trends.clone();
        }
        self.last_sample = Some(now);

        // 按小写应用名聚合当前内存
        let mut agg: HashMap<String, (String, f64)> = HashMap::new();
        for (name, mem_mb) in processes {
            let trimmed = name.trim();
            if trimmed.is_empty() {
                continue;
            }
            let key = trimmed.to_ascii_lowercase();
            let entry = agg.entry(key).or_insert_with(|| (trimmed.to_string(), 0.0));
            entry.1 += *mem_mb;
        }

        // 仅追踪当前已活跃应用，自动清理已退出应用防内存泄漏
        self.series.retain(|k, _| agg.contains_key(k));

        for (key, (display, total_mb)) in agg {
            // 低于 30 MB 的小应用跳过追踪，减少常驻状态体积
            if total_mb < 30.0 && !self.series.contains_key(&key) {
                continue;
            }
            let entry = self
                .series
                .entry(key)
                .or_insert_with(|| (display, VecDeque::with_capacity(self.max_points)));
            if entry.1.len() == self.max_points {
                entry.1.pop_front();
            }
            entry.1.push_back((now, total_mb));
        }

        let mut trends = Vec::new();
        for (display, points) in self.series.values() {
            if points.len() < 4 {
                continue;
            }
            let (first_t, first_mb) = points.front().copied().unwrap();
            let (last_t, last_mb) = points.back().copied().unwrap();
            let delta_mb = last_mb - first_mb;
            let window_secs = last_t.saturating_duration_since(first_t).as_secs();

            let mid = points.len() / 2;
            let first_half_avg: f64 =
                points.iter().take(mid).map(|(_, m)| *m).sum::<f64>() / (mid as f64);
            let second_half_avg: f64 = points.iter().skip(mid).map(|(_, m)| *m).sum::<f64>()
                / ((points.len() - mid) as f64);

            let is_growing = delta_mb >= 50.0 && (second_half_avg - first_half_avg) >= 20.0;
            if is_growing || delta_mb >= 30.0 {
                trends.push(AppMemoryTrend {
                    name: display.clone(),
                    current_mb: last_mb,
                    delta_mb,
                    window_secs,
                    is_growing,
                });
            }
        }

        trends.sort_by(|a, b| {
            b.is_growing.cmp(&a.is_growing).then_with(|| {
                b.delta_mb
                    .partial_cmp(&a.delta_mb)
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
        });
        trends.truncate(12);
        self.cached_trends = trends.clone();
        trends
    }
}

/// 处理器静态与频率遥测摘要
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct CpuDetail {
    pub logical_cores: usize,
    #[serde(default)]
    pub physical_cores: Option<usize>,
    /// 当前逻辑核心平均频率（MHz）
    pub freq_mhz: u64,
    /// 处理器型号名称
    #[serde(default)]
    pub brand: String,
}

/// 单个本地磁盘分区容量信息
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct DiskVolumeInfo {
    pub mount_point: String,
    pub name: String,
    pub file_system: String,
    /// 介质类型（SSD / HDD / Unknown）
    pub kind: String,
    pub used_gb: f64,
    pub total_gb: f64,
    pub available_gb: f64,
    pub is_removable: bool,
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
    /// 深度内存分解（Commit / 缓存 / 内核池 / 压力等级）
    #[serde(default)]
    pub memory_breakdown: crate::memory::MemoryBreakdown,
    /// 处理器核心数、频率与型号
    #[serde(default)]
    pub cpu_detail: CpuDetail,
    /// 全部本地磁盘分区容量列表
    #[serde(default)]
    pub disk_volumes: Vec<DiskVolumeInfo>,
    /// 自动内存守护统计
    #[serde(default)]
    pub auto_trim: crate::memory::AutoTrimStats,
    /// 当前 Windows 电源计划
    #[serde(default)]
    pub power_plan: crate::process_ctrl::PowerPlanInfo,
    /// 当前系统供电来源与电池电量
    #[serde(default)]
    pub power_status: crate::process_ctrl::PowerStatus,
    /// 自动后台能效模式（Auto EcoQoS）运行统计
    #[serde(default)]
    pub auto_eco: crate::process_ctrl::AutoEcoStats,
    /// 持续上涨 / 内存增长显著的应用趋势列表
    #[serde(default)]
    pub memory_trends: Vec<AppMemoryTrend>,
    /// 当前活跃的管家哨兵提醒（供胶囊灵动岛与面板直接展示）
    #[serde(default)]
    pub active_alert: Option<crate::sentinel::SentinelAlert>,
    /// 最近 20 条管家护航/提醒动态（供 AI 管家首页展示）
    #[serde(default)]
    pub recent_activities: Vec<crate::sentinel::SentinelAlert>,
    /// 零延迟实时电脑健康分体检摘要
    #[serde(default)]
    pub health_checkup: crate::sentinel::HealthCheckup,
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
    TrimProcess {
        pid: u32,
        resp: oneshot::Sender<Result<crate::memory::TrimResult, String>>,
    },
    TrimByName {
        name: String,
        resp: oneshot::Sender<Result<crate::memory::TrimResult, String>>,
    },
    SetEfficiencyMode {
        pid: u32,
        name: String,
        enabled: bool,
        resp: oneshot::Sender<Result<crate::process_ctrl::EcoQosResult, String>>,
    },
    SetProcessPriority {
        pid: u32,
        name: String,
        priority: crate::process_ctrl::ProcessPriority,
        resp: oneshot::Sender<Result<String, String>>,
    },
    UpdateMemoryGuard {
        config: crate::memory::MemoryGuardConfig,
    },
    UpdateAutoEco {
        config: crate::process_ctrl::AutoEcoConfig,
    },
    UpdateAutoPower {
        config: crate::process_ctrl::AutoPowerConfig,
    },
    UpdateAgentPolicy {
        config: crate::sentinel::AgentPolicyConfig,
    },
    DismissSentinelAlert {
        id: String,
        ignore_app: Option<String>,
    },
    /// 切换监控采样活跃态：`true` = 面板展开（2s 高频）；`false` = 后台静默（5s 降频 + 60s 自身工作集裁剪）
    SetPollingMode {
        active: bool,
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

/// 按 pid + name 双重校验后 kill 进程（内置核心系统进程防线）
///
/// 使用 `&System` 而非 `&mut System`，因为 sysinfo 的 process() 和
/// process.kill() 均只需要不可变引用。
pub fn kill_process(system: &sysinfo::System, pid: u32, expected_name: &str) -> Result<(), String> {
    if crate::process_ctrl::is_protected_process(pid, expected_name) {
        return Err(format!(
            "Protected system process cannot be killed: {expected_name} ({pid})"
        ));
    }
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

/// 采集处理器核心数、平均频率与型号信息
fn collect_cpu_detail(system: &System) -> CpuDetail {
    let cpus = system.cpus();
    let logical_cores = cpus.len();
    let freq_mhz = if logical_cores > 0 {
        let sum: u64 = cpus.iter().map(|c| c.frequency()).sum();
        sum / (logical_cores as u64)
    } else {
        0
    };
    let brand = cpus
        .first()
        .map(|c| c.brand().trim().to_string())
        .unwrap_or_default();
    CpuDetail {
        logical_cores,
        physical_cores: system.physical_core_count(),
        freq_mhz,
        brand,
    }
}

/// 采集全部本地磁盘分区容量信息（过滤容量为 0 的虚拟挂载点）
fn collect_disk_volumes(disks: &Disks) -> Vec<DiskVolumeInfo> {
    const GB: f64 = 1_073_741_824.0;
    let mut volumes = Vec::new();
    for d in disks.list() {
        let total = d.total_space();
        if total == 0 {
            continue;
        }
        let available = d.available_space();
        let used = total.saturating_sub(available);
        let mount_point = d.mount_point().to_string_lossy().to_string();
        let name = d.name().to_string_lossy().to_string();
        let file_system = d.file_system().to_string_lossy().to_string();
        let kind = match d.kind() {
            sysinfo::DiskKind::SSD => "SSD".to_string(),
            sysinfo::DiskKind::HDD => "HDD".to_string(),
            sysinfo::DiskKind::Unknown(_) => "Unknown".to_string(),
        };
        volumes.push(DiskVolumeInfo {
            mount_point,
            name,
            file_system,
            kind,
            used_gb: used as f64 / GB,
            total_gb: total as f64 / GB,
            available_gb: available as f64 / GB,
            is_removable: d.is_removable(),
        });
    }
    volumes.sort_by(|a, b| a.mount_point.cmp(&b.mount_point));
    volumes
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

struct StartupExeCache {
    started_at: Instant,
    last_refresh: Option<Instant>,
    /// 已启用第三方开机自启项的小写可执行文件名（如 `wechat.exe`）
    enabled_exes: Vec<String>,
}

/// 计算已启用第三方开机自启项当前的常驻物理内存总计（MB）与前 3 个最高占用友好名。
///
/// 启动 90 秒后首次枚举注册表/启动文件夹，此后每 6 小时至多刷新一次；日常采样仅做内存匹配。
fn compute_startup_resident_footprint(
    app_mem: &HashMap<String, (&str, f64)>,
    now: Instant,
) -> (f64, Vec<String>) {
    static CACHE: std::sync::OnceLock<std::sync::Mutex<StartupExeCache>> =
        std::sync::OnceLock::new();
    let lock = CACHE.get_or_init(|| {
        std::sync::Mutex::new(StartupExeCache {
            started_at: now,
            last_refresh: None,
            enabled_exes: Vec::new(),
        })
    });
    let Ok(mut guard) = lock.lock() else {
        return (0.0, Vec::new());
    };
    if now.saturating_duration_since(guard.started_at) < Duration::from_secs(90) {
        return (0.0, Vec::new());
    }
    let need_refresh = guard
        .last_refresh
        .is_none_or(|t| now.saturating_duration_since(t) >= Duration::from_secs(6 * 60 * 60));
    if need_refresh {
        let mut seen = std::collections::HashSet::new();
        let mut exes = Vec::new();
        for item in crate::startup::list_startup_items() {
            if !item.enabled || item.exe_path.trim().is_empty() {
                continue;
            }
            let raw = item.exe_path.trim();
            if let Some(fname) = raw.rsplit(['\\', '/']).next() {
                let lower = fname.to_ascii_lowercase();
                if lower.ends_with(".exe") && seen.insert(lower.clone()) {
                    exes.push(lower);
                }
            }
        }
        guard.enabled_exes = exes;
        guard.last_refresh = Some(now);
    }

    let mut matched: Vec<(String, f64)> = Vec::new();
    let mut total_mb = 0.0_f64;
    for exe in &guard.enabled_exes {
        if let Some((orig_name, mb)) = app_mem.get(exe)
            && *mb > 0.0
        {
            total_mb += *mb;
            matched.push((crate::sentinel::friendly_app_name(orig_name), *mb));
        }
    }
    matched.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    let top_apps = matched.into_iter().take(3).map(|(n, _)| n).collect();
    (total_mb, top_apps)
}

/// 采集单周期完整快照（`start` 与 `start_shared` 共用）
#[allow(clippy::too_many_arguments)]
fn collect_snapshot(
    system: &System,
    disks: &mut Disks,
    net_sampler: &mut crate::netmon::ThroughputSampler,
    probe_state: &RwLock<Option<crate::netmon::NetHealth>>,
    gpu_sampler: &mut gpu::GpuSampler,
    disk_io_sampler: &mut DiskIoSampler,
    history: &mut HistoryBuffers,
    auto_guard: &crate::memory::AutoMemoryGuard,
    auto_eco: &crate::process_ctrl::AutoEcoEngine,
    trend_tracker: &mut AppMemoryTrendTracker,
    sentinel: &mut crate::sentinel::SentinelEngine,
    run_sentinel: bool,
) -> Snapshot {
    // 处理 NaN：sysinfo 在进程退出等边界情况可能返回 NaN
    let cpu_total = system.global_cpu_info().cpu_usage();
    let cpu_total = if cpu_total.is_nan() { 0.0 } else { cpu_total };

    // 归一化：sysinfo 的 process.cpu_usage() 返回跨所有核心的累加值
    // （最高 num_cpus × 100%），除以核心数使其与 global_cpu 同为 0-100% 刻度
    let num_cpus = system.cpus().len().max(1) as f32;

    // 获取全部分区及 C 盘信息
    disks.refresh_list();
    let disk_volumes = collect_disk_volumes(disks);
    let (disk_used_gb, disk_total_gb, disk_free_gb) = disk_volumes
        .iter()
        .find(|v| {
            v.mount_point == "C:" || v.mount_point == "C:\\" || v.mount_point.starts_with("C:\\")
        })
        .or_else(|| disk_volumes.first())
        .map(|v| (v.used_gb, v.total_gb, v.available_gb))
        .unwrap_or((0.0, 0.0, 0.0));

    // 网络吞吐与健康状态（采样器内部含 500ms 间隔地板防噪声尖峰）
    let (net_down_bps, net_up_bps) = net_sampler.sample();
    let (net_quality, net_latency_ms) = read_net_health(probe_state);

    // GPU 与磁盘 I/O（SPEC-039）
    let gpu_usage_pct = gpu_sampler.sample();
    let (proc_disk_rates, disk_read_bps, disk_write_bps) = disk_io_sampler.sample_system(system);

    let memory_breakdown = crate::memory::collect_memory_breakdown(system);
    let mem_used_mb = memory_breakdown.physical_used_mb;
    let mem_total_mb = memory_breakdown.physical_total_mb;
    let cpu_detail = collect_cpu_detail(system);
    let power_plan = crate::process_ctrl::get_active_power_plan();
    let power_status = crate::process_ctrl::get_power_status();

    history.record(
        cpu_total,
        mem_used_mb,
        mem_total_mb,
        gpu_usage_pct,
        disk_read_bps,
        disk_write_bps,
    );

    let count = system.processes().len();
    let mut processes = Vec::with_capacity(count);
    let mut trend_inputs = Vec::with_capacity(count);
    for (&pid, process) in system.processes().iter() {
        let pid_u32 = pid.as_u32();
        let (p_read_bps, p_write_bps) = proc_disk_rates.get(&pid_u32).copied().unwrap_or((0, 0));
        let mem_mb = process.memory() as f64 / (1024.0 * 1024.0);
        let name = process.name().to_string();
        trend_inputs.push((name.clone(), mem_mb));
        processes.push(ProcessInfo {
            pid: pid_u32,
            name,
            cpu: (if process.cpu_usage().is_nan() {
                0.0
            } else {
                process.cpu_usage()
            }) / num_cpus,
            mem_mb,
            private_mb: None,
            status: format!("{:?}", process.status()),
            exe_path: process.exe().map(|p| p.to_string_lossy().to_string()),
            disk_read_bps: p_read_bps,
            disk_write_bps: p_write_bps,
        });
    }

    // 仅对 Top 25 高内存进程补充查询私有提交内存（Private Bytes），平衡诊断价值与采样开销
    let mut mem_order: Vec<usize> = (0..processes.len()).collect();
    mem_order.sort_by(|&a, &b| {
        processes[b]
            .mem_mb
            .partial_cmp(&processes[a].mem_mb)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    for &idx in mem_order.iter().take(25) {
        processes[idx].private_mb = crate::memory::query_process_private_mb(processes[idx].pid);
    }

    let memory_trends = trend_tracker.sample(Instant::now(), &trend_inputs);

    // 推进本地零 Token 哨兵检测（仅在 Tauri 常驻路径启用）
    if run_sentinel {
        let fg_pid = crate::memory::get_foreground_pid();
        let mut app_mem: HashMap<String, (&str, f64)> = HashMap::new();
        let mut top_bg_cpu_proc: Option<(u32, &str, f32)> = None;
        for p in &processes {
            let entry = app_mem
                .entry(p.name.to_ascii_lowercase())
                .or_insert((p.name.as_str(), 0.0));
            entry.1 += p.mem_mb;

            if fg_pid != Some(p.pid)
                && !crate::process_ctrl::is_protected_process(p.pid, &p.name)
                && top_bg_cpu_proc.is_none_or(|(_, _, best)| p.cpu > best)
            {
                top_bg_cpu_proc = Some((p.pid, p.name.as_str(), p.cpu));
            }
        }
        let top_mem_app = app_mem
            .values()
            .copied()
            .max_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));
        let growing_app = memory_trends
            .iter()
            .find(|t| t.is_growing)
            .map(|t| (t.name.as_str(), t.delta_mb));
        let disk_c_used_pct = if disk_total_gb > 0.0 {
            ((disk_used_gb / disk_total_gb) * 100.0) as f32
        } else {
            0.0
        };
        let (startup_resident_mb, startup_top_apps) =
            compute_startup_resident_footprint(&app_mem, Instant::now());
        let input = crate::sentinel::SentinelInput {
            now: Instant::now(),
            epoch_secs: crate::sentinel::now_epoch_secs(),
            mem_used_pct: memory_breakdown.physical_used_pct,
            commit_used_pct: memory_breakdown.commit_used_pct,
            disk_c_free_gb: disk_free_gb,
            disk_c_used_pct,
            foreground_pid: fg_pid,
            fullscreen_busy: crate::sentinel::is_fullscreen_or_busy(),
            power_plan: power_plan.kind,
            power_status: &power_status,
            top_mem_app,
            growing_app,
            top_bg_cpu_proc,
            startup_resident_mb,
            startup_top_apps: &startup_top_apps,
        };
        let mut exec = crate::sentinel::RealSentinelExecutor;
        sentinel.evaluate(&input, &mut exec);
    }

    let growing_count = memory_trends.iter().filter(|t| t.is_growing).count();
    let health_checkup = crate::sentinel::compute_health_checkup(
        cpu_total,
        memory_breakdown.physical_used_pct,
        memory_breakdown.commit_used_pct,
        disk_free_gb,
        growing_count,
    );

    let summary = SystemSummary {
        cpu_total,
        mem_used_mb,
        mem_total_mb,
        process_count: count,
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
        memory_breakdown,
        cpu_detail,
        disk_volumes,
        auto_trim: auto_guard.stats(),
        power_plan,
        power_status,
        auto_eco: auto_eco.stats(),
        memory_trends,
        active_alert: sentinel.active_alert(),
        recent_activities: sentinel.recent_activities(),
        health_checkup,
    };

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
        let mut auto_guard =
            crate::memory::AutoMemoryGuard::new(crate::memory::MemoryGuardConfig {
                enabled: false,
                ..crate::memory::MemoryGuardConfig::default()
            });
        let mut auto_eco =
            crate::process_ctrl::AutoEcoEngine::new(crate::process_ctrl::AutoEcoConfig {
                enabled: false,
                ..crate::process_ctrl::AutoEcoConfig::default()
            });
        let mut auto_power = crate::process_ctrl::AutoPowerSwitcher::new(
            crate::process_ctrl::AutoPowerConfig::default(),
        );
        let mut sentinel =
            crate::sentinel::SentinelEngine::new(crate::sentinel::AgentPolicyConfig {
                mode: crate::sentinel::AgentAutonomyMode::Silent,
                ..crate::sentinel::AgentPolicyConfig::default()
            });
        let mut trend_tracker = AppMemoryTrendTracker::new();
        let mut active_polling = true;

        loop {
            // 500ms 子间隔轮询，避免 Shutdown 响应延迟过长
            for _ in 0..10 {
                match cmd_rx.recv_timeout(Duration::from_millis(500)) {
                    Ok(cmd) => {
                        if handle_command(
                            Some(cmd),
                            &mut system,
                            &mut auto_guard,
                            &mut auto_eco,
                            &mut auto_power,
                            &mut sentinel,
                            &mut active_polling,
                        ) {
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
                &auto_guard,
                &auto_eco,
                &mut trend_tracker,
                &mut sentinel,
                false,
            );
            let _ = tx.send(snap);
        }
    });

    (cmd_tx, handle)
}

/// 处理命令，返回 true 表示应当退出
fn handle_command(
    cmd: Option<MonitorCommand>,
    system: &mut sysinfo::System,
    auto_guard: &mut crate::memory::AutoMemoryGuard,
    auto_eco: &mut crate::process_ctrl::AutoEcoEngine,
    auto_power: &mut crate::process_ctrl::AutoPowerSwitcher,
    sentinel: &mut crate::sentinel::SentinelEngine,
    active_polling: &mut bool,
) -> bool {
    match cmd {
        Some(MonitorCommand::Kill { pid, name, resp }) => {
            let result = kill_process(system, pid, &name);
            if let Err(e) = resp.send(result) {
                tracing::warn!("Failed to send kill result: receiver dropped ({:?})", e);
            }
            false
        }
        Some(MonitorCommand::Trim { resp }) => {
            let opts = auto_guard.config().to_trim_options();
            let result = crate::memory::trim_with_options(system, &opts);
            if let Err(e) = resp.send(Ok(result)) {
                tracing::warn!("Failed to send trim result: receiver dropped ({:?})", e);
            }
            false
        }
        Some(MonitorCommand::TrimProcess { pid, resp }) => {
            let result = crate::memory::trim_single_process(system, pid);
            if let Err(e) = resp.send(result) {
                tracing::warn!(
                    "Failed to send trim_process result: receiver dropped ({:?})",
                    e
                );
            }
            false
        }
        Some(MonitorCommand::TrimByName { name, resp }) => {
            let result = crate::memory::trim_processes_by_name(system, &name);
            if let Err(e) = resp.send(Ok(result)) {
                tracing::warn!(
                    "Failed to send trim_by_name result: receiver dropped ({:?})",
                    e
                );
            }
            false
        }
        Some(MonitorCommand::SetEfficiencyMode {
            pid,
            name,
            enabled,
            resp,
        }) => {
            let result = crate::process_ctrl::set_efficiency_mode(pid, &name, enabled);
            if let Err(e) = resp.send(result) {
                tracing::warn!(
                    "Failed to send set_efficiency_mode result: receiver dropped ({:?})",
                    e
                );
            }
            false
        }
        Some(MonitorCommand::SetProcessPriority {
            pid,
            name,
            priority,
            resp,
        }) => {
            let result = crate::process_ctrl::set_process_priority(pid, &name, priority);
            if let Err(e) = resp.send(result) {
                tracing::warn!(
                    "Failed to send set_process_priority result: receiver dropped ({:?})",
                    e
                );
            }
            false
        }
        Some(MonitorCommand::UpdateMemoryGuard { config }) => {
            auto_guard.update_config(config);
            false
        }
        Some(MonitorCommand::UpdateAutoEco { config }) => {
            auto_eco.update_config(config);
            false
        }
        Some(MonitorCommand::UpdateAutoPower { config }) => {
            auto_power.update_config(config);
            false
        }
        Some(MonitorCommand::UpdateAgentPolicy { config }) => {
            sentinel.update_config(config);
            false
        }
        Some(MonitorCommand::DismissSentinelAlert { id, ignore_app }) => {
            sentinel.dismiss_alert(&id, ignore_app.as_deref());
            false
        }
        Some(MonitorCommand::SetPollingMode { active }) => {
            *active_polling = active;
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
        let initial_cfg = crate::cleaner::load_config();
        let mut auto_guard = crate::memory::AutoMemoryGuard::new(initial_cfg.memory_guard);
        let mut auto_eco = crate::process_ctrl::AutoEcoEngine::new(initial_cfg.auto_eco);
        let mut auto_power = crate::process_ctrl::AutoPowerSwitcher::new(initial_cfg.auto_power);
        let mut sentinel = crate::sentinel::SentinelEngine::new(initial_cfg.agent_policy);
        let mut trend_tracker = AppMemoryTrendTracker::new();
        let mut active_polling = true;
        let mut inactive_since: Option<Instant> = None;
        let mut self_trimmed_since_hide = false;

        loop {
            let wait = if active_polling {
                Duration::from_millis(2000)
            } else {
                Duration::from_millis(5000)
            };
            match cmd_rx.recv_timeout(wait) {
                Ok(cmd) => {
                    let prev_active = active_polling;
                    if handle_command(
                        Some(cmd),
                        &mut system,
                        &mut auto_guard,
                        &mut auto_eco,
                        &mut auto_power,
                        &mut sentinel,
                        &mut active_polling,
                    ) {
                        return;
                    }
                    if active_polling != prev_active {
                        if active_polling {
                            inactive_since = None;
                            self_trimmed_since_hide = false;
                        } else {
                            inactive_since = Some(Instant::now());
                            self_trimmed_since_hide = false;
                        }
                    }
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => return,
            }

            // 面板隐藏静默超过 60 秒后，温和裁剪本进程自身工作集，压低工具常驻内存
            if !active_polling
                && !self_trimmed_since_hide
                && inactive_since.is_some_and(|t| t.elapsed() >= Duration::from_secs(60))
            {
                let _ = crate::memory::trim_self_working_set();
                self_trimmed_since_hide = true;
            }

            system.refresh_cpu();
            system.refresh_processes();
            system.refresh_memory();

            // 自动内存守护：当物理内存连续超阈值且超出冷却期时，自动安全释放非前台进程工作集
            let mem_total = system.total_memory();
            if mem_total > 0 {
                let mem_pct = ((system.used_memory() as f64 / mem_total as f64) * 100.0) as f32;
                if let Some(res) = auto_guard.maybe_run(&mut system, mem_pct) {
                    tracing::info!(
                        freed_mb = res.freed_mb,
                        success = res.success,
                        skipped = res.skipped,
                        "AutoMemoryGuard triggered working set trim"
                    );
                }
            }

            // 自动后台能效模式：切后台超时开启 EcoQoS，切回前台自动恢复正常调度
            auto_eco.tick(&system, crate::memory::get_foreground_pid());

            // 插电/电池自动切换电源计划（仅在供电来源变化时触发）
            let pwr_status = crate::process_ctrl::get_power_status();
            if let Some(switched) = auto_power.tick(&pwr_status) {
                tracing::info!(
                    ?switched,
                    on_ac = ?pwr_status.on_ac_power,
                    "AutoPowerSwitcher switched Windows power plan"
                );
            }

            let snap = collect_snapshot(
                &system,
                &mut disks,
                &mut net_sampler,
                &probe_state,
                &mut gpu_sampler,
                &mut disk_io_sampler,
                &mut history,
                &auto_guard,
                &auto_eco,
                &mut trend_tracker,
                &mut sentinel,
                true,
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
            private_mb: None,
            status: "Running".into(),
            exe_path: None,
            disk_read_bps: 0,
            disk_write_bps: 0,
        }
    }

    #[test]
    fn test_app_memory_trend_tracker_detects_steady_growth() {
        let mut tracker = AppMemoryTrendTracker::new();
        let t0 = Instant::now();
        // 模拟 chrome.exe 在 4 个 15s 采样点中从 400 MB 持续涨到 520 MB，而 notepad 保持稳定
        let mut latest = Vec::new();
        for i in 0..5u64 {
            let t = t0 + Duration::from_secs(i * 15);
            let procs = vec![
                ("chrome.exe".to_string(), 400.0 + (i as f64) * 30.0),
                ("notepad.exe".to_string(), 80.0),
            ];
            latest = tracker.sample(t, &procs);
        }
        let chrome = latest
            .iter()
            .find(|t| t.name == "chrome.exe")
            .expect("chrome.exe trend should be detected");
        assert!(chrome.is_growing);
        assert!((chrome.delta_mb - 120.0).abs() < 0.1);
        assert_eq!(chrome.window_secs, 60);
        assert!(!latest.iter().any(|t| t.name == "notepad.exe"));
    }

    #[test]
    fn test_summary_net_fields_serialized() {
        // SPEC-032 + SPEC-039 + 深度资源管理契约：全部新旧键恒存在；未就绪时可空字段为字面 null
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
            memory_breakdown: crate::memory::MemoryBreakdown::default(),
            cpu_detail: CpuDetail::default(),
            disk_volumes: vec![],
            auto_trim: crate::memory::AutoTrimStats::default(),
            power_plan: crate::process_ctrl::PowerPlanInfo::default(),
            power_status: crate::process_ctrl::PowerStatus::default(),
            auto_eco: crate::process_ctrl::AutoEcoStats::default(),
            memory_trends: vec![],
            active_alert: None,
            recent_activities: vec![],
            health_checkup: crate::sentinel::HealthCheckup::default(),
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
            "memory_breakdown",
            "cpu_detail",
            "disk_volumes",
            "auto_trim",
            "power_plan",
            "power_status",
            "auto_eco",
            "memory_trends",
            "active_alert",
            "recent_activities",
            "health_checkup",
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
