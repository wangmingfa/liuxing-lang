#!/usr/bin/env bash
# selfhost-codegen-check.sh —— M4 自举 C 代码生成检查（阶段一）。
# 用 stage0 构建 selfhost/，再检查：
#   1. emit-c 输出确定性：同一输入重复运行、复制到不同路径后输出逐字节一致；
#   2. codegen/manifest.txt 语料：自举编译器与 stage0 各自编译运行，stdout 与退出码一致。
set -euo pipefail

ROOT="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

LX_BIN="${LX_BIN:-$ROOT/target/debug/lx}"
if [ ! -x "$LX_BIN" ]; then
  echo "selfhost-codegen-check: 找不到 stage0 可执行文件 $LX_BIN" >&2
  exit 2
fi
TMP="$(mktemp -d "${TMPDIR:-/tmp}/lx-selfhost-codegen.XXXXXX")"
trap 'rm -rf "$TMP"' EXIT

sign_bin() {
  if [ "$(uname -s)" = "Darwin" ]; then
    codesign -s - -f "$1" >/dev/null 2>&1 || true
  fi
}

SELFHOST_BIN="${SELFHOST_BIN:-}"
if [ -z "$SELFHOST_BIN" ]; then
  SELFHOST_BIN="$TMP/lx_selfhost"
  "$LX_BIN" build "$ROOT/selfhost/main.lx" -o "$SELFHOST_BIN" >/dev/null
  sign_bin "$SELFHOST_BIN"
fi
if [ ! -x "$SELFHOST_BIN" ]; then
  echo "selfhost-codegen-check: 找不到自举编译器 $SELFHOST_BIN" >&2
  exit 2
fi

echo "selfhost-codegen-check: ▸ emit-c 输出确定性"
for src in "$ROOT/selfhost/tests/codegen/bootstrap_smoke.lx" "$ROOT/tests/core/float_mod.lx"; do
  base="$(basename "$src")"
  a="$TMP/$base.a.c"
  b="$TMP/$base.b.c"
  c="$TMP/$base.copied.c"
  "$SELFHOST_BIN" emit-c "$src" "$a" >/dev/null
  "$SELFHOST_BIN" emit-c "$src" "$b" >/dev/null
  cp "$src" "$TMP/copied_$base"
  "$SELFHOST_BIN" emit-c "$TMP/copied_$base" "$c" >/dev/null
  if [ ! -s "$a" ]; then
    echo "selfhost-codegen-check: $base 的 emit-c 输出为空" >&2
    exit 1
  fi
  if ! cmp -s "$a" "$b" || ! cmp -s "$a" "$c"; then
    echo "selfhost-codegen-check: $base 的 emit-c 输出不稳定" >&2
    exit 1
  fi
done
echo "selfhost-codegen-check:   ✓ emit-c 重复运行与换路径逐字节一致"

echo "selfhost-codegen-check: ▸ 自举 vs stage0 运行输出对比"
count=0
while read -r file; do
  case "$file" in ''|'#'*) continue ;; esac
  src="$ROOT/$file"
  if [ ! -f "$src" ]; then
    echo "selfhost-codegen-check: 缺少语料 $src" >&2
    exit 1
  fi
  s0_bin="$TMP/s0_$count"
  sh_bin="$TMP/sh_$count"
  if ! "$LX_BIN" build "$src" -o "$s0_bin" >/dev/null 2>"$TMP/s0_$count.build.err"; then
    echo "selfhost-codegen-check: stage0 构建 $file 失败" >&2
    cat "$TMP/s0_$count.build.err" >&2
    exit 1
  fi
  if ! "$SELFHOST_BIN" build "$src" -o "$sh_bin" >/dev/null 2>"$TMP/sh_$count.build.err"; then
    echo "selfhost-codegen-check: 自举编译器构建 $file 失败" >&2
    cat "$TMP/sh_$count.build.err" >&2
    exit 1
  fi
  sign_bin "$s0_bin"
  sign_bin "$sh_bin"
  s0_rc=0
  if "$s0_bin" >"$TMP/s0_$count.out" 2>&1; then s0_rc=0; else s0_rc=$?; fi
  sh_rc=0
  if "$sh_bin" >"$TMP/sh_$count.out" 2>&1; then sh_rc=0; else sh_rc=$?; fi
  if [ "$s0_rc" -ne "$sh_rc" ]; then
    echo "selfhost-codegen-check: $file 退出码不一致（stage0=$s0_rc，自举=$sh_rc）" >&2
    exit 1
  fi
  if ! cmp -s "$TMP/s0_$count.out" "$TMP/sh_$count.out"; then
    echo "selfhost-codegen-check: $file 输出不一致" >&2
    diff -u "$TMP/s0_$count.out" "$TMP/sh_$count.out" >&2 || true
    exit 1
  fi
  count=$((count + 1))
done < "$ROOT/selfhost/tests/codegen/manifest.txt"
echo "selfhost-codegen-check:   ✓ $count 个语料与 stage0 输出/退出码一致"
echo "selfhost-codegen-check: ✓ 完成"
