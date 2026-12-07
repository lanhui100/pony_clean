# Agent Note: Dynamic Island & Win11 Fluent 2 Dual-Layer Renderer

Status: implemented

## Problem

PonyClean 当前的悬浮交互采用双窗口（`capsule` + `island`）+ 旧版 SWCA Acrylic + GDI `SetWindowRgn` + `CS_DROPSHADOW` 组合。历史演进（见 `docs/DESIGN.md` ADR-009、`04_SPECS/SPEC-029-VisualPolish.md` 及 `.agents/notes/implemented/bug-fix/2026-10-07-capsule-remove-native-shadow.md`）暴露了该路线的结构性天花板：

1. **Win32 窗级毛玻璃与 CSS 动态形变互斥**：SWCA / DWM backdrop 作用于整个 HWND，为裁出胶囊与贴边条轮廓而引入 `SetWindowRgn` 后，DWM 降级为 1-bit GDI 硬裁剪，导致原生抗锯齿圆角失效、阴影毛刺与残影（迫使 `island` 妥协为方角、`capsule`/`bar` 在 v0.5.2 彻底关闭原生阴影）。
2. **展开空间过窄且交互偏“瞬态通知”**：当前 `island` 宽度仅 `315px`（扣除 `42px` 侧栏后内容区仅 `273px`），且 `5s` 无操作自动收起，无法舒适承载 GPU/磁盘 I/O、Win11 系统瘦身开关与 AI 确认卡片。
3. **顶边交互缺少“微操作”层**：`10px` 贴边细条需悬停 `500ms` 才展开胶囊，日常释放内存或处理飙高进程仍需点开完整面板。

## Decision

采用**双层差异化渲染架构**，将“顶边灵动岛（高弹性形态）”与“展开控制中心（Win11 Fluent 2 原生质感）”在渲染管线上彻底解耦，对应细化设计见 `docs/design/V2-REDESIGN-BLUEPRINT.md` 与 `04_SPECS/SPEC-037-DynamicIsland-Fluent2-Shell.md`：

1. **顶边灵动岛窗口（`capsule`）—— 纯透明 WebView2 + CSS 弹簧形变**
   - 移除 `capsule` 窗口上的 SWCA Acrylic 与全部 `SetWindowRgn` 裁剪逻辑。
   - 使用固定尺寸的透明无边框画布（如逻辑 `420×72`，含 `12–16px` 阴影安全边距），非内容区域仅通过 `WM_NCHITTEST` 返回 `HTTRANSPARENT` 穿透点击。
   - 所有形态（`idle` 微胶囊 / `compact` 常驻态 / `hover-actions` 悬停快捷条 / `live-alert` 事件浮出条）完全由前端 CSS + `motion-v` 弹簧动画驱动，自带抗锯齿圆角与 CSS 柔和投影。
2. **控制中心窗口（`control-center`，替代原 `island`）—— Win11 原生 DWM 圆角 + Mica/Acrylic**
   - 彻底移除 `SetWindowRgn` 与旧版 SWCA，直接启用 Win11 原生 `DWMWA_WINDOW_CORNER_PREFERENCE = DWMWCP_ROUND` 与 `DWMWA_SYSTEMBACKDROP_TYPE`（Acrylic / Tabbed Mica Alt，Win10 优雅降级为高质感半透明深色层）。
   - 宽度扩展至 `460px`、高度 `560px`，定位在顶边灵动岛正下方留 `8px` 呼吸间距。
   - 交互从 `5s` 倒计时自动收起改为**失焦自动收起 + 顶部图钉固定**，并新增全局呼出快捷键（默认 `Alt+Shift+P`，可配置）。
3. **清理历史 Region 债务**
   - 在新渲染路径验证稳定后，移除 `src-tauri/src/commands/window/region.rs` 中的 `CombineRgn` / 并集过渡同步 / 延迟阴影刷新代码，待实施落地时同步归档被取代的旧 bug-fix ADR（如 `2026-09-04-bar-state-disables-native-shadow.md`、`2026-09-06-capsule-morph-shadow-by-form.md`、`2026-10-07-capsule-remove-native-shadow.md`）。

## Alternatives considered

1. **继续沿用 `SetWindowRgn` + SWCA，仅把 `island` 加宽到 460px**：仍无法恢复 Win11 原生抗锯齿圆角与柔和投影，也无法在胶囊态做横向伸展快捷条，技术债持续累积；落选。
2. **胶囊与控制中心全部改用 Win11 原生 `DWMWCP_ROUND` + 逐帧 `SetWindowPos` 改窗大小**：WebView2 在逐帧 resize 时会触发 DirectComposition 重建与重排，存在闪边、掉帧和输入抖动；落选。
3. **放弃 Tauri/WebView2，改用 WinUI 3 / DirectComposition `HostBackdropBrush` 手绘全套 UI**：可实现任意形变区域实时背景模糊，但会废弃现有 Vue 3 + shadcn-vue 前端资产并显著拉高研发与维护成本；落选。

## Consequences

### Acceptance & Verification

- 顶边灵动岛 4 态（`idle` / `compact` / `hover-actions` / `live-alert`）在 100%/125%/150%/200% DPI 下均无锯齿、无阴影残影、非内容区点击 100% 穿透。
- 控制中心在 Windows 11 22H2+ 呈现原生 DWM 圆角、原生柔和外阴影与原生 Acrylic/Mica 背景，宽度 `460px`，失焦收起与图钉锁定行为稳定，全局快捷键可随时唤起/收起。
- `SetWindowRgn` 与 `CS_DROPSHADOW` 兼容代码从窗口控制模块彻底移除，`cargo check`、`cargo clippy`、`vue-tsc --noEmit` 全绿。

### Known Risks & Mitigations

- **胶囊态无窗级实时背景模糊**：由于灵动岛改用纯透明 CSS 深色浮岛材质，胶囊背后不会产生实时桌面高斯模糊。缓解：采用高对比度深炭色渐变 + `1px` 内高光 + 香槟金状态微光（与 iOS/macOS 灵动岛实体视觉一致），反而在浅色/复杂壁纸下提升文字可读性。
- **Windows 10 兼容性**：`DWMWA_WINDOW_CORNER_PREFERENCE` 与 `DWMWA_SYSTEMBACKDROP_TYPE` 为 Win11 特性。缓解：启动时探测系统 Build 号，Win10 自动降级为 CSS 圆角 + 高透明深色卡片背景，不崩溃、无黑边。
