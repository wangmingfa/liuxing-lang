# 流星语言 FFI 阶段 19 设计 v1：C 变参额外实参支持函数指针

> 本文件是**设计稿**，承接阶段 18 的变参纯标量 struct，把回调函数指针纳入 C 变参 `...`
> 额外实参白名单。基线：阶段 0–18 已落地，FFI 集成测试 64 例全绿。

## 0. 结论摘要

- **额外实参可为函数指针**：`extern fn f(n: i32, ...)` 可传入顶层 lx `fn` 裸名、`extern fn`
  裸名或闭包表达式；签名白名单与阶段 3/13 回调形参一致（参数限标量、`str`/`&str`、`Ptr<T>`、
  纯标量 struct；返回限标量、`()`、`Ptr<T>`、纯标量 struct）。
- **ABI**：codegen 把额外实参类型化为 C 函数指针变量后传入 `...`。顶层 lx fn 走
  `ffi_callback_expr` 生成/复用 C ABI 适配器；`extern fn` 直接取 `&symbol`；闭包与普通 extern
  回调实参一样存入调用点静态槽，仅同步调用有效（跨调用保存须改用 `ffi_cb_keep` 句柄并在 C
  侧按函数指针传递）。
- **仍拒绝**：容器、含 `str`/容器字段的 struct、`FfiCallback` 句柄作变参额外实参（`LX0331`）；
  `extern fn` 泛型声明仍不支持。

## 1. 实现

- `crates/lx/src/sema.rs`：变参额外实参白名单加入 `Ty::Fn`，按回调参数/返回白名单校验；
  `LX0331` 文案同步列出回调函数指针。
- `crates/lx/src/codegen.rs`：`emit_extern_call` 额外实参分支识别 `CTy::Closure`：顶层 fn 走
  `ffi_callback_expr`，`extern fn` 裸名单独声明为函数指针取符号地址（避免普通 expr 的
  “extern fn 不能当值”限制），闭包走调用点静态槽 + `ensure_ffi_closure_callback_wrapper`。

## 2. 边界与后续

- 闭包额外实参只在本次调用内有效（静态槽）；C 若保存函数指针跨调用调用，需自行改用
  `ffi_cb_keep` 保活方案（当前句柄尚未纳入变参白名单）。
- 变参不定参数没有声明位置，本阶段不提供 `borrow`/`owned` 语义。

## 3. 测试与文档

- `crates/lx/tests/ffi.rs` 新增 `stage19_variadic_callback_extra_args`（FFI 共 65 例）：
  C 侧 `va_arg` 取函数指针调用（顶层 fn、extern fn、闭包三种形态），以及一次变参传两个回调。
- 教程 23.1/23.7；`DESIGN.md`、FFI 总稿进展；阶段 18 边界备注；示例
  `examples/ffi/ffi_variadic_callback.lx`、夹具 `tests/core/ffi_variadic_callback.lx`。
