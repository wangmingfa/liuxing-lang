# 流星语言 FFI 阶段 15 设计 v1：纯标量 struct 字段放宽包含 `Ptr<T>`

> 本文件是**设计稿**，承接阶段 2/8/9 的 struct 白名单，把 `Ptr<T>` 字段从白名单外
> 放开。基线：阶段 0–14 已落地，FFI 集成测试 61 例全绿。

## 0. 结论摘要

此前“纯标量 struct”字段只允许整数/`bool`/`char`/`f64` 及其定长数组，C 侧常见带指针字段
的 struct（如 `{ int64_t tag; void *ptr; }`）无法按值跨 FFI。本阶段把 `Ptr<T>` 字段
（及其定长数组）纳入白名单：

- 带 `Ptr<T>` 字段的 struct 可作为 extern fn 的按值形参/返回值、`Vec<T>`/切片借用元素、
  M 回调参数/返回值与 `ffi_cb_keep` 签名；C 侧字段仍映射为 `void *`，布局与同序 C struct 一致。
- lx 侧 `Ptr<T>` 字段保持不可复制、不可解引用/算术/下标；回调/返回按既有结构体值传递路径。
- 字段仍不含 `str`、`Vec`、嵌套 struct/容器、普通引用等非标量字段（`LX0321`）。
- 阶段 16 已放开 `async fn` 作 C 回调/保活（适配器同步驱动 Future）。

## 1. 实现

- `crates/lx/src/sema.rs`：`ffi_scalar_field_ok` 增加 `Ty::Ptr(_) => true`（`Ty::Array`
  递归已经覆盖 `Ptr<T>` 定长数组）；其余校验/codegen 复用既有 struct ABI 路径，无需改动。

## 2. 测试与文档

- `crates/lx/tests/ffi.rs` 新增 `stage15_struct_with_ptr_fields_value_vec_and_callback`
  （FFI 套件共 62 例）：extern 返回/按值接收 `Holder { tag, ptr }`、lx 侧构造并返回、
  `Vec<Holder>` borrow 元素数组、回调参数/返回、`null` 指针字段。
- 教程 23.1 结构体白名单；`DESIGN.md`、FFI 总稿进展；阶段 14 设计稿边界备注；示例
  `examples/ffi/ffi_struct_ptr_fields.lx`、夹具 `tests/core/ffi_struct_ptr_fields.lx`。
