#!/bin/sh
# bench.sh -- bench_stress.lx full optimization level cold/hot compile timing
#
# Usage: cd ~/shared/liuxing-lang && sh examples/bench/bench.sh

set -e

REPO="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$REPO"
source env.sh 2>/dev/null || true

EXAMPLE="examples/bench/bench_stress.lx"
C_OUT="/tmp/bench_stress.c"
BIN="/tmp/bench_stress"

now() { python3 -c "import time; print(time.time())"; }
elapsed() { python3 -c "import sys; s,e=sys.stdin.read().split(); print(f'{float(e)-float(s):.2f}')"; }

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
cargo build -p lx 2>&1 | tail -1
E=$(now)
echo "$S $E" | elapsed | tr -d '\n'
echo "s"

printf "  lx -> C:       "
S=$(now)
./lx.sh build "$EXAMPLE" --emit-c --c "$C_OUT" >/dev/null 2>&1
E=$(now)
echo "$S $E" | elapsed | tr -d '\n'
echo "s"

echo ""
table_head

for LEVEL in $LEVELS; do
    printf "  %-6s | " "-$LEVEL"
    S=$(now)
    cc -"$LEVEL" -o "$BIN" "$C_OUT" -lm 2>/dev/null
    E=$(now)
    CC=$(echo "$S $E" | elapsed)
    printf "%-7s | " "${CC}s"

    RUN=$( { S2=$(now); "$BIN" >/dev/null 2>&1; E2=$(now); echo "$S2 $E2" | elapsed; } 2>/dev/null )
    printf "%s\n" "${RUN}s"
done

echo ""

# ---- Hot ----
echo "--- Hot (compiler ready, rebuild example only) ---"

printf "  lx -> C:       "
S=$(now)
./lx.sh build "$EXAMPLE" --emit-c --c "$C_OUT" >/dev/null 2>&1
E=$(now)
echo "$S $E" | elapsed | tr -d '\n'
echo "s"

echo ""
table_head

for LEVEL in $LEVELS; do
    printf "  %-6s | " "-$LEVEL"
    S=$(now)
    cc -"$LEVEL" -o "$BIN" "$C_OUT" -lm 2>/dev/null
    E=$(now)
    CC=$(echo "$S $E" | elapsed)
    printf "%-7s | " "${CC}s"

    RUN=$( { S2=$(now); "$BIN" >/dev/null 2>&1; E2=$(now); echo "$S2 $E2" | elapsed; } 2>/dev/null )
    printf "%s\n" "${RUN}s"
done

echo ""
echo "=== done ==="
