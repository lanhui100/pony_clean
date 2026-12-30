# Changelog

本项目的所有显著变更都会记录在此文件。
格式基于 [Keep a Changelog](https://keepachangelog.com/zh-CN/1.1.0/)，版本遵循[语义化版本](https://semver.org/lang/zh-CN/)。
条目类型：`Added` / `Changed` / `Fixed` / `Removed` / `Security`（中文描述）。

## [Unreleased]

<!-- 合并新变更后在此按类型追加条目：- Added: / - Changed: / - Fixed: / - Removed: / - Security:（中文描述） -->

- Changed: 自动更新源改为 MinIO 首选（`https://s3.ponyjob.top/pony-clean/latest.json`）+ GitHub 兜底；发布流水线按「草稿 → 校验 → 镜像 MinIO → 公开 latest」顺序执行（先镜像再公开，避免清单滞后误判已是最新）

## [1.3.0] - 2026-12-29

<!-- 合并新变更后在此按类型追加条目：- Added: / - Changed: / - Fixed: / - Removed: / - Security:（中文描述） -->

- Added: 灵动岛主动管家浮出闭环（`CapsuleWindow.vue` + `CapsuleBar.vue`）—— 桌面收起态自动监听本地哨兵告警并平滑浮出人话提醒（含动态操作按钮），支持在灵动岛上原地一键执行 L1 内存释放/定向瘦身/后台省电/切电源计划，或一键直达「空间」/「自启」标签页
- Added: 第 6 类本地零 Token 哨兵：开机自启常驻内存过重巡检（`SentinelKind::HeavyStartupFootprint` + `StartupExeCache`）—— 启动 90 秒后懒加载第三方自启列表（6 小时缓存，零日常 I/O 开销），当已启用自启项后台常驻合计 ≥ 1.5 GB 时按 24 小时冷却期给出温和提醒并一键直达「自启」页管理

## [1.2.0] - 2026-12-29

<!-- 合并新变更后在此按类型追加条目：- Added: / - Changed: / - Fixed: / - Removed: / - Security:（中文描述） -->

- Added: 一键使用场景预设（`pony_core::sentinel::ScenePreset` + `apply_scene_preset`）—— 在 AI 管家顶部与系统托盘右键菜单提供「办公省电」「高性能创作」「游戏免打扰」三种场景一键切换，联动配置电源计划、内存守护阈值与管家自主模式并持久化生效
- Added: 零延迟实时电脑体检（`pony_core::sentinel::HealthCheckup`）—— 基于内存压力、CPU 负载、C 盘余量、内存增长趋势与活跃异常实时计算 0–100 健康分、一句大白话结论与行动提示，在 AI 管家顶部直观展示并支持一键「AI 优化」

## [1.1.0] - 2026-12-29

<!-- 合并新变更后在此按类型追加条目：- Added: / - Changed: / - Fixed: / - Removed: / - Security:（中文描述） -->

- Added: 事件驱动 LLM 主动诊断与每日配额门控（`ai_diagnose_alert` + `pony_core::sentinel::DailyLlmBudget`）—— 哨兵捕获新的未自动处理异常且已配置大模型时，自动按事件 ID 去重并在每日主动配额（默认 10 次/天）内唤醒 AI 生成普通人能懂的根因解释与可执行行动单，同时在 AI 管家动态卡片提供手动「AI 诊断」入口
- Added: 哨兵自动护航动作一键撤销（`revert_sentinel_action`）—— 在 AI 管家「近期管家动态」中对已自动执行的后台省电与低电节能切换提供「撤销」按钮，一键恢复正常调度或平衡电源计划
- Added: AI 管家新增 2 个 L1 偏好学习原语（`add_agent_ignore_app`、`enable_auto_eco_for_app`），支持用自然语言让管家记住免打扰应用或将指定软件加入后台自动省电规则并实时热生效
- Fixed: 修复 `pony_core::sentinel::is_fullscreen_or_busy` 在 Windows CI `clippy -D warnings` 下的范围模式告警（`2..=4`）

## [1.0.0] - 2026-12-29

<!-- 合并新变更后在此按类型追加条目：- Added: / - Changed: / - Fixed: / - Removed: / - Security:（中文描述） -->

- Added: 本地零 Token 异常哨兵与三档管家自主权引擎（`pony_core::sentinel`）—— 持续监测持续高内存、单应用内存持续发胖、后台进程高 CPU 发热、拔电低电高性能与 C 盘空间告急 5 类真实痛点；内置 Windows 原生 `SHQueryUserNotificationState` 全屏游戏/会议免打扰与分事件冷却防抖；在默认「省心自动托管」模式下自动执行后台省电降温与低电切节能等 L1 安全动作并保留最近 20 条管家动态
- Added: 监控页顶部「管家主动提醒横幅」与 AI 管家首页「近期管家动态」时间线 —— 以普通人一眼能懂的中文结论呈现异常，支持「一键处理」「暂时忽略」与「别管它」（自动持久化写入免打扰名单）
- Changed: 设置页与监控页全面去术语化与渐进式披露 —— 设置页首屏推出「电脑管家模式」三选一卡片（省心自动托管 / 仅提醒我 / 静默勿扰 + 全屏免打扰），将内存守护、后台省电、电源自动切换与免打扰名单等细节参数收进默认折叠的「高级自动化参数」区块；监控页弱化技术术语，AI 快捷指令升级为日常口语

## [0.9.0] - 2026-12-29

<!-- 合并新变更后在此按类型追加条目：- Added: / - Changed: / - Fixed: / - Removed: / - Security:（中文描述） -->

- Added: 笔记本供电/电池遥测与插电/电池自动切换电源计划（`pony_core::process_ctrl::PowerStatus` / `AutoPowerSwitcher`）—— Windows 原生 `GetSystemPowerStatus` 零子进程采集交流电/电池状态与电量，监控页展示电量与供电徽章，设置页支持配置拔电/插电自动切换目标电源计划并热生效，AI 系统快照同步感知电源状态
- Added: C 盘系统大块头只读透视（`pony_core::disk::inspect_system_footprint` + `get_system_footprint`）—— 在空间页新增可折叠「系统大块头透视（C 盘）」卡片，带预算上限只读统计 `hiberfil.sys`、`pagefile.sys`、`swapfile.sys`、`Windows.old`、`WinSxS`、`SoftwareDistribution\Download` 与传递优化缓存占用并附安全处置建议
- Added: 开机自启项关联实时常驻内存占用（`StartupPanel.vue`）—— 自动匹配每个第三方自启项当前在后台运行的总物理内存，展示单条 `常驻 XXX MB` 徽章与已启用自启项总常驻内存合计

## [0.8.0] - 2026-12-28

<!-- 合并新变更后在此按类型追加条目：- Added: / - Changed: / - Fixed: / - Removed: / - Security:（中文描述） -->

- Added: 自动后台节能引擎（Auto EcoQoS，`pony_core::process_ctrl::AutoEcoEngine`）—— 支持在设置页配置受控应用与后台延迟（默认 30 秒，含常见应用一键预设），切到后台自动开启 Windows 能效模式降耗降温、切回前台立即恢复正常调度，监控页同步展示运行状态与高亮标识
- Added: 进程私有提交内存（Private Bytes）与应用级内存增长趋势追踪（`AppMemoryTrendTracker`）—— Windows 下对 Top 25 高内存进程采集 `PrivateUsage` 并在监控悬浮提示中区分工作集与私有提交内存；滑动 10 分钟窗口识别持续上涨的应用并在列表中标出 `+XXXM↑` 增长徽章
- Added: 工具自身轻量化优化 —— 控制中心收起时自动降频采样（2s → 5s），静默超过 60 秒后对自身执行温和工作集裁剪（`trim_self_working_set`），显著降低常驻物理内存占用
- Added: 托盘右键快捷控制菜单 —— 无需展开窗口即可一键释放内存、快速切换 Windows 电源计划（节能 / 平衡 / 高性能）或开关自动内存守护
- Added: AI 操作员新增 3 个 L1 安全可逆原语（`trim_app_memory`、`set_process_efficiency_mode`、`set_power_plan`），并在系统快照上下文注入 `memory_trends` 与 `auto_eco` 状态

## [0.7.0] - 2026-12-28

<!-- 合并新变更后在此按类型追加条目：- Added: / - Changed: / - Fixed: / - Removed: / - Security:（中文描述） -->

- Added: 深度内存诊断与自动内存守护（`pony_core::memory`）—— 新增物理内存 / 提交内存（Commit Charge）/ 系统缓存 / 内核分页与非分页池分解与四级压力状态；后台新增 `AutoMemoryGuard` 状态机（连续超阈值且超出冷却期自动释放闲置工作集，自动排除前台活动窗口并支持白名单），设置页新增完整守护参数配置并支持热更新
- Added: Windows CPU 调度与电源计划管理（`pony_core::process_ctrl`）—— 支持单进程及按应用组定向释放内存、开启 Windows 能效模式（EcoQoS `ProcessPowerThrottling` + 优先级调节）、核心系统进程防误杀守卫，以及监控页一键切换 Windows 电源计划（节能 / 平衡 / 高性能）
- Added: 监控页新增「按应用聚合 / 按进程展开」视图切换（默认按内存降序聚合 Chrome/Edge/VSCode 等多进程总占用），并增强 AI 操作员 `get_system_snapshot` 的内存分解与 Top 内存应用聚合上下文
- Added: 多分区磁盘容量总览与清理目标扩充 —— `SystemSummary` 与空间面板新增全部本地固定分区（C/D/E 等）容量与 SSD/HDD 介质展示；内置安全清理新增 DirectX / NVIDIA DX & GL / AMD 着色器缓存、Windows Minidump 与 `uv` 缓存 6 项目标

## [0.6.4] - 2026-12-16

<!-- 合并新变更后在此按类型追加条目：- Added: / - Changed: / - Fixed: / - Removed: / - Security:（中文描述） -->

- Added: 悬浮胶囊与控制中心支持顶边 / 左边 / 右边三边贴边 —— 新增左右侧边竖向 4 态胶囊（`360×140` 动态画布、等高无抖动悬停展开与水平网速呼吸发丝线）、2D 自由拖拽自动吸附切边（含角落保护与迟滞防抖）、控制中心按停靠边自适应弹出方向、`set_capsule_bounds` 原子窗口几何与跨进程穿透同步，以及设置页一键贴边切换

## [0.6.3] - 2026-12-07

<!-- 合并新变更后在此按类型追加条目：- Added: / - Changed: / - Fixed: / - Removed: / - Security:（中文描述） -->

- Fixed: 顶边灵动岛胶囊两侧透明画布阻挡下层其他应用与桌面鼠标点击 —— 由 `WM_NCHITTEST` 同线程穿透改用 `capsule-clickthrough` 光标监听线程 + `set_ignore_cursor_events` 动态跨进程穿透（含 6px 离开滞回防丢 `mouseleave`、拖动/左键防脱手与穿透态不抢占下层拖动守卫）

## [0.6.2] - 2026-12-07

<!-- 合并新变更后在此按类型追加条目：- Added: / - Changed: / - Fixed: / - Removed: / - Security:（中文描述） -->

- Added: 本地全量 Debug 日志与 AI 审计落盘（`%LOCALAPPDATA%\PonyClean\logs\app.log` 与 `ai_audit.jsonl`，单文件 5 MB 自动轮转保留 3 份，严格禁止记录明文 API Key），并在设置页新增「打开日志目录」一键入口
- Changed: 产品升级为 AI 优先体验 —— 移除「启用 AI 助手」卡片开关，将 AI 管家升级为控制中心左侧第 1 个常驻主 Tab（默认首页全宽面板），AI 图标由 `Sparkles` 统一升级为极简 `Orbit`

## [0.6.1] - 2026-12-07

<!-- 合并新变更后在此按类型追加条目：- Added: / - Changed: / - Fixed: / - Removed: / - Security:（中文描述） -->

- Fixed: Win11 瘦身规则写入 `HKCU\Software\Policies\*` 时因权限不足报 `拒绝访问 (os error 5)` —— 将涉及 `Software\Policies\` 的规则统一归入管理员作用域（按需走单次 UAC 提权）并补充回归单测锁定该不变量
- Fixed: 控制中心四角出现白色圆角漏边 —— 移除前端 `12px` 圆角与 Win11 原生 `DWMWCP_ROUND`（8px）错位叠加，先启用 `DWMWA_USE_IMMERSIVE_DARK_MODE` 再叠低透明暗色遮罩，呈现更通透的深色毛玻璃面板
- Changed: 顶边灵动岛胶囊全面去除硬线框（改用无边框 + 极弱自然顶部反光边），一键加速图标升级为 `Zap`
- Changed: 控制中心全部面板（状态与加速、系统净化、空间清理、设置、AI 抽屉）按消费级极简原则重构，去除工程化术语与网格线框，突出单主动作与折叠高级选项

## [0.6.0] - 2026-12-07

<!-- 合并新变更后在此按类型追加条目：- Added: / - Changed: / - Fixed: / - Removed: / - Security:（中文描述） -->

- Added: Win11 声明式瘦身与快照回滚引擎（`pony_core::debloat`）—— 内置 30 条 Safe/Confirm 规则（去广告/推荐、遥测、Copilot/Recall/`WSAIFabricSvc`、白名单预装 UWP），支持 Snapshot-Before-Write 原子回滚、按需单次 UAC 提权（`--elevated-tx`）与更新后配置漂移检测，并将「启动项」Tab 升级为统一「瘦身」面板
- Added: 监控增强 —— 新增 GPU 占用率、系统与进程级磁盘 I/O 差分采样、30 点环形趋势历史、纯 SVG 迷你波形图（`SparklineChart`）与告警防抖状态机
- Added: 受控执行型 AI 副驾（`crates/pony_ai`，默认关闭）—— 支持 OpenAI Responses / OpenAI Chat / Anthropic Messages 三线协议与 8 套 Provider 预设、多 Profile 管理、`/models` 拉取与手输、Tool Calling 探测、DPAPI 加密密钥存储、出站强脱敏，以及 L0 只读探针 + L1/L2 用户确认门禁（含 120s 过期/防重放/TOCTOU 校验与一键撤销）+ L3 高危硬拦截
- Changed: 顶边灵动岛与 Win11 Fluent 2 双层差异化渲染重构 —— 彻底移除 `SetWindowRgn` / `CombineRgn` / `CS_DROPSHADOW` 历史债务，顶边升级为 `420×72` 纯透明 4 态弹簧灵动岛（`idle`/`compact`/`hover-actions`/`live-alert`），展开控制中心升级为 `460×560` Win11 原生 DWM 圆角 + Acrylic/Mica Alt 面板（失焦收起 + 图钉锁定 + `Esc` 收起）

## [0.5.2] - 2026-10-07

- Changed: 彻底移除桌面胶囊态与贴边进度条态的原生 DWM 阴影（方案 A）—— 消除 GDI 阶梯区域导致的粗糙毛刺与非对称黑边，贴边进度条与屏幕边缘绝对平齐贴合，根除形态切换残影与跳变


## [0.5.1] - 2026-09-11

<!-- 合并新变更后在此按类型追加条目：- Added: / - Changed: / - Fixed: / - Removed: / - Security:（中文描述） -->

- Fixed: 贴边进度条态阴影未适配 —— DWM 按细条 Region 投出的下沿/侧边投影呈污迹状；方向化阴影策略：影子跟随目标形态（pill 开 / bar 关），收起过渡起点即关、展开过渡保持开（island 进入/拖动 lift 暗示依赖过渡期有影），`set_island_expanded` 显式开影（类样式多窗共享的安全论证见决策记录）
- Fixed: 胶囊缩放到贴边进度条时阴影不贴合 —— morph 过渡期曾用 pill∪bar 并集 Region 投影（阶梯轮廓）而 CSS 为单圆角矩形连续插值，中间帧恒错位；收起起点即关影（过渡期影子=目标形态），展开/island/拖动路径零回归；附带 `SetWindowRgn` 失败分支补 early-return（旧 Region 配新阴影撕裂）

## [0.5.0] - 2026-09-04

<!-- 合并新变更后在此按类型追加条目：- Added: / - Changed: / - Fixed: / - Removed: / - Security:（中文描述） -->

- Fixed: 胶囊打开面板后不再自动收缩为贴边进度条 —— hover/岛内标志在窗口显隐切换时收不到 mouseleave 而永久 stuck，收缩计时被无限重排；改为在展开/收起过渡点主动复位标志，失焦时兜底结束拖动，收缩/展开加日志可观测
- Changed: 中央网络指示由 6px 柱状改为 3px 发丝分隔线（状态色即分隔线色，兼作 CPU/MEM 分隔）；长度按总速率对数映射动态伸缩、明暗随活跃度呼吸，tooltip 在线时追加 ↓/↑ 实时速率

## [0.4.2] - 2026-08-26

<!-- 合并新变更后在此按类型追加条目：- Added: / - Changed: / - Fixed: / - Removed: / - Security:（中文描述） -->

- Changed: 胶囊/贴边条中央网络指示由圆点改为竖向指示条（总宽 6px、左右浅边线兼作 CPU/MEM 分隔边界，胶囊内 20px 居中 / 贴边条通高），按网络状态着色（检测中显示中性条保证分隔可见）

## [0.4.1] - 2026-08-26

<!-- 合并新变更后在此按类型追加条目：- Added: / - Changed: / - Fixed: / - Removed: / - Security:（中文描述） -->

- Fixed: 贴边进度条右侧灰黑阴影残留 —— 形态切换缩小 Region 后 DWM 未按新轮廓重投影 CS_DROPSHADOW，旧胶囊形态投影持续滞留（高 DPI 屏尤其明显）；Region 应用后改用 `SetWindowPos(SWP_FRAMECHANGED)` 强制框架重算触发重投影（island 高度切换路径同步修复）
- Fixed: 胶囊态长方形阴影残留 —— island 面板收起隐藏后其方角 Region 投影滞留屏幕；`island.hide()` 后新增 `refresh_window_shadow` 命令强制 DWM 重投影清除残影
- Changed: 胶囊态网络状态点改为沿胶囊中线垂直居中（原顶缘内侧定位废弃），与贴边条形态的点位语义统一
- Fixed: 空间分析扫描数目失真 —— 大文件上限截断失效（保留的是先遍历项而非最大项）、结果非全局降序致「仅展示最大的 20 个」失真、「已扫描 N 个文件」进度欠账最多 199（不足 200 个文件的目录全程停在 0）；改为 Top-K 堆收集 + 结束一次性发送全量降序结果 + Done 前补发精确进度终值
- Fixed: 空间分析漏扫隐藏目录 —— jwalk 遍历默认跳过名字以「.」开头的条目（跨平台名字判定），.rustup/.cargo/.bun/.gradle 等开发缓存目录被整棵静默排除在大文件与目录占用之外，前端显示数目系统性偏少；显式关闭该默认行为，扫描覆盖与磁盘真实内容一致（真机交叉验证：≥100MB 大文件从 78 → 97 个）

## [0.4.0] - 2026-08-24

<!-- 合并新变更后在此按类型追加条目：- Added: / - Changed: / - Fixed: / - Removed: / - Security:（中文描述） -->

- Added: 网络监控 —— 胶囊/贴边条与屏幕顶边连接处中央新增网络状态点状指示器（联通绿 / 断联红 / 状况差黄，配色与现有三族一致），监控页头部 CPU/MEM 下方新增 ↓/↑ 实时网速行；后端 TCP 443 多端点并行探测 + 双向滞回防抖 + 全网卡吞吐采样（逐周期刷新接口列表，支持 VPN 建立/网卡热插拔）
- Fixed: 清理进行中禁用「一键清理」按钮防止并发重入，并去除同一页面重复的 loading 指示

## [0.3.5] - 2026-08-22

<!-- 合并新变更后在此按类型追加条目：- Added: / - Changed: / - Fixed: / - Removed: / - Security:（中文描述） -->

- Fixed: 更新安装重试期回落到滞后更新清单时被误判为「已是最新版本」——已确认存在新版本时改为按次失败继续重试，耗尽后如实提示失败原因
- Changed: 更新请求增加显式超时（检查 15 秒 / 下载 10 分钟），网络黑洞时不再无限停留在「准备中…」；下载进度行精简为仅进度条 + 百分比，去除重复 spinner
- Removed: CNB 发版平台与备用更新端点 —— 发版与更新源收敛为 GitHub 单平台（ADR-013），删除 `.cnb.yml` 流水线与遗留清单文件；存量 v0.2.0 及更早客户端需手动到 GitHub Releases 升级一次

## [0.3.4] - 2026-08-22

<!-- 合并新变更后在此按类型追加条目：- Added: / - Changed: / - Fixed: / - Removed: / - Security:（中文描述） -->

- Changed: 高级清理区交互优化 —— 点击组名（如「系统重置备份」）改为折叠/展开该组文件明细，默认全部收起；全选只由组行勾选框承担；组行增加折叠箭头与条目数指示
- Changed: 清理主操作按钮紧凑化 —— 「一键清理」「清空回收站」降为 h-7 紧凑尺寸（11px 字号），「清空回收站」由描边实底改为 ghost 悬浮显底，降低结果卡片中的视觉压迫
- Fixed: 贴边条屏幕边缘透明缺口 —— 贴边侧两角改方角、远端两角半圆（CSS + 原生 Region 同步），修复全圆角贴边留下的漏缝
- Fixed: 胶囊⇄贴边条 morph 动画中间帧被旧轮廓啃角 —— 过渡期立即应用两形态 Region 并集，动画结束后再切目标形态精确 Region

## [0.3.3] - 2026-08-22

<!-- 合并新变更后在此按类型追加条目：- Added: / - Changed: / - Fixed: / - Removed: / - Security:（中文描述） -->

- Changed: 设置页更新操作改图标按钮 —— 「立即安装」文字按钮改为与「检查更新」刷新按钮同款式的图标按钮（Download 图标，下载中切换旋转指示），视觉与交互统一
- Fixed: 更新包下载失败自动重试 —— 最多 3 次尝试、线性退避，每次尝试重新选择更新源端点，缓解直连 GitHub 下载地址的瞬时网络阻断（`error sending request`）
- Fixed: 更新失败提示中文化 —— 网络类错误映射为可读中文说明，原始错误保留一键复制

## [0.3.2] - 2026-08-22

<!-- 合并新变更后在此按类型追加条目：- Added: / - Changed: / - Fixed: / - Removed: / - Security:（中文描述） -->

- Fixed: 开发工具缓存统计失真 — npm/pip/cargo/gradle 五个缓存目标启用聚合模式，整目录统计体积并生成单个清理项、删除时整体移除，不再受单目标 5 万文件上限截断（修复「npm 缓存恒定 800+MB 且数值不变」）
- Changed: 清理分类维度重构 — 旧混合「缓存」分类拆分为「浏览器缓存」（Chrome/Edge/Firefox/IE 磁盘缓存）与「系统缓存」（Windows 更新下载、旧驱动备份、UWP/资源管理器缓存等），消除一级与高级区同名分类数值不一致
- Changed: 高级清理区改为按具体清理目标分组展示（如「旧驱动备份」「系统临时文件」），不再复用一级分类名；`CleanItem` 新增 `label` 字段贯通前后端，自定义规则支持选择新分类
- Changed: 应用图标资源全套重新生成（icon.ico 与各尺寸 PNG、MSIX 资源、托盘图同步更新）

## [0.3.1] - 2026-08-22

<!-- 合并新变更后在此按类型追加条目：- Added: / - Changed: / - Fixed: / - Removed: / - Security:（中文描述） -->

- Added: 设置页「软件更新」区块显示当前版本号（`getVersion()` 读取，随发版自动更新）
- Fixed: 托盘图标模糊 — 新增 DPI 对齐的专用托盘图（16/20/24/32px 预渲染，编译期嵌入），按主屏缩放比例选择最优尺寸，替代大图 GDI 缩小

## [0.3.0] - 2026-08-21

<!-- 合并新变更后在此按类型追加条目：- Added: / - Changed: / - Fixed: / - Removed: / - Security:（中文描述） -->

- Changed: 应用图标全面改版 — 米白色圆角背景 + 马头 logo 居中构图，全套 Tauri 图标重新生成（icon.ico 七尺寸 + 各尺寸 PNG + MSIX 资源），托盘与桌面图标同步更新
- Added: 应用自动重启能力 — 集成 tauri-plugin-process（Rust 插件注册 + `process:allow-restart` 权限 + 前端 `@tauri-apps/plugin-process`），更新安装后自动重启生效
- Fixed: dev 启动失败两处根因 — 残留 vite 进程占用 5183 端口；`relaunch` 误从 `@tauri-apps/api/process` 导入（Tauri 2 中已迁移至独立插件）

## [0.2.1] - 2026-08-21

<!-- 合并新变更后在此按类型追加条目：- Added: / - Changed: / - Fixed: / - Removed: / - Security:（中文描述） -->

- Added: 自动更新源增加 GitHub（主）+ CNB（备）双源冗余 — `tauri.conf.json` endpoints 新增 `https://github.com/lanhui100/pony_clean/releases/latest/download/latest.json`
- Changed: 构建流水线生成 updater 清单 `latest.json`（双架构签名 + GitHub Release 下载 URL）并随 Release 上传，使 GitHub 自动更新链路闭环

## [0.2.0] - 2026-08-21

<!-- 合并新变更后在此按类型追加条目：- Added: / - Changed: / - Fixed: / - Removed: / - Security:（中文描述） -->

- Added: 应用图标设计 — 抽象简笔马头（黑色线条 + 红色马鬃 + 点状眼睛）+ 米白底色，与 pony-agent 同系列；全套 Tauri 图标规格（icon.ico 多尺寸 + 各尺寸 PNG）已导出并集成（桌面图标 + 托盘图标）
- Added: GitHub Actions 构建流水线（`.github/workflows/build-installers.yml`）— windows-latest 原生构建 x64 + MSVC 交叉编译 arm64 NSIS 安装包，推 tag 自动创建 GitHub Release（与 CNB 方案 A 互为备份）
- Changed: 全部错误提示统一为 Toast 显示（带一键复制原始错误）— 覆盖启动项加载失败、进程加载失败、垃圾扫描失败、空间分析失败、删除大文件失败、清空回收站失败、设置保存失败、软件更新失败；内联错误文本移除（保留轻量占位），成功/信息状态维持内联
- Changed: 清空回收站结果改用统一 Toast 显示（错误提示带一键复制原始错误按钮），替代原内联文本
- Changed: 发版文档更新 — VERSIONING.md 新增「双平台发版」（GitHub + CNB 并行构建、tag 指向/版本守卫/签名密钥/tag 冲突注意事项），RELEASE_CHECKLIST.md 增加双平台构建验证步骤，RELEASE_BUILD.md 新增 §5.7 GitHub 发版流程
- Changed: 监控面板进程列表支持固定（暂停刷新，便于稳定终止进程，kill 成功后自动恢复）
- Changed: 统一操作反馈 toast — 公共组件（fixed 定位不随滚动、毛玻璃背景、错误可一键复制），监控/空间/启动三处面板统一
- Fixed: 监控面板 CPU 列排序三角换行（补 whitespace-nowrap）

## [0.1.2] - 2026-08-19

<!-- 合并新变更后在此按类型追加条目：- Added: / - Changed: / - Fixed: / - Removed: / - Security:（中文描述） -->

- Added: Windows NSIS 安装程序支持简体中文（安装界面语言选择器，默认随系统语言显示）
- Added: 代码签名初期方案 — 自签名证书生成 + exe 签名脚本（`scripts/sign/`），解决 Issue #7 浏览器/SmartScreen 警告；README 增加下载安装指引（解除文件锁定）
- Added: 应用内自动更新 — tauri-plugin-updater（设置面板检查更新，被动静默安装，x64/ARM64 双架构支持），更新源基于 CNB Release + git raw 固定清单

## [0.1.1] - 2026-08-19

- Added: 版本管理体系建设 — bump/check 脚本（`scripts/bump-version.mjs` / `scripts/check-version.mjs`）、CHANGELOG、CI 版本一致性校验、docs/VERSIONING.md
- Added: CNB 流水线交叉编译 Windows 安装包（NSIS `.exe`，推 tag 自动构建发布）+ docs/RELEASE_BUILD.md 方案文档
- Added: 双架构构建 — x64 + ARM64（Windows on ARM）安装包一并产出并上传 Release 附件
- Fixed: 关闭开机启动项报 invalid args — StartupItem 可选字段加 serde(default) 容错反序列化；错误信息中文化 + 一键复制原始错误

## [0.1.0] - 2026-08-15

- Added: 初始版本 — 进程监控报警、C盘安全扫描与分级清理、内存整理（EmptyWorkingSet）
- Added: 灵动岛悬浮 UI（胶囊/贴边进度条双形态、SWCA Acrylic 毛玻璃）
- Added: 托盘图标、系统通知、开机自启、设置面板（告警阈值配置）
- Added: 一键清理 Safe 级、删除前进程占用检查、Windows Update 缓存清理、大文件/目录占用合并扫描、target 并行扫描
- Added: 70+ 单元测试与集成测试、CI（fmt/clippy/doc/test）
