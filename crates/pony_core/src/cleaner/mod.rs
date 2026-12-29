use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};
use tokio_util::sync::CancellationToken;

const BATCH_SIZE: usize = 500;
/// 全局扫描结果上限
const MAX_SCAN_ITEMS: u64 = 300_000;
/// 每 target 扫描上限
const MAX_ITEMS_PER_TARGET: u64 = 50_000;
/// UWP 包枚举上限
const MAX_UWP_PACKAGES: usize = 50;
/// 日志过期天数
const LOG_EXPIRY_DAYS: i64 = 90;
/// 默认扫描深度
const DEFAULT_MAX_DEPTH: usize = 10;
/// 扫描并行度（target 分组数，TASK-027）
const SCAN_PARALLELISM: usize = 4;

/// 安全级别
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SafetyLevel {
    Safe,
    Confirm,
    Forbidden,
}

/// 清理目标分类，序列化为小写 JSON
/// 前端类型: type Category = 'temp' | 'cache' | 'browser_cache' | 'system_cache' | 'logs' | 'prefetch' | 'old_install' | 'app_cache' | 'dev_cache'
/// （recycle_bin 枚举保留用于配置兼容，但 TASK-028 起不再作为扫描目标；
///   cache 变体保留用于旧 config.json 兼容反序列化，内置目标已迁移到 browser_cache/system_cache）
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Category {
    Temp,
    /// 旧混合缓存分类（浏览器 + 系统缓存混装），仅兼容旧配置，新代码勿用
    Cache,
    /// 浏览器缓存（Chrome/Edge/Firefox/IE 磁盘缓存）
    BrowserCache,
    /// 系统缓存（Windows 更新下载、驱动备份、资源管理器/UWP 缓存等）
    SystemCache,
    Logs,
    Prefetch,
    RecycleBin,
    OldInstall,
    /// 应用缓存（Discord/Steam/微信/QQ/Electron 等）
    AppCache,
    /// 开发工具缓存（npm/pip/cargo/gradle 等）
    DevCache,
}

impl Category {
    pub fn default_min_size(&self) -> u64 {
        match self {
            Category::Cache | Category::BrowserCache | Category::SystemCache => 512,
            Category::Logs => 4096,
            _ => 1024,
        }
    }
}

impl fmt::Display for Category {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let s = match self {
            Category::Temp => "temp",
            Category::Cache => "cache",
            Category::BrowserCache => "browser_cache",
            Category::SystemCache => "system_cache",
            Category::Logs => "logs",
            Category::Prefetch => "prefetch",
            Category::RecycleBin => "recycle_bin",
            Category::OldInstall => "old_install",
            Category::AppCache => "app_cache",
            Category::DevCache => "dev_cache",
        };
        write!(f, "{s}")
    }
}

/// 浏览器 profile 匹配配置
#[derive(Clone, Debug)]
pub struct BrowserProfileConfig {
    pub profile_patterns: Vec<String>,
    pub cache_subdirs: Vec<String>,
}

/// 可清理项
#[derive(Clone, Debug, Serialize)]
pub struct CleanItem {
    pub path: PathBuf,
    pub size_bytes: u64,
    pub level: SafetyLevel,
    pub category: String,
    /// 所属扫描目标的中文描述（如「旧驱动备份」），供高级区按目标语义分组展示，
    /// 避免与一级分类同名混淆
    #[serde(default)]
    pub label: String,
}

/// 类型化的扫描警告
#[derive(Clone, Debug)]
pub enum ScanWarning {
    MaxItemsReached {
        target_id: String,
        items: u64,
    },
    PermissionDenied {
        target_id: String,
        path: String,
    },
    GlobNoMatch {
        target_id: String,
        pattern: String,
    },
    ServiceStopFailed {
        target_id: String,
        service: String,
        reason: String,
    },
    EnvInjectionDetected {
        target_id: String,
        path: String,
    },
    /// 目录枚举受限（jwalk 层错误被静默丢弃的可见化）：count 为丢弃数，
    /// first_error 为首个错误（已排除 os error 2/3 的良性消失竞态）
    EnumErrors {
        target_id: String,
        count: u64,
        first_error: String,
    },
}

/// 扫描进度事件
#[derive(Clone, Debug)]
pub enum ScanEvent {
    Progress {
        scanned: u64,
        current: String,
    },
    ItemsFound {
        items: Vec<CleanItem>,
        batch_complete: bool,
    },
    Done {
        total_items: u64,
        total_bytes: u64,
        skipped_small: u64,
    },
    Cancelled,
    Warning(ScanWarning),
}

/// 清理命令
#[derive(Debug)]
pub enum CleanCommand {
    Execute(Vec<PathBuf>),
    EmptyRecycleBin,
    CancelScan,
    Shutdown,
}

/// 删除进度事件
#[derive(Clone, Debug, Serialize)]
pub struct DeleteProgress {
    pub done: u64,
    pub total: u64,
    pub current: String,
}
#[derive(Clone, Debug, Default, Serialize)]
pub struct DeleteResult {
    pub success: u64,
    pub failed: u64,
    pub errors: Vec<String>,
}

/// 扫描目标
#[derive(Clone, Debug)]
pub struct ScanTarget {
    pub id: String,
    pub path: String,
    pub level: SafetyLevel,
    pub category: Category,
    pub description: String,
    pub min_size: u64,
    pub max_items_per_target: u64,
    pub max_depth: usize,
    pub glob_include: Option<Vec<String>>,
    pub glob_exclude: Option<Vec<String>>,
    pub requires_service_stop: Option<String>,
    pub browser_profiles: Option<BrowserProfileConfig>,
    /// 聚合模式：整目录缓存（npm/pip/cargo/gradle 等）只统计总体积并生成单个
    /// CleanItem（指向目录本身），删除时整体移除。规避海量小文件触发
    /// max_items_per_target 截断导致的「统计值恒定且偏小」问题
    pub aggregate: bool,
}

impl ScanTarget {
    pub fn new(id: String, path: &str, level: SafetyLevel, cat: Category, desc: String) -> Self {
        Self {
            id,
            path: path.into(),
            level,
            category: cat.clone(),
            description: desc,
            min_size: cat.default_min_size(),
            max_items_per_target: MAX_ITEMS_PER_TARGET,
            max_depth: DEFAULT_MAX_DEPTH,
            glob_include: None,
            glob_exclude: None,
            requires_service_stop: None,
            browser_profiles: None,
            aggregate: false,
        }
    }
    /// 启用聚合模式（整目录统计 + 整体删除）
    pub fn with_aggregate(mut self) -> Self {
        self.aggregate = true;
        self
    }
    pub fn with_min_size(mut self, v: u64) -> Self {
        self.min_size = v;
        self
    }
    /// 快捷设置最小文件大小（MB 单位）
    pub fn with_min_size_mb(mut self, mb: u64) -> Self {
        self.min_size = mb * 1_048_576;
        self
    }
    pub fn with_glob(mut self, inc: Vec<String>) -> Self {
        self.glob_include = Some(inc);
        self
    }
    pub fn with_glob_exclude(mut self, exc: Vec<String>) -> Self {
        self.glob_exclude = Some(exc);
        self
    }
    pub fn with_max_depth(mut self, v: usize) -> Self {
        self.max_depth = v;
        self
    }
    pub fn with_service_stop(mut self, s: String) -> Self {
        self.requires_service_stop = Some(s);
        self
    }
    pub fn with_browser(mut self, b: BrowserProfileConfig) -> Self {
        self.browser_profiles = Some(b);
        self
    }
}

/// 用户自定义清理目标
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CustomTarget {
    /// 唯一标识（与内置目标 id 冲突时忽略）
    pub id: String,
    /// 目录路径，支持 %ENV% 展开
    pub path: String,
    /// 安全级别（Forbidden 级别不会被扫描）
    pub level: SafetyLevel,
    /// 分类（决定默认勾选与最小文件大小）
    pub category: Category,
    pub description: String,
    pub enabled: bool,
}

/// 用户配置
fn default_alert_cpu_pct() -> u8 {
    80
}

fn default_alert_mem_pct() -> u8 {
    85
}

fn default_auto_update() -> bool {
    true
}

/// 统一应用与清理配置（唯一真源：%LOCALAPPDATA%\PonyClean\config.json）
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PonyConfig {
    #[serde(default)]
    pub version: Option<u32>,
    /// CPU 告警阈值（百分比）
    #[serde(default = "default_alert_cpu_pct")]
    pub alert_cpu_pct: u8,
    /// 内存告警阈值（百分比）
    #[serde(default = "default_alert_mem_pct")]
    pub alert_mem_pct: u8,
    /// 开机自启
    #[serde(default)]
    pub autostart: bool,
    /// 自动更新：定时检查新版本并自动下载安装（默认开启）
    #[serde(default = "default_auto_update")]
    pub auto_update: bool,
    #[serde(default)]
    pub disabled_target_ids: Vec<String>,
    #[serde(default)]
    pub disabled_targets: Vec<String>,
    #[serde(default)]
    pub custom_exclude_paths: Vec<String>,
    #[serde(default)]
    pub per_target_config: HashMap<String, TargetConfig>,
    #[serde(default)]
    pub custom_targets: Vec<CustomTarget>,
    /// 磁盘分析参数（TASK-028）：大文件阈值与目录占用分解层数，缺失时使用默认值
    #[serde(default)]
    pub disk_scan: Option<DiskScanConfig>,
    /// 自动内存守护配置（缺失时使用默认安全配置）
    #[serde(default)]
    pub memory_guard: crate::memory::MemoryGuardConfig,
    /// 自动后台能效模式（Auto EcoQoS）配置（缺失时使用默认配置）
    #[serde(default)]
    pub auto_eco: crate::process_ctrl::AutoEcoConfig,
    /// 插电/电池自动切换电源计划配置（默认关闭，缺失时使用默认配置）
    #[serde(default)]
    pub auto_power: crate::process_ctrl::AutoPowerConfig,
    /// 主动桌面管家三档策略与免打扰配置（默认省心自动托管）
    #[serde(default)]
    pub agent_policy: crate::sentinel::AgentPolicyConfig,
    /// 当前激活的一键场景模式（办公省电 / 高性能创作 / 游戏免打扰）
    #[serde(default)]
    pub active_scene: Option<crate::sentinel::ScenePreset>,
}

impl Default for PonyConfig {
    fn default() -> Self {
        Self {
            version: None,
            alert_cpu_pct: default_alert_cpu_pct(),
            alert_mem_pct: default_alert_mem_pct(),
            autostart: false,
            auto_update: default_auto_update(),
            disabled_target_ids: Vec::new(),
            disabled_targets: Vec::new(),
            custom_exclude_paths: Vec::new(),
            per_target_config: HashMap::new(),
            custom_targets: Vec::new(),
            disk_scan: None,
            memory_guard: crate::memory::MemoryGuardConfig::default(),
            auto_eco: crate::process_ctrl::AutoEcoConfig::default(),
            auto_power: crate::process_ctrl::AutoPowerConfig::default(),
            agent_policy: crate::sentinel::AgentPolicyConfig::default(),
            active_scene: None,
        }
    }
}

/// 磁盘分析扫描参数（TASK-028），全部字段可选、缺失时取默认值
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct DiskScanConfig {
    /// 大文件最小体积（MB），None = 100，合法范围 50..=10000
    pub min_bytes_mb: Option<u64>,
    /// 目录占用分解层数，None = 3，合法范围 1..=5
    pub dir_depth: Option<usize>,
}

impl PonyConfig {
    /// 解析磁盘分析扫描参数为 (min_bytes_mb, dir_depth)，带 clamp 防手改配置文件恶意值
    pub fn disk_scan_params(&self) -> (u64, usize) {
        let mb = self
            .disk_scan
            .as_ref()
            .and_then(|d| d.min_bytes_mb)
            .unwrap_or(100);
        let depth = self
            .disk_scan
            .as_ref()
            .and_then(|d| d.dir_depth)
            .unwrap_or(3);
        (mb.clamp(50, 10_000), depth.clamp(1, 5))
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TargetConfig {
    pub enabled: Option<bool>,
    pub max_items: Option<u64>,
    pub exclude_subdirs: Option<Vec<String>>,
}

/// 保存用户配置
pub fn save_config(config: &PonyConfig) -> Result<(), String> {
    let path = config_path();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("Failed to create config dir: {e}"))?;
    }
    let json =
        serde_json::to_string_pretty(config).map_err(|e| format!("Serialize config: {e}"))?;
    fs::write(path, json).map_err(|e| format!("Write config: {e}"))
}

/// 获取过滤后的扫描目标（内置目标 + 用户自定义目标）
pub fn get_filtered_targets(config: &PonyConfig) -> Vec<ScanTarget> {
    let mut targets: Vec<ScanTarget> = get_clean_targets()
        .into_iter()
        .filter(|t| !config.disabled_target_ids.contains(&t.id))
        .filter(|t| {
            config
                .per_target_config
                .get(t.id.as_str())
                .and_then(|c| c.enabled)
                .unwrap_or(true)
        })
        .collect();

    // 合并用户自定义目标（跳过禁用、id 冲突、Forbidden 级别）
    for ct in &config.custom_targets {
        if !ct.enabled || ct.level == SafetyLevel::Forbidden {
            continue;
        }
        if targets.iter().any(|t| t.id == ct.id) {
            continue;
        }
        targets.push(ScanTarget {
            id: ct.id.clone(),
            path: ct.path.clone(),
            level: ct.level.clone(),
            category: ct.category.clone(),
            description: ct.description.clone(),
            min_size: ct.category.default_min_size(),
            max_items_per_target: MAX_ITEMS_PER_TARGET,
            max_depth: DEFAULT_MAX_DEPTH,
            glob_include: None,
            glob_exclude: None,
            requires_service_stop: None,
            browser_profiles: None,
            aggregate: false,
        });
    }
    targets
}

pub fn config_dir() -> PathBuf {
    data_dir()
}
fn data_dir() -> PathBuf {
    let local = std::env::var("LOCALAPPDATA").unwrap_or_else(|_| {
        let home = std::env::var("USERPROFILE").unwrap_or_else(|_| r"C:\Users\Default".into());
        format!("{home}\\AppData\\Local")
    });
    PathBuf::from(local).join("PonyClean")
}

fn config_path() -> PathBuf {
    data_dir().join("config.json")
}

/// 获取系统盘符
fn system_drive() -> String {
    std::env::var("SYSTEMDRIVE")
        .ok()
        .or_else(|| {
            std::env::var("SystemRoot")
                .ok()
                .map(|r| r.get(..2).unwrap_or("C:").to_string())
        })
        .unwrap_or_else(|| "C:".to_string())
}

/// 展开环境变量
fn expand_env(raw: &str) -> String {
    // 缓存环境变量值，避免同一变量多次查询
    let mut cache: HashMap<String, String> = HashMap::new();
    let get_env = |name: &str, c: &mut HashMap<String, String>| -> Option<String> {
        if let Some(v) = c.get(name) {
            return Some(v.clone());
        }
        let val = std::env::var(name)
            .ok()
            .or_else(|| std::env::var(name.to_uppercase()).ok())
            .or_else(|| std::env::var(name.to_lowercase()).ok());
        if let Some(v) = val {
            c.insert(name.to_string(), v.clone());
            Some(v)
        } else {
            None
        }
    };

    let mut s = String::new();
    let mut rest = raw;
    while let Some(start) = rest.find('%') {
        s.push_str(&rest[..start]);
        let after_pct = &rest[start + 1..];
        if let Some(end) = after_pct.find('%') {
            let var_name = &after_pct[..end];
            match get_env(var_name, &mut cache) {
                Some(v) => s.push_str(&v),
                None => {
                    s.push('%');
                    s.push_str(var_name);
                    s.push('%');
                }
            }
            rest = &after_pct[end + 1..];
        } else {
            s.push('%');
            rest = after_pct;
        }
    }
    s.push_str(rest);
    if s.contains("%SYSTEMDRIVE%") {
        s = s.replace("%SYSTEMDRIVE%", &system_drive());
    }
    if s.starts_with('\\') {
        format!("{}{}", system_drive(), s)
    } else {
        s
    }
}

/// 配置迁移 v1→v2
pub fn migrate_v1_to_v2(mut config: PonyConfig) -> PonyConfig {
    let path_to_id: HashMap<&str, &str> = [
        ("%TEMP%", "user_temp"),
        ("%LOCALAPPDATA%\\Temp", "local_temp"),
        ("%WINDIR%\\Temp", "sys_temp"),
        ("%WINDIR%\\Prefetch", "prefetch"),
        (
            "%LOCALAPPDATA%\\Google\\Chrome\\User Data\\Default\\Code Cache",
            "chrome_code_cache",
        ),
        (
            "%LOCALAPPDATA%\\Google\\Chrome\\User Data\\Default\\Cache",
            "chrome_cache",
        ),
        ("%APPDATA%\\Mozilla\\Firefox\\Profiles", "firefox_cache"),
        ("%WINDIR%\\SoftwareDistribution\\Download", "wu_download"),
        (
            "%LOCALAPPDATA%\\Microsoft\\Windows\\INetCache",
            "inet_cache",
        ),
    ]
    .into();
    for old_path in &config.disabled_targets {
        if let Some(id) = path_to_id.get(old_path.as_str())
            && !config.disabled_target_ids.contains(&id.to_string())
        {
            config.disabled_target_ids.push(id.to_string());
        }
    }
    config.disabled_targets.clear();
    config.version = Some(2);
    config
}

/// 加载用户配置（自动迁移 v1→v2→v3）
pub fn load_config() -> PonyConfig {
    let path = config_path();
    let mut config: PonyConfig = fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    let ver = config.version.unwrap_or(1);
    if ver < 2 {
        config = migrate_v1_to_v2(config);
    }
    if ver < 3 {
        // v3: rename `app_cache` target id → `windows_app_cache`
        if let Some(pos) = config
            .disabled_target_ids
            .iter()
            .position(|id| id == "app_cache")
        {
            config.disabled_target_ids[pos] = "windows_app_cache".to_string();
        }
        config.version = Some(3);
    }
    config
}

mod delete;
mod log;
mod safety;
mod scan;
mod targets;
#[cfg(test)]
mod tests;

#[allow(unused_imports)]
pub(in crate::cleaner) use self::delete::*;
#[allow(unused_imports)]
pub(in crate::cleaner) use self::log::*;
#[allow(unused_imports)]
pub(in crate::cleaner) use self::safety::*;
#[allow(unused_imports)]
pub(in crate::cleaner) use self::scan::*;
#[allow(unused_imports)]
pub(in crate::cleaner) use self::targets::*;

pub use self::delete::{delete_files, delete_files_with_progress, empty_recycle_bin, is_file_busy};
pub use self::log::{
    CategorySummary, CleanLogEntry, CleanLogSummary, append_clean_log, get_clean_logs,
    timestamp_now,
};
pub use self::safety::{is_path_allowed, is_path_protected, resolve_targets, verify_env_path};
pub use self::scan::start_scan;
pub use self::targets::{default_targets, get_clean_targets};
