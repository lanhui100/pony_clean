<script setup lang="ts">
import { computed, nextTick, onMounted, onUnmounted, ref, watch } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { getCurrentWindow } from '@tauri-apps/api/window'
import { emitTo, listen, type UnlistenFn } from '@tauri-apps/api/event'
import { motion } from 'motion-v'
import TitleBar from '@/components/TitleBar.vue'
import AiDrawer from '@/components/AiDrawer.vue'
import MonitorPanel from '@/views/MonitorPanel.vue'
import SpacePanel from '@/views/SpacePanel.vue'
import OptimizePanel from '@/views/OptimizePanel.vue'
import SettingsPanel from '@/views/SettingsPanel.vue'
import { initUpdater, disposeUpdater } from '@/composables/useUpdater'
import { useDebloat } from '@/composables/useDebloat'
import { useAi } from '@/composables/useAi'
import type { DockEdge } from '@/lib/windowMorphConfig'

const activeTab = ref('ai')
const searchQuery = ref('')
const visible = ref(false)
const pinned = ref(false)
const dockEdge = ref<DockEdge>('top')
const islandWindow = getCurrentWindow()

const { driftCount } = useDebloat()
const { loadConfig: loadAiConfig } = useAi()

let unlistenEnter: UnlistenFn | null = null
let unlistenLeave: UnlistenFn | null = null
let unlistenFocusChanged: UnlistenFn | null = null
let unlistenDockEdge: UnlistenFn | null = null
let enteredAtMs = 0

const islandInitial = computed(() => {
  if (dockEdge.value === 'left') return { x: -18, y: 0, opacity: 0, scale: 0.97 }
  if (dockEdge.value === 'right') return { x: 18, y: 0, opacity: 0, scale: 0.97 }
  return { x: 0, y: -18, opacity: 0, scale: 0.97 }
})

const islandAnimate = computed(() => {
  if (visible.value) return { x: 0, y: 0, opacity: 1, scale: 1 }
  if (dockEdge.value === 'left') return { x: -12, y: 0, opacity: 0, scale: 0.97 }
  if (dockEdge.value === 'right') return { x: 12, y: 0, opacity: 0, scale: 0.97 }
  return { x: 0, y: -12, opacity: 0, scale: 0.97 }
})

const shellOriginClass = computed(() => {
  if (dockEdge.value === 'left') return 'origin-left'
  if (dockEdge.value === 'right') return 'origin-right'
  return 'origin-top'
})

const prefersReducedMotion =
  typeof window !== 'undefined' &&
  window.matchMedia('(prefers-reduced-motion: reduce)').matches

const islandTransition = computed(() => {
  if (prefersReducedMotion) return { duration: 0.001 }
  if (visible.value) {
    return { type: 'spring' as const, stiffness: 320, damping: 26, mass: 0.78 }
  }
  return { duration: 0.16, ease: 'easeIn' as const }
})

watch(pinned, (val) => {
  emitTo('capsule', 'island-pin-changed', { pinned: val }).catch(() => {})
})

// 面板展开/隐藏联动后台监控降频（2s <-> 5s）与闲置 60s 自身工作集裁剪
watch(
  visible,
  (val) => {
    invoke('set_monitor_active', { active: val }).catch(() => {})
  },
  { immediate: true },
)

function onIslandAnimComplete() {
  if (!visible.value) {
    emitTo('capsule', 'island-leave-done').catch(() => {})
  }
}

function onScanStart() {
  emitTo('capsule', 'scan-state-changed', { scanning: true }).catch(() => {})
}

function onScanEnd() {
  emitTo('capsule', 'scan-state-changed', { scanning: false }).catch(() => {})
}

function handleOpenSettingsFromAi() {
  activeTab.value = 'settings'
}

function handleBlurCollapse() {
  if (!visible.value || pinned.value || islandDragGrabbing.value) return
  if (Date.now() - enteredAtMs < 160) return
  emitTo('capsule', 'island-blur').catch(() => {})
}

function onKeyDown(e: KeyboardEvent) {
  if (e.key !== 'Escape' || !visible.value) return
  const active = document.activeElement as HTMLElement | null
  if (active && (active.tagName === 'INPUT' || active.tagName === 'TEXTAREA')) {
    active.blur()
  }
  emitTo('capsule', 'island-collapse-request').catch(() => {})
}

/** 交互元素（按钮/输入/勾选/滚动等）上不触发拖动 */
const DRAG_IGNORE =
  'button, a, input, select, textarea, [role="button"], [role="checkbox"], [data-drag-ignore]'

const islandDragGrabbing = ref(false)

function onIslandDragStart(e: MouseEvent) {
  if (e.button !== 0) return
  const t = e.target as HTMLElement | null
  if (!t || t.closest(DRAG_IGNORE)) return
  islandDragGrabbing.value = true
  emitTo('capsule', 'island-drag-start', { screenX: e.screenX, screenY: e.screenY }).catch(
    () => {},
  )
  const onMove = (ev: MouseEvent) => {
    emitTo('capsule', 'island-drag-move', { screenX: ev.screenX, screenY: ev.screenY }).catch(
      () => {},
    )
  }
  const onUp = () => {
    islandDragGrabbing.value = false
    document.removeEventListener('mousemove', onMove)
    document.removeEventListener('mouseup', onUp)
    emitTo('capsule', 'island-drag-end').catch(() => {})
  }
  document.addEventListener('mousemove', onMove)
  document.addEventListener('mouseup', onUp)
}

onMounted(async () => {
  await islandWindow.setDecorations(false).catch(() => {})

  unlistenEnter = await listen<{ targetTab?: string; pinned?: boolean; dockEdge?: DockEdge }>(
    'island-enter',
    (e) => {
      if (e.payload?.targetTab) {
        activeTab.value = e.payload.targetTab === 'optimize' ? 'startup' : e.payload.targetTab
      }
      if (typeof e.payload?.pinned === 'boolean') {
        pinned.value = e.payload.pinned
      }
      if (
        e.payload?.dockEdge === 'top' ||
        e.payload?.dockEdge === 'left' ||
        e.payload?.dockEdge === 'right'
      ) {
        dockEdge.value = e.payload.dockEdge
      }
      enteredAtMs = Date.now()
      visible.value = true
    },
  )

  unlistenLeave = await listen('island-leave', () => {
    visible.value = false
  })

  unlistenDockEdge = await listen<{ edge?: DockEdge }>('capsule-dock-edge-changed', (e) => {
    if (e.payload?.edge === 'top' || e.payload?.edge === 'left' || e.payload?.edge === 'right') {
      dockEdge.value = e.payload.edge
    }
  })

  unlistenFocusChanged = await islandWindow
    .onFocusChanged(({ payload: focused }) => {
      if (!focused) handleBlurCollapse()
    })
    .catch(() => null)

  window.addEventListener('blur', handleBlurCollapse)
  window.addEventListener('keydown', onKeyDown)

  await nextTick()
  await new Promise<void>((resolve) => setTimeout(resolve, 0))

  initUpdater()
  void loadAiConfig()
})

onUnmounted(() => {
  unlistenEnter?.()
  unlistenLeave?.()
  unlistenDockEdge?.()
  unlistenFocusChanged?.()
  window.removeEventListener('blur', handleBlurCollapse)
  window.removeEventListener('keydown', onKeyDown)
  disposeUpdater()
})
</script>

<template>
  <div
    class="island-root h-screen w-screen overflow-hidden select-none"
    :class="islandDragGrabbing ? 'cursor-grabbing' : 'cursor-grab'"
    @mousedown="onIslandDragStart"
  >
    <motion.div
      class="island-shell"
      :class="shellOriginClass"
      :initial="islandInitial"
      :animate="islandAnimate"
      :transition="islandTransition"
      :on-animation-complete="onIslandAnimComplete"
    >
      <!-- 香槟金环境光折射层 -->
      <div class="glow glow-1" />
      <div class="glow glow-2" />

      <!-- 内容主卡（460×560 Win11 Fluent 2 全铺深色毛玻璃，由原生 DWMWCP_ROUND 抗锯齿裁剪） -->
      <div class="island-card">
        <div class="relative flex h-full w-full">
          <TitleBar
            v-model:active-tab="activeTab"
            v-model:search-query="searchQuery"
            v-model:pinned="pinned"
            :drift-count="driftCount"
          />
          <div class="flex min-w-0 flex-1 flex-col overflow-hidden">
            <main class="flex-1 overflow-hidden px-4 pb-4 pt-3">
              <AiDrawer v-if="activeTab === 'ai'" @open-settings="handleOpenSettingsFromAi" />
              <MonitorPanel v-else-if="activeTab === 'monitor'" :search="searchQuery" />
              <SpacePanel
                v-else-if="activeTab === 'cleaner'"
                @scan-start="onScanStart"
                @scan-end="onScanEnd"
              />
              <OptimizePanel v-else-if="activeTab === 'startup'" />
              <SettingsPanel v-else />
            </main>
          </div>
        </div>
      </div>
    </motion.div>
  </div>
</template>

<style scoped>
.island-root {
  background: transparent;
  position: relative;
}

.island-shell {
  position: absolute;
  inset: 0;
  z-index: 10;
  pointer-events: auto;
  isolation: isolate;
  will-change: transform, opacity;
  border-radius: 0;
  overflow: hidden;
  background:
    linear-gradient(
      145deg,
      rgba(255, 255, 255, 0.04),
      rgba(255, 255, 255, 0.01) 46%,
      rgba(255, 255, 255, 0.025)
    ),
    radial-gradient(circle at 16% 10%, rgba(214, 178, 122, 0.11), transparent 38%),
    radial-gradient(circle at 86% 16%, rgba(214, 178, 122, 0.06), transparent 30%);
}

.glow {
  position: absolute;
  border-radius: 9999px;
  pointer-events: none;
  z-index: 0;
  filter: blur(48px);
}

.glow-1 {
  width: 156px;
  height: 156px;
  left: 24px;
  top: 10px;
  background: rgba(214, 178, 122, 0.13);
}

.glow-2 {
  width: 176px;
  height: 176px;
  right: 14px;
  bottom: 20px;
  background: rgba(196, 152, 102, 0.08);
}

.island-card {
  position: absolute;
  inset: 0;
  z-index: 1;
  border-radius: 0;
  overflow: hidden;
  background: rgba(16, 16, 20, 0.46);
  box-shadow: inset 0 1px 0 rgba(255, 255, 255, 0.08);
}
</style>
