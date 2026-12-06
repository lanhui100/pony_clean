# Agent Note: ponygo v2.12.0 治理升级与既有 CI 适配

Status: implemented

## Problem

`pony_clean` 早期植入的 ponygo 治理骨架停留在旧版，缺少 `adr-verify`、`ci-verify`、`archive-verify`、`no-residue` 等标准门禁与 `.meta/.ponygo-seed` 基线，且既有 `.github/workflows/ci.yml` 中的 `governance-gates` job 仍调用旧版 `notes-format.sh` / `notes-format.spec.sh`。升级至 ponygo v2.12.0 后，`.meta/adaptation/alt-governance.md` 检出既有 `.github/workflows` 替代治理形态，要求明确远端门禁接入方式并消除重复 workflow。

## Decision

1. **复用既有 CI 流水线接入远端门禁**：在 `.github/workflows/ci.yml` 的 `governance-gates` job 中直接调用 `bash .meta/gates/ci-verify.sh`，不额外保留重复的 `.github/workflows/ponygo-governance.yml`。
2. **统一门禁真源**：以 ponygo v2.12.0 交付的 `.meta/gates/adr-verify.sh`（本地 `pre-commit`）与 `.meta/gates/ci-verify.sh`（远端 CI）替代旧版 `.meta/gates/notes-format.sh` 与 `.meta/gates/notes-format.spec.sh`，并移除旧脚本与 `.githooks/pre-commit` 中的重复调用。
3. **显式开启治理开关与补齐文档家**：在 `.meta/meta.yaml` 中显式声明 `ai-surface: on` 与 `docs-tier: on`，补齐 `docs/AGENTS.md` 文档标准家与 `crates/pony_core/README.md` 包级契约文档。

## Alternatives considered

- 保留独立的 `.github/workflows/ponygo-governance.yml` 与 `ci.yml` 并行运行：会造成两套 workflow 重复触发且违背 `.meta/adaptation/alt-governance.md`「在既有流水线加一步、勿新建 workflow」的唯一动作约定，否决。
- 同时保留旧版 `notes-format.sh` / `notes-format.spec.sh` 与新版 `adr-verify.sh`：旧 spec 未提供 `##SPEC` 运行时计数且与新增 `.agents/notes/AGENTS.md` 冲突，双门并存会制造漂移与误报，否决。
- 在 `.meta/meta.yaml` 中关闭 `ai-surface` 与 `docs-tier`：仓库已实际使用根 `AGENTS.md`/`CLAUDE.md` 投影块与分层文档体系，关闭会导致真实能力被跳过而非受门禁保护，否决。

## Consequences

- 远端 CI 与本地 `pre-commit` 均由 ponygo v2.12.0 唯一真源门禁守护，无重复 workflow。
- `.meta/adaptation/alt-governance.md` 的完成判据满足，`ponygo status` 与 `ponygo audit --run-specs` 均无残留 WARN/FAIL。
