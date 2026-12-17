# 流星语言 FFI 阶段 12 设计 v1：`blocking fn` 作 C 回调

> 本文件是**设计稿**，承接阶段 3/5/6 的 C 回调与保活回调边界，把 `blocking fn` 从
> `LX0323` 中拆出。基线：阶段 0–11 已落地，FFI 集成测试 54 例全绿。

## 0. 结论摘要

此前 `check_ffi_callback_arg` 与 `ffi_cb_keep` 把 `async fn` 和 `blocking fn` 一并报
`LX0323`。本阶段区分两者：

- **`blocking fn` 允许作 C 回调**（直接传给 `extern fn` 回调形参，或传给 `ffi_cb_keep`
  长期保活）。`blocking fn` 只是 API 侧的“可能阻塞”标记；C 调用方本来就是同步阻塞上下文，
  直接同步执行函数体与普通同步函数一致，不需要 lx 阻塞池/状态机驱动，也不会在 async 上下文内
  直接调用（E0520 只约束 async 源码里的直接调用点，生成的回调适配器本身是同步 C ABI 函数）。
- **`async fn` 仍拒绝**（`LX0323`）：async 函数调用返回匿名 Future，需要 lx 执行器 poll，
  C 函数指针调用无法驱动状态机；错误提示引导包一层同步 `fn` 或 `blocking fn`。

## 1. 语义与 ABI

- 直接回调：`#[ffi(symbol="apply")] extern fn apply(cb: fn(i32): i32, x: i32): i32;` 可传
  `blocking fn add_five(x: i32): i32 { x + 5 }`；生成的 C ABI 适配器与普通顶层函数相同
  （线程注册、panic 屏障、GC 阻塞状态恢复、`str` 参数拷贝都由既有适配器负责）。
- 保活回调：`ffi_cb_keep(add_five)` 返回 `FfiCallback<fn(i32): i32>`，登记进 64 槽保活池，
  可被 C 跨调用/跨线程/GC 压力后再次调用，释放规则不变。
- 函数签名比对、泛型推断、`borrow`/`owned` 禁止等其它回调规则不变。

## 2. 实现

- `crates/lx/src/sema.rs`：
  - `check_ffi_callback_arg` 的顶层函数拒绝条件从 `info.is_async || info.is_blocking`
    改为 `info.is_async`；诊断文案改为只提 async 与包装建议。
  - `ffi_cb_keep` 顶层路径检查同样只拒绝 `info.is_async`。
- codegen 无需改动：`blocking fn` 在 `self.fns` 中、`self.async_fns` 不含它，
  `ffi_callback_expr` 的顶层函数分支与 `ensure_ffi_callback_wrapper` 已按普通函数生成适配器；
  `ffi_cb_keep` 复用现有保活池签名族。

## 3. 边界与后续

- `async fn` 仍不能直接作 C 回调/保活（`LX0323`）；回调形参/返回仍不接受嵌套函数与容器；
  保活池仍固定 64 槽；回调返回 `Ptr<T>` 已由阶段 13 放开。
- 切片返回、`Map`/`Set` 映射、非纯标量 struct 元素、`Ptr` 解引用/算术/下标、`extern fn`
  泛型声明、变参额外实参非标量等既有边界不变。

## 4. 测试与文档

- `crates/lx/tests/ffi.rs` 新增阶段 12 测试（FFI 套件共 56 例）：
  - `stage12_blocking_fn_as_c_callback_and_kept`：`blocking fn` 直接作 `apply` 回调、
    `ffi_cb_keep` 保活后存入 C 全局、GC 压力（阈值 4096）后跨调用、清理并释放。
  - `stage12_async_still_rejected_as_callback`：`async fn` 直接回调与 `ffi_cb_keep` 均报 `LX0323`。
- 示例 `examples/ffi/ffi_blocking_callback.lx`、回归夹具 `tests/core/ffi_blocking_callback.lx`；
  教程 23.6/23.7；`DESIGN.md`、FFI 总稿进展；阶段 10/11 设计稿边界更新。
