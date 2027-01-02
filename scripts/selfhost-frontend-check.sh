#!/usr/bin/env bash
# selfhost-frontend-check.sh —— M2 自举前端检查。
# 用 stage0 构建 selfhost/，再检查：
#   1. core/**/*.lx 只读语料全通过；
#   2. selfhost/**/*.lx 自解析语料全通过（含 positive 样例）；
#   3. frontend/negative 负例首个诊断码与 manifest 及 stage0 一致。
set -euo pipefail

ROOT="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

LX_BIN="${LX_BIN:-$ROOT/target/debug/lx}"
if [ ! -x "$LX_BIN" ]; then
  echo "selfhost-frontend-check: 找不到 stage0 可执行文件 $LX_BIN" >&2
  exit 2
fi
SELFHOST_BIN="${SELFHOST_BIN:-}"
TMP=""
if [ -z "$SELFHOST_BIN" ]; then
  TMP="$(mktemp -d "${TMPDIR:-/tmp}/lx-selfhost-frontend.XXXXXX")"
  trap 'rm -rf "$TMP"' EXIT
  SELFHOST_BIN="$TMP/lx_selfhost"
  "$LX_BIN" build "$ROOT/selfhost/main.lx" -o "$SELFHOST_BIN" >/dev/null
fi
if [ ! -x "$SELFHOST_BIN" ]; then
  echo "selfhost-frontend-check: 找不到自举编译器 $SELFHOST_BIN" >&2
  exit 2
fi

echo "selfhost-frontend-check: ▸ core 只读语料"
CORE_FILES=()
while IFS= read -r f; do CORE_FILES+=("$f"); done < <(find "$ROOT/core" -name '*.lx' -type f | sort)
"$SELFHOST_BIN" check "${CORE_FILES[@]}" >/dev/null
echo "selfhost-frontend-check:   ✓ ${#CORE_FILES[@]} 个 core 文件通过"

echo "selfhost-frontend-check: ▸ selfhost 自解析语料"
SELFHOST_FILES=()
while IFS= read -r f; do SELFHOST_FILES+=("$f"); done < <(find "$ROOT/selfhost" -name '*.lx' -type f | sort)
"$SELFHOST_BIN" check "${SELFHOST_FILES[@]}" >/dev/null
echo "selfhost-frontend-check:   ✓ ${#SELFHOST_FILES[@]} 个 selfhost 文件通过"

diag_code() {
  sed -n 's/.*error\[\(LX[0-9][0-9]*\)\].*/\1/p' | head -1
}

echo "selfhost-frontend-check: ▸ 负例诊断码对齐"
NEG_DIR="$ROOT/selfhost/tests/frontend/negative"
count=0
while read -r file expected; do
  case "$file" in ''|'#'*) continue ;; esac
  path="$NEG_DIR/$file"
  if [ ! -f "$path" ]; then
    echo "selfhost-frontend-check: 缺少负例 $path" >&2
    exit 1
  fi
  stage_out="$("$LX_BIN" check --syntax-only --no-cache "$path" 2>&1 || true)"
  stage_code="$(printf '%s\n' "$stage_out" | diag_code)"
  self_out="$("$SELFHOST_BIN" check "$path" 2>&1 || true)"
  self_code="$(printf '%s\n' "$self_out" | diag_code)"
  if [ "$stage_code" != "$expected" ] || [ "$self_code" != "$expected" ]; then
    echo "selfhost-frontend-check: 负例 $file 不一致（期望 ${expected}，stage0=${stage_code}，selfhost=${self_code}）" >&2
    exit 1
  fi
  count=$((count + 1))
done < "$NEG_DIR/manifest.txt"
echo "selfhost-frontend-check:   ✓ $count 个负例与 stage0 诊断码一致"
echo "selfhost-frontend-check: ✓ 完成"
