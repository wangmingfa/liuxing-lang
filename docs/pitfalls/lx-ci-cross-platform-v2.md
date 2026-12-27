# lx CI 跨平台回归修复（P5/P6 后）后续收口 -v2

## 背景与校正

承接 `lx-ci-cross-platform-v1.md`：首轮修复提交 `22570063` 后 CI 仍红，本轮根据新日志定位到 v1 中两处结论不准确，并补齐平台层保护。

1. **v1 对 linc Option 错类型的根因判断有误：不是 parse 缓存键缺 `exp_start`**
   - v1 把 `u_linc__view.c` 的 `Option__f32` 错位归因于 parse 缓存键，给 `pcache::file_key` 加了 `exp_start`，结果 `frontend_cache` 两个增量解析断言失败（根文件源码变化后其它文件 `exp_start` 变化全部 miss，重解析数 3/2 而非 1），而且 parse 缓存的 AST span 本就会经 `astcodec` 的 `cache_span`/`restore_span` 按当前 `SourceMap` 还原。
   - 真实根因：`dsl::UiCtx::synth_span()` 用全程序全局计数器生成合成调用 span（`usize::MAX/2 + n`）。同一 `ui` 模板在不同入口（linc 的 `model_check`/`interaction_check`/`main.lx`）展开时，先生成哪些模块不同，同一个 `container(...)` 调用点拿到的合成 span 数值也不同；`fcache` 按 span 存 `lowered`，暖缓存跨入口命中时把别处同编号 DSL 调用的实参归一/提升错套过来，导致部分可选参数未包 `Option::Some`、另一些被重复包或类型写成 `double`。
   - 修复：`dsl.rs` 去掉全局计数合成 span，改为 `Ctx::synth_seq` 按 `span.start` 计数，`build_call` 以源码偏移为基、同偏移调用序号为低位生成稳定 span；同步把 `fcache` 模块键/根项键版本升到 `lx-frontend-unit-v5`/`lx-frontend-root-v6` 使旧缓存失效。`pcache::file_key` 恢复 v1（不加 `exp_start`）。
2. **Ubuntu linc `platform.c` 还有一处未保护的 macOS 辅助函数**
   - v1 提交后 Linux 报 `packages/lxpf/ffi/platform.c:1975` 的 `id`/`SEL`/`CGRect` 未定义：`lxpf_center_window`、`lxpf_primary_screen_height`、`lxpf_round_i32`、`lxpf_set_window_position_raw` 在文件前半段、未被之前的 `#ifdef __APPLE__` 覆盖。
   - 修复：把这四个函数整体包进 `#ifdef __APPLE__`；用脚本扫描非 `__APPLE__` 分支中残留的 `id/SEL/CGRect/objc_*` 标记，确认只剩注释。
3. **`http2_multiplex_and_reuse_over_tls` 是共享 h2 连接上的丢唤醒，不是工作线程数不足**
   - 现象：CI Ubuntu 上即使测试已显式设置 `LX_THREADS=4`，仍 300s/92s 后三路 `unexpected eof while reading`；服务端只收到不足 3 个流、等 30s 超时关闭，客户端三路一起 EOF；`seq1/seq2` 正常。本地单跑 2–3s 通过，但 4 路并行重复可稳定复现 32s/92s/300s。
   - 根因分两层：
     1. `spawn` 的任务体在工作线程里以 **`w = NULL`（阻塞式 poll）** 跑 future，不是注册 waker 的异步模式；`lx_anet_h2_poll` 在 `!w` 分支直接 `lx_fdw_block(fd, evt)` 无限 poll。同一连接有多个任务共用 fd：A 线程读到初始 SETTINGS 或读完某路响应后会 `lx_h2_gen++`，但阻塞式等待者没有可被 `lx_fdw_wake_fd` 唤醒的注册项；如果它在 A 消费掉可读事件之后才进入无限 poll，就会一直睡到服务端 30s 关闭。第二/三路因此没发出请求，服务端 `pending < 3` 死等。
     2. 第一次改用「持 `lx_h2_mtx` 调 `lx_fdw_register`」会让 poller 线程/唤醒路径在持 fdw 锁时与 h2 锁发生交错，所有 http2 用例挂死，已回退；随后只加 `lx_h2_gen` 等待代校验但只覆盖了 `w != NULL` 的注册路径，阻塞式 `!w` 路径仍丢唤醒，所以 CI 仍红。
   - 最终修复：保留 `lx_h2_gen` 等待代用于注册式等待者（注册后复查代，变化则取消等待回到循环）；`!w` 阻塞路径在睡之前先持锁复查 `lx_h2_gen`，再调用新增的 `lx_fdw_block_ms(fd, evt, 20)` 有界 poll 兜底「复查后→poll 前」的竞争窗口，醒来回到循环重查状态。`lx_fdw_register` 始终在锁外调用，避免锁序死锁。`LX_THREADS=4` 保留但不是根因。
4. **其它同批 CI 基线修复**（保持有效）
   - `tests/core/file_fd.lx` / `crates/lx/tests/file_fd.rs` 不再硬编码 `/tmp`，改用 `TMPDIR`/`TEMP`（Windows 没有 `/tmp`）。
   - `tls_server` 的 4 个 Unix socket 用例与 `linc` 的 `/bin/sh` PTY 用例加 `#[cfg(unix)]`。
   - `http_server` 测试的连接 deadline 15s → 60s，避免 Windows 并行负载下误超时。
   - Windows `WORK_STACK_SIZE` 单列为 2MB：2000 项二元链在 Windows 1MB 工作线程栈上溢出；预算单测按平台断言上限。
   - `net_udp_unix::unix_credentials_example_runs` 中 client/server 两行并发打印顺序本就不定，断言改为按行集合 + 汇总行在最后。
   - **`place_root` 元组下标未归一**：AST 里 `pair.1` 的字段名是 `"1"`，但 drop glue / skip 掩码按 C 字段名 `f1` 记账。`let mut rf = pair.1` 搬出 File 后记不到已移出，元组退出时把 `pair.f1` 再 drop 一次；同一进程多线程下刚释放的 fd 号会被 SCM_RIGHTS 接收复用，陈旧副本再 close 就关掉主线程刚收到的 fd，表现为 `unix_scm_rights_async_roundtrip_and_errors` 偶发 `File close: Bad file descriptor`。`place_root` 把纯数字段名归一成 `fN`；`tests/core/try_move.lx` 增加元组字段搬出回归，验证 drop 只发生一次。
   - CI workflow：`TEST_TIMEOUT` 300s → 900s；Windows 降为 `TEST_PARALLEL=2`/`TEST_THREADS=2` 避免 MinGW `cc1` OOM 与 `collect2` 缺失，Apple 降为 3×2 避免 linc 套件超时，各平台 job timeout 上调。
5. v1 其余修复（`msghdr`、教程 17 `TEMP`、GC 主线程记录、字符串拼接 statement expression、`unix_abstract` 显式 bind）保持有效。
6. **linc 的 `Option__f32` 错位仍有第二层根因：前端单元缓存键缺模块全局基址**
   - 现象：CI Ubuntu shard3 跑 `linc` 测试套件（libtest 多线程共享同一 `LX_CACHE_ROOT`）时，`interaction_check` 触发编译 `u_linc__view.c` 报大量 `Option__f32`/`Option__usize` 赋给标量、可选参数错位；同轮 `lsp` 用例还多出 `diagnostics=2`。本地清缓存单跑 `linc` 19 用例、或 CI 里未先写坏缓存的其它 linc 用例都通过。
   - 根因：`fcache::UnitCache` 里的 `lowered` / `let_types` / `await_sites` / `raise_sites` / `borrow_conflicts` / `diags` 存的都是**全程序全局 span**，但模块键只包含模块名/源码/接口，不含该模块在本次编译文件表里的起始偏移。linc 的 `interaction_check` 与 `main.lx` 入口不同，`packages/linc/view.lx` 被拼进 `SourceMap` 的基址不同；先跑的入口把带 Lift 标记的全局 span 写进缓存，后跑入口命中同一模块键，就把 Lift 套到错位偏移的普通表达式上（同理 `let_types`/诊断也串位）。DSL 合成 span 稳定化只解决了 span 编号碰撞，没有解决全局基址漂移。
   - 修复：`fcache` 模块键加入 `unit-base:{m.span.start}`、根项键加入 `root-item-base:{item_span.start}`，版本升到 `lx-frontend-unit-v6` / `lx-frontend-root-v7`，只有文件表布局一致时才复用带全局 span 的缓存。
   - 验证：隔离 `LX_CACHE_ROOT`，先跑 `lx run packages/linc/examples/interaction_check/main.lx`（写缓存），再编译 `packages/linc/main.lx --emit-c`；生成的 `view__workspace_height` 不再出现 `Option` 包裹，`editor_pos_at_in` 保持正常返回类型。

## 验证

- `cargo test -p lx --test frontend_cache`：8 passed（恢复 parse 缓存增量命中语义）。
- `cargo test -p lx --test ui_dsl xml_dsl dsl_config runtime_dsl template_many_interps platform_ffi`：全部通过。
- `cargo test -p lx --bin lx`：777 passed。
- 干净 `LX_CACHE_ROOT` 下 `cargo test -p lx --test linc -- --test-threads=4`：19 passed。
- `cargo test -p lx --test http2 http2_multiplex_and_reuse_over_tls -- --exact`：单跑通过；4 路并行重复 8 轮（32 次）全部通过，最慢 5.13s，不再出现 30s+ 等待。
- `cargo test -p lx --test net_udp_unix unix_credentials_example_runs`：通过。
- `cargo test -p lx --test try_move` 与 `net_udp_unix unix_scm_rights_async_roundtrip_and_errors`：通过；删除 `pair.f1` 已移出后的重复 drop。
- 隔离缓存下先 `lx run packages/linc/examples/interaction_check/main.lx` 再 `lx build --emit-c packages/linc/main.lx`：成功，生成 C 中 `lx_view__workspace_height` 为普通 `float` 运算，无 `Option__f32` 错位。
- `cargo fmt --all --check` 通过。

## 后续可复用清单

- 把带**全局 span** 的前端缓存值按「模块键」复用时，键必须覆盖该模块在 `SourceMap` 中的起始基址（或把缓存 span 统一重映射成文件内相对偏移）；否则不同入口/文件表顺序共享缓存时，span 会静默套到别的表达式上。多线程测试共享默认缓存目录最容易偶发暴露。
- DSL 生成 AST 的占位 span 必须**只依赖源码位置/结构**，不能依赖全程序展开顺序的全局计数器；否则任何按 span 做键的缓存（sema 前端单元缓存、DSL 命名归一表）都会跨入口/跨 core 子集串位。
- 并发等待注册「先检查条件、后注册 fd 等待」必须在保护条件的同一把锁内完成，或者在注册后重新校验条件；否则状态变更方在窗口内发出的 wake 会丢失。同时要检查 **`w == NULL` 的阻塞式路径**：`spawn` 任务体是阻塞 poll，没有 waker 可注册，共享 fd 上必须「复查状态 + 有界 poll」双保险，不能无限睡在同一 fd。
- 不要把 `lx_fdw_register` 挪进业务锁（如 `lx_h2_mtx`）里：fdw 锁与业务锁交叉会死锁，所有用例挂死。
- 给缓存键加偏移前先确认缓存值里的 span 是否已有 path+local 重映射；不要用让所有缓存失效的键字段去掩盖真正的 span 生成问题。
- 排查跨平台 C 编译失败时，按 `_APPLE__` / `_WIN32` / `__linux__` 扫描全文件，而不只看首次报错附近的函数段。
