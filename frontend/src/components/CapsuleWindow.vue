<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref, watch } from 'vue'
import { motion } from 'motion-v'
import { listen, type UnlistenFn } from '@tauri-apps/api/event'
import CapsuleBar from '@/components/CapsuleBar.vue'
import { useMonitor } from '@/composables/useMonitor'
import { useWindowMorph } from '@/composables/useWindowMorph'
import { hitRectForMode, isSideEdge } from '@/lib/windowMorphConfig'

const isScanning = ref(false)
const isTrimming = ref(false)
const trimFeedback = ref<string | null>(null)
let trimFeedbackTimer: ReturnType<typeof setTimeout> | null = null
let unlistenScanState: UnlistenFn | null = null
let unlistenResetPos: UnlistenFn | null = null

const {
  cpuPercent,
  memPercent,
  netQuality,
  netLatencyMs,
  netDownBps,
  netUpBps,
  setPollInterval,
  trimMemory,
} = useMonitor()

const {
  islandMode,
  dockEdge,
  liveAlert,
  capsuleHovered,
  controlCenterOpen,
  onCapsuleEnter,
  onCapsuleLeave,
  onCapsuleDragStart,
  onCapsuleClick,
  notifyActivity,
  resetToDefault,
  toggleControlCenter,
  dismissLiveAlert,
  locateLiveAlert,
} = useWindowMorph(isScanning)

const currentRect = computed(() => hitRectForMode(islandMode.value, dockEdge.value))

const pillRadiusClass = computed(() => {
  if (
    isSideEdge(dockEdge.value) &&
    (islandMode.value === 'hover-actions' || islandMode.value === 'live-alert')
  ) {
    return 'rounded-[22px]'
  }
  return 'rounded-full'
})

const prefersReducedMotion =
  typeof window !== 'undefined' &&
  window.matchMedia('(prefers-reduced-motion: reduce)').matches

const islandAnimate = computed(() => ({
  x: currentRect.value.x,
  y: currentRect.value.y,
  width: currentRect.value.w,
  height: currentRect.value.h,
}))

const islandTransition = computed(() => {
  if (prefersReducedMotion) return { duration: 0.001 }
  return {
    type: 'spring' as const,
    stiffness: 340,
    damping: 28,
    mass: 0.72,
  }
})

watch(controlCenterOpen, (open) => {
  setPollInterval(open ? 2000 : 3000)
})

watch(isScanning, () => {
  notifyActivity()
})

async function handleTrimMemory() {
  if (isTrimming.value) return
  isTrimming.value = true
  trimFeedback.value = null
  try {
    const res = await trimMemory()
    const freed = Math.max(0, Math.round(res.freed_mb))
    trimFeedback.value = freed > 0 ? `已释放 ${freed} MB` : '已加速'
  } catch {
    trimFeedback.value = '失败'
  } finally {
    isTrimming.value = false
    if (trimFeedbackTimer) clearTimeout(trimFeedbackTimer)
    trimFeedbackTimer = setTimeout(() => {
      trimFeedback.value = null
    }, 2400)
  }
}

onMounted(async () => {
  unlistenScanState = await listen<{ scanning: boolean }>('scan-state-changed', (e) => {
    isScanning.value = e.payload?.scanning ?? false
  }).catch(() => null)

  unlistenResetPos = await listen('reset-capsule-position', () => {
    void resetToDefault()
  }).catch(() => null)
})

onUnmounted(() => {
  if (trimFeedbackTimer) clearTimeout(trimFeedbackTimer)
  unlistenScanState?.()
  unlistenResetPos?.()
})
</script>

<template>
  <div class="capsule-canvas h-screen w-screen overflow-hidden select-none">
    <motion.div
      class="dynamic-island-pill"
      :class="[
        pillRadiusClass,
        {
          'alert-glow-critical': islandMode === 'live-alert' && liveAlert?.level === 'critical',
          'alert-glow-warning': islandMode === 'live-alert' && liveAlert?.level !== 'critical',
        },
      ]"
      :initial="islandAnimate"
      :animate="islandAnimate"
      :transition="islandTransition"
      @mouseenter="onCapsuleEnter"
      @mouseleave="onCapsuleLeave"
      @mousedown="onCapsuleDragStart"
      @click="onCapsuleClick"
    >
      <CapsuleBar
        :mode="islandMode"
        :dock-edge="dockEdge"
        :cpu-percent="cpuPercent"
        :mem-percent="memPercent"
        :is-hovered="capsuleHovered"
        :control-center-open="controlCenterOpen"
        :net-status="netQuality"
        :net-latency-ms="netLatencyMs"
        :net-down-bps="netDownBps"
        :net-up-bps="netUpBps"
        :live-alert="liveAlert"
        :is-trimming="isTrimming"
        :trim-feedback="trimFeedback"
        @trim-memory="handleTrimMemory"
        @toggle-panel="toggleControlCenter"
        @locate-alert="locateLiveAlert"
        @dismiss-alert="dismissLiveAlert"
      />
    </motion.div>
  </div>
</template>

<style scoped>
.capsule-canvas {
  position: relative;
  background: transparent;
}

.dynamic-island-pill {
  position: absolute;
  left: 0;
  top: 0;
  cursor: grab;
  will-change: transform, width, height;
  transition: border-radius 220ms ease;
}

.dynamic-island-pill:active {
  cursor: grabbing;
}

.dynamic-island-pill.alert-glow-warning {
  box-shadow: 0 0 18px rgba(245, 158, 11, 0.22);
}

.dynamic-island-pill.alert-glow-critical {
  box-shadow: 0 0 18px rgba(244, 63, 94, 0.26);
}
</style>
