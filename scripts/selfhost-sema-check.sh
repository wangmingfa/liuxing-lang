#!/usr/bin/env bash
# selfhost-sema-check.sh —— M3 自举语义分析与降级检查。
# 用 stage0 构建 selfhost/，再检查：
#   1. core/**/*.lx 与 selfhost/**/*.lx 正例语料通过 check-sema；
#   2. sema/negative 负例首个诊断码与 manifest 及 stage0 一致，且双方均失败；
#   3. sema/positive 正例双方均通过；
#   4. emit-ir 输出确定：同一输入重复运行、复制到不同路径后输出逐字节一致，
#      且负例 emit-ir 失败并给出与 check-sema 相同的诊断码。
set -euo pipefail

ROOT="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

LX_BIN="${LX_BIN:-$ROOT/target/debug/lx}"
if [ ! -x "$LX_BIN" ]; then
  echo "selfhost-sema-check: 找不到 stage0 可执行文件 $LX_BIN" >&2
  exit 2
fi
SELFHOST_BIN="${SELFHOST_BIN:-}"
TMP=""
if [ -z "$SELFHOST_BIN" ]; then
  TMP="$(mktemp -d "${TMPDIR:-/tmp}/lx-selfhost-sema.XXXXXX")"
  trap 'rm -rf "$TMP"' EXIT
  SELFHOST_BIN="$TMP/lx_selfhost"
  "$LX_BIN" build "$ROOT/selfhost/main.lx" -o "$SELFHOST_BIN" >/dev/null
fi
if [ ! -x "$SELFHOST_BIN" ]; then
  echo "selfhost-sema-check: 找不到自举编译器 $SELFHOST_BIN" >&2
  exit 2
fi
if [ -z "$TMP" ]; then
  TMP="$(mktemp -d "${TMPDIR:-/tmp}/lx-selfhost-sema.XXXXXX")"
  trap 'rm -rf "$TMP"' EXIT
fi

diag_code() {
  sed -n 's/.*error\[\(LX[0-9][0-9]*\)\].*/\1/p' | head -1
}

run_check_sema() {
  local path="$1" out
  if out="$("$SELFHOST_BIN" check-sema "$path" 2>&1)"; then
    printf '%s\n' "$out"
    return 0
  else
    local rc=$?
    printf '%s\n' "$out"
    return $rc
  fi
}

echo "selfhost-sema-check: ▸ core/selfhost 正例语料"
CORE_FILES=()
while IFS= read -r f; do CORE_FILES+=("$f"); done < <(find "$ROOT/core" -name '*.lx' -type f | sort)
SELFHOST_FILES=()
while IFS= read -r f; do SELFHOST_FILES+=("$f"); done < <(find "$ROOT/selfhost" -name '*.lx' -type f | sort)
if ! "$SELFHOST_BIN" check-sema "${CORE_FILES[@]}" "${SELFHOST_FILES[@]}" >/dev/null; then
  echo "selfhost-sema-check: 正例语料 check-sema 失败" >&2
  "$SELFHOST_BIN" check-sema "${CORE_FILES[@]}" "${SELFHOST_FILES[@]}" >&2 || true
  exit 1
fi
echo "selfhost-sema-check:   ✓ ${#CORE_FILES[@]} 个 core + ${#SELFHOST_FILES[@]} 个 selfhost 文件通过"

echo "selfhost-sema-check: ▸ 语义负例诊断码对齐"
NEG_DIR="$ROOT/selfhost/tests/sema/negative"
neg_count=0
while read -r file expected; do
  case "$file" in ''|'#'*) continue ;; esac
  path="$NEG_DIR/$file"
  if [ ! -f "$path" ]; then
    echo "selfhost-sema-check: 缺少负例 $path" >&2
    exit 1
  fi
  stage_rc=0
  if stage_out="$("$LX_BIN" check --no-cache "$path" 2>&1)"; then stage_rc=0; else stage_rc=$?; fi
  self_rc=0
  if self_out="$(run_check_sema "$path")"; then self_rc=0; else self_rc=$?; fi
  stage_code="$(printf '%s\n' "$stage_out" | diag_code)"
  self_code="$(printf '%s\n' "$self_out" | diag_code)"
  if [ "$stage_rc" -eq 0 ] || [ "$self_rc" -eq 0 ]; then
    echo "selfhost-sema-check: 负例 $file 应失败（stage0 rc=$stage_rc，selfhost rc=$self_rc）" >&2
    exit 1
  fi
  if [ "$stage_code" != "$expected" ] || [ "$self_code" != "$expected" ]; then
    echo "selfhost-sema-check: 负例 $file 不一致（期望 ${expected}，stage0=${stage_code}，selfhost=${self_code}）" >&2
    exit 1
  fi
  neg_count=$((neg_count + 1))
done < "$NEG_DIR/manifest.txt"
echo "selfhost-sema-check:   ✓ $neg_count 个负例与 stage0 诊断码一致"

echo "selfhost-sema-check: ▸ 语义正例与 IR 稳定性"
POS_DIR="$ROOT/selfhost/tests/sema/positive"
pos_count=0
ir_count=0
while read -r file; do
  case "$file" in ''|'#'*) continue ;; esac
  path="$POS_DIR/$file"
  if [ ! -f "$path" ]; then
    echo "selfhost-sema-check: 缺少正例 $path" >&2
    exit 1
  fi
  if ! "$LX_BIN" check --no-cache "$path" >/dev/null 2>&1; then
    echo "selfhost-sema-check: 正例 $file 未通过 stage0" >&2
    exit 1
  fi
  if ! "$SELFHOST_BIN" check-sema "$path" >/dev/null; then
    echo "selfhost-sema-check: 正例 $file 未通过自举 check-sema" >&2
    exit 1
  fi
  pos_count=$((pos_count + 1))
  cp "$path" "$TMP/copied.lx"
  "$SELFHOST_BIN" emit-ir "$path" > "$TMP/ir_a.txt"
  "$SELFHOST_BIN" emit-ir "$path" > "$TMP/ir_b.txt"
  "$SELFHOST_BIN" emit-ir "$TMP/copied.lx" > "$TMP/ir_c.txt"
  if [ ! -s "$TMP/ir_a.txt" ]; then
    echo "selfhost-sema-check: $file 的 emit-ir 输出为空" >&2
    exit 1
  fi
  if ! head -1 "$TMP/ir_a.txt" | grep -qx "ir v1"; then
    echo "selfhost-sema-check: $file 的 emit-ir 头不是 ir v1" >&2
    exit 1
  fi
  if ! cmp -s "$TMP/ir_a.txt" "$TMP/ir_b.txt" || ! cmp -s "$TMP/ir_a.txt" "$TMP/ir_c.txt"; then
    echo "selfhost-sema-check: $file 的 emit-ir 输出不稳定（重复运行或换路径后不一致）" >&2
    exit 1
  fi
  ir_count=$((ir_count + 1))
done < "$POS_DIR/manifest.txt"
echo "selfhost-sema-check:   ✓ $pos_count 个正例通过，$ir_count 个 IR 输出重复/换路径稳定"

echo "selfhost-sema-check: ▸ 负例 emit-ir 失败与诊断码"
neg_sample=""
neg_expected=""
while read -r file expected; do
  case "$file" in ''|'#'*) continue ;; esac
  neg_sample="$NEG_DIR/$file"
  neg_expected="$expected"
  break
done < "$NEG_DIR/manifest.txt"
neg_ir_rc=0
if neg_ir_out="$("$SELFHOST_BIN" emit-ir "$neg_sample" 2>&1)"; then neg_ir_rc=0; else neg_ir_rc=$?; fi
neg_ir_code="$(printf '%s\n' "$neg_ir_out" | diag_code)"
if [ "$neg_ir_rc" -eq 0 ] || [ "$neg_ir_code" != "$neg_expected" ]; then
  echo "selfhost-sema-check: 负例 emit-ir 应失败并报 ${neg_expected}（实际 rc=$neg_ir_rc code=$neg_ir_code）" >&2
  exit 1
fi
echo "selfhost-sema-check:   ✓ neg sample emit-ir 失败并报 $neg_expected"
echo "selfhost-sema-check: ✓ 完成"
