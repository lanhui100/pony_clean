# Agent Note: 移除零消费者死代码（PonyError、IslandSummary.vue 与边缘检测死 IPC 命令）

Status: implemented

## Problem

架构审计通过 `change-review` 负空间程序检出 3 处生产消费者为 0 的历史残余面：`crates/pony_core/src/error.rs`（`PonyError` 仅命中自身定义，业务层与 IPC 均使用 `Result<_, String>`）、`frontend/src/components/IslandSummary.vue`（全仓 0 处引用）以及 `src-tauri/src/commands/window.rs` 中未被前端调用的 `start_edge_cursor_detect` / `stop_edge_cursor_detect` 及其私有辅助函数。保留这些死入口会误导维护者与 AI Agent 并扩大无意义的 IPC 暴露面。

## Decision

按 `change-review` 删除五件同提交清单彻底移除上述零消费者代码与无用依赖，并将被删符号登记至 `.meta/gates/no-residue.manifest` 由门禁持续看守零残留：
1. 删除 `crates/pony_core/src/error.rs`、移除 `crates/pony_core/src/lib.rs` 导出与 `crates/pony_core/Cargo.toml` 中不再使用的 `thiserror` 依赖，并同步更新 `crates/pony_core/README.md`。
2. 删除 `frontend/src/components/IslandSummary.vue`。
3. 删除 `src-tauri/src/commands/window.rs` 中的 `start_edge_cursor_detect`、`stop_edge_cursor_detect`、`EdgeCursorPayload`、`is_cursor_at_edge` 及对应无用导入/常量，注销 `src-tauri/src/main.rs` 中的命令注册（保留 `EdgeCursorState.geo` 供 `set_capsule_geometry` 使用）。

## Alternatives considered

- **保留 `PonyError` 并启动全仓结构化错误改造**：当前为单机桌面应用，无外部 Rust SDK 消费者需要按枚举变体匹配，全仓改造收益远低于改动成本，否决。
- **保留死 IPC 命令并标 `#[deprecated]`**：留壳墓碑违背 `change-review` 原则且仍暴露无前端调用的 IPC 接口，否决。

## Removed surface

- `crates/pony_core/src/error.rs`（`PonyError`、`Result<T>`）及 `crates/pony_core/Cargo.toml` 的 `thiserror`
- `frontend/src/components/IslandSummary.vue`
- `src-tauri/src/commands/window.rs` 中的 `start_edge_cursor_detect`、`stop_edge_cursor_detect`、`EdgeCursorPayload`、`is_cursor_at_edge`（及 `src-tauri/src/main.rs` 注册项）
- 零残留检索收据：`rg --fixed-strings 'PonyError' crates src-tauri`（0 命中）；`rg --fixed-strings 'IslandSummary' frontend/src`（0 命中）；`rg --fixed-strings 'start_edge_cursor_detect' crates src-tauri frontend/src`（0 命中）；`rg --fixed-strings 'stop_edge_cursor_detect' crates src-tauri frontend/src`（0 命中）

## Reintroduction conditions

- `PonyError`：当 `pony_core` 对外作为独立 Rust SDK/CLI 库发布，或前端需要基于结构化错误码做多语言 i18n 映射而非 `humanizeError.ts` 文本匹配时，再重新引入结构化错误枚举。
- `IslandSummary.vue`：当展开态灵动岛需要独立摘要卡片视图且与 `MonitorPanel`/`SpacePanel` 解耦时重新设计实现。
- `start_edge_cursor_detect` / `stop_edge_cursor_detect`：当 `set_capsule_geometry` 不再托管边缘交互、需要前端显式启停独立光标轮询线程时再按需设计受控 IPC。

## Consequences

- `crates`、`src-tauri`、`frontend/src` 中已删符号经 `.meta/gates/no-residue.sh` 验证 0 残留。
- `crates/pony_core` 减少 1 项无用外部依赖（`thiserror`），`window.rs` 精简约 170 行死代码。
