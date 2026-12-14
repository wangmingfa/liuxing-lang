# 非交互 shell（脚本、CI、Agent）用；交互式 shell 由用户自己的配置（如 ~/.zshrc）配好。
# 用法：source env.sh
#
# 工具链路径不写死：环境变量已设置则尊重，否则用 rustup/cargo 的标准默认位置。
# 想放到别的盘（比如外置数据盘）就在本机 shell 配置里 export：
#   export RUSTUP_HOME=/path/to/rustup  CARGO_HOME=/path/to/cargo
: "${RUSTUP_HOME:=$HOME/.rustup}"
: "${CARGO_HOME:=$HOME/.cargo}"
export RUSTUP_HOME CARGO_HOME
export PATH="$CARGO_HOME/bin:$PATH"

# 仓库根：文档/脚本引用它代替绝对路径（仓库挪到哪都能用）。
export LX_REPO="$(cd "$(dirname "${BASH_SOURCE[0]:-$0}")" 2>/dev/null && pwd)"

# 每个 worktree 用自己的 target：全局 target（CARGO_HOME 旁边那个）会被并行开发的
# 另一个 agent 共用，谁后编译谁覆盖二进制，跑出来的结果就不是自己改的那份。
# 想复用全局缓存就显式 export CARGO_TARGET_DIR=... 再 source 本文件。
if [ -n "$LX_REPO" ] && [ -z "${CARGO_TARGET_DIR:-}" ]; then
    export CARGO_TARGET_DIR="$LX_REPO/target"
fi
