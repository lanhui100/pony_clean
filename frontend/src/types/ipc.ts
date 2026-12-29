/**
 * 前后端 Tauri IPC 共享类型唯一真源（Single Source of Truth）。
 * 字段命名严格与 Rust `serde` 序列化契约对齐。
 */

/**
 * 后端 `SafetyLevel` 序列化为小写（`#[serde(rename_all = "lowercase")]`）。
 * level 类型化为联合类型后，大写 'Confirm' 比较会触发 TS2367 编译期拦截。
 */
export type SafetyLevel = 'safe' | 'confirm' | 'forbidden'

export interface CustomTarget {
  id: string
  path: string
  level: SafetyLevel
  category: string
  description: string
  enabled: boolean
}

/** 自动内存守护配置（与后端 pony_core::memory::MemoryGuardConfig 对齐） */
export interface MemoryGuardConfig {
  enabled: boolean
  threshold_pct: number
  cooldown_secs: number
  exclude_foreground: boolean
  min_process_mb: number
  whitelist: string[]
}

/** 自动后台能效模式（Auto EcoQoS）配置 */
export interface AutoEcoConfig {
  enabled: boolean
  background_delay_secs: number
  apps: string[]
}

/** 插电/电池自动切换电源计划配置 */
export interface AutoPowerConfig {
  enabled: boolean
  on_battery_plan: PowerPlanKind
  on_ac_plan: PowerPlanKind
}

/** 管家自主权三档模式 */
export type AgentAutonomyMode = 'auto_safe' | 'notify_only' | 'silent'

/** 一键场景模式包 */
export type ScenePreset = 'office_saver' | 'creator_perf' | 'gaming_dnd'

/** 主动桌面管家策略配置 */
export interface AgentPolicyConfig {
  mode: AgentAutonomyMode
  fullscreen_dnd: boolean
  daily_llm_limit: number
  ignored_apps: string[]
}

/** 统一应用与清理配置（与后端 pony_core::cleaner::PonyConfig 对齐） */
export interface AppConfig {
  version?: number
  alert_cpu_pct: number
  alert_mem_pct: number
  autostart: boolean
  auto_update: boolean
  disabled_target_ids: string[]
  disabled_targets: string[]
  custom_exclude_paths: string[]
  per_target_config: Record<string, unknown>
  custom_targets: CustomTarget[]
  /** TASK-028：磁盘分析参数（旧配置缺失为 null，UI 回退默认 100/3） */
  disk_scan?: { min_bytes_mb?: number | null; dir_depth?: number | null } | null
  /** 自动内存守护配置 */
  memory_guard?: MemoryGuardConfig
  /** 自动后台能效模式配置 */
  auto_eco?: AutoEcoConfig
  /** 插电/电池自动切换电源计划配置 */
  auto_power?: AutoPowerConfig
  /** 主动桌面管家三档策略配置 */
  agent_policy?: AgentPolicyConfig
  /** 当前激活的一键场景模式 */
  active_scene?: ScenePreset | null
}

export interface CleanItem {
  path: string
  size_bytes: number
  level: SafetyLevel
  category: string
  /** 所属扫描目标的中文描述（如「旧驱动备份」），高级区按目标语义分组展示用 */
  label?: string
}

export interface DeleteResult {
  success: number
  failed: number
  errors: string[]
}

export interface CategorySummary {
  files: number
  bytes: number
}

export interface CleanLogEntry {
  timestamp: string
  total_files: number
  total_bytes: number
  success: number
  failed: number
  errors: string[]
  by_category: Record<string, CategorySummary>
}

export interface CleanLogSummary {
  entries: CleanLogEntry[]
}

export interface ScanWarningPayload {
  type: string
  target_id?: string
  items?: number
  path?: string
  pattern?: string
  service?: string
  reason?: string
  count?: number
  first_error?: string
}

export interface LargeFile {
  path: string
  size_bytes: number
  modified_secs: number
  kind: 'video' | 'archive' | 'installer' | 'image' | 'document' | 'other'
  /** 删除风险：installer/AppData 等为 confirm（默认不勾选，需二次确认） */
  level: 'safe' | 'confirm'
}

export interface DirUsage {
  path: string
  size_bytes: number
  file_count: number
}

/** 公网连通质量（与后端 NetQuality serde 小写序列化对齐） */
export type NetQuality = 'good' | 'poor' | 'offline'

/** 内存压力等级 */
export type MemoryPressure = 'normal' | 'elevated' | 'high' | 'critical'

/** 深度内存分解快照（单位 MB） */
export interface MemoryBreakdown {
  physical_used_mb: number
  physical_available_mb: number
  physical_total_mb: number
  physical_used_pct: number
  commit_used_mb: number
  commit_limit_mb: number
  commit_used_pct: number
  swap_used_mb: number
  swap_total_mb: number
  system_cache_mb: number
  kernel_paged_mb: number
  kernel_nonpaged_mb: number
  pressure: MemoryPressure
}

/** 处理器静态与频率遥测摘要 */
export interface CpuDetail {
  logical_cores: number
  physical_cores?: number | null
  freq_mhz: number
  brand?: string
}

/** 单个本地磁盘分区容量信息 */
export interface DiskVolumeInfo {
  mount_point: string
  name: string
  file_system: string
  kind: string
  used_gb: number
  total_gb: number
  available_gb: number
  is_removable: boolean
}

/** 自动内存守护运行态统计 */
export interface AutoTrimStats {
  enabled: boolean
  threshold_pct: number
  trigger_count: number
  total_freed_mb: number
  last_freed_mb: number
  last_triggered_epoch_secs?: number | null
}

/** Windows 电源计划分类 */
export type PowerPlanKind =
  | 'power_saver'
  | 'balanced'
  | 'high_performance'
  | 'ultimate_performance'
  | 'custom'
  | 'unknown'

/** 当前电源计划摘要 */
export interface PowerPlanInfo {
  kind: PowerPlanKind
  label: string
  guid?: string | null
}

/** 进程调度优先级档位 */
export type ProcessPriority = 'idle' | 'below_normal' | 'normal' | 'above_normal' | 'high'

/** 能效模式（EcoQoS）操作结果 */
export interface EcoQosResult {
  pid: number
  enabled: boolean
  eco_qos_applied: boolean
  priority_applied: boolean
  message: string
}

/** 自动后台能效模式运行态统计 */
export interface AutoEcoStats {
  enabled: boolean
  rule_count: number
  throttled_pids: number
  throttled_apps: string[]
}

/** 单个应用的内存增长趋势摘要 */
export interface AppMemoryTrend {
  name: string
  current_mb: number
  delta_mb: number
  window_secs: number
  is_growing: boolean
}

/** 当前系统供电来源与电池电量 */
export interface PowerStatus {
  on_ac_power?: boolean | null
  battery_pct?: number | null
  is_charging: boolean
  has_battery: boolean
}

/** 单个系统级大块头空间占用条目（只读透视） */
export interface SystemFootprintItem {
  id: string
  label: string
  path: string
  size_bytes: number
  estimated?: boolean
  advice: string
}

/** C 盘系统级大块头只读透视汇总 */
export interface SystemFootprintSummary {
  items: SystemFootprintItem[]
  total_bytes: number
}

/** 哨兵异常事件分类 */
export type SentinelKind =
  | 'high_memory'
  | 'memory_growth'
  | 'background_high_cpu'
  | 'battery_high_power'
  | 'low_disk_space'
  | 'heavy_startup_footprint'

/** 哨兵建议或已自动执行的安全动作 */
export type SentinelAction =
  | { type: 'trim_memory' }
  | { type: 'trim_app'; app_name: string }
  | { type: 'enable_eco_mode'; pid: number; name: string }
  | { type: 'switch_power_plan'; plan: PowerPlanKind }
  | { type: 'open_space_clean' }
  | { type: 'open_startup' }

/** 面向普通用户的管家提醒或自动护航回执 */
export interface SentinelAlert {
  id: string
  kind: SentinelKind
  level: string
  title: string
  message: string
  target_app?: string | null
  action: SentinelAction
  action_label: string
  auto_handled?: boolean
  auto_result?: string | null
  created_epoch_secs: number
}

/** 零延迟实时电脑健康体检报告 */
export interface HealthCheckup {
  score: number
  grade: 'good' | 'fair' | 'poor' | string
  headline: string
  tips: string[]
}

/** 系统资源摘要（含 SPEC-039 与深度 Windows 资源遥测） */
export interface SystemSummary {
  cpu_total: number
  mem_used_mb: number
  mem_total_mb: number
  process_count: number
  disk_used_gb: number
  disk_total_gb: number
  net_down_bps?: number
  net_up_bps?: number
  net_quality?: NetQuality | null
  net_latency_ms?: number | null
  /** GPU 总占用百分比（0–100）；无独显/不支持环境为 null */
  gpu_usage_pct?: number | null
  /** 系统磁盘总读取速率（B/s） */
  disk_read_bps?: number
  /** 系统磁盘总写入速率（B/s） */
  disk_write_bps?: number
  /** 最近 30 个采样点的 CPU 占用历史（%） */
  cpu_history?: number[]
  /** 最近 30 个采样点的内存占用历史（%） */
  mem_history?: number[]
  /** 最近 30 个采样点的 GPU 占用历史（%） */
  gpu_history?: number[]
  /** 最近 30 个采样点的磁盘总 I/O 吞吐历史（读+写 B/s） */
  disk_io_history?: number[]
  /** 深度内存分解（Commit / 缓存 / 内核池 / 压力等级） */
  memory_breakdown?: MemoryBreakdown
  /** 处理器核心数与频率 */
  cpu_detail?: CpuDetail
  /** 全部本地磁盘分区列表 */
  disk_volumes?: DiskVolumeInfo[]
  /** 自动内存守护统计 */
  auto_trim?: AutoTrimStats
  /** 当前 Windows 电源计划 */
  power_plan?: PowerPlanInfo
  /** 当前系统供电来源与电池电量 */
  power_status?: PowerStatus
  /** 自动后台能效模式统计 */
  auto_eco?: AutoEcoStats
  /** 持续上涨 / 内存增长显著的应用趋势列表 */
  memory_trends?: AppMemoryTrend[]
  /** 当前活跃的管家哨兵提醒 */
  active_alert?: SentinelAlert | null
  /** 最近 20 条管家护航/提醒动态 */
  recent_activities?: SentinelAlert[]
  /** 零延迟实时电脑健康体检报告 */
  health_checkup?: HealthCheckup
}

/** 进程快照（含 SPEC-039 进程级磁盘读写速率 B/s 与私有提交内存） */
export interface ProcessInfo {
  pid: number
  name: string
  cpu: number
  mem_mb: number
  private_mb?: number | null
  status: string
  exe_path: string | null
  disk_read_bps?: number
  disk_write_bps?: number
}

export interface Snapshot {
  summary: SystemSummary
  processes: ProcessInfo[]
}

export interface TrimResult {
  attempted: number
  success: number
  failed: number
  skipped: number
  freed_mb: number
}

export interface StartupItem {
  name: string
  command: string
  exe_path: string
  source: 'registry_user' | 'registry_machine' | 'folder_user' | 'folder_machine'
  requires_admin: boolean
  enabled: boolean
  icon: string | null
  reg_name?: string | null
  expand_sz?: boolean
}

/* ═══════════ Win11 声明式瘦身与快照（SPEC-038） ═══════════ */

export type DebloatRisk = 'safe' | 'confirm' | 'forbidden'

export type DebloatCategory =
  | 'ads_and_suggestions'
  | 'telemetry'
  | 'ai_and_background'
  | 'preinstalled_apps'

export type PrivilegeScope = 'user_scope' | 'admin_scope'

export type RuleApplyState = 'applied' | 'not_applied' | 'partial' | 'not_applicable' | 'error'

export interface DebloatRuleItem {
  id: string
  name: string
  description: string
  impact_note: string
  category: DebloatCategory
  risk: DebloatRisk
  scope: PrivilegeScope
  requires_admin: boolean
  min_os_build?: number | null
  max_os_build?: number | null
  applied: boolean
  state: RuleApplyState
  detail?: string | null
}

export interface RuleExecutionOutcome {
  rule_id: string
  success: boolean
  skipped: boolean
  message: string
}

export interface ApplyReport {
  snapshot_id?: string | null
  snapshot_ids?: string[]
  applied_count: number
  skipped_count: number
  failed_count: number
  outcomes: RuleExecutionOutcome[]
}

export interface RollbackReport {
  snapshot_id?: string | null
  restored_count: number
  skipped_count: number
  failed_count: number
  outcomes: RuleExecutionOutcome[]
}

export interface SnapshotEntry {
  rule_id: string
  rule_name: string
  captured_at: string
  targets: unknown[]
}

export interface DebloatSnapshot {
  id: string
  created_at: string
  label: string
  rule_ids: string[]
  entries: SnapshotEntry[]
  rolled_back: boolean
  rolled_back_at?: string | null
}

export interface DriftItem {
  rule_id: string
  rule_name: string
  category: DebloatCategory
  risk: DebloatRisk
  requires_admin: boolean
  expected_applied: boolean
  current_state: RuleApplyState
  reason: string
}

/* ═══════════ 受控执行型 AI 操作员（SPEC-040） ═══════════ */

export type ProtocolKind = 'openai_chat' | 'openai_responses' | 'anthropic_messages'

export type ProviderKind =
  | 'openai'
  | 'deepseek'
  | 'google_gemini'
  | 'anthropic'
  | 'openrouter'
  | 'ollama'
  | 'lm_studio'
  | 'custom'

export interface ProviderPreset {
  kind: ProviderKind
  display_name: string
  default_protocol: ProtocolKind
  supported_protocols: ProtocolKind[]
  default_base_url: string
  requires_api_key: boolean
  description: string
}

export interface AiProfileView {
  id: string
  name: string
  provider_kind: ProviderKind
  protocol: ProtocolKind
  base_url: string
  model: string
  has_api_key: boolean
  api_key_masked?: string | null
  cached_models: string[]
}

export interface AiConfigView {
  enabled: boolean
  active_profile_id?: string | null
  timeout_sec: number
  profiles: AiProfileView[]
}

export interface SaveAiProfileInput {
  id: string
  name: string
  provider_kind: ProviderKind
  protocol: ProtocolKind
  base_url: string
  model: string
  api_key?: string | null
  clear_api_key?: boolean
  cached_models?: string[] | null
}

export interface ProfileProbeInput {
  id?: string | null
  name?: string | null
  provider_kind: ProviderKind
  protocol: ProtocolKind
  base_url: string
  model?: string
  api_key?: string | null
}

export interface ModelsFetchResult {
  models: string[]
  fallback_manual_input: boolean
  warning?: string | null
}

export interface ConnectionTestResult {
  ok: boolean
  latency_ms: number
  supports_tool_calling: boolean
  degraded_read_only: boolean
  status_code?: number | null
  message: string
}

export type ToolTier = 'l0_read_only' | 'l1_safe_write' | 'l2_confirm_write'

export type PlannedOperation =
  | { kind: 'trim_memory' }
  | { kind: 'clean_safe_targets'; target_ids: string[] }
  | { kind: 'apply_debloat_rules'; rule_ids: string[] }
  | { kind: 'set_startup_item'; id: string; enabled: boolean }
  | { kind: 'set_scheduled_task'; id: string; enabled: boolean }
  | { kind: 'kill_process'; pid: number; expected_name: string }
  | { kind: 'uninstall_whitelisted_uwp'; package_family_name: string }

export interface ProcessIdentity {
  pid: number
  name: string
  start_time: number
}

export interface ActionStep {
  step_id: string
  tool_name: string
  tier: ToolTier
  title: string
  description: string
  reversible: boolean
  requires_uac: boolean
  operation: PlannedOperation
  process_snapshot?: ProcessIdentity | null
}

export interface BlockedStepNotice {
  tool_name: string
  reason_code: string
  message: string
}

export interface ActionPlan {
  plan_id: string
  created_at_ms: number
  expires_at_ms: number
  steps: ActionStep[]
  blocked_notices?: BlockedStepNotice[]
  requires_uac: boolean
}

export interface PlanningOutcome {
  assistant_text: string
  plan?: ActionPlan | null
  l0_calls_used: number
  degraded_read_only: boolean
}

export interface ToctouSkip {
  step_id: string
  tool_name: string
  reason: string
}

export interface StepExecutionResult {
  step_id: string
  tool_name: string
  title: string
  success: boolean
  message: string
  snapshot_id?: string | null
}

export interface PlanExecutionReport {
  plan_id: string
  step_results: StepExecutionResult[]
  skipped_toctou?: ToctouSkip[]
  snapshot_ids?: string[]
  reversible: boolean
}

export interface PlanRevertReport {
  plan_id: string
  restored_count: number
  failed_count: number
  messages: string[]
}
