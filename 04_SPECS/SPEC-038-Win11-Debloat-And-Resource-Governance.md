# SPEC-038: Phase 2 —— Win11 声明式瘦身、快照回滚与深度自启治理

- 阶段：Phase 2（源头资源治理）
- 状态：Draft
- 关联蓝图：`docs/design/V2-REDESIGN-BLUEPRINT.md`
- 关联 ADR：`.agents/notes/proposed/feature/2026-12-07-declarative-win11-debloat-and-snapshot-engine.md`

## 1. 背景与目标

现有 `StartupPanel` 仅管理 `HKCU\Run` 与启动文件夹，未覆盖 Win11 广告/推荐、诊断遥测、AI 后台服务、预装 UWP、计划任务与非核心后台服务。本阶段在 `pony_core` 构建纯 Rust、全可逆的声明式瘦身引擎，并将原「启动项」Tab 升级为「瘦身」Tab（`OptimizePanel.vue`）。

## 2. 范围与非目标

### 范围
- `crates/pony_core/src/debloat/`（新建）：
  - `model.rs`：规则定义、风险等级（`Safe` / `Confirm` / `Forbidden`）、分类、当前状态与执行结果模型。
  - `catalog.rs`：声明式 Win11 瘦身规则清单（首版覆盖 25–35 条高频高收益规则）。
  - `registry.rs`：注册表状态检测、写入与原值还原（基于 `windows-rs` + trait 抽象支持内存 mock 单测）。
  - `services.rs`：基于现有 Win32 SCM 能力扩展服务 `StartType` 查询、禁用与恢复。
  - `tasks.rs`：Windows Task Scheduler 计划任务枚举、停用与恢复。
  - `appx.rs`：白名单预装 UWP 检测与卸载（仅针对当前用户或经提权移除，记录 `PackageFamilyName`）。
  - `snapshot.rs`：操作前原值采集、JSON 快照持久化（`%LOCALAPPDATA%\PonyClean\debloat_snapshots.json`）与单条/批次一键回滚。
  - `drift.rs`：已启用规则的状态漂移检测（识别 Windows 更新重置）。
- `crates/pony_core/src/startup/`：扩展枚举第三方计划任务与非核心第三方服务。
- `src-tauri/src/commands/debloat.rs` + 按需 UAC 提权执行器（`--elevated-tx <tx_file>` 子进程模式，单次事务执行完毕退出）。
- `frontend/src/views/OptimizePanel.vue`（替代 `StartupPanel.vue`）与 `SettingsPanel.vue` 新增“瘦身快照还原中心”。

### 非目标
- 不内嵌或执行外部 PowerShell `.ps1` 脚本。
- 绝不触碰 `Forbidden` 红线项（Windows Defender、Windows Update 核心安全服务、防火墙、Store 基础框架、音频/网络/输入法等核心系统组件）。

## 3. 首版声明式规则清单（分类与分级）

### 3.1 🟢 Safe 级（默认推荐，支持“一键去广告”）
- **系统与界面广告**：关闭锁屏界面提示与推荐、关闭开始菜单推广应用与建议、关闭“设置”首页 Microsoft 365 广告、关闭资源管理器 OneDrive/同步推广横幅、关闭 Windows 欢迎体验与“获取提示/技巧”通知。
- **搜索与资讯流**：关闭开始菜单 Bing 网络搜索集成、隐藏任务栏 Widgets（小组件/资讯流）并阻止后台拉取。
- **浏览器内置推广**：关闭 Microsoft Edge 侧边栏购物/推荐、关闭 Edge 启动增强与后台持续运行（通过官方 Policy 键）。

### 3.2 🟡 Confirm 级（默认不勾选，逐项展示影响说明）
- **AI 与游戏后台**：禁用 Microsoft Copilot、禁用 Windows Recall 快照服务、阻止 `WSAIFabricSvc` 自动启动、关闭 Xbox Game Bar 后台录制覆盖层。
- **诊断与遥测**：将遥测级别降至安全最低档、停用 `DiagTrack`（Connected User Experiences and Telemetry）与 `dmwappushservice`、停用系统遥测计划任务（如 `Consolidator` / `UsbCeip`）。
- **预装 UWP 白名单卸载**：提供精选安全可重装列表（如 Bing News、Bing Weather、Clipchamp、Solitaire、Microsoft Family、Teams 个人版等），卸载前标注可从 Microsoft Store 重装。

### 3.3 🔴 Forbidden 级（代码层硬拒绝）
- `WinDefend` / `WdNisSvc` / `SecurityHealthService` / `MpsSvc`（防火墙）/ `wuauserv` 永久禁用（仅允许 `cleaner` 临时停启清缓存）/ `CryptSvc` / `AppXSvc` / `ClipSVC` / `AudioSrv` / `Dhcp` / `Dnscache` 等关键系统服务与受保护注册表分支。

## 4. 快照、提权与漂移检测机制

1. **原子快照先行（Snapshot-Before-Write）**：
   - 任何写入前，引擎必须先采集所有待改目标的当前原值（注册表键是否原本存在、原 `REG_DWORD`/`REG_SZ` 值；服务原 `StartType`；计划任务原 `Enabled` 状态）。
   - 将快照写入 `%LOCALAPPDATA%\PonyClean\debloat_snapshots.json`（临时文件写完后原子 rename）；若快照落盘失败，**立即中止所有修改并返回错误**。
2. **按需单次 UAC 提权**：
   - 将用户勾选的规则按所需权限分为 `UserScope`（纯 `HKCU`，直接当前进程执行）与 `AdminScope`（`HKLM`/SCM/Task Scheduler）。
   - 仅当批次包含 `AdminScope` 项且当前非管理员时，将待执行事务写入受限临时文件并调用 `ShellExecuteW("runas", current_exe, "--elevated-tx <path>")` 拉起单次提权执行器；子进程校验规则均在编译期白名单内后执行，将逐项结果写回结果文件并退出。
3. **配置漂移检测**：
   - 应用启动 30 秒后及每 7 天静默运行一次 `check_drift()`，比对用户配置中 `desired_enabled_rule_ids` 与系统当前真实状态。
   - 若发现规则被系统更新改回默认（例如 Copilot 或锁屏广告重新出现），向前端发出 `debloat-drift-detected` 事件，在「瘦身」Tab 显示小圆点并支持一键重新应用。

## 5. UI 交互（`OptimizePanel.vue`）

- 顶部摘要条：显示“已生效瘦身 X 项 · 发现漂移 Y 项 · 快捷操作「一键去广告」与「快照回滚」”。
- 三个折叠/分段视图：**广告与遥测** / **AI 与预装组件** / **自启与后台（Run + 计划任务 + 第三方服务）**。
- 每条规则展示：名称、1 行大白话影响说明、风险徽章（🟢/🟡）、当前生效状态开关、以及是否需要管理员权限的盾牌小图标。

## 6. 验收标准与测试计划

- **单元测试（`cargo test -p pony_core`）**：
  - 内存 mock 注册表测试：验证“原键不存在→应用→还原后彻底删除原键”、“原键存在→修改→还原后恢复精确值”、重复应用幂等性。
  - 红线测试：验证 `Forbidden` 服务/键无法通过任何公开 API 被修改。
  - 快照损坏/写入失败时必须阻止实际变更。
- **真机 QA（Windows 11）**：
  - 非管理员启动主程序，执行 Safe 级 `HKCU` 规则无需 UAC 且生效；执行 Confirm 级服务/计划任务仅弹一次 UAC；执行后点击“撤销上次优化”验证所有状态准确复原。
