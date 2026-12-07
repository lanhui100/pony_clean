# Agent Note: 拆分 cleaner.rs 与 SpacePanel.vue 巨石模块以消除多 Agent 并行冲突热点

Status: implemented

## Problem

`crates/pony_core/src/cleaner.rs`（3,560+ 行）与 `frontend/src/views/SpacePanel.vue`（1,113 行）此前均为高频修改的巨石热点文件：前者将配置、54 个内置扫描目标、路径保护红线、扫描引擎、删除/回收站、JSONL 日志轮转与千行单元测试混装于单文件；后者将清理视图、空间分析、格式化工具与三组确认弹窗耦合在同一 SFC 内，阻碍多 Agent 并行演进。

## Decision

1. **拆分 `crates/pony_core/src/cleaner/` 模块目录**：将单文件 `cleaner.rs` 拆分为 7 个职责单一的子模块——`mod.rs`（公共类型、配置与门面重导出）、`targets.rs`（内置扫描目标）、`safety.rs`（`PROTECTED_PREFIXES` 与路径校验红线）、`scan.rs`（并发扫描引擎）、`delete.rs`（删除、占用检测、WU 服务与回收站）、`log.rs`（`clean_log.jsonl` 轮转）与 `tests.rs`（单元测试），对外保持 `pony_core::cleaner::*` 公共签名 100% 兼容且私有辅助保持 `pub(super)` 最小可见性。
2. **拆分 `SpacePanel.vue` 公共工具与确认弹窗**：将 `formatBytes`/`fmtDate`/`fileName`/`truncatePath` 下沉至 `frontend/src/lib/format.ts`，将清理/大文件/回收站三组确认弹窗抽离为独立组件 `frontend/src/components/SpaceConfirmDialogs.vue`。

## Alternatives considered

- **仅将单元测试迁出 `cleaner.rs` 而不拆生产代码**：生产代码仍混装 6 类职责，无法解除多 Agent 改扫描/安全/日志时的同文件冲突，否决。
- **拆分为多个独立 Rust crate**：显著增加 workspace 构建与 `Cargo.toml` 维护负担，对当前规模过度设计，否决。

## Consequences

- `cleaner/` 生产子模块各自控制在 140–520 行内，职责清晰且外部调用零破坏。
- `SpacePanel.vue` 精简了弹窗与格式化逻辑，后续可按需继续拆分大文件/目录占用子面板。
