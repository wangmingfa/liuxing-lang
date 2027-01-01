# AGENTS.md

给所有在这个仓库里干活的 agent 的硬性约定。

> **路径约定**：下面命令用 `$REPO` 代称主仓库在本机的路径（你的 checkout 位置，如
> `~/src/liuxing-lang`），worktree 根用 `$REPO-<suffix>`。执行前把 `$REPO` 换成实际路径，
> 或先 `export REPO=$(git -C <主仓库路径> rev-parse --show-toplevel)`。工具链位置不写死，
> 统一 `source env.sh`：已设置则尊重本机 `RUSTUP_HOME`/`CARGO_HOME`，否则回退标准默认。

## 所有改动一律在 worktree 里做

- **不许直接在 `main` 上改任何东西**：`main` 是所有人的共同基线，主仓库目录
  （`$REPO`，即你的 checkout 位置）只用来**合分支、跑门禁、推送**，不改文件。
  在那里改文件等于把未验证状态直接落在主干上，别人一 `git merge main` 就带进坏代码。
  任何修改（功能、修复、文档、规则本身）都先在 worktree 的分支上做完再合进来。
- **一个任务一个 worktree**：任务做完（合 `main` + 门禁绿 + 推送 + 反合）后，就删掉
  这个 worktree。要开始**下一个**特性或修改，**开一个新的 worktree**，不要在旧
  worktree 里接着做第二件事。
- **为什么要删**：worktree 越积越多，每个都带着自己的 `target/`（几个 G）和
  `CARGO_TARGET_DIR`；旧 worktree 留着容易让人误在里面继续干活，也让人以为
  「这个分支还有活」。分支是「正在做」的信号，worktree 只是临时工位——任务归档了，
  工位就该拆掉。

## 开工前必须把 main 最新代码合入当前 worktree

- **如果你当前在 `git worktree` 里（分支不是 `main`），每次开始动手编码之前**，第一步先把
  `main` 的最新代码合进当前分支，再开始改代码：

  ```sh
  git fetch origin                 # 本地 main 可能是旧的，先取远端（无 remote 的副本跳过这句）
  git merge origin/main --no-edit   # 动手前先同步，避免在过期的 main 基线上叠提交
                                   # 无 remote 时写 git merge main --no-edit
  ```

- 合过来的这版 main 如果本身是红的（门禁不过），说明上次推送出了问题：
  按「main 必须始终是绿的」处理，先修红再开工，别在红基线上继续加功能。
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

## 没有 remote 时（本机副本）怎么套用上面的规矩

有些 checkout 根本没配 `origin`（`git remote -v` 空输出、`git branch -r` 一个也没有），
只是把仓库副本放在本机做并行开发。这类副本上，**凡是依赖远端的步骤整体跳过**，其余规矩一条不少：

- **不做**：`git fetch origin`、`git push origin main`、`git push origin <分支>`、
  `git branch -r --no-merged origin/main`、`git merge origin/main`、以及
  `git rev-parse main origin/main <分支>` 那个三方一致核对（没有 `origin/main` 可对照）。
- **基线换成本地 main**：建工位用 `git worktree add "$REPO-<suffix>" -b <branch> main`，
  开工前的同步改成 `git merge main --no-edit`。
- **仍然要做**：worktree 分支开发 → 3 分钟快检跑绿 → 合进**本地 `main`** → 合完在 main 上快检复验。
  「main 必须始终是绿的」跟有没有远端无关——别的 agent 可能就是从本机这份 main 开分支，
  合进去一份红的主干照样污染它。（没有远端时 CI 也没有：全量门禁只有此时才在本地合并前补跑一次。）
- **「分支是活着的真实信号」退化成本地信号**：改用 `git branch --list --no-merged main` 看本地
  还有哪些活，叠加 `git worktree list`。但本机副本**看不见别的机器上的分支**，所以认领与归档
  仍要写进 `.agents/TASKS.md`——没有远端时看板是唯一跟别的机器共享的事实。
- **不要把本地 hash 冒充另一台机器的基线**：看板顶部「当前 main」如果记的是别的机器上的提交号，
  别就地改掉；要更新就注明「本机副本、无 remote」，免得别人以为主干已经推出去了。

## 提交后必须合入 main 并推送，且把 main 反合回当前分支

- **如果你当前在 `git worktree` 里（分支不是 `main`）**：每次提交代码之后，必须立刻
  1. 把这条分支合进 `main` 并推到远端，不能只把提交留在 worktree 的分支上；
  2. 再把 `main` 合回当前分支，让分支始终包含 `main` 的最新代码。
- 标准流程（在本 worktree 提交完成后）：

  ```sh
  cd "$REPO-<suffix>"                              # 你的 worktree
  source env.sh

  # ① 改完源码：3 分钟快检（见下节「门禁分两级」，硬预算 ≤3 分钟）
  ./scripts/check-quick.sh <分组或套件…>           # 如 @tls / @platform / linc；只改文档用 --only-checks
  #   一键串起：增量 cargo build -p lx → 改过的 md 文档块检查 + 便宜四项 →
  #   定向 cargo test -p lx --test <套件…>（并行、LX_OPT_LEVEL=0，与 test-fast.sh 同口径）
  git commit -F <文件>

  # ② 合 main 并推送（本地不做全量；全量由 GitHub CI 跑）
  cd "$REPO"
  git merge --ff-only <你的分支>                   # 能 ff 就 ff；不能 ff 先在工作区 git merge main 解冲突，回 worktree 跑快检
  ./target/debug/lx reference --check              # main 上快检复验（便宜四条）
  git push origin main                             # push 后 CI 自动跑全量（开 PR 则合并前就有 CI 结果）
  cd - && git push origin <你的分支>
  git merge main --no-edit                         # 反合：保持分支与 main 同步
  ```

  没有 `origin` 时：上面两条 `git push` 和 `git fetch origin` 直接去掉，合完本地 main 就算完（见上节）。

- **动手前先同步**：见最上面的「开工前必须把 main 最新代码合入当前 worktree」——每次
  动手编码前都执行一次，不只是会话开始时。
- 两边都要过 3 分钟快检：快检红了不提交、不推；反合后快检挂了先修再继续干；CI 红了同修。
- 合并冲突在主干侧解决（`git merge <分支>` 时）；反合时如果冲突，说明主干上有人
  改过同一处，按 main 的意图解，解决后跑一遍 3 分钟快检再提交（全量由合并后的 CI 兜底）。
- 反合产生的是合并提交，直接 `git merge main --no-edit` 提交即可，不要 rebase
  已推送的分支（会把别人的历史改写掉；完整清单见下节）。

## main 必须始终是绿的

`main` 是所有人（和人之外的 agent）的共同基线，一次红的 push 会让别人手上的
`git merge main` 直接带进坏代码，也会让下一个人误以为自己改坏了。所以：

- **本地只负责 3 分钟快检；全量门禁全部交给 GitHub CI**（`push main` 与 `pull_request` 都会触发，
  见 `.github/workflows/ci.yml`）。push 前必须确认 3 分钟快检绿；CI 红了立即就地修（见下）。
  有权限的话推荐开 PR：CI 在合并前先跑全量，绿了再合 main。
- **不许把没在自己分支上过 3 分钟快检的分支合进 main**。典型反例：在自己分支上把
  `main` 合进来（那个 merge 提交根本没验），然后把这个 merge 提交推到 main，
  等于替所有人 commit 了一份未验证状态。
- **推荐在 GitHub 上开 branch protection**：`Require a pull request before merging`
  + `Require status checks to pass`（选齐 CI 的六个 job）。这样「往 main 推未验证
  代码」在物理上被挡住，比靠自觉可靠；没有配置权限时，至少守住上面两条。
- **main 红了就地修，不要绕过**。看到 main 红先判断是不是自己造成的：
  - 自己造成的：留在当前分支修，修完合 main；
  - 别人的：在提交说明里用 `fix(ci): ...` 认领（见下节），尽快修，或者明确
    告知对方由对方修——别一声不响地各自修一遍。

## 门禁分两级：本地「3 分钟快检」+ GitHub CI「全量六条」

目标：**本地改完源码到看到结论 ≤3 分钟**。全量工作全部留给 GitHub CI，本地只验改动影响面。

### 第一级：本地「3 分钟快检」（改完源码后必做，硬预算 ≤3 分钟）

一键跑：`./scripts/check-quick.sh <分组或套件…>`（如 `@tls`、`@platform ffi`；`--list` 看全部分组/套件，
`--only-checks` 只查不改测试的文档/规则改动）。脚本用 git 自动算改过的 md/.lx（基准 `origin/main`
或 `QUICK_BASE=<ref>`），把下面 1–4 步串起来，结束时对照 180 秒预算——超了直接告警「套件选重了」。
手写等价命令如下（脚本只是自动化，不改变口径）：

1. **增量编译**：`cargo build -p lx --locked`（同一 worktree 有热缓存时只编改动；新 worktree 首轮冷编译 ≈10 分钟
   是一次性成本，不计入 3 分钟，建议开工时先 `cargo build -p lx --tests --no-run` 预热一次）。
2. **定向测试**：按改动挑受影响的测试二进制，`cargo test -p lx --test <套件…>`（可给多个）：
   - TLS / HTTPS / HTTP2 → `tls tls_server http_server http2 http_keepalive http_unix`
   - lxpf 平台层 → `platform_ffi`（`packages/lxpf` 是 git submodule，测试前先 `git submodule update --init`）。lxui / linc 已拆到 `wangmingfa/lxui`、`wangmingfa/linc` 仓库，各自跑 `cargo test --manifest-path rust-tests/Cargo.toml`（`LX_BIN` 指向 lx 编译器）；跨仓热模块联调 3 例留在主仓 `crates/lx/tests/lxui_hot.rs`，设 `LXUI_ROOT` 指向 lxui 源码树即可运行，未设且无 `packages/lxui` 时跳过
   - FFI → `ffi`
   - GC → `gc_generational gc_safepoint`
   - 文档块检查 → `doc_verify doc_core_subset`
   - 其它按 `crates/lx/tests/<名字>.rs` 挑最相关的 1–3 个；完全挑不出相关性 = 主干级大改
     （`sema.rs`/`codegen.rs` 全局语义），本地跑最相关的代表套件，其余交给 CI 全量。
3. **只查改过的文档**：`./target/debug/lx check <改过的 md…> --verify-output`（别跑 86 文件全量）。
4. **便宜的检查（合计 <10 秒）**：`./target/debug/lx reference --check`（改了 `core/` 或 sema/codegen
   内建/API 必跑）、`./target/debug/lx fmt --check <改过的 .lx…>`（改了 .lx 才跑）、`cargo fmt --check`、
   `! grep -rn '^AIGC:' docs/ README.md AGENTS.md .agents/ core/ examples/ tests/ crates/`。

规则：快检红了就地修，绿了才 commit；**超过 3 分钟还没出结果 = 选重了**（多半误跑了全量 tests 或全量 docs），
停下来改成定向集合，别硬等。全量 `./scripts/test-fast.sh` 与 86 文件全量文档门禁**不在本地跑**。

### 第二级：GitHub CI「全量六条」（唯一权威，本地不做）

`.github/workflows/ci.yml` 在每次 push / PR 时自动跑全量，本地不再重复：

```sh
./scripts/test-fast.sh            # → CI test job：macOS x86_64/arm64 release（Linux/Windows 暂时注释）+ 按套件分片（TEST_SHARDS/TEST_SHARD），TEST_TIMEOUT=300
./target/debug/lx check docs/tutorial/*.md docs/design/*.md --verify-output   # → CI checks job
./target/debug/lx reference --check               # → CI checks job
cargo fmt --check                 # → CI quality job（cargo fmt --all --check，卡死）
./target/debug/lx fmt --check core/*.lx $(find examples -name "*.lx" | sort) tests/core/*.lx  # CI quality job 目前 continue-on-error（仅报告）→ 本地快检必须查改过的 .lx
! grep -rn '^AIGC:' docs/ README.md AGENTS.md .agents/ core/ examples/ tests/ crates/        # 不在 CI 里 → 本地快检每次跑（<1 秒）
```

CI 另外还有：示例冒烟与丢弃豁免审计（checks job）、tree-sitter 语料（grammar job）、clippy（仅报告）。
**CI 绿才算真绿**；本地 3 分钟快检只是提速自验，不替代 CI。CI 红 → 本地只复现失败的那个套件修正，
不要再跑全量。

**为什么不全量放本地**（wmf 的 Mac Pro：i5-9400F 6 核，12-26 实测；数字随机器和缓存变，别当合同）：
新 worktree 冷编译 `lx` ≈4.5 分钟 + 测试二进制 ≈5.5 分钟；`test-fast.sh` 121 个测试二进制运行墙钟
717.3 秒（总耗时 2575.9 秒 ÷ 并行度 3.59×）；全量文档门禁 86 文件 381 块 ≈3.5 分钟。一轮全量
20–30 分钟。早先「M4 Max 15 秒」的基线不适用于本机，已作废。

**本地快轮与 CI 的分工**：本地定向用 `cargo test -p lx --test …`；`scripts/test-fast.sh` 与
`cargo test -p lx` 的差别——只跑 `-p lx`（不含 workspace 其它 crate）、测试内 `lx` 用 `-O0`、
套件并行启动——但**用例集合和断言完全一致**，退出码口径也一致（任一失败即非 0）。
CI 用同一脚本 `TEST_PROFILE=release` + 分片（`TEST_SHARDS/TEST_SHARD`，各片并集覆盖全部套件；
单套件 `TEST_TIMEOUT=300` 超时判失败；`LX_OPT_LEVEL=0`）。

> `lx check` 的多文件检查与 `--verify-output` 文档块并行度：默认 CPU 核数，环境变量 `LX_JOBS=N`
> 可覆盖（1 = 串行），`lx check -j N` 显式值优先。`.lx` 与 `.md` 按文件统一并行
> （worker = min(budget, 文件数)）；多文件时每份 md 内串行查块，单份 md 保留块级并行。
> 所有输出按命令行文件顺序回放，串行与并行 stdout/stderr
> 逐字节一致（回归测试：`crates/lx/tests/doc_verify.rs::parallel_check_matches_serial_byte_for_byte`、
> `crates/lx/tests/check_parallel.rs`）。`LX_JOBS` 同时作用于 `lx test` 的并行度；`lx test -j N` 显式值仍优先。

> 测试快轮：`./scripts/test-fast.sh` 把 121 个测试二进制并行跑（cargo test 是串行启动它们），
> 并让内部的 `lx` 用 `-O0` 编译生成代码。默认 4 二进制 × 4 线程，`TEST_PARALLEL` / `TEST_THREADS`
> 可调（本机 6 核可设 `TEST_PARALLEL=6`），退出码与 `cargo test` 一致（任一失败即非 0）。
> 全量一轮在本机 ≈12 分钟运行 + 首次编译 ≈5.5 分钟，**只由 CI 跑，本地快检不调用**。
> `LX_OPT_LEVEL=0|1|2|3|s` 控制编译器 cc 优化级别（默认 1），白名单、不改语义。CI 不受影响。

> 可选的 `CC=gcc-14 lx check …`：本机没装 gcc-14，用 `CC=clang` 代理量的 ≈32s（并行后应同比例降）。

> 另外：`cargo clippy -p lx` **不在门禁里**（CI 的 quality job 里 clippy 也是 `continue-on-error` 仅报告），
> 但看板基线写的是「clippy 净增 0」——要卡 clippy 就单独跑一轮，别以为快检绿了它也跟着绿了。

> `cargo test -p lx` 会串行启动 121 个测试二进制，每个用例都起 `lx` → 生成约 7000 行 C
> （其中约 4000 行是重复编译的运行时）→ `cc`。根治要把运行时预编译成静态库，是语言后端重构，
> 另立条目，别塞进门禁优化。

CI 还会跑 Tree-sitter 语料和 macos-15-intel（暂时只保留 macOS x86_64 / arm64，Linux/Windows 与 Linux sanitizer 已注释），本地复现不了，由 CI 兜底。

**平台差异要提前想**：CI 的 ubuntu / windows 用的是真 GCC，macOS 是 clang，
两者对 C99 的宽容度不同。踩过的坑：

- 复合字面量当数组初始化器：clang 放过，GCC 报
  `array initialized from non-constant array expression`；
- MinGW 的 `_setjmp` 是两参内建，一参写法直接编译失败。

本地有 GCC 时，用 `CC=gcc-14` 跑一遍文档校验能提前暴露这类问题：

```sh
brew install gcc    # 一次到位，之后 CC=gcc-14
CC=gcc-14 ./target/debug/lx check docs/tutorial/*.md docs/design/*.md --verify-output
```

改动触及 C 前导 / 宏 / 平台分支时，这一条不是可选项。

## lxui 控件必须支持 UI DSL

`lxui`（独立仓库 `wangmingfa/lxui`）的强制规则：任何新增或对外暴露的 UI 控件（凡构造/返回 `Widget` 或可作为组件放进界面树），都必须同时支持 `ui` DSL 用法，并与控件本体同一笔提交完成——在 lxui 仓库 `dsl.lx` 提供同名 snake_case 标签函数（覆盖常用配置与 `style` 逃生舱）、带子项控件提供 kebab-case 子标签并支持 `${vec}`/spread、示例与回归覆盖 DSL 写法并同步更新 README/设计稿。仅纯状态机/纯逻辑模块可例外，一旦附带 `Widget` 构造就必须补齐。详见 lxui 仓库 README「控件 DSL 规则（强制）」。

## 界面优先复用 lxui 自带控件，不要手写

实现或改造 Linc / lxui 界面时，**优先复用 lxui 仓库已有控件与 `ui` DSL 标签**（如 `input_box_selected` / `input-box`、`scroll`、`tabs`、`sidebar_item`、`switch`、`button` 等），不要把输入框、搜索/筛选框、按钮、滚动条、菜单、列表等控件在业务侧用 `<container>` + 图标 + 文本 + 字符光标（如 `▏`）重新手写一套。现有控件确实缺少所需能力时，应在 lxui 中扩展该控件/配置（同时遵守上面的「lxui 控件必须支持 UI DSL」），而不是在 Linc 里另造轮子；发现已有手写控件时顺手迁移并补回归测试。

## 代码改动必须同步文档

代码和文档要**同一笔**落进来——改完代码就补文档，别留到下次「回头补」。文档滞后是
多 agent 并行时最容易被吃掉的工作：实现的人合完就走了，文档没人接，教程还是旧语法，
下一个来的人照着过期的文档写，踩的坑比省的时间多。

- **触发条件（满足任一就要改文档）**：
  - 加了新特性 / 新内建 / 新标准库方法（`assert_eq`、`Vec::retain_mut` 这类）；
  - 改了语法（新属性、新关键字、词法/语法形态）；
  - **新增语法 / 新关键字**：除教程外必须落 `examples/<特性>.lx`（用户侧可跑演示）+
    `tests/core/<特性>.lx`（回归，输出逐行断言），两样与代码**同一笔**提交；
    只走教程代码块不算完——example 是给人照着抄的入口，tests 才是防回归的锚；
  - 改了 CLI（`lx` 子命令、选项、退出码）；
  - 改了报错文案或错误码（用户会照着诊断修代码）；
  - 修了行为（即使对外签名没变，比如 `break` 不再被 `match` 的 `switch` 抢走）。
- **落到哪**：`docs/tutorial/` 对应章节（按主题找已有小节，别新建平行章节）；
  CLI 用法清单同步 `PROGRESS.md`；语法总览类改动看 `docs/tutorial/02.syntax.md`；
  新语法的 example 与 tests 放仓库根的 `examples/<主题>/` 与 `tests/core/`（命名跟特性走，
  别塞进别人的文件里；目录规则见下节「examples/ 目录规范」）。
- **门禁不替你兜底**：`lx check docs/tutorial/*.md --verify-output` 只校验**已有**教程
  里的代码块能编译、能跑完、行尾输出对得上（跑不通算失败，不再降级成「跳过」；
  故意演示 panic 的块要写 `should-panic`）——**防的是「文档坏了」，不是「文档滞后」**。
  你加了特性不写进教程，这道门禁照样绿。所以同步文档是这一节的责任，不是门禁的。
- **提交规范**：文档和代码**同一笔**提交（见上一节「一个完整单元」），提交说明写清
  「教程 X.Y 同步」；`.agents/TASKS.md` 归档那行也要带上，这是别人核对完成度的依据。
- **改完自验**：`lx check <改过的教程/设计稿 md…> --verify-output` 跑绿（86 文件全量文档门禁由 CI 跑），且新增的教程代码块
  真的写了新特性、跑得出输出——不是空壳占位；新语法的 example 能 `lx run` 跑通、
  tests 回归输出逐行对得上，`lx fmt --check <改过的 .lx…>` / `cargo fmt --check`
  不红（example/tests 也是格式门禁的覆盖范围）。

## 踩坑与优化经验必须写进 `docs/pitfalls/`

遇到疑难杂症（排查很久才定位的 bug、平台/工具链差异、隐蔽的语义边界）或做了性能优化、
试过失败方案的，**解决完必须往 [`docs/pitfalls/`](docs/pitfalls/README.md) 里记一篇文档**，
不要只留在聊天记录、提交说明或代码注释里——那些地方下次没人找得到。

- **触发条件（满足任一就要记）**：
  - 疑难 bug 的根因不直观，或排查过程走过弯路；
  - 性能优化、回归修复、编译器/运行时/GC 策略调整；
  - 试过但无效、有害或需要回退的方案（写清为什么无效，避免下一个人重复踩）；
  - 工具链、构建、跨平台、CI、测试抖动等环境类坑；
  - 基准测试的方法论/保活口径踩坑。
- **怎么写**：先读 [`docs/pitfalls/README.md`](docs/pitfalls/README.md)，按里面的命名与结构写
  （背景与目标、复现/测量口径、现象与证据、根因、改动与效果、失败尝试与边界、可复用清单）。
  新文档要在 `docs/pitfalls/README.md` 的索引里加一行；同一主题大更新开 `-v2.md`，不覆盖旧记录。
- **提交与看板**：能关联当次修复/优化的，和代码**同一笔**提交（文档说明写明「踩坑记录」）；
  纯排查/环境类无代码改动的单独 docs 提交。`.agents/TASKS.md` 归档行也要带上该文档路径。
- **底线**：只写验证过的结论和可复现命令，推测标「待验证」；不要写流水账，不要复制大段无关日志。

## examples/ 目录规范

`examples/` 是用户侧可运行的演示入口，顶层不再堆单文件。新增或修改示例必须遵守：

- **顶层只放主题目录和 5 个特殊目录**，禁止在 `examples/` 根目录新建 `.lx` / `.snap` 文件。
  - 主题目录固定为 10 个：`basics/`（基础语法与控制流）、`types/`（结构体/枚举/泛型/trait/impl/别名）、`std/`（标准库与集合/IO/迭代器）、`errors/`（Option/Result/catch/or/defer/errdefer/panic）、`memory/`（所有权/借用/drop/close/GC）、`async/`（async/spawn/task_group/future/race/sleep/timeout）、`ffi/`、`json/`、`dsl/`、`tooling/`（测试与工具链用法）。
  - 特殊目录保持现状：`bench/`（压测）、`deps/`（多层依赖包）、`failing/`（故意失败用例）、`multi_bin/`（多入口包）、`multi_file/`（多文件模块）。只有工程结构/压测/失败夹具可建独立目录，普通单功能演示禁止建独立目录；新增主题或特殊目录要先改本节。
- **单文件示例**：路径 `examples/<主题>/<特性>.lx`，文件名全小写 `snake_case`，直接描述特性（不要用 `demo`/`example`/`test`/`stageN` 这类前后缀）。一个文件只演示一个特性，同特性多个场景在文件内用函数分节，不按场景拆多个近似文件。文件顶部注释写明演示内容和运行方式。
- **回归配套**：新增/修改特性示例时同步补 `tests/core/<特性>.lx`（名称尽量同名），需要逐行输出断言的加入 `core_std` expectation；教程、设计稿、README 里的示例路径同一笔提交更新。
- **快照**：`<源文件>.snap` 必须与源文件同目录，由 `lx test <文件> --update` 生成，不手改、不放到别处。
- **多文件/包示例**：放独立目录（`examples/<主题>/<项目名>/`，包示例必须带 `lx.toml`），入口沿用 `main.lx` / `lib.lx`，不能拆成多个顶层单文件。
- **格式门禁递归覆盖**：`examples/` 已按主题分层，格式检查用
  `lx fmt --check core/*.lx $(find examples -name "*.lx" | sort) tests/core/*.lx`（`lx fmt` 不接受目录参数），不要再写 `examples/*.lx`。

## 项目文件里不许出现 AIGC 标识块

导出/交付链路偶尔会在 markdown 文件**开头**盖上一段合规 front-matter——十行：`---` / `AIGC:` /
`Label` / `ContentProducer` / `ProduceID` / `ReservedCode1` / `ContentPropagator` / `PropagateID` /
`ReservedCode2` / `---`，然后才是 `# 标题`。这不是内容，是自动加的，肉眼很容易漏。
仓库里的文件必须干净：首行就是标题、`git diff` 只有自己的改动、别人复制粘贴也不会带出无关字段。

真实发生过两次：`docs/design/流星语言FFI设计-v1.md`（专门用 `5b368d5 docs(design): 移除 FFI 稿中自动注入的 AIGC 标识块`
删过一次）、`docs/design/流星语言lxui设计-v1.md`（同一块再次出现，正文 449 行没变、开头多了 10 行）。
所以它进了上面「门禁清单」的第六位，不靠自觉。

```sh
grep -rn '^AIGC:' docs/ README.md AGENTS.md .agents/ core/ examples/ tests/ crates/   # 有输出就是脏
```

- **修法**：删掉文件开头 `---` … `AIGC:` … `---` 整段（十行），确认首行恢复成 `# 标题`，再跑一遍
  `./target/debug/lx check docs/design/*.md --verify-output`（front-matter 在不在都不影响这道门禁，
  但删完顺手确认一下没误伤正文）。
- **已经误提交的**：单独一笔 `docs(design): 移除自动注入的 AIGC 标识块`，不要和功能提交混在一起
  （参照 `5b368d5`），避免别人反合时把戳又带回来。
- **同理拦掉其它工具自动落盘的杂物**：`.loomy-skill-learned-*` 这类技能加载副本、编辑器/脚本
  临时产物，都不许留在项目目录里，也不靠 `.gitignore` 变通——直接删。提交前 `git status --short`
  应当只剩你自己的改动。

## 修 main 红：先认领，别重复修

同一个红灯被两个 agent 各自修一遍，最后必然在合并时冲突，还会丢弃其中一份
（真实发生过：`warn` 与 `warn-ok` 两个等价标记同时在改）。约定：

- 动手修之前，先看这个红是不是有人已经在修：`git log --oneline -5 origin/main`，
  以及最近提交说明里有没有 `fix(ci)` / `fix(ci): 认领 ...`。
- 认领方式：提交说明第一行写 `fix(ci): <一句话现象>`，正文写清红在哪个 job、
  根因在哪一层；先推一版"只建分支"的空提交也可以，目的只是让别人看见。
- 修完立刻合 main（按上面的「提交后必须合入 main」流程），别让红灯挂着。
- 修别人的红时，**只修根因，不顺手重构**：把别人的功能改进混进修复提交，会让
  对方反合时冲突面积翻倍。

## 任务认领：别做别人已经在做的事

两个人做同一件事是并行开发里最贵的浪费（实现一遍、测试一遍、还要在合并时丢掉
一份）。所有任务都登记在 [`.agents/TASKS.md`](.agents/TASKS.md)，下面几条是硬规则。

- **开工前先盘点**（每次动手都做，不只是会话开始）——先确认**没有别的 worktree / 分支
  已经在做同一件事**，再开工。三条信号一起看，只看一条会漏：

  ```sh
  git fetch origin
  git log --oneline -15 origin/main          # 别人刚做了什么
  git branch -r --no-merged origin/main     # 谁手上还有活（远端分支 = 活着的 worktree）
  git worktree list                          # 本机还有哪些工位、各自在哪个分支
  git branch --list --no-merged main         # 无 remote 时改看本地分支（上面几条靠 origin 的会直接报错）
  git log --oneline -3 -- .agents/TASKS.md  # 看板最新认领
  ```

  然后读 `.agents/TASKS.md` 的「进行中」表。三条信号各有盲区：`git branch -r
  --no-merged` 只看到**远端已推**的分支（本地还没推的 WIP 看不见）、`git worktree
  list` 只看到**本机**的工位（别的机器上的 worktree 看不见）、看板可能过期。三者取
  「并集」并叠加下面的「先查重再开工」——任何一条对得上，都说明可能有人在做，换
  任务或去做它的下游，别重做。

  没有 `origin` 时（见前面「没有 remote 时」一节）：`git fetch` 和两条 `origin/main` 命令会直接
  报错，改看 `git branch --list --no-merged main` + `git worktree list` + 看板，此时看板是唯一
  跟别的机器共享的信号。

- **认领 = 往看板追加一行 + 提交**。owner 写自己的名字，分支写实际在用的分支，
  涉及文件写清准备动哪几个；提交说明 `chore(tasks): 认领 <任务>`。只追加自己的
  行，不改别人的行——这样并发认领时 Git 能自动合并，不会互相覆盖。

- **一条任务只能有一个 owner**。已被别人认领的，不重做；去做它的下游（测试、
  文档、依赖它的 API、review），或者换一条没人拿的任务。

- **先查重再开工**：要加的 API / 要修的行为，先在代码和测试里搜一遍有没有：

  ```sh
  grep -rn "<名字>" core/ crates/lx/src/ crates/lx/tests/ docs/
  git log --oneline --all --grep "<关键词>"
  ```

  已经有实现就补测试或补文档，不要重写第二份。

- **分支就是「正在做」的真实信号**。认领后尽早推一个 WIP 提交（哪怕是空提交
  `chore(wip): 开始 <任务>`），让 `git branch -r --no-merged origin/main` 能看见你。
  看板只是索引，分支才是事实；两者不一致时以分支和 `git log` 为准。

- **完成 / 放弃要归档**：完成时删掉「进行中」行、往「已完成」追加一行（带提交号），
  和功能提交放在同一笔；放弃时删行，提交说明写清卡在哪。
- **归档时反向清理「待认领」池**：归档不只搬自己的「进行中」行——还要扫一遍待认领表，
  本次实现已覆盖的行删掉；只覆盖一部分的，把那行改写成剩余缺口，别留旧宽行指着一件
  已经做完的事。没走认领流程直接做完的活（会话拍板、修 main 红），归档时同样回待认领
  池查重清理。
- **发现的新缺口必须回写看板**：实现过程中碰到的已知限制、未闭环口径（哪怕只写在代码
  注释或负向测试里），做完一笔就顺手拆成一条待认领候选回写——带现状和验收锚点，别让
  限制只留在注释里、下次盘点时看不见。
- **宽任务分批做要拆行**：一条待认领覆盖多个缺口时，第一批落地后就把待认领行改成
  「剩余缺口」，不要等全做完才一次性归档；中间状态看板必须对得上实际进度。

- **过期可接管**：「开始」超过 3 小时且对应分支没有新提交（
  `git log --since="3 hours ago" origin/<分支>` 无输出），视为无人推进，任何
  人都可以接手；在新的提交里把 owner 改成自己并备注「接管，原 owner X 无推进」。

- **没活就去「待认领」池挑**。`.agents/TASKS.md` 的「待认领」表列的是核对过
  「main 上还没有」的候选，搬一行进「进行中」就是认领；表里没有合适的再自己立
  新任务。表会过期，认领前仍要 grep 一遍。

- **任务粒度要能一行说清**。「完善标准库」「优化性能」这种不能认领——拆到具体
  API、具体文件、具体红灯再认领，否则必然和别人的活重叠。

## 热点文件：改之前先看谁在动

`crates/lx/src/sema.rs`、`crates/lx/src/codegen.rs`、`core/*.lx` 是最容易撞车的
四处（多 agent 并行时几乎每次都在这撞）。规则：

- 动这几个文件前，先跑 `git log --oneline -5 -- <文件>` 和
  `git log --oneline -5 origin/main -- <文件>`，看最近有没有别人在改同一段；
- 一次提交只碰一个主题：不要在一个提交里同时改 sema 的借用检查和 codegen 的
  Map 模板——冲突时这两种改动混在一起，别人没法按意图解；
- 冲突一律**按 main 的意图解**（别人已经推进的设计优先），解完必须重跑 3 分钟快检（全量由 CI 兜底）；
- 长期解法是把大文件按职责拆开（如 codegen 里 Map / Vec / str 模板分文件），
  拆之前先把「谁在动哪块」对齐，别两个人同时拆同一个文件。

## `core/*.lx` 改动必须重新嵌入

`core/` 下的 `.lx` 文件是通过 `include_str!` 在编译期嵌进二进制的，外置盘 mtime
精度低，改完不重新编译可能仍用旧内容。所以：

```sh
touch crates/lx/src/module.rs    # 强制重编嵌入
cargo build -p lx
```

改完 core 不 touch 就测，会出现「代码明明是新的、行为却是旧的」这种假象。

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
  远端 main 合进分支、解决冲突、跑通 3 分钟快检，再走标准流程合并推送。禁止用
  覆盖式推送把自己的版本当成唯一版本。

  ```sh
  git fetch origin
  git log --oneline HEAD..origin/main   # 有输出 = 远端前进过，必须先反合
  git merge origin/main --no-edit       # 在 worktree 里反合，解决冲突
  cargo test -p lx --test <受影响的套件…>   # 3 分钟快检，绿了再往下走（全量交给 CI）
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
  export CARGO_TARGET_DIR="$REPO-<suffix>/target"
  ```

- 工具链位置由本机 shell 配置决定（`RUSTUP_HOME` / `CARGO_HOME`），统一 `source env.sh` 加载：
  env.sh 已设置则尊重、否则回退标准默认，并自动把 `CARGO_TARGET_DIR` 指到当前仓库的 `target/`。

### 开一个任务就建一个 worktree

```sh
cd "$REPO"
git fetch origin
git worktree add "$REPO-<suffix>" -b <branch> origin/main   # 无 remote 就写 main
```

`-b <branch>` 从 `origin/main` 拉新分支，别在已有的旧分支上接着开新活。

### 任务做完就拆掉这个 worktree

```sh
cd "$REPO"
git worktree remove "$REPO-<suffix>" --force  # 未跟踪的 target/ 要 --force
git branch -d <branch>            # 已合入 main 的分支，本地引用可删
```

- 删之前先确认没丢东西：`git status --short` 为空，且
  `git merge-base --is-ancestor <branch> origin/main` 成立（分支全部内容已在主干上）。
- 本地分支删掉只是少一个引用，远端 `origin/<branch>` 留着当记录，看板「已完成」
  表也写得分支名；要翻历史随时 `git log origin/<branch>`。
