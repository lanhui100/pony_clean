//! 受控执行型 AI 操作员 Tauri IPC 命令层（SPEC-040）。
//!
//! 职责边界：
//! - 持久化 `AiConfig` 至 `%LOCALAPPDATA%\PonyClean\ai_config.json`，API Key 经 Windows DPAPI 加密落盘，
//!   回传前端时仅暴露 `mask_api_key` 掩码，绝不返回明文或密文；
//! - 桥接 `pony_ai` 的 Provider 预设、`/models` 拉取、连通性/Tool Calling 探测、脱敏预览与多步 L0 规划；
//! - 审批执行必须先经 `PlanStore::approve_plan` 做过期/重放/TOCTOU 二次校验，通过后仅调用 `pony_core` 确定性原语。

use crate::commands::debloat::{apply_debloat_rules, rollback_debloat_snapshot};
use crate::commands::monitor::MonitorState;
use crate::logging;
use pony_ai::planner::now_epoch_ms;
use pony_ai::policy::is_path_blocked;
use pony_ai::provider::{
    AiConfig, AiProfile, ConnectionTestResult, ModelsFetchResult, ProtocolKind, ProviderKind,
    ProviderPreset, WindowsDpapiProtector, builtin_provider_presets, mask_api_key,
};
use pony_ai::tools::{
    PlannedOperation, TOOL_GET_CLEANABLE_SUMMARY, TOOL_GET_SYSTEM_SNAPSHOT,
    TOOL_INSPECT_DIRECTORY_SUMMARY, TOOL_LIST_DEBLOAT_RULES, TOOL_LIST_STARTUP_AND_TASKS,
};
use pony_ai::{
    AiClient, PlanStore, PlanningOutcome, PolicyGate, ProcessIdentity, ProcessInspector,
    ReadOnlyToolExecutor, Redactor, ToctouSkip, preview_redacted_context, run_planning_turn,
};
use pony_core::cleaner::{self, SafetyLevel};
use pony_core::debloat::catalog::{builtin_rules, is_task_forbidden};
use pony_core::debloat::model::RuleTarget;
use pony_core::debloat::{RealBackend, SystemBackend, detect_rule_status};
use pony_core::monitor::{MonitorCommand, Snapshot};
use pony_core::startup::{self, StartupAction, StartupItem};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock};
use sysinfo::{Pid, System};
use tauri::State;
use tokio_util::sync::CancellationToken;

const AI_CONFIG_FILE_NAME: &str = "ai_config.json";

/// 返回前端的安全 Profile 视图（绝不包含明文或 DPAPI 密文）
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AiProfileView {
    pub id: String,
    pub name: String,
    pub provider_kind: ProviderKind,
    pub protocol: ProtocolKind,
    pub base_url: String,
    pub model: String,
    pub has_api_key: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_key_masked: Option<String>,
    pub cached_models: Vec<String>,
}

/// 返回前端的安全 AI 配置视图
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AiConfigView {
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_profile_id: Option<String>,
    pub timeout_sec: u64,
    pub profiles: Vec<AiProfileView>,
}

/// 前端保存/编辑 Profile 的输入载荷
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SaveAiProfileInput {
    pub id: String,
    pub name: String,
    pub provider_kind: ProviderKind,
    pub protocol: ProtocolKind,
    pub base_url: String,
    pub model: String,
    /// `Some(non-empty)` 覆盖加密存储；`clear_api_key = true` 或 `Some("")` 清除；`None` 保留原密钥
    #[serde(default)]
    pub api_key: Option<String>,
    #[serde(default)]
    pub clear_api_key: bool,
    #[serde(default)]
    pub cached_models: Option<Vec<String>>,
}

/// 前端拉取模型列表或测试连接时的可选草稿配置
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ProfileProbeInput {
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub name: Option<String>,
    pub provider_kind: ProviderKind,
    pub protocol: ProtocolKind,
    pub base_url: String,
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub api_key: Option<String>,
}

/// 单个审批步骤的执行结果
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct StepExecutionResult {
    pub step_id: String,
    pub tool_name: String,
    pub title: String,
    pub success: bool,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snapshot_id: Option<String>,
}

/// `ai_approve_plan` 执行结果报告
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PlanExecutionReport {
    pub plan_id: String,
    pub step_results: Vec<StepExecutionResult>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skipped_toctou: Vec<ToctouSkip>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub snapshot_ids: Vec<String>,
    pub reversible: bool,
}

/// `ai_revert_plan` 一键撤销结果报告
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PlanRevertReport {
    pub plan_id: String,
    pub restored_count: usize,
    pub failed_count: usize,
    pub messages: Vec<String>,
}

/// 内存中记录的单次计划可撤销上下文
#[derive(Clone, Debug, Default)]
struct PlanRevertRecord {
    snapshot_ids: Vec<String>,
    startup_reverts: Vec<(StartupItem, bool)>,
    task_reverts: Vec<(String, bool)>,
    reverted: bool,
}

/// Tauri 托管的 AI 全局运行态
pub struct AiState {
    config: Mutex<AiConfig>,
    plan_store: Mutex<PlanStore>,
    active_cancel: Mutex<Option<CancellationToken>>,
    revert_records: Mutex<HashMap<String, PlanRevertRecord>>,
    degraded_profiles: Mutex<HashMap<String, bool>>,
    proactive_budget: Mutex<pony_core::sentinel::DailyLlmBudget>,
}

impl Default for AiState {
    fn default() -> Self {
        Self::new()
    }
}

impl AiState {
    pub fn new() -> Self {
        let cfg = load_ai_config_from_disk();
        Self {
            config: Mutex::new(cfg),
            plan_store: Mutex::new(PlanStore::new()),
            active_cancel: Mutex::new(None),
            revert_records: Mutex::new(HashMap::new()),
            degraded_profiles: Mutex::new(HashMap::new()),
            proactive_budget: Mutex::new(pony_core::sentinel::DailyLlmBudget::new()),
        }
    }
}

/* ═══════════ 持久化与掩码视图辅助 ═══════════ */

fn ai_config_path() -> PathBuf {
    cleaner::config_dir().join(AI_CONFIG_FILE_NAME)
}

fn load_ai_config_from_disk() -> AiConfig {
    let path = ai_config_path();
    let mut cfg = fs::read_to_string(&path)
        .ok()
        .and_then(|raw| serde_json::from_str::<AiConfig>(&raw).ok())
        .unwrap_or_default();
    // AI 优先策略：加载时默认启用，不再要求用户先手动开启 enabled 开关
    cfg.enabled = true;
    cfg
}

fn truncate_for_log(text: &str, max_chars: usize) -> String {
    let mut chars = text.chars();
    let prefix: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{prefix}…")
    } else {
        prefix
    }
}

fn save_ai_config_to_disk(cfg: &AiConfig) -> Result<(), String> {
    let path = ai_config_path();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("创建配置目录失败: {e}"))?;
    }
    let json = serde_json::to_string_pretty(cfg).map_err(|e| format!("序列化 AI 配置失败: {e}"))?;
    let tmp_path = path.with_extension(format!("json.tmp.{}", std::process::id()));
    {
        let mut f = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .open(&tmp_path)
            .map_err(|e| format!("创建临时配置文件失败: {e}"))?;
        f.write_all(json.as_bytes())
            .map_err(|e| format!("写入临时配置文件失败: {e}"))?;
        let _ = f.sync_all();
    }
    fs::rename(&tmp_path, &path).map_err(|e| {
        let _ = fs::remove_file(&tmp_path);
        format!("原子保存 AI 配置失败: {e}")
    })
}

fn profile_to_view(profile: &AiProfile) -> AiProfileView {
    let protector = WindowsDpapiProtector;
    let has_api_key = profile
        .api_key_dpapi
        .as_deref()
        .is_some_and(|s| !s.trim().is_empty());
    let api_key_masked = if has_api_key {
        match profile.resolve_api_key(&protector) {
            Ok(Some(plain)) => Some(mask_api_key(&plain)),
            _ => Some("••••••".to_string()),
        }
    } else {
        None
    };

    AiProfileView {
        id: profile.id.clone(),
        name: profile.name.clone(),
        provider_kind: profile.provider_kind,
        protocol: profile.protocol,
        base_url: profile.base_url.clone(),
        model: profile.model.clone(),
        has_api_key,
        api_key_masked,
        cached_models: profile.cached_models.clone(),
    }
}

fn config_to_view(cfg: &AiConfig) -> AiConfigView {
    AiConfigView {
        enabled: cfg.enabled,
        active_profile_id: cfg.active_profile_id.clone(),
        timeout_sec: cfg.timeout_sec,
        profiles: cfg.profiles.iter().map(profile_to_view).collect(),
    }
}

fn resolve_probe_target(
    cfg: &AiConfig,
    profile_id: Option<&str>,
    draft: Option<ProfileProbeInput>,
) -> Result<(AiProfile, Option<String>, Option<String>), String> {
    let protector = WindowsDpapiProtector;

    if let Some(d) = draft {
        let matched_saved =
            d.id.as_deref()
                .or(profile_id)
                .and_then(|id| cfg.profiles.iter().find(|p| p.id == id));

        let resolved_key = match d.api_key.as_deref().map(str::trim) {
            Some(k) if !k.is_empty() => Some(k.to_string()),
            _ => match matched_saved {
                Some(saved) => saved
                    .resolve_api_key(&protector)
                    .map_err(|e| e.to_string())?,
                None => None,
            },
        };

        let profile = AiProfile {
            id: d
                .id
                .clone()
                .or_else(|| profile_id.map(ToString::to_string))
                .unwrap_or_else(|| "draft".to_string()),
            name: d.name.unwrap_or_else(|| "未命名配置".to_string()),
            provider_kind: d.provider_kind,
            protocol: d.protocol,
            base_url: d.base_url,
            model: d.model,
            api_key_dpapi: None,
            cached_models: matched_saved
                .map(|s| s.cached_models.clone())
                .unwrap_or_default(),
        };
        let saved_id = matched_saved.map(|s| s.id.clone());
        return Ok((profile, resolved_key, saved_id));
    }

    let target = if let Some(id) = profile_id {
        cfg.profiles
            .iter()
            .find(|p| p.id == id)
            .ok_or_else(|| format!("未找到配置档: {id}"))?
    } else {
        cfg.active_profile()
            .ok_or_else(|| "请先选择或配置一个 AI 模型配置档".to_string())?
    };

    let resolved_key = target
        .resolve_api_key(&protector)
        .map_err(|e| e.to_string())?;
    Ok((target.clone(), resolved_key, Some(target.id.clone())))
}

/* ═══════════ 真实系统 L0 只读探针与 TOCTOU 进程检查器 ═══════════ */

struct SysinfoProcessInspector;

impl ProcessInspector for SysinfoProcessInspector {
    fn inspect_process(&self, pid: u32) -> Option<ProcessIdentity> {
        let mut sys = System::new();
        let target_pid = Pid::from_u32(pid);
        sys.refresh_process(target_pid);
        let proc = sys.process(target_pid)?;
        Some(ProcessIdentity {
            pid,
            name: proc.name().to_string(),
            start_time: proc.start_time(),
        })
    }
}

struct CoreReadOnlyExecutor {
    monitor_snapshot: Arc<RwLock<Option<Snapshot>>>,
}

impl CoreReadOnlyExecutor {
    fn build_system_snapshot_json(&self) -> Value {
        let guard = self.monitor_snapshot.read().ok();
        let Some(snap) = guard.and_then(|g| g.clone()) else {
            return json!({ "status": "unavailable", "message": "监控快照尚未就绪" });
        };

        let top_processes: Vec<Value> = snap
            .processes
            .iter()
            .take(20)
            .map(|p| {
                json!({
                    "pid": p.pid,
                    "name": p.name,
                    "cpu_pct": (p.cpu * 10.0).round() / 10.0,
                    "mem_mb": (p.mem_mb * 10.0).round() / 10.0,
                    "disk_read_bps": p.disk_read_bps,
                    "disk_write_bps": p.disk_write_bps,
                    "exe_path": p.exe_path,
                })
            })
            .collect();

        // 按应用名聚合内存占用，便于 AI 快速识别 Chrome/Edge/Electron/IDE 多进程吃内存根因
        let mut app_mem: HashMap<String, (f64, f32, usize)> = HashMap::new();
        for p in &snap.processes {
            let entry = app_mem.entry(p.name.clone()).or_insert((0.0, 0.0, 0));
            entry.0 += p.mem_mb;
            entry.1 += p.cpu;
            entry.2 += 1;
        }
        let mut grouped: Vec<(String, f64, f32, usize)> = app_mem
            .into_iter()
            .map(|(name, (mem, cpu, count))| (name, mem, cpu, count))
            .collect();
        grouped.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
        let top_memory_apps: Vec<Value> = grouped
            .into_iter()
            .take(10)
            .map(|(name, mem_mb, cpu_pct, process_count)| {
                json!({
                    "name": name,
                    "mem_mb": (mem_mb * 10.0).round() / 10.0,
                    "cpu_pct": (cpu_pct * 10.0).round() / 10.0,
                    "process_count": process_count,
                })
            })
            .collect();

        json!({
            "summary": {
                "cpu_total_pct": (snap.summary.cpu_total * 10.0).round() / 10.0,
                "cpu_detail": snap.summary.cpu_detail,
                "mem_used_mb": snap.summary.mem_used_mb.round(),
                "mem_total_mb": snap.summary.mem_total_mb.round(),
                "memory_breakdown": snap.summary.memory_breakdown,
                "auto_trim": snap.summary.auto_trim,
                "auto_eco": snap.summary.auto_eco,
                "power_plan": snap.summary.power_plan,
                "power_status": snap.summary.power_status,
                "gpu_usage_pct": snap.summary.gpu_usage_pct,
                "disk_used_gb": (snap.summary.disk_used_gb * 10.0).round() / 10.0,
                "disk_total_gb": (snap.summary.disk_total_gb * 10.0).round() / 10.0,
                "disk_volumes": snap.summary.disk_volumes,
                "disk_read_bps": snap.summary.disk_read_bps,
                "disk_write_bps": snap.summary.disk_write_bps,
                "net_down_bps": snap.summary.net_down_bps.round(),
                "net_up_bps": snap.summary.net_up_bps.round(),
                "process_count": snap.summary.process_count,
            },
            "memory_trends": snap.summary.memory_trends,
            "top_memory_apps": top_memory_apps,
            "top_processes": top_processes,
        })
    }

    fn build_startup_json(&self) -> Value {
        let items = startup::list_startup_items();
        let list: Vec<Value> = items
            .into_iter()
            .take(40)
            .map(|item| {
                json!({
                    "id": item.name,
                    "name": item.name,
                    "source": item.source,
                    "enabled": item.enabled,
                    "requires_admin": item.requires_admin,
                    "exe_path": item.exe_path,
                })
            })
            .collect();
        json!({ "startup_items": list })
    }

    fn build_debloat_rules_json(&self) -> Value {
        let backend = RealBackend;
        let rules: Vec<Value> = builtin_rules()
            .into_iter()
            .map(|rule| {
                let status = detect_rule_status(&rule, &backend);
                json!({
                    "id": rule.id,
                    "name": rule.name,
                    "category": rule.category,
                    "risk": rule.risk,
                    "requires_admin": rule.requires_admin,
                    "applied": status.applied,
                    "state": status.state,
                })
            })
            .collect();
        json!({ "rules": rules })
    }

    fn build_cleanable_summary_json(&self) -> Value {
        let safe_targets: Vec<Value> = cleaner::default_targets()
            .into_iter()
            .filter(|t| t.level == SafetyLevel::Safe)
            .map(|t| {
                json!({
                    "id": t.id,
                    "category": t.category.to_string(),
                    "description": t.description,
                    "path_template": t.path,
                })
            })
            .collect();
        json!({
            "safe_target_count": safe_targets.len(),
            "safe_targets": safe_targets,
        })
    }

    fn inspect_directory_summary_json(&self, path_str: &str) -> Result<Value, String> {
        let path = Path::new(path_str.trim());
        if is_path_blocked(path) {
            return Err(format!("拒绝检查受保护路径: {path_str}"));
        }
        if !path.exists() || !path.is_dir() {
            return Err(format!("目标目录不存在或不可访问: {path_str}"));
        }
        let entries = fs::read_dir(path).map_err(|e| format!("读取目录失败: {e}"))?;
        let mut subdirs: Vec<(String, u64, u64)> = Vec::new();
        let mut direct_files_bytes: u64 = 0;
        let mut direct_file_count: u64 = 0;

        for entry in entries.flatten().take(200) {
            let entry_path = entry.path();
            if let Ok(meta) = entry.metadata() {
                if meta.is_file() {
                    direct_files_bytes = direct_files_bytes.saturating_add(meta.len());
                    direct_file_count += 1;
                } else if meta.is_dir() {
                    let (bytes, count) = bounded_dir_size(&entry_path, 2, 1000);
                    let name = entry.file_name().to_string_lossy().to_string();
                    subdirs.push((name, bytes, count));
                }
            }
        }
        subdirs.sort_by(|a, b| b.1.cmp(&a.1));
        let top_subdirs: Vec<Value> = subdirs
            .into_iter()
            .take(20)
            .map(|(name, bytes, count)| {
                json!({
                    "name": name,
                    "size_bytes": bytes,
                    "file_count": count,
                })
            })
            .collect();

        Ok(json!({
            "path": path_str,
            "direct_file_count": direct_file_count,
            "direct_files_bytes": direct_files_bytes,
            "top_subdirs": top_subdirs,
        }))
    }
}

fn bounded_dir_size(dir: &Path, depth: usize, max_entries: usize) -> (u64, u64) {
    let mut bytes: u64 = 0;
    let mut count: u64 = 0;
    let Ok(rd) = fs::read_dir(dir) else {
        return (0, 0);
    };
    for entry in rd.flatten().take(max_entries) {
        if let Ok(meta) = entry.metadata() {
            if meta.is_file() {
                bytes = bytes.saturating_add(meta.len());
                count += 1;
            } else if meta.is_dir() && depth > 0 {
                let (b, c) = bounded_dir_size(&entry.path(), depth - 1, max_entries / 2);
                bytes = bytes.saturating_add(b);
                count = count.saturating_add(c);
            }
        }
    }
    (bytes, count)
}

impl ReadOnlyToolExecutor for CoreReadOnlyExecutor {
    fn execute_l0(&self, tool_name: &str, args: &Value) -> Result<Value, String> {
        match tool_name {
            TOOL_GET_SYSTEM_SNAPSHOT => Ok(self.build_system_snapshot_json()),
            TOOL_LIST_STARTUP_AND_TASKS => Ok(self.build_startup_json()),
            TOOL_LIST_DEBLOAT_RULES => Ok(self.build_debloat_rules_json()),
            TOOL_GET_CLEANABLE_SUMMARY => Ok(self.build_cleanable_summary_json()),
            TOOL_INSPECT_DIRECTORY_SUMMARY => {
                let path = args
                    .get("path")
                    .and_then(Value::as_str)
                    .ok_or_else(|| "缺少 path 参数".to_string())?;
                self.inspect_directory_summary_json(path)
            }
            _ => Err(format!("未知的只读工具: {tool_name}")),
        }
    }
}

/* ═══════════ Tauri Commands ═══════════ */

/// 列出全部内置 Provider 预设
#[tauri::command]
pub fn ai_list_provider_presets() -> Vec<ProviderPreset> {
    builtin_provider_presets()
}

/// 获取当前 AI 配置（API Key 仅返回掩码）
#[tauri::command]
pub fn ai_get_config(state: State<'_, AiState>) -> Result<AiConfigView, String> {
    let cfg = state
        .config
        .lock()
        .map_err(|_| "AI 配置锁异常".to_string())?;
    Ok(config_to_view(&cfg))
}

/// 新增或更新单个 AI Profile（API Key 使用 Windows DPAPI 加密持久化）
#[tauri::command]
pub fn ai_save_profile(
    profile: SaveAiProfileInput,
    set_active: Option<bool>,
    state: State<'_, AiState>,
) -> Result<AiConfigView, String> {
    let id = profile.id.trim().to_string();
    if id.is_empty() {
        return Err("配置档 ID 不能为空".to_string());
    }
    let name = if profile.name.trim().is_empty() {
        id.clone()
    } else {
        profile.name.trim().to_string()
    };

    let mut cfg = state
        .config
        .lock()
        .map_err(|_| "AI 配置锁异常".to_string())?;

    let existing = cfg.profiles.iter().find(|p| p.id == id).cloned();
    let mut next = AiProfile {
        id: id.clone(),
        name,
        provider_kind: profile.provider_kind,
        protocol: profile.protocol,
        base_url: profile.base_url.trim().to_string(),
        model: profile.model.trim().to_string(),
        api_key_dpapi: existing.as_ref().and_then(|e| e.api_key_dpapi.clone()),
        cached_models: profile
            .cached_models
            .or_else(|| existing.map(|e| e.cached_models))
            .unwrap_or_default(),
    };

    let protector = WindowsDpapiProtector;
    if let Some(ref key) = profile.api_key
        && !key.trim().is_empty()
    {
        next.set_api_key(key, &protector)
            .map_err(|e| e.to_string())?;
    } else if profile.clear_api_key {
        next.api_key_dpapi = None;
    }

    cfg.upsert_profile(next);
    if set_active.unwrap_or(false) || cfg.active_profile_id.is_none() {
        cfg.active_profile_id = Some(id);
    }

    save_ai_config_to_disk(&cfg)?;
    Ok(config_to_view(&cfg))
}

/// 删除指定 Profile
#[tauri::command]
pub fn ai_delete_profile(
    profile_id: String,
    state: State<'_, AiState>,
) -> Result<AiConfigView, String> {
    let mut cfg = state
        .config
        .lock()
        .map_err(|_| "AI 配置锁异常".to_string())?;
    cfg.remove_profile(&profile_id);
    if cfg.active_profile_id.is_none()
        && let Some(first) = cfg.profiles.first()
    {
        cfg.active_profile_id = Some(first.id.clone());
    }
    save_ai_config_to_disk(&cfg)?;
    Ok(config_to_view(&cfg))
}

/// 切换 AI 副驾总开关
#[tauri::command]
pub fn ai_set_enabled(enabled: bool, state: State<'_, AiState>) -> Result<AiConfigView, String> {
    let mut cfg = state
        .config
        .lock()
        .map_err(|_| "AI 配置锁异常".to_string())?;
    cfg.enabled = enabled;
    save_ai_config_to_disk(&cfg)?;
    Ok(config_to_view(&cfg))
}

/// 切换当前激活的 Profile
#[tauri::command]
pub fn ai_set_active_profile(
    profile_id: String,
    state: State<'_, AiState>,
) -> Result<AiConfigView, String> {
    let mut cfg = state
        .config
        .lock()
        .map_err(|_| "AI 配置锁异常".to_string())?;
    cfg.set_active_profile(&profile_id)
        .map_err(|e| e.to_string())?;
    save_ai_config_to_disk(&cfg)?;
    Ok(config_to_view(&cfg))
}

/// 拉取 Provider 可用模型列表（失败时优雅回退到手动输入）
#[tauri::command]
pub async fn ai_fetch_models(
    profile_id: Option<String>,
    draft: Option<ProfileProbeInput>,
    state: State<'_, AiState>,
) -> Result<ModelsFetchResult, String> {
    let (profile, api_key, saved_id, timeout_sec) = {
        let cfg = state
            .config
            .lock()
            .map_err(|_| "AI 配置锁异常".to_string())?;
        let (p, k, sid) = resolve_probe_target(&cfg, profile_id.as_deref(), draft)?;
        (p, k, sid, cfg.timeout_sec)
    };

    let client = AiClient::new(timeout_sec).map_err(|e| e.to_string())?;
    let result = client
        .fetch_models_graceful(&profile, api_key.as_deref(), None)
        .await;

    if !result.fallback_manual_input
        && !result.models.is_empty()
        && let Some(sid) = saved_id
        && let Ok(mut cfg) = state.config.lock()
        && let Some(existing) = cfg.profiles.iter_mut().find(|p| p.id == sid)
    {
        existing.cached_models = result.models.clone();
        let _ = save_ai_config_to_disk(&cfg);
    }

    Ok(result)
}

/// 测试连接并执行 Tool Calling 能力探测
#[tauri::command]
pub async fn ai_test_connection(
    profile_id: Option<String>,
    draft: Option<ProfileProbeInput>,
    state: State<'_, AiState>,
) -> Result<ConnectionTestResult, String> {
    let (profile, api_key, saved_id, timeout_sec) = {
        let cfg = state.config.lock().map_err(|_| {
            let err = "AI 配置锁异常".to_string();
            logging::append_app_log("ai", "error", &format!("test_connection failed: {err}"));
            logging::append_ai_audit(&json!({
                "event": "test_connection_error",
                "error": err,
            }));
            err
        })?;
        let (p, k, sid) =
            resolve_probe_target(&cfg, profile_id.as_deref(), draft).map_err(|e| {
                logging::append_app_log(
                    "ai",
                    "error",
                    &format!("test_connection prepare failed: {e}"),
                );
                logging::append_ai_audit(&json!({
                    "event": "test_connection_error",
                    "profile_id": profile_id,
                    "error": e,
                }));
                e
            })?;
        (p, k, sid, cfg.timeout_sec)
    };

    let has_api_key = api_key.as_deref().is_some_and(|k| !k.trim().is_empty());
    logging::append_app_log(
        "ai",
        "info",
        &format!(
            "test_connection start profile={} provider={:?} model={} has_api_key={has_api_key}",
            profile.id, profile.provider_kind, profile.model
        ),
    );
    logging::append_ai_audit(&json!({
        "event": "test_connection_start",
        "profile_id": profile.id,
        "provider_kind": profile.provider_kind,
        "protocol": profile.protocol,
        "base_url": profile.base_url,
        "model": profile.model,
        "has_api_key": has_api_key,
    }));

    let client = AiClient::new(timeout_sec).map_err(|e| {
        let err = e.to_string();
        logging::append_app_log(
            "ai",
            "error",
            &format!(
                "test_connection client init failed profile={}: {err}",
                profile.id
            ),
        );
        logging::append_ai_audit(&json!({
            "event": "test_connection_error",
            "profile_id": profile.id,
            "model": profile.model,
            "error": err,
        }));
        err
    })?;
    let result = client
        .test_connection(&profile, api_key.as_deref(), None)
        .await;

    if let Some(sid) = saved_id
        && let Ok(mut map) = state.degraded_profiles.lock()
    {
        map.insert(sid, result.degraded_read_only);
    }

    let level = if result.ok { "info" } else { "warn" };
    logging::append_app_log(
        "ai",
        level,
        &format!(
            "test_connection done profile={} ok={} latency_ms={} tool_calling={} degraded={} status={:?} msg={}",
            profile.id,
            result.ok,
            result.latency_ms,
            result.supports_tool_calling,
            result.degraded_read_only,
            result.status_code,
            result.message
        ),
    );
    logging::append_ai_audit(&json!({
        "event": "test_connection_result",
        "profile_id": profile.id,
        "model": profile.model,
        "ok": result.ok,
        "latency_ms": result.latency_ms,
        "supports_tool_calling": result.supports_tool_calling,
        "degraded_read_only": result.degraded_read_only,
        "status_code": result.status_code,
        "message": result.message,
    }));

    Ok(result)
}

/// 预览发往模型的真实出站脱敏 JSON 样本
#[tauri::command]
pub async fn ai_preview_redacted_context(
    monitor_state: State<'_, MonitorState>,
) -> Result<Value, String> {
    let snapshot = monitor_state.snapshot.clone();
    tokio::task::spawn_blocking(move || {
        let executor = CoreReadOnlyExecutor {
            monitor_snapshot: snapshot,
        };
        let raw = json!({
            "system_snapshot": executor.build_system_snapshot_json(),
            "startup_items_sample": executor.build_startup_json(),
            "debloat_rules_count": builtin_rules().len(),
            "cleanable_summary": executor.build_cleanable_summary_json(),
        });
        preview_redacted_context(&raw)
    })
    .await
    .map_err(|e| format!("生成脱敏预览失败: {e}"))
}

/// 发起一轮自然语言诊断/规划（仅执行 L0 只读探针，写操作签发待确认 ActionPlan）
#[tauri::command]
pub async fn ai_send_prompt(
    prompt: String,
    profile_id: Option<String>,
    degraded_read_only: Option<bool>,
    state: State<'_, AiState>,
    monitor_state: State<'_, MonitorState>,
) -> Result<PlanningOutcome, String> {
    let prompt_trimmed = prompt.trim();
    if prompt_trimmed.is_empty() {
        return Err("请输入您想诊断或优化的问题".to_string());
    }

    let (profile, api_key, timeout_sec, degraded) = {
        let cfg = state.config.lock().map_err(|_| {
            let err = "AI 配置锁异常".to_string();
            logging::append_app_log("ai", "error", &format!("plan prepare failed: {err}"));
            logging::append_ai_audit(&json!({
                "event": "plan_error",
                "stage": "prepare",
                "error": err,
            }));
            err
        })?;
        // AI 优先策略：不再要求 cfg.enabled == true，只要配置了有效的激活 Profile 即可直接对话
        let target = if let Some(ref pid) = profile_id {
            cfg.profiles
                .iter()
                .find(|p| p.id == *pid)
                .ok_or_else(|| format!("未找到配置档: {pid}"))
        } else {
            cfg.active_profile()
                .ok_or_else(|| "未选择激活的 AI 模型配置档".to_string())
        }
        .map_err(|e| {
            logging::append_app_log("ai", "error", &format!("plan prepare failed: {e}"));
            logging::append_ai_audit(&json!({
                "event": "plan_error",
                "stage": "prepare",
                "profile_id": profile_id,
                "error": e,
            }));
            e
        })?;
        let protector = WindowsDpapiProtector;
        let key = target.resolve_api_key(&protector).map_err(|e| {
            let err = e.to_string();
            logging::append_app_log(
                "ai",
                "error",
                &format!("plan resolve_api_key failed profile={}: {err}", target.id),
            );
            logging::append_ai_audit(&json!({
                "event": "plan_error",
                "stage": "resolve_api_key",
                "profile_id": target.id,
                "error": err,
            }));
            err
        })?;
        let cached_degraded = state
            .degraded_profiles
            .lock()
            .ok()
            .and_then(|m| m.get(&target.id).copied())
            .unwrap_or(false);
        (
            target.clone(),
            key,
            cfg.timeout_sec,
            degraded_read_only.unwrap_or(cached_degraded),
        )
    };

    let prompt_chars = prompt_trimmed.chars().count();
    let has_api_key = api_key.as_deref().is_some_and(|k| !k.trim().is_empty());
    logging::append_app_log(
        "ai",
        "info",
        &format!(
            "plan start profile={} provider={:?} model={} degraded={degraded} prompt_chars={prompt_chars} has_api_key={has_api_key}",
            profile.id, profile.provider_kind, profile.model
        ),
    );
    logging::append_ai_audit(&json!({
        "event": "plan_start",
        "profile_id": profile.id,
        "provider_kind": profile.provider_kind,
        "model": profile.model,
        "degraded_read_only": degraded,
        "prompt_chars": prompt_chars,
        "prompt_preview": truncate_for_log(prompt_trimmed, 120),
        "has_api_key": has_api_key,
    }));

    let cancel = CancellationToken::new();
    {
        let mut guard = state
            .active_cancel
            .lock()
            .map_err(|_| "取消令牌锁异常".to_string())?;
        if let Some(prev) = guard.replace(cancel.clone()) {
            prev.cancel();
        }
    }

    let client = AiClient::new(timeout_sec).map_err(|e| {
        let err = e.to_string();
        logging::append_app_log(
            "ai",
            "error",
            &format!("plan client init failed profile={}: {err}", profile.id),
        );
        logging::append_ai_audit(&json!({
            "event": "plan_error",
            "stage": "client_init",
            "profile_id": profile.id,
            "model": profile.model,
            "error": err,
        }));
        err
    })?;
    let redactor = Redactor::default();
    let gate = PolicyGate::new();
    let l0_executor = CoreReadOnlyExecutor {
        monitor_snapshot: monitor_state.snapshot.clone(),
    };
    let inspector = SysinfoProcessInspector;

    // 规划阶段在临时 PlanStore 签发，随后合并入状态中的 PlanStore（避免跨 .await 持锁）
    let mut temp_store = PlanStore::new();
    let outcome = run_planning_turn(
        &client,
        &profile,
        api_key.as_deref(),
        prompt_trimmed,
        degraded,
        &redactor,
        &gate,
        &l0_executor,
        Some(&inspector),
        &mut temp_store,
        Some(&cancel),
    )
    .await;

    // 清理当前取消令牌
    if let Ok(mut guard) = state.active_cancel.lock() {
        *guard = None;
    }

    let mut outcome = outcome.map_err(|e| {
        let err = e.to_string();
        logging::append_app_log(
            "ai",
            "error",
            &format!(
                "plan failed profile={} model={}: {err}",
                profile.id, profile.model
            ),
        );
        logging::append_ai_audit(&json!({
            "event": "plan_error",
            "stage": "run_planning_turn",
            "profile_id": profile.id,
            "model": profile.model,
            "error": err,
        }));
        err
    })?;

    // 将签发好的计划迁移到长期 PlanStore 中，以便后续 approve_plan / reject_plan 校验
    if let Some(plan) = outcome.plan.take() {
        let mut store = state
            .plan_store
            .lock()
            .map_err(|_| "PlanStore 锁异常".to_string())?;
        store.prune_expired(now_epoch_ms());
        let registered = register_existing_plan(&mut store, &plan, &gate, Some(&inspector));
        outcome.plan = Some(registered);
    }

    let (plan_id, step_count, blocked_count, requires_uac) = match outcome.plan.as_ref() {
        Some(p) => (
            Some(p.plan_id.as_str()),
            p.steps.len(),
            p.blocked_notices.len(),
            p.requires_uac,
        ),
        None => (None, 0, 0, false),
    };
    logging::append_app_log(
        "ai",
        "info",
        &format!(
            "plan done profile={} l0_calls={} plan_id={plan_id:?} steps={step_count} blocked={blocked_count} degraded={}",
            profile.id, outcome.l0_calls_used, outcome.degraded_read_only
        ),
    );
    logging::append_ai_audit(&json!({
        "event": "plan_result",
        "profile_id": profile.id,
        "model": profile.model,
        "l0_calls_used": outcome.l0_calls_used,
        "degraded_read_only": outcome.degraded_read_only,
        "assistant_chars": outcome.assistant_text.chars().count(),
        "plan_id": plan_id,
        "step_count": step_count,
        "blocked_count": blocked_count,
        "requires_uac": requires_uac,
    }));

    Ok(outcome)
}

/// 将 `run_planning_turn` 产出的计划通过 `PlanStore::issue_plan` 正式登记到共享 `PlanStore`
fn register_existing_plan(
    store: &mut PlanStore,
    plan: &pony_ai::ActionPlan,
    gate: &PolicyGate,
    inspector: Option<&dyn ProcessInspector>,
) -> pony_ai::ActionPlan {
    let calls: Vec<pony_ai::ModelToolCall> = plan
        .steps
        .iter()
        .map(|step| pony_ai::ModelToolCall {
            id: step.step_id.clone(),
            name: step.tool_name.clone(),
            arguments: operation_to_arguments(&step.operation),
        })
        .collect();
    let mut issued = store.issue_plan(&calls, gate, inspector, now_epoch_ms());
    if !plan.blocked_notices.is_empty() {
        issued.blocked_notices.extend(plan.blocked_notices.clone());
    }
    issued
}

/// 事件驱动：收到哨兵异常提醒后，在每日主动预算内自动唤醒 LLM 给出普通人能懂的根因与可执行行动单
#[tauri::command]
pub async fn ai_diagnose_alert(
    alert: pony_core::sentinel::SentinelAlert,
    proactive: Option<bool>,
    state: State<'_, AiState>,
    monitor_state: State<'_, MonitorState>,
) -> Result<PlanningOutcome, String> {
    if proactive.unwrap_or(false) {
        let cfg = cleaner::load_config();
        let limit = cfg.agent_policy.daily_llm_limit;
        let allowed = state
            .proactive_budget
            .lock()
            .map_err(|_| "主动预算锁异常".to_string())?
            .try_consume(pony_core::sentinel::now_epoch_secs(), limit);
        if !allowed {
            return Err(format!(
                "今日主动 AI 诊断已达上限（{limit} 次），已自动切回本地提醒（手动提问不限次）"
            ));
        }
    }

    let app_hint = alert
        .target_app
        .as_deref()
        .map(pony_core::sentinel::friendly_app_name)
        .unwrap_or_else(|| "无特定软件".into());
    let prompt = format!(
        "【管家异常事件】标题：{}；说明：{}；涉及软件：{}。请先查看当前系统快照，用 2-3 句普通人一看就懂的中文解释为什么会这样，并给出最安全、直接的可执行操作方案（优先 L1 可逆低风险操作）。",
        alert.title, alert.message, app_hint
    );

    logging::append_ai_audit(&json!({
        "event": "proactive_diagnose",
        "alert_id": alert.id,
        "proactive": proactive.unwrap_or(false),
    }));

    ai_send_prompt(prompt, None, None, state, monitor_state).await
}

fn operation_to_arguments(op: &PlannedOperation) -> Value {
    match op {
        PlannedOperation::TrimMemory => json!({}),
        PlannedOperation::TrimAppMemory { app_name } => json!({ "app_name": app_name }),
        PlannedOperation::SetProcessEfficiencyMode {
            pid,
            expected_name,
            enabled,
        } => {
            json!({ "pid": pid, "expected_name": expected_name, "enabled": enabled })
        }
        PlannedOperation::SetPowerPlan { plan } => json!({ "plan": plan }),
        PlannedOperation::AddAgentIgnoreApp { app_name } => json!({ "app_name": app_name }),
        PlannedOperation::EnableAutoEcoForApp { app_name, enabled } => {
            json!({ "app_name": app_name, "enabled": enabled })
        }
        PlannedOperation::CleanSafeTargets { target_ids } => json!({ "target_ids": target_ids }),
        PlannedOperation::ApplyDebloatRules { rule_ids } => json!({ "rule_ids": rule_ids }),
        PlannedOperation::SetStartupItem { id, enabled } => {
            json!({ "id": id, "enabled": enabled })
        }
        PlannedOperation::SetScheduledTask { id, enabled } => {
            json!({ "id": id, "enabled": enabled })
        }
        PlannedOperation::KillProcess { pid, expected_name } => {
            json!({ "pid": pid, "expected_name": expected_name })
        }
        PlannedOperation::UninstallWhitelistedUwp {
            package_family_name,
        } => {
            json!({ "package_family_name": package_family_name })
        }
    }
}

/// 取消正在进行的 AI 请求
#[tauri::command]
pub fn ai_cancel(state: State<'_, AiState>) -> Result<(), String> {
    let mut guard = state
        .active_cancel
        .lock()
        .map_err(|_| "取消令牌锁异常".to_string())?;
    if let Some(token) = guard.take() {
        token.cancel();
    }
    Ok(())
}

/// 审批并执行选中的 ActionPlan 步骤（必须先走 PlanStore::approve_plan 过期/重放/TOCTOU 校验）
#[tauri::command]
pub async fn ai_approve_plan(
    plan_id: String,
    selected_step_ids: Vec<String>,
    state: State<'_, AiState>,
    monitor_state: State<'_, MonitorState>,
) -> Result<PlanExecutionReport, String> {
    logging::append_app_log(
        "ai",
        "info",
        &format!(
            "approve_plan start plan_id={plan_id} selected_steps={}",
            selected_step_ids.len()
        ),
    );
    logging::append_ai_audit(&json!({
        "event": "approve_plan_start",
        "plan_id": plan_id,
        "selected_step_ids": selected_step_ids,
    }));

    let batch = {
        let mut store = state.plan_store.lock().map_err(|_| {
            let err = "PlanStore 锁异常".to_string();
            logging::append_app_log(
                "ai",
                "error",
                &format!("approve_plan failed plan_id={plan_id}: {err}"),
            );
            logging::append_ai_audit(&json!({
                "event": "approve_plan_error",
                "plan_id": plan_id,
                "error": err,
            }));
            err
        })?;
        let inspector = SysinfoProcessInspector;
        store
            .approve_plan(
                &plan_id,
                &selected_step_ids,
                Some(&inspector),
                now_epoch_ms(),
            )
            .map_err(|e| {
                let err = e.to_string();
                logging::append_app_log(
                    "ai",
                    "error",
                    &format!("approve_plan rejected plan_id={plan_id}: {err}"),
                );
                logging::append_ai_audit(&json!({
                    "event": "approve_plan_error",
                    "plan_id": plan_id,
                    "error": err,
                }));
                err
            })?
    };

    let mut step_results = Vec::new();
    let mut snapshot_ids = Vec::new();
    let mut revert_record = PlanRevertRecord::default();

    for step in batch.approved_steps {
        match &step.operation {
            PlannedOperation::TrimMemory => {
                let res = execute_trim_memory(&monitor_state).await;
                match res {
                    Ok(trim) => step_results.push(StepExecutionResult {
                        step_id: step.step_id,
                        tool_name: step.tool_name,
                        title: step.title,
                        success: true,
                        message: format!(
                            "已整理 {} 个进程工作集，释放约 {:.1} MB 物理内存",
                            trim.success, trim.freed_mb
                        ),
                        snapshot_id: None,
                    }),
                    Err(e) => step_results.push(StepExecutionResult {
                        step_id: step.step_id,
                        tool_name: step.tool_name,
                        title: step.title,
                        success: false,
                        message: e,
                        snapshot_id: None,
                    }),
                }
            }
            PlannedOperation::TrimAppMemory { app_name } => {
                let res = async {
                    let cmd_tx = monitor_state
                        .cmd_tx
                        .as_ref()
                        .ok_or_else(|| "Monitor not initialized".to_string())?;
                    let (resp_tx, resp_rx) = tokio::sync::oneshot::channel();
                    cmd_tx
                        .send(pony_core::monitor::MonitorCommand::TrimByName {
                            name: app_name.clone(),
                            resp: resp_tx,
                        })
                        .map_err(|_| "Monitor channel disconnected".to_string())?;
                    resp_rx
                        .await
                        .map_err(|_| "TrimByName response dropped".to_string())?
                }
                .await;
                match res {
                    Ok(trim) => step_results.push(StepExecutionResult {
                        step_id: step.step_id,
                        tool_name: step.tool_name,
                        title: step.title,
                        success: true,
                        message: format!(
                            "已整理 {app_name} 的 {} 个进程工作集，释放约 {:.1} MB 物理内存",
                            trim.success, trim.freed_mb
                        ),
                        snapshot_id: None,
                    }),
                    Err(e) => step_results.push(StepExecutionResult {
                        step_id: step.step_id,
                        tool_name: step.tool_name,
                        title: step.title,
                        success: false,
                        message: e,
                        snapshot_id: None,
                    }),
                }
            }
            PlannedOperation::SetProcessEfficiencyMode {
                pid,
                expected_name,
                enabled,
            } => {
                let res = async {
                    let cmd_tx = monitor_state
                        .cmd_tx
                        .as_ref()
                        .ok_or_else(|| "Monitor not initialized".to_string())?;
                    let (resp_tx, resp_rx) = tokio::sync::oneshot::channel();
                    cmd_tx
                        .send(pony_core::monitor::MonitorCommand::SetEfficiencyMode {
                            pid: *pid,
                            name: expected_name.clone(),
                            enabled: *enabled,
                            resp: resp_tx,
                        })
                        .map_err(|_| "Monitor channel disconnected".to_string())?;
                    resp_rx
                        .await
                        .map_err(|_| "SetEfficiencyMode response dropped".to_string())?
                }
                .await;
                match res {
                    Ok(eco) => step_results.push(StepExecutionResult {
                        step_id: step.step_id,
                        tool_name: step.tool_name,
                        title: step.title,
                        success: true,
                        message: eco.message,
                        snapshot_id: None,
                    }),
                    Err(e) => step_results.push(StepExecutionResult {
                        step_id: step.step_id,
                        tool_name: step.tool_name,
                        title: step.title,
                        success: false,
                        message: e,
                        snapshot_id: None,
                    }),
                }
            }
            PlannedOperation::SetPowerPlan { plan } => {
                let kind = match plan.as_str() {
                    "power_saver" => Ok(pony_core::process_ctrl::PowerPlanKind::PowerSaver),
                    "balanced" => Ok(pony_core::process_ctrl::PowerPlanKind::Balanced),
                    "high_performance" => {
                        Ok(pony_core::process_ctrl::PowerPlanKind::HighPerformance)
                    }
                    other => Err(format!("不支持的电源计划: {other}")),
                };
                match kind.and_then(pony_core::process_ctrl::set_power_plan) {
                    Ok(info) => step_results.push(StepExecutionResult {
                        step_id: step.step_id,
                        tool_name: step.tool_name,
                        title: step.title,
                        success: true,
                        message: format!("已切换系统电源计划为「{}」", info.label),
                        snapshot_id: None,
                    }),
                    Err(e) => step_results.push(StepExecutionResult {
                        step_id: step.step_id,
                        tool_name: step.tool_name,
                        title: step.title,
                        success: false,
                        message: e,
                        snapshot_id: None,
                    }),
                }
            }
            PlannedOperation::AddAgentIgnoreApp { app_name } => {
                let mut cfg = cleaner::load_config();
                if !cfg.agent_policy.is_app_ignored(app_name) {
                    cfg.agent_policy.ignored_apps.push(app_name.clone());
                }
                match cleaner::save_config(&cfg) {
                    Ok(()) => {
                        if let Some(ref tx) = monitor_state.cmd_tx {
                            let _ = tx.send(MonitorCommand::UpdateAgentPolicy {
                                config: cfg.agent_policy,
                            });
                        }
                        step_results.push(StepExecutionResult {
                            step_id: step.step_id,
                            tool_name: step.tool_name,
                            title: step.title,
                            success: true,
                            message: format!("已将 {app_name} 加入管家免打扰名单"),
                            snapshot_id: None,
                        });
                    }
                    Err(e) => step_results.push(StepExecutionResult {
                        step_id: step.step_id,
                        tool_name: step.tool_name,
                        title: step.title,
                        success: false,
                        message: e,
                        snapshot_id: None,
                    }),
                }
            }
            PlannedOperation::EnableAutoEcoForApp { app_name, enabled } => {
                let mut cfg = cleaner::load_config();
                let target_lower = app_name.trim().to_ascii_lowercase();
                if *enabled {
                    if !cfg
                        .auto_eco
                        .apps
                        .iter()
                        .any(|a| a.trim().to_ascii_lowercase() == target_lower)
                    {
                        cfg.auto_eco.apps.push(app_name.clone());
                    }
                    cfg.auto_eco.enabled = true;
                } else {
                    cfg.auto_eco
                        .apps
                        .retain(|a| a.trim().to_ascii_lowercase() != target_lower);
                }
                match cleaner::save_config(&cfg) {
                    Ok(()) => {
                        if let Some(ref tx) = monitor_state.cmd_tx {
                            let _ = tx.send(MonitorCommand::UpdateAutoEco {
                                config: cfg.auto_eco,
                            });
                        }
                        step_results.push(StepExecutionResult {
                            step_id: step.step_id,
                            tool_name: step.tool_name,
                            title: step.title,
                            success: true,
                            message: if *enabled {
                                format!("已将 {app_name} 加入后台自动省电规则")
                            } else {
                                format!("已将 {app_name} 移出后台自动省电规则")
                            },
                            snapshot_id: None,
                        });
                    }
                    Err(e) => step_results.push(StepExecutionResult {
                        step_id: step.step_id,
                        tool_name: step.tool_name,
                        title: step.title,
                        success: false,
                        message: e,
                        snapshot_id: None,
                    }),
                }
            }
            PlannedOperation::KillProcess { pid, expected_name } => {
                let res = execute_kill_process(&monitor_state, *pid, expected_name.clone()).await;
                match res {
                    Ok(()) => step_results.push(StepExecutionResult {
                        step_id: step.step_id,
                        tool_name: step.tool_name,
                        title: step.title,
                        success: true,
                        message: format!("已结束进程 {expected_name} (PID {pid})"),
                        snapshot_id: None,
                    }),
                    Err(e) => step_results.push(StepExecutionResult {
                        step_id: step.step_id,
                        tool_name: step.tool_name,
                        title: step.title,
                        success: false,
                        message: e,
                        snapshot_id: None,
                    }),
                }
            }
            PlannedOperation::CleanSafeTargets { target_ids } => {
                let ids = target_ids.clone();
                let res = tokio::task::spawn_blocking(move || clean_safe_targets_sync(&ids))
                    .await
                    .map_err(|e| format!("清理任务异常: {e}"))?;
                match res {
                    Ok((deleted, failed)) => step_results.push(StepExecutionResult {
                        step_id: step.step_id,
                        tool_name: step.tool_name,
                        title: step.title,
                        success: failed == 0 || deleted > 0,
                        message: format!(
                            "安全清理完成：已清理 {deleted} 个文件，跳过/失败 {failed} 个"
                        ),
                        snapshot_id: None,
                    }),
                    Err(e) => step_results.push(StepExecutionResult {
                        step_id: step.step_id,
                        tool_name: step.tool_name,
                        title: step.title,
                        success: false,
                        message: e,
                        snapshot_id: None,
                    }),
                }
            }
            PlannedOperation::ApplyDebloatRules { rule_ids } => {
                match apply_debloat_rules(rule_ids.clone(), Some("AI 副驾瘦身优化".into())).await
                {
                    Ok(report) => {
                        let mut collected: Vec<String> = report.snapshot_ids.clone();
                        if let Some(ref sid) = report.snapshot_id
                            && !collected.contains(sid)
                        {
                            collected.push(sid.clone());
                        }
                        for sid in collected {
                            if !snapshot_ids.contains(&sid) {
                                snapshot_ids.push(sid.clone());
                            }
                            if !revert_record.snapshot_ids.contains(&sid) {
                                revert_record.snapshot_ids.push(sid);
                            }
                        }
                        step_results.push(StepExecutionResult {
                            step_id: step.step_id,
                            tool_name: step.tool_name,
                            title: step.title,
                            success: report.failed_count == 0,
                            message: format!(
                                "已应用 {} 条瘦身规则，跳过 {} 条，失败 {} 条",
                                report.applied_count, report.skipped_count, report.failed_count
                            ),
                            snapshot_id: report.snapshot_id,
                        });
                    }
                    Err(e) => step_results.push(StepExecutionResult {
                        step_id: step.step_id,
                        tool_name: step.tool_name,
                        title: step.title,
                        success: false,
                        message: e,
                        snapshot_id: None,
                    }),
                }
            }
            PlannedOperation::SetStartupItem { id, enabled } => {
                let item_id = id.clone();
                let target_enabled = *enabled;
                let res = tokio::task::spawn_blocking(move || {
                    execute_set_startup_item(&item_id, target_enabled)
                })
                .await
                .map_err(|e| format!("自启项操作异常: {e}"))?;
                match res {
                    Ok((item, prev_enabled)) => {
                        revert_record.startup_reverts.push((item, prev_enabled));
                        step_results.push(StepExecutionResult {
                            step_id: step.step_id,
                            tool_name: step.tool_name,
                            title: step.title,
                            success: true,
                            message: format!(
                                "已{}自启项「{id}」",
                                if target_enabled { "启用" } else { "禁用" }
                            ),
                            snapshot_id: None,
                        });
                    }
                    Err(e) => step_results.push(StepExecutionResult {
                        step_id: step.step_id,
                        tool_name: step.tool_name,
                        title: step.title,
                        success: false,
                        message: e,
                        snapshot_id: None,
                    }),
                }
            }
            PlannedOperation::SetScheduledTask { id, enabled } => {
                let task_id = id.clone();
                let target_enabled = *enabled;
                let res = tokio::task::spawn_blocking(move || {
                    if is_task_forbidden(&task_id) {
                        return Err(format!("计划任务 `{task_id}` 属于受保护系统任务，已拒绝"));
                    }
                    let backend = RealBackend;
                    let prev = backend
                        .query_task(&task_id)
                        .map_err(|e| e.to_string())?
                        .unwrap_or(!target_enabled);
                    backend
                        .set_task_enabled(&task_id, target_enabled)
                        .map_err(|e| e.to_string())?;
                    Ok(prev)
                })
                .await
                .map_err(|e| format!("计划任务操作异常: {e}"))?;
                match res {
                    Ok(prev_enabled) => {
                        revert_record.task_reverts.push((id.clone(), prev_enabled));
                        step_results.push(StepExecutionResult {
                            step_id: step.step_id,
                            tool_name: step.tool_name,
                            title: step.title,
                            success: true,
                            message: format!(
                                "已{}计划任务「{id}」",
                                if target_enabled { "启用" } else { "禁用" }
                            ),
                            snapshot_id: None,
                        });
                    }
                    Err(e) => step_results.push(StepExecutionResult {
                        step_id: step.step_id,
                        tool_name: step.tool_name,
                        title: step.title,
                        success: false,
                        message: e,
                        snapshot_id: None,
                    }),
                }
            }
            PlannedOperation::UninstallWhitelistedUwp {
                package_family_name,
            } => {
                let matched_rule_id = find_uwp_rule_id(package_family_name);
                match matched_rule_id {
                    Some(rule_id) => {
                        match apply_debloat_rules(
                            vec![rule_id],
                            Some("AI 副驾卸载白名单 UWP".into()),
                        )
                        .await
                        {
                            Ok(report) => {
                                if let Some(ref sid) = report.snapshot_id {
                                    snapshot_ids.push(sid.clone());
                                    revert_record.snapshot_ids.push(sid.clone());
                                }
                                step_results.push(StepExecutionResult {
                                    step_id: step.step_id,
                                    tool_name: step.tool_name,
                                    title: step.title,
                                    success: report.failed_count == 0,
                                    message: format!(
                                        "已处理白名单 UWP 应用 `{package_family_name}`"
                                    ),
                                    snapshot_id: report.snapshot_id,
                                });
                            }
                            Err(e) => step_results.push(StepExecutionResult {
                                step_id: step.step_id,
                                tool_name: step.tool_name,
                                title: step.title,
                                success: false,
                                message: e,
                                snapshot_id: None,
                            }),
                        }
                    }
                    None => step_results.push(StepExecutionResult {
                        step_id: step.step_id,
                        tool_name: step.tool_name,
                        title: step.title,
                        success: false,
                        message: format!("未在瘦身白名单中找到 UWP 应用 `{package_family_name}`"),
                        snapshot_id: None,
                    }),
                }
            }
        }
    }

    let reversible = !revert_record.snapshot_ids.is_empty()
        || !revert_record.startup_reverts.is_empty()
        || !revert_record.task_reverts.is_empty();

    if reversible && let Ok(mut records) = state.revert_records.lock() {
        records.insert(batch.plan_id.clone(), revert_record);
    }

    let success_count = step_results.iter().filter(|r| r.success).count();
    let failed_count = step_results.len().saturating_sub(success_count);
    let level = if failed_count == 0 { "info" } else { "warn" };
    logging::append_app_log(
        "ai",
        level,
        &format!(
            "approve_plan done plan_id={} ok={success_count} failed={failed_count} skipped_toctou={} reversible={reversible}",
            batch.plan_id,
            batch.skipped_toctou.len()
        ),
    );
    logging::append_ai_audit(&json!({
        "event": "approve_plan_result",
        "plan_id": batch.plan_id,
        "success_count": success_count,
        "failed_count": failed_count,
        "skipped_toctou_count": batch.skipped_toctou.len(),
        "snapshot_ids": snapshot_ids,
        "reversible": reversible,
        "steps": step_results,
    }));

    Ok(PlanExecutionReport {
        plan_id: batch.plan_id,
        step_results,
        skipped_toctou: batch.skipped_toctou,
        snapshot_ids,
        reversible,
    })
}

/// 拒绝并作废指定行动计划
#[tauri::command]
pub fn ai_reject_plan(plan_id: String, state: State<'_, AiState>) -> Result<(), String> {
    let mut store = state
        .plan_store
        .lock()
        .map_err(|_| "PlanStore 锁异常".to_string())?;
    match store.reject_plan(&plan_id) {
        Ok(()) => {
            logging::append_app_log("ai", "info", &format!("reject_plan done plan_id={plan_id}"));
            logging::append_ai_audit(&json!({
                "event": "reject_plan_result",
                "plan_id": plan_id,
            }));
            Ok(())
        }
        Err(e) => {
            let err = e.to_string();
            logging::append_app_log(
                "ai",
                "warn",
                &format!("reject_plan failed plan_id={plan_id}: {err}"),
            );
            logging::append_ai_audit(&json!({
                "event": "reject_plan_error",
                "plan_id": plan_id,
                "error": err,
            }));
            Err(err)
        }
    }
}

/// 一键撤销已执行的 AI 行动计划（回滚瘦身快照并恢复自启项/计划任务）
#[tauri::command]
pub async fn ai_revert_plan(
    plan_id: String,
    state: State<'_, AiState>,
) -> Result<PlanRevertReport, String> {
    logging::append_app_log(
        "ai",
        "info",
        &format!("revert_plan start plan_id={plan_id}"),
    );
    logging::append_ai_audit(&json!({
        "event": "revert_plan_start",
        "plan_id": plan_id,
    }));

    let record = {
        let mut records = state.revert_records.lock().map_err(|_| {
            let err = "撤销记录锁异常".to_string();
            logging::append_app_log(
                "ai",
                "error",
                &format!("revert_plan failed plan_id={plan_id}: {err}"),
            );
            logging::append_ai_audit(&json!({
                "event": "revert_plan_error",
                "plan_id": plan_id,
                "error": err,
            }));
            err
        })?;
        let rec = records.get_mut(&plan_id).ok_or_else(|| {
            let err = format!("未找到可撤销的计划记录: {plan_id}");
            logging::append_app_log("ai", "warn", &format!("revert_plan failed: {err}"));
            logging::append_ai_audit(&json!({
                "event": "revert_plan_error",
                "plan_id": plan_id,
                "error": err,
            }));
            err
        })?;
        if rec.reverted {
            let err = "该行动计划已经撤销过".to_string();
            logging::append_app_log(
                "ai",
                "warn",
                &format!("revert_plan failed plan_id={plan_id}: {err}"),
            );
            logging::append_ai_audit(&json!({
                "event": "revert_plan_error",
                "plan_id": plan_id,
                "error": err,
            }));
            return Err(err);
        }
        rec.reverted = true;
        rec.clone()
    };

    let mut restored_count = 0usize;
    let mut failed_count = 0usize;
    let mut messages = Vec::new();

    for sid in record.snapshot_ids {
        match rollback_debloat_snapshot(sid.clone()).await {
            Ok(report) => {
                restored_count += report.restored_count;
                failed_count += report.failed_count;
                messages.push(format!(
                    "已回滚快照 {sid}（恢复 {} 项，失败 {} 项）",
                    report.restored_count, report.failed_count
                ));
            }
            Err(e) => {
                failed_count += 1;
                messages.push(format!("回滚快照 {sid} 失败: {e}"));
            }
        }
    }

    if !record.startup_reverts.is_empty() || !record.task_reverts.is_empty() {
        let startup_reverts = record.startup_reverts;
        let task_reverts = record.task_reverts;
        let (r_ok, r_fail, r_msgs) = tokio::task::spawn_blocking(move || {
            let mut ok = 0usize;
            let mut fail = 0usize;
            let mut msgs = Vec::new();
            for (item, prev_enabled) in startup_reverts {
                let res = if prev_enabled {
                    match startup::enable_startup_item(&item) {
                        Ok(()) => Ok(()),
                        Err(_) if item.requires_admin => {
                            startup::startup_item_elevated(StartupAction::Enable, &item)
                        }
                        Err(e) => Err(e),
                    }
                } else {
                    match startup::disable_startup_item(&item) {
                        Ok(()) => Ok(()),
                        Err(_) if item.requires_admin => {
                            startup::startup_item_elevated(StartupAction::Disable, &item)
                        }
                        Err(e) => Err(e),
                    }
                };
                match res {
                    Ok(()) => {
                        ok += 1;
                        msgs.push(format!("已恢复自启项「{}」原状态", item.name));
                    }
                    Err(e) => {
                        fail += 1;
                        msgs.push(format!("恢复自启项「{}」失败: {e}", item.name));
                    }
                }
            }

            let backend = RealBackend;
            for (task_id, prev_enabled) in task_reverts {
                match backend.set_task_enabled(&task_id, prev_enabled) {
                    Ok(()) => {
                        ok += 1;
                        msgs.push(format!("已恢复计划任务「{task_id}」原状态"));
                    }
                    Err(e) => {
                        fail += 1;
                        msgs.push(format!("恢复计划任务「{task_id}」失败: {e}"));
                    }
                }
            }
            (ok, fail, msgs)
        })
        .await
        .map_err(|e| {
            let err = format!("撤销任务异常: {e}");
            logging::append_app_log(
                "ai",
                "error",
                &format!("revert_plan failed plan_id={plan_id}: {err}"),
            );
            logging::append_ai_audit(&json!({
                "event": "revert_plan_error",
                "plan_id": plan_id,
                "error": err,
            }));
            err
        })?;

        restored_count += r_ok;
        failed_count += r_fail;
        messages.extend(r_msgs);
    }

    let level = if failed_count == 0 { "info" } else { "warn" };
    logging::append_app_log(
        "ai",
        level,
        &format!(
            "revert_plan done plan_id={plan_id} restored={restored_count} failed={failed_count}"
        ),
    );
    logging::append_ai_audit(&json!({
        "event": "revert_plan_result",
        "plan_id": plan_id,
        "restored_count": restored_count,
        "failed_count": failed_count,
        "messages": messages,
    }));

    Ok(PlanRevertReport {
        plan_id,
        restored_count,
        failed_count,
        messages,
    })
}

/* ═══════════ 确定性核心原语执行器 ═══════════ */

async fn execute_trim_memory(
    monitor_state: &State<'_, MonitorState>,
) -> Result<pony_core::memory::TrimResult, String> {
    let cmd_tx = monitor_state
        .cmd_tx
        .as_ref()
        .ok_or_else(|| "监控服务未初始化".to_string())?;
    let (resp_tx, resp_rx) = tokio::sync::oneshot::channel();
    cmd_tx
        .send(MonitorCommand::Trim { resp: resp_tx })
        .map_err(|_| "监控通道已断开".to_string())?;
    resp_rx
        .await
        .map_err(|_| "内存整理响应通道中断".to_string())?
}

async fn execute_kill_process(
    monitor_state: &State<'_, MonitorState>,
    pid: u32,
    name: String,
) -> Result<(), String> {
    let cmd_tx = monitor_state
        .cmd_tx
        .as_ref()
        .ok_or_else(|| "监控服务未初始化".to_string())?;
    let (resp_tx, resp_rx) = tokio::sync::oneshot::channel();
    cmd_tx
        .send(MonitorCommand::Kill {
            pid,
            name,
            resp: resp_tx,
        })
        .map_err(|_| "监控通道已断开".to_string())?;
    resp_rx
        .await
        .map_err(|_| "结束进程响应通道中断".to_string())?
}

fn clean_safe_targets_sync(target_ids: &[String]) -> Result<(usize, usize), String> {
    let requested: HashSet<&str> = target_ids.iter().map(String::as_str).collect();
    let targets: Vec<_> = cleaner::default_targets()
        .into_iter()
        .filter(|t| t.level == SafetyLevel::Safe && requested.contains(t.id.as_str()))
        .collect();
    if targets.is_empty() {
        return Err("未找到匹配的 Safe 级清理目标".to_string());
    }

    let resolved = cleaner::resolve_targets(&targets);
    let mut files_to_delete: Vec<PathBuf> = Vec::new();
    for (dir_path, _) in resolved {
        if cleaner::is_path_protected(&dir_path) || !dir_path.exists() {
            continue;
        }
        collect_safe_files(&dir_path, 4, 2000, &mut files_to_delete);
    }
    if files_to_delete.is_empty() {
        return Ok((0, 0));
    }

    let del = cleaner::delete_files(&files_to_delete);
    Ok((del.success as usize, del.failed as usize))
}

fn collect_safe_files(dir: &Path, depth: usize, max_files: usize, out: &mut Vec<PathBuf>) {
    if out.len() >= max_files {
        return;
    }
    let Ok(rd) = fs::read_dir(dir) else {
        return;
    };
    for entry in rd.flatten() {
        if out.len() >= max_files {
            break;
        }
        let p = entry.path();
        if cleaner::is_path_protected(&p) {
            continue;
        }
        if let Ok(meta) = entry.metadata() {
            if meta.is_file() {
                out.push(p);
            } else if meta.is_dir() && depth > 0 {
                collect_safe_files(&p, depth - 1, max_files, out);
            }
        }
    }
}

fn execute_set_startup_item(id: &str, enabled: bool) -> Result<(StartupItem, bool), String> {
    let items = startup::list_startup_items();
    let item = items
        .into_iter()
        .find(|i| i.name.eq_ignore_ascii_case(id))
        .ok_or_else(|| format!("未找到自启项「{id}」"))?;
    let prev = item.enabled;
    if enabled {
        match startup::enable_startup_item(&item) {
            Ok(()) => Ok((item, prev)),
            Err(_) if item.requires_admin => {
                startup::startup_item_elevated(StartupAction::Enable, &item)?;
                Ok((item, prev))
            }
            Err(e) => Err(e),
        }
    } else {
        match startup::disable_startup_item(&item) {
            Ok(()) => Ok((item, prev)),
            Err(_) if item.requires_admin => {
                startup::startup_item_elevated(StartupAction::Disable, &item)?;
                Ok((item, prev))
            }
            Err(e) => Err(e),
        }
    }
}

fn find_uwp_rule_id(package_family_name: &str) -> Option<String> {
    builtin_rules().into_iter().find_map(|rule| {
        let matched = rule.targets.iter().any(|t| match t {
            RuleTarget::AppxPackage {
                package_family_name: pfn,
                ..
            } => pfn.eq_ignore_ascii_case(package_family_name),
            _ => false,
        });
        if matched { Some(rule.id) } else { None }
    })
}
