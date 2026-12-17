# 流星语言 FFI 阶段 20 设计 v1：回调形参支持嵌套回调

> 本文件是**设计稿**，承接阶段 3/13 的回调与函数指针边界，把嵌套回调函数指针
> （`fn(...): ...` 作为回调形参）纳入白名单。基线：阶段 0–19 已落地，FFI 集成测试 65 例全绿。

## 0. 结论摘要

- **回调形参可再含一层回调**：`extern fn f(cb: fn(fn(i32): i32, i32): i32): i32` 合法。
  外层回调的形参中允许出现 `fn(...)`，其自身参数/返回仍按基础白名单（标量、`str`/`&str`、
  `Ptr<T>`、纯标量 struct），**嵌套只限一层**，更深嵌套报 `LX0321`。
- **ABI**：外层回调的 C 签名把嵌套回调形参渲染为 C 函数指针抽象声明符
  （`int32_t (*)(int32_t)`）。适配器收到裸函数指针后，用 `ensure_cfn_trampoline` 生成/复用
  的 lx 闭包 trampoline 包成 `lx_closure`（`.fn = trampoline, .env = 裸 C 函数指针`），
  传给 lx 回调调用；lx 回调内部调用该形参时走常规闭包调用约定，trampoline 再按 C ABI
  调回原函数指针（`str` 展开为 `const char* + int64_t`）。
- **适用范围**：直接传给 extern 的顶层 fn/闭包、`ffi_cb_keep` 保活回调均支持；C 返回函数
  指针的形参不收嵌套回调（`LX0321`），回调返回位置也不收嵌套函数指针。

## 1. 实现

- `crates/lx/src/sema.rs`：新增 `ffi_cb_param_ok` / `ffi_cb_ret_ok` 递归校验（`depth=1` 允许
  一层嵌套回调形参；外层回调返回与 C 返回函数指针 `depth=0`），替换两处重复白名单；
  `LX0321` 文案同步。
- `crates/lx/src/codegen.rs`：
  - `callback_sig_parts` 对 `CTy::Closure` 形参递归渲染函数指针抽象声明符；
  - 闭包适配器、顶层 fn 适配器、保活池适配器三处形参循环加入 `CTy::Closure` 分支：
    建 `lx_closure`（env 存 C 函数指针）并传 `_cb{i}`；保活池适配器在签名登记时预生成
    trampoline，并在保活段前补 trampoline 前置声明；
  - 抽出 `cfn_tramp_name_for` 供保活段共用。

## 2. 边界与后续

- 嵌套只允许一层：`fn(fn(fn(i32): i32): i32): i32` 报 `LX0321`；回调返回位置不允许返回
  函数指针；C 返回函数指针的参数不允许嵌套回调。
- 嵌套回调形参由 C 传入，回调适配器只在本次调用内包装为 lx 闭包；若 C 传入 NULL 函数
  指针，lx 调用时 trampoline 会 panic abort（null function pointer）。

## 3. 测试与文档

- `crates/lx/tests/ffi.rs` 新增 `stage20_nested_callback_param`（FFI 共 66 例）：
  C 侧传入 C 函数指针作为嵌套回调，覆盖顶层 lx fn、闭包字面量与 `ffi_cb_keep` 跨调用三种
  形态。
- 教程 23.6/23.7；`DESIGN.md`、FFI 总稿进展；阶段 3/13 边界备注；示例
  `examples/ffi/ffi_nested_callback.lx`、夹具 `tests/core/ffi_nested_callback.lx`。
