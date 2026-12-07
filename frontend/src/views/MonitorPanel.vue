<script setup lang="ts">
import { ref, computed, watch, onUnmounted } from 'vue'
import { X, Zap, Loader2, Pin, PinOff } from 'lucide-vue-next'
import { Toast } from '../components/ui/toast'
import NetDot from '../components/NetDot.vue'
import SparklineChart, { type SparklineTone } from '../components/SparklineChart.vue'
import { useMonitor, type ProcessInfo } from '../composables/useMonitor'

const {
  processes,
  summary,
  loading,
  error,
  paused,
  killProcess,
  trimMemory,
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
} = useMonitor()

const props = defineProps<{
  search: string
}>()

const sortKey = ref<'name' | 'cpu' | 'mem_mb' | 'mem_pct' | 'disk_io'>('cpu')
const sortDir = ref<'asc' | 'desc'>('desc')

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

// 固定列表：暂停轮询，便于稳定关闭目标程序
function togglePinned() {
  setPaused(!paused.value)
}

async function handleTrim() {
  if (trimming.value) return
  trimming.value = true
  trimMsg.value = ''
  try {
    const r = await trimMemory()
    trimMsg.value = `✓ 已释放 ${r.freed_mb.toFixed(1)} MB 内存`
  } catch (e) {
    trimMsg.value = `✗ ${e}`
  }
  trimming.value = false
  if (trimTimer) clearTimeout(trimTimer)
  trimTimer = setTimeout(() => { trimMsg.value = '' }, 4000)
}

interface ProcessRow extends ProcessInfo {
  mem_pct: number
  disk_io: number
}

const filtered = computed(() => {
  const total = summary.value?.mem_total_mb ?? 0
  let list: ProcessRow[] = processes.value.map(p => ({
    ...p,
    mem_pct: total > 0 ? (p.mem_mb / total) * 100 : 0,
    disk_io: (p.disk_read_bps ?? 0) + (p.disk_write_bps ?? 0),
  }))
  const q = props.search.trim().toLowerCase()
  if (q) {
    list = list.filter(p => p.name.toLowerCase().includes(q))
  }
  const key = sortKey.value
  const dir = sortDir.value
  const sorted = list.toSorted((a, b) => {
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

/** 顶部状态主卡：面向普通消费者的直观状态结论 */
const systemStatus = computed(() => {
  const cpu = summary.value?.cpu_total ?? 0
  const mem = memPct.value
  const gpu = gpuPercent.value ?? 0

  if (cpu >= 80 || gpu >= 85) {
    return {
      title: '电脑有点忙',
      subtitle: '当前负载偏高，可留意下方高占用程序',
      dotClass: 'bg-destructive',
      titleClass: 'text-foreground',
    }
  }
  if (mem >= 75) {
    return {
      title: '内存偏紧',
      subtitle: '点击右侧一键加速，释放闲置内存',
      dotClass: 'bg-warning',
      titleClass: 'text-foreground',
    }
  }
  return {
    title: '运行流畅',
    subtitle: '各项资源状态良好，随时可一键提速',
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

    <!-- ═══ 2×2 简洁指标卡片：处理器 / 内存 / 显卡 / 磁盘 ═══ -->
    <div class="grid shrink-0 grid-cols-2 gap-2" :class="{ 'opacity-65': paused }">
      <!-- 处理器 -->
      <div
        class="flex flex-col justify-between rounded-2xl bg-white/[0.045] px-3 py-2.5 shadow-[inset_0_1px_0_rgba(255,255,255,0.06)] transition-colors hover:bg-white/[0.075]"
      >
        <div class="flex items-baseline justify-between gap-1">
          <span class="text-[11px] font-medium text-muted-foreground/85">处理器</span>
          <span class="text-base font-bold tabular-nums leading-none" :class="cpuTextColor(summary?.cpu_total ?? 0)">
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
      <!-- 列表标题 + 固定按钮 -->
      <div class="flex shrink-0 items-center justify-between px-1 pb-1.5">
        <div class="flex items-center gap-1.5">
          <span class="text-xs font-semibold text-foreground/90">占用较高的程序</span>
          <span
            v-if="summary?.process_count"
            class="text-[10px] tabular-nums text-muted-foreground/60"
            :title="`后台共运行 ${summary.process_count} 个程序`"
          >
            {{ summary.process_count }}
          </span>
        </div>
        <button
          type="button"
          class="inline-flex h-6 items-center gap-1 rounded-lg px-2 text-[10px] font-medium transition-colors"
          :class="paused
            ? 'bg-primary/20 text-primary'
            : 'text-muted-foreground/75 hover:bg-white/[0.075] hover:text-foreground'"
          :title="paused ? '已暂停刷新，点击恢复实时更新' : '暂停列表刷新，方便准确关闭程序'"
          @click="togglePinned"
        >
          <PinOff v-if="paused" class="h-3 w-3" />
          <Pin v-else class="h-3 w-3" />
          <span>{{ paused ? '恢复刷新' : '固定列表' }}</span>
        </button>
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
            class="flex-[7] text-left transition-colors hover:text-foreground"
            @click="toggleSort('name')"
          >
            程序 {{ sortIcon('name') }}
          </button>
          <button
            type="button"
            class="flex-[2.6] whitespace-nowrap text-left transition-colors hover:text-foreground"
            @click="toggleSort('cpu')"
          >
            处理器 {{ sortIcon('cpu') }}
          </button>
          <button
            type="button"
            class="flex-[3.4] whitespace-nowrap text-left transition-colors hover:text-foreground"
            @click="toggleSort('mem_mb')"
          >
            内存 {{ sortIcon('mem_mb') }}
          </button>
          <button
            type="button"
            class="flex-[2.5] whitespace-nowrap text-right transition-colors hover:text-foreground"
            @click="toggleSort('disk_io')"
          >
            磁盘 {{ sortIcon('disk_io') }}
          </button>
          <div class="w-5" />
        </div>

        <!-- 列表项 -->
        <div class="scrollbar-none flex-1 overflow-auto py-0.5">
          <div class="space-y-0.5">
            <div
              v-for="p in filtered"
              :key="p.pid"
              class="group flex items-center gap-1.5 rounded-xl px-1.5 py-1.5 text-xs transition-colors hover:bg-white/[0.075]"
            >
              <span
                class="flex flex-[7] items-center gap-1.5 truncate"
                :title="`${p.name} (PID ${p.pid})`"
              >
                <img
                  v-if="p.exe_path && iconCache[p.exe_path]"
                  :src="iconCache[p.exe_path]"
                  class="h-4 w-4 shrink-0 rounded"
                  alt=""
                />
                <span class="truncate text-foreground/90">{{ p.name }}</span>
              </span>
              <span :class="['flex-[2.6] whitespace-nowrap text-left tabular-nums', cpuTextColor(p.cpu)]">
                {{ Math.min(p.cpu, 999).toFixed(1) }}%
              </span>
              <span :class="['flex-[3.4] whitespace-nowrap text-left tabular-nums', memTextColor(p.mem_pct)]">
                {{ fmMem(p.mem_mb) }} <span class="text-[10px] text-muted-foreground/70">{{ fmPct(p.mem_pct) }}</span>
              </span>
              <span
                class="flex-[2.5] whitespace-nowrap text-right text-[11px] tabular-nums"
                :class="p.disk_io > 0 ? diskIoTextColor(p.disk_io) : 'text-muted-foreground/55'"
                :title="p.disk_io > 0 ? `读取 ${speedParts(p.disk_read_bps ?? 0).value} ${speedParts(p.disk_read_bps ?? 0).unit} / 写入 ${speedParts(p.disk_write_bps ?? 0).value} ${speedParts(p.disk_write_bps ?? 0).unit}` : '无磁盘读写'"
              >
                {{ fmProcIo(p.disk_io) }}
              </span>
              <div v-if="!killingPids[p.pid]" class="flex w-5 shrink-0 items-center justify-center">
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
              <div v-else class="w-5 shrink-0" />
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