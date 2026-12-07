import { ref, watch, onMounted, onUnmounted, nextTick, type Ref } from 'vue'
import { getCurrentWindow, PhysicalPosition, Window } from '@tauri-apps/api/window'
import { invoke } from '@tauri-apps/api/core'
import { emitTo, listen, type UnlistenFn } from '@tauri-apps/api/event'
import {
  WINDOW_MORPH,
  hitRectForMode,
  type DynamicIslandMode,
  type LiveAlertPayload,
} from '@/lib/windowMorphConfig'

const win = getCurrentWindow()
const DOCK_KEY = 'ponyclean.dock'

interface MonitorBounds {
  left: number
  top: number
  right: number
  bottom: number
  width: number
}

function clamp(v: number, min: number, max: number): number {
  return Math.max(min, Math.min(v, max))
}

export function useWindowMorph(scanning: Ref<boolean>) {
  // ─── 4 态灵动岛核心状态机 ───
  const islandMode = ref<DynamicIslandMode>('compact')
  const liveAlert = ref<LiveAlertPayload | null>(null)
  const capsuleHovered = ref(false)

  // ─── 控制中心（island 窗口）状态：失焦自动收起 + 图钉锁定 ───
  const controlCenterOpen = ref(false)
  const controlCenterPinned = ref(false)

  // 胶囊沿工作区顶边的水平位置（物理像素，距工作区 left 的 X 偏移）
  const dockX = ref(0)

  // ─── 拖动状态（沿顶边水平拖动） ───
  let currentWinX = 0
  let currentWinY = 0
  let dragStartX = 0
  let dragStartWinX = 0
  const isDragging = ref(false)
  let dragMoved = false
  let dragRafId: number | null = null
  let pendingDragX: number | null = null
  let onMoveRef: ((e: MouseEvent) => void) | null = null
  let onUpRef: (() => void) | null = null
  let suppressNextCapsuleClick = false

  // 面板态同步拖动
  const islandDragActive = ref(false)
  let islandDragOffsetX = 0
  let islandCurrentY = 0

  // ─── 定时器 ───
  let idleCollapseTimer: ReturnType<typeof setTimeout> | null = null
  let hoverExpandTimer: ReturnType<typeof setTimeout> | null = null
  let hoverLeaveTimer: ReturnType<typeof setTimeout> | null = null
  let liveAlertTimer: ReturnType<typeof setTimeout> | null = null
  let hideWatchdog: ReturnType<typeof setTimeout> | null = null

  // ─── 跨窗口事件监听清理 ───
  let unlistenIslandBlur: UnlistenFn | null = null
  let unlistenIslandPinChanged: UnlistenFn | null = null
  let unlistenIslandCollapseRequest: UnlistenFn | null = null
  let unlistenIslandLeaveDone: UnlistenFn | null = null
  let unlistenIslandDragStart: UnlistenFn | null = null
  let unlistenIslandDragMove: UnlistenFn | null = null
  let unlistenIslandDragEnd: UnlistenFn | null = null
  let unlistenLiveAlert: UnlistenFn | null = null

  /** ─── 实时上报内容命中矩形给 Rust（WM_NCHITTEST 穿透） ─── */
  async function syncHitRect(mode: DynamicIslandMode = islandMode.value) {
    const rect = hitRectForMode(mode)
    try {
      await invoke('set_capsule_hit_rect', {
        x: rect.x,
        y: rect.y,
        w: rect.w,
        h: rect.h,
      })
    } catch (e) {
      console.warn('set_capsule_hit_rect failed:', e)
    }
  }

  watch(islandMode, (mode) => {
    void syncHitRect(mode)
  })

  /** ─── 显示器工作区（物理像素，排除任务栏） ─── */
  async function getMonitorBounds(): Promise<MonitorBounds> {
    try {
      const wa = await invoke<{ left: number; top: number; right: number; bottom: number }>(
        'get_monitor_work_area',
      )
      if (wa) {
        return {
          left: wa.left,
          top: wa.top,
          right: wa.right,
          bottom: wa.bottom,
          width: wa.right - wa.left,
        }
      }
    } catch {
      // 回退 currentMonitor
    }
    try {
      const m = await win.currentMonitor()
      if (m) {
        return {
          left: m.position.x,
          top: m.position.y,
          right: m.position.x + m.size.width,
          bottom: m.position.y + m.size.height,
          width: m.size.width,
        }
      }
    } catch {
      // 回退 screen
    }
    const dpr = window.devicePixelRatio || 1
    const width = Math.round(window.screen.width * dpr)
    return {
      left: 0,
      top: 0,
      right: width,
      bottom: Math.round(window.screen.height * dpr),
      width,
    }
  }

  async function getIslandWindow(): Promise<Window | null> {
    return Window.getByLabel('island').catch(() => null)
  }

  /** ─── 水平位置持久化 ─── */
  function persistDock() {
    try {
      localStorage.setItem(DOCK_KEY, JSON.stringify({ x: dockX.value }))
    } catch {
      // 忽略存储异常
    }
  }

  function loadDock(): { x: number } | null {
    try {
      const raw = localStorage.getItem(DOCK_KEY)
      if (!raw) return null
      const obj = JSON.parse(raw)
      if (typeof obj.x === 'number' && Number.isFinite(obj.x)) return { x: obj.x }
    } catch {
      // 解析失败回退默认居中
    }
    return null
  }

  /** 应用灵动岛画布窗口位置（贴工作区顶边，水平钳制）并同步命中矩形 */
  async function applyCanvasPosition() {
    const dpr = window.devicePixelRatio || 1
    const monitor = await getMonitorBounds()
    const winW = Math.round(WINDOW_MORPH.capsuleCanvasW * dpr)
    const maxX = Math.max(monitor.left, monitor.right - winW)
    const x = clamp(monitor.left + dockX.value, monitor.left, maxX)
    dockX.value = x - monitor.left
    await win.setPosition(new PhysicalPosition(x, monitor.top)).catch(() => {})
    currentWinX = x
    currentWinY = monitor.top
    await syncHitRect(islandMode.value)
    persistDock()
  }

  /** 重置灵动岛到主屏顶边居中（托盘菜单“重置胶囊位置”触发） */
  async function resetToDefault() {
    try {
      localStorage.removeItem(DOCK_KEY)
    } catch {
      // 忽略
    }
    const dpr = window.devicePixelRatio || 1
    const monitor = await getMonitorBounds()
    dockX.value = Math.round((monitor.width - Math.round(WINDOW_MORPH.capsuleCanvasW * dpr)) / 2)
    islandMode.value = 'compact'
    await applyCanvasPosition()
    await win.show().catch(() => {})
    if (controlCenterOpen.value) {
      const island = await getIslandWindow()
      if (island) await positionControlCenter(island)
    }
    resetIdleCollapseTimer()
  }

  /** ─── 4 态定时与转换控制 ─── */
  function clearHoverTimers() {
    if (hoverExpandTimer) {
      clearTimeout(hoverExpandTimer)
      hoverExpandTimer = null
    }
    if (hoverLeaveTimer) {
      clearTimeout(hoverLeaveTimer)
      hoverLeaveTimer = null
    }
  }

  function clearIdleCollapseTimer() {
    if (idleCollapseTimer) {
      clearTimeout(idleCollapseTimer)
      idleCollapseTimer = null
    }
  }

  function clearLiveAlertTimer() {
    if (liveAlertTimer) {
      clearTimeout(liveAlertTimer)
      liveAlertTimer = null
    }
  }

  /** 无操作超过 idleCollapseMs（默认 12s）且无扫描/告警/控制中心展开时，收敛至 idle 微胶囊 */
  function resetIdleCollapseTimer() {
    clearIdleCollapseTimer()
    if (
      islandMode.value !== 'compact' ||
      controlCenterOpen.value ||
      scanning.value ||
      capsuleHovered.value ||
      isDragging.value ||
      liveAlert.value !== null
    ) {
      return
    }
    idleCollapseTimer = setTimeout(() => {
      idleCollapseTimer = null
      if (
        islandMode.value === 'compact' &&
        !controlCenterOpen.value &&
        !scanning.value &&
        !capsuleHovered.value &&
        !isDragging.value &&
        liveAlert.value === null
      ) {
        islandMode.value = 'idle'
      }
    }, WINDOW_MORPH.idleCollapseMs)
  }

  function notifyActivity() {
    if (islandMode.value === 'idle') {
      islandMode.value = 'compact'
    }
    resetIdleCollapseTimer()
  }

  /** ─── live-alert 事件浮出态 ─── */
  function triggerLiveAlert(payload: LiveAlertPayload) {
    clearHoverTimers()
    clearIdleCollapseTimer()
    clearLiveAlertTimer()
    liveAlert.value = payload
    islandMode.value = 'live-alert'
    scheduleLiveAlertAutoDismiss()
  }

  function scheduleLiveAlertAutoDismiss() {
    clearLiveAlertTimer()
    if (islandMode.value !== 'live-alert') return
    liveAlertTimer = setTimeout(() => {
      liveAlertTimer = null
      if (capsuleHovered.value) {
        // 悬停查看告警时延后回退
        scheduleLiveAlertAutoDismiss()
        return
      }
      dismissLiveAlert()
    }, WINDOW_MORPH.liveAlertTimeoutMs)
  }

  function dismissLiveAlert() {
    clearLiveAlertTimer()
    liveAlert.value = null
    if (islandMode.value === 'live-alert') {
      islandMode.value = capsuleHovered.value ? 'hover-actions' : 'compact'
    }
    resetIdleCollapseTimer()
  }

  async function locateLiveAlert() {
    const tab = liveAlert.value?.targetTab ?? 'monitor'
    dismissLiveAlert()
    await openControlCenter(tab)
  }

  /** ─── 鼠标悬停交互（180ms 展开 hover-actions） ─── */
  function onCapsuleEnter() {
    capsuleHovered.value = true
    clearIdleCollapseTimer()
    if (hoverLeaveTimer) {
      clearTimeout(hoverLeaveTimer)
      hoverLeaveTimer = null
    }
    if (islandMode.value === 'live-alert' || isDragging.value) return
    if (islandMode.value === 'hover-actions') return

    if (hoverExpandTimer) clearTimeout(hoverExpandTimer)
    hoverExpandTimer = setTimeout(() => {
      hoverExpandTimer = null
      if (!capsuleHovered.value || isDragging.value || islandMode.value === 'live-alert') return
      islandMode.value = 'hover-actions'
    }, WINDOW_MORPH.hoverExpandDelayMs)
  }

  function onCapsuleLeave() {
    capsuleHovered.value = false
    if (hoverExpandTimer) {
      clearTimeout(hoverExpandTimer)
      hoverExpandTimer = null
    }
    if (islandMode.value === 'live-alert') {
      scheduleLiveAlertAutoDismiss()
      return
    }
    if (islandMode.value === 'hover-actions') {
      if (hoverLeaveTimer) clearTimeout(hoverLeaveTimer)
      hoverLeaveTimer = setTimeout(() => {
        hoverLeaveTimer = null
        if (!capsuleHovered.value && islandMode.value === 'hover-actions') {
          islandMode.value = 'compact'
          resetIdleCollapseTimer()
        }
      }, WINDOW_MORPH.hoverLeaveDelayMs)
      return
    }
    resetIdleCollapseTimer()
  }

  /** ─── 控制中心（460×560）定位与显隐 ─── */
  async function positionControlCenter(island: Window) {
    const dpr = window.devicePixelRatio || 1
    const monitor = await getMonitorBounds()
    const capsulePos = await win.outerPosition().catch(() => ({ x: currentWinX, y: currentWinY }))
    const capsuleW = Math.round(WINDOW_MORPH.capsuleCanvasW * dpr)
    const panelW = Math.round(WINDOW_MORPH.controlCenterW * dpr)
    const panelH = Math.round(WINDOW_MORPH.controlCenterH * dpr)
    const edgePx = Math.round(WINDOW_MORPH.edgePadding * dpr)

    const rect = hitRectForMode(islandMode.value === 'idle' ? 'compact' : islandMode.value)
    const anchorBottomLogical = rect.y + rect.h + WINDOW_MORPH.controlCenterGap
    const desiredY = capsulePos.y + Math.round(anchorBottomLogical * dpr)
    const maxY = Math.max(monitor.top, monitor.bottom - panelH - edgePx)
    const y = clamp(desiredY, monitor.top, maxY)

    const centerX = capsulePos.x + Math.round(capsuleW / 2)
    const maxX = Math.max(monitor.left + edgePx, monitor.right - panelW - edgePx)
    const x = clamp(centerX - Math.round(panelW / 2), monitor.left + edgePx, maxX)

    islandCurrentY = y
    await island.setPosition(new PhysicalPosition(x, y)).catch(() => {})
  }

  async function openControlCenter(targetTab?: string) {
    const island = await getIslandWindow()
    if (!island) return
    if (hideWatchdog) {
      clearTimeout(hideWatchdog)
      hideWatchdog = null
    }
    clearIdleCollapseTimer()
    if (islandMode.value === 'idle') {
      islandMode.value = 'compact'
    }
    await positionControlCenter(island)
    await emitTo('island', 'island-enter', {
      targetTab,
      pinned: controlCenterPinned.value,
    }).catch(() => {})
    await island.show().catch(() => {})
    await island.setFocus().catch(() => {})
    controlCenterOpen.value = true
  }

  async function finalizeHideControlCenter() {
    if (hideWatchdog) {
      clearTimeout(hideWatchdog)
      hideWatchdog = null
    }
    if (controlCenterOpen.value) return
    const island = await getIslandWindow()
    if (island) {
      await island.hide().catch(() => {})
    }
    resetIdleCollapseTimer()
  }

  function closeControlCenter(force = false) {
    if (!controlCenterOpen.value) return
    if (!force && controlCenterPinned.value) return
    controlCenterOpen.value = false
    emitTo('island', 'island-leave').catch(() => {})
    if (hideWatchdog) clearTimeout(hideWatchdog)
    // 兜底隐藏，防止 motion-v 动画回调未触发导致透明残窗
    hideWatchdog = setTimeout(() => {
      void finalizeHideControlCenter()
    }, 260)
  }

  let lastBlurClosedAt = 0

  function toggleControlCenter() {
    if (controlCenterOpen.value) {
      closeControlCenter(true)
    } else {
      // 若刚刚由控制中心失焦触发收起（例如用户点击胶囊收起），忽略 250ms 内的重开点击
      if (Date.now() - lastBlurClosedAt < 250) return
      void openControlCenter()
    }
  }

  function onCapsuleClick(e?: MouseEvent) {
    if (suppressNextCapsuleClick) {
      suppressNextCapsuleClick = false
      return
    }
    const target = e?.target as HTMLElement | null
    if (target?.closest('button, [data-no-drag]')) return
    toggleControlCenter()
  }

  /** ─── 沿顶边水平拖动（支持与展开中的控制中心同步移动） ─── */
  function onCapsuleDragStart(e: MouseEvent) {
    if (e.button !== 0) return
    const target = e.target as HTMLElement | null
    if (target?.closest('button, [data-no-drag]')) return

    e.preventDefault()
    e.stopPropagation()
    isDragging.value = true
    void invoke('set_capsule_dragging', { dragging: true }).catch(() => {})
    dragMoved = false
    clearHoverTimers()
    clearIdleCollapseTimer()

    dragStartX = e.screenX
    dragStartWinX = currentWinX
    pendingDragX = null

    const onMove = (ev: MouseEvent) => {
      handleDragMove(ev.screenX)
    }

    const onUp = () => {
      isDragging.value = false
      void invoke('set_capsule_dragging', { dragging: false }).catch(() => {})
      if (dragMoved) suppressNextCapsuleClick = true
      if (dragRafId !== null) cancelAnimationFrame(dragRafId)
      dragRafId = null
      if (pendingDragX !== null) void applyDragPosition(pendingDragX)
      pendingDragX = null
      document.removeEventListener('mousemove', onMove)
      document.removeEventListener('mouseup', onUp)
      onMoveRef = null
      onUpRef = null
      if (dragMoved) {
        void finishDrag()
      } else {
        resetIdleCollapseTimer()
      }
    }

    onMoveRef = onMove
    onUpRef = onUp
    document.addEventListener('mousemove', onMove)
    document.addEventListener('mouseup', onUp)
  }

  async function applyDragPosition(targetX: number) {
    const dpr = window.devicePixelRatio || 1
    const monitor = await getMonitorBounds()
    const winW = Math.round(WINDOW_MORPH.capsuleCanvasW * dpr)
    const maxX = Math.max(monitor.left, monitor.right - winW)
    const clampedX = clamp(targetX, monitor.left, maxX)
    await win.setPosition(new PhysicalPosition(clampedX, monitor.top)).catch(() => {})
    currentWinX = clampedX
    currentWinY = monitor.top
    if (controlCenterOpen.value && !islandDragActive.value) {
      const island = await getIslandWindow()
      if (island) await positionControlCenter(island)
    }
  }

  async function finishDrag() {
    const monitor = await getMonitorBounds()
    dockX.value = currentWinX - monitor.left
    await applyCanvasPosition()
    if (controlCenterOpen.value) {
      const island = await getIslandWindow()
      if (island) await positionControlCenter(island)
    }
    resetIdleCollapseTimer()
  }

  function handleDragMove(screenX: number) {
    if (!isDragging.value) return
    const dx = screenX - dragStartX
    if (!dragMoved && Math.abs(dx) >= WINDOW_MORPH.dragStartThreshold) dragMoved = true
    if (!dragMoved) return
    const dpr = window.devicePixelRatio || 1
    pendingDragX = dragStartWinX + Math.round(dx * dpr)
    if (dragRafId === null) {
      dragRafId = requestAnimationFrame(() => {
        dragRafId = null
        const targetX = pendingDragX
        pendingDragX = null
        if (targetX === null) return
        void applyDragPosition(targetX)
        if (islandDragActive.value) void moveIslandWithCapsule()
      })
    }
  }

  /** ─── 面板态同步拖动（按住控制中心空白处横向拖动） ─── */
  async function startIslandDrag(screenX: number) {
    if (!controlCenterOpen.value) return
    isDragging.value = true
    void invoke('set_capsule_dragging', { dragging: true }).catch(() => {})
    islandDragActive.value = true
    dragMoved = false
    clearHoverTimers()
    clearIdleCollapseTimer()
    dragStartX = screenX
    dragStartWinX = currentWinX
    pendingDragX = null

    const dpr = window.devicePixelRatio || 1
    const island = await getIslandWindow()
    if (island) {
      const ip = await island.outerPosition().catch(() => null)
      if (ip) {
        islandDragOffsetX = ip.x - currentWinX
        islandCurrentY = ip.y
      } else {
        islandDragOffsetX = Math.round(
          ((WINDOW_MORPH.capsuleCanvasW - WINDOW_MORPH.controlCenterW) * dpr) / 2,
        )
      }
    }
  }

  async function moveIslandWithCapsule() {
    const island = await getIslandWindow()
    if (!island) return
    const dpr = window.devicePixelRatio || 1
    const monitor = await getMonitorBounds()
    const edgePx = Math.round(WINDOW_MORPH.edgePadding * dpr)
    const panelW = Math.round(WINDOW_MORPH.controlCenterW * dpr)
    const maxX = Math.max(monitor.left + edgePx, monitor.right - panelW - edgePx)
    const x = clamp(currentWinX + islandDragOffsetX, monitor.left + edgePx, maxX)
    await island.setPosition(new PhysicalPosition(x, islandCurrentY)).catch(() => {})
  }

  async function endIslandDrag() {
    isDragging.value = false
    void invoke('set_capsule_dragging', { dragging: false }).catch(() => {})
    islandDragActive.value = false
    if (dragRafId !== null) cancelAnimationFrame(dragRafId)
    dragRafId = null
    if (pendingDragX !== null) await applyDragPosition(pendingDragX)
    pendingDragX = null
    if (dragMoved) {
      await finishDrag()
    } else {
      resetIdleCollapseTimer()
    }
  }

  function onBlur() {
    capsuleHovered.value = false
    if (isDragging.value && onUpRef) {
      onUpRef()
    } else {
      void invoke('set_capsule_dragging', { dragging: false }).catch(() => {})
      if (islandMode.value === 'hover-actions') {
        islandMode.value = 'compact'
        resetIdleCollapseTimer()
      }
    }
  }

  /** ─── 生命周期 ─── */
  onMounted(async () => {
    await win.setDecorations(false).catch(() => {})
    await win.setShadow(false).catch(() => {})
    await win.clearEffects().catch(() => {})

    const saved = loadDock()
    try {
      if (saved) {
        dockX.value = saved.x
      } else {
        const dpr = window.devicePixelRatio || 1
        const monitor = await getMonitorBounds()
        dockX.value = Math.round(
          (monitor.width - Math.round(WINDOW_MORPH.capsuleCanvasW * dpr)) / 2,
        )
      }
      await applyCanvasPosition()
    } catch (e) {
      console.error('[PonyClean] capsule init positioning failed:', e)
    }

    await nextTick()
    await new Promise<void>((resolve) => setTimeout(resolve, 0))
    await win.show().catch((e) => console.error('[PonyClean] win.show failed:', e))

    window.addEventListener('blur', onBlur)

    try {
      unlistenIslandBlur = await listen('island-blur', () => {
        if (!isDragging.value && !islandDragActive.value && controlCenterOpen.value && !controlCenterPinned.value) {
          lastBlurClosedAt = Date.now()
          closeControlCenter(false)
        }
      })
      unlistenIslandPinChanged = await listen<{ pinned: boolean }>('island-pin-changed', (e) => {
        controlCenterPinned.value = Boolean(e.payload?.pinned)
      })
      unlistenIslandCollapseRequest = await listen('island-collapse-request', () => {
        closeControlCenter(true)
      })
      unlistenIslandLeaveDone = await listen('island-leave-done', () => {
        void finalizeHideControlCenter()
      })
      unlistenIslandDragStart = await listen<{ screenX: number }>('island-drag-start', (e) => {
        void startIslandDrag(e.payload?.screenX ?? 0)
      })
      unlistenIslandDragMove = await listen<{ screenX: number }>('island-drag-move', (e) => {
        if (!islandDragActive.value) return
        handleDragMove(e.payload?.screenX ?? 0)
      })
      unlistenIslandDragEnd = await listen('island-drag-end', () => {
        if (!islandDragActive.value) return
        void endIslandDrag()
      })
      unlistenLiveAlert = await listen<LiveAlertPayload>('island-live-alert', (e) => {
        if (e.payload?.title) {
          triggerLiveAlert(e.payload)
        }
      })
    } catch {
      // best-effort
    }

    resetIdleCollapseTimer()
  })

  onUnmounted(() => {
    clearIdleCollapseTimer()
    clearHoverTimers()
    clearLiveAlertTimer()
    if (hideWatchdog) clearTimeout(hideWatchdog)
    window.removeEventListener('blur', onBlur)
    unlistenIslandBlur?.()
    unlistenIslandPinChanged?.()
    unlistenIslandCollapseRequest?.()
    unlistenIslandLeaveDone?.()
    unlistenIslandDragStart?.()
    unlistenIslandDragMove?.()
    unlistenIslandDragEnd?.()
    unlistenLiveAlert?.()

    void invoke('set_capsule_dragging', { dragging: false }).catch(() => {})
    if (isDragging.value) {
      isDragging.value = false
      if (dragRafId !== null) cancelAnimationFrame(dragRafId)
      dragRafId = null
      pendingDragX = null
      if (onMoveRef) document.removeEventListener('mousemove', onMoveRef)
      if (onUpRef) document.removeEventListener('mouseup', onUpRef)
      onMoveRef = null
      onUpRef = null
    }
  })

  return {
    islandMode,
    liveAlert,
    capsuleHovered,
    controlCenterOpen,
    controlCenterPinned,
    isDragging,
    onCapsuleEnter,
    onCapsuleLeave,
    onCapsuleDragStart,
    onCapsuleClick,
    notifyActivity,
    resetToDefault,
    openControlCenter,
    closeControlCenter,
    toggleControlCenter,
    triggerLiveAlert,
    dismissLiveAlert,
    locateLiveAlert,
  }
}
