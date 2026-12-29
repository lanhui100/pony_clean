<script setup lang="ts">
import { ref, computed, watch, onUnmounted } from 'vue'
import { X, Zap, Loader2, Pin, PinOff, Leaf, Sparkles, ShieldCheck, Layers, List } from 'lucide-vue-next'
import { Toast } from '../components/ui/toast'
import NetDot from '../components/NetDot.vue'
import SparklineChart, { type SparklineTone } from '../components/SparklineChart.vue'
import {
  useMonitor,
  type PowerPlanKind,
  type ProcessInfo,
} from '../composables/useMonitor'

const {
  processes,
  summary,
  loading,
  error,
  paused,
  killProcess,
  trimMemory,
  trimProcess,
  trimProcessesByName,
  setProcessEfficiencyMode,
  setPowerPlan,
  getProcessIcon,
  setPaused,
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
  autoTrim,
  powerPlan,
  powerStatus,
  autoEco,
  memoryTrends,
  activeAlert,
  dismissSentinelAlert,
} = useMonitor()

const props = defineProps<{
  search: string
}>()

const sortKey = ref<'name' | 'cpu' | 'mem_mb' | 'mem_pct' | 'disk_io'>('mem_mb')
const sortDir = ref<'asc' | 'desc'>('desc')
/** 默认按应用名聚合，避免 Chrome/Edge/VSCode 几十个子进程分散视线 */
const groupByApp = ref(true)

// 图标缓存：exe_path → base64 data URL
const iconCache = ref<Record<string, string>>({})
const loadingIcons = ref<Record<string, boolean>>({})

async function loadIcon(exePath: string | null) {
  if (!exePath) return
  if (iconCache.value[exePath]) return
  if (loadingIcons.value[exePath]) return
  loadingIcons.value = { ...loadingIcons.value, [exePath]: true }
  const dataUrl = await getProcessIcon(exePath)
  if (dataUrl) {
    iconCache.value = { ...iconCache.value, [exePath]: dataUrl }
  }
  loadingIcons.value = { ...loadingIcons.value, [exePath]: false }
}

const killMsg = ref('')
let killTimer: ReturnType<typeof setTimeout> | null = null
const confirmPid = ref<number | null>(null)
let confirmTimer: ReturnType<typeof setTimeout> | null = null
const killingPids = ref<Record<number, boolean>>({})

const trimMsg = ref('')
const trimming = ref(false)
let trimTimer: ReturnType<typeof setTimeout> | null = null
const switchingPlan = ref(false)

const POWER_PLAN_OPTIONS: { kind: PowerPlanKind; label: string }[] = [
  { kind: 'power_saver', label: '节能' },
  { kind: 'balanced', label: '平衡' },
  { kind: 'high_performance', label: '高性能' },
]

// 固定列表：暂停轮询，便于稳定关闭目标程序
function togglePinned() {
  setPaused(!paused.value)
}

function flashActionMsg(msg: string, durationMs = 3500) {
  trimMsg.value = msg
  if (trimTimer) clearTimeout(trimTimer)
  trimTimer = setTimeout(() => { trimMsg.value = '' }, durationMs)
}

async function handleTrim() {
  if (trimming.value) return
  trimming.value = true
  trimMsg.value = ''
  try {
    const r = await trimMemory()
    flashActionMsg(`✓ 已释放 ${r.freed_mb.toFixed(1)} MB 内存（处理 ${r.success} 个进程）`, 4000)
  } catch (e) {
    flashActionMsg(`✗ ${e}`, 4000)
  }
  trimming.value = false
}

async function handleTrimTarget(row: DisplayRow) {
  try {
    const r = row.isGroup
      ? await trimProcessesByName(row.name)
      : await trimProcess(row.pid)
    flashActionMsg(`✓ ${row.name} 已释放 ${r.freed_mb.toFixed(1)} MB`)
  } catch (e) {
    flashActionMsg(`✗ ${e}`)
  }
}

async function handleEcoMode(row: DisplayRow) {
  try {
    if (row.isGroup) {
      let okCount = 0
      const targets = row.pids.slice(0, 12)
      for (const pid of targets) {
        try {
          await setProcessEfficiencyMode(pid, row.name, true)
          okCount++
        } catch {
          // 跳过个别受保护或已退出子进程
        }
      }
      if (okCount > 0) {
        flashActionMsg(`✓ 已为 ${row.name}（${okCount} 个进程）启用能效模式`)
      } else {
        flashActionMsg(`✗ 无法为 ${row.name} 启用能效模式（可能权限不足）`)
      }
    } else {
      const res = await setProcessEfficiencyMode(row.pid, row.name, true)
      flashActionMsg(`✓ ${res.message}`)
    }
  } catch (e) {
    flashActionMsg(`✗ ${e}`)
  }
}

async function handleSwitchPowerPlan(kind: PowerPlanKind) {
  if (switchingPlan.value || powerPlan.value?.kind === kind) return
  switchingPlan.value = true
  try {
    const res = await setPowerPlan(kind)
    flashActionMsg(`✓ 已切换至「${res.label}」电源计划`)
  } catch (e) {
    flashActionMsg(`✗ ${e}`)
  }
  switchingPlan.value = false
}

async function handleExecuteActiveAlert() {
  const alert = activeAlert.value
  if (!alert) return
  try {
    const act = alert.action
    if (act.type === 'trim_memory') {
      const r = await trimMemory()
      flashActionMsg(`✓ 已释放 ${r.freed_mb.toFixed(1)} MB 闲置内存`)
    } else if (act.type === 'trim_app') {
      const r = await trimProcessesByName(act.app_name)
      flashActionMsg(`✓ 已为 ${act.app_name} 释放 ${r.freed_mb.toFixed(1)} MB 内存`)
    } else if (act.type === 'enable_eco_mode') {
      const r = await setProcessEfficiencyMode(act.pid, act.name, true)
      flashActionMsg(`✓ ${r.message}`)
    } else if (act.type === 'switch_power_plan') {
      const r = await setPowerPlan(act.plan)
      flashActionMsg(`✓ 已切换为「${r.label}」`)
    } else if (act.type === 'open_space_clean') {
      flashActionMsg('请切换到「空间」页一键清理 C 盘垃圾')
    } else if (act.type === 'open_startup') {
      flashActionMsg('请切换到「自启」页关闭不常用的开机自启项')
    }
    await dismissSentinelAlert(alert.id)
  } catch (e) {
    flashActionMsg(`✗ ${e}`)
  }
}

async function handleDismissActiveAlert(ignoreApp?: string | null) {
  const alert = activeAlert.value
  if (!alert) return
  try {
    await dismissSentinelAlert(alert.id, ignoreApp)
    if (ignoreApp) {
      flashActionMsg(`✓ 以后不再提醒或干预 ${ignoreApp}`)
    }
  } catch (e) {
    flashActionMsg(`✗ ${e}`)
  }
}

interface ProcessRow extends ProcessInfo {
  mem_pct: number
  disk_io: number
}

interface DisplayRow extends ProcessRow {
  key: string
  isGroup: boolean
  count: number
  pids: number[]
  trendDeltaMb?: number
  isGrowing?: boolean
  isAutoThrottled?: boolean
}

const filtered = computed<DisplayRow[]>(() => {
  const total = summary.value?.mem_total_mb ?? 0
  const trendMap = new Map<string, { delta_mb: number; is_growing: boolean }>()
  for (const t of memoryTrends.value) {
    trendMap.set(t.name.toLowerCase(), { delta_mb: t.delta_mb, is_growing: t.is_growing })
  }
  const throttledSet = new Set(
    (autoEco.value?.throttled_apps ?? []).map((a) => a.toLowerCase()),
  )
  let rows: DisplayRow[]

  if (groupByApp.value) {
    const map = new Map<string, DisplayRow>()
    for (const p of processes.value) {
      const norm = p.name.toLowerCase()
      const diskIo = (p.disk_read_bps ?? 0) + (p.disk_write_bps ?? 0)
      const trend = trendMap.get(norm)
      const existing = map.get(norm)
      if (!existing) {
        map.set(norm, {
          ...p,
          key: `grp:${norm}`,
          isGroup: true,
          count: 1,
          pids: [p.pid],
          mem_pct: total > 0 ? (p.mem_mb / total) * 100 : 0,
          disk_io: diskIo,
          private_mb: p.private_mb ?? null,
          trendDeltaMb: trend?.delta_mb,
          isGrowing: trend?.is_growing,
          isAutoThrottled: throttledSet.has(norm),
        })
      } else {
        existing.cpu += p.cpu
        existing.mem_mb += p.mem_mb
        existing.mem_pct = total > 0 ? (existing.mem_mb / total) * 100 : 0
        if (p.private_mb != null) {
          existing.private_mb = (existing.private_mb ?? 0) + p.private_mb
        }
        existing.disk_read_bps = (existing.disk_read_bps ?? 0) + (p.disk_read_bps ?? 0)
        existing.disk_write_bps = (existing.disk_write_bps ?? 0) + (p.disk_write_bps ?? 0)
        existing.disk_io += diskIo
        existing.count += 1
        existing.pids.push(p.pid)
        if (!existing.exe_path && p.exe_path) existing.exe_path = p.exe_path
      }
    }
    rows = Array.from(map.values())
  } else {
    rows = processes.value.map(p => {
      const norm = p.name.toLowerCase()
      const trend = trendMap.get(norm)
      return {
        ...p,
        key: `pid:${p.pid}`,
        isGroup: false,
        count: 1,
        pids: [p.pid],
        mem_pct: total > 0 ? (p.mem_mb / total) * 100 : 0,
        disk_io: (p.disk_read_bps ?? 0) + (p.disk_write_bps ?? 0),
        trendDeltaMb: trend?.delta_mb,
        isGrowing: trend?.is_growing,
        isAutoThrottled: throttledSet.has(norm),
      }
    })
  }

  const q = props.search.trim().toLowerCase()
  if (q) {
    rows = rows.filter(p => p.name.toLowerCase().includes(q))
  }
  const key = sortKey.value
  const dir = sortDir.value
  const sorted = rows.toSorted((a, b) => {
    const va: string | number = a[key]
    const vb: string | number = b[key]
    if (va < vb) return dir === 'asc' ? -1 : 1
    if (va > vb) return dir === 'asc' ? 1 : -1
    return 0
  })
  return q ? sorted : sorted.slice(0, 20)
})

// 为当前显示的程序异步加载图标
watch(filtered, (list) => {
  for (const p of list) {
    loadIcon(p.exe_path)
  }
}, { immediate: true })

const memPct = computed(() => {
  const s = summary.value
  if (!s || s.mem_total_mb <= 0) return 0
  return (s.mem_used_mb / s.mem_total_mb) * 100
})

const cpuFreqLabel = computed(() => {
  const d = cpuDetail.value
  if (!d || d.logical_cores <= 0) return ''
  const ghz = d.freq_mhz > 0 ? ` · ${(d.freq_mhz / 1000).toFixed(1)}GHz` : ''
  return `${d.logical_cores}核${ghz}`
})

/** 顶部状态主卡：面向普通消费者的直观状态结论 */
const systemStatus = computed(() => {
  const cpu = summary.value?.cpu_total ?? 0
  const mem = memPct.value
  const gpu = gpuPercent.value ?? 0
  const pressure = memoryBreakdown.value?.pressure

  if (pressure === 'critical' || mem >= 90) {
    return {
      title: '内存严重吃紧',
      subtitle: autoTrim.value?.enabled
        ? `自动内存守护已就绪（≥${autoTrim.value.threshold_pct}%），也可立即一键释放`
        : '内存已突破 90%，建议立即一键加速或给后台应用开启能效模式',
      dotClass: 'bg-destructive',
      titleClass: 'text-destructive',
    }
  }
  if (cpu >= 80 || gpu >= 85) {
    return {
      title: '电脑有点忙',
      subtitle: '当前负载偏高，可对后台高耗程序开启能效模式',
      dotClass: 'bg-destructive',
      titleClass: 'text-foreground',
    }
  }
  if (pressure === 'high' || mem >= 75) {
    return {
      title: '内存偏紧',
      subtitle: '点击右侧一键加速，或对下方高内存应用单独释放',
      dotClass: 'bg-warning',
      titleClass: 'text-foreground',
    }
  }
  return {
    title: '运行流畅',
    subtitle: autoTrim.value?.enabled
      ? `自动守护运行中（≥${autoTrim.value.threshold_pct}% 自动释放）`
      : '各项资源状态良好，随时可一键提速',
    dotClass: 'bg-success',
    titleClass: 'text-foreground',
  }
})

function toggleSort(key: typeof sortKey.value) {
  if (sortKey.value === key) {
    sortDir.value = sortDir.value === 'asc' ? 'desc' : 'asc'
  } else {
    sortKey.value = key
    sortDir.value = 'desc'
  }
}

function sortIcon(key: typeof sortKey.value) {
  if (sortKey.value !== key) return ''
  return sortDir.value === 'asc' ? '▲' : '▼'
}

function cpuThreshold(v: number) {
  if (v < 50) return 'low'
  if (v < 80) return 'mid'
  return 'high'
}

function memThreshold(pct: number) {
  if (pct < 65) return 'low'
  if (pct < 85) return 'mid'
  return 'high'
}

function gpuThreshold(v: number) {
  if (v < 55) return 'low'
  if (v < 85) return 'mid'
  return 'high'
}

function diskIoThreshold(bps: number) {
  const mb = bps / (1024 * 1024)
  if (mb < 50) return 'low'
  if (mb < 150) return 'mid'
  return 'high'
}

function thresholdToTone(level: 'low' | 'mid' | 'high'): SparklineTone {
  if (level === 'high') return 'coral'
  if (level === 'mid') return 'amber'
  return 'gold'
}

const cpuTone = computed<SparklineTone>(() =>
  thresholdToTone(cpuThreshold(summary.value?.cpu_total ?? 0)),
)
const memTone = computed<SparklineTone>(() =>
  thresholdToTone(memThreshold(memPct.value)),
)
const gpuTone = computed<SparklineTone>(() => {
  if (gpuPercent.value === null) return 'muted'
  return thresholdToTone(gpuThreshold(gpuPercent.value))
})
const diskIoTone = computed<SparklineTone>(() =>
  thresholdToTone(diskIoThreshold(diskIoBps.value)),
)

function cpuTextColor(v: number) {
  const t = cpuThreshold(v)
  if (t === 'low') return 'text-foreground/95'
  if (t === 'mid') return 'text-warning'
  return 'text-destructive'
}

function memTextColor(pct: number) {
  const t = memThreshold(pct)
  if (t === 'low') return 'text-foreground/95'
  if (t === 'mid') return 'text-warning'
  return 'text-destructive'
}

function gpuTextColor(v: number | null) {
  if (v === null) return 'text-muted-foreground/70'
  const t = gpuThreshold(v)
  if (t === 'low') return 'text-foreground/95'
  if (t === 'mid') return 'text-warning'
  return 'text-destructive'
}

function diskIoTextColor(bps: number) {
  const t = diskIoThreshold(bps)
  if (t === 'low') return 'text-foreground/95'
  if (t === 'mid') return 'text-warning'
  return 'text-destructive'
}

function fmMemGb(mb: number) {
  if (!Number.isFinite(mb)) return '—'
  return (mb / 1024).toFixed(1)
}

function fmMem(mb: number) {
  if (!Number.isFinite(mb)) return '—'
  if (mb >= 1024) return `${(mb / 1024).toFixed(1)}G`
  return `${Math.round(mb)}M`
}

function fmPct(v: number) {
  if (v <= 0) return '—'
  return `${v.toFixed(1)}%`
}

/** 进程行磁盘 I/O 紧凑格式化（零吞吐显示「—」） */
function fmProcIo(bps: number): string {
  if (!Number.isFinite(bps) || bps <= 0) return '—'
  if (bps < 1024) return `${Math.round(bps)}B`
  const kb = bps / 1024
  if (kb < 1024) return `${kb >= 100 ? Math.round(kb) : kb.toFixed(0)}K`
  const mb = kb / 1024
  return `${mb >= 10 ? mb.toFixed(0) : mb.toFixed(1)}M`
}

const downShown = computed(() => (netQuality.value === 'offline' ? Number.NaN : netDownBps.value))
const upShown = computed(() => (netQuality.value === 'offline' ? Number.NaN : netUpBps.value))

function speedParts(bps: number): { value: string; unit: string } {
  if (!Number.isFinite(bps)) return { value: '—', unit: '' }
  if (bps < 1024) return { value: `${Math.round(bps)}`, unit: 'B/s' }
  const kb = bps / 1024
  if (kb < 1024) return { value: kb.toFixed(1), unit: 'KB/s' }
  return { value: (kb / 1024).toFixed(1), unit: 'MB/s' }
}

const downText = computed(() => speedParts(downShown.value))
const upText = computed(() => speedParts(upShown.value))
const diskIoText = computed(() => speedParts(diskIoBps.value))
const diskReadText = computed(() => speedParts(diskReadBps.value))
const diskWriteText = computed(() => speedParts(diskWriteBps.value))

async function handleKill(p: ProcessRow) {
  if (confirmPid.value === p.pid) {
    if (confirmTimer) clearTimeout(confirmTimer)
    confirmTimer = null
    killMsg.value = ''
    killingPids.value = { ...killingPids.value, [p.pid]: true }
    confirmPid.value = null
    const exists = processes.value.some(proc => proc.pid === p.pid)
    if (!exists) {
      killMsg.value = '✓ 程序已关闭'
      scheduleKillClear()
      return
    }
    killMsg.value = await killProcess(p.pid, p.name)
    if (killMsg.value.startsWith('✓') && paused.value) {
      setPaused(false)
    }
    scheduleKillClear()
  } else {
    confirmPid.value = p.pid
    confirmTimer = setTimeout(() => { confirmPid.value = null }, 3000)
  }
}

function scheduleKillClear() {
  if (killTimer) clearTimeout(killTimer)
  killTimer = setTimeout(() => { killMsg.value = '' }, 2500)
}

onUnmounted(() => {
  if (killTimer) clearTimeout(killTimer)
  if (confirmTimer) clearTimeout(confirmTimer)
  if (trimTimer) clearTimeout(trimTimer)
})
</script>

<template>
  <div class="relative flex h-full flex-col gap-2.5 pt-2">
    <!-- ═══ 顶部状态主卡：人话结论 + 醒目「一键加速」主按钮 ═══ -->
    <div
      class="flex shrink-0 items-center justify-between gap-3 rounded-2xl bg-white/[0.045] px-3.5 py-3 shadow-[inset_0_1px_0_rgba(255,255,255,0.06)]"
    >
      <div class="min-w-0 flex-1">
        <div class="flex items-center gap-2">
          <span class="h-2 w-2 shrink-0 rounded-full" :class="systemStatus.dotClass" />
          <span class="text-sm font-semibold tracking-tight" :class="systemStatus.titleClass">
            {{ systemStatus.title }}
          </span>
          <span
            v-if="paused"
            class="rounded-full bg-primary/15 px-2 py-0.5 text-[10px] font-medium text-primary/90"
          >
            已固定
          </span>
        </div>
        <p class="mt-1 truncate text-[11px] text-muted-foreground/80">
          {{ systemStatus.subtitle }}
        </p>
      </div>

      <button
        type="button"
        class="inline-flex shrink-0 items-center gap-1.5 rounded-xl bg-primary px-3.5 py-2 text-xs font-semibold text-primary-foreground shadow-sm transition-all hover:bg-primary/90 active:scale-[0.98] disabled:opacity-50"
        :disabled="trimming"
        :title="trimming ? '正在释放闲置内存…' : '释放闲置内存，让电脑更轻快'"
        @click="handleTrim"
      >
        <Loader2 v-if="trimming" class="h-3.5 w-3.5 animate-spin" />
        <Zap v-else class="h-3.5 w-3.5" />
        <span>{{ trimming ? '加速中…' : '一键加速' }}</span>
      </button>
    </div>

    <!-- ═══ 管家主动提醒横幅（人话结论 + 一键处理 / 忽略 / 别管它） ═══ -->
    <div
      v-if="activeAlert"
      class="flex shrink-0 items-center justify-between gap-2 rounded-2xl border px-3 py-2 text-xs"
      :class="activeAlert.level === 'critical'
        ? 'border-destructive/30 bg-destructive/10'
        : 'border-warning/30 bg-warning/10'"
    >
      <div class="min-w-0 flex-1">
        <p class="truncate font-semibold text-foreground/95">{{ activeAlert.title }}</p>
        <p class="mt-0.5 truncate text-[10px] text-muted-foreground/85">{{ activeAlert.message }}</p>
      </div>
      <div class="flex shrink-0 items-center gap-1">
        <button
          type="button"
          class="rounded-lg bg-primary px-2.5 py-1 text-[10px] font-semibold text-primary-foreground transition-colors hover:bg-primary/90"
          @click="handleExecuteActiveAlert"
        >
          {{ activeAlert.action_label }}
        </button>
        <button
          v-if="activeAlert.target_app"
          type="button"
          class="rounded-lg bg-white/[0.08] px-2 py-1 text-[10px] text-muted-foreground/85 transition-colors hover:bg-white/[0.14] hover:text-foreground"
          title="以后不再针对这个软件弹窗或自动干预"
          @click="handleDismissActiveAlert(activeAlert.target_app)"
        >
          别管它
        </button>
        <button
          type="button"
          class="rounded-lg p-1 text-muted-foreground/75 transition-colors hover:bg-white/[0.1] hover:text-foreground"
          title="暂时忽略"
          @click="handleDismissActiveAlert()"
        >
          <X class="h-3 w-3" />
        </button>
      </div>
    </div>

    <!-- ═══ 2×2 简洁指标卡片：处理器 / 内存 / 显卡 / 磁盘 ═══ -->
    <div class="grid shrink-0 grid-cols-2 gap-2" :class="{ 'opacity-65': paused }">
      <!-- 处理器 -->
      <div
        class="flex flex-col justify-between rounded-2xl bg-white/[0.045] px-3 py-2.5 shadow-[inset_0_1px_0_rgba(255,255,255,0.06)] transition-colors hover:bg-white/[0.075]"
        :title="cpuDetail?.brand ? `${cpuDetail.brand} (${cpuFreqLabel})` : undefined"
      >
        <div class="flex items-baseline justify-between gap-1">
          <span class="truncate text-[11px] font-medium text-muted-foreground/85">
            处理器
            <span v-if="cpuFreqLabel" class="ml-1 text-[10px] font-normal text-muted-foreground/60">
              {{ cpuFreqLabel }}
            </span>
          </span>
          <span class="shrink-0 text-base font-bold tabular-nums leading-none" :class="cpuTextColor(summary?.cpu_total ?? 0)">
            {{ summary ? summary.cpu_total.toFixed(1) : '—' }}<span class="text-[10px] font-semibold">%</span>
          </span>
        </div>
        <div class="mt-2">
          <SparklineChart :data="cpuHistory" :min="0" :max="100" :tone="cpuTone" :height="24" :dimmed="paused" />
        </div>
      </div>

      <!-- 内存 -->
      <div
        class="flex flex-col justify-between rounded-2xl bg-white/[0.045] px-3 py-2.5 shadow-[inset_0_1px_0_rgba(255,255,255,0.06)] transition-colors hover:bg-white/[0.075]"
        :title="memoryBreakdown
          ? `提交 ${fmMemGb(memoryBreakdown.commit_used_mb)}/${fmMemGb(memoryBreakdown.commit_limit_mb)}G · 系统缓存 ${fmMemGb(memoryBreakdown.system_cache_mb)}G · 内核池 ${Math.round(memoryBreakdown.kernel_paged_mb + memoryBreakdown.kernel_nonpaged_mb)}M`
          : undefined"
      >
        <div class="flex items-baseline justify-between gap-1">
          <span class="truncate text-[11px] font-medium text-muted-foreground/85">
            内存
            <span v-if="summary" class="ml-1 text-[10px] font-normal text-muted-foreground/60">
              {{ fmMemGb(summary.mem_used_mb) }}/{{ fmMemGb(summary.mem_total_mb) }}G
            </span>
          </span>
          <span class="shrink-0 text-base font-bold tabular-nums leading-none" :class="memTextColor(memPct)">
            {{ memPct ? memPct.toFixed(1) : '—' }}<span class="text-[10px] font-semibold">%</span>
          </span>
        </div>
        <div class="mt-2">
          <SparklineChart :data="memHistory" :min="0" :max="100" :tone="memTone" :height="24" :dimmed="paused" />
        </div>
      </div>

      <!-- 显卡 -->
      <div
        class="flex flex-col justify-between rounded-2xl bg-white/[0.045] px-3 py-2.5 shadow-[inset_0_1px_0_rgba(255,255,255,0.06)] transition-colors hover:bg-white/[0.075]"
        :title="gpuPercent === null ? '当前环境不支持显卡占用监测或无独立显卡' : `显卡占用 ${gpuPercent.toFixed(1)}%`"
      >
        <div class="flex items-baseline justify-between gap-1">
          <span class="text-[11px] font-medium text-muted-foreground/85">显卡</span>
          <span class="text-base font-bold tabular-nums leading-none" :class="gpuTextColor(gpuPercent)">
            <template v-if="gpuPercent !== null">
              {{ gpuPercent.toFixed(1) }}<span class="text-[10px] font-semibold">%</span>
            </template>
            <template v-else>--</template>
          </span>
        </div>
        <div class="mt-2">
          <SparklineChart :data="gpuHistory" :min="0" :max="100" :tone="gpuTone" :height="24" :dimmed="paused || gpuPercent === null" />
        </div>
      </div>

      <!-- 磁盘 -->
      <div
        class="flex flex-col justify-between rounded-2xl bg-white/[0.045] px-3 py-2.5 shadow-[inset_0_1px_0_rgba(255,255,255,0.06)] transition-colors hover:bg-white/[0.075]"
        :title="`读取 ${diskReadText.value} ${diskReadText.unit} · 写入 ${diskWriteText.value} ${diskWriteText.unit}`"
      >
        <div class="flex items-baseline justify-between gap-1">
          <span class="text-[11px] font-medium text-muted-foreground/85">磁盘</span>
          <span class="text-base font-bold tabular-nums leading-none" :class="diskIoTextColor(diskIoBps)">
            {{ diskIoText.value }}<span class="ml-0.5 text-[10px] font-semibold">{{ diskIoText.unit }}</span>
          </span>
        </div>
        <div class="mt-2">
          <SparklineChart :data="diskIoHistory" :min="0" :tone="diskIoTone" :height="24" :dimmed="paused" />
        </div>
      </div>
    </div>

    <!-- ═══ 内存深度摘要 + 电源计划快切 ═══ -->
    <div
      class="flex shrink-0 items-center justify-between gap-2 rounded-xl bg-white/[0.045] px-2.5 py-1.5 text-[10px] shadow-[inset_0_1px_0_rgba(255,255,255,0.06)]"
      :class="{ 'opacity-60': paused }"
    >
      <div class="flex min-w-0 items-center gap-2 truncate text-muted-foreground/85">
        <span
          v-if="memoryBreakdown && memoryBreakdown.commit_limit_mb > 0"
          class="tabular-nums"
          title="系统总内存压力（含虚拟内存承诺量 / Commit Charge）"
        >
          总内存 <strong class="font-semibold text-foreground/90">{{ fmMemGb(memoryBreakdown.commit_used_mb) }}/{{ fmMemGb(memoryBreakdown.commit_limit_mb) }}G</strong>
        </span>
        <span
          v-if="autoTrim?.enabled"
          class="inline-flex items-center gap-1 rounded-md bg-success/15 px-1.5 py-0.5 text-[10px] font-medium text-success"
          :title="autoTrim.trigger_count > 0
            ? `已自动护航 ${autoTrim.trigger_count} 次，累计释放 ${autoTrim.total_freed_mb.toFixed(0)} MB`
            : `内存持续 ≥${autoTrim.threshold_pct}% 时自动安全释放`"
        >
          <ShieldCheck class="h-2.5 w-2.5" />
          <span v-if="autoTrim.trigger_count > 0">已护航 {{ Math.round(autoTrim.total_freed_mb) }}M</span>
          <span v-else>内存自动护航</span>
        </span>
        <span
          v-if="autoEco?.enabled && autoEco.rule_count > 0"
          class="inline-flex items-center gap-1 rounded-md bg-primary/15 px-1.5 py-0.5 text-[10px] font-medium text-primary"
          :title="autoEco.throttled_pids > 0
            ? `后台省电托管中：${autoEco.throttled_apps.join(', ')}（${autoEco.throttled_pids} 个进程）`
            : `已配置 ${autoEco.rule_count} 个后台省电规则`"
        >
          <Leaf class="h-2.5 w-2.5" />
          <span v-if="autoEco.throttled_pids > 0">后台省电 {{ autoEco.throttled_pids }}</span>
          <span v-else>省电 {{ autoEco.rule_count }}项</span>
        </span>
      </div>

      <div class="flex shrink-0 items-center gap-1.5">
        <span
          v-if="powerStatus?.has_battery && powerStatus.battery_pct != null"
          class="inline-flex items-center gap-0.5 rounded-md px-1.5 py-0.5 text-[10px] font-medium tabular-nums"
          :class="powerStatus.on_ac_power
            ? 'bg-success/15 text-success'
            : (powerStatus.battery_pct <= 20 ? 'bg-destructive/15 text-destructive' : 'bg-white/[0.06] text-muted-foreground/90')"
          :title="powerStatus.on_ac_power
            ? (powerStatus.is_charging ? `交流电源充电中（${powerStatus.battery_pct}%）` : `已接通电源（${powerStatus.battery_pct}%）`)
            : `电池供电中（剩余 ${powerStatus.battery_pct}%）`"
        >
          <Zap v-if="powerStatus.on_ac_power" class="h-2.5 w-2.5" />
          <span>{{ powerStatus.battery_pct }}%</span>
        </span>
        <div
          class="inline-flex shrink-0 items-center rounded-lg bg-white/[0.05] p-0.5"
          title="快速切换 Windows 系统电源计划"
        >
        <button
          v-for="opt in POWER_PLAN_OPTIONS"
          :key="opt.kind"
          type="button"
          class="rounded-md px-1.5 py-0.5 text-[10px] font-medium transition-colors disabled:opacity-50"
          :class="powerPlan?.kind === opt.kind
            ? 'bg-primary text-primary-foreground shadow-sm'
            : 'text-muted-foreground/75 hover:text-foreground'"
          :disabled="switchingPlan"
          @click="handleSwitchPowerPlan(opt.kind)"
        >
          {{ opt.label }}
        </button>
        </div>
      </div>
    </div>

    <!-- ═══ 简洁网速条：下载 / 上传 ═══ -->
    <div
      class="flex shrink-0 items-center justify-between rounded-xl bg-white/[0.045] px-3 py-2 text-xs shadow-[inset_0_1px_0_rgba(255,255,255,0.06)]"
      :class="{ 'opacity-50': paused }"
    >
      <div class="flex items-center gap-2" title="当前下载速度">
        <NetDot :status="netQuality" :latency-ms="netLatencyMs" :size="7" glow />
        <span class="text-[11px] text-muted-foreground/80">下载</span>
        <span class="font-semibold tabular-nums text-foreground/90">
          {{ downText.value }}<span class="ml-0.5 text-[10px] font-normal text-muted-foreground">{{ downText.unit }}</span>
        </span>
      </div>
      <div class="flex items-center gap-2" title="当前上传速度">
        <span class="text-[11px] text-muted-foreground/80">上传</span>
        <span class="font-semibold tabular-nums text-foreground/90">
          {{ upText.value }}<span class="ml-0.5 text-[10px] font-normal text-muted-foreground">{{ upText.unit }}</span>
        </span>
      </div>
    </div>

    <!-- 一键加速提示 -->
    <Toast
      :show="!!trimMsg"
      :message="trimMsg"
      :raw-error="trimMsg.startsWith('✓') ? '' : trimMsg"
      :variant="trimMsg.startsWith('✓') ? 'success' : 'error'"
      @close="trimMsg = ''"
    />

    <!-- 结束程序提示 -->
    <Toast
      :show="!!killMsg"
      :message="killMsg"
      :raw-error="killMsg.startsWith('✓') ? '' : killMsg"
      :variant="killMsg.startsWith('✓') ? 'success' : 'error'"
      @close="killMsg = ''"
    />

    <!-- 加载失败提示 -->
    <Toast
      :show="!!error"
      :message="error"
      :raw-error="error"
      variant="error"
      @close="error = ''"
    />

    <!-- ═══ 占用较高的程序卡片 ═══ -->
    <div
      class="flex min-h-0 flex-1 flex-col rounded-2xl bg-white/[0.045] px-2.5 py-2 shadow-[inset_0_1px_0_rgba(255,255,255,0.06)]"
    >
      <!-- 列表标题 + 聚合切换 + 固定按钮 -->
      <div class="flex shrink-0 items-center justify-between px-1 pb-1.5">
        <div class="flex items-center gap-1.5">
          <span class="text-xs font-semibold text-foreground/90">占用较高的程序</span>
          <span
            v-if="summary?.process_count"
            class="text-[10px] tabular-nums text-muted-foreground/60"
            :title="`后台共运行 ${summary.process_count} 个进程`"
          >
            {{ summary.process_count }}
          </span>
        </div>
        <div class="flex items-center gap-1">
          <button
            type="button"
            class="inline-flex h-6 items-center gap-1 rounded-lg px-2 text-[10px] font-medium transition-colors"
            :class="groupByApp
              ? 'bg-primary/20 text-primary'
              : 'text-muted-foreground/75 hover:bg-white/[0.075] hover:text-foreground'"
            :title="groupByApp ? '当前按应用聚合多进程总占用，点击展开单个进程' : '当前按单进程显示，点击合并同名应用'"
            @click="groupByApp = !groupByApp"
          >
            <Layers v-if="groupByApp" class="h-3 w-3" />
            <List v-else class="h-3 w-3" />
            <span>{{ groupByApp ? '按应用' : '按进程' }}</span>
          </button>
          <button
            type="button"
            class="inline-flex h-6 items-center gap-1 rounded-lg px-2 text-[10px] font-medium transition-colors"
            :class="paused
              ? 'bg-primary/20 text-primary'
              : 'text-muted-foreground/75 hover:bg-white/[0.075] hover:text-foreground'"
            :title="paused ? '已暂停刷新，点击恢复实时更新' : '暂停列表刷新，方便准确操作程序'"
            @click="togglePinned"
          >
            <PinOff v-if="paused" class="h-3 w-3" />
            <Pin v-else class="h-3 w-3" />
            <span>{{ paused ? '恢复' : '固定' }}</span>
          </button>
        </div>
      </div>

      <!-- Loading skeleton -->
      <div v-if="loading" class="flex flex-1 flex-col gap-1 px-1 pt-1">
        <div v-for="i in 8" :key="i" class="flex h-6 items-center gap-3 rounded-lg px-1.5">
          <div class="h-2.5 w-32 rounded-full bg-white/10 animate-pulse" />
          <div class="h-2.5 w-10 rounded-full bg-white/10 animate-pulse" />
          <div class="h-2.5 w-14 rounded-full bg-white/10 animate-pulse" />
          <div class="ml-auto h-2.5 w-10 rounded-full bg-white/10 animate-pulse" />
        </div>
      </div>

      <!-- Error state -->
      <div
        v-else-if="error"
        class="flex flex-1 items-center justify-center text-xs text-muted-foreground"
      >
        程序状态加载失败
      </div>

      <!-- Empty states -->
      <div
        v-else-if="processes.length === 0 && !search"
        class="flex flex-1 items-center justify-center text-xs text-muted-foreground"
      >
        暂无运行中的程序
      </div>
      <div
        v-else-if="!search && filtered.length === 0"
        class="flex flex-1 items-center justify-center text-xs text-muted-foreground"
      >
        所有程序运行平稳
      </div>
      <div
        v-else-if="filtered.length === 0"
        class="flex flex-1 items-center justify-center text-xs text-muted-foreground"
      >
        {{ processes.length === 0 ? '暂无运行中的程序' : '没有找到匹配的程序' }}
      </div>

      <!-- Process list -->
      <div v-else class="flex min-h-0 flex-1 flex-col">
        <!-- 排序表头 -->
        <div class="flex shrink-0 items-center gap-1.5 px-1.5 py-1 text-[10px] font-medium text-muted-foreground/75">
          <button
            type="button"
            class="flex-[6.5] text-left transition-colors hover:text-foreground"
            @click="toggleSort('name')"
          >
            {{ groupByApp ? '应用' : '程序' }} {{ sortIcon('name') }}
          </button>
          <button
            type="button"
            class="flex-[2.4] whitespace-nowrap text-left transition-colors hover:text-foreground"
            @click="toggleSort('cpu')"
          >
            处理器 {{ sortIcon('cpu') }}
          </button>
          <button
            type="button"
            class="flex-[3.2] whitespace-nowrap text-left transition-colors hover:text-foreground"
            @click="toggleSort('mem_mb')"
          >
            内存 {{ sortIcon('mem_mb') }}
          </button>
          <button
            type="button"
            class="flex-[2.1] whitespace-nowrap text-right transition-colors hover:text-foreground"
            @click="toggleSort('disk_io')"
          >
            磁盘 {{ sortIcon('disk_io') }}
          </button>
          <div :class="groupByApp ? 'w-10' : 'w-14'" />
        </div>

        <!-- 列表项 -->
        <div class="scrollbar-none flex-1 overflow-auto py-0.5">
          <div class="space-y-0.5">
            <div
              v-for="p in filtered"
              :key="p.key"
              class="group flex items-center gap-1.5 rounded-xl px-1.5 py-1.5 text-xs transition-colors hover:bg-white/[0.075]"
            >
              <span
                class="flex flex-[6.5] items-center gap-1.5 truncate"
                :title="p.isGroup ? `${p.name}（共 ${p.count} 个进程）` : `${p.name} (PID ${p.pid})`"
              >
                <img
                  v-if="p.exe_path && iconCache[p.exe_path]"
                  :src="iconCache[p.exe_path]"
                  class="h-4 w-4 shrink-0 rounded"
                  alt=""
                />
                <span class="truncate text-foreground/90">{{ p.name }}</span>
                <span
                  v-if="p.isGroup && p.count > 1"
                  class="shrink-0 rounded bg-white/[0.08] px-1 py-0.2 text-[9px] tabular-nums text-muted-foreground/85"
                >
                  ×{{ p.count }}
                </span>
                <span
                  v-if="p.isGrowing && p.trendDeltaMb"
                  class="shrink-0 rounded bg-warning/20 px-1 py-0.2 text-[9px] font-medium tabular-nums text-warning"
                  :title="`近几分钟持续上涨 +${Math.round(p.trendDeltaMb)} MB，建议释放内存或检查后台标签`"
                >
                  +{{ Math.round(p.trendDeltaMb) }}M↑
                </span>
              </span>
              <span :class="['flex-[2.4] whitespace-nowrap text-left tabular-nums', cpuTextColor(p.cpu)]">
                {{ Math.min(p.cpu, 999).toFixed(1) }}%
              </span>
              <span
                :class="['flex-[3.2] whitespace-nowrap text-left tabular-nums', memTextColor(p.mem_pct)]"
                :title="p.private_mb != null && p.private_mb > 0
                  ? `物理工作集 ${fmMem(p.mem_mb)} · 私有提交 ${fmMem(p.private_mb)}`
                  : `物理工作集 ${fmMem(p.mem_mb)}`"
              >
                {{ fmMem(p.mem_mb) }} <span class="text-[10px] text-muted-foreground/70">{{ fmPct(p.mem_pct) }}</span>
              </span>
              <span
                class="flex-[2.1] whitespace-nowrap text-right text-[11px] tabular-nums"
                :class="p.disk_io > 0 ? diskIoTextColor(p.disk_io) : 'text-muted-foreground/55'"
                :title="p.disk_io > 0 ? `读取 ${speedParts(p.disk_read_bps ?? 0).value} ${speedParts(p.disk_read_bps ?? 0).unit} / 写入 ${speedParts(p.disk_write_bps ?? 0).value} ${speedParts(p.disk_write_bps ?? 0).unit}` : '无磁盘读写'"
              >
                {{ fmProcIo(p.disk_io) }}
              </span>

              <!-- 悬浮快捷操作：释放内存 / 能效模式 / 关闭 -->
              <div
                class="flex shrink-0 items-center justify-end gap-0.5"
                :class="groupByApp ? 'w-10' : 'w-14'"
              >
                <button
                  type="button"
                  class="flex h-4.5 w-4.5 cursor-pointer items-center justify-center rounded-full text-muted-foreground/75 opacity-0 transition-all hover:bg-primary/20 hover:text-primary group-hover:opacity-100 focus-visible:opacity-100"
                  :title="p.isGroup ? `释放 ${p.name} 全部进程闲置内存` : `释放 ${p.name} 闲置内存`"
                  @click="handleTrimTarget(p)"
                >
                  <Sparkles class="h-2.5 w-2.5" />
                </button>
                <button
                  type="button"
                  class="flex h-4.5 w-4.5 cursor-pointer items-center justify-center rounded-full transition-all hover:bg-success/20 hover:text-success focus-visible:opacity-100"
                  :class="p.isAutoThrottled
                    ? 'bg-success/15 text-success opacity-100'
                    : 'text-muted-foreground/75 opacity-0 group-hover:opacity-100'"
                  :title="p.isAutoThrottled
                    ? `${p.name} 正处于后台自动节能模式（EcoQoS）`
                    : `为 ${p.name} 开启 Windows 能效模式（降 CPU/发热）`"
                  @click="handleEcoMode(p)"
                >
                  <Leaf class="h-2.5 w-2.5" />
                </button>
                <template v-if="!p.isGroup">
                  <div v-if="!killingPids[p.pid]" class="flex h-4.5 w-4.5 shrink-0 items-center justify-center">
                    <Transition name="btn-swap" mode="out-in">
                      <button
                        v-if="confirmPid !== p.pid"
                        key="kill"
                        type="button"
                        class="flex h-4.5 w-4.5 cursor-pointer items-center justify-center rounded-full text-muted-foreground/75 opacity-0 transition-all hover:bg-destructive/20 hover:text-destructive group-hover:opacity-100 focus-visible:opacity-100"
                        :title="`关闭 ${p.name}`"
                        @click="handleKill(p)"
                      >
                        <X class="h-2.5 w-2.5" />
                      </button>
                      <button
                        v-else
                        key="confirm"
                        type="button"
                        class="flex h-4.5 w-4.5 cursor-pointer items-center justify-center rounded-full bg-destructive text-[10px] font-bold leading-none text-destructive-foreground opacity-100 transition-all hover:bg-destructive/90 focus-visible:opacity-100"
                        title="再次点击确认关闭"
                        @click="handleKill(p)"
                      >
                        ?
                      </button>
                    </Transition>
                  </div>
                  <div v-else class="w-4.5 shrink-0" />
                </template>
              </div>
            </div>
          </div>
        </div>
      </div>
    </div>
  </div>
</template>

<style scoped>
.btn-swap-enter-active,
.btn-swap-leave-active {
  transition: opacity 0.15s ease, transform 0.15s ease;
}
.btn-swap-enter-from,
.btn-swap-leave-to {
  opacity: 0;
  transform: scale(0.85);
}
</style>