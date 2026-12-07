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

/** 系统资源摘要（含 SPEC-039 GPU / 磁盘 I/O / 30 点趋势历史） */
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
}

/** 进程快照（含 SPEC-039 进程级磁盘读写速率 B/s） */
export interface ProcessInfo {
  pid: number
  name: string
  cpu: number
  mem_mb: number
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
