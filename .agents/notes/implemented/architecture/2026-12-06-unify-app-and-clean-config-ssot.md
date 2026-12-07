# Agent Note: 收口双头配置（AppConfig 与 PonyConfig）及自启注册表写入归属

Status: implemented

## Problem

仓库此前存在两套同名 `config.json` 配置持久化与两对平行 IPC：`src-tauri/src/commands/config.rs` 将 `AppConfig` 写入 `app_config_dir()/config.json`（`get_config`/`set_config`）并在壳层直接调用 `winreg` 写 `HKCU\...\Run\PonyClean`；`crates/pony_core/src/cleaner.rs` 将 `PonyConfig` 写入 `%LOCALAPPDATA%\PonyClean\config.json`（`get_clean_config`/`save_clean_config`）。前端 `SettingsPanel.vue` 不得不同时维护两套读写逻辑。

## Decision

按用户拍板（单配置、无需旧版双文件历史迁移）：
1. **统一配置唯一真源**：将 `alert_cpu_pct`、`alert_mem_pct`、`autostart`、`auto_update` 合并入 `pony_core::cleaner::PonyConfig`（唯一落盘路径 `%LOCALAPPDATA%\PonyClean\config.json`，各字段带 `#[serde(default)]` 默认值）。
2. **自启注册表逻辑下沉**：将 `HKCU\...\Run\PonyClean` 写入逻辑迁入 `crates/pony_core/src/startup.rs::set_app_autostart`，`src-tauri/src/commands/config.rs` 收敛为纯薄壳 IPC（`get_config` / `set_config`）并移除 `src-tauri/Cargo.toml` 中不再使用的 `winreg` 依赖。
3. **清理平行接口与统一前端类型**：移除 `get_clean_config` / `save_clean_config` 并登记至 `.meta/gates/no-residue.manifest`；前端 `frontend/src/types/ipc.ts` 合并为单一 `AppConfig`，`SettingsPanel.vue` 改为单次 `get_config`/`set_config` 读写。

## Alternatives considered

- **保留两份文件但改名区分（`app_config.json` / `cleaner_config.json`）**：仍存在双份配置与两套 IPC，未真正实现 Single Source of Truth，否决。
- **合并同时实现旧 `app_config_dir/config.json` 自动迁移**：维护者确认当前仅本人使用，无需引入一次性迁移复杂度与死分支，否决。

## Consequences

- 配置文件与 IPC 接口彻底收口为唯一真源，`SettingsPanel.vue` 消除双套读写耦合。
- `src-tauri/src/commands/config.rs` 不再直接操作 `winreg`，壳层与核心库边界清晰。
