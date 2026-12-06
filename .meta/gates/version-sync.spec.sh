#!/usr/bin/env bash
# 负样本 spec：验证 .meta/gates/version-sync.sh 对一致样本放行、对漂移/缺失/非法参数样本非零拒绝
set -euo pipefail

ROOT="$(git rev-parse --show-toplevel 2>/dev/null || pwd)"
GATE="$ROOT/.meta/gates/version-sync.sh"

ASSERTS=0
REJECTS=0
FAILS=0

TMPDIR="$(mktemp -d)"
trap 'rm -rf "$TMPDIR"' EXIT

make_fixture() {
  local dir="$1" vc="$2" vp="$3" vt="$4"
  mkdir -p "$dir/frontend" "$dir/src-tauri"
  printf '[workspace.package]\nversion = "%s"\n' "$vc" > "$dir/Cargo.toml"
  printf '{\n  "name": "pony-clean",\n  "version": "%s"\n}\n' "$vp" > "$dir/frontend/package.json"
  printf '{\n  "productName": "PonyClean",\n  "version": "%s"\n}\n' "$vt" > "$dir/src-tauri/tauri.conf.json"
}

assert_pass() {
  local name="$1"; shift
  ASSERTS=$((ASSERTS + 1))
  if "$@" >/dev/null 2>&1; then
    printf 'PASS  %s（exit 0）\n' "$name"
  else
    printf 'FAIL  %s：期望放行，实得非零\n' "$name" >&2
    FAILS=$((FAILS + 1))
  fi
}

assert_reject() {
  local name="$1"; shift
  ASSERTS=$((ASSERTS + 1))
  if "$@" >/dev/null 2>&1; then
    printf 'FAIL  %s：期望拒绝，实得 exit 0\n' "$name" >&2
    FAILS=$((FAILS + 1))
  else
    REJECTS=$((REJECTS + 1))
    printf 'PASS  %s（exit 1）\n' "$name"
  fi
}

# 1. 正样本：三处一致放行 + 真实仓库根放行
make_fixture "$TMPDIR/ok" "0.5.3" "0.5.3" "0.5.3"
assert_pass "正样本：三处清单一致放行" bash "$GATE" "$TMPDIR/ok"
assert_pass "正样本：仓库当前版本一致放行" bash "$GATE"

# 2. 负样本：frontend/package.json 漂移
make_fixture "$TMPDIR/bad_pkg" "0.5.3" "0.5.2" "0.5.3"
assert_reject "负样本1：frontend/package.json 版本漂移拒绝" bash "$GATE" "$TMPDIR/bad_pkg"

# 3. 负样本：tauri.conf.json 漂移
make_fixture "$TMPDIR/bad_tauri" "0.5.3" "0.5.3" "0.5.1"
assert_reject "负样本2：tauri.conf.json 版本漂移拒绝" bash "$GATE" "$TMPDIR/bad_tauri"

# 4. 负样本：缺失清单文件
make_fixture "$TMPDIR/missing" "0.5.3" "0.5.3" "0.5.3"
rm -f "$TMPDIR/missing/src-tauri/tauri.conf.json"
assert_reject "负样本3：缺失清单文件拒绝" bash "$GATE" "$TMPDIR/missing"

# 5. 负样本：多余未知参数 fail-closed
assert_reject "负样本4：多余参数 fail-closed 拒绝" bash "$GATE" "$TMPDIR/ok" "--unknown"

printf '##SPEC asserts=%d rejects=%d\n' "$ASSERTS" "$REJECTS"
if [ "$FAILS" -gt 0 ]; then
  printf '[version-sync.spec] 未通过（%d 项失败）\n' "$FAILS" >&2
  exit 1
fi
printf '[version-sync.spec] 全部通过\n'
