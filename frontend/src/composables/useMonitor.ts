import { invoke } from '@tauri-apps/api/core'
import { ref, shallowRef, onMounted, onUnmounted, computed } from 'vue'
import {
  isPermissionGranted,
  requestPermission,
  sendNotification,
} from '@tauri-apps/plugin-notification'

import type {
  AgentAutonomyMode,
  AgentPolicyConfig,
  AppConfig,
  AppMemoryTrend,
  AutoEcoConfig,
  AutoEcoStats,
  AutoPowerConfig,
  AutoTrimStats,
  CpuDetail,
  DiskVolumeInfo,
  EcoQosResult,
  HealthCheckup,
  MemoryBreakdown,
  NetQuality,
  PowerPlanInfo,
  PowerPlanKind,
  PowerStatus,
  ProcessPriority,
  ScenePreset,
  SentinelAction,
  SentinelAlert,
  Snapshot as BaseSnapshot,
  SystemSummary as BaseSystemSummary,
  ProcessInfo as BaseProcessInfo,
  TrimResult,
} from '../types/ipc'

/** SPEC-039 扩展系统摘要类型（所有新增字段可选，完全兼容旧后端与 types/ipc.ts） */
export interface SystemSummary extends BaseSystemSummary {
  gpu_usage_pct?: number | null
  disk_read_bps?: number
  disk_write_bps?: number
  cpu_history?: number[]
  mem_history?: number[]
  gpu_history?: number[]
  disk_io_history?: number[]
  memory_breakdown?: MemoryBreakdown
  cpu_detail?: CpuDetail
  disk_volumes?: DiskVolumeInfo[]
  auto_trim?: AutoTrimStats
  power_plan?: PowerPlanInfo
  power_status?: PowerStatus
  auto_eco?: AutoEcoStats
  memory_trends?: AppMemoryTrend[]
  active_alert?: SentinelAlert | null
  recent_activities?: SentinelAlert[]
  health_checkup?: HealthCheckup
}

/** SPEC-039 扩展进程快照类型（新增进程级磁盘读写速率 B/s 与私有提交内存） */
export interface ProcessInfo extends BaseProcessInfo {
  private_mb?: number | null
  disk_read_bps?: number
  disk_write_bps?: number
}

export interface Snapshot extends Omit<BaseSnapshot, 'summary' | 'processes'> {
  summary: SystemSummary
  processes: ProcessInfo[]
}

export type {
  AgentAutonomyMode,
  AgentPolicyConfig,
  AppMemoryTrend,
  AutoEcoConfig,
  AutoEcoStats,
  AutoPowerConfig,
  AutoTrimStats,
  CpuDetail,
  DiskVolumeInfo,
  EcoQosResult,
  HealthCheckup,
  MemoryBreakdown,
  NetQuality,
  PowerPlanInfo,
  PowerPlanKind,
  PowerStatus,
  ProcessPriority,
  ScenePreset,
  SentinelAction,
  SentinelAlert,
  TrimResult,
}

const sharedProcesses = shallowRef<ProcessInfo[]>([])
const sharedSummary = ref<SystemSummary | null>(null)
const sharedLoading = ref(true)
const sharedError = ref<string | null>(null)
let sharedTimer: ReturnType<typeof setInterval> | null = null
let sharedRefCount = 0
let hasData = false
let currentInterval = 2000
/** 固定进程列表：暂停轮询，保留当前快照（模块级，跨实例重挂载不丢） */
const paused = ref(false)

// 告警阈值（从后端配置加载，默认 80/85）
let alertCpuPct = 80
let alertMemPct = 85
let alertActive = false
let alertNotified = false

async function loadConfig() {
  try {
    const cfg = await invoke<AppConfig>('get_config')
    alertCpuPct = cfg.alert_cpu_pct || 80
    alertMemPct = cfg.alert_mem_pct || 85
  } catch {
    // 使用默认阈值
  }
}

async function maybeSendAlert(summary: SystemSummary) {
  const cpuHigh = summary.cpu_total >= alertCpuPct
  const memHigh = summary.mem_total_mb > 0
    && (summary.mem_used_mb / summary.mem_total_mb) * 100 >= alertMemPct
  alertActive = cpuHigh || memHigh
  if (!alertActive) {
    alertNotified = false
    return
  }
  if (alertNotified) return
  alertNotified = true

  try {
    let granted = await isPermissionGranted()
    if (!granted) granted = (await requestPermission()) === 'granted'
    if (!granted) return
    const parts: string[] = []
    if (cpuHigh) parts.push(`CPU ${summary.cpu_total.toFixed(0)}%`)
    if (memHigh) parts.push(`内存 ${((summary.mem_used_mb / summary.mem_total_mb) * 100).toFixed(0)}%`)
    sendNotification({
      title: 'PonyClean 占用提醒',
      body: `${parts.join(' / ')} 占用过高，建议打开面板查看或清理`,
    })
  } catch {
    // 通知失败静默（dev 环境 toast 可能不可用）
  }
}

export function useMonitor() {
  sharedRefCount++

  const processes = sharedProcesses
  const summary = sharedSummary
  const loading = sharedLoading
  const error = sharedError

  const cpuPercent = computed(() => {
    if (!summary.value) return 0
    return Math.round(summary.value.cpu_total)
  })

  const memPercent = computed(() => {
    if (!summary.value || summary.value.mem_total_mb === 0) return 0
    return Math.round((summary.value.mem_used_mb / summary.value.mem_total_mb) * 100)
  })

  const diskPct = computed(() => {
    if (!summary.value || summary.value.disk_total_gb <= 0) return 0
    return (summary.value.disk_used_gb / summary.value.disk_total_gb) * 100
  })

  const diskUsedGb = computed(() => summary.value?.disk_used_gb ?? 0)
  const diskTotalGb = computed(() => summary.value?.disk_total_gb ?? 0)

  // 网络监控（SPEC-032）：?? null 兜底旧后端缺字段（灰点/「—」降级）
  const netQuality = computed<NetQuality | null>(() => summary.value?.net_quality ?? null)
  const netLatencyMs = computed<number | null>(() => summary.value?.net_latency_ms ?? null)
  const netDownBps = computed(() => summary.value?.net_down_bps ?? 0)
  const netUpBps = computed(() => summary.value?.net_up_bps ?? 0)

  // GPU 与磁盘 I/O 监控 + 30 点波形历史（SPEC-039）
  const gpuPercent = computed<number | null>(() => summary.value?.gpu_usage_pct ?? null)
  const diskReadBps = computed(() => summary.value?.disk_read_bps ?? 0)
  const diskWriteBps = computed(() => summary.value?.disk_write_bps ?? 0)
  const diskIoBps = computed(() => diskReadBps.value + diskWriteBps.value)
  const cpuHistory = computed<number[]>(() => summary.value?.cpu_history ?? [])
  const memHistory = computed<number[]>(() => summary.value?.mem_history ?? [])
  const gpuHistory = computed<number[]>(() => summary.value?.gpu_history ?? [])
  const diskIoHistory = computed<number[]>(() => summary.value?.disk_io_history ?? [])
  const memoryBreakdown = computed<MemoryBreakdown | null>(
    () => summary.value?.memory_breakdown ?? null,
  )
  const cpuDetail = computed<CpuDetail | null>(() => summary.value?.cpu_detail ?? null)
  const diskVolumes = computed<DiskVolumeInfo[]>(() => summary.value?.disk_volumes ?? [])
  const autoTrim = computed<AutoTrimStats | null>(() => summary.value?.auto_trim ?? null)
  const powerPlan = computed<PowerPlanInfo | null>(() => summary.value?.power_plan ?? null)
  const powerStatus = computed<PowerStatus | null>(() => summary.value?.power_status ?? null)
  const autoEco = computed<AutoEcoStats | null>(() => summary.value?.auto_eco ?? null)
  const memoryTrends = computed<AppMemoryTrend[]>(() => summary.value?.memory_trends ?? [])
  const activeAlert = computed<SentinelAlert | null>(() => summary.value?.active_alert ?? null)
  const recentActivities = computed<SentinelAlert[]>(() => summary.value?.recent_activities ?? [])
  const healthCheckup = computed<HealthCheckup | null>(() => summary.value?.health_checkup ?? null)

  async function fetch() {
    try {
      const snap = await invoke<Snapshot>('get_processes')
      summary.value = snap.summary
      processes.value = snap.processes
      loading.value = false
      error.value = null
      hasData = true
      maybeSendAlert(snap.summary)
    } catch (e) {
      if (hasData) {
        error.value = String(e)
        loading.value = false
      }
    }
  }

  function setPollInterval(ms: number) {
    if (ms === currentInterval) return
    currentInterval = ms
    if (sharedTimer) {
      clearInterval(sharedTimer)
      fetch()
      sharedTimer = setInterval(fetch, ms)
    }
  }

  /** 固定/恢复进程列表：固定时暂停轮询（保留当前快照），恢复时立即刷新并继续轮询 */
  function setPaused(p: boolean) {
    if (p === paused.value) return
    paused.value = p
    if (p) {
      if (sharedTimer) clearInterval(sharedTimer)
      sharedTimer = null
    } else if (sharedRefCount > 0) {
      fetch()
      sharedTimer = setInterval(fetch, currentInterval)
    }
  }

  async function killProcess(pid: number, name: string): Promise<string> {
    try {
      await invoke('kill_process', { pid, name })
      return '✓ 进程已终止'
    } catch (e) {
      return `✗ ${e}`
    }
  }

  async function trimMemory(): Promise<TrimResult> {
    return invoke<TrimResult>('trim_memory')
  }

  async function trimProcess(pid: number): Promise<TrimResult> {
    return invoke<TrimResult>('trim_process', { pid })
  }

  async function trimProcessesByName(name: string): Promise<TrimResult> {
    return invoke<TrimResult>('trim_processes_by_name', { name })
  }

  async function setProcessEfficiencyMode(
    pid: number,
    name: string,
    enabled: boolean,
  ): Promise<EcoQosResult> {
    return invoke<EcoQosResult>('set_process_efficiency_mode', { pid, name, enabled })
  }

  async function setProcessPriority(
    pid: number,
    name: string,
    priority: ProcessPriority,
  ): Promise<string> {
    return invoke<string>('set_process_priority', { pid, name, priority })
  }

  async function setPowerPlan(kind: PowerPlanKind): Promise<PowerPlanInfo> {
    const info = await invoke<PowerPlanInfo>('set_power_plan', { kind })
    if (summary.value) {
      summary.value = { ...summary.value, power_plan: info }
    }
    return info
  }

  async function dismissSentinelAlert(id: string, ignoreApp?: string | null): Promise<void> {
    await invoke('dismiss_sentinel_alert', {
      id,
      ignoreApp: ignoreApp ?? null,
    })
    if (summary.value && summary.value.active_alert?.id === id) {
      summary.value = { ...summary.value, active_alert: null }
    }
  }

  async function revertSentinelAction(alert: SentinelAlert): Promise<string> {
    return invoke<string>('revert_sentinel_action', { alert })
  }

  /** 从 exe 路径提取图标，返回 base64 data URL */
  async function getProcessIcon(exePath: string): Promise<string | null> {
    try {
      return (await invoke<string | null>('get_process_icon', { exePath })) ?? null
    } catch {
      return null
    }
  }

  /** 更新告警阈值（设置面板保存后调用） */
  function setAlertThresholds(cpuPct: number, memPct: number) {
    alertCpuPct = cpuPct
    alertMemPct = memPct
  }

  function start() {
    if (sharedTimer) return
    loadConfig().finally(() => {
      if (paused.value) return // 保持固定状态，不启动轮询
      fetch()
      sharedTimer = setInterval(fetch, currentInterval)
    })
  }

  function stop() {
    if (sharedRefCount > 1) return
    if (sharedTimer) clearInterval(sharedTimer)
    sharedTimer = null
  }

  onMounted(start)
  onUnmounted(() => {
    sharedRefCount--
    if (sharedRefCount <= 0) {
      if (sharedTimer) clearInterval(sharedTimer)
      sharedTimer = null
    }
  })

  return {
    processes,
    summary,
    loading,
    error,
    paused,
    cpuPercent,
    memPercent,
    diskPct,
    diskUsedGb,
    diskTotalGb,
    netQuality,
    netLatencyMs,
    netDownBps,
    netUpBps,
    gpuPercent,
    diskReadBps,
    diskWriteBps,
    diskIoBps,
    cpuHistory,
    memHistory,
    gpuHistory,
    diskIoHistory,
    memoryBreakdown,
    cpuDetail,
    diskVolumes,
    autoTrim,
    powerPlan,
    powerStatus,
    autoEco,
    memoryTrends,
    activeAlert,
    recentActivities,
    healthCheckup,
    killProcess,
    trimMemory,
    trimProcess,
    trimProcessesByName,
    setProcessEfficiencyMode,
    setProcessPriority,
    setPowerPlan,
    dismissSentinelAlert,
    revertSentinelAction,
    getProcessIcon,
    setAlertThresholds,
    setPaused,
    fetch,
    setPollInterval,
    start,
    stop,
  }
}