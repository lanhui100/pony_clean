# PonyClean v2 产品与架构重构蓝图

> **文档定位**：本蓝图汇总 PonyClean 从“极简清理与监控小工具（v0.5.x）”升级为“Windows 11 轻量化资源管家桌面组件（v2）”的整体产品设计、视觉交互体系、模块边界、安全模型与分阶段落地路线。
>
> **关联决策记录（Proposed ADRs）**：
> - 视觉与窗口渲染：`.agents/notes/proposed/architecture/2026-12-07-dynamic-island-and-fluent2-dual-renderer.md`
> - Win11 声明式瘦身与快照：`.agents/notes/proposed/feature/2026-12-07-declarative-win11-debloat-and-snapshot-engine.md`
> - 受控执行型 AI 副驾：`.agents/notes/proposed/architecture/2026-12-07-bounded-hitl-ai-operator-architecture.md`

## 1. 产品定位升级

PonyClean v2 的核心闭环从两段式（监控 + 事后清理）升级为三段式：

1. **实时感知（看得见）**：以顶边灵动岛常驻桌面，提供 CPU / 内存 / GPU / 磁盘 I/O / 网络的微可视化与状态氛围光；异常负载或配置漂移时主动浮出。
2. **即时止血（刹得住）**：悬停灵动岛 1 秒释放内存或定位飙高进程；展开 460px Win11 Fluent 2 控制中心完成精细清理、空间分析与进程管理。
3. **源头瘦身（关得掉）**：引入纯 Rust 声明式 Win11 瘦身引擎，治理系统广告、诊断遥测、AI 后台服务、预装 UWP、计划任务与非核心服务，全量支持操作前快照回滚与 Windows 更新漂移检测；并可选接入受控执行型 AI 操作员（支持多 Provider 预设/自定义网关与模型选择），通过自然语言编排跨模块治理任务。

## 2. 信息架构（保持 4 Tab 极简）

延续左侧 42px 极简导航栏，不新增冗余顶层入口，对 4 个 Tab 做职责升级：

| Tab | 视图组件 | 核心职责 |
|---|---|---|
| **资源** | `MonitorPanel.vue` | CPU / MEM / GPU / 磁盘 I/O / NET 总览（含迷你波形图）、异常进程高亮、Kill、一键工作集整理、AI 快速诊断入口 |
| **空间** | `SpacePanel.vue` | 沿用现有三合一流程（安全垃圾清理 + 大文件 Top-K + 目录占用分析）+ 陌生目录 AI 风险研判 |
| **瘦身** | `OptimizePanel.vue`（升级原 `StartupPanel.vue`） | 统一承接三大分组：① 自启/计划任务/非核心服务 ② Win11 广告与遥测 ③ AI 后台与白名单预装 UWP；内置预设、快照回滚与更新漂移提示 |
| **设置** | `SettingsPanel.vue` | 灵动岛行为与全局快捷键、告警阈值、自定义清理规则、瘦身快照还原中心、**AI 模型接入（Provider 预设/自定义网关、多 Profile、`/models` 拉取与手动选择、DPAPI 加密 Key、测试连接与脱敏预览）**、软件更新 |

## 3. 视觉与交互体系：灵动岛交互 × Win11 Fluent 2 质感

采用**双层差异化渲染**，彻底结束 `SetWindowRgn` 与旧版 SWCA 带来的方角/阴影/锯齿历史债务：

- **顶边灵动岛窗口（`capsule`）**：
  - 固定尺寸纯透明无边框画布（逻辑 `420×72`，含阴影安全边距），仅通过 `WM_NCHITTEST` 实现非内容区点击穿透；移除 SWCA 与 `SetWindowRgn`。
  - 使用高对比度深炭黑基底 + `1px` 内高光 + 香槟金状态呼吸光（正常香槟暖白 / 偏高琥珀 / 告警珊瑚红），通过 CSS + `motion-v` 驱动 **4 态弹簧形变**：
    1. `idle`（静默微胶囊，`112×24`）
    2. `compact`（常驻状态胶囊，`184×34`，CPU/MEM + 网速发丝线）
    3. `hover-actions`（悬停快捷条，`284×42`，直出一键释放内存 / 打开控制中心）
    4. `live-alert`（事件浮出条，`348×46`，异常进程 / 空间告急 / 更新漂移主动提示与快操）
- **控制中心窗口（`control-center`，替代原 `island`）**：
  - 尺寸扩展为 **`460×560`**，位于灵动岛正下方留 `8px` 间距。
  - 直接启用 Win11 原生 `DWMWA_WINDOW_CORNER_PREFERENCE = DWMWCP_ROUND` 与 `DWMWA_SYSTEMBACKDROP_TYPE`（Acrylic / Tabbed Mica Alt），获得原生抗锯齿圆角、原生柔和外阴影与 Fluent 2 毛玻璃（Win10 优雅降级）。
  - 交互改为**点击灵动岛或全局快捷键（默认 `Alt+Shift+P`）呼出，失焦自动收起 + 右上角图钉锁定**，取消 `5s` 倒计时自动收起。

## 4. 目标模块架构

```text
frontend/src/                      (Vue 3.5 + TypeScript + shadcn-vue + motion-v)
  ├── components/
  │     ├── CapsuleWindow.vue      (4 态纯透明 CSS 弹簧灵动岛)
  │     ├── ControlCenter.vue      (460px Win11 Fluent 2 控制中心 + 图钉/快捷键)
  │     ├── SparklineChart.vue     (轻量 SVG 实时迷你波形图)
  │     ├── AiDrawer.vue           (AI 对话抽屉 + 顶部快速切换 Provider/Model)
  │     └── AiActionPlanCard.vue   (AI 行动计划预览、逐项勾选、确认与撤销卡片)
  ├── views/
  │     ├── MonitorPanel.vue       (CPU/MEM/GPU/DiskIO/NET + 进程治理)
  │     ├── SpacePanel.vue         (垃圾清理 + 大文件 + 目录占用)
  │     ├── OptimizePanel.vue      (自启/服务/计划任务 + Win11 瘦身 + 快照/漂移)
  │     └── SettingsPanel.vue      (形态/快捷键/Provider 与 Model 管理/快照中心/更新)
  └── types/ipc.ts                 (前后端共享 IPC 类型唯一真源)
        ▼  Tauri 2 IPC (invoke / emit / listen)
src-tauri/src/                     (Tauri 2 薄壳 + Win11 DWM 窗口管理 + 按需 UAC 调度)
  └── commands/
        ├── window/                (DWM 原生圆角/Backdrop + 灵动岛 WM_NCHITTEST)
        ├── monitor.rs             (进程 + GPU + Disk I/O + 网络)
        ├── cleaner.rs / disk.rs   (空间清理与分析)
        ├── debloat.rs             (瘦身规则检测/应用/回滚/漂移 + 单次提权桥接)
        ├── ai.rs                  (Provider/Model 拉取与探测 + 会话/计划审批桥接)
        └── config.rs              (统一配置读写 + DPAPI 密钥存储)
        ▼  单向 Rust crate 依赖
crates/
  ├── pony_core/                   (纯本地核心库，零 Tauri / 零网络 / 零 LLM 依赖)
  │     ├── cleaner/               (安全路径防线 + 并行扫描 + 审计日志)
  │     ├── disk.rs                (大文件 Top-K + 目录占用)
  │     ├── monitor.rs / netmon.rs (进程/CPU/MEM/GPU/DiskIO/网络采集)
  │     ├── memory.rs              (EmptyWorkingSet 内存整理)
  │     ├── startup/               (Run 键 + 启动文件夹 + 计划任务 + 第三方服务)
  │     └── debloat/               (声明式 Win11 规则表 + 注册表/SCM/Task/Appx + 快照回滚)
  └── pony_ai/                     (可选 AI 编排库，默认关闭)
        ├── provider.rs            (多 Provider 预设/自定义网关、/models 拉取、连通性探测)
        ├── client.rs              (OpenAI (Responses / Chat Completions) 与 Anthropic Messages 协议调度)
        ├── redact.rs              (出站强脱敏：用户名/命令行参数/敏感路径隔离)
        ├── policy.rs              (L0/L1-L2/L3 策略门禁 + TOCTOU 二次校验)
        └── planner.rs             (多步 L0 只读排查 → 结构化 ActionPlan 生成)
```

## 5. 安全与权限模型总览

1. **三层安全分级贯穿全产品**：`cleaner`、`debloat` 与 `pony_ai` 统一遵循 `Safe (🟢)` / `Confirm (🟡)` / `Forbidden (🔴)` 三级契约。
2. **默认低权限，按需单次提权**：主窗口与日常监控、内存整理、`HKCU` 级去广告均以普通用户权限运行；仅在执行 `HKLM`/SCM 服务/计划任务/系统级 UWP 变更时触发一次集中 UAC 提权事务。
3. **写操作双保险**：所有系统配置修改必须**先落盘回滚快照**，快照失败则中止；所有 AI 编排的写动作必须经过 **Rust 策略门禁 → 有效期 120s 的 `ActionPlan` → 前端用户显式确认 → TOCTOU 二次核验** 才能执行，物理不存在任意 Shell/PowerShell 执行工具。

## 6. 分阶段实施路线与 Spec 索引

| 阶段 | 目标与交付物 | 对应 Spec | 依赖关系 |
|---|---|---|---|
| **Phase 1** | **桌面壳层与视觉重构**：纯透明 4 态灵动岛 + 460px Win11 原生 DWM 圆角/Acrylic 控制中心 + 全局快捷键与图钉交互 + 清理旧 `SetWindowRgn` 债务 | `04_SPECS/SPEC-037-DynamicIsland-Fluent2-Shell.md` | 无前置依赖，优先建立新容器 |
| **Phase 2** | **Win11 声明式瘦身与深度资源治理**：`pony_core::debloat` 规则引擎 + 全量快照回滚 + 计划任务/非核心服务 + 按需 UAC 提权 + `OptimizePanel` + 更新漂移检测 | `04_SPECS/SPEC-038-Win11-Debloat-And-Resource-Governance.md` | 依赖 Phase 1 提供的 460px 宽容器 |
| **Phase 3** | **资源监控增强与灵动岛联动**：补齐 GPU 占用与磁盘 I/O 热点采集 + 轻量 SVG Sparkline 波形图 + 异常负载/更新漂移触发灵动岛 `live-alert` 浮出 | `04_SPECS/SPEC-039-Monitor-GPU-DiskIO-Upgrade.md` | 依赖 Phase 1 灵动岛 4 态与 Phase 2 漂移信号 |
| **Phase 4** | **受控执行型 AI 操作员**：新建 `crates/pony_ai` + 多 Provider/Model 配置与探测 + L0/L1-L2/L3 策略门禁 + 出站脱敏 + ActionPlan 确认卡片与 TOCTOU 校验 + 一键撤销 | `04_SPECS/SPEC-040-Bounded-AI-Operator.md` | 依赖 Phase 2/3 全部确定性动作原语就绪 |
