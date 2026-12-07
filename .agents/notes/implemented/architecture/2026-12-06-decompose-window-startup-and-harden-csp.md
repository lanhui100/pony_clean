# Agent Note: 拆分 window.rs 与 startup.rs 模块并收紧 WebView script-src CSP

Status: implemented

## Problem

架构审计 Backlog 剩余最后 3 项：`src-tauri/src/commands/window.rs`（1,171 行，混装 Win32 FFI、Region/Subclass 逻辑与 7 个 Tauri 命令，仅 1 个单测）、`crates/pony_core/src/startup.rs`（1,518 行，混装跨平台解析辅助、Windows 平台实现与单测），以及 `src-tauri/tauri.conf.json` 的 CSP 含 `script-src 'self' 'unsafe-inline'` 削弱 WebView XSS 纵深防御（而 `frontend/index.html` 与 Vite 8 产物无内联脚本依赖）；同时 `00_DASHBOARD.md` 仍停留在早期 Wave 4 快照未标注归档。

## Decision

1. **拆分 `src-tauri/src/commands/window/`**：拆分为 `mod.rs`（FFI 与核心几何类型/SWCA）、`region.rs`（Region/Subclass/DWM 逻辑，纯几何函数采用 `#[cfg(any(target_os = "windows", test))]`）、`commands.rs`（无条件编译 7 个 `#[tauri::command]`）与 `tests.rs`（补充 `capsule_content_logical` 与 `lparam_screen_point` 纯逻辑单测），对外保持 `commands::window::*` 100% 兼容。
2. **拆分 `crates/pony_core/src/startup/`**：拆分为 `mod.rs`（公开类型与入口）、`helpers.rs`（纯跨平台解析/去重/编码辅助）、`platform.rs`（`#[cfg(target_os = "windows")]` 实现）与 `tests.rs`。
3. **收紧 WebView CSP**：将 `src-tauri/tauri.conf.json` 中 `script-src 'self' 'unsafe-inline'` 收紧为 `script-src 'self'`（保留 `style-src 'self' 'unsafe-inline'` 以支持 Vue/Tailwind 动态内联样式）。
4. **同步文档状态**：补全 `docs/ARCHITECTURE.md` 中的 `useBufferedStream` 与新子模块路径，并在 `00_DASHBOARD.md` 顶部标注历史归档并指向当前真源。

## Alternatives considered

- **将 `startup/platform.rs` 继续按自启源拆为 `registry`/`folder`/`uac` 多个小文件**：Windows 侧注册表、启动目录与提权辅助共享大量本地常量与句柄辅助，按跨平台/平台/测试 4 文件拆分已将核心逻辑清晰隔离，继续细碎拆分会增加跨文件可见性噪音，暂不细拆。
- **同时移除 `style-src 'unsafe-inline'`**：Vue 过渡、CSS 变量注入（`--shape`）与 Tailwind 运行时样式依赖内联 style，移除会破坏胶囊与灵动岛渲染，否决。

## Consequences

- 架构审计全部 10 项 Backlog（`AUDIT-001`–`AUDIT-010`）均已闭环（`AUDIT-009` 已通过静态零内联脚本核查，待 Windows 实机 `tauri build` 控制台复核）。
- 跨平台条件编译与 `clippy -- -D warnings` 全部对齐，WebView 禁止执行内联脚本。
