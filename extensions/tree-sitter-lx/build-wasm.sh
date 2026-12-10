#!/bin/sh
# 重新生成 lx.wasm（改完 grammar.js 后跑一次；只改 .scm 查询文件不需要跑）
#
# 依赖本机工具链（都在数据盘，不占系统盘）：
#   /Volumes/Data/Binaries/wasi-sdk/bin/clang      wasi-sdk 34（clang 23）
#   /Volumes/Data/Binaries/tree-sitter-cli/tree-sitter   tree-sitter 0.27
# 换机器时用 LX_BINARIES / TREE_SITTER_CLI 覆盖默认路径。
set -e

cd "$(dirname "$0")"

BINARIES="${LX_BINARIES:-/Volumes/Data/Binaries}"
TS="${TREE_SITTER_CLI:-$BINARIES/tree-sitter-cli/tree-sitter}"

if [ ! -x "$TS" ]; then
    echo "找不到 tree-sitter CLI：$TS" >&2
    exit 1
fi
if [ ! -x "$BINARIES/wasi-sdk/bin/clang" ]; then
    echo "找不到 wasi-sdk：$BINARIES/wasi-sdk" >&2
    exit 1
fi

# 先按 grammar.js 重新生成 parser.c / node-types.json，再编译 wasm
"$TS" generate

# tree-sitter 认的是 TREE_SITTER_WASI_SDK_PATH；WASI_SDK_PATH 保持兼容
WASI_SDK_PATH="$BINARIES/wasi-sdk" \
TREE_SITTER_WASI_SDK_PATH="$BINARIES/wasi-sdk" \
    "$TS" build --wasm -o lx.wasm

ls -lh lx.wasm
