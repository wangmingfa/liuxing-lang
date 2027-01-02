#!/usr/bin/env bash
# 根据 git 提交历史生成 GitHub Release Notes。
#
# 用法：
#   bash scripts/generate-release-notes.sh <tag> <输出文件>
#
# 规则：
#   - 优先使用当前 tag 之前、且是当前提交祖先的最新 v* tag 作为上一版本；
#   - 按 Conventional Commits 前缀分组：feat / fix / perf / docs，其余归入其他改进；
#   - 没有上一版本时输出首次发布概览，避免把项目全部历史提交铺满 Release 页面；
#   - chore(release) 版本号提交视为发布维护，不计入说明。
set -euo pipefail

usage() {
  echo "用法：$0 <tag> <输出文件>" >&2
}

if [ "$#" -ne 2 ]; then
  usage
  exit 2
fi

tag="$1"
out="$2"

if ! git rev-parse --is-inside-work-tree >/dev/null 2>&1; then
  echo "错误：当前目录不在 git 仓库中" >&2
  exit 1
fi

repo_root=$(git rev-parse --show-toplevel)
cd "$repo_root"

if git rev-parse -q --verify "refs/tags/$tag" >/dev/null 2>&1; then
  current_ref="refs/tags/$tag"
else
  # workflow_dispatch 发布新版本时 tag 可能尚未创建，此时以当前检出提交为准。
  current_ref="HEAD"
fi
current_commit=$(git rev-parse "${current_ref}^{commit}")

previous_tag=""
while IFS= read -r candidate; do
  [ -z "$candidate" ] && continue
  [ "$candidate" = "$tag" ] && continue
  if git merge-base --is-ancestor "${candidate}^{commit}" "$current_commit" 2>/dev/null; then
    previous_tag="$candidate"
    break
  fi
done < <(git tag -l 'v*' --sort=-version:refname)

repo_slug="${GITHUB_REPOSITORY:-}"
if [ -z "$repo_slug" ]; then
  remote_url=$(git remote get-url origin 2>/dev/null || true)
  case "$remote_url" in
    git@*:*)
      parsed="${remote_url#*:}"
      ;;
    ssh://*/*|https://*/*|http://*/*)
      parsed="${remote_url#*://}"
      parsed="${parsed#*/}"
      ;;
    *)
      parsed=""
      ;;
  esac
  repo_slug="${parsed%.git}"
fi
server_url="${GITHUB_SERVER_URL:-https://github.com}"
server_url="${server_url%/}"

tmpdir=$(mktemp -d "${TMPDIR:-/tmp}/release-notes.XXXXXX")
trap 'rm -rf "$tmpdir"' EXIT
: > "$tmpdir/feat"
: > "$tmpdir/fix"
: > "$tmpdir/perf"
: > "$tmpdir/docs"
: > "$tmpdir/other"

if [ -n "$previous_tag" ]; then
  range="${previous_tag}..${current_ref}"
else
  range="$current_ref"
fi

while IFS= read -r subject || [ -n "$subject" ]; do
  [ -z "$subject" ] && continue

  scope=""
  desc="$subject"
  type="other"
  if [[ "$subject" =~ ^([A-Za-z]+)(\(([^\)]*)\))?(!)?[[:space:]]*:[[:space:]]*(.+)$ ]]; then
    raw_type="${BASH_REMATCH[1]}"
    scope="${BASH_REMATCH[3]}"
    desc="${BASH_REMATCH[5]}"
    type=$(printf '%s' "$raw_type" | tr '[:upper:]' '[:lower:]')
  fi

  # 发布版本号提交本身不算本次功能变更。
  if [ "$type" = "chore" ] && [ "$scope" = "release" ]; then
    continue
  fi

  if [ -n "$scope" ]; then
    line="- **${scope}**：${desc}"
  else
    line="- ${desc}"
  fi

  case "$type" in
    feat) printf '%s\n' "$line" >> "$tmpdir/feat" ;;
    fix) printf '%s\n' "$line" >> "$tmpdir/fix" ;;
    perf) printf '%s\n' "$line" >> "$tmpdir/perf" ;;
    docs) printf '%s\n' "$line" >> "$tmpdir/docs" ;;
    *) printf '%s\n' "$line" >> "$tmpdir/other" ;;
  esac
done < <(git log --no-merges --pretty=format:%s "$range")

count_lines() {
  wc -l < "$1" | tr -d '[:space:]'
}

emit_section() {
  title="$1"
  file="$2"
  if [ -s "$file" ]; then
    printf '%s\n\n' "$title"
    cat "$file"
    printf '\n'
  fi
}

mkdir -p "$(dirname "$out")"
out_tmp="${out}.tmp.$$"

if [ -z "$previous_tag" ]; then
  total=$(git rev-list --no-merges --count "$current_commit")
  {
    echo "## 首次发布"
    echo
    echo "这是该仓库的首个正式版本，包含项目初始版本的全部内容（累计 ${total} 个非合并提交）。"
    echo
    echo "### 变更概览"
    echo
    if [ "$(count_lines "$tmpdir/feat")" -gt 0 ]; then
      echo "- ✨ 新功能：$(count_lines "$tmpdir/feat") 项"
    fi
    if [ "$(count_lines "$tmpdir/fix")" -gt 0 ]; then
      echo "- 🐛 问题修复：$(count_lines "$tmpdir/fix") 项"
    fi
    if [ "$(count_lines "$tmpdir/perf")" -gt 0 ]; then
      echo "- ⚡ 性能优化：$(count_lines "$tmpdir/perf") 项"
    fi
    if [ "$(count_lines "$tmpdir/docs")" -gt 0 ]; then
      echo "- 📚 文档：$(count_lines "$tmpdir/docs") 项"
    fi
    if [ "$(count_lines "$tmpdir/other")" -gt 0 ]; then
      echo "- 🔧 其他改进：$(count_lines "$tmpdir/other") 项"
    fi
    echo
    if [ -n "$repo_slug" ]; then
      echo "详细功能与使用方式请查看 [README](${server_url}/${repo_slug}/blob/${tag}/README.md)。"
      echo
      echo "**完整提交记录**：[${tag}](${server_url}/${repo_slug}/commits/${tag})"
    fi
  } > "$out_tmp"
else
  {
    echo "## 本次更新"
    echo
    emit_section "### ✨ 新功能" "$tmpdir/feat"
    emit_section "### 🐛 问题修复" "$tmpdir/fix"
    emit_section "### ⚡ 性能优化" "$tmpdir/perf"
    emit_section "### 📚 文档" "$tmpdir/docs"
    emit_section "### 🔧 其他改进" "$tmpdir/other"
    if [ -n "$repo_slug" ]; then
      echo "## 完整变更"
      echo
      echo "[${previous_tag}...${tag}](${server_url}/${repo_slug}/compare/${previous_tag}...${tag})"
    fi
  } > "$out_tmp"
fi

mv "$out_tmp" "$out"
echo "已生成 Release Notes：${out}（上一版本：${previous_tag:-无}）"
