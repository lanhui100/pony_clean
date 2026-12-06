#!/usr/bin/env bash
# 实例门（L2）：四处版本一致性校验
# 校验 Cargo.toml [workspace.package] / frontend/package.json / src-tauri/tauri.conf.json
# 用法：bash .meta/gates/version-sync.sh [root_dir]
#   - 无参：在仓库根委托执行 node scripts/check-version.mjs（含 Cargo.lock 成员条目校验）
#   - 带目录参数：校验指定目录下的三处清单版本一致性（供负样本 spec 隔离测试）
set -euo pipefail

if [ "$#" -gt 1 ]; then
  printf '[version-sync] 拒绝：未知多余参数（用法：version-sync.sh [root_dir]）\n' >&2
  exit 1
fi

if [ "$#" -eq 0 ]; then
  ROOT="$(git rev-parse --show-toplevel 2>/dev/null || pwd)"
  if command -v node >/dev/null 2>&1 && [ -f "$ROOT/scripts/check-version.mjs" ]; then
    exec node "$ROOT/scripts/check-version.mjs"
  fi
  TARGET_DIR="$ROOT"
else
  TARGET_DIR="$1"
  if [ ! -d "$TARGET_DIR" ]; then
    printf '[version-sync] 拒绝：目标目录不存在：%s\n' "$TARGET_DIR" >&2
    exit 1
  fi
fi

# 纯 POSIX/awk 兜底校验（也用于带目录参数的隔离样本验证）
CARGO_TOML="$TARGET_DIR/Cargo.toml"
PKG_JSON="$TARGET_DIR/frontend/package.json"
TAURI_CONF="$TARGET_DIR/src-tauri/tauri.conf.json"

for f in "$CARGO_TOML" "$PKG_JSON" "$TAURI_CONF"; do
  if [ ! -f "$f" ]; then
    printf '[version-sync] 拒绝：缺少版本清单文件：%s\n' "$f" >&2
    exit 1
  fi
done

v_cargo="$(awk '/^\[workspace\.package\]/{f=1;next} /^\[/{f=0} f && /^version[[:space:]]*=/{gsub(/.*=[[:space:]]*"|".*/,""); print; exit}' "$CARGO_TOML")"
v_pkg="$(awk -F'"' '/"version"[[:space:]]*:/{print $4; exit}' "$PKG_JSON")"
v_tauri="$(awk -F'"' '/"version"[[:space:]]*:/{print $4; exit}' "$TAURI_CONF")"

if [ -z "$v_cargo" ] || [ -z "$v_pkg" ] || [ -z "$v_tauri" ]; then
  printf '[version-sync] 拒绝：存在空版本号（Cargo=%s, package.json=%s, tauri.conf.json=%s）\n' "$v_cargo" "$v_pkg" "$v_tauri" >&2
  exit 1
fi

if [ "$v_cargo" != "$v_pkg" ] || [ "$v_cargo" != "$v_tauri" ]; then
  printf '[version-sync] 拒绝：版本不一致（Cargo=%s, package.json=%s, tauri.conf.json=%s）\n' "$v_cargo" "$v_pkg" "$v_tauri" >&2
  exit 1
fi

printf '[version-sync] 通过：版本一致（%s）\n' "$v_cargo"
