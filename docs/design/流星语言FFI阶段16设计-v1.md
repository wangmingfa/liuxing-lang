# 流星语言 FFI 阶段 16 设计 v1：`async fn` 作 C 回调与保活回调

> 本文件是**设计稿**，承接阶段 3/6/12 的 C 回调与保活回调白名单，把 `async fn` 从
> `LX0323` 中放开。基线：阶段 0–15 已落地，FFI 集成测试 62 例全绿。

## 0. 结论摘要

此前 `check_ffi_callback_arg` 与 `ffi_cb_keep` 拒绝 `async fn`（`LX0323`，理由“C 无法驱动
Future”）。本阶段让适配器**在 C 调用期间同步驱动 async Future 至完成**：

- **非挂起 `async fn`**：编译出的同步体就是普通 C 函数 `lx_{name}`（与普通同步 fn 相同），
  C 回调适配器/保活 thunk 直接调用它并返回结果。
- **真挂起 `async fn`**：回调适配器构造 `gen_async_poll` 预生成的 `lx_fe_{name}` env
  （参数 `f0..`、`_state=0`、`_pK` 清空、初始化标志清 0），用 **NULL waker** 循环调用
  `lx_{name}_poll(env, &res, NULL)` 直到 Ready 返回 0；`sleep` 在 NULL waker 下走阻塞等待
  （`lx_sleep_blocking`），`yield_now`/嵌套 Future 返回 Pending 时由循环重 poll。
- C 调用方本来就是同步阻塞上下文；回调期间线程已由 `lx_ffi_thread_enter` 注册，GC/阻塞
  状态与普通同步回调一致。耗时/挂起会阻塞 C 调用线程直到 Future 完成（文档明确）。
- 泛型顶层函数仍按既有规则拒绝（`ffi_cb_keep` 报 `LX0323`；泛型 `async fn` 语言层 LX0301
  暂不支持）；闭包回调仍走 `ffi_cb_keep` / 调用点静态槽。

## 1. 实现

- `crates/lx/src/sema.rs`：
  - `check_ffi_callback_arg` 删除 `info.is_async` 的 `LX0323` 拒绝。
  - `ffi_cb_keep` 顶层函数检查删除 `info.is_async` 拒绝，保留泛型拒绝。
- `crates/lx/src/codegen.rs`：
  - `is_top_level_fn_cb` 与 `ffi_callback_expr` 顶层函数分支取消 `!async_fns` 限制，async fn
    直接走 `ensure_ffi_callback_wrapper`。
  - 新增 `ensure_ffi_async_sync(name)`（按函数名缓存，输出到 lambdas 段）：非挂起调
    `lx_{name}`；真挂起构造 `lx_fe_{name}` env 并 NULL waker poll 循环取结果。
  - `ensure_ffi_callback_wrapper` 与 `fn_closure_thunk` 对 async fn 改为调该同步 helper
    （后者覆盖 `ffi_cb_keep(async_fn)` 经闭包 thunk 保活的路径）。
- 运行时/类型布局无需改动：poll env typedef、poll 函数与 sleep/yield future 复用 M7 既有实现。

## 2. 边界与后续

- 泛型顶层函数仍不能直接作回调/保活（无期望签名推断，`LX0323`）。
- 挂起型 async 回调会在 C 调用线程内同步等待；C 侧在调用期间不能依赖 lx 执行器并发推进
  其他任务（若 async 体等待某个 lx spawn 任务完成需自行保证该任务可在别处推进）。
- 其余既有边界不变：回调/C 函数指针返回 `str`/容器/普通引用仍 `LX0321`；`Map`/`Set`/
  嵌套容器（阶段 17 已放开 `Vec<str>` 与 `Vec<Vec<T>>`）/非 `Ptr` struct 字段、切片返回、
  `Ptr` 解引用/算术/下标、`extern fn` 泛型声明、保活池固定 64 槽。

## 3. 测试与文档

- `crates/lx/tests/ffi.rs` 新增 `stage16_async_fn_as_c_callback_and_kept`（FFI 共 63 例）：
  非挂起 async fn 直接回调、`sleep(5).await` 真挂起 async fn 直接回调与 `ffi_cb_keep`
  保活后经 C 全局跨调用、`yield_now().await` 两次循环 poll 后返回；删除阶段 3/6/12 的
  async 负向用例（改为正向覆盖）。
- 教程 23.6/23.7；`DESIGN.md`、FFI 总稿进展；阶段 12/15 设计稿边界备注；示例
  `examples/ffi/ffi_async_callback.lx`、夹具 `tests/core/ffi_async_callback.lx`。
