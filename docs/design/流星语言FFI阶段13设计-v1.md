# 流星语言 FFI 阶段 13 设计 v1：回调与 C 函数指针的返回位置支持 `Ptr<T>`

> 本文件是**设计稿**，承接阶段 3/4/5/11/12 的 C 回调和 C 返回函数指针白名单，把返回位置的
> `Ptr<T>` 从 `LX0321` 中放开。基线：阶段 0–12 已落地，FFI 集成测试 56 例全绿。

## 0. 结论摘要

此前回调形参和 C 返回函数指针的**参数**都支持 `Ptr<T>`，但**返回位置**只允许标量、`()` 与
纯标量 struct，`fn(i32): Ptr<()>` 一律报 `LX0321`。本阶段把两处返回位置对齐：

- **回调返回 `Ptr<T>`**：`extern fn f(cb: fn(i32): Ptr<()>): ...` 合法；顶层 lx fn、闭包、
  `ffi_cb_keep` 保活回调与 C 返回函数指针均可返回 `Ptr<T>`。C ABI 为 `void *`，lx 侧按
  `Ptr<T>` 不可复制、不透明句柄语义返回（可返回 `null` 判空，不解引用/算术/下标不变）。
- **C 返回函数指针的返回 `Ptr<T>`**：`extern fn get(): fn(i32): Ptr<()>` 与
  `fn mut(i32): Ptr<()>` 合法；trampoline 直接返回 C 函数给出的 `void *`，并按阶段 11 的
  独占句柄语义（`fn mut` 需 `let mut` 绑定）使用，也可经 `ffi_cb_keep` 长期保活。
- **仍拒绝**：返回 `str`（C 侧生命周期无法保证）、`Vec<T>`/切片等容器、嵌套函数类型，
  以及 `&T`/`&mut T` 普通引用；错误码保持 `LX0321`，诊断文案同步列出 `Ptr<T>`。

## 1. 语义与 ABI

- lx `Ptr<T>` 在 C 侧统一映射为 `void *`（`CTy::Ptr` 的 C 类型），因此回调适配器、闭包
  C ABI 适配器、C 函数指针 trampoline 与 `ffi_cb_keep` 适配器都无需新增代码路径：返回类型
  直接取 `CTy::Ptr` 的 `void *`，调用结果按 `_r` 原样返回。
- 所有权：回调从 C 收到 `Ptr` 参数后可原样返回或返回 `null`；`Ptr` 仍不可 Copy，返回它是
  移动语义。C 侧只拿到不透明地址，解引用/释放责任由 C 与 lx 的 `borrow`/`owned` 契约承担。
- `ffi_cb_keep` 的签名比对、保活池槽位与 `ffi_cb_userdata` 机制不变。

## 2. 实现

- `crates/lx/src/sema.rs`：
  - `analyze_ffi` 回调形参分支的返回白名单加入 `Ty::Ptr(_)`，诊断文案改为
    「回调返回只支持标量、`()`、`Ptr<T>` 与纯标量 struct」。
  - `analyze_ffi` 的 C 返回函数指针分支返回白名单加入 `Ty::Ptr(_)`，诊断文案改为
    「只支持标量、`()`、`Ptr<T>` 与纯标量 struct」。
- codegen 无需改动：`callback_sig_parts`/`callback_sig_parts` 已用 `ret.c()` 渲染
  `void *`，`ensure_ffi_callback_wrapper`、`ensure_ffi_closure_callback_wrapper`、
  `ensure_cfn_trampoline` 与 `emit_ffi_keep_cb_sig` 对非 unit 返回统一走 `_r` 返回路径。

## 3. 边界与后续

- `str`/`Vec<T>`/切片/嵌套函数/普通引用返回仍 `LX0321`。
- 其余既有边界不变：`async` 回调仍 `LX0323`；切片返回、`Map`/`Set` 映射、非纯标量 struct
  元素、`Ptr` 解引用/算术/下标、`extern fn` 泛型声明、变参额外实参的 `str`/`Ptr` 已由阶段 14
  放开（结构体/容器/函数指针仍 `LX0331`）、保活池固定 64 槽。

## 4. 测试与文档

- `crates/lx/tests/ffi.rs` 新增阶段 13 测试（FFI 套件共 59 例）：
  - `stage13_callback_returning_ptr_direct_and_kept`：顶层 fn 直接回调返回原指针/`null`，
    闭包经 `ffi_cb_keep` 保活后作为回调返回指针与 `null`，C 侧地址比对与判空。
  - `stage13_c_returned_fn_pointer_returning_ptr_and_kept`：C 返回 `fn(i32): Ptr<()>` 与
    `fn mut(i32): Ptr<()>` 调用后返回指针，再经 `ffi_cb_keep` 保活传入 extern 回调并返回指针。
  - `stage13_non_ptr_returns_still_rejected`：回调与 C 返回函数指针返回 `str`/`Vec<i32>`
    仍报 `LX0321`。
- 阶段 3 负向组的 `cb_ret_ptr` 改为 `cb_ret_vec`（保留非 `Ptr` 返回拒绝覆盖）。
- 教程 23.6/23.7；`DESIGN.md`、FFI 总稿进展；阶段 11/12 设计稿边界备注；示例
  `examples/ffi/ffi_ptr_callback_return.lx`、夹具 `tests/core/ffi_ptr_callback_return.lx`。
