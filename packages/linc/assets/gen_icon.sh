#!/bin/sh
# 从 linc.svg 生成 linc.png（256x256）与 linc.icns（16–1024 全套尺寸）。
# 用法：sh packages/linc/assets/gen_icon.sh
# 依赖：Google Chrome（SVG 栅格化）、sips、iconutil（macOS 自带）
set -eu

DIR=$(cd "$(dirname "$0")" && pwd)
CHROME="/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"
TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT

# 1024x1024 透明底母版（同时作为 iconset 的 icon_512x512@2x.png）
"$CHROME" --headless --disable-gpu --no-sandbox --hide-scrollbars \
  --force-device-scale-factor=1 --default-background-color=00000000 \
  --window-size=1024,1024 --screenshot="$TMP/icon_512x512@2x.png" \
  "file://$DIR/linc.svg" 2>/dev/null

sips -Z 256 "$TMP/icon_512x512@2x.png" --out "$DIR/linc.png" >/dev/null

ICONSET="$TMP/linc.iconset"
mkdir -p "$ICONSET"
cp "$TMP/icon_512x512@2x.png" "$ICONSET/icon_512x512@2x.png"
for spec in "16:icon_16x16.png" "32:icon_16x16@2x.png" "32:icon_32x32.png" \
            "64:icon_32x32@2x.png" "128:icon_128x128.png" "256:icon_128x128@2x.png" \
            "256:icon_256x256.png" "512:icon_256x256@2x.png" "512:icon_512x512.png"; do
  sz=${spec%%:*}
  name=${spec#*:}
  sips -Z "$sz" "$TMP/icon_512x512@2x.png" --out "$ICONSET/$name" >/dev/null
done
iconutil -c icns -o "$DIR/linc.icns" "$ICONSET"

echo "generated: $DIR/linc.png, $DIR/linc.icns"
