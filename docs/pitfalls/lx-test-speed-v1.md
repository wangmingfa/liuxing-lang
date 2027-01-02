# `lx test` 提速 v1：默认 `-O0`、测试驱动/文档示例接入构建缓存与 CI 配置

## 背景与目标

`lx test` 的端到端回归（`lxui`/`linc` 的纯 lx e2e 测试、主仓文档测试）在 GitHub Actions
上占用大量时间：`lxui` Intel job 实测 31.8 分钟（其中 `lx test` 约 16.0 分钟），`linc`
Intel job 27.0 分钟。目标是在**不改变测试语义、保留一测一进程隔离**的前提下压缩：

1. `lx test` 编译测试驱动、源码文档示例与测试子进程内 `lx run` 的编译耗时；
2. 重复跑同一份测试时复用 `lx build` 已有的对象/链接缓存；
3. CI 侧减少重复编译与并行度浪费。

## 测量口径

- 机器：macOS Intel Core i5-9400F 6 核（本机）；GitHub runner 数字来自 `gh run view` 历史记录。
- 编译器：`target/debug/lx`；基线二进制为本轮改动前 `main`（`f87f0219`）构建的副本
  `/tmp/lx-before-testperf`，新二进制为 worktree `perf/lx-test-cache` 构建产物。
- 所有用例均为独立 `LX_CACHE_ROOT`（冷缓存 = 新建空目录；热缓存 = 同一目录再跑一次），
  `LX_TEST_LIVE=0` 走管道重放输出，`-j` 按表格标注。
- `lxui` 命令：`LX_BIN=<lx> lx test tests/lxui_e2e.lx -j N`（133 个测试，无文档块）。
- `linc` 命令：`LX_BIN=<lx> lx test tests/linc_e2e.lx -j 2`（23 个测试，每个会起 `lx run` 编译示例/linc）。
- 微基准：单个 `#[test] fn a() { assert(true) }` 的 `lx test`。

## 现象与证据

- `lx test` 的默认优化级别原本走 `current_build_spec(None)` = `-O1`：测试驱动与文档示例只跑
  毫秒级，却按完整生产优化编译；测试进程内再起 `lx run` 也默认 `-O1`（除非用户显式设
  `LX_OPT_LEVEL`）。`lxui`/`linc` CI 均未设 `LX_OPT_LEVEL`。
- `prepare_file` 编译测试驱动、`run_doc_test` 编译文档块都直接 `cc -o exe c_path`，没有复用
  `lx build` 已有的 `BuildCache`（对象 `.o` + 链接产物）与 `compile_runtime_cached`（运行库 `.o`）；
  重复 `lx test` 每次都重跑整段 `cc`。
- CI 未缓存 `~/.cache/lx`（`check/v1`、`frontend/v1`、`codegen/v1`、`build/v1`、`rt/v1` 等），
  每次从零开始；`lxui`/`linc` 测试分别写死 `-j 2`。

## 根因

1. 测试路径没有接入构建缓存管线，只有前端 parse 缓存接了一部分；
2. 测试默认优化级别与生产构建共用 `-O1`，而 e2e 测试的瓶颈是大量 `lx run` 的 C 编译；
3. CI 缓存与并行度未随测试规模配置，且 GitHub 上 macOS runner 排队本身另占 27~45 分钟。

## 改动

- `crates/lx/src/main.rs`
  - 新增 `resolve_test_opt_level` / `test_opt_level` / `test_build_spec`：显式 `LX_OPT_LEVEL`
    仍按用户值（白名单校验），未设置时 `lx test` 默认 `-O0`；
  - `run_one_test` 启动测试子进程时，若父进程未设 `LX_OPT_LEVEL` 则注入 `LX_OPT_LEVEL=0`，
    让测试内的 `lx run` 继承 `-O0`（用户显式设置时尊重用户值）；
  - 抽取 `compile_program_cached`：把 `/*@runtime-end*/` 拆成运行库 + 程序 TU，运行库走
    `compile_runtime_cached`，程序对象走 `BuildCache::compile_object`，链接走
    `link_executable_cached`；`prepare_file` 与 `run_doc_test` 都改用该路径，临时产物放独立
    `lx-test-*`/`lx-doc-*` 目录并在结束时递归删除（失败保留 C 源码供排查）；
  - 清理临时产物用 `remove_temp_artifact` 兼容目录与文件；
  - `USAGE` 同步 `lx test` 默认 `-O0` 与 `LX_OPT_LEVEL` 说明，重新生成 `docs/tutorial/22.reference.md`。
- 文档：`docs/tutorial/20.toolchain.md` §20.5、`docs/tutorial/24.build.md` 缓存说明同步。
- 回归：`crates/lx/tests/test_cache.rs` 校验同一份源码第二次 `lx test` 所有 `build-cache`
  统计 `0 miss`、有命中，并断言测试子进程看到默认 `LX_OPT_LEVEL=0`；`crates/lx/src/main.rs`
  单测覆盖默认 `-O0` 与显式值解析。
- 两仓 CI（`lxui`/`linc` 的 `.github/workflows/ci.yml`）：job 级 `LX_OPT_LEVEL=0`、`LX_JOBS=4`；
  `actions/cache@v4` 缓存 `~/.cache/lx`（key 按 OS/arch/run_id，`restore-keys` 滚动恢复）；
  `lxui` e2e 并行度 `-j 2` → `-j 4`，`linc` 保持 `-j 2`（每个用例都会重编 linc，控制内存）。

## 效果

| 场景 | 改动前（旧 lx，无 env，-j2） | 改动后（新 lx，无 env） | 说明 |
| --- | --- | --- | --- |
| lxui 133 测试，冷缓存 | 443.14s | 205.63s（-j4） | -53.6%，约 2.15× |
| lxui 133 测试，热缓存（同一 root） | 171.18s（旧 lx，-j2） | 47.38s（新 lx，-j4） | 对比旧基线冷缓存 -89.3%，约 9.35× |
| linc 23 测试，冷缓存 | 177.40s | 127.05s（-j2） | -28.4%，约 1.40× |
| linc 23 测试，热缓存（同一 root） | — | 56.18s（-j2） | 对比旧基线冷缓存 -68.3%，约 3.16× |
| 单测微基准 `lx test` 第 2 次 | 0.96s | 0.62s | -35%；第 1 次新路径 1.24s vs 旧 1.06s（拆 runtime/缓存写入的固定开销） |

- 缓存命中证据：同一含 1 个 `#[test]` + 1 个文档块的源文件首次 `lx test` 两组统计均为
  `build-cache: 0 hit, 2 miss`，第二次均为 `build-cache: 2 hit, 0 miss`。
- 未改动的一测一进程隔离语义保持不变（panic 仍 `exit(1)`、每个测试从干净 GC 状态开始）。
- 注意：`lxui`/`linc` CI 下载的是主仓最新 **Release** 的 `lx`；本轮主仓代码要等下一次发布才进
  CI，发布前 CI 立即吃到的是 job 级 `LX_OPT_LEVEL=0`、`-j 4` 与 `~/.cache/lx` 缓存。

## 失败尝试与边界

- 不改成同进程批量跑测试：`lx` 的 `assert`/`panic` 生成代码是 `exit(1)`，同进程会把后续测试带走，
  且 GC 状态不再每测重置；不为了提速引入语义风险。
- 单测微基准冷启动新路径略慢（1.24s vs 1.06s）：拆运行库 + 写缓存 + 链接缓存的固定开销；
  只在极小测试（1 个测试、无重复）上可见，大套件（`lxui`/`linc`/文档测试）收益远超。
- `linc` e2e 不提到 `-j 4`：每个用例都起 `lx run` 编译 linc，4 并发在 7GB GitHub runner 上有
  内存与磁盘竞争风险；先保持 `-j 2`，靠 `-O0` 与缓存拿收益。
- `lx bench` 的默认 `-O2` 不变（基准需要优化级别）；`LX_OPT_LEVEL` 显式设置时 `lx test` 也
  不改写用户值。

## 后续可复用清单

- 改 `lx test`/`lx bench` 编译路径时，优先复用 `BuildCache` 与 `compile_runtime_cached`，不要直接
  `Command::new(cc)` 拼整条编译命令；
- 测试临时产物用目录隔离并接入 `remove_temp_artifact`，避免 `remove_file` 对目录静默失败；
- CI 上 macOS 排队时间（27~45 分钟）与 job 执行时间是两回事，看 `gh run view` 要拆开看；
- 排查缓存是否真的命中，用 `LX_BUILD_CACHE_STATS=1` 并看每个 `BuildCache` 实例的统计行。

## 验证

- `cargo test -p lx --test test_cache --test test_parallel --test test_asserts --test doctest --test incremental_build`
- `cargo test -p lx --bin lx test_opt_level`（单测）
- `lx check docs/tutorial/20.toolchain.md docs/tutorial/24.build.md docs/tutorial/22.reference.md --verify-output`
- `cargo fmt --all --check`、`./target/debug/lx reference --check`
