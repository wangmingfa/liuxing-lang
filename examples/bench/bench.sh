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
echo "  level | cc time | run time"
echo "  ------ | ------- | -------"

for LEVEL in $LEVELS; do
    printf "  -%s   | " "$LEVEL"
    S=$(now)
    cc -"$LEVEL" -o "$BIN" "$C_OUT" -lm 2>/dev/null
    E=$(now)
    CC=$(echo "$S $E" | elapsed)
    printf "%ss | " "$CC"

    RUN=$( { S2=$(now); "$BIN" >/dev/null 2>&1; E2=$(now); echo "$S2 $E2" | elapsed; } 2>/dev/null )
    printf "%ss\n" "$RUN"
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
echo "  level | cc time | run time"
echo "  ------ | ------- | -------"

for LEVEL in $LEVELS; do
    printf "  -%s   | " "$LEVEL"
    S=$(now)
    cc -"$LEVEL" -o "$BIN" "$C_OUT" -lm 2>/dev/null
    E=$(now)
    CC=$(echo "$S $E" | elapsed)
    printf "%ss | " "$CC"

    RUN=$( { S2=$(now); "$BIN" >/dev/null 2>&1; E2=$(now); echo "$S2 $E2" | elapsed; } 2>/dev/null )
    printf "%ss\n" "$RUN"
done

echo ""
echo "=== done ==="
