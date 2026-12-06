# pony_core

`pony_core` 是 PonyClean 的纯 Rust 核心业务逻辑库，零 Tauri 依赖，供 `src-tauri` 壳层与集成测试调用。

## 模块与职责（Semantics）

- `cleaner`：安全扫描与垃圾清理执行器（受保护路径校验、并发防重入、汇总统计）
- `disk`：磁盘空间分析与目录遍历 Top-K 聚合
- `memory`：内存占用采集与整理触发
- `monitor`：CPU / 内存 / 进程列表实时监控采样
- `netmon`：网络吞吐速率与活跃连接监控
- `startup`：Windows 开机启动项枚举与启停管理
- `icon`（仅 `#[cfg(windows)]`）：从可执行文件提取图标并编码为 PNG/Base64
- `walk`：底层目录遍历辅助封装
- `error`：核心错误类型定义（基于 `thiserror`）

## 配置与运行约定（Config）

- Rust Edition / MSRV 继承自根 `Cargo.toml` workspace 配置。
- 仅在 `#[cfg(windows)]` 目标下启用 `windows` / `winreg` 系统 API 与 `icon` 模块；跨平台逻辑与单测保持平台无关或受 `cfg` 隔离。
- 耗时扫描与清理调用由上层通过 `tokio::task::spawn_blocking` 调度，不在库内私自创建全局运行时。

## 边界与限制（Limitations）

- 不包含任何 UI 状态、窗口句柄管理或 Tauri `invoke` / `event` 绑定（归属 `src-tauri`）。
- 涉及环境变量（如 `TEMP`）的单元测试需注意并行竞争与 Windows 8.3 短路径 canonical 化。
- 文件删除遵循最小权限与受保护路径白名单/黑名单防线，不提供强制提权绕过能力。
