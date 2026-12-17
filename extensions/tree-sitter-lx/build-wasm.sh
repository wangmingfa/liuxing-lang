#!/bin/sh
# 重新生成 lx.wasm（改完 grammar.js 后跑一次；只改 .scm 查询文件不需要跑）
#
# 依赖本机工具链：tree-sitter CLI 与 wasi-sdk。定位顺序（不写死机器路径）：
#   tree-sitter CLI：$TREE_SITTER_CLI → $LX_BINARIES/tree-sitter-cli/tree-sitter → PATH 里的 tree-sitter
#   wasi-sdk：       $WASI_SDK_PATH / $TREE_SITTER_WASI_SDK_PATH → $LX_BINARIES/wasi-sdk → 常见安装位置
# 工具链不在这些位置时用环境变量指过去：
#   TREE_SITTER_CLI=/path/to/tree-sitter \
#   WASI_SDK_PATH=/path/to/wasi-sdk \
#   ./build-wasm.sh
# 旧用法 LX_BINARIES=<目录>（目录下含 tree-sitter-cli/ 与 wasi-sdk/）仍然有效。
set -e

cd "$(dirname "$0")"

# ---- tree-sitter CLI ----
TS="${TREE_SITTER_CLI:-}"
if [ -z "$TS" ] && [ -n "${LX_BINARIES:-}" ]; then
    [ -x "$LX_BINARIES/tree-sitter-cli/tree-sitter" ] && TS="$LX_BINARIES/tree-sitter-cli/tree-sitter"
fi
if [ -z "$TS" ]; then
    TS=$(command -v tree-sitter || true)
fi
if [ -z "$TS" ] || [ ! -x "$TS" ]; then
    echo "找不到 tree-sitter CLI：请装到 PATH，或用 TREE_SITTER_CLI=/path/to/tree-sitter" >&2
    exit 1
fi

# ---- wasi-sdk ----
WASI_SDK="${WASI_SDK_PATH:-${TREE_SITTER_WASI_SDK_PATH:-}}"
if [ -z "$WASI_SDK" ] && [ -n "${LX_BINARIES:-}" ]; then
    [ -x "$LX_BINARIES/wasi-sdk/bin/clang" ] && WASI_SDK="$LX_BINARIES/wasi-sdk"
fi
if [ -z "$WASI_SDK" ]; then
    for d in \
        /opt/homebrew/opt/wasi-sdk \
        /usr/local/opt/wasi-sdk \
        "$HOME/wasi-sdk" \
        "$HOME/.local/share/wasi-sdk" \
        "$HOME/.cache/tree-sitter/wasi-sdk" \
    ; do
        [ -x "$d/bin/clang" ] && { WASI_SDK=$d; break; }
    done
fi
if [ -z "$WASI_SDK" ] || [ ! -x "$WASI_SDK/bin/clang" ]; then
    echo "找不到 wasi-sdk：请用 WASI_SDK_PATH=/path/to/wasi-sdk 指定（其下须有 bin/clang）" >&2
    exit 1
fi

# 先按 grammar.js 重新生成 parser.c / node-types.json，再编译 wasm
"$TS" generate

# 编译 wasm。
# 优先走 tree-sitter CLI 的 wasm 通道（需要 emcc 或 docker/podman）；这几样都没有时
# 直接用 wasi-sdk 的 clang 编 side module——与 CLI 产物同形态：导出 tree_sitter_lx，
# 导入宿主提供的 env.memory / env.__indirect_function_table，不依赖 WASI 运行时。
if command -v emcc >/dev/null 2>&1 || command -v docker >/dev/null 2>&1 || command -v podman >/dev/null 2>&1; then
    # tree-sitter 认的是 TREE_SITTER_WASI_SDK_PATH；WASI_SDK_PATH 保持兼容
    WASI_SDK_PATH="$WASI_SDK" \
    TREE_SITTER_WASI_SDK_PATH="$WASI_SDK" \
        "$TS" build --wasm -o lx.wasm
else
    echo "tree-sitter CLI 的 wasm 构建需要 emcc/docker/podman；改用 wasi-sdk clang 直接编译"
    SYSROOT="$WASI_SDK/share/wasi-sysroot"
    "$WASI_SDK/bin/clang" --target=wasm32 -Oz -fno-exceptions -fvisibility=hidden \
        -fPIC -shared -nostdlib \
        -isystem "$SYSROOT/include/wasm32-wasi" \
        -Wl,--no-entry -Wl,--export=tree_sitter_lx -Wl,--strip-all \
        -o lx.wasm src/parser.c -Isrc
fi

chmod 644 lx.wasm
ls -lh lx.wasm
