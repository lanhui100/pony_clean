<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref, watch } from 'vue'
import { motion } from 'motion-v'
import { listen, type UnlistenFn } from '@tauri-apps/api/event'
import CapsuleBar from '@/components/CapsuleBar.vue'
import { useMonitor } from '@/composables/useMonitor'
import { useWindowMorph } from '@/composables/useWindowMorph'
import { hitRectForMode } from '@/lib/windowMorphConfig'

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

const currentRect = computed(() => hitRectForMode(islandMode.value))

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
    trimFeedback.value = freed > 0 ? `-${freed}MB` : '已整理'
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
      :class="{
        'alert-glow-critical': islandMode === 'live-alert' && liveAlert?.level === 'critical',
        'alert-glow-warning': islandMode === 'live-alert' && liveAlert?.level !== 'critical',
      }"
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
  border-radius: 9999px;
  cursor: grab;
  will-change: transform, width, height;
  /* 纯透明画布内的 CSS 柔和投影（零 SetWindowRgn 裁切，全 DPI 抗锯齿） */
  box-shadow:
    0 8px 22px rgba(0, 0, 0, 0.46),
    0 2px 6px rgba(0, 0, 0, 0.30),
    0 0 14px rgba(214, 178, 122, 0.08);
}

.dynamic-island-pill:active {
  cursor: grabbing;
}

.dynamic-island-pill.alert-glow-warning {
  box-shadow:
    0 8px 24px rgba(0, 0, 0, 0.50),
    0 0 18px rgba(245, 158, 11, 0.24);
}

.dynamic-island-pill.alert-glow-critical {
  box-shadow:
    0 8px 24px rgba(0, 0, 0, 0.52),
    0 0 18px rgba(244, 63, 94, 0.28);
}
</style>
