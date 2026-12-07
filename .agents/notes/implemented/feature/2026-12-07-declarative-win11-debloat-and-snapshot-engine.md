# Agent Note: Declarative Win11 Debloat & Snapshot Rollback Engine

Status: implemented

## Problem

PonyClean 当前的资源治理聚焦于“事后清理”（`cleaner` 磁盘垃圾清理、`memory` 工作集整理、`monitor` 进程终止）与表层自启（`startup` 仅覆盖 `HKCU\Run` 与启动文件夹）。在 Windows 11 日常运行中，大量持续消耗内存、CPU 与后台带宽的源头——包括系统/锁屏/设置页广告与推荐、诊断遥测任务、Copilot/Recall/`WSAIFabricSvc` AI 服务、预装 UWP 应用、第三方计划任务与非核心后台服务——目前完全未覆盖。

社区成熟方案（如 `Raphire/Win11Debloat`、`ChrisTitusTech/winutil`）多以 PowerShell 脚本形态分发，若直接内置或调用 `.ps1` 脚本，会带来杀毒软件误报、黑盒不可观测、难以单元测试以及破坏 `pony_core` 纯 Rust 可审计架构的风险。

## Decision

在 `crates/pony_core/src/` 下新建纯 Rust 声明式系统瘦身引擎 `debloat/`，并将前端 `StartupPanel` 升级为统一的「瘦身」面板（`OptimizePanel`），详细设计见 `docs/design/V2-REDESIGN-BLUEPRINT.md` 与 `04_SPECS/SPEC-038-Win11-Debloat-And-Resource-Governance.md`：

1. **声明式规则清单与三级风险分级（延续 `docs/DESIGN.md` ADR-004 心智）**
   - 所有瘦身规则以静态强类型结构定义（ID、分类、风险等级、目标说明、副作用提示、检测/应用/还原契约）。
   - **Safe（🟢 安全减负）**：锁屏/开始菜单/资源管理器/设置页广告与推荐、Edge 侧边栏与推荐、Widgets 资讯流、开始菜单 Bing 搜索等纯注册表开关，零系统依赖风险。
   - **Confirm（🟡 进阶释放）**：停用 Copilot / Recall / `WSAIFabricSvc`、关闭 `DiagTrack` 等遥测服务与计划任务、关闭 Xbox Game Bar、卸载白名单预装 UWP、管理第三方计划任务与非核心后台服务。
   - **Forbidden（🔴 系统红线）**：永久屏蔽 Windows Defender、Windows Update 核心安全服务、防火墙、Store 基础框架、网络/音频/输入法等核心组件，代码层拒绝注册与操作。
2. **全量操作前快照与一键回滚**
   - 任何注册表写入、服务启动类型变更、计划任务启停前，必须先读取系统原值（含键是否存在、原值类型/数据、服务原 `StartType`），持久化至 `%LOCALAPPDATA%\PonyClean\debloat_snapshots.json`。
   - 支持单条规则独立还原与按批次快照一键回滚；UWP 卸载记录 `PackageFamilyName` 并提供 Store/Winget 恢复指引。
3. **按需 UAC 提权通道**
   - 主程序与桌面组件保持普通用户权限运行（日常监控与 `HKCU` 级去广告免 UAC）；仅当用户批量执行涉及 `HKLM`、SCM 服务、计划任务或系统级 UWP 的变更时，拉起单次提权执行子进程（带显式 JSON 事务清单与校验），执行完毕即退出。
4. **Windows 更新后配置漂移检测**
   - 利用桌面组件常驻优势，按周期或启动时静默核对用户已启用的瘦身规则状态；若检测到 Windows 累积更新将规则重置，在「瘦身」入口展示轻量角标并提供一键重新应用。

## Alternatives considered

1. **直接内嵌并调用 `Win11Debloat.ps1` / `winutil` PowerShell 脚本**：开发最快，但极易触发 Defender/SmartScreen 拦截，无法做细粒度操作前快照与单元测试，且与 `pony_core` 零外部脚本依赖的架构约束冲突；落选。
2. **让主程序默认以管理员权限（`requireAdministrator`）常驻运行**：可省去按需提权通道，但会引发每次开机 UAC 弹窗、UIPI 拖放隔离问题，并大幅扩大主进程与 WebView2 的攻击面；落选。
3. **仅扩展注册表去广告，不纳入计划任务、服务与 UWP**：覆盖面过窄，无法真正治理 Win11 后台常驻资源占用，与用户“更好管理 Windows 系统资源”的核心目标存在差距；落选。

## Consequences

### Acceptance & Verification

- `pony_core::debloat` 零 Tauri 依赖，具备纯内存/mock 注册表与快照回滚单元测试，覆盖“不存在键→写入→还原后删除”、“存在键→修改→还原原值”、重复应用幂等性。
- 任意受支持规则执行前必须先落盘快照，快照写入失败则中止变更；所有 Safe/Confirm 规则均可实测检测当前状态、应用生效并完整回滚。
- 非管理员状态下 `HKCU` 级规则可直接执行，涉及 `HKLM`/SCM/Task Scheduler 的批次能通过单次 UAC 提权事务完成并准确回传逐项结果。
- 漂移检测能识别被外部改回默认值的已启用规则并触发 UI 角标提示。

### Known Risks & Mitigations

- **Windows 11 大版本更新导致注册表键值或服务名失效**：缓解：规则清单内置最小/最大 OS Build 适用范围，检测阶段对未知或已废弃路径静默跳过并标记“当前系统不适用”，不强行写入。
- **激进清理导致特定用户依赖功能受影响（如 Xbox 手柄或商店应用）**：缓解：所有涉及组件卸载或服务停用的规则强制归入 Confirm 级，默认不勾选，展示清晰副作用说明并保留一键还原入口。
