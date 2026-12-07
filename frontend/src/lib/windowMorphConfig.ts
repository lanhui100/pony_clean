/**
 * 灵动岛 4 态与 Win11 Fluent 2 控制中心窗口配置（SPEC-037）。
 *
 * 双层差异化渲染架构：
 * - `capsule`（顶边灵动岛）：固定逻辑画布 `420×72`（含四周 CSS 投影安全边距），
 *   纯透明 WebView2 + `motion-v` 弹簧动画驱动 4 态形变；前端实时上报逻辑命中矩形给 Rust
 *   `set_capsule_hit_rect`，透明区由 `WM_NCHITTEST` 返回 `HTTRANSPARENT` 100% 穿透点击。
 * - `island`（控制中心）：固定逻辑尺寸 `460×560`，Win11 原生 DWM 圆角 + Acrylic/Mica Alt，
 *   失焦自动收起 + 顶部图钉锁定 + `Esc` 收起。
 *
 * 注意：尺寸常量必须与 `src-tauri/tauri.conf.json` 及 `src-tauri/src/commands/window/mod.rs` 保持唯一一致。
 */
export type DynamicIslandMode = 'idle' | 'compact' | 'hover-actions' | 'live-alert'

export interface HitRect {
  x: number
  y: number
  w: number
  h: number
}

export interface LiveAlertPayload {
  id?: string
  level: 'warning' | 'critical' | 'info'
  title: string
  detail?: string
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
  /** 灵动岛内容顶边距（逻辑 px，留出顶部微光及底部投影安全区） */
  capsuleTopOffset: 8,
  /** 控制中心相对灵动岛底部的垂直呼吸间距（逻辑 px） */
  controlCenterGap: 8,
  /** 水平钳制距屏幕左右边界的最小留白（逻辑 px） */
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
} as const

/** 灵动岛 4 态视觉尺寸（逻辑 px，严格对应 SPEC-037 §3.1） */
export const ISLAND_MODE_SIZE: Record<DynamicIslandMode, { w: number; h: number }> = {
  idle: { w: 112, h: 24 },
  compact: { w: 184, h: 34 },
  'hover-actions': { w: 284, h: 42 },
  'live-alert': { w: 348, h: 46 },
}

/**
 * 计算指定灵动岛形态在 `420×72` 透明画布内的内容命中矩形（CSS 逻辑 px）。
 * 所有形态均在画布中水平居中、顶部保持 `capsuleTopOffset` 呼吸间距。
 */
export function hitRectForMode(mode: DynamicIslandMode): HitRect {
  const { w, h } = ISLAND_MODE_SIZE[mode]
  return {
    x: Math.round((WINDOW_MORPH.capsuleCanvasW - w) / 2),
    y: WINDOW_MORPH.capsuleTopOffset,
    w,
    h,
  }
}
