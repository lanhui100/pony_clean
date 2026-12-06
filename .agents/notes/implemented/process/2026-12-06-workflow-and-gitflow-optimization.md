# Agent Note: CI Workflow 收口、前端检查补齐与本地 pre-push 变更感知

Status: implemented

## Problem

仓库存在 `.github/workflows/ci.yml` 与 `.github/workflows/test.yml` 两份同名（`name: CI`）且检查项高度重叠的工作流，导致单次 PR 触发 3–5 轮重复 Windows 构建；同时 PR 阶段缺失 `frontend/` 构建验证、`ci.yml` 的 `dtolnay/rust-toolchain@stable` 与 `toolchain: 1.89.0` 写法冲突、纯脚本 job 误跑在 2× 计费的 `windows-latest` 上、`build-installers.yml` 存在顶层 `contents: write` 权限过大、PowerShell `$tag` 模板插值注入风险以及无签名密钥时 `latest.json` 步骤崩溃问题；本地 `.githooks/pre-push` 在纯文档/前端提交时仍无条件触发全量 Rust 编译。

## Decision

1. **退役 `.github/workflows/test.yml` 并保留集成测试串行保护**：将 PR/`main` 检查统一收口至 `.github/workflows/ci.yml`，在 `check` job 中拆分为 `cargo test --lib --bins` 与 `cargo test --test '*' -- --test-threads=1`，保持 `TestEnv` 全局环境变量修改的串行安全。
2. **加固并优化 `.github/workflows/ci.yml`**：补充最小权限 `permissions: { contents: read }` 与 `concurrency`（仅 PR 取消旧运行，不取消 `main`）；修正工具链钉版本为 `dtolnay/rust-toolchain@1.89.0`；新增 `frontend` job（`ubuntu-latest` + Node 22 执行 `npm ci` + `npm run build`）；将 `version-sync` 与 `governance` 迁移至 `ubuntu-latest`。
3. **加固 `.github/workflows/build-installers.yml`**：
   - 顶层权限收紧为 `contents: read`，将发版动作拆分为独立 `release` job（`ubuntu-latest`）并仅对其授予 `contents: write`；
   - 通过 `env: TAG_NAME` 传递 `github.ref_name` 消除 PowerShell 脚本注入；
   - 补充 `concurrency`（`cancel-in-progress: false`）、对齐 Rust `1.89.0` 与 Node 22、发版前增加 `node scripts/check-version.mjs` 四处版本校验；
   - 区分正式 `push` tag 与手动 `workflow_dispatch`（即使选中 tag 也不触发 `release` job）：仅正式 `push` tag 缺 `TAURI_SIGNING_PRIVATE_KEY` 或 `.sig` 时 fail-closed 中止，防止发布残缺 Release；仅 `workflow_dispatch` 允许降级跳过 `latest.json`。
4. **重写 `.githooks/pre-push` 基于 stdin 的变更感知**：读取 Git 传入的 `$1`（remote）与 stdin（`<local ref> <local sha> <remote ref> <remote sha>`），禁用 `core.quotepath`，正确处理删分支、推 tag、新分支与 force-push；触发正则覆盖 `.rs`、`Cargo.toml`/`Cargo.lock`、`rustfmt`/`clippy`/`rust-toolchain`/`.cargo/config` 及 `src-tauri/(tauri.conf.json|capabilities/|icons/)`，无法判定时 fail-safe 执行。

## Alternatives considered

- 保留 `test.yml` 仅加分支过滤：仍与 `ci.yml` 重复编译全部 Rust 依赖且无 `rust-cache`，白耗 CI 额度，否决。
- `pre-push` 依赖 `@{u}..HEAD` 猜测变更范围：在删除远程分支、推送 tag、推送非当前分支或中文路径下均存在误判与假阴性绕过，改为直接消费 Git 标准 stdin，否决。
- 在 `build-installers.yml` 对 tag 发版也静默跳过 `latest.json`：一旦 Secret 配置异常会发布无法自动更新的残缺 Release，改为 tag 场景 fail-closed、仅 `workflow_dispatch` 允许降级，否决。

## Consequences

- 单次 PR 仅运行 1 份 `CI` workflow，集成测试保持 `--test-threads=1` 串行隔离，`frontend` / `version-sync` / `governance` 在 `ubuntu-latest` 快速完成。
- 发版流水线实现构建与发布权限隔离、消除 PowerShell 注入，且正式 tag 不会静默产出残缺 Release。
- 本地 `pre-push` 在删分支、纯推 tag、纯文档/前端推送时秒级放行，在任何 Rust/Tauri 编译期配置改动时可靠拦截。
