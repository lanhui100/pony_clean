# Agent Note: Dynamic Island live-alert sentinel closure & heavy startup footprint detector (v1.3.0)

Status: implemented

## Problem

`v1.0.0` ~ `v1.2.0` 已在 `pony_core::sentinel` 落地了 5 类本地零 Token 异常哨兵、三档管家自主权、事件驱动 LLM 诊断、场景预设与实时电脑体检，但存在两个面向普通用户的闭环缺口：

1. **桌面收起态缺少直达闭环**：绝大多数时间用户的灵动岛胶囊处于收起停靠状态，`CapsuleBar.vue` 与 `useWindowMorph.ts` 虽已具备 `live-alert` 浮出态（含红/橙微光、动态定位与 8 秒自动回退），却尚未接入 `useMonitor().activeAlert`，导致用户必须手动展开控制中心才能看到哨兵提醒并一键处理。
2. **开机自启常驻内存过重尚未纳入哨兵**：许多 Windows 笔记本开机后即使什么都不干，内存也被常驻自启软件吃掉 1.5 GB 以上；路线图规划的第 6 类本地哨兵（`HeavyStartupFootprint`）尚未接入。

## Decision

1. **灵动岛 `live-alert` 直连哨兵并支持 L1 原地执行**：
   - 在 `frontend/src/lib/windowMorphConfig.ts` 的 `LiveAlertPayload` 增加可选 `actionLabel?: string`，在 `CapsuleBar.vue` 的顶边与侧边 `live-alert` 按钮渲染动态动作文案（默认回退「定位」）。
   - 在 `CapsuleWindow.vue` 监听 `useMonitor().activeAlert`，按 `alert.id` 去重触发 `triggerLiveAlert(...)`；点击主按钮时，对 L1 安全可逆动作（`trim_memory` / `trim_app` / `enable_eco_mode` / `switch_power_plan`）直接在灵动岛原地执行并同步消除哨兵告警，无需展开控制中心；对 L2/跳转类动作（`open_space_clean` / `open_startup`）直接展开控制中心并切至对应标签页。点击关闭按钮同步调用 `dismiss_sentinel_alert`。
2. **新增第 6 类本地零 Token 哨兵（`SentinelKind::HeavyStartupFootprint`）**：
   - 在 `crates/pony_core/src/sentinel.rs` 新增 `SentinelKind::HeavyStartupFootprint` 与 `SentinelAction::OpenStartup`，`SentinelInput` 新增 `startup_resident_mb: f64` 与 `startup_top_apps: &'a [String]`；当已启用第三方自启项常驻物理内存合计 ≥ 1536 MB（1.5 GB）时，按 24 小时冷却期生成大白话提醒并引导前往「自启」页关闭不常用项（保持 L2 人工确认红线）。
   - 在 `crates/pony_core/src/monitor.rs` 引入轻量级 `StartupFootprintCache`（进程启动 90 秒后首次采集，此后每 6 小时至多刷新一次已启用第三方自启项可执行文件名），日常 2s/5s 轮询仅做纯内存 HashMap 匹配，零注册表/磁盘 I/O 开销。

## Alternatives considered

1. **仅通过 Windows 系统 Toast 通知提醒用户**：Toast 容易被系统勿扰吞没或混入杂乱通知中心，且无法像灵动岛一样直接原地执行 L1 内存释放/省电动作或精准跳转到应用内对应标签页。
2. **每个监控周期重新枚举注册表自启项**：每 2 秒读一次注册表与快捷方式会造成不必要的 I/O 与 CPU 开销；采用启动 90 秒后懒加载 + 6 小时 TTL 缓存，既能准确匹配开机后常驻的自启软件，又保持日常零开销。

## Consequences

- 普通用户在桌面使用其他软件时，一旦内存飙升、单应用发胖、后台偷跑 CPU 或开机自启常驻过重，顶部/侧边灵动岛会自动浮出人话提醒，点一下即可原地释放内存/切省电或直达自启/空间页。
- `SentinelAlert` 与 `SentinelAction` 新增变体均向后兼容，无破坏性配置变更。
- 验证方式：`bash .agents/skills/write-adr/verify-note.sh`、`cargo test -p pony_core --lib sentinel::tests`、`cargo test -p pony_core --lib monitor::tests`、`cargo clippy -p pony_core -p pony_ai` 及 GitHub Actions CI + Windows 安装包构建（UI 视觉与动画质感靠 review 与实机确认）。
