<script setup lang="ts">
import { ref, computed, watch, onUnmounted } from 'vue'
import { X, Droplets, Loader2, Pin, PinOff } from 'lucide-vue-next'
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

// 固定进程列表：暂停轮询，保留当前快照，便于稳定操作（如终止进程）
function togglePinned() {
  setPaused(!paused.value)
}

async function handleTrim() {
  if (trimming.value) return
  trimming.value = true
  trimMsg.value = ''
  try {
    const r = await trimMemory()
    trimMsg.value = `✓ 释放 ${r.freed_mb.toFixed(1)} MB · 整理 ${r.success} 个进程`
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
  // 无搜索时展示当前排序口径 Top 20（支持按磁盘 I/O 或内存排行直接浮现高载进程）
  return q ? sorted : sorted.slice(0, 20)
})

// 为当前显示的进程异步加载图标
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

/** 速率展示值：offline 时传 NaN → 显示「—」（质量探的是公网，速率是全部接口合计，口径不同不混显） */
const downShown = computed(() => (netQuality.value === 'offline' ? Number.NaN : netDownBps.value))
const upShown = computed(() => (netQuality.value === 'offline' ? Number.NaN : netUpBps.value))

/**
 * 速率格式化：B/s → KB/s → MB/s。
 * 非有限值（offline/未就绪/旧后端缺字段）显示「—」；在线零流量显示「0 B/s」（与断联区分）。
 */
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
      killMsg.value = '✓ 进程已结束'
      scheduleKillClear()
      return
    }
    killMsg.value = await killProcess(p.pid, p.name)
    if (killMsg.value.startsWith('✓') && paused.value) {
      // 终止成功后恢复列表刷新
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
  <div class="relative flex h-full flex-col gap-2 pt-2">
    <!-- 顶部操作条：PIDs 计数 + 固定列表 / 内存整理按钮 -->
    <div class="flex items-center justify-between px-0.5">
      <div class="flex items-baseline gap-1.5">
        <span class="text-[10px] font-medium uppercase tracking-wider text-muted-foreground/70">PIDs</span>
        <span class="text-sm font-semibold tabular-nums text-foreground/90">
          {{ summary?.process_count ?? 0 }}
        </span>
        <span
          v-if="paused"
          class="rounded bg-primary/15 px-1.5 py-0.5 text-[10px] font-medium text-primary/90"
        >
          已固定
        </span>
      </div>
      <div class="flex items-center gap-1">
        <button
          class="flex h-7 w-7 items-center justify-center rounded-md transition-colors disabled:opacity-50"
          :class="paused ? 'bg-primary/20 text-primary' : 'text-primary/70 hover:bg-primary/15 hover:text-primary'"
          :title="paused ? '已固定列表，点击恢复刷新' : '固定列表（暂停刷新，便于操作）'"
          @click="togglePinned"
        >
          <PinOff v-if="paused" class="h-3.5 w-3.5" />
          <Pin v-else class="h-3.5 w-3.5" />
        </button>
        <button
          class="flex h-7 w-7 items-center justify-center rounded-md text-primary/70 transition-colors hover:bg-primary/15 hover:text-primary disabled:opacity-50"
          :disabled="trimming"
          :title="trimming ? '整理中...' : '内存整理'"
          @click="handleTrim"
        >
          <Loader2 v-if="trimming" class="h-3.5 w-3.5 animate-spin" />
          <Droplets v-else class="h-3.5 w-3.5" />
        </button>
      </div>
    </div>

    <!-- 2×2 紧凑指标卡片：CPU / MEM / GPU / Disk I/O（带实时迷你波形图） -->
    <div class="grid grid-cols-2 gap-1.5" :class="{ 'opacity-65': paused }">
      <!-- CPU Card -->
      <div class="flex flex-col justify-between rounded-lg border border-white/[0.07] bg-white/[0.03] px-2.5 py-2">
        <div class="flex items-baseline justify-between gap-1">
          <span class="text-[10px] font-medium uppercase tracking-wider text-muted-foreground/75">CPU</span>
          <span class="text-base font-bold tabular-nums leading-none" :class="cpuTextColor(summary?.cpu_total ?? 0)">
            {{ summary ? summary.cpu_total.toFixed(1) : '—' }}<span class="text-[10px] font-semibold">%</span>
          </span>
        </div>
        <div class="mt-1.5">
          <SparklineChart :data="cpuHistory" :min="0" :max="100" :tone="cpuTone" :height="24" :dimmed="paused" />
        </div>
      </div>

      <!-- MEM Card -->
      <div class="flex flex-col justify-between rounded-lg border border-white/[0.07] bg-white/[0.03] px-2.5 py-2">
        <div class="flex items-baseline justify-between gap-1">
          <span class="text-[10px] font-medium uppercase tracking-wider text-muted-foreground/75">
            MEM
            <span v-if="summary" class="ml-0.5 font-normal normal-case tracking-normal text-muted-foreground/60">
              {{ fmMemGb(summary.mem_used_mb) }}/{{ fmMemGb(summary.mem_total_mb) }}G
            </span>
          </span>
          <span class="text-base font-bold tabular-nums leading-none" :class="memTextColor(memPct)">
            {{ memPct ? memPct.toFixed(1) : '—' }}<span class="text-[10px] font-semibold">%</span>
          </span>
        </div>
        <div class="mt-1.5">
          <SparklineChart :data="memHistory" :min="0" :max="100" :tone="memTone" :height="24" :dimmed="paused" />
        </div>
      </div>

      <!-- GPU Card -->
      <div
        class="flex flex-col justify-between rounded-lg border border-white/[0.07] bg-white/[0.03] px-2.5 py-2"
        :title="gpuPercent === null ? '当前环境不支持 GPU 计数器或无独立显卡' : `GPU 3D 引擎占用 ${gpuPercent.toFixed(1)}%`"
      >
        <div class="flex items-baseline justify-between gap-1">
          <span class="text-[10px] font-medium uppercase tracking-wider text-muted-foreground/75">GPU</span>
          <span class="text-base font-bold tabular-nums leading-none" :class="gpuTextColor(gpuPercent)">
            <template v-if="gpuPercent !== null">
              {{ gpuPercent.toFixed(1) }}<span class="text-[10px] font-semibold">%</span>
            </template>
            <template v-else>--</template>
          </span>
        </div>
        <div class="mt-1.5">
          <SparklineChart :data="gpuHistory" :min="0" :max="100" :tone="gpuTone" :height="24" :dimmed="paused || gpuPercent === null" />
        </div>
      </div>

      <!-- Disk I/O Card -->
      <div
        class="flex flex-col justify-between rounded-lg border border-white/[0.07] bg-white/[0.03] px-2.5 py-2"
        :title="`读 ${diskReadText.value} ${diskReadText.unit} · 写 ${diskWriteText.value} ${diskWriteText.unit}`"
      >
        <div class="flex items-baseline justify-between gap-1">
          <span class="text-[10px] font-medium uppercase tracking-wider text-muted-foreground/75">DISK I/O</span>
          <span class="text-base font-bold tabular-nums leading-none" :class="diskIoTextColor(diskIoBps)">
            {{ diskIoText.value }}<span class="ml-0.5 text-[10px] font-semibold">{{ diskIoText.unit }}</span>
          </span>
        </div>
        <div class="mt-1.5">
          <SparklineChart :data="diskIoHistory" :min="0" :tone="diskIoTone" :height="24" :dimmed="paused" />
        </div>
      </div>
    </div>

    <!-- 底部紧凑网速行（SPEC-032 + SPEC-039） -->
    <div
      class="flex items-center justify-between rounded-lg border border-white/[0.06] bg-white/[0.02] px-2.5 py-1.5 text-xs"
      :class="{ 'opacity-50': paused }"
    >
      <div class="flex items-center gap-1.5" title="网络下行速率（全部网卡合计）">
        <NetDot :status="netQuality" :latency-ms="netLatencyMs" :size="7" glow />
        <span class="text-[10px] font-medium uppercase tracking-wider text-muted-foreground/70">↓ DOWN</span>
        <span class="font-semibold tabular-nums text-foreground/90">
          {{ downText.value }}<span class="ml-0.5 text-[10px] text-muted-foreground">{{ downText.unit }}</span>
        </span>
      </div>
      <div class="flex items-center gap-1.5" title="网络上行速率（全部网卡合计）">
        <span class="text-[10px] font-medium uppercase tracking-wider text-muted-foreground/70">↑ UP</span>
        <span class="font-semibold tabular-nums text-foreground/90">
          {{ upText.value }}<span class="ml-0.5 text-[10px] text-muted-foreground">{{ upText.unit }}</span>
        </span>
      </div>
    </div>

    <!-- Trim feedback toast -->
    <Toast
      :show="!!trimMsg"
      :message="trimMsg"
      :raw-error="trimMsg.startsWith('✓') ? '' : trimMsg"
      :variant="trimMsg.startsWith('✓') ? 'success' : 'error'"
      @close="trimMsg = ''"
    />

    <!-- Kill feedback toast — bottom floating -->
    <Toast
      :show="!!killMsg"
      :message="killMsg"
      :raw-error="killMsg.startsWith('✓') ? '' : killMsg"
      :variant="killMsg.startsWith('✓') ? 'success' : 'error'"
      @close="killMsg = ''"
    />

    <!-- 进程加载失败 toast -->
    <Toast
      :show="!!error"
      :message="error"
      :raw-error="error"
      variant="error"
      @close="error = ''"
    />

    <!-- Loading skeleton -->
    <div v-if="loading" class="flex flex-1 flex-col gap-0.5">
      <div v-for="i in 8" :key="i" class="flex h-6 items-center gap-3 rounded px-2">
        <div class="h-2.5 w-32 rounded-sm bg-white/15 animate-pulse" />
        <div class="h-2.5 w-10 rounded-sm bg-white/15 animate-pulse" />
        <div class="h-2.5 w-16 rounded-sm bg-white/15 animate-pulse" />
        <div class="ml-auto h-2.5 w-10 rounded-sm bg-white/15 animate-pulse" />
      </div>
    </div>

    <!-- Error state（详情在 toast 展示） -->
    <div
      v-else-if="error"
      class="flex flex-1 items-center justify-center text-xs text-muted-foreground"
    >
      进程数据加载失败
    </div>

    <!-- Empty states -->
    <div
      v-else-if="processes.length === 0 && !search"
      class="flex flex-1 items-center justify-center text-xs text-muted-foreground"
    >
      暂无进程数据
    </div>
    <div
      v-else-if="!search && filtered.length === 0"
      class="flex flex-1 items-center justify-center text-xs text-muted-foreground"
    >
      所有进程运行正常
    </div>
    <div
      v-else-if="filtered.length === 0"
      class="flex flex-1 items-center justify-center text-xs text-muted-foreground"
    >
      {{ processes.length === 0 ? '暂无进程数据' : '没有匹配的进程' }}
    </div>

    <!-- Process list -->
    <div v-else class="flex flex-1 flex-col -mx-1 px-1 min-h-0">
      <!-- Header -->
      <div class="flex shrink-0 items-center gap-1.5 rounded px-2 py-1 text-[11px] font-medium text-muted-foreground">
        <button class="flex-[7] text-left hover:text-foreground transition-colors" @click="toggleSort('name')">
          TOP {{ filtered.length }} {{ sortIcon('name') }}
        </button>
        <button class="flex-[2.6] text-left whitespace-nowrap hover:text-foreground transition-colors" @click="toggleSort('cpu')">
          CPU {{ sortIcon('cpu') }}
        </button>
        <button class="flex-[3.4] text-left whitespace-nowrap hover:text-foreground transition-colors" @click="toggleSort('mem_mb')">
          内存 {{ sortIcon('mem_mb') }}
        </button>
        <button class="flex-[2.5] text-right whitespace-nowrap hover:text-foreground transition-colors" @click="toggleSort('disk_io')">
          磁盘 {{ sortIcon('disk_io') }}
        </button>
        <div class="w-5" />
      </div>

      <!-- Rows -->
      <div class="scrollbar-none flex-1 overflow-auto py-[1px] mt-0.5">
        <div class="space-y-[1px]">
          <div
            v-for="p in filtered"
            :key="p.pid"
            class="group flex items-center gap-1.5 rounded px-2 py-1 text-xs transition-colors hover:bg-muted/20"
          >
            <span class="flex-[7] flex items-center gap-1.5 truncate">
              <img
                v-if="p.exe_path && iconCache[p.exe_path]"
                :src="iconCache[p.exe_path]"
                class="h-4 w-4 shrink-0 rounded"
                alt=""
              />
              <span class="truncate text-foreground/90" :title="p.name">{{ p.name }}</span>
            </span>
            <span :class="['flex-[2.6] text-left tabular-nums whitespace-nowrap', cpuTextColor(p.cpu)]">
              {{ Math.min(p.cpu, 999).toFixed(1) }}%
            </span>
            <span :class="['flex-[3.4] text-left tabular-nums whitespace-nowrap', memTextColor(p.mem_pct)]">
              {{ fmMem(p.mem_mb) }} <span class="text-[10px] text-muted-foreground">{{ fmPct(p.mem_pct) }}</span>
            </span>
            <span
              class="flex-[2.5] text-right tabular-nums whitespace-nowrap text-[11px]"
              :class="p.disk_io > 0 ? diskIoTextColor(p.disk_io) : 'text-muted-foreground/60'"
              :title="p.disk_io > 0 ? `读 ${speedParts(p.disk_read_bps ?? 0).value} ${speedParts(p.disk_read_bps ?? 0).unit} / 写 ${speedParts(p.disk_write_bps ?? 0).value} ${speedParts(p.disk_write_bps ?? 0).unit}` : '无磁盘读写'"
            >
              {{ fmProcIo(p.disk_io) }}
            </span>
            <div v-if="!killingPids[p.pid]" class="flex w-5 shrink-0 items-center justify-center">
              <Transition name="btn-swap" mode="out-in">
                <button
                  v-if="confirmPid !== p.pid"
                  key="kill"
                  class="flex h-4 w-4 cursor-pointer items-center justify-center rounded-full text-muted-foreground/70 opacity-50 transition-all hover:opacity-100 group-hover:opacity-100 hover:bg-destructive/20 hover:text-destructive focus-visible:opacity-100"
                  :title="`终止 ${p.name}`"
                  @click="handleKill(p)"
                >
                  <X class="h-2.5 w-2.5" />
                </button>
                <button
                  v-else
                  key="confirm"
                  class="flex h-4 w-4 cursor-pointer items-center justify-center rounded-full bg-destructive text-[11px] font-bold leading-none text-destructive-foreground opacity-100 transition-all hover:bg-destructive/90 focus-visible:opacity-100"
                  title="再次点击确认终止"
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