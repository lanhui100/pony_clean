# Agent Note: One-click scene presets (office / creator / gaming) & live computer health checkup (v1.2.0)

Status: implemented

## Problem

在 Phase 1（[2026-12-28-proactive-sentinel-and-consumer-ux.md](2026-12-28-proactive-sentinel-and-consumer-ux.md)）与 Phase 2（[2026-12-28-event-driven-llm-agent-and-revert.md](2026-12-28-event-driven-llm-agent-and-revert.md)）落地了本地哨兵、三档管家模式与事件驱动 LLM 主动诊断之后，面向普通用户的“日常预防与一键切场景”仍有两个体验缺口：

1. **不同使用场景需要手动改多处开关**：用户外出办公时想“省电 + 后台应用自动休眠 + 内存积极护航”，插电剪辑/开发时想“高性能 + 不随便后台降速”，玩游戏时想“高性能 + 彻底免打扰防掉帧”。普通用户不应该逐项去调电源计划、内存阈值和管家模式。
2. **缺少一眼直观的“电脑健康分”入口**：打开 AI 管家首页时，用户希望能第一时间看到当前电脑整体健不健康（0–100 分 + 一句话人话结论），需要时点一下直接把体检结果交给 AI 做针对性优化。

## Decision

作为“主动式 AI 桌面管家”演进的 Phase 3（v1.2.0），落地一键场景模式包与实时电脑健康体检：

1. **一键场景模式包（`ScenePreset`）**（`crates/pony_core/src/sentinel.rs`、`crates/pony_core/src/cleaner/mod.rs`、`src-tauri/src/commands/config.rs`、`src-tauri/src/main.rs`）：
   - 在 `sentinel.rs` 新增 `ScenePreset`（`OfficeSaver` 办公省电 / `CreatorPerf` 高性能创作 / `GamingDnd` 游戏免打扰）与纯函数 `apply_scene_preset_to_config(preset, &mut PonyConfig) -> PowerPlanKind`：
     - **办公省电（`office_saver`）**：管家切为 `AutoSafe`、开启全屏免打扰、内存守护 85%、启用自动后台节能（若规则为空自动填充常见高频应用 `WeChat.exe` / `msedge.exe` / `chrome.exe`）、电源计划切「节能」；
     - **高性能创作（`creator_perf`）**：管家切为 `NotifyOnly`（避免创作/渲染中途自动降速）、内存守护调高至 90% 且保护前台窗口、暂停后台自动省电、电源计划切「高性能」；
     - **游戏免打扰（`gaming_dnd`）**：管家切为 `Silent` + 开启全屏免打扰、暂停低阈值自动内存整理与后台省电（避免游戏掉帧）、电源计划切「高性能」。
   - `PonyConfig` 新增 `active_scene: Option<ScenePreset>`（带 `#[serde(default)]`）记录当前激活场景。
   - 新增 Tauri 命令 `apply_scene_preset(preset: ScenePreset)`：原子保存配置、向后台监控线程热同步 `UpdateMemoryGuard` / `UpdateAutoEco` / `UpdateAgentPolicy`，并尽力切换 Windows 电源计划（非 Windows 或方案未启用时不阻塞配置生效）。
   - 系统托盘右键菜单同步加入「场景：办公省电 / 高性能创作 / 游戏免打扰」快捷入口。

2. **零延迟电脑健康分体检（`HealthCheckup`）**（`crates/pony_core/src/sentinel.rs`、`crates/pony_core/src/monitor.rs`、`frontend/src/components/AiDrawer.vue`）：
   - 在 `sentinel.rs` 新增 `HealthCheckup`（`score: u8`、`grade: String`、`headline: String`、`tips: Vec<String>`）与纯函数 `compute_health_checkup(...)`：综合当前物理/提交内存压力、C 盘可用空间、持续发胖应用数与后台高负载状态，实时输出 0–100 健康分与最多 3 条普通人能懂的建议，挂载于 `SystemSummary.health_checkup`（带 `#[serde(default)]`）。
   - 在 `AiDrawer.vue` 顶部呈现极简「电脑健康分」卡片（分数 + 一句话结论 + 「让 AI 帮我优化」一键按钮），点击直接携带当前体检结论发起一次精准 AI 诊断。
   - 在 `SettingsPanel.vue` 顶部与 `AiDrawer.vue` 增加三选一场景快捷切换条，让普通用户零学习成本切换场景。

## Alternatives considered

1. **用后台定时扫描任务每周全盘扫描 C 盘来做体检**：全盘/目录扫描会产生持续磁盘 I/O 与风扇噪音，容易在用户刚离开电脑时引起卡顿与电量消耗。落选；健康分基于内存压力、C 盘余量、内存增长趋势与 CPU 负载的实时零开销计算，随时秒出、零额外磁盘压力。
2. **让用户自定义任意数量的场景配置 Profile**：增加 CRUD 管理界面和概念负担，与“普通用户去术语化”目标背道而驰。落选；聚焦最高频的 3 个一键场景（办公省电 / 高性能创作 / 游戏免打扰），进阶微调依然可在折叠的「高级自动化参数」中进行。

## Consequences

- **向后兼容**：`PonyConfig.active_scene` 与 `SystemSummary.health_checkup` 均带 `#[serde(default)]`，旧配置与旧快照完全兼容。
- **全三期规划圆满闭环**：Phase 1（本地哨兵 + 去术语化）→ Phase 2（事件驱动 LLM + 一键撤销 + 偏好学习）→ Phase 3（一键场景包 + 实时健康体检）形成完整的面向普通 Windows 用户的智能桌面管家体验。
