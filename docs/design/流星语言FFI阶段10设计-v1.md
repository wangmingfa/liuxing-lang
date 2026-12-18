# 流星语言 FFI 阶段 10 设计 v1：C 返回 `Vec<T>`

> 本文件是**设计稿**，承接阶段 8/9 的容器借用映射，补齐 `extern fn` 返回位置上的 `Vec<T>`。
> Liuxing/C 片段用 `lx no-run` / `text` 围栏，不参与 `lx check` 编译校验（真实 C 适配层验证在
> `crates/lx/tests/ffi.rs`）。基线：阶段 0–9 已落地，FFI 集成测试 48 例全绿。

## 0. 结论摘要

阶段 8/9 已让 lx 能把 `Vec<T>` / `&[T]` / `&mut [T]` 借给 C，但 C 还不能把一段新建的数组交回 lx。
本阶段采用**按值视图结构体 + 立即深拷贝**方案：

- lx 声明：`extern fn make_ints(): Vec<i32>;`
- 生成 C 原型：`extern lx_ffi_vec_view make_ints(void);`，其中
  `typedef struct { const void *data; int64_t len; } lx_ffi_vec_view;`
- C 适配层按相同布局返回 `{data, len}` 视图（字段类型可为 `const int32_t *` 等具体元素指针，
  布局一致即可）；生成代码在 `lx_gc_blocking_exit()` 之后立即把 `[data, data+len)` 拷贝进新的
  托管 `Vec<T>`，调用返回后 C 侧可释放/修改原缓冲，lx 侧 Vec 独立拥有元素内存。

## 1. 声明与语义

### 1.1 类型限制

- 返回元素白名单复用阶段 8 的 `ffi_vec_elem_ok`：标量（`i8/i16/i32/i64/u8/u16/u32/u64/usize/
  isize/bool/char/f64`）、`Ptr<U>`、纯标量 struct；`Vec<str>`、`Vec<Vec<T>>`、含非标量字段的
  struct 元素报 `LX0321`。
- 回调签名返回位置仍不接受 `Vec<T>`（`LX0321`）。
- 切片返回值（`&[T]` / `&mut [T]`）仍拒绝（`LX0321`）：切片是无法管理生命周期的借用视图，
  不应把 C 缓冲直接伪装成 lx 切片。C 需要返回数组时统一返回 `Vec<T>` 深拷贝。

### 1.2 ABI 与内存契约

- 视图结构体固定为两个 8 字节字段：`data` 指针在前、`len`（`int64_t`）在后；生成代码只依赖
  字段布局，不要求 C 定义同名 typedef。
- 空视图：`len == 0`（`data` 可为 `NULL`）得到空 `Vec`。
- 非法视图：`len < 0`，或 `len > 0 && data == NULL`，或 `len * sizeof(T)` 溢出 `size_t`，在
  拷贝前打印 `panic: invalid C vec return (data/len)` / `panic: C vec return too large` 并终止
  进程（与运行时其它 panic 口径一致，不把越界/空指针传给 `memcpy`）。
- 拷贝后的缓冲在 GC 开启时走 `lx_gc_alloc` + `lx_gc_keep`，与 `Vec::push` 扩容一致；GC 关闭时
  走 `malloc`，后续 `Vec::push` 继续按原有容量策略扩容。
- 调用沿用 P15 阻塞期 `lx_gc_blocking_enter/exit`：先阻塞调用 C，返回后再退出阻塞并分配/拷贝，
  避免阻塞期触发 GC；新缓冲在分配后立即 keep，GC 压力下仍存活。

## 2. 实现

### 2.1 sema（`crates/lx/src/sema.rs`）

- `analyze_ffi` 的返回类型匹配新增 `Ty::Named { name: "Vec", args }` 分支：元素不满足
  `ffi_vec_elem_ok` 报 `LX0321`。
- 返回类型兜底报错文案补充 `str`、`Vec<T>` 已在白名单内；切片/引用分支保持原拒绝口径。

### 2.2 codegen（`crates/lx/src/codegen.rs`）

- `Codegen` 新增 `ffi_vec_returns: Vec<CTy>`；`collect_extern` 遇到 `CTy::Vec(_)` 返回时登记
  元素类型并确保 `lx_vec_T` 结构体/辅助函数已实例化。
- 输出区在 extern 声明之前按需发 `lx_ffi_vec_view` typedef 与每个元素类型的
  `lx_ffi_vec_copy_<T>(const void *src, int64_t len)` 拷贝助手（校验视图、分配、`memcpy`、
  填 `data/len/cap`）。
- `extern_c_decl` 对 `CTy::Vec(_)` 返回发 `lx_ffi_vec_view` 返回类型；`emit_extern_call`
  新增 Vec 分支：阻塞调用 → `lx_gc_blocking_exit()` → 调拷贝助手得到 `lx_vec_T` 并作为表达式值。

## 3. 边界与后续

- 嵌套容器、非纯标量 struct 元素仍不支持（`LX0321`）。`Map`/`Set` 直接映射与切片返回已于 12-18 拍板归入
  《FFI 剩余边界-v1》§3「已拍板不放开」（C 无标准布局 / 借用视图生命周期无法表达），不再是待补缺口；
  这正是「C 返回数组统一走 `Vec<T>`」这条决策的依据。
- 视图结构体不携带容量/所有权：C 返回的 `data` 必须在调用返回前有效，且长度以 `len` 为准；
  生成代码不调用 C 的 free，拷贝完成后生命周期仍由 C 侧自行管理。
- 既有边界不变：`async` 回调与保活池 64 槽（`blocking fn` 回调由阶段 12 放开）（C 返回函数指针的返回位置 `fn mut` 与 C 函数指针经 `ffi_cb_keep` 保活已由阶段 11 补齐）、
  `extern fn` 泛型声明、变参额外实参仅标量、`Ptr` 不透明句柄路线。

## 4. 测试与文档

- `crates/lx/tests/ffi.rs` 新增阶段 10 测试（FFI 套件共 52 例）：
  - 正向 `stage10_vec_return_copies_into_owned_vec`：`Vec<i32>`/`Vec<f64>`/`Vec<Ptr<()>>`/
    `Vec<Point>` 返回值、空视图得空 Vec、返回后 `push`、C 修改源数组不影响已拷回的 Vec。
  - 正向 `stage10_vec_return_survives_gc_pressure`：持有返回 Vec 期间制造 GC 压力（阈值 4096），
    内容与长度保持正确。
  - 失败 `stage10_vec_return_invalid_view_aborts`：`data = NULL, len = 2` 触发 panic 终止。
  - 负向 `stage10_negative_diagnostics`：`Vec<str>`、`Vec<Vec<i32>>`、非纯标量 struct 元素、
    回调返回 `Vec<i32>` 均报 `LX0321`。
- 示例 `examples/ffi/ffi_vec_return.lx`、回归夹具 `tests/core/ffi_vec_return.lx`；教程 23.1/23.2/23.7；
  `docs/design/DESIGN.md`、`流星语言FFI设计-v1.md` 追加阶段 10 进展，阶段 8/9 设计稿边界更新。
