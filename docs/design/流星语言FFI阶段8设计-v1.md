# 流星语言 FFI 阶段 8 设计 v1：`Vec<T>` 借用映射

> 本文件是**设计稿**，承接阶段 6/7 遗留的「字符串/容器自动类型映射」边界，先落最小可用子集。
> Liuxing/C 片段用 `text` / `lx no-run` 围栏，不参与 `lx check` 编译校验（真实 C 适配层验证在
> `crates/lx/tests/ffi.rs`）。基线：阶段 0–7 已落地，FFI 集成测试 42 例全绿。

## 0. 结论摘要

C 库处理连续数组通常接收 `(T *data, int64_t len)`，而 lx 侧自然值是 `Vec<T>`。阶段 8 让
`extern fn` 形参位置的 `Vec<T>` 在显式 `borrow` 契约下展开成与 `str` 对称的「指针 + 长度」ABI：

- 声明：`#[ffi(symbol = "sum", borrow = ["a"])] extern fn sum(a: Vec<i32>): i64;`
- C 原型：`extern int64_t sum(int32_t *a0, int64_t a0_len);`
- 调用：把 `Vec` 句柄（`{void *data, int64_t len, int64_t cap}`）拷进临时量，传
  `(elem*)data` 与 `len`；调用前 `lx_gc_keep(data)` 保住元素缓冲（空 Vec 的 `NULL` 跳过），
  沿用 P15 的 `lx_gc_blocking_enter/exit` 包裹。实参只读不移动容器，调用后 `Vec` 仍可继续使用。

不做通用容器协议/自动推断：`Map`/`Set`、切片 `&[T]`、`Vec` 返回值、元素为 `str`/嵌套容器/
非纯标量 struct 的情况仍报 `LX0321`，留待后续阶段。

## 1. API 与语义

### 1.1 声明与所有权契约

- `extern fn` 形参类型为 `Vec<T>`（语义类型 `Ty::Named { name: "Vec", args: [T] }`）时必须用
  `#[ffi(borrow = ["参数名"])]` 标注；缺少报 `LX0322`，写 `owned` 报 `LX0319`（元素缓冲区归 lx
  GC 托管，C 不负责释放）。
- 元素类型白名单：标量 `i8/i16/i32/i64/u8/u16/u32/u64/usize/isize/bool/char/f32/f64`、`Ptr<U>`、
  纯标量 struct（复用 `ffi_scalar_struct_ok`，其字段与定长数组均已是 FFI 标量）。其余元素类型
  报 `LX0321`。（阶段 A 起 `f32` 已作为真单精度落地，见《流星语言 f32 与无托管数据块设计 v1》。）
- 返回位置在阶段 8 时仍不接受 `Vec<T>`（`LX0321`；阶段 10 已按值视图结构体 + 深拷贝补齐）；回调形参的 `fn(...)` 也不接受
  `Vec<T>`（回调签名没有 `borrow` 标注位置，报 `LX0321`）。
- `borrow` 形参只读实参：`read_arg_expect` 不把 `Vec` 标成已移动；同一 `Vec` 可在多次 extern
  调用间继续使用。

### 1.2 C ABI 与内存契约

- C 原型展开为相邻两参 `T *aN, int64_t aN_len`（`T` 用与 lx 元素一致的 C 类型：标量同名类型、
  `Ptr<U>` 为 `void *`、纯标量 struct 为同名 C struct）。生成的原型不写 `const`，允许 C 原地修改
  元素；C 侧函数定义写成 `const T *` 或 `T *` 在分开编译的翻译单元里都能链接（ABI 相同）。
- 值传递的是元素缓冲视图：C 只能读写 `[0, len)` 内已有元素，**不得**修改长度/容量、`realloc`
  或保存 `data` 指针到调用返回之后；指针只在本次 extern 调用期间有效（`borrow` 契约）。
- 空 `Vec` 的 `data` 可能是 `NULL`、`len` 为 0；生成代码只在 `data != NULL` 时 `lx_gc_keep`，
  C 侧应按 `len` 处理空数组。
- 调用期间若 C 回调再次进入 lx 并触发 GC，调用外的 `lx_gc_keep(data)` 根保证缓冲不被回收
  （阶段 8 测试专门覆盖「C 遍历 Vec 并回调 lx、回调中制造 GC 压力」）。
- C 对元素的修改直接落在 lx 的 GC 缓冲上，调用返回后 `v[i]` 可见（不重新分配）。

## 2. 实现

### 2.1 sema（`crates/lx/src/sema.rs`）

- `FfiKind` 新增 `BorrowVec`；`analyze_ffi` 在参数校验里新增 `Ty::Named { name: "Vec", args }`
  分支（位于纯标量 struct 分支之前）：`owned` 报 `LX0319`、缺 `borrow` 报 `LX0322`、元素不满足
  `ffi_vec_elem_ok` 报 `LX0321`，返回 `FfiKind::BorrowVec`。
- 新增语义分析器私有方法 `ffi_vec_elem_ok(&self, &Ty) -> bool`：标量 / `Ptr<T>` /
  `ffi_scalar_struct_ok` 的具名 struct。
- extern 调用实参处理把 `FfiKind::BorrowVec` 加入 `borrowed` 集合，走 `read_arg_expect`。

### 2.2 codegen（`crates/lx/src/codegen.rs`）

- `ExternKind` 新增 `BorrowVec`；`collect_extern` 对 `CTy::Vec(_)` 且 `borrow` 标注的参数重建为
  `ExternKind::BorrowVec`。
- `extern_c_decl`：`BorrowVec` 展开为 `{elem_c} *aN, int64_t aN_len`。
- `emit_extern_call`：`BorrowVec` 参数生成临时 `lx_vec_T _ffi_vN = x;`，`keeps` 里追加
  `if (_ffi_vN.data) lx_gc_keep(_ffi_vN.data);`，实参依次传 `({elem_c} *)_ffi_vN.data` 与
  `_ffi_vN.len`；调用前后的 GC 阻塞协议与返回处理复用既有路径。

## 3. 边界与后续

- `Map<K,V>`/`Set<T>`、嵌套容器、非纯标量 struct 元素仍不支持（`Vec<T>` 返回值由阶段 10 补齐）；切片
  `&[T]`/`&mut [T]` 形参的借用映射已由阶段 9 补齐（见 `流星语言FFI阶段9设计-v1.md`）。
- C 侧不能改变 Vec 长度；需要追加/扩容时应由 lx 侧完成或由 C 返回新长度/新缓冲后走后续协议。
- 不提供自动 `char*` ↔ `Vec<u8>`、`Map` ↔ C 结构映射等隐式转换；`str` 继续按 23.2 的固定规则。
- `async`/`blocking` 回调、`Ptr` 解引用/算术/下标、保活池扩容等既有边界不变。

## 4. 测试与文档

- `crates/lx/tests/ffi.rs` 新增阶段 8 测试（FFI 套件共 45 例）：
  - 正向 `stage8_vec_borrow_call_and_mutate`：`Vec<i32>` 求和、C 原地倍乘后元素变化、容器仍可
    继续 `len()`、空 Vec、`Vec<f64>`、`Vec<Ptr<()>>`、`Vec<Point>` 纯标量 struct 元素。
  - 正向 `stage8_vec_borrow_keeps_buffer_alive_across_callback_gc`：C 遍历 `Vec<i32>` 时逐元素
    回调 lx 闭包并制造 GC 压力（`LX_GC_THRESHOLD=4096`），借出的元素缓冲保持存活、求和正确。
  - 负向 `stage8_negative_diagnostics`：缺 `borrow`（`LX0322`）、`owned`（`LX0319`）、
    `Vec<str>` / `Vec<Vec<i32>>` / 非纯标量 struct 元素 / 返回 `Vec<i32>` / 回调形参 `Vec<i32>`
    （`LX0321`）。
- 示例 `examples/ffi/ffi_vec_borrow.lx`、回归夹具 `tests/core/ffi_vec_borrow.lx`；教程 23.1/23.2/23.7；
  `docs/design/DESIGN.md`、`流星语言FFI设计-v1.md` 追加阶段 8 进展，阶段 7 设计稿边界更新。
