#!/usr/bin/env bash
# 运行 Lx 与 Rust / Go / MoonBit 的同名 benchmark 套件，并在 stdout 打印并排对比表。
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

运行 examples/bench/ 下的 Lx 基准，以及 examples/bench/{rust,go,moonbit}
下的 Rust / Go / MoonBit 同名基准，逐项比较 median_ns 并打印并排对比表。

非 Lx 语言单元格格式为「该语言中位数 ±X%」：该语言耗时 × (1 ± X%) = Lx 中位数。
  - X%（绿色）表示 Lx 比该语言快；
  + 0–10%（青色）表示 Lx 慢 10% 以内，轻微提醒；
  + 10–30%（黄色）表示 Lx 慢 10% 到 30%；
  + >30%（红色）表示 Lx 慢超过 30%。
颜色仅在 stdout 是终端时启用；NO_COLOR=1 关闭，FORCE_COLOR=1 强制启用。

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

# Go 与 MoonBit 的常见安装位置兜底（不覆盖用户显式 PATH / 环境变量）。
if [ -d "$HOME/program-language/go/bin" ]; then
    PATH="$PATH:$HOME/program-language/go/bin"
fi
if [ -d "$HOME/.moon/bin" ]; then
    PATH="$PATH:$HOME/.moon/bin"
fi
export PATH

if ! command -v cargo >/dev/null 2>&1; then
    echo "error: 找不到 cargo，请先配置 Rust 工具链或 source env.sh" >&2
    exit 1
fi
if ! command -v python3 >/dev/null 2>&1; then
    echo "error: 找不到 python3，无法生成对比表格" >&2
    exit 1
fi

GO_BIN="${BENCH_GO_BIN:-go}"
if ! command -v "$GO_BIN" >/dev/null 2>&1; then
    echo "error: 找不到 go，请安装 Go（或设置 BENCH_GO_BIN 指向 go 可执行文件）" >&2
    exit 1
fi
MOON_BIN="${BENCH_MOON_BIN:-moon}"
if ! command -v "$MOON_BIN" >/dev/null 2>&1; then
    echo "error: 找不到 moon，请安装 MoonBit（或设置 BENCH_MOON_BIN 指向 moon 可执行文件）" >&2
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
GO_BENCH_BIN="$TMP_DIR/lx-bench-go"
MOON_TARGET_DIR="${BENCH_MOON_TARGET_DIR:-$ROOT/target/bench-moonbit}"
GO_CACHE_DIR="${BENCH_GO_CACHE_DIR:-$ROOT/target/bench-go-cache}"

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

progress "构建 Go benchmark（release）…"
mkdir -p "$GO_CACHE_DIR"
if ! (cd "$ROOT/examples/bench/go" && \
        GOCACHE="$GO_CACHE_DIR" "$GO_BIN" build -trimpath -o "$GO_BENCH_BIN" .) \
        >"$TMP_DIR/go-build.out" 2>"$TMP_DIR/go-build.err"; then
    cat "$TMP_DIR/go-build.err" >&2
    cat "$TMP_DIR/go-build.out" >&2
    exit 1
fi
if [ ! -x "$GO_BENCH_BIN" ]; then
    echo "error: 未找到 Go benchmark 二进制：$GO_BENCH_BIN" >&2
    exit 1
fi

progress "构建 MoonBit benchmark（native / release）…"
if ! (cd "$ROOT/examples/bench/moonbit" && \
        "$MOON_BIN" build . --target native --release --target-dir "$MOON_TARGET_DIR") \
        >"$TMP_DIR/moonbit-build.out" 2>"$TMP_DIR/moonbit-build.err"; then
    cat "$TMP_DIR/moonbit-build.err" >&2
    cat "$TMP_DIR/moonbit-build.out" >&2
    exit 1
fi
MOONBENCH_BIN="$(awk '$2 == "native" {print $NF}' "$TMP_DIR/moonbit-build.out" | tail -n 1)"
if [ -z "$MOONBENCH_BIN" ] || [ ! -x "$MOONBENCH_BIN" ]; then
    MOONBENCH_BIN="$(find "$MOON_TARGET_DIR/native/release/build" -type f \
        \( -name 'bench-moonbit.exe' -o -name 'bench-moonbit' \) 2>/dev/null | head -n 1 || true)"
fi
if [ -z "$MOONBENCH_BIN" ] || [ ! -x "$MOONBENCH_BIN" ]; then
    cat "$TMP_DIR/moonbit-build.out" >&2
    cat "$TMP_DIR/moonbit-build.err" >&2
    echo "error: 未找到 MoonBit benchmark 可执行文件（target-dir: $MOON_TARGET_DIR）" >&2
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

progress "运行 Go benchmark（samples=${SAMPLES}，warmup=${WARMUP_MS}ms，sample=${SAMPLE_MS}ms）…"
if ! "$GO_BENCH_BIN" --samples "$SAMPLES" --warmup-ms "$WARMUP_MS" --sample-ms "$SAMPLE_MS" \
        --json "$TMP_DIR/go.json" \
        >"$TMP_DIR/go.out" 2>"$TMP_DIR/go.err"; then
    cat "$TMP_DIR/go.err" >&2
    cat "$TMP_DIR/go.out" >&2
    exit 1
fi

progress "运行 MoonBit benchmark（samples=${SAMPLES}，warmup=${WARMUP_MS}ms，sample=${SAMPLE_MS}ms）…"
if ! "$MOONBENCH_BIN" --samples "$SAMPLES" --warmup-ms "$WARMUP_MS" --sample-ms "$SAMPLE_MS" \
        >"$TMP_DIR/moonbit.json" 2>"$TMP_DIR/moonbit.err"; then
    cat "$TMP_DIR/moonbit.err" >&2
    cat "$TMP_DIR/moonbit.json" >&2
    exit 1
fi

progress "生成对比表格…"
python3 - "$TMP_DIR/lx.json" "$TMP_DIR/rust.json" "$TMP_DIR/go.json" "$TMP_DIR/moonbit.json" \
    "$SAMPLES" "$WARMUP_MS" "$SAMPLE_MS" <<'PY'
import json
import math
import os
import sys
import unicodedata


lx_path, rust_path, go_path, moonbit_path, samples, warmup_ms, sample_ms = sys.argv[1:8]

LANGUAGES = [
    ("Rust", rust_path),
    ("Go", go_path),
    ("MoonBit", moonbit_path),
]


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
results = {}
for label, path in LANGUAGES:
    data = load(path, label)
    results[label] = data
    lx_names = list(lx.keys())
    missing = [name for name in lx_names if name not in data]
    extra = [name for name in data if name not in lx]
    if missing or extra:
        lines = [f"error: Lx 与 {label} 的基准项集合不一致"]
        if missing:
            lines.append(f"  {label} 缺少: " + ", ".join(missing))
        if extra:
            lines.append(f"  Lx 缺少: " + ", ".join(extra))
        raise SystemExit("\n".join(lines))

lx_names = list(lx.keys())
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


def color_enabled():
    if os.environ.get("NO_COLOR") is not None:
        return False
    force = os.environ.get("FORCE_COLOR", "")
    if force not in ("", "0", "false", "False"):
        return True
    if os.environ.get("CLICOLOR_FORCE", "") not in ("", "0"):
        return True
    return sys.stdout.isatty()


USE_COLOR = color_enabled()
RESET = "\x1b[0m"
GREEN = "\x1b[32m"   # Lx 比该语言快
CYAN = "\x1b[36m"    # Lx 慢 0–10%（轻微提醒）
YELLOW = "\x1b[33m"  # Lx 慢 10–30%
RED = "\x1b[31m"     # Lx 慢 >30%


def paint(text, color):
    if not USE_COLOR:
        return text
    return f"{color}{text}{RESET}"


def fmt_delta_pct(lx_ns, other_ns):
    """该语言耗时 × (1 + pct/100) = Lx 中位数。"""
    pct = (lx_ns - other_ns) / other_ns * 100.0
    if abs(pct) < 0.05:
        pct = 0.0
    sign = "+" if pct >= 0.0 else "-"
    value = abs(pct)
    if abs(value - round(value)) < 0.05:
        return pct, f"{sign} {value:.0f}%"
    return pct, f"{sign} {value:.1f}%"


def delta_color(pct):
    if pct < 0.0:
        return GREEN
    if pct <= 10.0:
        return CYAN
    if pct <= 30.0:
        return YELLOW
    return RED


# 每个语言列内先把耗时左对齐到该列最大宽度，使后面的 ±X% 从同一列起点左对齐。
time_widths = {
    label: max(
        disp_width(fmt_ns(float(results[label][name]["median_ns"])))
        for name in lx_names
    )
    for label, _ in LANGUAGES
}


def fmt_other_cell(lx_ns, other_ns, label):
    time_text = fmt_ns(other_ns)
    pct, pct_text = fmt_delta_pct(lx_ns, other_ns)
    time_pad = " " * max(0, time_widths[label] - disp_width(time_text))
    plain = f"{time_text}{time_pad} {pct_text}"
    colored = f"{time_text}{time_pad} {paint(pct_text, delta_color(pct))}"
    return plain, colored


headers = ["基准项", "Lx 中位数"] + [f"{label} 中位数" for label, _ in LANGUAGES]
table = []
for name in lx_names:
    lx_ns = float(lx[name]["median_ns"])
    cells = [(name, name), (fmt_ns(lx_ns), fmt_ns(lx_ns))]
    for label, _ in LANGUAGES:
        other_ns = float(results[label][name]["median_ns"])
        cells.append(fmt_other_cell(lx_ns, other_ns, label))
    table.append(cells)

widths = [
    max(disp_width(headers[i]), *(disp_width(row[i][0]) for row in table))
    for i in range(len(headers))
]


def render_row(cells):
    parts = []
    for i, (plain, colored) in enumerate(cells):
        if i == len(cells) - 1:
            parts.append(colored)
        else:
            parts.append(colored + " " * max(0, widths[i] - disp_width(plain)))
    return "  ".join(parts).rstrip()


print(
    f"Rust / Go / MoonBit vs Lx benchmark 对比（median_ns，越低越快；Lx -j 1；"
    f"samples={samples}，warmup={warmup_ms}ms，sample={sample_ms}ms）"
)
print()
print(render_row([(h, h) for h in headers]))
print("  ".join("-" * widths[i] for i in range(len(headers))))
for row in table:
    print(render_row(row))
print()
print(
    "注：非 Lx 单元格格式为「该语言中位数 ±X%」，满足 该语言 × (1 ± X%) = Lx 中位数；"
    "负号表示 Lx 更快。"
)
print(
    "    "
    + paint("- X%", GREEN)
    + "：Lx 比该语言快；"
    + paint("+ 0–10%", CYAN)
    + "：Lx 慢 10% 以内（轻微提醒）；"
    + paint("+ 10–30%", YELLOW)
    + "：Lx 慢 10% 到 30%；"
    + paint("+ >30%", RED)
    + "：Lx 慢超过 30%。"
)
PY
