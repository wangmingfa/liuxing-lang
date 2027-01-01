#!/bin/sh
# lxui ↔ cpui-render 阶段 1 对拍：同一张 160×120 帧分别用 lxui 与 cpui-render 渲染，
# 再按 ±1px 边界容差比较像素（见 check.py）。
#
# 依赖：已构建的 lx 二进制（默认本仓库 target/debug/lx，可用 LX 覆盖）、cargo、
#       python3、lxui 仓库（默认 ../lxui，可用 LXUI_ROOT 覆盖），以及本机 cpui
#       参考仓库（默认 /tmp/cpui-ref，可用 CPUI_REF 覆盖）。
set -eu

DIR=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
ROOT=$(CDPATH= cd -- "$DIR/../.." && pwd)
LXUI_ROOT=${LXUI_ROOT:-"$(CDPATH= cd -- "$ROOT/../lxui" 2>/dev/null && pwd || echo "$ROOT/../lxui")"}
LX=${LX:-"$ROOT/target/debug/lx"}
CPUI_REF=${CPUI_REF:-/tmp/cpui-ref}
if [ ! -x "$LX" ]; then
    echo "找不到 lx 二进制：$LX（先 cargo build -p lx，或用 LX=... 指定）" >&2
    exit 1
fi
if [ ! -f "$LXUI_ROOT/examples/png_demo/main.lx" ]; then
    echo "找不到 lxui 仓库：$LXUI_ROOT（用 LXUI_ROOT=... 指定）" >&2
    exit 1
fi
if [ ! -f "$CPUI_REF/crates/cpui-render/Cargo.toml" ]; then
    echo "找不到 cpui 参考仓库：$CPUI_REF（用 CPUI_REF=... 指定）" >&2
    exit 1
fi

TMP=$(mktemp -d "${TMPDIR:-/tmp}/lxui-parity.XXXXXX")
trap 'rm -rf "$TMP"' EXIT

mkdir -p "$TMP/lxui" "$TMP/ref/src"
(cd "$TMP/lxui" && "$LX" run "$LXUI_ROOT/examples/png_demo/main.lx" >/dev/null)
cp "$DIR/scene.rs" "$TMP/ref/src/main.rs"
cat >"$TMP/ref/Cargo.toml" <<EOF
[package]
name = "lxui-parity-ref"
version = "0.1.0"
edition = "2021"

[dependencies]
cpui-render = { path = "$CPUI_REF/crates/cpui-render" }
EOF
TARGET=${LXUI_PARITY_TARGET_DIR:-"$TMP/target"}
CARGO_TARGET_DIR="$TARGET" cargo run --quiet --manifest-path "$TMP/ref/Cargo.toml" -- \
    "$TMP/cpui_ref.png"
python3 -I "$DIR/check.py" "$TMP/lxui/lxui_render.png" "$TMP/cpui_ref.png"
