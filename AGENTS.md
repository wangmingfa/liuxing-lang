# AGENTS.md

给所有在这个仓库里干活的 agent 的硬性约定。

## 提交后必须合入 main 并推送，且把 main 反合回当前分支

- **如果你当前在 `git worktree` 里（分支不是 `main`）**：每次提交代码之后，必须立刻
  1. 把这条分支合进 `main` 并推到远端，不能只把提交留在 worktree 的分支上；
  2. 再把 `main` 合回当前分支，让分支始终包含 `main` 的最新代码。
- 标准流程（在本 worktree 提交完成后）：

  ```sh
  cd /Volumes/Data/Projects/liuxing-lang   # 主仓库，跑在 main 上
  git merge <你的分支> --no-edit
  cargo test                               # 合完先在 main 上跑一遍
  git push origin main
  git push origin <你的分支>
  cd -                                     # 回到你的 worktree
  git merge main --no-edit                 # 反合：保持分支与 main 同步
  cargo test                               # 反合后再跑一遍
  ```

- **动手前也先反合同步一次**：开工前 `git merge main --no-edit`，别在过期的
  `main` 上叠提交 —— 越晚合并，冲突越难解。
- 两边都要绿：`main` 上测试没过就不推，分支反合后测试挂了先修再继续干。
- 合并冲突在主干侧解决（`git merge <分支>` 时）；反合时如果冲突，说明主干上有人
  改过同一处，按 main 的意图解，解决后重跑 `cargo test` 再提交。
- 反合产生的是合并提交，直接 `git merge main --no-edit` 提交即可，不要 rebase
  已推送的分支（会把别人的历史改写掉）。

## worktree 与构建目录

- 多 agent 并行开发一律用 `git worktree` 隔离，每个 worktree 一个分支。
- **每个 worktree 必须把自己的 `CARGO_TARGET_DIR` 指到自己目录下**，不要共用主仓库的 `target/`，否则并行的 `cargo build` 会互相覆盖二进制：

  ```sh
  export CARGO_TARGET_DIR=/Volumes/Data/Projects/liuxing-lang-<suffix>/target
  ```

- 工具链路径在 `~/.zshrc` 里（`RUSTUP_HOME` / `CARGO_HOME`），跑命令前 `source ./env.sh`。
