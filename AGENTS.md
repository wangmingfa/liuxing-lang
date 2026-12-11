# AGENTS.md

给所有在这个仓库里干活的 agent 的硬性约定。

## 提交后必须合入 main 并推送

- **如果你当前在 `git worktree` 里（分支不是 `main`）**：每次提交代码之后，必须立刻把这条分支合进 `main` 并推到远端，不能只把提交留在 worktree 的分支上。
- 标准流程（在本 worktree 提交完成后）：

  ```sh
  cd /Volumes/Data/Projects/liuxing-lang   # 主仓库，跑在 main 上
  git merge <你的分支> --no-edit
  cargo test                               # 合完先在 main 上跑一遍
  git push origin main
  cd -                                     # 回到你的 worktree
  git push origin <你的分支>
  ```

- 合并冲突在主干侧解决，解决后重新跑 `cargo test`，全绿才推。
- 测试没过就不推：宁可把分支留在本地，也不要推一个红的 `main`。

## worktree 与构建目录

- 多 agent 并行开发一律用 `git worktree` 隔离，每个 worktree 一个分支。
- **每个 worktree 必须把自己的 `CARGO_TARGET_DIR` 指到自己目录下**，不要共用主仓库的 `target/`，否则并行的 `cargo build` 会互相覆盖二进制：

  ```sh
  export CARGO_TARGET_DIR=/Volumes/Data/Projects/liuxing-lang-<suffix>/target
  ```

- 工具链路径在 `~/.zshrc` 里（`RUSTUP_HOME` / `CARGO_HOME`），跑命令前 `source ./env.sh`。
