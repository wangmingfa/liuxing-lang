#!/usr/bin/env bash
# 同步 / 检查自举共享 C 运行时快照（runtime/lx_rt.h、runtime/lx_rt.c）。
#
# 用法：
#   bash scripts/sync-selfhost-runtime.sh           # 重新生成并写入 runtime/
#   bash scripts/sync-selfhost-runtime.sh --check   # 只检查是否漂移，不写文件
#
# 环境变量：
#   LX_BIN=...   指定 stage0 lx 可执行文件（默认 target/debug/lx）
set -euo pipefail

ROOT="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

MODE="write"
case "${1:-}" in
  "") ;;
  --check) MODE="check" ;;
  -h|--help)
    sed -n '2,12p' "${BASH_SOURCE[0]}" | sed 's/^# \{0,1\}//'
    exit 0
    ;;
  *)
    echo "sync-selfhost-runtime: 未知参数 ${1}（支持 --check / --help）" >&2
    exit 2
    ;;
esac

LX_BIN="${LX_BIN:-$ROOT/target/debug/lx}"
if [ ! -x "$LX_BIN" ]; then
  echo "sync-selfhost-runtime: 找不到 stage0 可执行文件 $LX_BIN（先 cargo build -p lx，或设置 LX_BIN）" >&2
  exit 2
fi

TMP="$(mktemp -d "${TMPDIR:-/tmp}/lx-selfhost-rt.XXXXXX")"
trap 'rm -rf "$TMP"' EXIT

"$LX_BIN" build "$ROOT/examples/basics/hello.lx" --split --emit-c --c "$TMP/out" >/dev/null

if [ "$MODE" = "write" ]; then
  mkdir -p "$ROOT/runtime"
  cp "$TMP/out/lx_rt.h" "$ROOT/runtime/lx_rt.h"
  cp "$TMP/out/lx_rt.c" "$ROOT/runtime/lx_rt.c"
  echo "sync-selfhost-runtime: 已更新 runtime/lx_rt.h、runtime/lx_rt.c"
  exit 0
fi

ok=1
for f in lx_rt.h lx_rt.c; do
  if [ ! -f "$ROOT/runtime/$f" ]; then
    echo "sync-selfhost-runtime: 缺少 runtime/$f" >&2
    ok=0
    continue
  fi
  if ! cmp -s "$TMP/out/$f" "$ROOT/runtime/$f"; then
    echo "sync-selfhost-runtime: runtime/$f 与 stage0 输出不一致（请运行 bash scripts/sync-selfhost-runtime.sh）" >&2
    diff -u "$ROOT/runtime/$f" "$TMP/out/$f" | head -40 >&2 || true
    ok=0
  fi
done
[ "$ok" = 1 ] && echo "sync-selfhost-runtime: runtime 快照与 stage0 一致"
exit $((1 - ok))
