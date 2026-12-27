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
3. **v1 对 `http2_multiplex_and_reuse_over_tls` 的判断也不准确：不是工作线程数不足**
   - 现象：CI Ubuntu 上即使测试已显式设置 `LX_THREADS=4`，仍约 112s 三路 `unexpected eof while reading`；随后 `seq1/seq2` 正常。这符合服务端只接受 1 条 mux 连接、等 3 个 pending 流，客户端只发出 1 个流直到 30s 服务端超时关闭。
   - 根因：`lx_anet_h2_poll` 在判断同连接无空位（等待对端 SETTINGS/并发上限）或等待流完成而挂起 fd 时，是**先释放 `lx_h2_mtx` 再 `lx_fdw_register`**。竞态窗口里另一个任务拿到锁、读到初始 SETTINGS 或完成流并调用 `lx_fdw_wake_fd`，此时本任务还没注册等待项，唤醒丢失；之后注册的等待项只能等 fd 下一次可读，而服务端在等第 2/3 个流（不会发数据），直到 30s 超时关闭连接，三路一起 EOF。CI 负载/时序下概率高，本地很快通过。
   - 修复：`codegen.rs` 内嵌运行库把 `lx_fdw_register` 移到仍持有 `lx_h2_mtx` 时执行，保证任何状态变化要么发生在本轮检查之前（本轮能看到），要么发生在注册之后能唤醒本任务；不再有「检查后、注册前」的丢唤醒窗口。`LX_THREADS=4` 保留（让三路请求确实并行），但不再是根因解释。
4. v1 其余修复（`msghdr`、教程 17 `TEMP`、GC 主线程记录、字符串拼接 statement expression、`unix_abstract` 显式 bind）保持有效。

## 验证

- `cargo test -p lx --test frontend_cache`：8 passed（恢复 parse 缓存增量命中语义）。
- `cargo test -p lx --test ui_dsl xml_dsl dsl_config runtime_dsl template_many_interps platform_ffi`：全部通过。
- `cargo test -p lx --bin lx`：777 passed。
- 干净 `LX_CACHE_ROOT` 下 `cargo test -p lx --test linc -- --test-threads=4`：19 passed。
- `cargo test -p lx --test http2 http2_multiplex_and_reuse_over_tls -- --exact`：通过（重复 2 次）。
- `cargo fmt --all --check` 通过。

## 后续可复用清单

- DSL 生成 AST 的占位 span 必须**只依赖源码位置/结构**，不能依赖全程序展开顺序的全局计数器；否则任何按 span 做键的缓存（sema 前端单元缓存、DSL 命名归一表）都会跨入口/跨 core 子集串位。
- 并发等待注册「先检查条件、后注册 fd 等待」必须在保护条件的同一把锁内完成，或者在注册后重新校验条件；否则状态变更方在窗口内发出的 wake 会丢失。
- 给缓存键加偏移前先确认缓存值里的 span 是否已有 path+local 重映射；不要用让所有缓存失效的键字段去掩盖真正的 span 生成问题。
- 排查跨平台 C 编译失败时，按 `_APPLE__` / `_WIN32` / `__linux__` 扫描全文件，而不只看首次报错附近的函数段。
