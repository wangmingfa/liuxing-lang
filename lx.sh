#!/usr/bin/env bash
# lx.sh —— 模拟“已安装好的 lx”命令。
#
# 用法与正式发布一致：
#   ./lx.sh check examples/types/shape.lx
#   ./lx.sh build examples/basics/hello.lx --c /tmp/hello.c
#   ./lx.sh run   examples/basics/hello.lx
#   ./lx.sh fmt   examples/basics/hello.lx        # 就地格式化；--check 只检查
#
# 装成全局命令（软链到 PATH，之后源码更新无需重装）：
#   ./lx.sh install        # → 落到 $CARGO_HOME/bin 或 ~/.local/bin 里的 lx
#   ./lx.sh uninstall      # 只移除指向本仓库的链接
#
# 脚本会：定位仓库 → 准备 Rust 工具链 → 必要时重新构建 → 原样转发参数 → 透传退出码。
# 可以从任意目录调用，路径按仓库位置解析：/path/to/lx.sh run foo.lx
#
# 环境变量：
#   LX_BIN=…            指定已有的 lx 可执行文件（跳过构建）
#   LX_PROFILE=release  用 release 构建
set -eu

# 解析脚本自身路径：允许被软链到 PATH 里（如 $CARGO_HOME/bin/lx 或 ~/.local/bin/lx）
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

# ---- 装到 PATH：./lx.sh install | ./lx.sh uninstall ------------------------
# 只是把本脚本软链成 PATH 里的 `lx`。之后源码更新不用重装：脚本每次调用都会
# 比对源码时间，需要时自动 cargo build 再执行。
link_dir() {
    # 只用“用户自己的 bin”：cargo 的 bin（有 Rust 就有、通常已在 PATH）
    # → ~/.local/bin → 最后才是 /usr/local/bin。系统目录不留垃圾。
    for d in "${CARGO_HOME:-$HOME/.cargo}/bin" "$HOME/.local/bin"; do
        [ -d "$d" ] || mkdir -p "$d" 2>/dev/null || continue
        [ -w "$d" ] && { printf '%s\n' "$d"; return 0; }
    done
    [ -d /usr/local/bin ] && [ -w /usr/local/bin ] && printf '%s\n' /usr/local/bin
}

do_install() {
    dir=$(link_dir) || {
        printf 'lx.sh install: 找不到可写的 PATH 目录（试过 $CARGO_HOME/bin、~/.local/bin、/usr/local/bin）\n' >&2
        exit 1
    }
    link="$dir/$BIN_NAME"
    if [ -L "$link" ]; then
        printf 'lx.sh install: 覆盖已有软链 %s（→ %s）\n' "$link" "$(readlink -- "$link")" >&2
    elif [ -e "$link" ]; then
        printf 'lx.sh install: %s 已存在且不是软链，先手动处理它再重试\n' "$link" >&2
        exit 1
    fi
    ln -sfn "$SELF" "$link"
    printf '已安装：%s → %s\n' "$link" "$SELF"
    case ":$PATH:" in
        *":$dir:"*) printf '现在就能用 `lx`（新开终端后同样有效）。\n' ;;
        *) printf '注意：%s 不在当前 PATH 里，加到 shell 配置后再用 `lx`。\n' "$dir" ;;
    esac
    printf '源码更新后不用重跑本命令：lx.sh 会自动重建。只有仓库搬家或链接被删时才需要再装一次。\n'
}

do_uninstall() {
    found=0
    for d in "${CARGO_HOME:-$HOME/.cargo}/bin" "$HOME/.local/bin" /usr/local/bin; do
        link="$d/$BIN_NAME"
        [ -L "$link" ] || continue
        [ "$(readlink -- "$link")" = "$SELF" ] || continue
        rm -f "$link" && printf '已移除：%s\n' "$link"
        found=1
    done
    [ "$found" = 1 ] || printf '没找到指向本仓库的 `%s` 链接。\n' "$BIN_NAME" >&2
}

case "${1:-}" in
    install)   do_install; exit 0 ;;
    uninstall) do_uninstall; exit 0 ;;
esac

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
# lx 依赖 lx-dev-host / lx-bundle 以及仓库内 platform.c（lx-dev-host 构建脚本会编译），
# 这些路径变化同样需要重建，不能只盯 crates/lx/src。
needs_build() {
    [ -x "$BIN" ] || return 0
    local path
    for path in \
        "$ROOT/Cargo.toml" "$ROOT/Cargo.lock" \
        "$ROOT/crates/lx/Cargo.toml" "$ROOT/crates/lx/src" \
        "$ROOT/crates/lx-dev-host/Cargo.toml" "$ROOT/crates/lx-dev-host/build.rs" \
        "$ROOT/crates/lx-dev-host/src" "$ROOT/crates/lx-dev-host/include" \
        "$ROOT/crates/lx-bundle/Cargo.toml" "$ROOT/crates/lx-bundle/src" \
        "$ROOT/packages/lxpf/ffi/platform.c"; do
        [ -e "$path" ] || continue
        [ -n "$(find "$path" -newer "$BIN" -print -quit 2>/dev/null)" ] && return 0
    done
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
