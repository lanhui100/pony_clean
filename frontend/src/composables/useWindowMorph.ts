import { ref, watch, onMounted, onUnmounted, nextTick, type Ref } from 'vue'
import {
  getCurrentWindow,
  PhysicalPosition,
  PhysicalSize,
  Window,
} from '@tauri-apps/api/window'
import { invoke } from '@tauri-apps/api/core'
import { emitTo, listen, type UnlistenFn } from '@tauri-apps/api/event'
import {
  WINDOW_MORPH,
  canvasSizeForEdge,
  computeCanvasWindowPosition,
  computeControlCenterPosition,
  defaultOffsetForEdge,
  hitRectForMode,
  resolveDockEdgeForDrag,
  type DockEdge,
  type DynamicIslandMode,
  type LiveAlertPayload,
  type MonitorBounds,
} from '@/lib/windowMorphConfig'

const win = getCurrentWindow()
const DOCK_KEY = 'ponyclean.dock'

function isValidDockEdge(val: unknown): val is DockEdge {
  return val === 'top' || val === 'left' || val === 'right'
}

export function useWindowMorph(scanning: Ref<boolean>) {
  // ─── 4 态灵动岛核心状态机 ───
  const islandMode = ref<DynamicIslandMode>('compact')
  const liveAlert = ref<LiveAlertPayload | null>(null)
  const capsuleHovered = ref(false)

  // ─── 控制中心（island 窗口）状态：失焦自动收起 + 图钉锁定 ───
  const controlCenterOpen = ref(false)
  const controlCenterPinned = ref(false)

  // ─── 贴边状态（支持 top / left / right 三边） ───
  const dockEdge = ref<DockEdge>('top')
  /** 沿当前停靠边的物理偏移：top 为距工作区 left 的 X 偏移；left/right 为距工作区 top 的 Y 偏移 */
  const dockOffset = ref(0)

  // ─── 2D 拖动状态（支持沿边滑动与拖向任意支持边自动吸附切换） ───
  let currentWinX = 0
  let currentWinY = 0
  let dragStartX = 0
  let dragStartY = 0
  let dragStartCenterX = 0
  let dragStartCenterY = 0
  const isDragging = ref(false)
  let dragMoved = false
  let dragRafId: number | null = null
  let pendingDragCenter: { x: number; y: number } | null = null
  let onMoveRef: ((e: MouseEvent) => void) | null = null
  let onUpRef: (() => void) | null = null
  let suppressNextCapsuleClick = false

  // 面板态同步拖动
  const islandDragActive = ref(false)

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
  let unlistenSetDockEdge: UnlistenFn | null = null

  /** ─── 实时上报逻辑画布尺寸与内容命中矩形给 Rust（WM_NCHITTEST + 跨进程穿透） ─── */
  async function syncHitRect(
    mode: DynamicIslandMode = islandMode.value,
    edge: DockEdge = dockEdge.value,
  ) {
    const rect = hitRectForMode(mode, edge)
    const canvas = canvasSizeForEdge(edge)
    try {
      await invoke('set_capsule_hit_rect', {
        x: rect.x,
        y: rect.y,
        w: rect.w,
        h: rect.h,
        canvasW: canvas.w,
        canvasH: canvas.h,
      })
    } catch (e) {
      console.warn('set_capsule_hit_rect failed:', e)
    }
  }

  watch(islandMode, (mode) => {
    void syncHitRect(mode, dockEdge.value)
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
          height: wa.bottom - wa.top,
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
          height: m.size.height,
        }
      }
    } catch {
      // 回退 screen
    }
    const dpr = window.devicePixelRatio || 1
    const width = Math.round(window.screen.width * dpr)
    const height = Math.round(window.screen.height * dpr)
    return {
      left: 0,
      top: 0,
      right: width,
      bottom: height,
      width,
      height,
    }
  }

  async function getIslandWindow(): Promise<Window | null> {
    return Window.getByLabel('island').catch(() => null)
  }

  /** ─── 停靠边与位置持久化（向后兼容旧版 `{ x }`） ─── */
  function persistDock() {
    try {
      localStorage.setItem(
        DOCK_KEY,
        JSON.stringify({
          edge: dockEdge.value,
          offset: dockOffset.value,
          x: dockEdge.value === 'top' ? dockOffset.value : undefined,
        }),
      )
    } catch {
      // 忽略存储异常
    }
  }

  function loadDock(): { edge: DockEdge; offset: number } | null {
    try {
      const raw = localStorage.getItem(DOCK_KEY)
      if (!raw) return null
      const obj = JSON.parse(raw)
      if (isValidDockEdge(obj.edge) && typeof obj.offset === 'number' && Number.isFinite(obj.offset)) {
        return { edge: obj.edge, offset: obj.offset }
      }
      if (typeof obj.x === 'number' && Number.isFinite(obj.x)) {
        return { edge: 'top', offset: obj.x }
      }
    } catch {
      // 解析失败回退默认顶边居中
    }
    return null
  }

  function broadcastDockEdge() {
    emitTo('island', 'capsule-dock-edge-changed', { edge: dockEdge.value }).catch(() => {})
  }

  /** 原子应用画布窗口物理位置、物理尺寸与逻辑命中矩形 */
  async function applyBounds(
    edge: DockEdge,
    offset: number,
    monitor: MonitorBounds,
    dpr: number,
  ) {
    const pos = computeCanvasWindowPosition(edge, offset, monitor, dpr)
    const canvas = canvasSizeForEdge(edge)
    const rect = hitRectForMode(islandMode.value, edge)

    try {
      await invoke('set_capsule_bounds', {
        x: pos.x,
        y: pos.y,
        physW: pos.physW,
        physH: pos.physH,
        canvasW: canvas.w,
        canvasH: canvas.h,
        hitX: rect.x,
        hitY: rect.y,
        hitW: rect.w,
        hitH: rect.h,
      })
    } catch {
      await win.setSize(new PhysicalSize(pos.physW, pos.physH)).catch(() => {})
      await win.setPosition(new PhysicalPosition(pos.x, pos.y)).catch(() => {})
      await syncHitRect(islandMode.value, edge)
    }

    currentWinX = pos.x
    currentWinY = pos.y
    dockOffset.value = pos.clampedOffset
  }

  /** 应用灵动岛画布窗口位置（按当前停靠边钳制）并持久化 */
  async function applyCanvasPosition() {
    const dpr = window.devicePixelRatio || 1
    const monitor = await getMonitorBounds()
    await applyBounds(dockEdge.value, dockOffset.value, monitor, dpr)
    persistDock()
  }

  /** 切换停靠边（顶边 / 左边 / 右边）并居中到目标边 */
  async function setDockEdge(edge: DockEdge) {
    if (!isValidDockEdge(edge)) return
    const dpr = window.devicePixelRatio || 1
    const monitor = await getMonitorBounds()
    dockEdge.value = edge
    dockOffset.value = defaultOffsetForEdge(edge, monitor, dpr)
    if (islandMode.value === 'idle') {
      islandMode.value = 'compact'
    }
    await applyBounds(edge, dockOffset.value, monitor, dpr)
    persistDock()
    broadcastDockEdge()
    if (controlCenterOpen.value) {
      const island = await getIslandWindow()
      if (island) await positionControlCenter(island)
    }
    resetIdleCollapseTimer()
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
    dockEdge.value = 'top'
    dockOffset.value = defaultOffsetForEdge('top', monitor, dpr)
    islandMode.value = 'compact'
    await applyBounds('top', dockOffset.value, monitor, dpr)
    persistDock()
    broadcastDockEdge()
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
    const pos = computeControlCenterPosition(
      dockEdge.value,
      capsulePos,
      islandMode.value,
      monitor,
      dpr,
    )
    await island.setPosition(new PhysicalPosition(pos.x, pos.y)).catch(() => {})
  }

  async function openControlCenter(targetTab?: string) {
    const island = await getIslandWindow()
    if (!island) return
    if (hideWatchdog) {
      clearTimeout(hideWatchdog)
      hideWatchdog = null
    }
    clearIdleCollapseTimer()
    if (islandMode.value === 'idle' || (dockEdge.value !== 'top' && islandMode.value === 'hover-actions')) {
      islandMode.value = 'compact'
    }
    await positionControlCenter(island)
    await emitTo('island', 'island-enter', {
      targetTab,
      pinned: controlCenterPinned.value,
      dockEdge: dockEdge.value,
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
    hideWatchdog = setTimeout(() => {
      void finalizeHideControlCenter()
    }, 260)
  }

  let lastBlurClosedAt = 0

  function toggleControlCenter() {
    if (controlCenterOpen.value) {
      closeControlCenter(true)
    } else {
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

  /** 计算当前胶囊内容中心的屏幕物理坐标，作为 2D 拖动基准点 */
  function captureCurrentCapsuleCenter(): { x: number; y: number } {
    const dpr = window.devicePixelRatio || 1
    const rect = hitRectForMode(islandMode.value, dockEdge.value)
    return {
      x: currentWinX + Math.round((rect.x + rect.w / 2) * dpr),
      y: currentWinY + Math.round((rect.y + rect.h / 2) * dpr),
    }
  }

  /** ─── 2D 自由拖动（沿顶/左/右边滑动，拖近其他边自动吸附切换） ─── */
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
    dragStartY = e.screenY
    const center = captureCurrentCapsuleCenter()
    dragStartCenterX = center.x
    dragStartCenterY = center.y
    pendingDragCenter = null

    const onMove = (ev: MouseEvent) => {
      handleDragMove(ev.screenX, ev.screenY)
    }

    const onUp = () => {
      isDragging.value = false
      void invoke('set_capsule_dragging', { dragging: false }).catch(() => {})
      if (dragMoved) suppressNextCapsuleClick = true
      if (dragRafId !== null) cancelAnimationFrame(dragRafId)
      dragRafId = null
      if (pendingDragCenter !== null) {
        void applyDragPosition(pendingDragCenter.x, pendingDragCenter.y)
      }
      pendingDragCenter = null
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

  async function applyDragPosition(targetCenterX: number, targetCenterY: number) {
    const dpr = window.devicePixelRatio || 1
    const monitor = await getMonitorBounds()
    const prevEdge = dockEdge.value
    const nextEdge = resolveDockEdgeForDrag(prevEdge, targetCenterX, targetCenterY, monitor, dpr)
    const canvas = canvasSizeForEdge(nextEdge)
    const physW = Math.round(canvas.w * dpr)
    const physH = Math.round(canvas.h * dpr)

    const rawOffset =
      nextEdge === 'top'
        ? targetCenterX - Math.round(physW / 2) - monitor.left
        : targetCenterY - Math.round(physH / 2) - monitor.top

    if (nextEdge !== prevEdge) {
      dockEdge.value = nextEdge
      await applyBounds(nextEdge, rawOffset, monitor, dpr)
      broadcastDockEdge()
    } else {
      const pos = computeCanvasWindowPosition(nextEdge, rawOffset, monitor, dpr)
      await win.setPosition(new PhysicalPosition(pos.x, pos.y)).catch(() => {})
      currentWinX = pos.x
      currentWinY = pos.y
      dockOffset.value = pos.clampedOffset
    }

    if (controlCenterOpen.value) {
      const island = await getIslandWindow()
      if (island) await positionControlCenter(island)
    }
  }

  async function finishDrag() {
    await applyCanvasPosition()
    if (controlCenterOpen.value) {
      const island = await getIslandWindow()
      if (island) await positionControlCenter(island)
    }
    resetIdleCollapseTimer()
  }

  function handleDragMove(screenX: number, screenY: number) {
    if (!isDragging.value) return
    const dx = screenX - dragStartX
    const dy = screenY - dragStartY
    if (!dragMoved && Math.hypot(dx, dy) >= WINDOW_MORPH.dragStartThreshold) dragMoved = true
    if (!dragMoved) return
    const dpr = window.devicePixelRatio || 1
    pendingDragCenter = {
      x: dragStartCenterX + Math.round(dx * dpr),
      y: dragStartCenterY + Math.round(dy * dpr),
    }
    if (dragRafId === null) {
      dragRafId = requestAnimationFrame(() => {
        dragRafId = null
        const target = pendingDragCenter
        pendingDragCenter = null
        if (target === null) return
        void applyDragPosition(target.x, target.y)
      })
    }
  }

  /** ─── 面板态同步拖动（按住控制中心空白处拖动，支持沿边滑动与切边） ─── */
  async function startIslandDrag(screenX: number, screenY: number) {
    if (!controlCenterOpen.value) return
    isDragging.value = true
    void invoke('set_capsule_dragging', { dragging: true }).catch(() => {})
    islandDragActive.value = true
    dragMoved = false
    clearHoverTimers()
    clearIdleCollapseTimer()
    dragStartX = screenX
    dragStartY = screenY
    const center = captureCurrentCapsuleCenter()
    dragStartCenterX = center.x
    dragStartCenterY = center.y
    pendingDragCenter = null
  }

  async function endIslandDrag() {
    isDragging.value = false
    void invoke('set_capsule_dragging', { dragging: false }).catch(() => {})
    islandDragActive.value = false
    if (dragRafId !== null) cancelAnimationFrame(dragRafId)
    dragRafId = null
    if (pendingDragCenter !== null) {
      await applyDragPosition(pendingDragCenter.x, pendingDragCenter.y)
    }
    pendingDragCenter = null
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
      const dpr = window.devicePixelRatio || 1
      const monitor = await getMonitorBounds()
      if (saved) {
        dockEdge.value = saved.edge
        dockOffset.value = saved.offset
      } else {
        dockEdge.value = 'top'
        dockOffset.value = defaultOffsetForEdge('top', monitor, dpr)
      }
      await applyBounds(dockEdge.value, dockOffset.value, monitor, dpr)
      persistDock()
    } catch (e) {
      console.error('[PonyClean] capsule init positioning failed:', e)
    }

    await nextTick()
    await new Promise<void>((resolve) => setTimeout(resolve, 0))
    await win.show().catch((e) => console.error('[PonyClean] win.show failed:', e))

    window.addEventListener('blur', onBlur)

    try {
      unlistenIslandBlur = await listen('island-blur', () => {
        if (
          !isDragging.value &&
          !islandDragActive.value &&
          controlCenterOpen.value &&
          !controlCenterPinned.value
        ) {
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
      unlistenIslandDragStart = await listen<{ screenX: number; screenY?: number }>(
        'island-drag-start',
        (e) => {
          void startIslandDrag(e.payload?.screenX ?? 0, e.payload?.screenY ?? 0)
        },
      )
      unlistenIslandDragMove = await listen<{ screenX: number; screenY?: number }>(
        'island-drag-move',
        (e) => {
          if (!islandDragActive.value) return
          handleDragMove(e.payload?.screenX ?? 0, e.payload?.screenY ?? dragStartY)
        },
      )
      unlistenIslandDragEnd = await listen('island-drag-end', () => {
        if (!islandDragActive.value) return
        void endIslandDrag()
      })
      unlistenLiveAlert = await listen<LiveAlertPayload>('island-live-alert', (e) => {
        if (e.payload?.title) {
          triggerLiveAlert(e.payload)
        }
      })
      unlistenSetDockEdge = await listen<{ edge?: DockEdge }>('set-capsule-dock-edge', (e) => {
        if (isValidDockEdge(e.payload?.edge)) {
          void setDockEdge(e.payload.edge)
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
    unlistenSetDockEdge?.()

    void invoke('set_capsule_dragging', { dragging: false }).catch(() => {})
    if (isDragging.value) {
      isDragging.value = false
      if (dragRafId !== null) cancelAnimationFrame(dragRafId)
      dragRafId = null
      pendingDragCenter = null
      if (onMoveRef) document.removeEventListener('mousemove', onMoveRef)
      if (onUpRef) document.removeEventListener('mouseup', onUpRef)
      onMoveRef = null
      onUpRef = null
    }
  })

  return {
    islandMode,
    dockEdge,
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
    setDockEdge,
    resetToDefault,
    openControlCenter,
    closeControlCenter,
    toggleControlCenter,
    triggerLiveAlert,
    dismissLiveAlert,
    locateLiveAlert,
  }
}
