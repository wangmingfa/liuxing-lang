#!/usr/bin/env bash
# test-fast.sh —— 并行跑 lx 的测试套件，替代 `cargo test -p lx` 的「快轮」门禁。
#
# 为什么快：cargo test 串行启动 48 个测试二进制（各套件时间之和约 24s，本机 M4 Max），
# 但二进制之间彼此独立。本脚本先把它们一次性编好，再用 xargs 并行跑，
# 并让测试内部的 lx 子进程用 -O0 编译生成代码（测试不关心优化级别，单个 ~7000 行 C
# 从 124ms 降到 85ms）。本机实测 24s → 约 7s（3.5×）。
#
# 用法（本地标准测试路径，替代 `cargo test -p lx`）：
#   source env.sh
#   ./scripts/test-fast.sh              # 默认按核数自动定并行度 × threads4
#   TEST_PARALLEL=2 ./scripts/test-fast.sh
#   TEST_THREADS=7 LX_OPT_LEVEL=1 ./scripts/test-fast.sh   # 关掉 O0 / 调并发
#
# 环境变量：
#   TEST_PARALLEL  同时跑几个测试二进制（默认 min(核数, 4)；CI 上 runner 核少，
#                  自动降到 2，避免 16 线程抢 2 核）
#   TEST_THREADS   每个二进制内部的 test 线程数（默认 4；乘积≈总并发）
#   LX_OPT_LEVEL   传给内部 lx 的 cc 优化级别（默认 0；留空脚本会设成 0）
#   LX_JOBS        lx check 的块并行度，测试里若触发文档门禁会用到
#
# 退出码：任一测试二进制非 0，脚本即非 0（与 cargo test 口径一致）。
# 为什么需要它：cargo test 串行启动每个测试二进制，墙钟由「最慢的那个二进制」
# 决定；二进制彼此独立（各自独立的进程），并行跑墙钟 ≈ 最慢二进制 × 轮数。
# 各二进制内部的用例本来就多线程，这里只是把「二进制之间」的串行打通。
#
# 耗时统计（每个二进制跑完即打印一行，结束后按耗时降序汇总全部二进制 + 运行墙钟 +
# 二进制耗时合计 + 并行度）：CI 上看哪个二进制最慢/卡住，也方便本地对比回归。
# 即使 job 超时被掐掉，已完成二进制的耗时行仍会留在日志里。

set -uo pipefail

# 复用仓库的工具链 / target 约定（每个 worktree 独立 target，避免串用假红灯）。
SCRIPT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd -- "$SCRIPT_DIR/.." && pwd)"
# shellcheck disable=SC1091
source "$REPO_ROOT/env.sh"

THREADS="${TEST_THREADS:-4}"
OPT="${LX_OPT_LEVEL:-0}"
# 默认并行度：min(可用核数, 4)。CI runner 常见 2 核，自动降到 2；
# 测试主体是等 lx 子进程（编译生成的 C 再 cc），超订只是排队，不影响正确性。
if [ -z "${TEST_PARALLEL:-}" ]; then
    PARALLEL="$(nproc 2>/dev/null || getconf _NPROCESSORS_ONLN 2>/dev/null || echo 4)"
    PARALLEL=$(( PARALLEL < 4 ? PARALLEL : 4 ))
    [ "$PARALLEL" -lt 1 ] && PARALLEL=1
else
    PARALLEL="$TEST_PARALLEL"
fi

echo "test-fast: 编译测试二进制…"
if ! cargo test -p lx --locked --no-run >/dev/null 2>&1; then
    echo "test-fast: 编译失败" >&2
    exit 1
fi

# 从 cargo 的结构化输出精确取「带 test profile 的可执行文件」——比 glob 探测可靠，
# 且不会把 cargo build 的编译器副本 lx-<hash> 误当成测试二进制。
BINLIST="$(mktemp)"
LOGDIR="$(mktemp -d)"
trap 'rm -rf "$LOGDIR"; rm -f "$BINLIST"' EXIT
cargo test -p lx --locked --no-run --message-format=json 2>/dev/null \
  | python3 -c '
import sys, json
# Windows 上 stdout 是文本模式，print 会把 \n 翻成 \r\n，路径末尾多一个 CR 就 `-f` 不到、
# 也执行不了（`xargs` 同样吃到 CR）。钉死 LF。
try:
    sys.stdout.reconfigure(newline="\n")
except Exception:
    pass
for line in sys.stdin:
    try:
        d = json.loads(line)
    except ValueError:
        continue
    if d.get("executable") and d.get("profile", {}).get("test"):
        # Windows 上 cargo 给的是 `D:\\a\\...\\x.exe`；反斜杠会被后面的 xargs 当转义符吃掉
        # （`D:\\a\\b` → `D:ab`，GitHub Actions windows runner 上 92/92 全灭）。
        # 统一换成正斜杠：MSYS bash / CreateProcess 都接受 `D:/a/...`，且 xargs 不再改写路径。
        print(d["executable"].replace("\\", "/"))
' | tr -d '\r' > "$BINLIST"

N="$(wc -l < "$BINLIST" | tr -d ' ')"
if [ "$N" -eq 0 ]; then
    echo "test-fast: 没找到测试二进制（cargo --message-format 解析失败？）" >&2
    exit 1
fi
echo "test-fast: $N 个测试二进制，并行度 ${PARALLEL}×${THREADS}，LX_OPT_LEVEL=$OPT"

# 预检：路径解析坏了（例如反斜杠被吃掉）时直接报清楚的错，而不是 92 个二进制「全失败」。
MISSING=""
while IFS= read -r bin; do
    bin="${bin%$'\r'}"   # 兜底：清单里若混进 CRLF，这里去掉
    [ -f "$bin" ] || MISSING="$MISSING$bin"$'\n'
done < "$BINLIST"
if [ -n "$MISSING" ]; then
    echo "test-fast: 以下测试二进制不存在（cargo 输出路径解析失败？）" >&2
    printf '%s' "$MISSING" >&2
    exit 1
fi

# 每个 worker 跑一个二进制（Python 包装：跨平台量墙钟、传 -O0 环境变量、写单独的
# 耗时/失败/日志文件，避免多进程并发追加同一个文件在 Windows 上抢锁）：
#   <name>.log   测试输出（失败时打印尾部）
#   <name>.time  「墙钟秒\t退出码」一行，供最终汇总
#   <name>.fail  存在即该二进制失败，内容为可执行文件路径
cat > "$LOGDIR/worker.py" <<'PY'
import os, subprocess, sys, time

bin_path, opt, threads, log_dir = sys.argv[1:5]
name = os.path.basename(bin_path.replace("\\", "/"))
env = dict(os.environ)
env["LX_OPT_LEVEL"] = opt
start = time.time()
with open(os.path.join(log_dir, name + ".log"), "wb") as log:
    rc = subprocess.call([bin_path, "--test-threads=" + threads],
                         stdout=log, stderr=subprocess.STDOUT, env=env)
elapsed = time.time() - start
with open(os.path.join(log_dir, name + ".time"), "w", encoding="utf-8", newline="\n") as f:
    f.write(f"{elapsed:.2f}\t{rc}\n")
if rc != 0:
    with open(os.path.join(log_dir, name + ".fail"), "w", encoding="utf-8", newline="\n") as f:
        f.write(bin_path + "\n")
print(f"test-fast: [{elapsed:6.1f}s] rc={rc} {name}", flush=True)
PY

# 运行阶段墙钟起点（编译不计入）。
RUN_START="$(python3 -c 'import time; print(time.time())' | tr -d '\r')"
cat "$BINLIST" | xargs -P "$PARALLEL" -I{} python3 "$LOGDIR/worker.py" {} "$OPT" "$THREADS" "$LOGDIR"

# 耗时汇总：按墙钟降序打印全部二进制，附运行墙钟 / 二进制耗时合计 / 并行度。
python3 - "$LOGDIR" "$RUN_START" "$PARALLEL" "$THREADS" "$OPT" <<'PY'
import glob, os, sys, time

log_dir, start, parallel, threads, opt = sys.argv[1:6]
rows = []
for p in glob.glob(os.path.join(log_dir, "*.time")):
    name = os.path.basename(p)[:-5]
    try:
        sec_s, rc_s = open(p, encoding="utf-8").read().strip().split("\t")[:2]
        rows.append((float(sec_s), int(rc_s), name))
    except Exception:
        continue
rows.sort(key=lambda r: (-r[0], r[2]))
wall = time.time() - float(start)
total = sum(r[0] for r in rows)
failed = sum(1 for r in rows if r[1] != 0)
print(f"test-fast: 耗时统计（并行度 {parallel}×{threads}，LX_OPT_LEVEL={opt}，按耗时降序）：")
for sec, rc, name in rows:
    print(f"  {sec:7.2f}s  {'ok  ' if rc == 0 else 'FAIL'}  {name}")
speedup = total / wall if wall > 0 else 0.0
print(f"test-fast: {len(rows)} 个二进制（{failed} 失败），运行墙钟 {wall:.1f}s，"
      f"二进制耗时合计 {total:.1f}s，并行度 {speedup:.2f}×")
PY

FAILED="$(ls "$LOGDIR"/*.fail 2>/dev/null | wc -l | tr -d ' ')"
if [ "$FAILED" -ne 0 ]; then
    echo "test-fast: $FAILED 个测试二进制失败：" >&2
    for f in $(ls "$LOGDIR"/*.fail 2>/dev/null | sort); do
        bin="$(cat "$f")"
        echo "=== $bin ===" >&2
        tail -n 120 "$LOGDIR/$(basename "$f" .fail).log" >&2 2>/dev/null || true
        echo "$bin" >&2
    done
    exit 1
fi
echo "test-fast: $N 个二进制全部通过"
