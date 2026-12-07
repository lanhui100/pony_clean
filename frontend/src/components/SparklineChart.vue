<script setup lang="ts">
import { computed } from 'vue'

export type SparklineTone =
  | 'normal'
  | 'warning'
  | 'danger'
  | 'muted'
  | 'gold'
  | 'amber'
  | 'coral'

const props = withDefaults(
  defineProps<{
    data: number[]
    min?: number
    max?: number
    tone?: SparklineTone
    width?: number
    height?: number
    strokeWidth?: number
    dimmed?: boolean
  }>(),
  {
    min: 0,
    max: undefined,
    tone: 'normal',
    width: 160,
    height: 30,
    strokeWidth: 1.6,
    dimmed: false,
  },
)

// 每个组件实例唯一渐变 ID，避免多卡片 SVG defs 冲突
const gradId = `spark-grad-${Math.random().toString(36).slice(2, 9)}`

const PALETTE: Record<
  'gold' | 'amber' | 'coral' | 'muted',
  { stroke: string; fillTop: string; fillBottom: string; dot: string }
> = {
  // 香槟金（正常状态）
  gold: {
    stroke: '#E2C799',
    fillTop: 'rgba(226, 199, 153, 0.32)',
    fillBottom: 'rgba(226, 199, 153, 0.0)',
    dot: '#F2DFBA',
  },
  // 琥珀（偏高预警）
  amber: {
    stroke: '#E09132',
    fillTop: 'rgba(224, 145, 50, 0.34)',
    fillBottom: 'rgba(224, 145, 50, 0.0)',
    dot: '#F5B35C',
  },
  // 珊瑚红（高载告警）
  coral: {
    stroke: '#E05A5A',
    fillTop: 'rgba(224, 90, 90, 0.36)',
    fillBottom: 'rgba(224, 90, 90, 0.0)',
    dot: '#F28080',
  },
  // 静默灰（无 GPU / 不可用）
  muted: {
    stroke: 'rgba(160, 152, 142, 0.45)',
    fillTop: 'rgba(160, 152, 142, 0.12)',
    fillBottom: 'rgba(160, 152, 142, 0.0)',
    dot: 'rgba(160, 152, 142, 0.55)',
  },
}

const colors = computed(() => {
  switch (props.tone) {
    case 'amber':
    case 'warning':
      return PALETTE.amber
    case 'coral':
    case 'danger':
      return PALETTE.coral
    case 'muted':
      return PALETTE.muted
    case 'gold':
    case 'normal':
    default:
      return PALETTE.gold
  }
})

interface Point {
  x: number
  y: number
}

const points = computed<Point[]>(() => {
  const valid = props.data.filter(v => Number.isFinite(v))
  if (valid.length === 0) return []

  const w = props.width
  const h = props.height
  const padTop = 3
  const padBottom = 2
  const usableH = Math.max(h - padTop - padBottom, 1)

  const minVal = props.min
  const autoMax = Math.max(...valid, minVal + 1)
  const maxVal = props.max !== undefined && props.max > minVal ? props.max : autoMax
  const span = Math.max(maxVal - minVal, 1e-6)

  const toY = (v: number) => {
    const ratio = Math.min(Math.max((v - minVal) / span, 0), 1)
    return padTop + usableH * (1 - ratio)
  }

  if (valid.length === 1) {
    const y = toY(valid[0])
    return [
      { x: 0, y },
      { x: w, y },
    ]
  }

  const stepX = w / (valid.length - 1)
  return valid.map((v, i) => ({
    x: Number((i * stepX).toFixed(2)),
    y: Number(toY(v).toFixed(2)),
  }))
})

/** 平滑二次贝塞尔中点路径 */
const linePath = computed(() => {
  const pts = points.value
  if (pts.length === 0) return ''
  if (pts.length === 2) {
    return `M ${pts[0].x} ${pts[0].y} L ${pts[1].x} ${pts[1].y}`
  }
  let d = `M ${pts[0].x} ${pts[0].y}`
  for (let i = 1; i < pts.length - 1; i++) {
    const midX = ((pts[i].x + pts[i + 1].x) / 2).toFixed(2)
    const midY = ((pts[i].y + pts[i + 1].y) / 2).toFixed(2)
    d += ` Q ${pts[i].x} ${pts[i].y}, ${midX} ${midY}`
  }
  const last = pts[pts.length - 1]
  d += ` L ${last.x} ${last.y}`
  return d
})

/** 闭合渐变填充区域路径 */
const areaPath = computed(() => {
  const pts = points.value
  if (pts.length === 0 || !linePath.value) return ''
  const first = pts[0]
  const last = pts[pts.length - 1]
  return `${linePath.value} L ${last.x} ${props.height} L ${first.x} ${props.height} Z`
})

const lastPoint = computed<Point | null>(() => {
  const pts = points.value
  return pts.length > 0 ? pts[pts.length - 1] : null
})
</script>

<template>
  <svg
    class="block w-full overflow-visible transition-opacity duration-200"
    :class="{ 'opacity-45': dimmed }"
    :viewBox="`0 0 ${width} ${height}`"
    :style="{ height: `${height}px` }"
    preserveAspectRatio="none"
    aria-hidden="true"
  >
    <defs>
      <linearGradient :id="gradId" x1="0" y1="0" x2="0" y2="1">
        <stop offset="0%" :stop-color="colors.fillTop" />
        <stop offset="100%" :stop-color="colors.fillBottom" />
      </linearGradient>
    </defs>

    <!-- 无数据时的细底线 -->
    <line
      v-if="points.length === 0"
      x1="0"
      :y1="height - 2"
      :x2="width"
      :y2="height - 2"
      stroke="rgba(255, 255, 255, 0.1)"
      stroke-width="1"
      stroke-dasharray="2 3"
    />

    <template v-else>
      <path :d="areaPath" :fill="`url(#${gradId})`" />
      <path
        :d="linePath"
        fill="none"
        :stroke="colors.stroke"
        :stroke-width="strokeWidth"
        stroke-linecap="round"
        stroke-linejoin="round"
        vector-effect="non-scaling-stroke"
      />
      <circle
        v-if="lastPoint && tone !== 'muted'"
        :cx="lastPoint.x"
        :cy="lastPoint.y"
        r="2"
        :fill="colors.dot"
      />
    </template>
  </svg>
</template>
