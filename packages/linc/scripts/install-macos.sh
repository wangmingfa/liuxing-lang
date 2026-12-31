#!/bin/sh
# lx build 的 post_build 钩子：把刚打好的 staging Linc.app 安装到 /Applications。
# 由 packages/linc/lx.toml 的 [hooks.post_build] macos 调用；不需要手动挂载 dmg。
set -eu

src="${LX_BUNDLE_APP:-}"
if [ -z "$src" ]; then
    echo "没有打包产物（LX_BUNDLE_APP 未设置），跳过安装" >&2
    exit 0
fi
if [ ! -d "$src" ]; then
    echo "找不到打包后的应用目录：$src" >&2
    exit 1
fi

dst="/Applications/Linc.app"
tmp="/Applications/.Linc.app.new.$$"
trap 'rm -rf "$tmp"' EXIT

# 先完整复制到同目录临时路径，再替换旧应用，避免 ditto 中途失败把旧版本删掉。
rm -rf "$tmp"
ditto "$src" "$tmp"
rm -rf "$dst"
mv "$tmp" "$dst"
trap - EXIT

echo "已安装 Linc：$dst，重新启动 Linc 生效"
