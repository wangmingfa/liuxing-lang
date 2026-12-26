# 流星语言包管理 git 依赖设计 v1

> 对应看板 P3「包管理：git 仓库依赖」。
> 实现位置：`crates/lx/src/manifest.rs`、`gitdep.rs`、`lockfile.rs`、`lsp.rs`、`newpkg.rs`。
> 测试：`crates/lx/tests/git_deps.rs`。

## 1. 目标与非目标

**目标（v1）**

- `lx.toml [deps]` 在本地路径依赖之外支持 git 仓库依赖：URL + 可选 `rev` / `branch` / `tag`。
- 拉取结果缓存到本地目录，重复构建、多项目共享同一份 checkout。
- `lx.lock` 记录解析到的 commit；`lx build --locked` 校验锁文件与当前依赖一致，不一致报 `LX0293`。
- 锁定的 commit 已缓存时不访问网络、甚至不调用 `git`，支持离线重复构建。
- git 不可用、网络失败、ref 不存在等情况给出明确诊断 `LX0300`，不静默失败。

**非目标（v1，留待后续）**

- 不做中心化 registry、包发布、semver 版本求解（那是 P3 最低优先级的另一条）。
- 不支持仓库子目录（`path = "subdir"`）：仓库根就是包根。
- 不处理 submodule、Git LFS、SSH 凭据管理；认证交给本机 git 配置。

## 2. 清单语法

`[deps]` 的依赖值新增 `git` 形态（与 Cargo 一致，使用内联表）：

```toml
[deps]
foo = { git = "https://example.com/foo.git" }
bar = { git = "https://example.com/bar.git", branch = "main" }
baz = { git = "https://example.com/baz.git", tag = "v1.0.0" }
qux = { git = "https://example.com/qux.git", rev = "abc1234" }
withver = { git = "https://example.com/withver.git", branch = "main", version = "^0.3" }
```

规则：

- `path` 与 `git` 互斥，且必须写其中一个；`git` 不能为空字符串。
- `rev` / `branch` / `tag` 至多写一个；`rev` 可以是完整/短 commit，也可以是任意 git 能解析的 revision。
- `version` 可与 `git` 同用：对 checkout 后包自己的 `[package] version` 做兼容性校验（`LX0292`）。
- 未知字段、字段冲突、空值等清单错误统一报 `LX0278`。

## 3. 缓存位置与布局

缓存根目录按以下优先级确定：

1. 环境变量 `LX_GIT_CACHE_DIR`；
2. `<cache_root>/git`，其中 `<cache_root>` 为 `LX_CACHE_ROOT` > `$XDG_CACHE_HOME/lx` >
   `$HOME/.cache/lx`（Windows 用 `%USERPROFILE%\.cache\lx`）> `<系统临时目录>/lx-cache`，
   与其余 lx 缓存共用同一根（见 `cachepaths.rs`）。

布局：

```text
<cache_root>/
  <url_hash>/
    repo.git/            # git clone --mirror 的镜像仓库（保留全部分支与 tag）
    src/
      <commit>/          # 该 commit 的独立工作树（只读使用，按 commit 共享）
    .lock                # 同一 URL 的并发解析互斥锁
```

- `url_hash` 是 URL 的 FNV-1a 64 位十六进制，避免 URL 里的特殊字符进入路径。
- checkout 由本地 clone 镜像再 detached checkout 得到；同一 commit 只物化一次，多项目、多别名共享。
- `lx check -j N` 会并行加载多个包的依赖图，同一 URL 可能同时被解析；用 `.lock` 串行化
  clone/fetch/checkout，避免互相覆盖临时目录。

## 4. 解析、锁定与离线

锁文件位于入口包根目录的 `lx.lock`，其中 git 条目按 `(git, rev/branch/tag)` 匹配清单。

- **锁文件命中**：直接使用锁定的 commit。
  - checkout 已在缓存：完全不调用 `git`，离线且无 git 时也能构建；
  - checkout 缺失：补齐镜像与 checkout（镜像里已有 commit 时不需要网络）。
- **锁文件未命中**：
  - 不带 `--locked`：解析 ref（`rev` / `branch` / `tag` / 默认 `HEAD`），拉取并物化 checkout，
    随后由 `lx build` / `lx run` 写回 `lx.lock`；
  - 带 `--locked`：不解析、不拉取，直接报 `LX0293`（锁文件需要更新）。
- **不带 `--locked` 但锁文件已有匹配条目**：沿用锁定 commit，保证重复构建可复现；
  要更新分支/tag/HEAD 的指向，删除对应锁条目或整个 `lx.lock` 后重新构建（v1 不提供 `lx update`）。
- **`--locked`**：只校验不写；锁文件缺失、条目缺失、ref 变化、`reqs` 变化等一律 `LX0293`。
- `lx check` / `lx test` / LSP 只读锁文件来钉住 commit，不改写 `lx.lock`；`lx build` / `lx run`
  沿用现有同步逻辑。

ref 解析（在镜像仓库上执行）：

| 清单写法 | 解析方式 |
| --- | --- |
| `rev = "..."` | `rev-parse --verify <rev>^{commit}`；镜像里没有时再尝试 `git fetch origin <rev>` |
| `branch = "..."` | `rev-parse --verify refs/heads/<branch>^{commit}` |
| `tag = "..."` | `rev-parse --verify refs/tags/<tag>^{commit}`（annotated tag 自动剥到 commit） |
| 都不写 | `rev-parse --verify HEAD^{commit}`（镜像仓库的默认分支） |

错误口径：

- `LX0278`：清单字段写错（`git` 与 `path` 同时出现、`git` 为空、`rev`/`branch`/`tag` 多写等）。
- `LX0293`：`--locked` 下锁文件与清单不一致，或锁文件写不进去。
- `LX0300`：git 不可用（`LX_GIT` 或 PATH 找不到 `git`）、clone/fetch 失败、ref 找不到、
  锁定 commit 无法物化、缓存损坏。消息附带 git stderr 摘要与排障提示。

## 5. 锁文件格式

路径依赖条目保持原样（输出逐字节不变）；git 依赖条目追加在路径依赖之后，按
`(git, ref, name, version, commit)` 稳定排序：

```toml
[[package]]
name = "foo"
version = "0.3.1"
git = "https://example.com/foo.git"
branch = "main"
commit = "0123456789abcdef0123456789abcdef01234567"
reqs = ["^0.3"]
```

- 清单写了哪个 ref 字段（`rev` / `branch` / `tag`），锁文件就写哪一行；都没写则只有 `git` 与 `commit`。
- 不记录缓存绝对路径，锁文件可跨机器复现。
- 传递 git 依赖同样记录；同名/同 URL 同 ref 的重复引用合并为一条。
- 锁文件仍是 `version = 1`，新增字段对旧锁文件向后兼容。

## 6. 环境变量与边界

- `LX_GIT_CACHE_DIR`：覆盖 git 依赖缓存目录。
- `LX_GIT`：指定 git 可执行文件（默认 `git`），便于本机 git 不在 PATH 时显式指定，也用于测试不可用分支。

边界：

- 仓库根就是包根；不支持子目录、submodule、Git LFS。
- 不做认证管理；私有仓库依赖本机 git 的 credential 配置。
- 不做自动更新（`lx update`）；更新靠删锁条目/删 `lx.lock` 或改 ref。

验收：

- `crates/lx/tests/git_deps.rs` 覆盖默认 HEAD、branch、tag、rev 解析，锁文件生成与 `--locked`，
  锁文件漂移报 `LX0293`，缓存命中后离线/无 git 构建，git 不可用报 `LX0300`，清单字段校验，
  传递 git 依赖。
- 教程 `docs/tutorial/24.build.md`（构建系统与包管理）的依赖/锁文件小节同步 git 依赖写法、缓存与锁定口径；
  `docs/tutorial/02.syntax.md` 保留模块解析语义并指向 24 章。
