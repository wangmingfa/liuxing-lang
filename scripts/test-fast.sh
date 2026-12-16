#!/usr/bin/env bash
# test-fast.sh —— 并行跑 lx 的测试套件，替代 `cargo test -p lx` 的「快轮」门禁。
#
# 为什么快：cargo test 串行启动 48 个测试二进制（各套件时间之和约 24s，本机 M4 Max），
# 但二进制之间彼此独立。本脚本先把它们一次性编好，再用 xargs 并行跑，
# 并让测试内部的 lx 子进程用 -O0 编译生成代码（测试不关心优化级别，单个 ~7000 行 C
# 从 124ms 降到 85ms）。本机实测 24s → 约 7s（3.5×）。
#
# 用法：
#   source env.sh
#   ./scripts/test-fast.sh              # 默认 P4 × threads4
#   TEST_PARALLEL=2 ./scripts/test-fast.sh
#   TEST_THREADS=7 LX_OPT_LEVEL=1 ./scripts/test-fast.sh   # 关掉 O0 / 调并发
#
# 环境变量：
#   TEST_PARALLEL  同时跑几个测试二进制（默认 4）
#   TEST_THREADS   每个二进制内部的 test 线程数（默认 4；乘积≈总并发，别超过核数太多）
#   LX_OPT_LEVEL   传给内部 lx 的 cc 优化级别（默认 0；留空脚本会设成 0）
#   LX_JOBS        lx check 的块并行度，测试里若触发文档门禁会用到
#
# 退出码：任一测试二进制非 0，脚本即非 0（与 cargo test 口径一致）。
# 说明：只加速本地「快轮」；CI（`cargo test --locked --workspace`）仍走标准路径，不受影响。

set -uo pipefail

# 复用仓库的工具链 / target 约定（每个 worktree 独立 target，避免串用假红灯）。
SCRIPT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd -- "$SCRIPT_DIR/.." && pwd)"
# shellcheck disable=SC1091
source "$REPO_ROOT/env.sh"

PARALLEL="${TEST_PARALLEL:-4}"
THREADS="${TEST_THREADS:-4}"
OPT="${LX_OPT_LEVEL:-0}"

echo "test-fast: 编译测试二进制…"
if ! cargo test -p lx --no-run >/dev/null 2>&1; then
    echo "test-fast: 编译失败" >&2
    exit 1
fi

# 从 cargo 的结构化输出精确取「带 test profile 的可执行文件」——比 glob 探测可靠，
# 且不会把 cargo build 的编译器副本 lx-<hash> 误当成测试二进制。
BINLIST="$(mktemp)"
trap 'rm -f "$BINLIST" "$FAILLIST"' EXIT
FAILLIST="$(mktemp)"
cargo test -p lx --no-run --message-format=json 2>/dev/null \
  | python3 -c '
import sys, json
for line in sys.stdin:
    try:
        d = json.loads(line)
    except ValueError:
        continue
    if d.get("executable") and d.get("profile", {}).get("test"):
        print(d["executable"])
' > "$BINLIST"

N="$(wc -l < "$BINLIST" | tr -d ' ')"
if [ "$N" -eq 0 ]; then
    echo "test-fast: 没找到测试二进制（cargo --message-format 解析失败？）" >&2
    exit 1
fi
echo "test-fast: $N 个测试二进制，并行度 ${PARALLEL}×${THREADS}，LX_OPT_LEVEL=$OPT"

# 每个 worker 跑一个二进制：把失败二进制路径写进 FAILLIST 供汇总。
# 用 sh -c 传参，避免把含空格路径拆开。
cat "$BINLIST" | xargs -P "$PARALLEL" -I{} sh -c \
  'LX_OPT_LEVEL="$2" "$1" --test-threads="$3" >/dev/null 2>&1 || echo "$1" >> "$4"' \
  _ {} "$OPT" "$THREADS" "$FAILLIST"

FAILED="$(sort -u "$FAILLIST" | wc -l | tr -d ' ')"
if [ "$FAILED" -ne 0 ]; then
    echo "test-fast: $FAILED 个测试二进制失败：" >&2
    sort -u "$FAILLIST" >&2
    exit 1
fi
echo "test-fast: $N 个二进制全部通过"
