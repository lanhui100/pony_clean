<script setup lang="ts">
import { computed, nextTick, onMounted, onUnmounted, ref, watch } from 'vue'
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

const activeTab = ref('monitor')
const searchQuery = ref('')
const visible = ref(false)
const pinned = ref(false)
const islandWindow = getCurrentWindow()

const { driftCount } = useDebloat()
const { aiEnabled, drawerOpen, loadConfig: loadAiConfig, toggleDrawer, closeDrawer } = useAi()

let unlistenEnter: UnlistenFn | null = null
let unlistenLeave: UnlistenFn | null = null
let unlistenFocusChanged: UnlistenFn | null = null
let enteredAtMs = 0

const islandInitial = computed(() => ({ y: -18, opacity: 0, scale: 0.97 }))

const islandAnimate = computed(() =>
  visible.value
    ? { y: 0, opacity: 1, scale: 1 }
    : { y: -12, opacity: 0, scale: 0.97 },
)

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
  closeDrawer()
  activeTab.value = 'settings'
}

function handleBlurCollapse() {
  if (!visible.value || pinned.value || islandDragGrabbing.value) return
  // 展开瞬间 160ms 内忽略窗口切换导致的失焦抖动
  if (Date.now() - enteredAtMs < 160) return
  emitTo('capsule', 'island-blur').catch(() => {})
}

function onKeyDown(e: KeyboardEvent) {
  if (e.key !== 'Escape' || !visible.value) return
  if (drawerOpen.value) {
    closeDrawer()
    return
  }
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
  emitTo('capsule', 'island-drag-start', { screenX: e.screenX }).catch(() => {})
  const onMove = (ev: MouseEvent) => {
    emitTo('capsule', 'island-drag-move', { screenX: ev.screenX }).catch(() => {})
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

  unlistenEnter = await listen<{ targetTab?: string; pinned?: boolean }>('island-enter', (e) => {
    if (e.payload?.targetTab) {
      activeTab.value = e.payload.targetTab === 'optimize' ? 'startup' : e.payload.targetTab
    }
    if (typeof e.payload?.pinned === 'boolean') {
      pinned.value = e.payload.pinned
    }
    enteredAtMs = Date.now()
    visible.value = true
  })

  unlistenLeave = await listen('island-leave', () => {
    visible.value = false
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
      :initial="islandInitial"
      :animate="islandAnimate"
      :transition="islandTransition"
      :on-animation-complete="onIslandAnimComplete"
    >
      <!-- 香槟金环境光折射层 -->
      <div class="glow glow-1" />
      <div class="glow glow-2" />

      <!-- 内容主卡（460×560 Win11 Fluent 2 圆角布局） -->
      <div class="island-card">
        <div class="relative flex h-full w-full">
          <TitleBar
            v-model:active-tab="activeTab"
            v-model:search-query="searchQuery"
            v-model:pinned="pinned"
            :drift-count="driftCount"
            :ai-enabled="aiEnabled"
            :ai-drawer-open="drawerOpen"
            @toggle-ai-drawer="toggleDrawer"
          />
          <div class="flex min-w-0 flex-1 flex-col overflow-hidden">
            <main class="flex-1 overflow-hidden px-4 pb-4 pt-3">
              <MonitorPanel v-if="activeTab === 'monitor'" :search="searchQuery" />
              <SpacePanel
                v-else-if="activeTab === 'cleaner'"
                @scan-start="onScanStart"
                @scan-end="onScanEnd"
              />
              <OptimizePanel v-else-if="activeTab === 'startup'" />
              <SettingsPanel v-else />
            </main>
          </div>

          <!-- AI 副驾抽屉（仅在 aiEnabled 为真且用户主动打开时展示） -->
          <AiDrawer v-if="aiEnabled" @open-settings="handleOpenSettingsFromAi" />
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

/* ─── Win11 Fluent 2 控制中心壳层（460×560，原生 DWMWCP_ROUND + Acrylic/Mica Alt） ───
   Win11 22H2+ 由 Rust DWM 提供原生抗锯齿圆角、柔和阴影与系统级 Acrylic/Mica Alt；
   Win10 降级路径由此处 12px CSS 圆角与轻薄暗色玻璃承接，避免重复叠加硬边框。 */
.island-shell {
  position: absolute;
  inset: 0;
  z-index: 10;
  pointer-events: auto;
  isolation: isolate;
  will-change: transform, opacity;
  transform-origin: top center;
  border-radius: 12px;
  overflow: hidden;
  background:
    linear-gradient(
      140deg,
      rgba(255, 255, 255, 0.05),
      rgba(255, 255, 255, 0.015) 45%,
      rgba(255, 255, 255, 0.03)
    ),
    radial-gradient(circle at 16% 10%, rgba(214, 178, 122, 0.09), transparent 36%),
    radial-gradient(circle at 86% 16%, rgba(214, 178, 122, 0.05), transparent 28%);
  box-shadow: inset 0 1px 0 rgba(255, 255, 255, 0.09);
}

.glow {
  position: absolute;
  border-radius: 9999px;
  pointer-events: none;
  z-index: 0;
  filter: blur(44px);
}

.glow-1 {
  width: 148px;
  height: 148px;
  left: 28px;
  top: 12px;
  background: rgba(214, 178, 122, 0.11);
}

.glow-2 {
  width: 168px;
  height: 168px;
  right: 16px;
  bottom: 24px;
  background: rgba(196, 152, 102, 0.07);
}

/* 轻薄暗色遮罩，保证在原生 Acrylic/Mica 与 Win10 降级下均具高对比度可读性 */
.island-card {
  position: absolute;
  inset: 0;
  z-index: 1;
  border-radius: 12px;
  overflow: hidden;
  background: rgba(17, 17, 20, 0.72);
  border: 1px solid rgba(255, 255, 255, 0.09);
}
</style>
