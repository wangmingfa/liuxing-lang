# 流星语言 FFI 阶段 9 设计 v1：切片借用映射

> 本文件是**设计稿**，承接阶段 8 后剩余的「切片 `&[T]`」容器映射边界，与 `Vec<T>` 借用映射
> 共用元素白名单与「指针 + 长度」ABI。Liuxing/C 片段用 `text` / `lx no-run` 围栏，不参与
> `lx check` 编译校验（真实 C 适配层验证在 `crates/lx/tests/ffi.rs`）。基线：阶段 0–8 已落地，
> FFI 集成测试 45 例全绿。

## 0. 结论摘要

lx 函数习惯用 `&[T]` / `&mut [T]` 表示借用一段连续元素，阶段 8 已让 `Vec<T>` 形参在 `borrow`
下展开为 C 的 `(T *data, int64_t len)`。本阶段把切片形参接到同一约定：

- 只读切片：`#[ffi(symbol = "sum", borrow = ["s"])] extern fn sum(s: &[i32]): i64;`
  → C 原型 `extern int64_t sum(int32_t const *a0, int64_t a0_len);`
- 可写切片：`#[ffi(symbol = "fill", borrow = ["s"])] extern fn fill(s: &mut [i32], v: i32): ();`
  → C 原型 `extern void fill(int32_t *a0, int64_t a0_len, int32_t a1);`

调用时把 `lx_slice_T {void *data; int64_t len;}` 视图拷入临时量，对 `data` 做 `lx_gc_keep`
（`NULL` 跳过），向 C 传 `(T *)data` 与 `len`；沿用 P15 的阻塞期 `lx_gc_blocking_enter/exit`。
切片可以来自定长数组或 `Vec` 的区间视图（`&a[..]`、`&v[1..]`、`&mut v[..]`），底层缓冲在
调用期间保持存活且不被移动。

## 1. 声明与语义

### 1.1 所有权契约与类型限制

- 形参类型为 `&[T]` / `&mut [T]`（语义类型 `Ty::Ref { inner: Ty::Slice(T) }`）时必须用
  `#[ffi(borrow = ["参数名"])]` 标注；缺标注 `LX0322`，写 `owned` 报 `LX0319`（切片是借用视图，
  没有所有权可移交）。
- 元素类型白名单与阶段 8 的 `Vec<T>` 相同：标量（`i8/i16/i32/i64/u8/u16/u32/u64/usize/isize/
  bool/char/f64`）、`Ptr<U>`、纯标量 struct；`&[str]`、`&[Vec<T>]`、含非标量字段 struct 等报
  `LX0321`。
- 返回位置仍不接受切片（`LX0321`）；回调签名 `fn(...)` 的参数/返回位置也不接受切片（回调
  没有逐形参 `borrow` 标注位置，保持 `LX0321`）。
- 切片实参按只读表达求值（`read_arg_expect`），不移动/不改变切片本身及其底层容器。

### 1.2 C ABI 与内存契约

- `&[T]` 生成的 C 参数是 `{T} const *aN`（元素类型为指针时为 `void * const *`，即指向 const
  元素值的指针），`&mut [T]` 是 `{T} *aN`；紧随其后是 `int64_t aN_len`。C 定义按生成原型写
  即可，`const` 只读函数与定义一致。
- C 只能读写 `[0, len)` 内已有元素：不能改变切片长度/容量、`realloc` 或保留 `data` 到调用
  返回之后。空切片的 `data` 可能是 `NULL`、`len` 为 0，生成代码仅在 `data != NULL` 时 keep，
  C 侧应先判 `len`。
- 调用期间若 C 回调再次进入 lx 并触发 GC，前置 `lx_gc_keep(data)` 根保证底层数组/Vec 缓冲
  不被回收（阶段 9 测试覆盖「C 遍历切片并回调 lx、回调中制造 GC 压力」）。
- 通过 `&mut [T]` 的写入直接落在原数组/Vec 缓冲上，返回后 lx 侧可见；`&[T]` 只是 C 原型层面
  的 `const` 约束，运行时不会复制数据。

## 2. 实现

### 2.1 sema（`crates/lx/src/sema.rs`）

- `FfiKind` 新增 `BorrowSlice`。
- `analyze_ffi` 在 `Ty::Ref` 通用拒绝分支之前新增 `Ty::Ref { inner: Ty::Slice(T) }` 分支：
  `owned` → `LX0319`、缺 `borrow` → `LX0322`、元素不满足 `ffi_vec_elem_ok` → `LX0321`，否则
  `FfiKind::BorrowSlice`。`ffi_vec_elem_ok` 的行元素白名单在 Vec 与切片间复用。
- extern 调用实参处理把 `FfiKind::BorrowSlice` 加入 `borrowed` 集合，走 `read_arg_expect`。
- 其它引用（`&T`）的 `LX0321` 提示与返回引用/切片的报错文案同步提及 `&[T]`/切片。

### 2.2 codegen（`crates/lx/src/codegen.rs`）

- `ExternKind` 新增 `BorrowSlice(bool)`：`true` 表示 `&mut [T]`（C 原型 `T *`），`false` 表示
  `&[T]`（C 原型 `T const *`）。`collect_extern` 对 `CTy::Slice(_)` 且 `borrow` 的参数，从 AST
  形参类型读 `Type::Ref { mutable, inner: Type::Slice(_) }` 的 `mutable` 重建该标志。
- `extern_c_decl`：`BorrowSlice(false)` 发 `{elem} const *aN`，`BorrowSlice(true)` 发 `{elem} *aN`，
  再补 `int64_t aN_len`。
- `emit_extern_call`：`BorrowSlice(_)` 参数生成临时 `lx_slice_T _ffi_slN = x;`，`keeps` 追加
  `if (_ffi_slN.data) lx_gc_keep(_ffi_slN.data);`，实参传 `({elem} *)_ffi_slN.data` 与
  `_ffi_slN.len`；阻塞期与返回路径复用既有逻辑。

## 3. 边界与后续

- 嵌套容器、非纯标量 struct 元素仍不支持（`LX0321`）；`Vec<T>` 返回值已由阶段 10 按值视图结构体 + 深拷贝补齐；
  回调形参/返回位置也不支持切片与 `Vec`。切片返回与 `Map`/`Set` 直接映射已于 12-18 拍板归入
  《FFI 剩余边界-v1》§3「已拍板不放开」（借用视图生命周期无法表达 / C 无标准布局），不再当作待补缺口。
- 切片与 `Vec<T>` 一样不传递长度修改；C 需要返回新数组时统一返回 `Vec<T>`（阶段 10 协议）。
- `async`/`blocking` 回调、`Ptr` 解引用/算术/下标、保活池扩容等既有边界不变。

## 4. 测试与文档

- `crates/lx/tests/ffi.rs` 新增阶段 9 测试（FFI 套件共 48 例）：
  - 正向 `stage9_slice_borrow_call_and_mutate`：数组与 Vec 切片求和/区间切片/空切片、`&mut [i32]`
    原地填充、`f64`/`Ptr<()>`/纯标量 struct `Point` 元素切片。
  - 正向 `stage9_slice_borrow_keeps_buffer_alive_across_callback_gc`：C 遍历 `&[i32]` 切片并逐元素
    回调 lx 闭包，回调内制造 GC 压力，底层 Vec 缓冲保持存活且求和正确。
  - 负向 `stage9_negative_diagnostics`：缺 `borrow`（`LX0322`）、`owned`（`LX0319`）、
    `&[str]`/`&[Vec<i32>]` 元素、返回 `&[i32]`、回调形参 `&[i32]`（`LX0321`）。
- 示例 `examples/ffi/ffi_slice_borrow.lx`、回归夹具 `tests/core/ffi_slice_borrow.lx`；教程
  23.1/23.2/23.7；`docs/design/DESIGN.md`、`流星语言FFI设计-v1.md` 追加阶段 9 进展，阶段 8
  设计稿边界更新。
