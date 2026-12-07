# SPEC-037: Phase 1 —— 灵动岛 4 态与 Win11 Fluent 2 控制中心重构

- 阶段：Phase 1（视觉与交互底座）
- 状态：Draft
- 关联蓝图：`docs/design/V2-REDESIGN-BLUEPRINT.md`
- 关联 ADR：`.agents/notes/proposed/architecture/2026-12-07-dynamic-island-and-fluent2-dual-renderer.md`

## 1. 背景与目标

当前顶边双窗口（`capsule` + `island`）受限于 `SetWindowRgn` 与旧版 SWCA Acrylic：展开面板宽度仅 `315px` 且被迫方角、胶囊与贴边条无原生阴影、面板 `5s` 自动收起易打断操作。

本阶段目标是在不破坏现有核心业务（监控/清理/自启/设置）的前提下，完成窗口壳层与交互形态重构：
1. 将顶边 `capsule` 升级为纯透明画布内的 **4 态弹簧灵动岛**（零 `SetWindowRgn`、零 GDI 锯齿、自带 CSS 柔和阴影与悬停快捷操作）；
2. 将展开面板升级为 **`460×560` Win11 原生 DWM 圆角 + Mica/Acrylic 控制中心**；
3. 将展开交互改为**失焦自动收起 + 图钉固定 + 全局快捷键唤起**，为后续 Phase 2–4 的瘦身面板与 AI 确认卡片提供宽裕、稳定的承载空间。

## 2. 范围与非目标

### 范围
- `src-tauri/src/commands/window/`：移除 `SetWindowRgn` / `CombineRgn` / `CS_DROPSHADOW` 兼容代码；新增 Win11 原生 `DWMWA_WINDOW_CORNER_PREFERENCE` 与 `DWMWA_SYSTEMBACKDROP_TYPE` 应用逻辑；重写 `capsule` 透明画布的 `WM_NCHITTEST` 内容矩形命中检测。
- `src-tauri/src/main.rs` & `tauri.conf.json`：调整窗口默认几何尺寸，注册全局快捷键插件（默认 `Alt+Shift+P`，可配置）。
- `frontend/src/lib/windowMorphConfig.ts` & `frontend/src/composables/useWindowMorph.ts`：重构为 4 态灵动岛状态机与控制中心显隐/图钉控制器。
- `frontend/src/components/CapsuleWindow.vue`、`IslandWindow.vue`（重命名或演进为 `ControlCenter.vue`）、`TitleBar.vue`：适配 4 态灵动岛、460px 控制中心布局、香槟金状态氛围光与图钉按钮。
- `crates/pony_core/src/cleaner/`（`PonyConfig`）：新增快捷键、默认材质（`acrylic` / `mica_alt`）与灵动岛静默超时配置字段（向后兼容旧 `config.json`）。

### 非目标
- 不在本阶段新增 Win11 瘦身规则、GPU/磁盘 I/O 采集或 AI 模块（分别由 SPEC-038 / 039 / 040 承接）。
- 不在本阶段实现桌面底层贴片模式（保留配置扩展口，聚焦把顶边灵动岛 + Fluent 2 控制中心打磨到极致）。

## 3. 灵动岛 4 态与控制中心交互设计

### 3.1 顶边灵动岛（`capsule`，固定画布 `420×72` 逻辑像素）

画布水平居中贴工作区顶边（支持沿顶边横向拖动并持久化偏移），四周保留 `12–16px` 透明边距用于 CSS 柔和阴影，内容矩形由前端上报给 Rust 用于 `WM_NCHITTEST` 穿透。

| 状态 | 视觉尺寸（逻辑 px） | 触发条件 | 展示内容与交互 |
|---|---|---|---|
| `idle`（静默微胶囊） | `112 × 24` | 无操作超过 `idle_collapse_sec`（默认 12s）且无扫描/告警 | 极简深色微胶囊 + 状态呼吸点 + 精简 CPU/MEM 指示 |
| `compact`（常驻态） | `184 × 34` | 初始态、鼠标移出快捷条、或活动后恢复 | CPU / MEM 数值 + 3px 网速呼吸分隔线 + 香槟金边框微光 |
| `hover-actions`（悬停快捷态） | `284 × 42` | 鼠标悬停在 `idle`/`compact` 超过 `180ms` | 左侧保留实时 CPU/MEM；右侧弹簧展开两个图标按钮：**一键整理内存**（点击后就地显示释放 MB 反馈）+ **展开控制中心** |
| `live-alert`（事件浮出态） | `348 × 46` | 收到后端高负载告警、空间告急或漂移事件 | 左侧异常色光晕（琥珀/珊瑚红）+ 事件图标与简短摘要；右侧直出 **定位/处理** 与 **忽略** 按钮；`8s` 无交互自动回退 |

### 3.2 Win11 Fluent 2 控制中心（`460 × 560` 逻辑像素）

- **定位**：位于灵动岛当前中心正下方，间隔 `8px`（水平钳制在当前显示器工作区内，不溢出左右边界）。
- **视觉材质**：
  - Win11 Build ≥ 22621：原生 `DWMWCP_ROUND`（圆角）+ `DWMSBT_TRANSIENTWINDOW`（Acrylic）或 `DWMSBT_TABBEDWINDOW`（Mica Alt）+ 系统原生柔和阴影；前端内容层仅叠轻薄暗色遮罩与香槟金环境光，不重复加硬边框。
  - Win10 降级：保留无边框透明窗 + CSS `12px` 圆角与半透明深炭色背景。
- **收起与锁定**：
  - 取消 `5s` 无操作自动收起。
  - 窗口失焦（点击桌面或其他应用）且未开启图钉锁定时自动收起；点击侧栏/顶部图钉按钮后保持置顶常驻；按 `Esc` 或全局快捷键 `Alt+Shift+P` 随时切换显隐。

## 4. 技术实现要点

1. **Rust 侧命中检测简化**：`set_capsule_hit_rect(x, y, w, h)` 接收当前灵动岛逻辑内容矩形，按窗口 DPI 转为物理像素存入窗口属性；`WM_NCHITTEST` 命中矩形返回 `HTCLIENT`，其余区域返回 `HTTRANSPARENT`（不再调用 `SetWindowRgn`）。
2. **DWM 属性封装**：在 `src-tauri/src/commands/window/dwm.rs` 封装 `apply_fluent2_backdrop(hwnd, mode)` 与系统版本号探测，统一处理 Win11 22H2+、Win11 21H2（仅圆角 + SWCA 兜底）与 Win10 三档兼容。
3. **前端状态机收敛**：`useWindowMorph.ts` 去除所有 `morphInFlight` / `transitioning` / `350ms` 并集定时器逻辑；状态切换仅驱动响应式 `islandMode` 并同步上报命中矩形。

## 5. 验收标准与测试计划

- **视觉与 DPI**：100% / 125% / 150% / 200% DPI 下，灵动岛 4 态圆角平滑无锯齿、阴影无裁切、透明区点击 100% 穿透至下层应用；控制中心在 Win11 下呈现原生圆角与柔和阴影。
- **交互**：悬停 180ms 展开快捷条并可直接完成内存整理；控制中心失焦自动收起、图钉锁定后不收起、`Alt+Shift+P` 在全屏/普通窗口下均可正常呼出与隐藏。
- **工程门禁**：`cargo fmt --check`、`cargo clippy -p pony_core -p pony_clean`、`cargo test -p pony_core`、`npx vue-tsc --noEmit`、`npm run build` 全部通过；旧 `SetWindowRgn` 相关死代码清除干净。
