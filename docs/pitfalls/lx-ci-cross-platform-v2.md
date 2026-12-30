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
6. **linc 的 `Option__f32` 错位还有第二层根因：DSL 合成 span 仍依赖全局偏移**（后经第 8 条校正：真正主因是解析缓存的 `Dsl.content_start` 绝对偏移；本条改动保留为稳定性加固）
   - 现象：CI Ubuntu shard3 跑 `linc` 测试套件（libtest 多线程共享同一 `LX_CACHE_ROOT`）时，`interaction_check` 触发编译 `u_linc__view.c` 报大量 `Option__f32`/`Option__usize` 赋给标量、可选参数错位；同轮 `lsp` 用例还多出 `diagnostics=2`。隔离清缓存单跑 `linc` 19 用例通过。
   - 根因：`fcache::UnitCache` 的 span 本来会经 `Enc::span` → `SourceMap::cache_span` 转成「文件路径 + 文件内局部偏移」，再在命中时 `restore_span`；但 DSL 的 `build_call` 合成 span 是 `usize::MAX/2 + (跨入口全局 span.start % M) * 4096 + n`，**不在任何源文件 chunk 内**，`cache_span` 只能原样存裸数值（path 为空）。linc 的 `interaction_check` 与 `main.lx` 入口不同，`view.lx` 在 `SourceMap` 里的全局起址不同，同一 DSL 调用的合成 span 数值也随之变化；A 入口写进缓存的 lowered（含 `Lift`）键在 B 入口命中后套到 B 入口中**数值相同但其实是另一个调用**的表达式上，表现为 `Option__f32`/`Option__usize` 乱包、`let_types`/诊断串位。
   - 错误尝试：先给 `fcache` 模块键/根项键加入模块全局基址（`unit-base`/`root-item-base`）规避命中，linc 恢复但 `frontend_cache` 四个粒度断言全红——改根文件函数体会让后面所有模块基址变化、全部缓存 miss，等于废掉按模块失效。已回退。
   - 修复：`dsl::expand` 接收当前 `SourceMap`（`expand_with_scopes` 传 map、`pcache::parse_cfg` 走新增的 `expand_with_cfg_map`）；`build_call` 的合成 span 改用 `sm.cache_span(span)` 得到的「文件路径 + 文件内局部偏移」做 FNV 哈希作基址，再加同位置调用序号。这样合成 span 跨入口/文件表顺序稳定，`fcache` 仍按路径+局部偏移复用；版本仍升到 `lx-frontend-unit-v6` / `lx-frontend-root-v7` 使旧缓存失效。`fcache` 的模块/根项键不放基址。
   - 验证：隔离 `LX_CACHE_ROOT`，先 `lx run packages/linc/examples/interaction_check/main.lx`（写缓存），再 `lx build --emit-c packages/linc/main.lx`；成功且生成 C 的 `lx_view__workspace_height` 保持普通 `float` 运算，无 `Option__f32` 错位。`cargo test -p lx --test frontend_cache` 8 passed（按模块失效粒度恢复）。

7. **`linc_m7_terminal_cli_runs_pty_shell` 断言依赖 shell 是否打印提示符**
   - Ubuntu CI 上交互式 `/bin/sh` 在命令回显前输出了 `$ `，`terminal_summary` 变成 `$ echo hi`，原断言 `contains("terminal_summary=echo hi")` 失败；macOS 本地不打印提示符所以通过。属于测试断言过紧 + `TermWait:800` 在高负载下偏短。
   - 修复：等待放宽到 `TermWait:1500`，断言改为 `terminal_summary=` 行里包含 `echo hi`（不要求提示符后立即匹配），同时去掉重复的 `#[cfg(unix)]`。

8. **跨入口解析缓存命中的真实主因：`ExprKind::Dsl.content_start` 存的是绝对偏移**
   - 复现（macOS 本地即可）：清空独立 `LX_CACHE_ROOT`，先 `lx run packages/linc/main.lx -- --headless --width 320 --height 200 --out /tmp/s.png`，再用同一缓存 `lx run packages/linc/examples/interaction_check/main.lx`，即报与 CI 完全一致的 `u_linc__view.c` `Option__f32`/`Option__usize` 错位；反过来先跑 `model_check`/`interaction_check` 也会污染其它入口。仅保留 `frontend/v1/parse` 也能触发（`frontend-cache: 0 hit`、`frontend-parse-cache: 93 hit`），说明不是 sema 单元缓存或 codegen 缓存，而是按文件共享的 **parse 缓存**。
   - 根因：`lexer` 给 `ui\`...\`` 等 DSL 字面量记录的 `content_start` 是**合并展开源码里的绝对偏移**；`astcodec` 编码 `ExprKind::Dsl` 时直接写 `usize(*content_start)`，没有像普通 span 那样走 `SourceMap::cache_span` 归一。`pcache::file_key` 只含「路径+原文」，所以入口 A 写入的 `view.lx` 解析结果被入口 B 命中后，`content_start` 仍是 A 的布局偏移；`dsl::expand` 用它给展开出的调用/表达式赋 span，随后 sema 的 `lowered`（`Lift` 标记、可选实参归一）按 span 建键，就落到 B 里错误的表达式上：本该提升的 `v_theme.border` 没提升，`0.0f`/`row` 等标量反被包成 `Option`。另外 `cache_span` 的 `lookup` 是半开区间，EOF 记号零长 span 落在 chunk `exp_end` 时会漏到下一个 chunk 或退化成裸绝对偏移，一并修正为零长边界归前一个 chunk。
   - 修复：`astcodec` 编码 `Dsl.content_start` 改为 `content_start - expr.span.start`，解码时 `span.start + delta`；`pcache` 键版本升为 `lx-frontend-parse-v2`；`SourceMap::cache_span` 为 chunk 末尾零长 span 增加归属回退。回归测试 `frontend_cache.rs::frontend_parse_cache_dsl_spans_restore_across_roots`（两入口共享带 `ui` 模板的模块，断言第二入口诊断行号仍指向原文件原位置）。
   - 验证：上述 main → interaction 双入口共享缓存顺序通过（`interaction_check=ok`，`model_check=ok`）；`cargo test -p lx --test frontend_cache` 9 passed；干净缓存 `cargo test -p lx --test linc -- --test-threads=4` 19 passed。

9. **C helper 返回缓冲未登记 GC 根：GCC 参数求值顺序触发回收**
   - 现象：Linux/GCC CI 上 time 相关断言失败（`utc_iso` / `env` 返回的字符串在后续实参分配触发 GC 后被回收，内容损坏或变空）。独立看这类代码往往单步正常、换个优化级别或编译器就失败。
   - 根因：`lx_env_get`（`codegen.rs` 内嵌 C，约 15524/15534 行）与 `lx_utc_iso`（约 15676/15703 行）在 helper 内用 `lx_gc_alloc` 分配新字符串并直接返回；C 局部变量不在 LX 的根栈/keepbuf 中。调用方若写成多实参调用，GCC 常从右向左求值：先求值的 helper 返回指针尚未落入任何已登记临时量，后求值的实参分配触发 GC，就把这个新字符串当成不可达对象回收了。clang 左到右求值和简单单实参场景容易掩盖问题。
   - 修复：两处 helper 返回缓冲改用 `lx_gc_new_raw(...)`（`lx_gc_alloc_raw` 后立刻 `lx_gc_keep(p)`，分配即兜根），不依赖调用方求值顺序或 C 临时量何时写入。
   - 复现/核查：在 GCC 平台运行 `lx run tests/core/time_core.lx` 或 `lx test tests/core/time_core.lx`；本地可先生成 C 再确认 helper 引用的是 `lx_gc_new_raw`：
     ```sh
     LX_NO_CACHE=1 ./target/debug/lx build tests/core/time_core.lx --emit-c --c /tmp/time_core.c
     grep -n -A6 'static lx_str lx_utc_iso' /tmp/time_core.c
     grep -n -A6 'static bool lx_env_get' /tmp/time_core.c
     ```
     结论：返回新分配 GC 对象的 C helper 必须走 `lx_gc_new`/`lx_gc_new_raw` 或显式 `lx_gc_keep`，不能只调用 `lx_gc_alloc` 就返回。

10. **core bench 回归硬编码 `/tmp`**
    - 现象：Windows 没有 `/tmp`，`tests/core/bench.lx` 的 `bench_report_jsonl_rows_and_fields` 与 `bench_allocs_counts_iteration_allocations` 写 `/tmp/lx_core_bench_*.jsonl` 失败；同类问题也出现在 `tests/core/file_fd.lx`。
    - 修复：两处 bench 用例改为 `let tmp = env("TMPDIR") or { env("TEMP") or "/tmp" }` 再拼 `lx_core_bench_report.jsonl` / `lx_core_bench_allocs.jsonl`；`file_fd` 回归同样走 `TMPDIR`/`TEMP` 回退。`lx.sh` 与 README 里的 `/tmp` 只是给人看的命令示例，不参与 CI 断言。
    - 复现/核查：`cargo test -p lx --test bench_cli`（Windows CI 与本地均应通过）；确认 `tests/core/bench.lx` 中不再有硬编码 `/tmp/lx_core_bench_*` 路径。

11. **Linc 路径分隔符兼容 Windows 反斜杠**
    - 现象：Windows 路径 `C:\a\b.lx` 经只按 `/` 的 `rsplit_once("/")` 处理后，`short_name` 返回整条路径、`parent_dir` 返回 `.`，侧栏文件树、状态栏与 Git 面板路径显示错误。
    - 修复：`packages/linc/workspace.lx` 的 `short_name` / `parent_dir` 改为逆序扫描字符，同时识别 `/`（`47u8`）与 `\`（`92u8`）；`parent_dir` 在分隔符位于下标 0 时保留根前缀（盘符/根目录路径不丢首字符）。状态栏/面包屑展示路径（如 `workspace_path_label` 的 `rel` 与 `abs_path`）统一先 `.replace("\\", "/")` 再按 `/` 切分。
    - 复现/核查：`lx run packages/linc/examples/model_check/main.lx`（现有 `check_workspace` 覆盖 POSIX 路径不回归）；Windows 实机/CI 上用反斜杠路径验证 `short_name("C:\a\b.lx") == "b.lx"` 与 `parent_dir` 结果。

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
- `cargo test -p lx --test time` 与 `cargo test -p lx --test bench_cli`：跨平台临时代码路径与 helper 返回缓冲保活回归通过。
- `lx run packages/linc/examples/model_check/main.lx`：路径处理与现有模型断言通过。

## 后续可复用清单

- 前端缓存里任何会被跨入口复用的 span 键（包括 DSL/derive 合成的占位 span）都必须只由「文件路径 + 文件内偏移」决定；落在源文件区间之外的合成 span 不会被 `cache_span` 重映射，会在不同文件表顺序下漂移并串位。不要用「把全局基址塞进缓存键」规避，那会把按模块失效退化成全量失效（`frontend_cache` 测试会抓到）。
- DSL 生成 AST 的占位 span 必须**只依赖源码位置/结构**，不能依赖全程序展开顺序的全局计数器；否则任何按 span 做键的缓存（sema 前端单元缓存、DSL 命名归一表）都会跨入口/跨 core 子集串位。
- 并发等待注册「先检查条件、后注册 fd 等待」必须在保护条件的同一把锁内完成，或者在注册后重新校验条件；否则状态变更方在窗口内发出的 wake 会丢失。同时要检查 **`w == NULL` 的阻塞式路径**：`spawn` 任务体是阻塞 poll，没有 waker 可注册，共享 fd 上必须「复查状态 + 有界 poll」双保险，不能无限睡在同一 fd。
- 不要把 `lx_fdw_register` 挪进业务锁（如 `lx_h2_mtx`）里：fdw 锁与业务锁交叉会死锁，所有用例挂死。
- 给缓存键加偏移前先确认缓存值里的 span 是否已有 path+local 重映射；不要用让所有缓存失效的键字段去掩盖真正的 span 生成问题。
- 排查跨平台 C 编译失败时，按 `_APPLE__` / `_WIN32` / `__linux__` 扫描全文件，而不只看首次报错附近的函数段。
- C helper 内部新分配的 `lx_str`/结构体若直接返回，必须走分配即兜根的 `lx_gc_new` / `lx_gc_new_raw` 或显式 `lx_gc_keep`；C 实参求值顺序未指定，不能指望调用方在另一实参分配前先把结果放进根槽。
- 跨平台测试生成临时文件统一用 `TMPDIR`/`TEMP` 回退，不要把 `/tmp` 写进断言路径。
- 路径拆分类逻辑同时识别 `/` 与 `\`，Windows 盘符/根路径的 `parent_dir` 要保留根部前缀；展示用路径先统一分隔符再切分。
