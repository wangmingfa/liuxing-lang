#!/bin/sh
# 把 tree-sitter-lx 的语法同步到本地 grammar 镜像，并刷新 zed-lx/extension.toml 里的 rev。
#
# Zed 的 [grammars.lx] 需要一个 Git 仓库（rev 是 commit SHA）。本机开发时用 file:// 指向
# extensions/.grammar-repo，这个绝对路径只能本机用；发布正式扩展时把 repository 换成公开
# 仓库 URL 即可（例如 https://github.com/<owner>/liuxing-grammar），其余不用改。
set -e

cd "$(dirname "$0")"
SRC="tree-sitter-lx"
MIRROR="${LX_GRAMMAR_MIRROR:-$PWD/.grammar-repo}"

if [ ! -d "$MIRROR/.git" ]; then
    echo "找不到 grammar 镜像：$MIRROR" >&2
    echo "先初始化：git init \"$MIRROR\"" >&2
    exit 1
fi

rm -rf "$MIRROR/src"
cp "$SRC/grammar.js" "$MIRROR/grammar.js"
cp -R "$SRC/src" "$MIRROR/src"

git -C "$MIRROR" add -A
if git -C "$MIRROR" diff --cached --quiet; then
    echo "grammar 镜像已是最新"
else
    git -C "$MIRROR" commit -q -m "sync: 从 $SRC 同步 grammar"
fi

REV=$(git -C "$MIRROR" rev-parse HEAD)
URL="file://$(cd "$MIRROR" && pwd -P)"

python3 - "$URL" "$REV" <<'PY'
import pathlib, sys

url, rev = sys.argv[1], sys.argv[2]
path = pathlib.Path('zed-lx/extension.toml')
lines = path.read_text().splitlines()
in_section = False
seen = set()
for i, line in enumerate(lines):
    stripped = line.strip()
    if stripped.startswith('['):
        in_section = stripped == '[grammars.lx]'
    elif in_section and stripped.startswith('repository'):
        lines[i] = 'repository = "%s"' % url
        seen.add('repository')
    elif in_section and stripped.startswith('rev'):
        lines[i] = 'rev = "%s"' % rev
        seen.add('rev')
assert seen == {'repository', 'rev'}, seen
path.write_text('\n'.join(lines) + '\n')
print('extension.toml: repository = %s' % url)
print('extension.toml: rev        = %s' % rev)
PY
