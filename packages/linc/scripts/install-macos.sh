#!/bin/sh
# lx build 的 post_build 钩子：把刚打好的 staging Linc.app 安装到 /Applications。
# 由 packages/linc/lx.toml 的 [hooks.post_build] macos 调用；不需要手动挂载 dmg。
# LINC_INSTALL_DST 可覆盖安装目标（默认 /Applications/Linc.app），主要用于测试或自定义位置；
# 只有默认目标会通过 bundle id 请求退出并自动重新打开 Linc。
set -eu

src="${LX_BUNDLE_APP:-}"
if [ -z "$src" ]; then
    echo "没有打包产物（LX_BUNDLE_APP 未设置），跳过安装" >&2
    exit 0
fi
if [ ! -d "$src" ]; then
    echo "找不到打包后的应用目录：${src}" >&2
    exit 1
fi

dst="${LINC_INSTALL_DST:-/Applications/Linc.app}"
default_dst="/Applications/Linc.app"
parent_dir=$(dirname "$dst")
base=$(basename "$dst")
tmp="$parent_dir/.$base.new.$$"
old="$parent_dir/.$base.old.$$"
trap 'rm -rf "$tmp" "$old"' EXIT

is_running() {
    pgrep -f "$dst/Contents/MacOS/linc" >/dev/null 2>&1
}

was_running=0
if is_running; then
    was_running=1
    echo "检测到 Linc 正在运行，先请求退出（有未保存修改时会弹确认）…"
    if [ "$dst" = "$default_dst" ]; then
        # 通过 bundle id 发送标准 quit AppleEvent，让 Linc 走自己的退出确认/保存流程，
        # 不用 kill 强杀；AppleScript 2s + 轮询 3s，共最多等约 5s，仍未退出就取消安装。
        osascript \
            -e 'with timeout of 2 seconds' \
            -e 'tell application id "dev.liuxing.linc" to quit' \
            -e 'end timeout' >/dev/null 2>&1 || true
    fi
    waited=0
    while is_running && [ "$waited" -lt 30 ]; do
        sleep 0.1
        waited=$((waited + 1))
    done
    if is_running; then
        echo "Linc 仍在运行（可能有未保存的修改或退出确认框），已取消安装，旧版本保持不变。请先手动退出 Linc 后再重新构建。" >&2
        exit 1
    fi
fi

# 先完整复制到同目录临时路径，再原子替换旧应用，避免 ditto 中途失败把旧版本删掉。
rm -rf "$tmp" "$old"
ditto "$src" "$tmp"
if [ -e "$dst" ]; then
    mv "$dst" "$old"
fi
if ! mv "$tmp" "$dst"; then
    if [ -e "$old" ]; then
        mv "$old" "$dst" || true
    fi
    echo "替换 ${dst} 失败，已保留旧版本" >&2
    exit 1
fi
rm -rf "$old"
trap - EXIT

if [ "$was_running" = 1 ] && [ "$dst" = "$default_dst" ]; then
    echo "已安装 Linc：${dst}，正在重新打开…"
    if ! open "$dst"; then
        echo "已安装但自动打开失败，请手动打开 Linc" >&2
    fi
else
    echo "已安装 Linc：${dst}，重新启动 Linc 生效"
fi
