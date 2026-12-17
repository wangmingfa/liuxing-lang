# 流星语言 FFI 阶段 11 设计 v1：回调函数指针边界补齐

> 本文件是**设计稿**，承接阶段 4/5 的 C 返回函数指针与阶段 6/7 的保活回调句柄，补齐两处
> 回调函数指针边界：返回位置 `fn mut(...)` 与 C 返回函数指针的长期保活。基线：阶段 0–10 已落地，
> FFI 集成测试 52 例全绿。

## 0. 结论摘要

1. **C 返回 `fn mut(...)`**：`extern fn f(): fn mut(i32): i32;` 现在合法。C ABI 与 `fn(...)`
   完全相同（仍按函数指针返回；参数/返回白名单复用回调形参规则）。lx 侧按 `fn mut` 的独占
   句柄语义使用：返回的是新值、不 Copy/Share，必须绑定到可变变量（`let mut f = ...`）才能调用；
   代码生成复用现有 trampoline，把裸 C 函数指针包成 `lx_closure`，调用约定不变。
2. **C 返回函数指针可包装成 `FfiCallback`**：阶段 4 起 C 返回函数指针在 lx 中是普通 `fn` 值，
   `ffi_cb_keep` 天然接受 `Ty::Fn`（含 `fn mut`），因此 `let h = ffi_cb_keep(get_fn())` 即把
   trampoline + 裸 C 函数指针登记进保活池，得到可用于 extern 回调形参的 `FfiCallback<...>` 句柄。
   本阶段补齐跨调用、GC 压力与释放链路的回归测试与文档口径，**不再另有「裸函数指针回包 API」缺口**。

## 1. 语义与 ABI

### 1.1 C 返回 `fn mut(...)`

- 允许位置：`extern fn` 的返回类型 `fn mut(params): ret`；参数/返回类型限制与阶段 4 的 C 返回
  `fn` 一致（标量、`str`/`&str`、`Ptr<T>`、纯标量 struct；返回值同上），不满足报 `LX0321`。
- 类型语义：`fn mut` 属于 `Unique`（不可复制/共享），调用时要求可变局部变量（`let mut op = ...`），
  没有捕获环境可修改，独占约束只是让类型系统保持统一；C 函数指针本身无状态，不引入额外运行时。
- codegen：`CTy::Closure { params, ret }` 不区分 `fn`/`fn mut`，C 声明仍按返回函数指针生成，
  调用点仍走既有 `ensure_cfn_trampoline`（`.fn = trampoline, .env = 裸指针`），无需新 ABI。

### 1.2 C 返回函数指针 + `ffi_cb_keep`

- `ffi_cb_keep` 的类型校验接受任意 `Ty::Fn`（含 `fn mut`），返回 `FfiCallback<fn(...): ...>` /
  `FfiCallback<fn mut(...): ...>`；把该句柄传给签名匹配的 extern 回调形参与普通闭包句柄一致。
- 保活池槽保存的闭包值是 C trampoline + 裸函数指针；调用时经对应签名的 C 适配器进入
  `lx_ffi_keep_cb_load`，再由 trampoline 调用原 C 函数。裸函数指针没有 GC 捕获环境，GC 根登记
  对代码指针是无效但安全的额外项，释放时一并摘除；`ffi_cb_release` 后槽复用/失效规则不变。
- 生命周期：`ffi_cb_keep` 保证的是 lx 侧适配器与句柄长期有效；裸函数指针本身指向的代码必须一直
  有效（例如动态库未卸载）。释放前仍需确保 C 侧不再保存/调用旧函数指针。

## 2. 实现

### 2.1 sema（`crates/lx/src/sema.rs`）

- 删除 `analyze_ffi` 返回 `Ty::Fn` 分支里 `if *is_mut { LX0321 }` 的拒绝；保留参数/返回白名单
  校验，错误码仍 `LX0321`。
- 阶段 3 负向测试里的 `cb_extern_ret_fn_mut` 改成 `cb_extern_ret_fn_mut_bad_param`
  （`fn mut(Vec<i32>): i32`），确认 `fn mut` 返回位置仍受参数白名单约束。

### 2.2 codegen

- 不改 ABI 生成逻辑：`extern_c_decl` 对 `CTy::Closure` 仍发返回函数指针的 C 声明；
  `emit_extern_call` 复用 trampoline；`ffi_cb_keep` 复用保活池适配器生成。

## 3. 边界与后续

- 回调形参/返回位置仍不接受嵌套函数类型与容器类型；返回 `Ptr<T>` 已由阶段 13 放开；`async fn` 作 C 回调仍 `LX0323`（`blocking fn` 已由阶段 12 放开）；保活池容量仍固定 64 槽。
- 切片返回、`Map`/`Set` 映射、非纯标量 struct 元素、`Ptr` 解引用/算术/下标、`extern fn`
  泛型声明、变参额外实参非标量等既有边界不变。

## 4. 测试与文档

- `crates/lx/tests/ffi.rs` 新增阶段 11 测试（FFI 套件共 54 例）：
  - `stage11_c_return_fn_mut_calls_as_unique_handle`：C 返回 `fn mut(i32): i32`、
    `fn mut(str): i64`、`fn mut(i64): ()`，绑定 `let mut` 后调用；覆盖 `str` 参数 trampoline 转换。
  - `stage11_c_returned_fn_pointer_wrapped_by_ffi_cb_keep`：`ffi_cb_keep(get_fn())` 句柄存进 C
    全局回调、制造 GC 压力（阈值 4096）后跨调用再次调用、清理并释放；同时覆盖
    `ffi_cb_keep(get_mut_op())` 作为 `fn mut` 回调句柄传给 extern。
- 示例 `examples/ffi/ffi_fn_pointer_boundaries.lx`、回归夹具
  `tests/core/ffi_fn_pointer_boundaries.lx`；教程 23.1/23.6/23.7；`DESIGN.md`、FFI 总稿进展；
  阶段 10 设计稿边界更新（阶段 5 历史设计稿保留当时口径）。
