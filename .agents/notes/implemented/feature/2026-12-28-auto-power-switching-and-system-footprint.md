# Agent Note: AC/battery power telemetry, auto power-plan switching, C-drive system footprint & startup memory attribution

Status: implemented

## Problem

在完成 [2026-12-28-deep-windows-resource-manager.md](2026-12-28-deep-windows-resource-manager.md) 与 [2026-12-28-auto-ecoqos-memory-trend-and-self-trim.md](2026-12-28-auto-ecoqos-memory-trend-and-self-trim.md) 后，面向 Windows 笔记本的日常资源治理仍有三个高频痛点未打通：

1. **笔记本拔电/插电电源计划需要手动切换**：用户经常插电工作时切高性能或平衡，拔电外出忘切节能导致续航掉得快、发热高；监控面板也看不到当前电量与供电来源（交流电 / 电池）。
2. **C 盘“消失的空间”缺少系统大块头透视**：很多 Windows 笔记本 C 盘剩余空间紧张并非临时文件引起，而是 `C:\hiberfil.sys`（休眠文件常占 8–16 GB）、`C:\pagefile.sys`、`C:\swapfile.sys`、`C:\Windows.old`、`Delivery Optimization` 缓存与 `C:\Windows\WinSxS` 组件存储占用；空间页目前只展示普通垃圾与用户目录大文件，缺少只读的系统级空间透视。
3. **开机自启项与实际常驻内存割裂**：用户在 [StartupPanel.vue](../../../frontend/src/views/StartupPanel.vue) 开关自启项时，无法直观判断该自启软件当前在后台常驻占用了多少内存，难以优先关闭最吃内存的自启项。

## Decision

继续坚持“零子进程 Win32 FFI、只读透视零误删风险、配置向后兼容”的原则，落地三项联动能力：

1. **笔记本电源/电池遥测与插电/电池自动电源计划切换**（`crates/pony_core/src/process_ctrl.rs`、`crates/pony_core/src/cleaner/mod.rs`、`crates/pony_core/src/monitor.rs`）：
   - 在 `process_ctrl.rs` 新增 `PowerStatus`（`on_ac_power: Option<bool>`、`battery_pct: Option<u8>`、`is_charging: bool`、`has_battery: bool`）与 `get_power_status()`：Windows 下通过 `kernel32.dll` 原生 `GetSystemPowerStatus` 采集，非 Windows 平台返回未知默认态。
   - 新增持久化配置 `AutoPowerConfig`（挂载在 `PonyConfig.auto_power`，带 `#[serde(default)]`）：`enabled: bool`（默认 `false`，尊重用户既有电源策略，需主动开启）、`on_battery_plan: PowerPlanKind`（默认 `PowerSaver`）、`on_ac_plan: PowerPlanKind`（默认 `Balanced`）。
   - 新增纯逻辑状态机 `AutoPowerSwitcher`：集成进 `monitor::start_shared` 循环，仅当 `on_ac_power` 发生状态变化（或启用后首次识别到当前状态）时才触发 `set_power_plan`，绝不每周期重复写入；配置通过 `MonitorCommand::UpdateAutoPower` 热更新。
   - `SystemSummary` 新增 `power_status: PowerStatus`（`#[serde(default)]`），在 `MonitorPanel.vue` 电源计划条展示电量与插电/电池状态，在 `SettingsPanel.vue` 新增「插电/电池自动切换电源计划」配置卡片。

2. **C 盘系统级空间大块头只读透视**（`crates/pony_core/src/disk.rs`、`src-tauri/src/commands/disk.rs`、`src-tauri/src/main.rs`、`frontend/src/views/SpacePanel.vue`）：
   - 在 `disk.rs` 新增 `SystemFootprintItem`、`SystemFootprintSummary` 与 `inspect_system_footprint()`：
     - 对根目录系统单文件（`hiberfil.sys`、`pagefile.sys`、`swapfile.sys`）直接 `fs::metadata` 读取精确体积，毫秒级完成；
     - 对系统缓存/残留目录（`Windows.old`、`SoftwareDistribution\Download`、`DeliveryOptimization\Cache`、`WinSxS`）采用带单目录时间/条目预算上限（防大型 `WinSxS` 阻塞）的只读遍历统计，并附带清晰的中文说明与安全处置建议。
   - 新增 Tauri 命令 `get_system_footprint`（内部 `tokio::task::spawn_blocking`，永不阻塞 UI），在 `SpacePanel.vue` 磁盘卡片下方提供可展开/刷新的「系统大块头透视」面板，清晰展示各系统文件/目录占用及总计 GB。

3. **开机自启项关联实时常驻内存占用**（`frontend/src/views/StartupPanel.vue`）：
   - 接入 `useMonitor().processes`，按规范化可执行文件名（从 `exe_path` 提取 basename，兜底匹配 `name`）实时汇总该自启项当前在后台运行的总物理内存（MB），在每条自启项旁展示 `常驻 XXX MB` 徽章，并在标题栏汇总“已启用自启项当前常驻占用合计”，无需更改 `StartupItem` 后端契约即可实时更新。

## Alternatives considered

1. **默认开启插电/电池自动切换电源计划**：部分用户依赖 OEM 电源管家（如联想 Vantage / 华硕 Armoury Crate）或自定义电源方案，默认自动改写会造成冲突与困惑。落选；`AutoPowerConfig.enabled` 默认 `false`，用户开启后按所选方案自动切换。
2. **在系统大块头透视里直接提供删除 `hiberfil.sys` / `pagefile.sys` 按钮**：禁用分页文件在 90%+ 高内存笔记本上极易引发 OOM 崩溃；强制清理 `WinSxS` 或 `hiberfil.sys` 需管理员命令且改变系统休眠行为。落选；首期严格做只读体积透视与处置建议，守住“绝不破坏系统稳定性”的红线。
3. **在后端 `list_startup_items` 中一次性查询进程内存写入 `StartupItem`**：只反映打开页面瞬间的静态值，后续内存变化不会更新，且耦合了 `startup` 与 `monitor` 模块。落选；前端直接复用已存在的 `useMonitor().processes` 实时聚合，零额外 IPC 且天然实时刷新。

## Consequences

- **向后兼容**：`PonyConfig.auto_power` 与 `SystemSummary.power_status` 均带 `#[serde(default)]`，旧配置与旧快照零破坏。
- **跨平台可测**：`AutoPowerSwitcher`（状态跃迁、禁用不触发、配置热更新）与 `inspect_system_footprint_in(root)`（构造临时模拟根目录验证文件/目录统计与排序）均为纯确定性单元测试，在 Linux 与 Windows CI 均可运行。
- **AI 感知同步增强**：`build_system_snapshot_json` 同步暴露 `power_status`，AI 可结合是否插电与电池电量给出更贴合笔记本场景的功耗与内存建议。
