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
}

export interface ProcessInfo {
  pid: number
  name: string
  cpu: number
  mem_mb: number
  status: string
  exe_path: string | null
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
