# 流星语言 FFI 阶段 21 设计 v1：回调形参支持容器

> 本文件是**设计稿**，承接阶段 8/9（`Vec<T>`/切片借用映射）与阶段 3/13/20（回调形参白名单），
> 让 C 回调形参可以接收 `Vec<T>` 与 `&[T]`/`&mut [T]`。基线：阶段 0–20 已落地，FFI 集成测试 66 例全绿。

## 0. 结论摘要

- **C → lx 回调的容器形参**统一采用扁平视图约定 `T* + int64_t len`：
  - `fn(Vec<T>): R`：C 侧 `const T *a, int64_t len`；适配器调用 `lx_ffi_vec_copy_<T>` 深拷贝成
    lx 自有 `Vec<T>` 再传给 lx 回调。C 缓冲在回调返回后可失效，回调内修改也不回写 C 缓冲。
  - `fn(&[T]): R`：C 侧 `const T *a, int64_t len`；适配器零拷贝构造 `lx_slice_<T>` 借用视图。
  - `fn(&mut [T]): R`：C 侧 `T *a, int64_t len`；零拷贝借用，回调内写入直接生效。
- **元素白名单**同阶段 8/9/17：标量、`Ptr<T>`、纯标量 struct、`str` 与一层嵌套 `Vec<U>`；
  更深嵌套/`Map`/`Set` 等仍报 `LX0321`。
- **范围**：直接传给 extern 的顶层 fn/闭包与 `ffi_cb_keep` 保活回调均支持；容器只允许出现在
  顶层回调形参（C 返回函数指针的形参、嵌套回调的形参、回调返回位置仍不接受容器，`LX0321`）。

## 1. 实现

- `crates/lx/src/sema.rs`：`ffi_cb_param_ok(t, depth)` 在 `depth > 0` 时放行
  `Vec<T>`（`ffi_vec_elem_ok(T)`）与 `&[T]`/`&mut [T]` 切片（元素同一白名单），`LX0321` 文案同步。
- `crates/lx/src/codegen.rs`：
  - `collect_extern` 扫描回调形参里的 `Vec<T>`/切片，提前 `ensure_vec`/`ensure_slice` 并在
    `ffi_vec_returns` 登记对应 copy helper（嵌套 Vec 同时登记内层 helper），保证 typedef 与
    helper 在输出前就位；
  - `callback_sig_parts` 把 `Vec<T>`/切片展开为两个 C 参数（指针 + `int64_t`），`&[T]` 用
    `const T *`、`&mut [T]` 用 `T *`；
  - 闭包适配器、顶层 fn 适配器、保活池适配器三处形参循环加入 `CTy::Vec` 与
    `CTy::Ref(Slice)` 分支：Vec 调 copy helper 深拷贝传 `_v{i}`，切片填 `_s{i}.data/.len` 传 `_s{i}`；
    保活池 rawargs 同时传 `a{i}` 与 `a{i}_len`。
- 运行时无需新增函数：复用既有 `lx_ffi_vec_copy_<T>`、`lx_slice_<T>` 与 `lx_vec_<T>`。

## 2. 边界与后续

- 回调内保存 `&[T]`/`&mut [T]` 视图到 C 调用返回之后会悬垂：切片是借用视图，仅在本次回调
  调用期间有效；需要长期保存请用 `Vec<T>` 形参（已深拷贝）。
- `len < 0`、`len > 0 && data == NULL` 由 `lx_ffi_vec_copy_<T>` 检查并 panic abort；切片不检查
  元素、只信任 C 传入的指针与长度。
- 回调返回容器、C 返回切片/容器引用、Map/Set、含 str/容器字段的 struct 仍未支持。

## 3. 测试与文档

- `crates/lx/tests/ffi.rs` 新增 `stage21_callback_container_params`（FFI 共 67 例）：覆盖
  顶层 fn `Vec<i32>`、闭包捕获 `&[i32]`、顶层 fn `&mut [i32]` 原地修改回写、`ffi_cb_keep`
  跨调用保活回调的 `Vec<i32>` 形参；阶段 3/8/9 负向用例改为更深嵌套仍报 `LX0321`。
- 教程 23.6/23.7；`DESIGN.md`、FFI 总稿进展；示例 `examples/ffi/ffi_callback_containers.lx`、
  夹具 `tests/core/ffi_callback_containers.lx`。
