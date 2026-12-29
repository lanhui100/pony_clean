<script setup lang="ts">
import { computed } from 'vue'
import { AlertTriangle, Check, Flame, Info, LayoutGrid, X, Zap } from 'lucide-vue-next'
import NetDot from '@/components/NetDot.vue'
import type { NetQuality } from '@/composables/useMonitor'
import {
  isSideEdge,
  type DockEdge,
  type DynamicIslandMode,
  type LiveAlertPayload,
} from '@/lib/windowMorphConfig'

const props = withDefaults(
  defineProps<{
    mode: DynamicIslandMode
    dockEdge?: DockEdge
    cpuPercent: number
    memPercent: number
    isHovered?: boolean
    controlCenterOpen?: boolean
    netStatus?: NetQuality | null
    netLatencyMs?: number | null
    netDownBps?: number | null
    netUpBps?: number | null
    liveAlert?: LiveAlertPayload | null
    isTrimming?: boolean
    trimFeedback?: string | null
  }>(),
  {
    dockEdge: 'top',
  },
)

const emit = defineEmits<{
  (e: 'trim-memory'): void
  (e: 'toggle-panel'): void
  (e: 'locate-alert'): void
  (e: 'dismiss-alert'): void
}>()

const isSide = computed(() => isSideEdge(props.dockEdge))

const shellRadiusClass = computed(() => {
  if (isSide.value && (props.mode === 'hover-actions' || props.mode === 'live-alert')) {
    return 'rounded-[22px]'
  }
  return 'rounded-full'
})

const peakLoad = computed(() => Math.max(props.cpuPercent, props.memPercent))

const statusDotClass = computed(() => {
  if (peakLoad.value >= 80) return 'bg-red-500 shadow-[0_0_8px_rgba(239,68,68,0.8)]'
  if (peakLoad.value >= 50) return 'bg-amber-500 shadow-[0_0_8px_rgba(245,158,11,0.75)]'
  return 'bg-emerald-500 shadow-[0_0_8px_rgba(16,185,129,0.7)]'
})

const cpuFill = computed(() => ({ width: `${Math.min(props.cpuPercent, 100)}%` }))
const memFill = computed(() => ({ width: `${Math.min(props.memPercent, 100)}%` }))

const cpuFillVertical = computed(() => ({ height: `${Math.min(props.cpuPercent, 100)}%` }))
const memFillVertical = computed(() => ({ height: `${Math.min(props.memPercent, 100)}%` }))

const cpuTint = computed(() => {
  if (props.cpuPercent >= 80) return 'bg-red-500/60'
  if (props.cpuPercent >= 50) return 'bg-amber-500/55'
  return 'bg-emerald-500/50'
})

const memTint = computed(() => {
  if (props.memPercent >= 80) return 'bg-red-500/60'
  if (props.memPercent >= 50) return 'bg-amber-500/55'
  return 'bg-emerald-500/50'
})

const alertLevel = computed(() => props.liveAlert?.level ?? 'warning')

const alertAccentClass = computed(() => {
  if (alertLevel.value === 'critical') return 'text-rose-400 bg-rose-500/18'
  if (alertLevel.value === 'info') return 'text-amber-300 bg-amber-400/15'
  return 'text-amber-400 bg-amber-500/18'
})

const alertIcon = computed(() => {
  if (alertLevel.value === 'critical') return Flame
  if (alertLevel.value === 'info') return Info
  return AlertTriangle
})
</script>

<template>
  <div
    class="capsule-shell relative flex h-full w-full items-center overflow-hidden select-none"
    :class="[
      shellRadiusClass,
      `mode-${mode}`,
      `edge-${dockEdge}`,
      {
        'is-hovered': isHovered,
        'is-alert-critical': mode === 'live-alert' && alertLevel === 'critical',
        'is-alert-warning': mode === 'live-alert' && alertLevel !== 'critical',
      },
    ]"
  >
    <!-- ══════════ 侧边模式（左边 / 右边） ══════════ -->
    <template v-if="isSide">
      <!-- 1. side idle（竖向静默微胶囊 30×76） -->
      <div
        v-if="mode === 'idle'"
        class="flex h-full w-full flex-col items-center justify-center gap-1 py-2 text-[10px] font-semibold leading-none tracking-tight text-white/90"
      >
        <span class="h-1.5 w-1.5 shrink-0 rounded-full animate-pulse" :class="statusDotClass" />
        <span class="tabular-nums">{{ cpuPercent }}</span>
        <span class="h-[1px] w-2.5 rounded-full bg-white/20" />
        <span class="tabular-nums text-white/80">{{ memPercent }}</span>
      </div>

      <!-- 2. side compact（竖向常驻态 44×104） -->
      <div v-else-if="mode === 'compact'" class="flex h-full w-full flex-col items-center">
        <!-- 上半 CPU -->
        <div class="relative flex w-full flex-1 flex-col items-center justify-center overflow-hidden rounded-t-full">
          <div
            class="progress-fill-v absolute left-0 top-0 w-full rounded-t-full"
            :class="cpuTint"
            :style="cpuFillVertical"
          />
          <span class="relative z-10 text-[12px] font-bold leading-none text-white tabular-nums drop-shadow-sm">
            {{ cpuPercent }}
          </span>
          <span class="relative z-10 mt-0.5 text-[8px] font-medium leading-none text-white/60">
            CPU
          </span>
        </div>

        <!-- 3px 水平网速呼吸发丝分隔线 -->
        <NetDot
          variant="hairline"
          orientation="horizontal"
          :status="netStatus ?? null"
          :latency-ms="netLatencyMs"
          :down-bps="netDownBps ?? null"
          :up-bps="netUpBps ?? null"
        />

        <!-- 下半 MEM -->
        <div class="relative flex w-full flex-1 flex-col items-center justify-center overflow-hidden rounded-b-full">
          <div
            class="progress-fill-v absolute bottom-0 left-0 w-full rounded-b-full"
            :class="memTint"
            :style="memFillVertical"
          />
          <span class="relative z-10 text-[12px] font-bold leading-none text-white tabular-nums drop-shadow-sm">
            {{ memPercent }}
          </span>
          <span class="relative z-10 mt-0.5 text-[8px] font-medium leading-none text-white/60">
            MEM
          </span>
        </div>
      </div>

      <!-- 3. side hover-actions（侧边展开快捷态 188×104，与 compact 等高零抖动） -->
      <div
        v-else-if="mode === 'hover-actions'"
        class="flex h-full w-full flex-col justify-between px-3 py-2.5"
      >
        <!-- 上行：实时 CPU / 网速线 / MEM -->
        <div class="flex items-center justify-center gap-2">
          <span class="h-1.5 w-1.5 shrink-0 rounded-full" :class="statusDotClass" />
          <span class="text-[12px] font-bold text-white tabular-nums">
            {{ cpuPercent }}<span class="ml-0.5 text-[9px] font-medium text-white/55">CPU</span>
          </span>
          <NetDot
            variant="hairline"
            class="h-3.5"
            :status="netStatus ?? null"
            :latency-ms="netLatencyMs"
            :down-bps="netDownBps ?? null"
            :up-bps="netUpBps ?? null"
          />
          <span class="text-[12px] font-bold text-white tabular-nums">
            {{ memPercent }}<span class="ml-0.5 text-[9px] font-medium text-white/55">MEM</span>
          </span>
        </div>

        <!-- 下行：一键加速 + 展开控制中心 -->
        <div class="flex items-center gap-1.5" data-no-drag>
          <button
            type="button"
            data-no-drag
            class="action-pill flex h-8 flex-1 items-center justify-center gap-1 rounded-full px-2.5 text-[11px] font-medium transition-all duration-150"
            :class="
              trimFeedback
                ? 'bg-emerald-500/20 text-emerald-300'
                : 'bg-amber-400/16 text-amber-200 hover:bg-amber-400/26 hover:text-amber-100'
            "
            :disabled="isTrimming"
            title="一键加速（整理内存）"
            aria-label="一键加速（整理内存）"
            @click.stop="emit('trim-memory')"
          >
            <Check v-if="trimFeedback" :size="12" class="shrink-0" />
            <Zap v-else :size="12" class="shrink-0" :class="{ 'animate-pulse': isTrimming }" />
            <span class="truncate">{{ trimFeedback || (isTrimming ? '加速中' : '加速') }}</span>
          </button>

          <button
            type="button"
            data-no-drag
            class="action-pill flex h-8 w-8 shrink-0 items-center justify-center rounded-full transition-all duration-150"
            :class="
              controlCenterOpen
                ? 'bg-white/18 text-white'
                : 'bg-white/[0.08] text-white/80 hover:bg-white/16 hover:text-white'
            "
            :title="controlCenterOpen ? '收起控制中心' : '展开控制中心'"
            :aria-label="controlCenterOpen ? '收起控制中心' : '展开控制中心'"
            @click.stop="emit('toggle-panel')"
          >
            <LayoutGrid :size="13" />
          </button>
        </div>
      </div>

      <!-- 4. side live-alert（侧边事件浮出态 312×64） -->
      <div v-else class="flex h-full w-full items-center gap-2 px-3">
        <div
          class="flex h-7 w-7 shrink-0 items-center justify-center rounded-full"
          :class="alertAccentClass"
        >
          <component :is="alertIcon" :size="14" />
        </div>

        <div class="min-w-0 flex-1 leading-tight">
          <div class="truncate text-[11.5px] font-semibold text-white">
            {{ liveAlert?.title ?? '系统状态提醒' }}
          </div>
          <div v-if="liveAlert?.detail" class="truncate text-[10px] text-white/60">
            {{ liveAlert.detail }}
          </div>
        </div>

        <div class="flex shrink-0 items-center gap-1" data-no-drag>
          <button
            type="button"
            data-no-drag
            class="action-pill h-7 rounded-full bg-amber-400/20 px-2.5 text-[11px] font-semibold text-amber-100 transition-colors hover:bg-amber-400/30"
            @click.stop="emit('locate-alert')"
          >
            {{ liveAlert?.actionLabel || '定位' }}
          </button>
          <button
            type="button"
            data-no-drag
            class="action-pill flex h-7 w-7 items-center justify-center rounded-full bg-white/[0.07] text-white/65 transition-colors hover:bg-white/15 hover:text-white"
            title="忽略"
            aria-label="忽略提醒"
            @click.stop="emit('dismiss-alert')"
          >
            <X :size="13" />
          </button>
        </div>
      </div>
    </template>

    <!-- ══════════ 顶边模式（原有横向 4 态） ══════════ -->
    <template v-else>
      <!-- 1. idle（静默微胶囊 112×24） -->
      <div
        v-if="mode === 'idle'"
        class="flex h-full w-full items-center justify-center gap-2 px-2.5 text-[11px] font-semibold tracking-tight text-white/90"
      >
        <span class="h-1.5 w-1.5 shrink-0 rounded-full animate-pulse" :class="statusDotClass" />
        <span class="tabular-nums">{{ cpuPercent }}%</span>
        <span class="text-white/25">·</span>
        <span class="tabular-nums text-white/80">{{ memPercent }}%</span>
      </div>

      <!-- 2. compact（常驻态 184×34） -->
      <div v-else-if="mode === 'compact'" class="flex h-full w-full items-center">
        <!-- CPU 半区 -->
        <div class="relative flex h-full flex-1 items-center justify-center overflow-hidden rounded-l-full">
          <div class="progress-fill absolute left-0 top-0 h-full rounded-l-full" :class="cpuTint" :style="cpuFill" />
          <span class="relative z-10 text-[12px] font-bold leading-none text-white tabular-nums drop-shadow-sm">
            {{ cpuPercent }}<span class="ml-0.5 text-[9px] font-medium text-white/60">CPU</span>
          </span>
        </div>

        <!-- 3px 网速呼吸发丝分隔线 -->
        <NetDot
          variant="hairline"
          :status="netStatus ?? null"
          :latency-ms="netLatencyMs"
          :down-bps="netDownBps ?? null"
          :up-bps="netUpBps ?? null"
        />

        <!-- MEM 半区 -->
        <div class="relative flex h-full flex-1 items-center justify-center overflow-hidden rounded-r-full">
          <div class="progress-fill absolute right-0 top-0 h-full rounded-r-full" :class="memTint" :style="memFill" />
          <span class="relative z-10 text-[12px] font-bold leading-none text-white tabular-nums drop-shadow-sm">
            {{ memPercent }}<span class="ml-0.5 text-[9px] font-medium text-white/60">MEM</span>
          </span>
        </div>
      </div>

      <!-- 3. hover-actions（悬停快捷态 284×42） -->
      <div v-else-if="mode === 'hover-actions'" class="flex h-full w-full items-center gap-2 px-2.5">
        <!-- 左侧：实时 CPU / 网速线 / MEM -->
        <div class="flex min-w-0 flex-1 items-center gap-1.5">
          <span class="h-1.5 w-1.5 shrink-0 rounded-full" :class="statusDotClass" />
          <span class="text-[12px] font-bold text-white tabular-nums">
            {{ cpuPercent }}<span class="ml-0.5 text-[9px] font-medium text-white/55">CPU</span>
          </span>
          <NetDot
            variant="hairline"
            :status="netStatus ?? null"
            :latency-ms="netLatencyMs"
            :down-bps="netDownBps ?? null"
            :up-bps="netUpBps ?? null"
          />
          <span class="text-[12px] font-bold text-white tabular-nums">
            {{ memPercent }}<span class="ml-0.5 text-[9px] font-medium text-white/55">MEM</span>
          </span>
        </div>

        <!-- 右侧：微操作按钮（一键加速 + 展开控制中心） -->
        <div class="flex shrink-0 items-center gap-1.5" data-no-drag>
          <button
            type="button"
            data-no-drag
            class="action-pill flex h-7 items-center gap-1 rounded-full px-2.5 text-[11px] font-medium transition-all duration-150"
            :class="
              trimFeedback
                ? 'bg-emerald-500/20 text-emerald-300'
                : 'bg-amber-400/16 text-amber-200 hover:bg-amber-400/26 hover:text-amber-100'
            "
            :disabled="isTrimming"
            title="一键加速（整理内存）"
            aria-label="一键加速（整理内存）"
            @click.stop="emit('trim-memory')"
          >
            <Check v-if="trimFeedback" :size="12" class="shrink-0" />
            <Zap v-else :size="12" class="shrink-0" :class="{ 'animate-pulse': isTrimming }" />
            <span class="whitespace-nowrap">{{ trimFeedback || (isTrimming ? '加速中' : '加速') }}</span>
          </button>

          <button
            type="button"
            data-no-drag
            class="action-pill flex h-7 w-7 items-center justify-center rounded-full transition-all duration-150"
            :class="
              controlCenterOpen
                ? 'bg-white/18 text-white'
                : 'bg-white/[0.08] text-white/80 hover:bg-white/16 hover:text-white'
            "
            :title="controlCenterOpen ? '收起控制中心' : '展开控制中心'"
            :aria-label="controlCenterOpen ? '收起控制中心' : '展开控制中心'"
            @click.stop="emit('toggle-panel')"
          >
            <LayoutGrid :size="13" />
          </button>
        </div>
      </div>

      <!-- 4. live-alert（事件浮出态 348×46） -->
      <div v-else class="flex h-full w-full items-center gap-2 px-2.5">
        <div
          class="flex h-7 w-7 shrink-0 items-center justify-center rounded-full"
          :class="alertAccentClass"
        >
          <component :is="alertIcon" :size="14" />
        </div>

        <div class="min-w-0 flex-1 leading-tight">
          <div class="truncate text-[11.5px] font-semibold text-white">
            {{ liveAlert?.title ?? '系统状态提醒' }}
          </div>
          <div v-if="liveAlert?.detail" class="truncate text-[10px] text-white/60">
            {{ liveAlert.detail }}
          </div>
        </div>

        <div class="flex shrink-0 items-center gap-1" data-no-drag>
          <button
            type="button"
            data-no-drag
            class="action-pill h-7 rounded-full bg-amber-400/20 px-2.5 text-[11px] font-semibold text-amber-100 transition-colors hover:bg-amber-400/30"
            @click.stop="emit('locate-alert')"
          >
            {{ liveAlert?.actionLabel || '定位' }}
          </button>
          <button
            type="button"
            data-no-drag
            class="action-pill flex h-7 w-7 items-center justify-center rounded-full bg-white/[0.07] text-white/65 transition-colors hover:bg-white/15 hover:text-white"
            title="忽略"
            aria-label="忽略提醒"
            @click.stop="emit('dismiss-alert')"
          >
            <X :size="13" />
          </button>
        </div>
      </div>
    </template>
  </div>
</template>

<style scoped>
.capsule-shell {
  background:
    linear-gradient(180deg, rgba(28, 26, 24, 0.90), rgba(16, 16, 18, 0.94)),
    radial-gradient(circle at 20% 0%, rgba(214, 178, 122, 0.12), transparent 55%);
  box-shadow:
    inset 0 1px 0 rgba(255, 255, 255, 0.10),
    inset 0 0 0 0.5px rgba(255, 255, 255, 0.05),
    0 10px 28px rgba(0, 0, 0, 0.42);
  transition:
    border-radius 220ms ease,
    box-shadow 220ms ease,
    background 220ms ease;
}

.capsule-shell.is-hovered {
  box-shadow:
    inset 0 1px 0 rgba(255, 255, 255, 0.14),
    inset 0 0 0 0.5px rgba(214, 178, 122, 0.14),
    0 10px 28px rgba(0, 0, 0, 0.45);
}

.capsule-shell.is-alert-warning {
  background:
    linear-gradient(180deg, rgba(40, 30, 20, 0.94), rgba(18, 16, 14, 0.96)),
    radial-gradient(circle at 12% 50%, rgba(245, 158, 11, 0.22), transparent 50%);
  box-shadow:
    inset 0 1px 0 rgba(245, 158, 11, 0.20),
    inset 0 0 0 0.5px rgba(245, 158, 11, 0.12),
    0 10px 28px rgba(0, 0, 0, 0.46);
}

.capsule-shell.is-alert-critical {
  background:
    linear-gradient(180deg, rgba(42, 22, 24, 0.94), rgba(18, 14, 15, 0.96)),
    radial-gradient(circle at 12% 50%, rgba(244, 63, 94, 0.24), transparent 50%);
  box-shadow:
    inset 0 1px 0 rgba(244, 63, 94, 0.24),
    inset 0 0 0 0.5px rgba(244, 63, 94, 0.14),
    0 10px 28px rgba(0, 0, 0, 0.48);
}

.progress-fill {
  opacity: 0.55;
  transition: width 300ms ease;
}

.progress-fill-v {
  opacity: 0.55;
  transition: height 300ms ease;
}

.action-pill {
  cursor: pointer;
}
</style>
