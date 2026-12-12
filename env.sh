# 非交互 shell（脚本、CI、Agent）用；交互式 zsh 已由 ~/.zshrc 配好。
# 用法：source env.sh
export RUSTUP_HOME="/Volumes/Data/AppData/rust/rustup"
export CARGO_HOME="/Volumes/Data/AppData/rust/cargo"
export PATH="$CARGO_HOME/bin:$PATH"

# 每个 worktree 用自己的 target：全局 target（CARGO_HOME 旁边那个）会被并行开发的
# 另一个 agent 共用，谁后编译谁覆盖二进制，跑出来的结果就不是自己改的那份。
# 想复用全局缓存就显式 export CARGO_TARGET_DIR=... 再 source 本文件。
_lx_env_root="$(cd "$(dirname "${BASH_SOURCE[0]:-$0}")" 2>/dev/null && pwd)"
if [ -n "$_lx_env_root" ] && [ -z "$CARGO_TARGET_DIR" ]; then
    export CARGO_TARGET_DIR="$_lx_env_root/target"
fi
unset _lx_env_root
