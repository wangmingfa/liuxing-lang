#!/usr/bin/env bash
# test-fast.sh —— 并行跑 lx 的测试套件，替代 `cargo test -p lx` 的「快轮」门禁。
#
# 为什么快：cargo test 串行启动测试二进制（各套件彼此独立），本脚本先把它们一次性编好，
# 再并行跑，并让测试内部的 lx 子进程用 -O0 编译生成代码（测试不关心优化级别）。
# CI 上用 release 版 lx/测试二进制：release 的 lexer/parser/sema 比 debug 快数倍
# （实测 CI 最重的 ffi 套件 163s→约 25s、core_std 169s→约 13s），且按二进制分片
# （TEST_SHARDS/TEST_SHARD）把同一份测试均分到多个并行 runner，所有测试一个不少。
#
# 用法（CI 全量门禁用；本地改完源码的快检用 scripts/check-quick.sh，只跑受影响的套件）：
#   source env.sh
#   ./scripts/test-fast.sh              # 默认 debug 二进制，按核数自动定并行度 × threads4
#   TEST_PARALLEL=2 ./scripts/test-fast.sh
#   TEST_THREADS=7 LX_OPT_LEVEL=1 ./scripts/test-fast.sh   # 关掉 O0 / 调并发
#   TEST_PROFILE=release ./scripts/test-fast.sh             # release 版测试二进制（CI 用）
#   TEST_SHARDS=2 TEST_SHARD=1 ./scripts/test-fast.sh       # 只跑 2 分片中的第 1 片
#
# 环境变量：
#   TEST_PARALLEL  同时跑几个测试二进制（默认 min(核数, 4)；CI 上 runner 核少，
#                  自动降档，避免超订太多）
#   TEST_THREADS   每个二进制内部的 test 线程数（默认 4；乘积≈总并发）
#   LX_OPT_LEVEL   传给内部 lx 的 cc 优化级别（默认 0；留空脚本会设成 0）
#   LX_JOBS        lx check 的块并行度，测试里若触发文档门禁会用到
#   TEST_PROFILE   debug（默认）或 release；release 会编 release 版 lx 与测试二进制
#   TEST_SHARDS    总片数（默认 1 = 全部在本进程跑）
#   TEST_SHARD     当前片号，1..TEST_SHARDS（默认 1）；按各套件耗时贪心均衡分配，
#                  所有分片的并集恰好是全部测试二进制，每个二进制只属于一片
#   TEST_TIMEOUT   单个二进制的墙钟上限秒数（默认 0 = 不限；CI 设 600 防挂死）
#   TEST_LOG_DIR   把每二进制的 .log/.time/.fail 写到固定目录并保留（CI 失败诊断用）
#   TEST_PLAN_ONLY=1 只打印本片选中的测试二进制后退出（用于校验分片并集）
#
# 退出码：任一测试二进制非 0（含超时 124），脚本即非 0（与 cargo test 口径一致）。
# 耗时统计（每个二进制跑完即打印一行，结束后按耗时降序汇总——含运行墙钟 / 二进制
# 耗时合计 / 并行度）：CI 上看哪个二进制最慢/卡住，也方便本地对比回归。

set -uo pipefail

# 复用仓库的工具链 / target 约定（每个 worktree 独立 target，避免串用假红灯）。
SCRIPT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd -- "$SCRIPT_DIR/.." && pwd)"
# shellcheck disable=SC1091
source "$REPO_ROOT/env.sh"

THREADS="${TEST_THREADS:-4}"
OPT="${LX_OPT_LEVEL:-0}"
PROFILE="${TEST_PROFILE:-debug}"
case "$PROFILE" in
    debug) PROFILE_FLAG="" ;;
    release) PROFILE_FLAG="--release" ;;
    *)
        echo "test-fast: TEST_PROFILE 只能是 debug 或 release（收到 ${PROFILE}）" >&2
        exit 2
        ;;
esac
SHARDS="${TEST_SHARDS:-1}"
SHARD="${TEST_SHARD:-1}"
TIMEOUT="${TEST_TIMEOUT:-0}"
case "$SHARDS" in ''|*[!0-9]*) echo "test-fast: TEST_SHARDS 必须是正整数（收到 ${SHARDS}）" >&2; exit 2 ;; esac
case "$SHARD" in ''|*[!0-9]*) echo "test-fast: TEST_SHARD 必须是正整数（收到 ${SHARD}）" >&2; exit 2 ;; esac
if [ "$SHARDS" -lt 1 ] || [ "$SHARD" -lt 1 ] || [ "$SHARD" -gt "$SHARDS" ]; then
    echo "test-fast: 需要 1 <= TEST_SHARD($SHARD) <= TEST_SHARDS($SHARDS)" >&2
    exit 2
fi

# 默认并行度：min(可用核数, 4)。CI runner 常见 2-4 核，自动跟随核数；
# 测试主体是等 lx 子进程（编译生成的 C 再 cc），超订只是排队，不影响正确性。
if [ -z "${TEST_PARALLEL:-}" ]; then
    PARALLEL="$(nproc 2>/dev/null || getconf _NPROCESSORS_ONLN 2>/dev/null || echo 4)"
    PARALLEL=$(( PARALLEL < 4 ? PARALLEL : 4 ))
    [ "$PARALLEL" -lt 1 ] && PARALLEL=1
else
    PARALLEL="$TEST_PARALLEL"
fi

echo "test-fast: 编译测试二进制（${PROFILE}）…"
if ! cargo test -p lx --locked $PROFILE_FLAG --no-run >/dev/null 2>&1; then
    echo "test-fast: 编译失败" >&2
    exit 1
fi

# 从 cargo 的结构化输出精确取「带 test profile 的可执行文件」——比 glob 探测可靠，
# 且不会把 cargo build 的编译器副本 lx-<hash> 误当成测试二进制。
BINLIST="$(mktemp)"
SEL_LIST="$(mktemp)"
if [ -n "${TEST_LOG_DIR:-}" ]; then
    LOGDIR="$TEST_LOG_DIR"
    mkdir -p "$LOGDIR"
    rm -rf "${LOGDIR:?}"/*
    KEEP_LOGS=1
else
    LOGDIR="$(mktemp -d)"
    KEEP_LOGS=0
fi
trap 'rm -rf "$BINLIST" "$SEL_LIST"; [ "$KEEP_LOGS" = "1" ] || rm -rf "$LOGDIR"' EXIT

cargo test -p lx --locked $PROFILE_FLAG --no-run --message-format=json 2>/dev/null \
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

N_TOTAL="$(wc -l < "$BINLIST" | tr -d ' ')"
if [ "$N_TOTAL" -eq 0 ]; then
    echo "test-fast: 没找到测试二进制（cargo --message-format 解析失败？）" >&2
    exit 1
fi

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

# 分片：按「套件耗时权重」做确定性的贪心负载均衡（LPT），各片并集=全集。
# 权重取 CI ubuntu 实测的 debug 墙钟（release 下排序基本一致：ffi/core_std/split_core/lxui
# 仍是最重的一档）；未知套件给默认权重 6s——只影响均衡，不影响哪个套件跑不跑。
# 不按文件名哈希：最重的几个套件若碰撞到同一片，墙钟会白白翻倍。
if [ "$SHARDS" -gt 1 ]; then
    python3 - "$BINLIST" "$SEL_LIST" "$SHARDS" "$SHARD" <<'PY'
import os, re, sys

src, dst, shards, shard = sys.argv[1], sys.argv[2], int(sys.argv[3]), int(sys.argv[4])
WEIGHTS = {
    "core_std": 170, "ffi": 163, "split_core": 128, "lxui": 106, "dsl_config": 88,
    "http2": 79, "net": 68, "unwind_scalar_frame": 60, "unwind_frame_chain": 51,
    "lx": 51, "test_parallel": 49, "dyn_trait": 47, "rawbuf": 44, "git_deps": 40,
    "errdefer": 36, "pkgtest": 36, "trait_method_generics": 35, "globals": 31,
    "unwind_try_early": 28, "ui_dsl": 27, "trait_generics": 27, "args_cli": 26,
    "vec_init": 26, "trait_assoc": 25, "dyn_owned": 24, "int_widths": 24,
    "rawbuf_ffi": 24, "unwind_addr_frame": 23, "tls_single_frame": 22,
    "unwind_empty_frame": 22, "zero_alloc": 22, "http_keepalive": 22,
    "unwind_prescan": 21, "isize_usize": 20, "test_snapshot": 18, "num_promo": 18,
}

def weight(bin_path):
    base = os.path.splitext(os.path.basename(bin_path.replace("\\", "/")))[0]
    stem = re.sub(r"-[0-9a-f]{16}$", "", base)  # cargo 的 -<hash> 后缀每次构建都会变
    return WEIGHTS.get(stem, 6)

with open(src, encoding="utf-8") as f:
    bins = [line.rstrip("\r\n") for line in f if line.strip()]

# LPT：重的先放，每次放进当前总负载最小的一片（并列取编号小的）。
loads = [0] * shards
choice = {}
for b in sorted(bins, key=lambda p: (-weight(p), p)):
    target = min(range(shards), key=lambda i: (loads[i], i))
    loads[target] += weight(b)
    choice[b] = target

picked = [b for b in bins if choice[b] == shard - 1]
with open(dst, "w", encoding="utf-8", newline="\n") as f:
    for b in picked:
        f.write(b + "\n")
PY
else
    cp "$BINLIST" "$SEL_LIST"
fi

N="$(wc -l < "$SEL_LIST" | tr -d ' ')"
if [ "$N" -eq 0 ]; then
    echo "test-fast: 分片 ${SHARD}/${SHARDS} 没有分配到任何测试二进制（共 $N_TOTAL 个）" >&2
    exit 1
fi
if [ "${TEST_PLAN_ONLY:-0}" = "1" ]; then
    while IFS= read -r bin; do
        basename "${bin%$'\r'}"
    done < "$SEL_LIST"
    exit 0
fi

if [ "$SHARDS" -gt 1 ]; then
    SCOPE="分片 ${SHARD}/${SHARDS}"
    echo "test-fast: $N_TOTAL 个测试二进制，${SCOPE}（本片 $N 个），并行度 ${PARALLEL}×${THREADS}，LX_OPT_LEVEL=${OPT}，profile=$PROFILE"
else
    SCOPE="全部"
    echo "test-fast: $N_TOTAL 个测试二进制，并行度 ${PARALLEL}×${THREADS}，LX_OPT_LEVEL=${OPT}，profile=$PROFILE"
fi

# 每个 worker 跑一个二进制（Python 包装：跨平台量墙钟、传 -O0 环境变量、写单独的
# 耗时/失败/日志文件，避免多进程并发追加同一个文件在 Windows 上抢锁）：
#   <name>.log   测试输出（失败时打印尾部）
#   <name>.time  「墙钟秒\t退出码」一行，供最终汇总
#   <name>.fail  存在即该二进制失败，内容为可执行文件路径
cat > "$LOGDIR/worker.py" <<'PY'
import os, signal, subprocess, sys, time

bin_path, opt, threads, log_dir, timeout_s = sys.argv[1:6]
timeout_s = float(timeout_s or "0")
name = os.path.basename(bin_path.replace("\\", "/"))
env = dict(os.environ)
env["LX_OPT_LEVEL"] = opt
start = time.time()
timed_out = False
with open(os.path.join(log_dir, name + ".log"), "wb") as log:
    proc = subprocess.Popen(
        [bin_path, "--test-threads=" + threads],
        stdout=log, stderr=subprocess.STDOUT, env=env,
        start_new_session=(os.name != "nt"),
    )
    try:
        rc = proc.wait(timeout=timeout_s if timeout_s > 0 else None)
    except subprocess.TimeoutExpired:
        timed_out = True
        # 测试二进制会起 lx/cc 子进程；POSIX 杀整个进程组，Windows 用 taskkill /T 杀树。
        try:
            if os.name == "nt":
                subprocess.call(["taskkill", "/F", "/T", "/PID", str(proc.pid)],
                                stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
            else:
                os.killpg(os.getpgid(proc.pid), signal.SIGKILL)
        except Exception:
            pass
        try:
            proc.kill()
        except Exception:
            pass
        try:
            proc.wait(timeout=10)
        except Exception:
            pass
        rc = 124
        log.write(f"\ntest-fast: TIMEOUT after {timeout_s:.0f}s (TEST_TIMEOUT)\n".encode())
elapsed = time.time() - start
with open(os.path.join(log_dir, name + ".time"), "w", encoding="utf-8", newline="\n") as f:
    f.write(f"{elapsed:.2f}\t{rc}\n")
if rc != 0:
    with open(os.path.join(log_dir, name + ".fail"), "w", encoding="utf-8", newline="\n") as f:
        f.write(bin_path + "\n")
suffix = " (timeout)" if timed_out else ""
print(f"test-fast: [{elapsed:6.1f}s] rc={rc} {name}{suffix}", flush=True)
PY

# 运行阶段墙钟起点（编译不计入）。
RUN_START="$(python3 -c 'import time; print(time.time())' | tr -d '\r')"
cat "$SEL_LIST" | xargs -P "$PARALLEL" -I{} python3 "$LOGDIR/worker.py" {} "$OPT" "$THREADS" "$LOGDIR" "$TIMEOUT"

# 耗时汇总：按墙钟降序打印本片全部二进制，附运行墙钟 / 二进制耗时合计 / 并行度。
python3 - "$LOGDIR" "$RUN_START" "$PARALLEL" "$THREADS" "$OPT" "$SCOPE" <<'PY'
import glob, os, sys, time

log_dir, start, parallel, threads, opt, scope = sys.argv[1:7]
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
print(f"test-fast: 耗时统计（{scope}，并行度 {parallel}×{threads}，LX_OPT_LEVEL={opt}，按耗时降序）：")
for sec, rc, name in rows:
    print(f"  {sec:7.2f}s  {'ok  ' if rc == 0 else 'FAIL'}  {name}")
speedup = total / wall if wall > 0 else 0.0
print(f"test-fast: {scope} {len(rows)} 个二进制（{failed} 失败），运行墙钟 {wall:.1f}s，"
      f"二进制耗时合计 {total:.1f}s，并行度 {speedup:.2f}×")
PY

FAILED="$(ls "$LOGDIR"/*.fail 2>/dev/null | wc -l | tr -d ' ')"
if [ "$FAILED" -ne 0 ]; then
    echo "test-fast: ${SCOPE} $FAILED 个测试二进制失败：" >&2
    for f in $(ls "$LOGDIR"/*.fail 2>/dev/null | sort); do
        bin="$(cat "$f")"
        echo "=== $bin ===" >&2
        tail -n 120 "$LOGDIR/$(basename "$f" .fail).log" >&2 2>/dev/null || true
        echo "$bin" >&2
    done
    exit 1
fi
echo "test-fast: ${SCOPE} $N 个二进制全部通过"