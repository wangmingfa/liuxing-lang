#!/usr/bin/env bash
# lx.sh —— 模拟“已安装好的 lx”命令。
#
# 用法与正式发布一致：
#   ./lx.sh check examples/shape.lx
#   ./lx.sh build examples/hello.lx --c /tmp/hello.c
#   ./lx.sh run   examples/hello.lx
#   ./lx.sh fmt   examples/hello.lx        # 就地格式化；--check 只检查
#
# 脚本会：定位仓库 → 准备 Rust 工具链 → 必要时重新构建 → 原样转发参数 → 透传退出码。
# 可以从任意目录调用，路径按仓库位置解析：/path/to/lx.sh run foo.lx
#
# 环境变量：
#   LX_BIN=…            指定已有的 lx 可执行文件（跳过构建）
#   LX_PROFILE=release  用 release 构建
set -eu

# 解析脚本自身路径：允许被软链到 PATH 里（如 ~/.cargo/bin/lx 或 /Volumes/Data/Binaries/bin/lx）
SELF=$(cd -- "$(dirname -- "$0")" && pwd)/$(basename -- "$0")
while [ -L "$SELF" ]; do
    target=$(readlink -- "$SELF")
    case "$target" in
        /*) SELF=$target ;;
        *)  SELF=$(cd -- "$(dirname -- "$SELF")" && pwd)/$target ;;
    esac
done
ROOT=$(cd -- "$(dirname -- "$SELF")" && pwd)
BIN_NAME=lx

# ---- 工具链 ---------------------------------------------------------------
if [ -z "${RUSTUP_HOME:-}" ] || [ -z "${CARGO_HOME:-}" ]; then
    if [ -f "$ROOT/env.sh" ]; then
        # shellcheck disable=SC1091
        . "$ROOT/env.sh"
    fi
fi
export PATH="${CARGO_HOME:-$HOME/.cargo}/bin:$PATH"

# ---- 目标目录：优先 CARGO_TARGET_DIR，否则问 cargo -------------------------
target_dir() {
    if [ -n "${CARGO_TARGET_DIR:-}" ]; then
        printf '%s\n' "$CARGO_TARGET_DIR"
        return
    fi
    local meta
    meta=$(cd "$ROOT" && cargo metadata --no-deps --format-version 1 2>/dev/null || true)
    local dir
    dir=$(printf '%s' "$meta" | sed -n 's/.*"target_directory":"\([^"]*\)".*/\1/p')
    if [ -n "$dir" ]; then
        printf '%s\n' "$dir"
    else
        printf '%s\n' "$ROOT/target"
    fi
}

TARGET=$(target_dir)
PROFILE=debug
if [ "${LX_PROFILE:-}" = "release" ]; then
    PROFILE=release
fi
BIN="$TARGET/$PROFILE/$BIN_NAME"
if [ -n "${LX_BIN:-}" ]; then
    BIN=$LX_BIN
fi

# ---- 需要时重建 -----------------------------------------------------------
# 0 = 需要构建；1 = 已是最新
needs_build() {
    [ -x "$BIN" ] || return 0
    [ -n "$(find "$ROOT/crates/lx/src" "$ROOT/crates/lx/Cargo.toml" "$ROOT/Cargo.toml" \
        -newer "$BIN" -print -quit 2>/dev/null)" ] && return 0
    return 1
}

if needs_build; then
    printf 'lx.sh: 源码有更新，重新构建（%s）…\n' "$PROFILE" >&2
    if [ "$PROFILE" = release ]; then
        (cd "$ROOT" && cargo build -q --release)
    else
        (cd "$ROOT" && cargo build -q)
    fi
fi

if [ ! -x "$BIN" ]; then
    printf 'lx.sh: 找不到可执行文件 %s（构建失败？先跑 cargo build 看具体报错）\n' "$BIN" >&2
    exit 2
fi

# ---- 尚未实现的子命令 -----------------------------------------------------
# 帮助文案只有一份，放在编译器里的 USAGE，避免脚本和二进制漂移
usage() {
    "$BIN" --help
}

if [ "$#" -eq 0 ]; then
    usage
    exit 2
fi

case "${1:-}" in
    -h|--help)
        usage
        exit 0
        ;;
    doc|new|init)
        printf 'lx.sh: 子命令 `%s` 尚未实现（当前支持 check / build / run / fmt / test / lsp）。\n' "$1" >&2
        exit 2
        ;;
esac

exec "$BIN" "$@"
