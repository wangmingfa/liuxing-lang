#!/bin/sh
# bench.sh -- bench_stress.lx full optimization level cold/hot compile timing
#
# Usage: cd ~/shared/liuxing-lang && sh examples/bench/bench.sh
#
# 编译或运行失败时把完整诊断打到 stderr 并以非零码退出，不再静默吞错。

set -e

REPO="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$REPO"
source env.sh 2>/dev/null || true

EXAMPLE="examples/bench/bench_stress.lx"
C_OUT="/tmp/bench_stress.c"
BIN="/tmp/bench_stress"

now() { python3 -c "import time; print(time.time())"; }
elapsed() { python3 -c "import sys; s,e=sys.stdin.read().split(); print(f'{float(e)-float(s):.2f}')"; }

# 执行一条命令：成功时丢弃输出（benchmark 只要计时），失败时把完整输出打到
# stderr 并以命令原退出码退出。修复前这些地方用 `>/dev/null 2>&1` 或管道
# `| tail -1` 把诊断吞掉，编译失败只能看到脚本无声中断、看不到任何错误。
ensure() {
    desc=$1
    shift
    if _out=$("$@" 2>&1); then
        return 0
    else
        _rc=$?
        printf '\n[FAIL] %s (exit %d)\n' "$desc" "$_rc" >&2
        printf '%s\n' "$_out" >&2
        exit "$_rc"
    fi
}

# Fixed column widths shared by the header, separator and data rows so the
# vertical bars always line up, whatever the measured values are.
table_head() {
    printf "  %-6s | %-7s | %s\n" "level" "cc time" "run time"
    printf "  %-6s | %-7s | %s\n" "------" "-------" "--------"
}

LEVELS="O0 O1 O2 O3 Os Oz"

echo "=== bench_stress.lx full optimization timing ==="
echo ""

# ---- Cold ----
echo "--- Cold (delete target + rebuild compiler, once) ---"

rm -rf target

printf "  compiler build: "
S=$(now)
ensure "compiler build (cargo build -p lx)" cargo build -p lx
E=$(now)
echo "$S $E" | elapsed | tr -d '\n'
echo "s"

printf "  lx -> C:       "
S=$(now)
ensure "lx build --emit-c ($EXAMPLE)" ./lx.sh build "$EXAMPLE" --emit-c --c "$C_OUT"
E=$(now)
echo "$S $E" | elapsed | tr -d '\n'
echo "s"

echo ""
table_head

for LEVEL in $LEVELS; do
    printf "  %-6s | " "-$LEVEL"
    S=$(now)
    ensure "cc -$LEVEL ($C_OUT)" cc -"$LEVEL" -o "$BIN" "$C_OUT" -lm
    E=$(now)
    CC=$(echo "$S $E" | elapsed)
    printf "%-7s | " "${CC}s"

    S2=$(now)
    if _run_out=$("$BIN" 2>&1); then
        :
    else
        _rc=$?
        printf '\n[FAIL] 运行 %s (exit %d)\n' "$BIN" "$_rc" >&2
        printf '%s\n' "$_run_out" >&2
        exit "$_rc"
    fi
    E2=$(now)
    RUN=$(echo "$S2 $E2" | elapsed)
    printf "%s\n" "${RUN}s"
done

echo ""

# ---- Hot ----
echo "--- Hot (compiler ready, rebuild example only) ---"

printf "  lx -> C:       "
S=$(now)
ensure "lx build --emit-c ($EXAMPLE)" ./lx.sh build "$EXAMPLE" --emit-c --c "$C_OUT"
E=$(now)
echo "$S $E" | elapsed | tr -d '\n'
echo "s"

echo ""
table_head

for LEVEL in $LEVELS; do
    printf "  %-6s | " "-$LEVEL"
    S=$(now)
    ensure "cc -$LEVEL ($C_OUT)" cc -"$LEVEL" -o "$BIN" "$C_OUT" -lm
    E=$(now)
    CC=$(echo "$S $E" | elapsed)
    printf "%-7s | " "${CC}s"

    S2=$(now)
    if _run_out=$("$BIN" 2>&1); then
        :
    else
        _rc=$?
        printf '\n[FAIL] 运行 %s (exit %d)\n' "$BIN" "$_rc" >&2
        printf '%s\n' "$_run_out" >&2
        exit "$_rc"
    fi
    E2=$(now)
    RUN=$(echo "$S2 $E2" | elapsed)
    printf "%s\n" "${RUN}s"
done

echo ""
echo "=== done ==="
