#!/bin/sh
# 一键准备 zed-lx 扩展的本地开发环境。
#
# 做三件事（幂等，可反复跑）：
#   1. 确保 wasm32-wasip2 target 已安装
#   2. 把 zed-lx 的 Rust 代码编译成 wasm（产物 target/wasm32-wasip2/release/lx.wasm）
#   3. 同步 grammar 到本地镜像并刷新 extension.toml 的 repository/rev
#
# 跑完后在 Zed 里：命令面板 → zed: install dev extension → 选 extensions/zed-lx。
#
# 注意：第 3 步会把 extension.toml 的 repository/rev 改成本机 file:// 路径，
# 这是本地开发态，**不要提交**；发布正式扩展前再换回公开仓库 URL。
set -e

EXT_DIR="$(cd "$(dirname "$0")" && pwd)"

echo "== 1/3 安装 wasm32-wasip2 target =="
if rustup target list --installed 2>/dev/null | grep -q wasm32-wasip2; then
    echo "已安装"
else
    rustup target add wasm32-wasip2
fi

echo
echo "== 2/3 编译 zed-lx wasm =="
# 产物目录以 cargo 实际配置为准：CARGO_TARGET_DIR 或 cargo config 的 build.target-dir
# 都可能改写默认的 zed-lx/target
TARGET_DIR=$(cd "$EXT_DIR/zed-lx" && cargo metadata --format-version 1 --no-deps | python3 -c 'import json, sys; print(json.load(sys.stdin)["target_directory"])')
( cd "$EXT_DIR/zed-lx" && cargo build --release --target wasm32-wasip2 )
WASM="$TARGET_DIR/wasm32-wasip2/release/lx.wasm"
if [ -f "$WASM" ]; then
    echo "产物：$WASM"
else
    echo "编译没产出 wasm（未找到 $WASM），检查上面的 cargo 输出" >&2
    exit 1
fi

echo
echo "== 3/3 同步 grammar 镜像 =="
MIRROR="$EXT_DIR/.grammar-repo"
if [ ! -d "$MIRROR/.git" ]; then
    git init "$MIRROR" >/dev/null
fi
# 镜像是一次性的本地仓库，没配身份时给它补一个本地身份，避免 commit 失败
if ! git -C "$MIRROR" config user.email >/dev/null 2>&1; then
    git -C "$MIRROR" config user.email "dev@localhost"
    git -C "$MIRROR" config user.name "dev"
fi
"$EXT_DIR/sync-dev-grammar.sh"

echo
echo "⚠️  extension.toml 已被本脚本改成本机 file:// 路径（本地开发态），**不要提交**。"
echo "    发布正式扩展前把 repository/rev 换回公开仓库 URL。"
echo
echo "完成。接下来在 Zed 里："
echo "  1. 命令面板 → zed: install dev extension"
echo "  2. 选择 $EXT_DIR/zed-lx"
echo "  3. 打开任意 .lx 文件，确认语言为 Liuxing"
echo "  4. （可选）zed: icon theme selector 里选 Liuxing Icons"
echo
echo "以后只改了 languages/lx/*.scm 或 config.toml：不用跑本脚本，"
echo "Zed 里重开窗口或 zed: reload extensions 即可；"
echo "改了 tree-sitter-lx/grammar.js：先跑 tree-sitter-lx/build-wasm.sh 再跑本脚本。"
