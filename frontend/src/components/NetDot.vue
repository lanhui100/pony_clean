<script setup lang="ts">
import { computed } from 'vue'
import type { NetQuality } from '@/composables/useMonitor'

/**
 * 网络状态指示器（SPEC-032）
 *
 * 颜色沿用项目现有三族（与 CapsuleBar/EdgeBar 的 tint 一致）：
 * good → green · poor → amber · offline → red-500 · null（检测中）→ white 系。
 * dot 形态用 600 系实色；hairline 线宽仅 3px，改用 500 系提亮保证存在感。
 *
 * - `variant="dot"`（缺省）：点状。
 * - `variant="hairline"`：3px 发丝分隔线，支持 `orientation="vertical"`（默认，横向胶囊）
 *   与 `orientation="horizontal"`（竖向侧边胶囊）。
 */
const props = withDefaults(
  defineProps<{
    status: NetQuality | null
    latencyMs?: number | null
    /** 下行速率 B/s（null = 未知；在线时 tooltip 显示，hairline 计入长度映射） */
    downBps?: number | null
    /** 上行速率 B/s（同上） */
    upBps?: number | null
    /** 形态：dot 圆点（缺省）/ hairline 发丝分隔线 */
    variant?: 'dot' | 'hairline'
    /** hairline 方向：vertical 竖线（默认）/ horizontal 横线（用于侧边竖向胶囊） */
    orientation?: 'vertical' | 'horizontal'
    /** 外发光（仅在无 overflow:hidden 裁剪的容器内启用；仅 dot 形态生效） */
    glow?: boolean
    /** 直径 px，缺省 6，负值按 0 处理（仅 dot 形态生效） */
    size?: number
    /** 是否显示 hover title 提示 */
    titled?: boolean
  }>(),
  {
    latencyMs: null,
    downBps: null,
    upBps: null,
    variant: 'dot',
    orientation: 'vertical',
    glow: false,
    size: 6,
    titled: true,
  },
)

const isHairline = computed(() => props.variant === 'hairline')
const isHorizontal = computed(() => props.orientation === 'horizontal')

const colorClass = computed(() => {
  switch (props.status) {
    case 'good':
      return 'bg-green-600'
    case 'poor':
      return 'bg-amber-600'
    case 'offline':
      return 'bg-red-500'
    default:
      return 'bg-white/25'
  }
})

/** hairline 形态：3px 线宽需实色才有存在感（检测中 white/20 保证分隔永不消失） */
const colorHairlineClass = computed(() => {
  switch (props.status) {
    case 'good':
      return 'bg-green-500/80'
    case 'poor':
      return 'bg-amber-500/85'
    case 'offline':
      return 'bg-red-500/85'
    default:
      return 'bg-white/20'
  }
})

const dotStyle = computed(() => {
  const size = Math.max(0, props.size)
  return { width: `${size}px`, height: `${size}px` }
})

const title = computed(() => {
  if (!props.titled) return undefined
  const scope = '公网连通性'
  switch (props.status) {
    case 'good':
      return `网络良好 · ${props.latencyMs ?? '—'}ms${rateSuffix.value} · ${scope}`
    case 'poor':
      return `网络较差 · ${props.latencyMs ?? '—'}ms${rateSuffix.value} · ${scope}`
    case 'offline':
      return `网络已断开 · ${scope}`
    default:
      return '网络检测中…'
  }
})

const LEVEL_REF_BPS = 1024 * 1024 // 1MB/s 封顶基准
const level = computed(() => {
  const d = props.downBps
  const u = props.upBps
  if (d == null && u == null) return 0.75
  const total = Math.max(0, (d ?? 0) + (u ?? 0))
  return Math.min(1, Math.log10(1 + total) / Math.log10(1 + LEVEL_REF_BPS))
})

/** 长度 40%→80%（竖线为高度，横线为宽度）；明暗静默变暗、忙时提亮 */
const hairlineStyle = computed(() => {
  const pct = `${Math.round(40 + level.value * 40)}%`
  const opacity = props.status == null ? 1 : Number((0.55 + 0.45 * level.value).toFixed(2))
  return isHorizontal.value ? { width: pct, opacity } : { height: pct, opacity }
})

function fmtBps(bps: number | null): string {
  if (bps == null || !Number.isFinite(bps)) return '—'
  if (bps < 1024) return `${Math.round(bps)}B/s`
  const kb = bps / 1024
  if (kb < 1024) return `${kb.toFixed(1)}KB/s`
  return `${(kb / 1024).toFixed(1)}MB/s`
}

const rateSuffix = computed(() => {
  if (props.status !== 'good' && props.status !== 'poor') return ''
  if (props.downBps == null && props.upBps == null) return ''
  return ` · ↓${fmtBps(props.downBps)} ↑${fmtBps(props.upBps)}`
})

const pulsing = computed(() => props.status === 'poor' || props.status === 'offline')
</script>

<template>
  <span
    v-if="isHairline"
    class="net-dot net-dot-hairline inline-block shrink-0 self-center rounded-full"
    :class="[
      isHorizontal ? 'h-[3px]' : 'w-[3px]',
      colorHairlineClass,
      { 'net-dot-pulse': pulsing },
    ]"
    :style="hairlineStyle"
    :title="title"
  />
  <span
    v-else
    class="net-dot inline-block shrink-0 rounded-full"
    :class="[colorClass, { 'net-dot-glow': glow, 'net-dot-pulse': pulsing }]"
    :style="dotStyle"
    :title="title"
  />
</template>

<style scoped>
.net-dot {
  box-shadow: inset 0 0 0.5px rgba(255, 255, 255, 0.35);
}

.net-dot-hairline {
  box-shadow: none;
  transition:
    width 0.7s ease,
    height 0.7s ease,
    opacity 0.7s ease;
}

.net-dot-glow {
  box-shadow:
    0 0 6px rgba(255, 255, 255, 0.22),
    inset 0 0 0.5px rgba(255, 255, 255, 0.35);
}

.net-dot-pulse {
  animation: net-dot-pulse 2s ease-in-out infinite;
}

@keyframes net-dot-pulse {
  0%,
  100% {
    opacity: 1;
  }
  50% {
    opacity: 0.45;
  }
}

@media (prefers-reduced-motion: reduce) {
  .net-dot-pulse {
    animation: none;
  }
  .net-dot-hairline {
    transition: none;
  }
}
</style>
