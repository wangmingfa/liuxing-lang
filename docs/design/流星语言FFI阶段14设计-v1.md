# 流星语言 FFI 阶段 14 设计 v1：C 变参额外实参支持 `Ptr<T>` 与 `str`/`&str`

> 本文件是**设计稿**，承接阶段 5 的 C 变参 `...`，把额外实参从纯标量放宽到
> `Ptr<T>` 与字符串。基线：阶段 0–13 已落地，FFI 集成测试 59 例全绿。

## 0. 结论摘要

此前 C 变参 `...` 的额外实参只允许整数/`bool`/`char`/`f64` 标量，传指针或字符串报
`LX0331`。本阶段补齐两类最常见的变参形态（如 `printf("%s", ...)`、带 `void *` 上下文的
C 回调/日志函数）：

- **`Ptr<T>`**：直接按 `void *` 传入（与固定形参的 Ptr 映射一致），C 侧用 `va_arg(ap, void *)` 取。
  变参没有声明位置的 `borrow`/`owned` 标注，指针生命周期/释放责任由调用方与 C 契约自负。
- **`str`/`&str`**：临时拷贝成 NUL 终止 `const char *` 传入（`malloc` + `memcpy` + 结尾 `\0`），
  调用返回后立即 `free`；只保证在 C 调用期间有效，C 侧不得保存该指针。这样 lx 字符串切片
  （底层缓冲不保证 NUL 结尾）也能安全传给 `printf("%s", ...)` 一类变参。
- **仍拒绝**：纯标量 struct、容器、函数指针等其它类型，错误码保持 `LX0331`；标量仍按
  C 默认实参提升处理。

## 1. 语义与 ABI

- `Ptr<T>` 的 C 类型是 `void *`，作为可变实参直接传入；C 侧按 `va_arg(ap, void *)` 接收。
- `str`/`&str` 在可变实参位置按单个 `const char *` 传入（不是固定形参的 `ptr + len` 两段）：
  调用点先求值字符串，再用运行时 `lx_ffi_str_cstr_dup(lx_str)` 拷贝出 NUL 终止缓冲；
  参数求值完成后才进入阻塞期调用 C，退出阻塞期后逐个 `free`。
- `malloc` 失败在拷贝处 panic abort；C 若保留该临时指针属于未定义行为（文档明确）。

## 2. 实现

- `crates/lx/src/sema.rs`：变参额外实参白名单加入 `Ty::Ptr(_)` 与 `is_str_view(&at)`
  （`Ty::Str` / `&str`），诊断文案更新为「标量、`Ptr<T>` 与 `str`/`&str`」。
- `crates/lx/src/codegen.rs`：
  - 运行时新增 `static char *lx_ffi_str_cstr_dup(lx_str s)`（`malloc(len+1)` 拷贝并补 `\0`）。
  - `emit_extern_call` 收集 `frees: Vec<String>`；额外实参按 `CTy::Str` / `CTy::Ref(Str)`
    分支生成临时 `lx_str` 与 `char *` 拷贝，并把 `free(buf);` 追加到 `lx_gc_blocking_exit();`
    之后（覆盖 unit / str / 函数指针 / Vec / 标量与 struct 所有返回分支）；`Ptr<T>` 走既有
    `cty.c()`（`void *`）直传分支。
- codegen 的固定形参、回调与返回路径均不受影响。

## 3. 边界与后续

- 变参额外实参仍不支持含 `str`/容器字段的 struct、容器与函数指针（`LX0331`；纯标量 struct 已由阶段 18 放开）；`extern fn` 泛型声明仍不支持。
- 其余既有边界不变：`async` 回调仍 `LX0323`；切片返回、`Map`/`Set` 映射、非纯标量 struct
  元素、`Ptr` 解引用/算术/下标、保活池固定 64 槽；纯标量 struct 字段包含 `Ptr<T>` 已由阶段 15
  放开。
- 临时 NUL 拷贝只在调用期间有效，C 不得把它存进全局/结构体后继续使用。

## 4. 测试与文档

- `crates/lx/tests/ffi.rs` 新增阶段 14 测试（FFI 套件共 61 例）：
  - `stage14_variadic_ptr_and_str_extra_args`：`str` 切片（`full[1..6]`，非 NUL 终止视图）、
    `&str`、`Ptr<()>` 与整数混传 C `va_arg` 格式化并核对返回字符串；空字符串；原有标量变参回归。
  - `stage14_variadic_still_rejects_containers_and_nested_callbacks`：`Vec` 与函数值仍报 `LX0331`。
- 阶段 5 负向组的 `varargs_extra_str` 改为 `varargs_extra_vec`（保留非白名单拒绝覆盖）。
- 教程 23.1/23.7；`DESIGN.md`、FFI 总稿进展；阶段 13 设计稿边界备注；示例
  `examples/ffi/ffi_variadic_ptr_str.lx`、夹具 `tests/core/ffi_variadic_ptr_str.lx`。
