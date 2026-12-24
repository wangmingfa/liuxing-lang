#!/usr/bin/env bash
# 运行 Rust 与 Lx 的同名 benchmark 套件，并在 stdout 打印并排对比表。
# 用法：./bench-compare.sh [--samples N] [--warmup-ms N] [--sample-ms N]
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
cd "$ROOT"

SAMPLES=10
WARMUP_MS=100
SAMPLE_MS=50

usage() {
    cat <<'USAGE'
用法: ./bench-compare.sh [选项]

运行 examples/bench/ 下的 Lx 基准与 examples/bench/rust/ 下的 Rust 基准，
逐项比较 median_ns 并打印 Rust 相对 Lx 快/慢的百分比。

选项:
  --samples N      采样批数（默认 10，与 lx bench 一致）
  --warmup-ms N    热身毫秒数（默认 100）
  --sample-ms N    单批采样目标毫秒数（默认 50）
  -h, --help       显示本帮助

示例:
  ./bench-compare.sh
  ./bench-compare.sh --samples 3 --warmup-ms 10 --sample-ms 5
USAGE
}

is_uint() {
    case "${1:-}" in
        ''|*[!0-9]*) return 1 ;;
        *) return 0 ;;
    esac
}

while [ "$#" -gt 0 ]; do
    case "$1" in
        --samples)
            [ "$#" -ge 2 ] || { echo "error: \`--samples\` 需要一个正整数" >&2; exit 2; }
            SAMPLES="$2"; shift 2 ;;
        --samples=*) SAMPLES="${1#*=}"; shift ;;
        --warmup-ms)
            [ "$#" -ge 2 ] || { echo "error: \`--warmup-ms\` 需要一个非负整数" >&2; exit 2; }
            WARMUP_MS="$2"; shift 2 ;;
        --warmup-ms=*) WARMUP_MS="${1#*=}"; shift ;;
        --sample-ms)
            [ "$#" -ge 2 ] || { echo "error: \`--sample-ms\` 需要一个非负整数" >&2; exit 2; }
            SAMPLE_MS="$2"; shift 2 ;;
        --sample-ms=*) SAMPLE_MS="${1#*=}"; shift ;;
        -h|--help) usage; exit 0 ;;
        *) echo "error: 未知选项 \`$1\`（用 --help 查看用法）" >&2; exit 2 ;;
    esac
done

is_uint "$SAMPLES" && [ "$SAMPLES" -ge 1 ] || { echo "error: \`--samples\` 需要一个正整数" >&2; exit 2; }
is_uint "$WARMUP_MS" || { echo "error: \`--warmup-ms\` 需要一个非负整数" >&2; exit 2; }
is_uint "$SAMPLE_MS" || { echo "error: \`--sample-ms\` 需要一个非负整数" >&2; exit 2; }

# 避免调用方 shell 的优化级别/基准预算环境变量干扰本次对比。
unset LX_OPT_LEVEL LX_BENCH_SAMPLES LX_BENCH_WARMUP_MS LX_BENCH_SAMPLE_MS \
      LX_BENCH_REPORT LX_BENCH_ALLOCS LX_ALLOC_STATS 2>/dev/null || true

if [ -f "$ROOT/env.sh" ]; then
    # shellcheck source=/dev/null
    source "$ROOT/env.sh"
fi

if ! command -v cargo >/dev/null 2>&1; then
    echo "error: 找不到 cargo，请先配置 Rust 工具链或 source env.sh" >&2
    exit 1
fi
if ! command -v python3 >/dev/null 2>&1; then
    echo "error: 找不到 python3，无法生成对比表格" >&2
    exit 1
fi

TMP_DIR="$(mktemp -d "${TMPDIR:-/tmp}/lx-bench-compare.XXXXXX")"
trap 'rm -rf "$TMP_DIR"' EXIT

progress() {
    printf 'bench-compare: %s\n' "$*" >&2
}

LX_TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"
LX_BIN="$LX_TARGET_DIR/debug/lx"
RUST_TARGET_DIR="${BENCH_RUST_TARGET_DIR:-$ROOT/target/bench-rust}"
RUST_BIN="$RUST_TARGET_DIR/release/lx-bench-rs"
if [ ! -x "$RUST_BIN" ] && [ -x "$RUST_BIN.exe" ]; then
    RUST_BIN="$RUST_BIN.exe"
fi

progress "构建 lx 与 Rust benchmark（Rust: release / opt-level=2）…"
if ! cargo build -p lx >"$TMP_DIR/lx-build.out" 2>"$TMP_DIR/lx-build.err"; then
    cat "$TMP_DIR/lx-build.err" >&2
    exit 1
fi
if [ ! -x "$LX_BIN" ]; then
    echo "error: 未找到 lx 二进制：$LX_BIN" >&2
    exit 1
fi
if ! CARGO_TARGET_DIR="$RUST_TARGET_DIR" cargo build --release \
        --manifest-path "$ROOT/examples/bench/rust/Cargo.toml" \
        >"$TMP_DIR/rust-build.out" 2>"$TMP_DIR/rust-build.err"; then
    cat "$TMP_DIR/rust-build.err" >&2
    exit 1
fi
if [ ! -x "$RUST_BIN" ]; then
    echo "error: 未找到 Rust benchmark 二进制：$RUST_BIN" >&2
    exit 1
fi

progress "运行 Lx benchmark（-j 1，samples=${SAMPLES}，warmup=${WARMUP_MS}ms，sample=${SAMPLE_MS}ms）…"
if ! "$LX_BIN" bench "$ROOT/examples/bench" -j 1 \
        --samples "$SAMPLES" --warmup-ms "$WARMUP_MS" --sample-ms "$SAMPLE_MS" \
        --json "$TMP_DIR/lx.json" \
        >"$TMP_DIR/lx.out" 2>"$TMP_DIR/lx.err"; then
    cat "$TMP_DIR/lx.err" >&2
    cat "$TMP_DIR/lx.out" >&2
    exit 1
fi

progress "运行 Rust benchmark（samples=${SAMPLES}，warmup=${WARMUP_MS}ms，sample=${SAMPLE_MS}ms）…"
if ! "$RUST_BIN" --samples "$SAMPLES" --warmup-ms "$WARMUP_MS" --sample-ms "$SAMPLE_MS" \
        --json "$TMP_DIR/rust.json" \
        >"$TMP_DIR/rust.out" 2>"$TMP_DIR/rust.err"; then
    cat "$TMP_DIR/rust.err" >&2
    cat "$TMP_DIR/rust.out" >&2
    exit 1
fi

progress "生成对比表格…"
python3 - "$TMP_DIR/lx.json" "$TMP_DIR/rust.json" "$SAMPLES" "$WARMUP_MS" "$SAMPLE_MS" <<'PY'
import json
import math
import sys
import unicodedata

lx_path, rust_path, samples, warmup_ms, sample_ms = sys.argv[1:6]


def load(path, label):
    try:
        with open(path, encoding="utf-8") as f:
            data = json.load(f)
    except Exception as exc:  # noqa: BLE001
        raise SystemExit(f"error: 解析 {label} 结果 {path} 失败: {exc}")
    if not isinstance(data, list):
        raise SystemExit(f"error: {label} 结果不是 JSON 数组: {path}")
    out = {}
    for row in data:
        if not isinstance(row, dict) or "name" not in row or "median_ns" not in row:
            raise SystemExit(f"error: {label} 结果缺少 name/median_ns: {row!r}")
        name = str(row["name"])
        if name in out:
            raise SystemExit(f"error: {label} 结果出现重复基准项: {name}")
        median = float(row["median_ns"])
        if not math.isfinite(median) or median <= 0.0:
            raise SystemExit(f"error: {label} 基准项 {name} 的 median_ns 非法: {median}")
        out[name] = row
    return out


lx = load(lx_path, "Lx")
rust = load(rust_path, "Rust")

lx_names = list(lx.keys())
rust_names = set(rust.keys())
missing_rust = [name for name in lx_names if name not in rust_names]
missing_lx = [name for name in rust_names if name not in lx]
if missing_rust or missing_lx:
    lines = ["error: Lx 与 Rust 的基准项集合不一致"]
    if missing_rust:
        lines.append("  Rust 缺少: " + ", ".join(missing_rust))
    if missing_lx:
        lines.append("  Lx 缺少: " + ", ".join(missing_lx))
    raise SystemExit("\n".join(lines))
if not lx_names:
    raise SystemExit("error: 没有可比较的基准项")


def disp_width(s):
    width = 0
    for ch in s:
        width += 2 if unicodedata.east_asian_width(ch) in ("W", "F") else 1
    return width


def pad(s, width):
    return s + " " * max(0, width - disp_width(s))


def fmt_ns(ns):
    if ns >= 1_000_000_000.0:
        return f"{ns / 1_000_000_000.0:.2f} s"
    if ns >= 1_000_000.0:
        return f"{ns / 1_000_000.0:.2f} ms"
    if ns >= 1_000.0:
        return f"{ns / 1_000.0:.2f} µs"
    return f"{ns:.2f} ns"


def fmt_change(lx_ns, rust_ns):
    pct = (rust_ns - lx_ns) / lx_ns * 100.0
    if abs(pct) < 0.005:
        return "持平（0.00%）"
    if pct < 0.0:
        return f"Rust 快 {-pct:.2f}%"
    return f"Rust 慢 {pct:.2f}%"


headers = ["基准项", "Lx 中位数", "Rust 中位数", "Rust 相对 Lx"]
table = []
for name in lx_names:
    lx_ns = float(lx[name]["median_ns"])
    rust_ns = float(rust[name]["median_ns"])
    table.append([name, fmt_ns(lx_ns), fmt_ns(rust_ns), fmt_change(lx_ns, rust_ns)])

widths = [max(disp_width(headers[i]), *(disp_width(row[i]) for row in table)) for i in range(4)]
print(
    f"Rust vs Lx benchmark 对比（median_ns，越低越快；Lx -j 1；"
    f"samples={samples}，warmup={warmup_ms}ms，sample={sample_ms}ms）"
)
print()
print("  ".join(pad(h, widths[i]) for i, h in enumerate(headers)).rstrip())
print("  ".join("-" * widths[i] for i in range(4)))
for row in table:
    print("  ".join(pad(cell, widths[i]) for i, cell in enumerate(row)).rstrip())
print()
print("注：百分比 = (Rust 中位数 - Lx 中位数) / Lx 中位数；Rust 数值更小为“快”，更大为“慢”。")
PY
