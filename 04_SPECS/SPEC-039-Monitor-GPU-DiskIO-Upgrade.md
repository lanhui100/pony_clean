# SPEC-039: Phase 3 —— 资源监控增强（GPU / 磁盘 I/O / 波形图）与灵动岛联动

- 阶段：Phase 3（观测补齐与动态感知）
- 状态：Draft
- 关联蓝图：`docs/design/V2-REDESIGN-BLUEPRINT.md`
- 关联 Spec：`04_SPECS/SPEC-037-DynamicIsland-Fluent2-Shell.md`、`04_SPECS/SPEC-038-Win11-Debloat-And-Resource-Governance.md`

## 1. 背景与目标

当前 `monitor.rs` 与 `MonitorPanel.vue` 仅采集 CPU、内存与网络吞吐，无法帮助用户定位**显卡占用飙高（GPU）**或**磁盘读写卡死（Disk I/O）**问题；同时监控面板缺乏趋势可视化，异常告警也仅停留在系统托盘通知，未能发挥 Phase 1 灵动岛 `live-alert` 的即时交互价值。

本阶段目标：
1. 在 `pony_core::monitor` 中以低开销原生方式补齐 **GPU 总占用** 与 **系统/进程级磁盘 I/O 吞吐**；
2. 在 `MonitorPanel.vue` 中引入轻量级 SVG 实时迷你波形图（Sparkline，零重型图表库依赖）；
3. 打通监控阈值告警、磁盘空间告急与 Phase 2 配置漂移事件到灵动岛 `live-alert` 的联动闭环。

## 2. 范围与非目标

### 范围
- `crates/pony_core/src/monitor.rs`（或拆分子模块 `gpu.rs` / `disk_io.rs`）：
  - 基于 Windows PDH（Performance Data Helper）或 DXGI/Adapter 查询采集 GPU 3D/Compute 引擎总占用率（无独显或虚拟机环境优雅返回 `None`，不报错）。
  - 采集系统总磁盘读写速率（B/s）及进程级 `disk_read_bps` / `disk_write_bps`（基于 `sysinfo::Process::disk_usage()`，按采样周期差分计算）。
  - 在共享快照中维护最近 30 个采样点的环形历史缓冲区（`RingBuffer<30>`），供前端打开面板时即刻渲染趋势波形，无需等待空白积累。
- `frontend/src/types/ipc.ts` & `frontend/src/composables/useMonitor.ts`：同步扩展 `SystemSummary` 与 `ProcessInfo` 类型。
- `frontend/src/components/SparklineChart.vue`：纯 SVG 轻量波形图组件（支持平滑路径、渐变填充、香槟金/琥珀/珊瑚三态着色）。
- `frontend/src/views/MonitorPanel.vue`：顶部升级为 2×2 紧凑指标卡片（CPU / MEM / GPU / Disk I/O + 底部网速行），进程列表新增按“磁盘 I/O”排序列。
- `frontend/src/components/CapsuleWindow.vue`：接入异常负载告警与 `debloat-drift-detected` 漂移事件，驱动 `live-alert` 状态浮出与防抖冷却。

### 非目标
- 不引入 ECharts / Chart.js 等重型图表库（保持前端包体轻量与 WebView 低内存占用）。
- 不做游戏内 FPS 叠加层或硬件传感器温度/风扇转速驱动级读取（避免引入内核驱动风险与杀软拦截）。

## 3. 性能与防抖约束

1. **低开销红线**：新增 GPU 与磁盘 I/O 采集后，监控后台线程自身 CPU 占用必须保持在 `< 1.0%`；控制中心收起时保持 `3s` 轮询，展开时 `2s` 轮询；PDH 计数器句柄复用，禁止每周期重建查询。
2. **灵动岛告警防抖（防骚扰）**：
   - 同一进程连续超出 CPU/内存阈值 `3` 个采样周期（约 6–9 秒）才触发 `live-alert`，过滤瞬时编译/启动毛刺。
   - 用户点击“忽略”后，该进程在本次会话或 `30 分钟` 内不再重复弹出 `live-alert`。
   - 检测到全屏独占应用（如游戏/全屏演示）运行时，自动静默 `live-alert` 浮出（可通过设置开关控制）。

## 4. 验收标准与测试计划

- **单元测试**：环形历史缓冲区边界测试、磁盘 I/O 差分计算（含进程重启/计数重置防溢出）、告警连续周期防抖状态机测试。
- **跨环境兼容**：在核显、独显（NVIDIA/AMD/Intel）与无 GPU 虚拟机上运行均无 panic；不支持 GPU 采集时 UI 自动隐藏或显示 `--`。
- **端到端联动**：人为构造高内存/高 CPU 测试进程，验证灵动岛自动横向平滑展开 `live-alert`，点击“定位”直接打开控制中心并高亮该进程。
