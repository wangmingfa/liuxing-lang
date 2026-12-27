# lx CI 跨平台回归修复（P5/P6 后）-v1

## 背景与验收目标

P5/P6（`T raise E` 迁移）推上 main 后，GitHub CI 在 Windows、Linux 与四平台文档门禁仍有失败；目标是把可复现的跨平台回归修绿，并保持本地三分钟快检口径。

## 现象、根因与改动

1. **Windows 运行库编译失败：`struct msghdr` 不存在**
   - 现象：`lx_anet_msghdr_ucred(struct msghdr *mh, ...)` 在 MinGW 下报 `struct msghdr declared inside parameter list` 与 `conflicting types`，导致所有 Windows 测试二进制链不上。
   - 根因：`msghdr` 是 Unix 专有结构，函数签名未按平台隔离。
   - 改动：运行库 `lx_anet_msghdr_ucred` 参数改 `void *mh_raw`，函数体内 `#ifdef __linux__` 再转回 `struct msghdr *`，非 Linux 仅 `(void)mh_raw`；调用点直接传指针。

2. **Windows 文档教程 17 文件句柄块失败：`/tmp` 不存在**
   - 改动：`docs/tutorial/17.resources.md` 示例改为 `let dir = env("TMPDIR") or { env("TEMP") or "." }`，Windows 用 `TEMP`，macOS/Linux 保持 `TMPDIR`。

3. **Windows `spawn_thread` 文档块堆损坏（0xC0000374）**
   - 根因：GC 运行库 `lx_gc_thread_is_main()` 在 `_WIN32` 直接 `return 1`，子线程复用主线程的 `lx_gc_main_state`，线程退出时释放主线程根栈/写屏障缓冲。
   - 改动：跨平台用 `__attribute__((constructor))` 记录主线程 `pthread_t`，Windows 用 `pthread_equal(pthread_self(), lx_gc_main_pthread)` 判断主线程（MinGW winpthreads）。注意 GC 段由 `csplit::externalize_runtime` 按顶层声明/函数拆头文件与实现，**顶层 `#if` 会被拆进头文件导致 .c 无条件编译**，因此不写顶层条件编译。

4. **Ubuntu linc 全套件编译失败**
   - `packages/lxpf/ffi/platform.c`：标题栏/边框拖拽相关函数（`lxpf_resize_*`、`lxpf_route_window_chrome_event`、`lxpf_event_is_cmd_q` 等）只在 macOS 用，缺 `#ifdef __APPLE__` 包裹，Linux 编译报 `NSPoint`/`id` 未定义。已把整段仅 Apple 代码包进 `#ifdef __APPLE__`。
   - `u_linc__view.c` 中 `Option__f32 Some(0.0)`、`viewport_top + Option__usize` 等错类型：根因是 **前端 parse 缓存键缺源码在展开缓冲区里的起始偏移**。`pcache::file_key` 只用 `path + src`，但 AST span 是 `lex_at(src, exp_start)` 的绝对偏移；不同入口/不同 `core` 子集下同一文件 `exp_start` 不同，缓存命中会复用旧偏移 AST，使按 span 索引的 `lowered`/`inferred_let_types` 表与其它模块同偏移节点互相覆盖。修复：`file_key` 加入 `exp_start` 并把缓存版本升到 `lx-frontend-parse-v2`。

5. **Ubuntu `template_many_interps` 输出顺序反了**
   - 根因：模板拼接生成嵌套 `lx_str_concat(lx_str_concat(...))`，C 实参求值顺序未指定，GCC 从右到左。
   - 改动：`codegen.rs` 字符串 `BinOp::Add` 改用 GNU statement expression 固定先左后右：
     `__extension__ ({ lx_str _lx_sl = {l}; lx_str _lx_sr = {r}; lx_str_concat(_lx_sl, _lx_sr); })`。

6. **Ubuntu `net_udp_unix::unix_abstract_example_runs` peer 断言失败**
   - 根因：示例用 `UnixDatagram::connect(path)`，Linux 自动绑定的客户端抽象地址不是 server path，`recv_from` 返回的 peer 不等于 `path`。
   - 改动：`examples/std/unix_abstract.lx` 显式 `bind(client_path)` 后用 `send_to(path)`，断言 `peer == client_path`。

7. **Ubuntu `http2_multiplex_and_reuse_over_tls` 三路并发全部 EOF（约 90s）**
   - 根因：服务端 mux 模式限制只允许 1 条连接，要求三个请求在一条连接上攒满 3 个流才响应；测试用 3 个 `spawn` 任务并发 fetch，但 CI 双核 runner 默认工作线程不足时任务串行执行，服务端凑不齐 3 个流直到 30s 超时关闭，三路依次 EOF（本地 `LX_THREADS=1` 可复现同样 90s 序列）。
   - 改动：测试的 `run_script` 显式传 `LX_THREADS=4`，不依赖 runner 核数（不改产品默认线程数）。

## 验证

- `cargo test -p lx --bin lx`：776 passed。
- `lx check --verify-output docs/tutorial/17.resources.md docs/tutorial/19.concurrency.md`：2 passed / 43 blocks。
- `cargo test -p lx --test template_many_interps`：2 passed。
- `cargo test -p lx --test http2 http2_multiplex_and_reuse_over_tls -- --exact`：1 passed（4.79s）。
- `LX_CACHE_ROOT` 干净目录下 `cargo test -p lx --test linc -- --test-threads=4`：19 passed。
- `lx run examples/std/unix_abstract.lx`（macOS）：输出 `abstract unavailable: ...`；Linux 分支由 CI 验证。

## 后续可复用清单

- 改 `lx_rt.c` 内嵌运行库时，确认 `csplit` 对外部化段落的要求：不要在顶层写 `#if` 决定声明/函数是否存在，改用平台无关声明或 Rust 侧生成。
- 改缓存键时，核对所有进缓存的节点是否携带**绝对 span**；任何 base 偏移（`lex_at`/`exp_start`）都必须进键。
- 跨平台 C 生成：不要依赖 C 函数实参求值顺序，尤其是字符串拼接/模板插值；固定顺序用 statement expression。
- 并发测试不要假设 CI runner 核数/默认 worker 数，需要 N 路同时在飞时显式给 `LX_THREADS>=N`。