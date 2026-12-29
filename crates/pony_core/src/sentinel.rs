//! 本地零 Token 异常哨兵与三档管家策略（Phase 1 / v1.0.0）。
//!
//! 职责：
//! - 持续监听 5 类真实系统痛点（持续高内存、单应用内存持续发胖、后台进程持续高 CPU 发热、
//!   拔电低电高性能、C 盘空间告急），自带防抖、冷却与全屏/演示免打扰；
//! - 按三档自主权（`AutoSafe` 省心自动 / `NotifyOnly` 仅提醒 / `Silent` 静默勿扰）产出
//!   普通人一眼能懂的中文提醒，并在 `AutoSafe` 模式下自动执行 L1 可逆低风险护航动作；
//! - 维护最近 20 条管家动态供监控页与 AI 管家首页展示，并支持「不再提醒/忽略此应用」。

use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet, VecDeque};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// 管家动态环形保留上限
const MAX_RECENT_ACTIVITIES: usize = 20;

/// 管家自主权三档模式（面向普通用户的最高层开关）
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentAutonomyMode {
    /// 省心自动托管（推荐默认）：L1 低风险可逆动作自动静默执行并留痕，L2 弹窗确认
    #[default]
    AutoSafe,
    /// 仅提醒我：不做自动写入，仅在灵动岛和面板给出人话建议与一键处理按钮
    NotifyOnly,
    /// 静默勿扰：不主动提醒、不自动干预，仅保留手动功能与基础监控
    Silent,
}

fn default_fullscreen_dnd() -> bool {
    true
}

fn default_daily_llm_limit() -> u32 {
    10
}

/// 主动桌面管家策略配置（持久化在 `PonyConfig.agent_policy`）
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentPolicyConfig {
    /// 自主权档位（默认省心自动托管）
    #[serde(default)]
    pub mode: AgentAutonomyMode,
    /// 检测到全屏游戏 / 放映演示 / 会议共享时自动暂停弹窗打扰（默认 true）
    #[serde(default = "default_fullscreen_dnd")]
    pub fullscreen_dnd: bool,
    /// 主动唤醒 LLM 的每日上限（默认 10 次，超出后无缝降级为本地规则文案）
    #[serde(default = "default_daily_llm_limit")]
    pub daily_llm_limit: u32,
    /// 永久免打扰应用列表（不区分大小写，如 `obs64.exe`）
    #[serde(default)]
    pub ignored_apps: Vec<String>,
}

impl Default for AgentPolicyConfig {
    fn default() -> Self {
        Self {
            mode: AgentAutonomyMode::AutoSafe,
            fullscreen_dnd: default_fullscreen_dnd(),
            daily_llm_limit: default_daily_llm_limit(),
            ignored_apps: Vec::new(),
        }
    }
}

impl AgentPolicyConfig {
    /// 钳制边界值并清理重复/空白免打扰应用
    pub fn sanitized(&self) -> Self {
        let mut seen = HashSet::new();
        let mut ignored_apps = Vec::new();
        for raw in &self.ignored_apps {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                continue;
            }
            if seen.insert(trimmed.to_ascii_lowercase()) {
                ignored_apps.push(trimmed.to_string());
            }
        }
        Self {
            mode: self.mode,
            fullscreen_dnd: self.fullscreen_dnd,
            daily_llm_limit: self.daily_llm_limit.clamp(0, 100),
            ignored_apps,
        }
    }

    /// 判断某个进程名是否在免打扰列表中（不区分大小写及 `.exe` 后缀）
    pub fn is_app_ignored(&self, name: &str) -> bool {
        let target = normalize_app_key(name);
        self.ignored_apps
            .iter()
            .any(|item| normalize_app_key(item) == target)
    }
}

fn normalize_app_key(name: &str) -> String {
    let lower = name.trim().to_ascii_lowercase();
    lower.strip_suffix(".exe").unwrap_or(&lower).to_string()
}

/// 面向普通用户的进程友好名称（去掉 `.exe` 并翻译常见高频软件）
pub fn friendly_app_name(raw: &str) -> String {
    let trimmed = raw.trim();
    let lower = trimmed.to_ascii_lowercase();
    match lower.as_str() {
        "chrome.exe" => "Chrome 浏览器".into(),
        "msedge.exe" => "Edge 浏览器".into(),
        "firefox.exe" => "Firefox 浏览器".into(),
        "wechat.exe" | "weixin.exe" => "微信".into(),
        "qq.exe" => "QQ".into(),
        "code.exe" => "VS Code".into(),
        "discord.exe" => "Discord".into(),
        "wps.exe" | "wpscloudsvr.exe" => "WPS".into(),
        "dingtalk.exe" => "钉钉".into(),
        "feishu.exe" | "lark.exe" => "飞书".into(),
        "cloudmusic.exe" => "网易云音乐".into(),
        "qqmusic.exe" => "QQ 音乐".into(),
        "steam.exe" | "steamwebhelper.exe" => "Steam".into(),
        _ => trimmed
            .strip_suffix(".exe")
            .or_else(|| trimmed.strip_suffix(".EXE"))
            .unwrap_or(trimmed)
            .to_string(),
    }
}

/// 检测用户当前是否处于全屏游戏 / 放映演示 / 忙碌免打扰状态
///
/// Windows 通过 `shell32.dll` 原生 `SHQueryUserNotificationState` 查询，零子进程；
/// 非 Windows 平台始终返回 `false`。
#[cfg(target_os = "windows")]
pub fn is_fullscreen_or_busy() -> bool {
    // QUERY_USER_NOTIFICATION_STATE:
    // 2 = QUNS_BUSY, 3 = QUNS_RUNNING_D3D_FULL_SCREEN, 4 = QUNS_PRESENTATION_MODE
    #[link(name = "shell32")]
    unsafe extern "system" {
        fn SHQueryUserNotificationState(pquns: *mut i32) -> i32;
    }

    let mut state: i32 = 0;
    let hr = unsafe { SHQueryUserNotificationState(&mut state) };
    hr == 0 && matches!(state, 2..=4)
}

/// 非 Windows 平台占位：始终返回 `false`
#[cfg(not(target_os = "windows"))]
pub fn is_fullscreen_or_busy() -> bool {
    false
}

/// 哨兵异常事件分类
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SentinelKind {
    /// 物理内存或提交内存持续紧张
    HighMemory,
    /// 单个应用内存短时间内持续上涨
    MemoryGrowth,
    /// 非前台应用持续高 CPU 发热
    BackgroundHighCpu,
    /// 拔电低电量但仍处于高性能模式
    BatteryHighPower,
    /// C 盘可用空间告急
    LowDiskSpace,
    /// 开机自启软件常驻内存过重
    HeavyStartupFootprint,
}

/// 哨兵建议或已自动执行的安全动作
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum SentinelAction {
    /// 全局一键释放闲置内存
    TrimMemory,
    /// 定向释放某应用全部进程闲置内存
    TrimApp { app_name: String },
    /// 为后台高耗电进程开启能效模式（EcoQoS）
    EnableEcoMode { pid: u32, name: String },
    /// 切换系统电源计划为节能模式
    SwitchPowerPlan {
        plan: crate::process_ctrl::PowerPlanKind,
    },
    /// 打开空间页引导清理 C 盘
    OpenSpaceClean,
    /// 打开自启页引导关闭冗余自启项
    OpenStartup,
}

/// 一条面向普通用户的管家提醒或自动护航回执
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SentinelAlert {
    pub id: String,
    pub kind: SentinelKind,
    /// 严重级别（`warning` / `critical` / `info`）
    pub level: String,
    /// 一句话人话标题（供胶囊灵动岛与顶部横幅直接展示）
    pub title: String,
    /// 普通人能秒懂的原因说明
    pub message: String,
    /// 关联的应用原始进程名（用于「别管这个软件」一键加入忽略列表）
    #[serde(default)]
    pub target_app: Option<String>,
    /// 建议的一键处理动作
    pub action: SentinelAction,
    /// 一键按钮文案（如「一键加速」「帮它瘦身」「切省电」）
    pub action_label: String,
    /// 是否已由管家在 `AutoSafe` 模式下自动静默处理
    #[serde(default)]
    pub auto_handled: bool,
    /// 自动处理后的效果说明（如有）
    #[serde(default)]
    pub auto_result: Option<String>,
    /// 产生时间戳（Unix 秒）
    pub created_epoch_secs: u64,
}

/// 单周期喂给哨兵的精简系统观测输入（纯数据，便于跨平台单测）
#[derive(Clone, Debug)]
pub struct SentinelInput<'a> {
    pub now: Instant,
    pub epoch_secs: u64,
    pub mem_used_pct: f32,
    pub commit_used_pct: f32,
    pub disk_c_free_gb: f64,
    pub disk_c_used_pct: f32,
    pub foreground_pid: Option<u32>,
    pub fullscreen_busy: bool,
    pub power_plan: crate::process_ctrl::PowerPlanKind,
    pub power_status: &'a crate::process_ctrl::PowerStatus,
    pub top_mem_app: Option<(&'a str, f64)>,
    pub growing_app: Option<(&'a str, f64)>,
    /// 非前台且非受保护的最高 CPU 进程 `(pid, name, cpu_pct)`
    pub top_bg_cpu_proc: Option<(u32, &'a str, f32)>,
    /// 已启用第三方开机自启项当前的常驻物理内存总计（MB）
    pub startup_resident_mb: f64,
    /// 常驻内存最高的前 3 个开机自启应用友好名称
    pub startup_top_apps: &'a [String],
}

/// 自动托管执行回调抽象（真实运行接 Win32，单测可注入 mock）
pub trait SentinelExecutor {
    fn enable_eco_mode(&mut self, pid: u32, name: &str) -> Result<String, String>;
    fn switch_power_plan(
        &mut self,
        plan: crate::process_ctrl::PowerPlanKind,
    ) -> Result<String, String>;
}

/// 真实系统执行器（直接调用 `process_ctrl` Win32 原生 API）
pub struct RealSentinelExecutor;

impl SentinelExecutor for RealSentinelExecutor {
    fn enable_eco_mode(&mut self, pid: u32, name: &str) -> Result<String, String> {
        crate::process_ctrl::set_efficiency_mode(pid, name, true).map(|r| r.message)
    }

    fn switch_power_plan(
        &mut self,
        plan: crate::process_ctrl::PowerPlanKind,
    ) -> Result<String, String> {
        crate::process_ctrl::set_power_plan(plan).map(|p| format!("已自动切换为「{}」", p.label))
    }
}

/// 本地零 Token 哨兵引擎：负责防抖检测、冷却控制、L1 自动护航与活动记录
#[derive(Debug)]
pub struct SentinelEngine {
    config: AgentPolicyConfig,
    high_mem_streak: u32,
    bg_cpu_streak: (Option<String>, u32),
    cooldowns: HashMap<SentinelKind, Instant>,
    active_alert: Option<SentinelAlert>,
    recent_activities: VecDeque<SentinelAlert>,
    seq: u64,
}

impl SentinelEngine {
    pub fn new(config: AgentPolicyConfig) -> Self {
        Self {
            config: config.sanitized(),
            high_mem_streak: 0,
            bg_cpu_streak: (None, 0),
            cooldowns: HashMap::new(),
            active_alert: None,
            recent_activities: VecDeque::with_capacity(MAX_RECENT_ACTIVITIES),
            seq: 0,
        }
    }

    pub fn update_config(&mut self, config: AgentPolicyConfig) {
        self.config = config.sanitized();
        if self.config.mode == AgentAutonomyMode::Silent {
            self.active_alert = None;
        }
    }

    pub fn config(&self) -> &AgentPolicyConfig {
        &self.config
    }

    pub fn active_alert(&self) -> Option<SentinelAlert> {
        self.active_alert.clone()
    }

    pub fn recent_activities(&self) -> Vec<SentinelAlert> {
        self.recent_activities.iter().cloned().collect()
    }

    /// 忽略当前提醒；若传入 `ignore_app`，同时加入本地内存忽略名单（调用方负责持久化）
    pub fn dismiss_alert(&mut self, id: &str, ignore_app: Option<&str>) {
        if let Some(app) = ignore_app
            && !app.trim().is_empty()
            && !self.config.is_app_ignored(app)
        {
            self.config.ignored_apps.push(app.trim().to_string());
        }
        if self
            .active_alert
            .as_ref()
            .is_some_and(|a| a.id == id || id.is_empty())
        {
            self.active_alert = None;
        }
    }

    fn in_cooldown(&self, kind: SentinelKind, now: Instant, duration: Duration) -> bool {
        self.cooldowns
            .get(&kind)
            .is_some_and(|last| now.saturating_duration_since(*last) < duration)
    }

    fn next_id(&mut self, kind: SentinelKind) -> String {
        self.seq = self.seq.saturating_add(1);
        format!("{kind:?}-{}", self.seq).to_ascii_lowercase()
    }

    fn push_activity(&mut self, alert: SentinelAlert, set_active: bool) {
        if self.recent_activities.len() == MAX_RECENT_ACTIVITIES {
            self.recent_activities.pop_front();
        }
        self.recent_activities.push_back(alert.clone());
        if set_active {
            self.active_alert = Some(alert);
        }
    }

    /// 推进一个哨兵检测周期
    pub fn evaluate<E: SentinelExecutor>(&mut self, input: &SentinelInput<'_>, exec: &mut E) {
        if self.config.mode == AgentAutonomyMode::Silent {
            self.high_mem_streak = 0;
            self.bg_cpu_streak = (None, 0);
            self.active_alert = None;
            return;
        }

        // 全屏游戏 / 放映演示 / 会议共享时暂停打扰
        if self.config.fullscreen_dnd && input.fullscreen_busy {
            return;
        }

        let auto_safe = self.config.mode == AgentAutonomyMode::AutoSafe;
        let now = input.now;

        // 1) 持续高内存（物理 ≥ 88% 或提交 ≥ 90%，连续 3 周期，冷却 20 分钟）
        if input.mem_used_pct >= 88.0 || input.commit_used_pct >= 90.0 {
            self.high_mem_streak = self.high_mem_streak.saturating_add(1);
        } else {
            self.high_mem_streak = 0;
        }
        if self.high_mem_streak >= 3
            && !self.in_cooldown(SentinelKind::HighMemory, now, Duration::from_secs(20 * 60))
        {
            self.cooldowns.insert(SentinelKind::HighMemory, now);
            self.high_mem_streak = 0;
            let (title, message, target_app) = match input.top_mem_app {
                Some((app, mb)) if !self.config.is_app_ignored(app) => {
                    let friendly = friendly_app_name(app);
                    let mem_str = if mb >= 1024.0 {
                        format!("{:.1} GB", mb / 1024.0)
                    } else {
                        format!("{} MB", mb.round() as u64)
                    };
                    (
                        format!(
                            "内存占用 {:.0}% · {friendly} 占了 {mem_str}",
                            input.mem_used_pct
                        ),
                        format!(
                            "当前内存很紧张，{friendly} 占用了 {mem_str}，点一下可安全释放闲置内存"
                        ),
                        Some(app.to_string()),
                    )
                }
                _ => (
                    format!("内存占用已达 {:.0}%，电脑容易变卡", input.mem_used_pct),
                    "建议立即释放后台闲置内存，或关闭暂时不用的浏览器标签页".into(),
                    None,
                ),
            };
            let id = self.next_id(SentinelKind::HighMemory);
            self.push_activity(
                SentinelAlert {
                    id,
                    kind: SentinelKind::HighMemory,
                    level: if input.mem_used_pct >= 92.0 {
                        "critical".into()
                    } else {
                        "warning".into()
                    },
                    title,
                    message,
                    target_app,
                    action: SentinelAction::TrimMemory,
                    action_label: "一键加速".into(),
                    auto_handled: false,
                    auto_result: None,
                    created_epoch_secs: input.epoch_secs,
                },
                true,
            );
            return;
        }

        // 2) 单个应用短时间内持续“发胖”（净增 ≥ 180 MB，冷却 30 分钟）
        if let Some((app, delta_mb)) = input.growing_app
            && delta_mb >= 180.0
            && !self.config.is_app_ignored(app)
            && !self.in_cooldown(
                SentinelKind::MemoryGrowth,
                now,
                Duration::from_secs(30 * 60),
            )
        {
            self.cooldowns.insert(SentinelKind::MemoryGrowth, now);
            let friendly = friendly_app_name(app);
            let id = self.next_id(SentinelKind::MemoryGrowth);
            self.push_activity(
                SentinelAlert {
                    id,
                    kind: SentinelKind::MemoryGrowth,
                    level: "warning".into(),
                    title: format!("{friendly} 刚才悄悄多占了 {} MB", delta_mb.round() as u64),
                    message: format!(
                        "{friendly} 内存持续上涨，点一下可帮它安全瘦身（不会关闭程序）"
                    ),
                    target_app: Some(app.to_string()),
                    action: SentinelAction::TrimApp {
                        app_name: app.to_string(),
                    },
                    action_label: "帮它瘦身".into(),
                    auto_handled: false,
                    auto_result: None,
                    created_epoch_secs: input.epoch_secs,
                },
                true,
            );
            return;
        }

        // 3) 非前台应用持续高 CPU 发热（≥ 35% 连续 4 周期，冷却 30 分钟）
        if let Some((pid, app, cpu_pct)) = input.top_bg_cpu_proc
            && cpu_pct >= 35.0
            && input.foreground_pid != Some(pid)
            && !crate::process_ctrl::is_protected_process(pid, app)
            && !self.config.is_app_ignored(app)
        {
            let norm = normalize_app_key(app);
            if self.bg_cpu_streak.0.as_deref() == Some(norm.as_str()) {
                self.bg_cpu_streak.1 = self.bg_cpu_streak.1.saturating_add(1);
            } else {
                self.bg_cpu_streak = (Some(norm), 1);
            }
            if self.bg_cpu_streak.1 >= 4
                && !self.in_cooldown(
                    SentinelKind::BackgroundHighCpu,
                    now,
                    Duration::from_secs(30 * 60),
                )
            {
                self.cooldowns.insert(SentinelKind::BackgroundHighCpu, now);
                self.bg_cpu_streak = (None, 0);
                let friendly = friendly_app_name(app);
                let id = self.next_id(SentinelKind::BackgroundHighCpu);

                let (auto_handled, auto_result, title, message) = if auto_safe {
                    match exec.enable_eco_mode(pid, app) {
                        Ok(msg) => (
                            true,
                            Some(msg),
                            format!("已帮 {friendly} 后台降温（原 CPU {:.0}%）", cpu_pct),
                            format!(
                                "{friendly} 在后台持续高耗电，管家已自动为它开启省电模式，切回前台自动恢复"
                            ),
                        ),
                        Err(_) => (
                            false,
                            None,
                            format!("{friendly} 在后台持续耗电（CPU {:.0}%）", cpu_pct),
                            format!("{friendly} 正在后台高负载运行，容易导致笔记本发热掉电"),
                        ),
                    }
                } else {
                    (
                        false,
                        None,
                        format!("{friendly} 在后台持续耗电（CPU {:.0}%）", cpu_pct),
                        format!("{friendly} 正在后台高负载运行，点一下可让它进入后台省电模式"),
                    )
                };

                self.push_activity(
                    SentinelAlert {
                        id,
                        kind: SentinelKind::BackgroundHighCpu,
                        level: if auto_handled {
                            "info".into()
                        } else {
                            "warning".into()
                        },
                        title,
                        message,
                        target_app: Some(app.to_string()),
                        action: SentinelAction::EnableEcoMode {
                            pid,
                            name: app.to_string(),
                        },
                        action_label: "后台省电".into(),
                        auto_handled,
                        auto_result,
                        created_epoch_secs: input.epoch_secs,
                    },
                    !auto_handled,
                );
                return;
            }
        } else {
            self.bg_cpu_streak = (None, 0);
        }

        // 4) 拔电低电量但仍处于高性能模式（电池供电、电量 ≤ 40%，冷却 60 分钟）
        if input.power_status.has_battery
            && input.power_status.on_ac_power == Some(false)
            && input.power_status.battery_pct.is_some_and(|pct| pct <= 40)
            && matches!(
                input.power_plan,
                crate::process_ctrl::PowerPlanKind::HighPerformance
                    | crate::process_ctrl::PowerPlanKind::UltimatePerformance
            )
            && !self.in_cooldown(
                SentinelKind::BatteryHighPower,
                now,
                Duration::from_secs(60 * 60),
            )
        {
            self.cooldowns.insert(SentinelKind::BatteryHighPower, now);
            let pct = input.power_status.battery_pct.unwrap_or(0);
            let id = self.next_id(SentinelKind::BatteryHighPower);
            let (auto_handled, auto_result, title, message) = if auto_safe {
                match exec.switch_power_plan(crate::process_ctrl::PowerPlanKind::PowerSaver) {
                    Ok(msg) => (
                        true,
                        Some(msg),
                        format!("电量剩 {pct}%，已自动切回省电模式"),
                        "检测到拔电低电量但仍为高性能模式，管家已自动切换省电延长续航".into(),
                    ),
                    Err(_) => (
                        false,
                        None,
                        format!("电量剩 {pct}%，仍在高性能模式"),
                        "当前未插电且电量偏低，建议切回节能模式延长续航".into(),
                    ),
                }
            } else {
                (
                    false,
                    None,
                    format!("电量剩 {pct}%，仍在高性能模式"),
                    "当前未插电且电量偏低，点一下切回节能模式延长续航".into(),
                )
            };
            self.push_activity(
                SentinelAlert {
                    id,
                    kind: SentinelKind::BatteryHighPower,
                    level: if auto_handled {
                        "info".into()
                    } else {
                        "warning".into()
                    },
                    title,
                    message,
                    target_app: None,
                    action: SentinelAction::SwitchPowerPlan {
                        plan: crate::process_ctrl::PowerPlanKind::PowerSaver,
                    },
                    action_label: "切省电模式".into(),
                    auto_handled,
                    auto_result,
                    created_epoch_secs: input.epoch_secs,
                },
                !auto_handled,
            );
            return;
        }

        // 5) C 盘空间告急（剩余 < 15 GB 或占用 ≥ 90%，冷却 12 小时）
        if input.disk_c_free_gb > 0.0
            && (input.disk_c_free_gb < 15.0 || input.disk_c_used_pct >= 90.0)
            && !self.in_cooldown(
                SentinelKind::LowDiskSpace,
                now,
                Duration::from_secs(12 * 60 * 60),
            )
        {
            self.cooldowns.insert(SentinelKind::LowDiskSpace, now);
            let id = self.next_id(SentinelKind::LowDiskSpace);
            self.push_activity(
                SentinelAlert {
                    id,
                    kind: SentinelKind::LowDiskSpace,
                    level: if input.disk_c_free_gb < 8.0 {
                        "critical".into()
                    } else {
                        "warning".into()
                    },
                    title: format!("C 盘空间紧张（仅剩 {:.1} GB）", input.disk_c_free_gb),
                    message: "C 盘空间不足会影响系统虚拟内存与流畅度，点一下查看可安全清理的垃圾"
                        .into(),
                    target_app: None,
                    action: SentinelAction::OpenSpaceClean,
                    action_label: "去清理空间".into(),
                    auto_handled: false,
                    auto_result: None,
                    created_epoch_secs: input.epoch_secs,
                },
                true,
            );
            return;
        }

        // 6) 开机自启软件常驻内存过重（已启用第三方自启合计 ≥ 1.5 GB，冷却 24 小时）
        if input.startup_resident_mb >= 1536.0
            && !self.in_cooldown(
                SentinelKind::HeavyStartupFootprint,
                now,
                Duration::from_secs(24 * 60 * 60),
            )
        {
            self.cooldowns
                .insert(SentinelKind::HeavyStartupFootprint, now);
            let gb = input.startup_resident_mb / 1024.0;
            let apps_desc = if input.startup_top_apps.is_empty() {
                "多个开机自启软件".to_string()
            } else {
                input
                    .startup_top_apps
                    .iter()
                    .take(3)
                    .cloned()
                    .collect::<Vec<_>>()
                    .join("、")
            };
            let id = self.next_id(SentinelKind::HeavyStartupFootprint);
            self.push_activity(
                SentinelAlert {
                    id,
                    kind: SentinelKind::HeavyStartupFootprint,
                    level: "warning".into(),
                    title: format!("开机自启常驻占了 {gb:.1} GB 内存"),
                    message: format!("{apps_desc} 开机就在后台常驻，关掉不常用的能省不少内存"),
                    target_app: None,
                    action: SentinelAction::OpenStartup,
                    action_label: "管理自启".into(),
                    auto_handled: false,
                    auto_result: None,
                    created_epoch_secs: input.epoch_secs,
                },
                true,
            );
        }
    }
}

/// 获取当前 Unix 秒级时间戳（供监控循环调用）
pub fn now_epoch_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// 每日主动唤醒 LLM 的调用预算门控（按天自动重置，防意外消耗 API 额度）
#[derive(Clone, Debug, Default)]
pub struct DailyLlmBudget {
    day_index: u64,
    used: u32,
}

impl DailyLlmBudget {
    pub fn new() -> Self {
        Self::default()
    }

    fn sync_day(&mut self, epoch_secs: u64) {
        let today = epoch_secs / 86_400;
        if self.day_index != today {
            self.day_index = today;
            self.used = 0;
        }
    }

    /// 尝试消耗 1 次今日主动唤醒额度；若已达 `daily_limit` 返回 `false`
    pub fn try_consume(&mut self, epoch_secs: u64, daily_limit: u32) -> bool {
        self.sync_day(epoch_secs);
        if self.used >= daily_limit {
            return false;
        }
        self.used = self.used.saturating_add(1);
        true
    }

    /// 查询今日剩余主动唤醒额度
    pub fn remaining(&mut self, epoch_secs: u64, daily_limit: u32) -> u32 {
        self.sync_day(epoch_secs);
        daily_limit.saturating_sub(self.used)
    }
}

/// 面向普通用户的一键场景模式包
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScenePreset {
    /// 办公省电：省心自动托管 + 内存守护 85% + 后台自动节能 + 节能电源计划
    OfficeSaver,
    /// 高性能创作：仅提醒不打断 + 内存守护 90%（护前台）+ 高性能电源计划
    CreatorPerf,
    /// 游戏免打扰：静默勿扰 + 全屏免打扰 + 暂停自动整理/节能防掉帧 + 高性能电源计划
    GamingDnd,
}

impl ScenePreset {
    /// 面向用户的中文名称
    pub const fn display_zh(self) -> &'static str {
        match self {
            Self::OfficeSaver => "办公省电",
            Self::CreatorPerf => "高性能创作",
            Self::GamingDnd => "游戏免打扰",
        }
    }
}

/// 将一键场景模式应用到统一配置，返回需要同步切换的目标 Windows 电源计划
pub fn apply_scene_preset_to_config(
    preset: ScenePreset,
    cfg: &mut crate::cleaner::PonyConfig,
) -> crate::process_ctrl::PowerPlanKind {
    cfg.active_scene = Some(preset);
    match preset {
        ScenePreset::OfficeSaver => {
            cfg.agent_policy.mode = AgentAutonomyMode::AutoSafe;
            cfg.agent_policy.fullscreen_dnd = true;
            cfg.memory_guard.enabled = true;
            cfg.memory_guard.threshold_pct = 85;
            cfg.memory_guard.exclude_foreground = true;
            cfg.auto_eco.enabled = true;
            cfg.auto_eco.background_delay_secs = 30;
            if cfg.auto_eco.apps.is_empty() {
                cfg.auto_eco.apps = vec![
                    "WeChat.exe".into(),
                    "msedge.exe".into(),
                    "chrome.exe".into(),
                ];
            }
            crate::process_ctrl::PowerPlanKind::PowerSaver
        }
        ScenePreset::CreatorPerf => {
            cfg.agent_policy.mode = AgentAutonomyMode::NotifyOnly;
            cfg.agent_policy.fullscreen_dnd = true;
            cfg.memory_guard.enabled = true;
            cfg.memory_guard.threshold_pct = 90;
            cfg.memory_guard.exclude_foreground = true;
            cfg.auto_eco.enabled = false;
            crate::process_ctrl::PowerPlanKind::HighPerformance
        }
        ScenePreset::GamingDnd => {
            cfg.agent_policy.mode = AgentAutonomyMode::Silent;
            cfg.agent_policy.fullscreen_dnd = true;
            cfg.memory_guard.enabled = false;
            cfg.auto_eco.enabled = false;
            crate::process_ctrl::PowerPlanKind::HighPerformance
        }
    }
}

/// 零延迟实时电脑健康体检报告（0–100 分 + 一句话人话结论 + 最多 3 条建议）
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct HealthCheckup {
    pub score: u8,
    /// 等级：`good` / `fair` / `poor`
    pub grade: String,
    pub headline: String,
    #[serde(default)]
    pub tips: Vec<String>,
}

/// 基于当前系统指标零开销计算实时健康分与普通人能懂的建议
pub fn compute_health_checkup(
    cpu_pct: f32,
    mem_pct: f32,
    commit_pct: f32,
    disk_c_free_gb: f64,
    growing_apps: usize,
) -> HealthCheckup {
    let mut score: i32 = 100;
    let mut tips = Vec::new();

    if mem_pct >= 90.0 || commit_pct >= 92.0 {
        score -= 35;
        tips.push(format!(
            "内存占用已达 {:.0}%，建议立即一键加速释放后台内存",
            mem_pct
        ));
    } else if mem_pct >= 80.0 || commit_pct >= 85.0 {
        score -= 18;
        tips.push(format!(
            "内存偏紧（{:.0}%），可关闭闲置浏览器标签或开启后台省电",
            mem_pct
        ));
    } else if mem_pct >= 70.0 {
        score -= 6;
    }

    if cpu_pct >= 80.0 {
        score -= 20;
        tips.push(format!(
            "处理器负载偏高（{:.0}%），注意是否有后台软件持续发热",
            cpu_pct
        ));
    } else if cpu_pct >= 55.0 {
        score -= 8;
    }

    if disk_c_free_gb > 0.0 && disk_c_free_gb < 15.0 {
        score -= 22;
        tips.push(format!(
            "C 盘剩余空间仅 {:.1} GB，建议去「空间」页安全清理垃圾",
            disk_c_free_gb
        ));
    } else if disk_c_free_gb > 0.0 && disk_c_free_gb < 30.0 {
        score -= 8;
        tips.push(format!(
            "C 盘剩余 {:.1} GB，可定期清理临时文件与着色器缓存",
            disk_c_free_gb
        ));
    }

    if growing_apps > 0 {
        score -= (growing_apps as i32 * 6).min(15);
        tips.push(format!(
            "检测到 {growing_apps} 个软件内存持续上涨，建议帮它瘦身"
        ));
    }

    let final_score = score.clamp(10, 100) as u8;
    let (grade, headline) = if final_score >= 85 {
        ("good", "电脑状态很轻松，运行流畅")
    } else if final_score >= 65 {
        ("fair", "整体平稳，有几项小优化可以让它更轻快")
    } else {
        ("poor", "当前资源压力偏高，建议立即让管家帮您减负")
    };

    tips.truncate(3);
    HealthCheckup {
        score: final_score,
        grade: grade.into(),
        headline: headline.into(),
        tips,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::process_ctrl::{PowerPlanKind, PowerStatus};

    #[derive(Default)]
    struct MockExec {
        eco_calls: Vec<(u32, String)>,
        power_calls: Vec<PowerPlanKind>,
    }

    impl SentinelExecutor for MockExec {
        fn enable_eco_mode(&mut self, pid: u32, name: &str) -> Result<String, String> {
            self.eco_calls.push((pid, name.to_string()));
            Ok(format!("eco:{name}"))
        }

        fn switch_power_plan(&mut self, plan: PowerPlanKind) -> Result<String, String> {
            self.power_calls.push(plan);
            Ok(format!("plan:{plan:?}"))
        }
    }

    fn base_input<'a>(now: Instant, ps: &'a PowerStatus) -> SentinelInput<'a> {
        SentinelInput {
            now,
            epoch_secs: 1_700_000_000,
            mem_used_pct: 55.0,
            commit_used_pct: 60.0,
            disk_c_free_gb: 80.0,
            disk_c_used_pct: 60.0,
            foreground_pid: Some(100),
            fullscreen_busy: false,
            power_plan: PowerPlanKind::Balanced,
            power_status: ps,
            top_mem_app: Some(("chrome.exe", 2400.0)),
            growing_app: None,
            top_bg_cpu_proc: None,
            startup_resident_mb: 0.0,
            startup_top_apps: &[],
        }
    }

    #[test]
    fn test_friendly_app_name_and_ignored_match() {
        assert_eq!(friendly_app_name("chrome.exe"), "Chrome 浏览器");
        assert_eq!(friendly_app_name("WeChat.exe"), "微信");
        assert_eq!(friendly_app_name("MyApp.exe"), "MyApp");

        let cfg = AgentPolicyConfig {
            ignored_apps: vec!["obs64.exe".into()],
            ..AgentPolicyConfig::default()
        };
        assert!(cfg.is_app_ignored("OBS64.EXE"));
        assert!(cfg.is_app_ignored("obs64"));
        assert!(!cfg.is_app_ignored("chrome.exe"));
    }

    #[test]
    fn test_high_memory_requires_3_cycles_and_respects_cooldown() {
        let mut engine = SentinelEngine::new(AgentPolicyConfig::default());
        let mut exec = MockExec::default();
        let ps = PowerStatus::default();
        let t0 = Instant::now();

        for i in 0..2 {
            let mut inp = base_input(t0 + Duration::from_secs(i * 2), &ps);
            inp.mem_used_pct = 91.0;
            engine.evaluate(&inp, &mut exec);
            assert!(engine.active_alert().is_none());
        }

        let mut inp = base_input(t0 + Duration::from_secs(6), &ps);
        inp.mem_used_pct = 91.0;
        engine.evaluate(&inp, &mut exec);
        let alert = engine
            .active_alert()
            .expect("should emit HighMemory alert on 3rd cycle");
        assert_eq!(alert.kind, SentinelKind::HighMemory);
        assert!(alert.title.contains("Chrome 浏览器"));

        // 忽略后在冷却期内不再重复触发
        engine.dismiss_alert(&alert.id, None);
        assert!(engine.active_alert().is_none());
        for i in 0..4 {
            let mut inp2 = base_input(t0 + Duration::from_secs(10 + i * 2), &ps);
            inp2.mem_used_pct = 93.0;
            engine.evaluate(&inp2, &mut exec);
        }
        assert!(engine.active_alert().is_none());
    }

    #[test]
    fn test_auto_safe_auto_throttles_background_high_cpu() {
        let mut engine = SentinelEngine::new(AgentPolicyConfig::default());
        let mut exec = MockExec::default();
        let ps = PowerStatus::default();
        let t0 = Instant::now();

        for i in 0..4 {
            let mut inp = base_input(t0 + Duration::from_secs(i * 2), &ps);
            inp.top_bg_cpu_proc = Some((5001, "WeChat.exe", 42.0));
            engine.evaluate(&inp, &mut exec);
        }
        assert_eq!(exec.eco_calls, vec![(5001, "WeChat.exe".to_string())]);
        let activities = engine.recent_activities();
        assert_eq!(activities.len(), 1);
        assert!(activities[0].auto_handled);
        // 自动处置完成不阻塞 active_alert 弹窗
        assert!(engine.active_alert().is_none());
    }

    #[test]
    fn test_fullscreen_dnd_and_silent_mode_suppress_alerts() {
        let mut engine = SentinelEngine::new(AgentPolicyConfig::default());
        let mut exec = MockExec::default();
        let ps = PowerStatus::default();
        let t0 = Instant::now();

        let mut inp = base_input(t0, &ps);
        inp.fullscreen_busy = true;
        inp.growing_app = Some(("msedge.exe", 350.0));
        engine.evaluate(&inp, &mut exec);
        assert!(engine.active_alert().is_none());

        engine.update_config(AgentPolicyConfig {
            mode: AgentAutonomyMode::Silent,
            ..AgentPolicyConfig::default()
        });
        inp.fullscreen_busy = false;
        engine.evaluate(&inp, &mut exec);
        assert!(engine.active_alert().is_none());
    }

    #[test]
    fn test_daily_llm_budget_enforces_limit_and_resets_next_day() {
        let mut budget = DailyLlmBudget::new();
        let day1 = 1_700_000_000u64;
        assert!(budget.try_consume(day1, 2));
        assert!(budget.try_consume(day1 + 60, 2));
        assert!(!budget.try_consume(day1 + 120, 2));
        assert_eq!(budget.remaining(day1 + 120, 2), 0);

        // 跨日自动重置
        let day2 = day1 + 86_400;
        assert_eq!(budget.remaining(day2, 2), 2);
        assert!(budget.try_consume(day2, 2));
        assert_eq!(budget.remaining(day2, 2), 1);
    }

    #[test]
    fn test_scene_presets_apply_expected_policies() {
        let mut cfg = crate::cleaner::PonyConfig::default();

        let p1 = apply_scene_preset_to_config(ScenePreset::OfficeSaver, &mut cfg);
        assert_eq!(p1, PowerPlanKind::PowerSaver);
        assert_eq!(cfg.agent_policy.mode, AgentAutonomyMode::AutoSafe);
        assert!(cfg.auto_eco.enabled);
        assert!(!cfg.auto_eco.apps.is_empty());

        let p2 = apply_scene_preset_to_config(ScenePreset::CreatorPerf, &mut cfg);
        assert_eq!(p2, PowerPlanKind::HighPerformance);
        assert_eq!(cfg.agent_policy.mode, AgentAutonomyMode::NotifyOnly);
        assert!(!cfg.auto_eco.enabled);
        assert_eq!(cfg.memory_guard.threshold_pct, 90);

        let p3 = apply_scene_preset_to_config(ScenePreset::GamingDnd, &mut cfg);
        assert_eq!(p3, PowerPlanKind::HighPerformance);
        assert_eq!(cfg.agent_policy.mode, AgentAutonomyMode::Silent);
        assert!(!cfg.memory_guard.enabled);
    }

    #[test]
    fn test_compute_health_checkup_grades() {
        let good = compute_health_checkup(15.0, 48.0, 52.0, 120.0, 0);
        assert!(good.score >= 85);
        assert_eq!(good.grade, "good");

        let poor = compute_health_checkup(85.0, 93.0, 94.0, 9.0, 2);
        assert!(poor.score < 65);
        assert_eq!(poor.grade, "poor");
        assert!(!poor.tips.is_empty());
    }

    #[test]
    fn test_heavy_startup_footprint_triggers_once_per_day() {
        let mut engine = SentinelEngine::new(AgentPolicyConfig::default());
        let mut exec = MockExec::default();
        let ps = PowerStatus::default();
        let t0 = Instant::now();
        let apps = vec!["微信".to_string(), "钉钉".to_string()];

        let mut inp = base_input(t0, &ps);
        inp.startup_resident_mb = 2150.0;
        inp.startup_top_apps = &apps;
        engine.evaluate(&inp, &mut exec);

        let alert = engine
            .active_alert()
            .expect("should emit HeavyStartupFootprint alert");
        assert_eq!(alert.kind, SentinelKind::HeavyStartupFootprint);
        assert_eq!(alert.action, SentinelAction::OpenStartup);
        assert!(alert.message.contains("微信"));

        // 冷却期内（24 小时）忽略后不重复触发
        engine.dismiss_alert(&alert.id, None);
        let mut inp2 = base_input(t0 + Duration::from_secs(3600), &ps);
        inp2.startup_resident_mb = 2400.0;
        inp2.startup_top_apps = &apps;
        engine.evaluate(&inp2, &mut exec);
        assert!(engine.active_alert().is_none());
    }
}
