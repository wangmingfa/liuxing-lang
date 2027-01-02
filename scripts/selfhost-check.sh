#!/usr/bin/env bash
# selfhost-check.sh —— 流星语言自举门禁骨架（M0 起）。
#
# 当前提供：
#   --stage0   校验 stage0 锁文件 + 跑 hello 冒烟
#   --runtime  校验 runtime/lx_rt.{h,c} 与 stage0 输出无漂移
#   --stage1   stage0 构建 selfhost/，再用自举编译器编译 hello 并运行
#   --frontend M2 自举前端语料/负例检查（见 selfhost-frontend-check.sh）
#   --sema     M3 自举语义/负例/稳定 IR 检查（见 selfhost-sema-check.sh）
#   --codegen  M4 自举 C 代码生成差分与确定性检查（见 selfhost-codegen-check.sh）
#   --list     列出阶段与当前可用检查
# 默认 = --stage0 --runtime --stage1 --frontend --sema --codegen（后续接入固定点后默认包含 stage2/3 检查）。
#
# 环境变量：
#   LX_BIN=...       指定 stage0 lx（默认 target/debug/lx）
#   SELFHOST_BIN=... 指定自举编译器（M1 接入后使用）
set -euo pipefail

ROOT="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

MODE_ALL=1
DO_STAGE0=0
DO_RUNTIME=0
DO_STAGE1=0
DO_FRONTEND=0
DO_SEMA=0
DO_CODEGEN=0

while [ $# -gt 0 ]; do
  case "$1" in
    --list)
      cat <<'LIST'
selfhost-check: 自举检查阶段
  M0  --stage0    stage0 锁文件校验 + examples/basics/hello.lx 冒烟
  M0  --runtime   runtime/lx_rt.{h,c} 与 stage0 输出漂移检查
  M1  --stage1    stage0 构建 selfhost/ 并跑 hello 冒烟
  M2  --frontend  core/selfhost 语料 + 负例诊断码与 stage0 对齐
  M3  --sema      core/selfhost 语义正例 + 语义负例差异 + emit-ir 稳定 IR
  M4  --codegen   自举 vs stage0 运行输出对比 + emit-c 确定性（阶段一）
  M2+ --fixed-point stage0→stage1→stage2→stage3 固定点（待 M5）
默认：--stage0 --runtime --stage1 --frontend --sema --codegen
LIST
      exit 0
      ;;
    --stage0) DO_STAGE0=1; MODE_ALL=0 ;;
    --runtime) DO_RUNTIME=1; MODE_ALL=0 ;;
    --stage1) DO_STAGE1=1; MODE_ALL=0 ;;
    --frontend) DO_FRONTEND=1; MODE_ALL=0 ;;
    --sema) DO_SEMA=1; MODE_ALL=0 ;;
    --codegen) DO_CODEGEN=1; MODE_ALL=0 ;;
    -h|--help)
      sed -n '2,14p' "${BASH_SOURCE[0]}" | sed 's/^# \{0,1\}//'
      exit 0
      ;;
    *)
      echo "selfhost-check: 未知参数 $1（--help 查看用法）" >&2
      exit 2
      ;;
  esac
  shift
done

if [ "$MODE_ALL" = 1 ]; then
  DO_STAGE0=1
  DO_RUNTIME=1
  DO_STAGE1=1
  DO_FRONTEND=1
  DO_SEMA=1
  DO_CODEGEN=1
fi

LX_BIN="${LX_BIN:-$ROOT/target/debug/lx}"
if [ ! -x "$LX_BIN" ]; then
  echo "selfhost-check: 找不到 stage0 可执行文件 $LX_BIN（先 cargo build -p lx，或设置 LX_BIN）" >&2
  exit 2
fi

lock_value() {
  sed -n "s/^$1 = \"\\(.*\\)\"/\\1/p" "$ROOT/selfhost/stage0.lock" | head -1
}

check_stage0() {
  echo "selfhost-check: ▸ stage0 基线检查"
  [ -f "$ROOT/selfhost/stage0.lock" ] || { echo "selfhost-check: 缺少 selfhost/stage0.lock" >&2; exit 1; }
  local want_tag want_ver want_commit got
  want_tag="$(lock_value tag)"
  want_ver="$(lock_value version)"
  want_commit="$(lock_value commit)"
  got="$("$LX_BIN" --version 2>/dev/null | awk '{print $2}')"
  if [ "$got" != "$want_ver" ]; then
    echo "selfhost-check: stage0 版本不匹配：锁文件 $want_ver，实际 $got" >&2
    exit 1
  fi
  if git rev-parse --is-inside-work-tree >/dev/null 2>&1 && git rev-parse -q --verify "refs/tags/$want_tag" >/dev/null; then
    local tag_commit
    tag_commit="$(git rev-parse "$want_tag^{commit}")"
    if [ "$tag_commit" != "$want_commit" ]; then
      echo "selfhost-check: stage0 锁文件 commit 与 tag $want_tag 不一致" >&2
      exit 1
    fi
  fi
  local out
  out="$("$LX_BIN" run "$ROOT/examples/basics/hello.lx")"
  if ! printf '%s\n' "$out" | grep -qx "Hello, Liuxing" || ! printf '%s\n' "$out" | grep -qx "3"; then
    echo "selfhost-check: hello 冒烟输出不符：" >&2
    printf '%s\n' "$out" >&2
    exit 1
  fi
  echo "selfhost-check:   ✓ stage0 $want_tag ($want_ver) 冒烟通过"
}

check_runtime() {
  echo "selfhost-check: ▸ runtime 漂移检查"
  LX_BIN="$LX_BIN" bash "$ROOT/scripts/sync-selfhost-runtime.sh" --check
}

check_stage1() {
  echo "selfhost-check: ▸ stage1 垂直切片检查"
  [ -f "$ROOT/selfhost/lx.toml" ] || { echo "selfhost-check: 缺少 selfhost/lx.toml" >&2; exit 1; }
  [ -f "$ROOT/selfhost/main.lx" ] || { echo "selfhost-check: 缺少 selfhost/main.lx" >&2; exit 1; }
  local tmp
  tmp="$(mktemp -d "${TMPDIR:-/tmp}/lx-selfhost-check.XXXXXX")"
  trap 'rm -rf "$tmp"' RETURN
  local selfhost_bin="$tmp/lx_selfhost"
  local hello_bin="$tmp/hello"
  "$LX_BIN" build "$ROOT/selfhost/main.lx" -o "$selfhost_bin" >/dev/null
  if [ -n "${SELFHOST_BIN:-}" ]; then
    selfhost_bin="$SELFHOST_BIN"
  fi
  "$selfhost_bin" build "$ROOT/examples/basics/hello.lx" -o "$hello_bin" >/dev/null
  local out
  out="$("$hello_bin")"
  if ! printf '%s\n' "$out" | grep -qx "Hello, Liuxing" || ! printf '%s\n' "$out" | grep -qx "3"; then
    echo "selfhost-check: stage1 hello 输出不符：" >&2
    printf '%s\n' "$out" >&2
    exit 1
  fi
  rm -rf "$tmp"
  trap - RETURN
  echo "selfhost-check:   ✓ stage0 构建自举编译器并编译 hello 通过"
}

[ "$DO_STAGE0" = 1 ] && check_stage0
[ "$DO_RUNTIME" = 1 ] && check_runtime
[ "$DO_STAGE1" = 1 ] && check_stage1
[ "$DO_FRONTEND" = 1 ] && LX_BIN="$LX_BIN" bash "$ROOT/scripts/selfhost-frontend-check.sh"
[ "$DO_SEMA" = 1 ] && LX_BIN="$LX_BIN" bash "$ROOT/scripts/selfhost-sema-check.sh"
[ "$DO_CODEGEN" = 1 ] && LX_BIN="$LX_BIN" bash "$ROOT/scripts/selfhost-codegen-check.sh"
echo "selfhost-check: ✓ 完成"
