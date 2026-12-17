# 流星语言 FFI 阶段 22 设计 v1：回调与 C 函数指针返回 `str`

> 本文件是**设计稿**，承接阶段 3/4/13/21 的回调与函数指针边界，把返回位置从
> `Ptr<T>`/标量/纯标量 struct 扩展到 `str`。基线：阶段 0–21 已落地，FFI 集成测试 67 例全绿。

## 0. 结论摘要

- **C ABI 统一为 NUL 终止 `const char*`**（与 `extern fn` 返回 `str` 的既有约定一致）：
  - lx → C 回调返回 `str`：适配器调 `lx_ffi_str_cstr_dup` 把 lx 字符串 malloc 拷贝为 NUL
    终止串返回，**所有权交给 C 调用方**（C 用完后 `free`）；空串返回 `""`，字符串内嵌 NUL
    截断为到首个 NUL 为止（C 字符串本身限制）。
  - C 函数指针返回 `str`（`extern fn` 返回 `fn(...): str`，或嵌套回调返回 `str`）：trampoline
    调 C 函数拿到 `const char*` 后用 `lx_ffi_str_cstr` 拷贝进托管 `lx_str`（NULL 视为空串）。
- **适用范围**：顶层 fn/闭包/`ffi_cb_keep` 保活回调、C 返回函数指针、嵌套回调的返回位置均支持
  `str`；`&str` 返回、容器/切片返回仍报 `LX0321`。

## 1. 实现

- `crates/lx/src/sema.rs`：`ffi_cb_ret_ok` 放行 `Ty::Str`。
- `crates/lx/src/codegen.rs`：
  - `callback_sig_parts` 返回类型对 `str` 发 `const char *`；
  - 闭包适配器、保活池适配器、顶层 fn 适配器把 C 函数签名返回类型改为 `const char *`，
    调用 lx 回调拿到 `lx_str _r` 后转 `lx_ffi_str_cstr_dup(_r)` 再返回；
  - `ensure_cfn_trampoline` 的 lx 闭包签名返回 `lx_str`，调用 C 函数指针拿到 `const char*`
    后经 `lx_ffi_str_cstr` 拷贝返回。

## 2. 边界与后续

- C 回调返回的 `const char*` 是 malloc 所有权转移，C 必须 `free`，否则泄漏；C 不得长期保留
  lx 侧原字符串指针（已复制，安全）。
- C 返回 `const char*` 为 NULL 时视作空串；字符串仍按 NUL 终止截断，不保留内嵌 NUL。
- `&str` 返回、`Vec<T>`/切片返回、Map/Set、含 str/容器字段的 struct 仍未支持。

## 3. 测试与文档

- `crates/lx/tests/ffi.rs` 新增 `stage22_callback_and_fn_pointer_return_str`（FFI 共 68 例）：
  覆盖顶层 fn、捕获闭包、`ffi_cb_keep` 跨调用保活回调返回 `str`，以及 C 返回函数指针
  返回 `const char*` 经 trampoline 转成 lx `str`；阶段 3/13 负向 `cb_ret_str`/`cfn_ret_str`
  改为 `&str` 返回仍报 `LX0321`。
- 教程 23.6/23.7；`DESIGN.md`、FFI 总稿进展；示例 `examples/ffi/ffi_callback_str_return.lx`、
  夹具 `tests/core/ffi_callback_str_return.lx`。
