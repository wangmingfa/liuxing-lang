#!/usr/bin/env bash
# check-quick.sh —— 本地「3 分钟快检」一键脚本（AGENTS.md「门禁分两级」第一级的实现）。
#
# 做什么（按顺序，任何一步失败 → 退出码非 0；全量门禁不在这里跑，交给 GitHub CI）：
#   1. cargo build -p lx（增量；同一 worktree 有热缓存时只编改动）
#   2. 便宜检查（合计 <10 秒）：AIGC grep、cargo fmt --check、lx reference --check
#      （改了 core/ 或 crates/lx/src 时必跑，其余可用 QUICK_ALL=1 强制）、
#      改过的 .lx 的 lx fmt --check
#   3. 只查改过的文档（docs/tutorial|docs/design 下改过的 .md）：
#      ./target/debug/lx check <md…> --verify-output（不跑 86 文件全量）
#   4. 定向测试：命令行给的分组/套件，一次编好、并行跑完、LX_OPT_LEVEL=0
#      （与 test-fast.sh 同口径，只是只挑受影响的套件）
#
# 改过的文件由 git 自动算：相对默认基准（@{upstream} → origin/main → main）的 merge-base
# 到工作区（含已暂存、未跟踪）的差集，所以提交前跑最准；也可用 QUICK_BASE=<ref> 指定。
#
# 用法：
#   ./scripts/check-quick.sh --list              # 看可选分组与全部套件
#   ./scripts/check-quick.sh @tls                # 改 TLS/HTTPS/HTTP2 时
#   ./scripts/check-quick.sh @platform linc      # 分组与单个套件可混着给
#   ./scripts/check-quick.sh --only-checks       # 只改文档/规则：不跑测试
#   QUICK_BASE=HEAD~3 ./scripts/check-quick.sh ffi
#
# 环境变量：
#   QUICK_BUDGET        总预算秒数（默认 180；超了在结尾明确告警「套件选重了」）
#   QUICK_TEST_TIMEOUT  单个测试套件超时秒数（默认 240；超时判失败）
#   QUICK_TEST_THREADS  单个测试二进制内的线程数（默认 4）
#   QUICK_PARALLEL      同时跑几个测试二进制（默认 min(核数, 4)）
#   QUICK_BASE          改动对比的基准 ref（默认 @{upstream} → origin/main → main）
#   QUICK_ALL=1         没改对应文件也强制跑 reference --check 与改过文件无关的便宜项
#   LX_OPT_LEVEL        测试内部 lx 的 cc 优化级别（默认 0，同 test-fast.sh）
#
# 退出码：0 = 全绿（超出 QUICK_BUDGET 只告警不改退出码）；1 = 有检查或测试失败；
#         2 = 用法/环境错误。

set -uo pipefail

SCRIPT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd -- "$SCRIPT_DIR/.." && pwd)"
cd "$REPO_ROOT" || exit 2
# shellcheck disable=SC1091
source "$REPO_ROOT/env.sh"

BUDGET="${QUICK_BUDGET:-180}"
TEST_TIMEOUT="${QUICK_TEST_TIMEOUT:-240}"
TEST_THREADS="${QUICK_TEST_THREADS:-4}"
OPT="${LX_OPT_LEVEL:-0}"
RUN_TESTS=1

TESTS_DIR="$REPO_ROOT/crates/lx/tests"
# 分组（@名）与 AGENTS.md「模块→套件」对照表保持一致：
#   TLS / HTTPS / HTTP2 → @tls；lxpf / lxui 窗口与平台层 → @platform；
#   GC → @gc；文档块 → @docs；Linc → linc；FFI → ffi。
GROUP_MEMBERS() {
    case "$1" in
        "@tls")      echo "tls tls_server http_server http2 http_keepalive http_unix" ;;
        "@platform") echo "platform_ffi lxui" ;;
        "@gc")       echo "gc_generational gc_safepoint" ;;
        "@docs")     echo "doc_verify doc_core_subset" ;;
        *)           echo "" ;;
    esac
}

list_suites() {
    echo "check-quick: 分组（@开头，展开为若干套件）："
    for g in @tls @platform @gc @docs; do
        printf '  %-10s %s\n' "$g" "$(GROUP_MEMBERS "$g")"
    done
    echo "check-quick: 全部测试套件（crates/lx/tests/*.rs）："
    ( cd "$TESTS_DIR" && ls *.rs 2>/dev/null | sed 's/\.rs$//' | sort | tr '\n' ' '; echo )
    echo "check-quick: 也可直接给单个套件名，如 ffi / linc / option_surface；--only-checks 跳过测试。"
}

usage() {
    awk 'NR > 1 && /^#/ { sub(/^# ?/, ""); print; next } NR > 1 { exit }' "${BASH_SOURCE[0]}"
}

REQUESTED=()
while [ $# -gt 0 ]; do
    case "$1" in
        -h|--help)     usage; exit 0 ;;
        --list)        list_suites; exit 0 ;;
        -c|--only-checks|--no-tests) RUN_TESTS=0 ;;
        --)            shift; while [ $# -gt 0 ]; do REQUESTED+=("$1"); shift; done; break ;;
        -*)            echo "check-quick: 未知选项 $1（--help 查看用法）" >&2; exit 2 ;;
        *)             REQUESTED+=("$1") ;;
    esac
    shift
done

# 展开分组 + 校验套件名 + 去重（保序）。
SUITES=()
add_suite() {
    local s="$1" existing
    if [ ! -f "$TESTS_DIR/$s.rs" ]; then
        echo "check-quick: 未知测试套件「${s}」（./scripts/check-quick.sh --list 看可选）" >&2
        exit 2
    fi
    for existing in ${SUITES[@]+"${SUITES[@]}"}; do
        [ "$existing" = "$s" ] && return 0
    done
    SUITES+=("$s")
}
if [ "$RUN_TESTS" = "1" ]; then
    for req in ${REQUESTED[@]+"${REQUESTED[@]}"}; do
        case "$req" in
            @*)
                members="$(GROUP_MEMBERS "$req")"
                if [ -z "$members" ]; then
                    echo "check-quick: 未知分组「${req}」（可选：@tls @platform @gc @docs）" >&2
                    exit 2
                fi
                for s in $members; do add_suite "$s"; done
                ;;
            *) add_suite "$req" ;;
        esac
    done
    if [ "${#SUITES[@]}" -eq 0 ]; then
        echo "check-quick: 需要至少一个分组或套件（如 @tls、ffi、linc）；只查文档/规则请加 --only-checks" >&2
        echo "check-quick: ./scripts/check-quick.sh --list 查看全部可选" >&2
        exit 2
    fi
else
    if [ "${#REQUESTED[@]}" -gt 0 ]; then
        echo "check-quick: --only-checks 时不要再给测试套件（收到：${REQUESTED[*]}）" >&2
        exit 2
    fi
fi

# 跨平台小工具：秒表（python3 已是本仓库脚本的既有依赖，test-fast.sh 同样用）。
NOWS="$(python3 -c 'import time; print(f"{time.time():.2f}")')"
NOW() { python3 -c 'import time; print(f"{time.time():.2f}")'; }
SINCE() { python3 -c "import time; print(f'{time.time() - float($1):.1f}')"; }

# 结果表：每行「ok|FAIL<TAB>标签<TAB>秒数」，结束时统一打印（也写 stderr 便于一眼看）。
RESULTS="$(mktemp)"
trap 'rm -rf "$RESULTS" "${WORKDIR:-}"' EXIT
FAILURES=0
record() { # record <ok|FAIL> <label> <seconds>
    printf '%s\t%s\t%s\n' "$1" "$2" "$3" >> "$RESULTS"
    if [ "$1" = "ok" ]; then
        echo "check-quick:   ✓ ${2}（${3}s）"
    else
        echo "check-quick:   ✗ ${2}（${3}s）"
        FAILURES=$((FAILURES + 1))
    fi
}

echo "check-quick: 本地 3 分钟快检（预算 ${BUDGET}s；全量门禁在 GitHub CI，本地不跑）"

# ── 改过的文件（git 自动算）─────────────────────────────────────────────────
CHANGED_MD=()   # docs/tutorial、docs/design 下改过的 .md
CHANGED_LX=()   # 改过的 .lx
RUST_CHANGED=0  # 改了 .rs / Cargo.toml
CORE_OR_SRC=0   # 改了 core/ 或 crates/lx/src（触发 reference --check）
BASE_DESC="（非 git 仓库，跳过改动探测）"
if git rev-parse --is-inside-work-tree >/dev/null 2>&1; then
    BASE_COMMIT=""
    if [ -n "${QUICK_BASE:-}" ]; then
        BASE_COMMIT="$(git rev-parse --verify -q "${QUICK_BASE}^{commit}" || true)"
        [ -n "$BASE_COMMIT" ] || { echo "check-quick: QUICK_BASE=${QUICK_BASE} 不是有效提交" >&2; exit 2; }
    else
        for cand in '@{upstream}' 'origin/main' 'main'; do
            BASE_COMMIT="$(git rev-parse --verify -q "${cand}^{commit}" 2>/dev/null || true)"
            [ -n "$BASE_COMMIT" ] && break
        done
    fi
    if [ -n "$BASE_COMMIT" ]; then
        MERGE_BASE="$(git merge-base "$BASE_COMMIT" HEAD 2>/dev/null || echo "$BASE_COMMIT")"
        BASE_DESC="${QUICK_BASE:-$(git rev-parse --short "$BASE_COMMIT" 2>/dev/null || echo "$BASE_COMMIT")}（merge-base $(git rev-parse --short "$MERGE_BASE" 2>/dev/null || echo '?')）"
        CHANGED_LIST="$(mktemp)"
        { git diff --name-only "$MERGE_BASE"; git ls-files --others --exclude-standard; } 2>/dev/null | sort -u > "$CHANGED_LIST"
        while IFS= read -r f; do
            [ -n "$f" ] || continue
            case "$f" in
                *.rs|Cargo.toml|Cargo.lock|crates/*/Cargo.toml) RUST_CHANGED=1 ;;
                core/*|crates/lx/src/*) CORE_OR_SRC=1 ;;
            esac
            case "$f" in
                *.lx) [ -f "$f" ] && CHANGED_LX+=("$f") ;;
            esac
            case "$f" in
                docs/tutorial/*.md|docs/design/*.md) [ -f "$f" ] && CHANGED_MD+=("$f") ;;
            esac
        done < "$CHANGED_LIST"
        rm -f "$CHANGED_LIST"
    fi
fi
echo "check-quick: 改动基准：${BASE_DESC}；改过 md ${#CHANGED_MD[@]} 个、.lx ${#CHANGED_LX[@]} 个$( [ "$RUST_CHANGED" = "1" ] && echo "、含 Rust 改动" )$( [ "$CORE_OR_SRC" = "1" ] && echo "、含 core/ 或编译器源码改动" )"

# ── 1. 增量编译 lx ──────────────────────────────────────────────────────────
T="$(NOW)"
echo "check-quick: ▸ cargo build -p lx（增量）…"
if cargo build -p lx --locked; then
    record ok "cargo build -p lx" "$(SINCE "$T")"
else
    record FAIL "cargo build -p lx" "$(SINCE "$T")"
    echo "check-quick: 编译失败，后面的检查没有意义，直接中止。" >&2
    exit 1
fi
LX_BIN="$CARGO_TARGET_DIR/debug/lx"
[ -x "$LX_BIN" ] || LX_BIN="$LX_BIN.exe"
if [ ! -x "$LX_BIN" ]; then
    echo "check-quick: 找不到刚编好的 lx 可执行文件（$CARGO_TARGET_DIR/debug/lx）" >&2
    exit 2
fi
export LX_BIN

# ── 2. 便宜检查（合计 <10 秒）──────────────────────────────────────────────
# AIGC 标记（不在 CI 里 → 每次必跑，<1 秒）
T="$(NOW)"
AIGC_HIT="$(grep -rn '^AIGC:' docs/ README.md AGENTS.md .agents/ core/ examples/ tests/ crates/ 2>/dev/null || true)"
if [ -z "$AIGC_HIT" ]; then
    record ok "AIGC grep" "$(SINCE "$T")"
else
    record FAIL "AIGC grep（发现行首 AIGC: 标记）" "$(SINCE "$T")"
    printf '%s\n' "$AIGC_HIT" | head -20 >&2
fi

# cargo fmt（改了 Rust 才可能影响结果；没改也便宜，跑一下防漏）
T="$(NOW)"
if [ "$RUST_CHANGED" = "1" ] || [ "${QUICK_ALL:-0}" = "1" ]; then
    if cargo fmt --all --check >/dev/null 2>&1; then
        record ok "cargo fmt --all --check" "$(SINCE "$T")"
    else
        record FAIL "cargo fmt --all --check" "$(SINCE "$T")"
        cargo fmt --all --check 2>&1 | head -40 >&2 || true
    fi
else
    record ok "cargo fmt --all --check（跳过：未改 Rust）" "$(SINCE "$T")"
fi

# lx reference --check（改了 core/ 或 sema/codegen → 必跑；否则只提示）
T="$(NOW)"
if [ "$CORE_OR_SRC" = "1" ] || [ "${QUICK_ALL:-0}" = "1" ]; then
    if "$LX_BIN" reference --check >/dev/null 2>&1; then
        record ok "lx reference --check" "$(SINCE "$T")"
    else
        record FAIL "lx reference --check" "$(SINCE "$T")"
        "$LX_BIN" reference --check 2>&1 | tail -30 >&2 || true
    fi
else
    record ok "lx reference --check（跳过：未改 core/ 与编译器源码）" "$(SINCE "$T")"
fi

# lx fmt --check（只查改过的 .lx；注意必须带路径，裸 lx fmt --check 会报错）
if [ "${#CHANGED_LX[@]}" -gt 0 ] || [ "${QUICK_ALL:-0}" = "1" ]; then
    T="$(NOW)"
    if [ "${#CHANGED_LX[@]}" -gt 0 ]; then
        FMT_TARGETS=("${CHANGED_LX[@]}")
        FMT_LABEL="lx fmt --check（${#CHANGED_LX[@]} 个改过的 .lx）"
    else
        FMT_TARGETS=(core/*.lx)
        FMT_LABEL="lx fmt --check（QUICK_ALL：core/*.lx）"
    fi
    if "$LX_BIN" fmt --check "${FMT_TARGETS[@]}" >/dev/null 2>&1; then
        record ok "$FMT_LABEL" "$(SINCE "$T")"
    else
        record FAIL "$FMT_LABEL" "$(SINCE "$T")"
        "$LX_BIN" fmt --check "${FMT_TARGETS[@]}" 2>&1 | tail -20 >&2 || true
    fi
fi

# ── 3. 只查改过的文档（docs/tutorial、docs/design）─────────────────────────
if [ "${#CHANGED_MD[@]}" -gt 0 ]; then
    T="$(NOW)"
    if "$LX_BIN" check "${CHANGED_MD[@]}" --verify-output >/dev/null 2>&1; then
        record ok "文档块检查（${#CHANGED_MD[@]} 个改过的 md，--verify-output）" "$(SINCE "$T")"
    else
        record FAIL "文档块检查（${#CHANGED_MD[@]} 个改过的 md，--verify-output）" "$(SINCE "$T")"
        "$LX_BIN" check "${CHANGED_MD[@]}" --verify-output 2>&1 | tail -60 >&2 || true
    fi
fi

# ── 4. 定向测试（一次编好、并行跑；与 test-fast.sh 同口径）──────────────────
if [ "$RUN_TESTS" = "1" ]; then
    echo "check-quick: ▸ 编译定向测试套件（${#SUITES[@]} 个：${SUITES[*]}）…"
    T="$(NOW)"
    WORKDIR="$(mktemp -d)"
    BINLIST="$WORKDIR/binlist.tsv"
    TEST_ARGS=()
    for s in "${SUITES[@]}"; do TEST_ARGS+=(--test "$s"); done
    set -o pipefail
    if cargo test -p lx --locked --no-run --message-format=json "${TEST_ARGS[@]}" 2>"$WORKDIR/build.err" \
        | python3 -c '
import json, sys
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
        name = (d.get("target") or {}).get("name", "?")
        print(name.replace("\t", " ") + "\t" + d["executable"].replace("\\", "/"))
' > "$BINLIST"
    then
        COMPILE_OK=1
    else
        COMPILE_OK=0
    fi
    if [ "$COMPILE_OK" != "1" ]; then
        record FAIL "编译定向测试套件（${SUITES[*]}）" "$(SINCE "$T")"
        tail -40 "$WORKDIR/build.err" >&2 2>/dev/null || true
    elif [ ! -s "$BINLIST" ]; then
        record FAIL "编译定向测试套件（解析不到测试二进制）" "$(SINCE "$T")"
    else
        record ok "编译定向测试套件（${#SUITES[@]} 个）" "$(SINCE "$T")"
        # 并行度：min(核数, 4, 套件数)
        CORES="$(nproc 2>/dev/null || getconf _NPROCESSORS_ONLN 2>/dev/null || echo 4)"
        PARALLEL="${QUICK_PARALLEL:-$CORES}"
        [ "$PARALLEL" -gt 4 ] && PARALLEL=4
        [ "$PARALLEL" -gt "${#SUITES[@]}" ] && PARALLEL="${#SUITES[@]}"
        [ "$PARALLEL" -lt 1 ] && PARALLEL=1
        echo "check-quick: ▸ 并行跑 ${#SUITES[@]} 个套件（并行度 ${PARALLEL}×${TEST_THREADS}，LX_OPT_LEVEL=${OPT}，单套件超时 ${TEST_TIMEOUT}s）…"
        T="$(NOW)"
        cat > "$WORKDIR/worker.py" <<'PY'
import os, signal, subprocess, sys, time

repo_root, bin_path, name, opt, threads, log_dir, timeout_s = sys.argv[1:8]
timeout_s = float(timeout_s or "0")
env = dict(os.environ)
env["LX_OPT_LEVEL"] = opt
start = time.time()
timed_out = False
with open(os.path.join(log_dir, name + ".log"), "wb") as log:
    proc = subprocess.Popen(
        [bin_path, "--test-threads=" + threads],
        stdout=log, stderr=subprocess.STDOUT, env=env, cwd=repo_root,
        start_new_session=(os.name != "nt"),
    )
    try:
        rc = proc.wait(timeout=timeout_s if timeout_s > 0 else None)
    except subprocess.TimeoutExpired:
        timed_out = True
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
        log.write(f"\ncheck-quick: TIMEOUT after {timeout_s:.0f}s (QUICK_TEST_TIMEOUT)\n".encode())
elapsed = time.time() - start
with open(os.path.join(log_dir, name + ".res"), "w", encoding="utf-8", newline="\n") as f:
    f.write(f"{rc}\t{elapsed:.1f}\n")
suffix = " (timeout)" if timed_out else ""
print(f"check-quick:   · [{elapsed:6.1f}s] rc={rc} {name}{suffix}", flush=True)
PY
        # 并行拉起 worker（python 线程池驱动子进程，避开 xargs 在 Windows/空格路径上的坑）
        # 入参：workdir repo_root opt threads timeout parallel binlist
        cat > "$WORKDIR/runner.py" <<'PY'
import subprocess, sys
from concurrent.futures import ThreadPoolExecutor

workdir, repo_root, opt, threads, timeout_s, parallel, binlist = sys.argv[1:8]
rows = []
with open(binlist, encoding="utf-8") as f:
    for line in f:
        line = line.rstrip("\r\n")
        if line:
            name, bin_path = line.split("\t", 1)
            rows.append((name, bin_path))


def run(row):
    name, bin_path = row
    return subprocess.call([
        sys.executable, workdir + "/worker.py", repo_root, bin_path, name,
        opt, threads, workdir, timeout_s,
    ])


with ThreadPoolExecutor(max_workers=max(1, int(parallel))) as ex:
    list(ex.map(run, rows))
PY
        python3 "$WORKDIR/runner.py" "$WORKDIR" "$REPO_ROOT" "$OPT" "$TEST_THREADS" "$TEST_TIMEOUT" "$PARALLEL" "$BINLIST"
        # 汇总：每个套件一条 record；失败时打印日志尾部
        while IFS=$'\t' read -r name bin; do
            [ -n "$name" ] || continue
            RES="$WORKDIR/$name.res"
            if [ -f "$RES" ]; then
                RC="$(cut -f1 "$RES")"; SEC="$(cut -f2 "$RES")"
            else
                RC=1; SEC="?"
            fi
            if [ "$RC" = "0" ]; then
                record ok "test $name" "$SEC"
            else
                record FAIL "test ${name}（rc=${RC}）" "$SEC"
                echo "--- $name 失败输出（尾部 80 行）---" >&2
                tail -n 80 "$WORKDIR/$name.log" >&2 2>/dev/null || true
            fi
        done < "$BINLIST"
    fi
fi

# ── 汇总 ────────────────────────────────────────────────────────────────────
TOTAL="$(SINCE "$NOWS")"
echo "check-quick: ── 汇总 ──"
while IFS=$'\t' read -r st label sec; do
    [ -n "$st" ] || continue
    printf '  %s  %-52s %6ss\n' "$( [ "$st" = ok ] && echo '✓' || echo '✗' )" "$label" "$sec"
done < "$RESULTS"
OVER="$(python3 -c "t=float('$TOTAL'); b=float('$BUDGET'); print(f'{t-b:.0f}' if t > b else '0')")"
if [ "$FAILURES" -ne 0 ]; then
    echo "check-quick: ✗ ${FAILURES} 项失败，总耗时 ${TOTAL}s" >&2
    exit 1
fi
if [ "$OVER" != "0" ]; then
    echo "check-quick: ✓ 全绿，但总耗时 ${TOTAL}s 超出 ${BUDGET}s 预算 ${OVER}s —— 套件选重了："
    echo "check-quick:   按 AGENTS.md 收窄到受影响的 1–3 个套件（或拆成两轮），全量交给 GitHub CI。"
else
    REMAIN="$(python3 -c 'import sys; print("{:.0f}".format(float(sys.argv[1]) - float(sys.argv[2])))' "$BUDGET" "$TOTAL")"
echo "check-quick: ✓ 全绿，总耗时 ${TOTAL}s，在 ${BUDGET}s 预算内（余 ${REMAIN}s）。"
fi
exit 0