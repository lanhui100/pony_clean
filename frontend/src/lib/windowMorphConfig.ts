/**
 * 灵动岛 4 态（支持顶边 / 左边 / 右边 3 边贴边）与 Win11 Fluent 2 控制中心窗口配置。
 *
 * 双层差异化渲染架构：
 * - `capsule`（灵动岛）：
 *   - 顶边（`top`）：逻辑画布 `420×72`（横向胶囊，水平居中于画布）
 *   - 左/右边（`left` / `right`）：逻辑画布 `360×140`（竖向常驻胶囊，悬停/告警向屏幕内侧平滑展开）
 *   纯透明 WebView2 + `motion-v` 弹簧动画驱动 4 态形变；前端实时上报逻辑画布尺寸与命中矩形给 Rust，
 *   透明区由 `WM_NCHITTEST` + 跨进程穿透监听 100% 穿透点击。
 * - `island`（控制中心）：固定逻辑尺寸 `460×560`，Win11 原生 DWM 圆角 + Acrylic/Mica Alt，
 *   失焦自动收起 + 顶部图钉锁定 + `Esc` 收起。
 *
 * 注意：尺寸常量必须与 `src-tauri/tauri.conf.json` 及 `src-tauri/src/commands/window/mod.rs` 保持唯一一致。
 */
export type DynamicIslandMode = 'idle' | 'compact' | 'hover-actions' | 'live-alert'
export type DockEdge = 'top' | 'left' | 'right'

export interface HitRect {
  x: number
  y: number
  w: number
  h: number
}

export interface MonitorBounds {
  left: number
  top: number
  right: number
  bottom: number
  width: number
  height: number
}

export interface LiveAlertPayload {
  id?: string
  level: 'warning' | 'critical' | 'info'
  title: string
  detail?: string
  /** 主动作按钮文案（默认「定位」，哨兵告警时展示如「一键加速」「管理自启」） */
  actionLabel?: string
  /** 点击“定位/处理”时打开控制中心并自动切至对应标签页 */
  targetTab?: 'monitor' | 'cleaner' | 'startup' | 'settings'
}

export const WINDOW_MORPH = {
  /** 控制中心（island）逻辑宽高 */
  controlCenterW: 460,
  controlCenterH: 560,
  /** 顶边灵动岛画布（capsule）逻辑宽高（含四周阴影边距） */
  capsuleCanvasW: 420,
  capsuleCanvasH: 72,
  /** 左右侧边灵动岛画布（capsule）逻辑宽高（含四周阴影边距） */
  sideCanvasW: 360,
  sideCanvasH: 140,
  /** 灵动岛内容距贴边屏幕边缘的呼吸边距（逻辑 px，留出边缘微光及投影安全区） */
  capsuleTopOffset: 8,
  /** 控制中心相对灵动岛贴边对侧的呼吸间距（逻辑 px） */
  controlCenterGap: 8,
  /** 钳制距屏幕边界的最小留白（逻辑 px） */
  edgePadding: 8,
  /** 无操作进入 idle 静默微胶囊的默认超时（ms，默认 12s） */
  idleCollapseMs: 12_000,
  /** 鼠标悬停在 idle/compact 上展开 hover-actions 的延迟（ms） */
  hoverExpandDelayMs: 180,
  /** 鼠标移出 hover-actions 后回退 compact 的防抖延迟（ms） */
  hoverLeaveDelayMs: 160,
  /** live-alert 事件浮出态无交互自动回退超时（ms） */
  liveAlertTimeoutMs: 8_000,
  /** 拖动判定阈值（逻辑 px） */
  dragStartThreshold: 4,
  /** 拖动靠近目标边自动吸附的距离阈值（逻辑 px） */
  edgeSnapThreshold: 84,
  /** 角落防误切保护距离（逻辑 px，沿当前边拖到角落时不意外翻边） */
  edgeCornerGuard: 56,
  /** 切边滞回余量（逻辑 px，防止在边角来回抖动） */
  edgeSwitchHysteresis: 24,
  /** 拖离当前边超过此距离后直接吸附到最近的支持边（逻辑 px） */
  edgeDetachThreshold: 140,
} as const

/** 按停靠边返回透明画布逻辑尺寸（CSS px） */
export const CAPSULE_CANVAS_SIZE: Record<DockEdge, { w: number; h: number }> = {
  top: { w: WINDOW_MORPH.capsuleCanvasW, h: WINDOW_MORPH.capsuleCanvasH },
  left: { w: WINDOW_MORPH.sideCanvasW, h: WINDOW_MORPH.sideCanvasH },
  right: { w: WINDOW_MORPH.sideCanvasW, h: WINDOW_MORPH.sideCanvasH },
}

export function canvasSizeForEdge(edge: DockEdge): { w: number; h: number } {
  return CAPSULE_CANVAS_SIZE[edge]
}

export function isSideEdge(edge: DockEdge): boolean {
  return edge === 'left' || edge === 'right'
}

/** 顶边灵动岛 4 态视觉尺寸（逻辑 px，严格对应 SPEC-037 §3.1） */
export const ISLAND_MODE_SIZE: Record<DynamicIslandMode, { w: number; h: number }> = {
  idle: { w: 112, h: 24 },
  compact: { w: 184, h: 34 },
  'hover-actions': { w: 284, h: 42 },
  'live-alert': { w: 348, h: 46 },
}

/**
 * 左右侧边灵动岛 4 态视觉尺寸（逻辑 px）：
 * - `idle` / `compact` 为竖向贴边药丸，极低水平占用；
 * - `hover-actions` 与 `compact` 保持完全等高（104px）并向屏幕内侧展开，
 *   确保光标无论停留在 `compact` 上下任意位置展开都不会滑出命中区导致抖动。
 */
export const ISLAND_MODE_SIZE_SIDE: Record<DynamicIslandMode, { w: number; h: number }> = {
  idle: { w: 30, h: 76 },
  compact: { w: 44, h: 104 },
  'hover-actions': { w: 188, h: 104 },
  'live-alert': { w: 312, h: 64 },
}

export function modeSizeForEdge(
  mode: DynamicIslandMode,
  edge: DockEdge = 'top',
): { w: number; h: number } {
  return isSideEdge(edge) ? ISLAND_MODE_SIZE_SIDE[mode] : ISLAND_MODE_SIZE[mode]
}

/**
 * 计算指定灵动岛形态与停靠边在对应透明画布内的内容命中矩形（CSS 逻辑 px）。
 * - `top`: 在 `420×72` 画布中水平居中、顶边距 `capsuleTopOffset`；
 * - `left`: 在 `360×140` 画布中垂直居中、左边距 `capsuleTopOffset`；
 * - `right`: 在 `360×140` 画布中垂直居中、右边距 `capsuleTopOffset`。
 */
export function hitRectForMode(mode: DynamicIslandMode, edge: DockEdge = 'top'): HitRect {
  const { w, h } = modeSizeForEdge(mode, edge)
  const canvas = canvasSizeForEdge(edge)
  if (edge === 'left') {
    return {
      x: WINDOW_MORPH.capsuleTopOffset,
      y: Math.round((canvas.h - h) / 2),
      w,
      h,
    }
  }
  if (edge === 'right') {
    return {
      x: canvas.w - WINDOW_MORPH.capsuleTopOffset - w,
      y: Math.round((canvas.h - h) / 2),
      w,
      h,
    }
  }
  return {
    x: Math.round((canvas.w - w) / 2),
    y: WINDOW_MORPH.capsuleTopOffset,
    w,
    h,
  }
}

function clamp(v: number, min: number, max: number): number {
  return Math.max(min, Math.min(v, max))
}

/** 返回某条停靠边上的默认居中偏移（物理 px：top 为 X 偏移，left/right 为 Y 偏移） */
export function defaultOffsetForEdge(
  edge: DockEdge,
  monitor: MonitorBounds,
  dpr: number,
): number {
  const canvas = canvasSizeForEdge(edge)
  if (edge === 'top') {
    const winW = Math.round(canvas.w * dpr)
    return Math.max(0, Math.round((monitor.width - winW) / 2))
  }
  const winH = Math.round(canvas.h * dpr)
  return Math.max(0, Math.round((monitor.height - winH) / 2))
}

/** 计算 `capsule` 画布窗口在指定停靠边和偏移下的物理左上角坐标与钳制后偏移 */
export function computeCanvasWindowPosition(
  edge: DockEdge,
  offset: number,
  monitor: MonitorBounds,
  dpr: number,
): { x: number; y: number; clampedOffset: number; physW: number; physH: number } {
  const canvas = canvasSizeForEdge(edge)
  const physW = Math.round(canvas.w * dpr)
  const physH = Math.round(canvas.h * dpr)

  if (edge === 'top') {
    const maxX = Math.max(monitor.left, monitor.right - physW)
    const x = clamp(monitor.left + offset, monitor.left, maxX)
    return { x, y: monitor.top, clampedOffset: x - monitor.left, physW, physH }
  }

  const maxY = Math.max(monitor.top, monitor.bottom - physH)
  const y = clamp(monitor.top + offset, monitor.top, maxY)
  const x = edge === 'left' ? monitor.left : Math.max(monitor.left, monitor.right - physW)
  return { x, y, clampedOffset: y - monitor.top, physW, physH }
}

/**
 * 拖动过程中根据胶囊目标中心点（物理像素）决定停靠边（支持 `top` / `left` / `right`）。
 * 内置角落防误触保护与迟滞余量，避免在左上/右上角来回抖动。
 */
export function resolveDockEdgeForDrag(
  currentEdge: DockEdge,
  centerX: number,
  centerY: number,
  monitor: MonitorBounds,
  dpr: number,
): DockEdge {
  const snap = WINDOW_MORPH.edgeSnapThreshold * dpr
  const cornerGuard = WINDOW_MORPH.edgeCornerGuard * dpr
  const hyst = WINDOW_MORPH.edgeSwitchHysteresis * dpr
  const detach = WINDOW_MORPH.edgeDetachThreshold * dpr

  const dist: Record<DockEdge, number> = {
    top: Math.max(0, centerY - monitor.top),
    left: Math.max(0, centerX - monitor.left),
    right: Math.max(0, monitor.right - centerX),
  }

  const curDist = dist[currentEdge]
  const others: DockEdge[] = (['top', 'left', 'right'] as const).filter((e) => e !== currentEdge)

  // 找到当前距离最近的其他边
  const bestOther = dist[others[0]] <= dist[others[1]] ? others[0] : others[1]
  const bestOtherDist = dist[bestOther]

  // 1. 明显靠近目标边且已经离开当前边角落保护带
  if (bestOtherDist <= snap && curDist >= cornerGuard && bestOtherDist + hyst < curDist) {
    return bestOther
  }

  // 2. 拖离当前边较远时，自动吸附到最近的支持边（保留滞回防抖）
  if (curDist >= detach && bestOtherDist + hyst < curDist) {
    return bestOther
  }

  return currentEdge
}

/** 计算控制中心窗口（460×560）在当前停靠边下的弹出物理坐标 */
export function computeControlCenterPosition(
  edge: DockEdge,
  capsulePos: { x: number; y: number },
  mode: DynamicIslandMode,
  monitor: MonitorBounds,
  dpr: number,
): { x: number; y: number } {
  const canvas = canvasSizeForEdge(edge)
  const capsuleW = Math.round(canvas.w * dpr)
  const capsuleH = Math.round(canvas.h * dpr)
  const panelW = Math.round(WINDOW_MORPH.controlCenterW * dpr)
  const panelH = Math.round(WINDOW_MORPH.controlCenterH * dpr)
  const edgePx = Math.round(WINDOW_MORPH.edgePadding * dpr)
  const maxX = Math.max(monitor.left + edgePx, monitor.right - panelW - edgePx)
  const maxY = Math.max(monitor.top + edgePx, monitor.bottom - panelH - edgePx)

  if (edge === 'left') {
    // 以 compact 侧边胶囊右缘为锚点，防止 hover-actions 收起后出现空洞
    const compactRect = hitRectForMode('compact', 'left')
    const desiredX =
      capsulePos.x + Math.round((compactRect.x + compactRect.w + WINDOW_MORPH.controlCenterGap) * dpr)
    const centerY = capsulePos.y + Math.round(capsuleH / 2)
    return {
      x: clamp(desiredX, monitor.left + edgePx, maxX),
      y: clamp(centerY - Math.round(panelH / 2), monitor.top + edgePx, maxY),
    }
  }

  if (edge === 'right') {
    const compactRect = hitRectForMode('compact', 'right')
    const desiredX =
      capsulePos.x + Math.round((compactRect.x - WINDOW_MORPH.controlCenterGap) * dpr) - panelW
    const centerY = capsulePos.y + Math.round(capsuleH / 2)
    return {
      x: clamp(desiredX, monitor.left + edgePx, maxX),
      y: clamp(centerY - Math.round(panelH / 2), monitor.top + edgePx, maxY),
    }
  }

  // top：保持原有胶囊正下方弹出逻辑
  const rect = hitRectForMode(mode === 'idle' ? 'compact' : mode, 'top')
  const anchorBottomLogical = rect.y + rect.h + WINDOW_MORPH.controlCenterGap
  const desiredY = capsulePos.y + Math.round(anchorBottomLogical * dpr)
  const centerX = capsulePos.x + Math.round(capsuleW / 2)
  return {
    x: clamp(centerX - Math.round(panelW / 2), monitor.left + edgePx, maxX),
    y: clamp(desiredY, monitor.top, maxY),
  }
}
