# AGENTS.md

给所有在这个仓库里干活的 agent 的硬性约定。

## 开工前必须把 main 最新代码合入当前 worktree

- **如果你当前在 `git worktree` 里（分支不是 `main`），每次开始动手编码之前**，第一步先把
  `main` 的最新代码合进当前分支，再开始改代码：

  ```sh
  git merge main --no-edit   # 动手前先同步，避免在过期的 main 基线上叠提交
  ```

- 合完如果测试挂了，先修再开工 —— 别把修复混进新功能的提交里。
- 不做这一步的后果：改得越多、离 `main` 越远，最后合并时冲突越难解，甚至出现
  「自己基于旧接口写的代码在 main 上已经被别人改掉」的返工。

## 每完成一个完整功能或修复，立即提交并推送

- **每做完一个完整的功能或一个完整的修复（测试通过、验证完毕），就立刻提交并 push**，
  不要攒着——不要把多个功能堆在一个提交里，也不要做完不提交就继续下一件事。
- 判定标准：这个功能/修复能独立说清楚「改了什么、为什么、怎么验证的」，且测试全绿，
  就是一个完整单元，提交它。
- 提交规范：
  - 按 intent 拆分提交（一个功能/修复一个提交），提交说明写清楚改动与验证方式；
  - 用 `git commit -F <文件>` 传多行提交说明，不要 `-m` 里塞长段落；
  - 提交后立刻走下面的「提交后必须合入 main 并推送」流程（合 main、测试、push、反合）。
- 不需要等用户确认再提交——「做完一个完整单元就提交并推送」本身就是默认授权。
  只有破坏性操作（unpublish、撤销已推送的历史、force push 等）仍须用户明确指示，
  尤其是 `main` 上的覆盖式推送：见下节「合入 main 禁止 force push 与覆盖他人提交」。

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

- **动手前先同步**：见最上面的「开工前必须把 main 最新代码合入当前 worktree」——每次
  动手编码前都执行一次，不只是会话开始时。
- 两边都要绿：`main` 上测试没过就不推，分支反合后测试挂了先修再继续干。
- 合并冲突在主干侧解决（`git merge <分支>` 时）；反合时如果冲突，说明主干上有人
  改过同一处，按 main 的意图解，解决后重跑 `cargo test` 再提交。
- 反合产生的是合并提交，直接 `git merge main --no-edit` 提交即可，不要 rebase
  已推送的分支（会把别人的历史改写掉；完整清单见下节）。

## 合入 main 禁止 force push 与覆盖他人提交

`main` 是多人共用的主干，任何一次覆盖式推送都可能把别人的提交从远端抹掉，而且
别人本地还拿着被抹掉的提交，后续会反复「复活 / 冲突」。这一条没有例外，也不能
用「本地历史搞乱了」「我的分支才是对的」当理由。

- **禁止 force push**：`git push -f`、`git push --force`、`git push --force-with-lease`
  一律不许对 `main` 使用，也不许对任何已推送的分支使用（reflog 里看到自己推过，
  就不能再强推）。
- **禁止改写已推送的历史**：`git rebase` 已推送的提交、`git commit --amend` 已推送
  的提交、`git reset --hard` 到远端已有提交之前再强推，效果都等于覆盖他人提交，
  同样禁止。
- **远端 main 已前进时必须合并，不得覆盖**：如果 `origin/main` 上有别人的提交，先把
  远端 main 合进分支、解决冲突、跑通 `cargo test`，再走标准流程合并推送。禁止用
  覆盖式推送把自己的版本当成唯一版本。

  ```sh
  git fetch origin
  git log --oneline HEAD..origin/main   # 有输出 = 远端前进过，必须先反合
  git merge origin/main --no-edit       # 在 worktree 里反合，解决冲突
  cargo test                            # 绿了再往下走
  ```

  有输出就说明别人推过东西，**先合并、再推**；合并冲突在主干侧按 main 的意图解
  （见上一节）。
- **推送后必须确认指向一致**：本地 `main`、`origin/main`、你的分支必须是同一个合并
  提交，`git rev-parse main origin/main <你的分支>` 三行输出相同才算完；并在汇报里
  写明最终 commit。
- **推错了只能往前修**：已经推上去的东西只能用新的提交纠正（revert / 正向修复），
  不许回头重写。

## worktree 与构建目录

- 多 agent 并行开发一律用 `git worktree` 隔离，每个 worktree 一个分支。
- **每个 worktree 必须把自己的 `CARGO_TARGET_DIR` 指到自己目录下**，不要共用主仓库的 `target/`，否则并行的 `cargo build` 会互相覆盖二进制：

  ```sh
  export CARGO_TARGET_DIR=/Volumes/Data/Projects/liuxing-lang-<suffix>/target
  ```

- 工具链路径在 `~/.zshrc` 里（`RUSTUP_HOME` / `CARGO_HOME`），跑命令前 `source ./env.sh`。
