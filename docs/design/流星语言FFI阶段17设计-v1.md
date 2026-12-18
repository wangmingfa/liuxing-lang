# 流星语言 FFI 阶段 17 设计 v1：容器元素放宽 `str` 与嵌套 `Vec<Vec<T>>`

> 本文件是**设计稿**，承接阶段 8/9/10 的 `Vec<T>`/切片 borrow 与 C 返回 `Vec<T>`，把元素
> 白名单从标量/`Ptr<T>`/纯标量 struct 放宽到 `str` 与嵌套 `Vec<T>`。基线：阶段 0–16 已落地，
> FFI 集成测试 62 例全绿。

## 0. 结论摘要

- **`str` 作元素**：`Vec<str>` 与 `&[str]`/`&mut [str]` 借用以 C 侧
  `lx_str { const char *data; int64_t len; } *` + `int64_t len` 展开（与生成代码的 `lx_str`
  同布局）；C 适配层可自定义同名布局结构体。C 返回 `Vec<str>` 时视图元素按 `lx_str` 读取，
  进入 lx 后**逐元素深拷贝**字符串内容（`lx_ffi_str_copy`），C 返回后原缓冲/字符串失效不影响
  lx 侧结果；单个元素 `len < 0` 或 `len > 0 && data == NULL` 触发既有 invalid panic。
- **嵌套 `Vec<Vec<T>>`**：外/内层借用展开为 `lx_vec_<inner> *` + `int64_t len`，元素布局为
  `lx_vec_<inner> { void *data; int64_t len; int64_t cap; }`（C 侧只读/就地读写已有内层元素，
  不得改 `len`/`cap` 或重分配）；C 返回 `Vec<Vec<T>>` 时逐元素递归调用内层 copy helper
  深拷贝内层数组，外层/内层均独立托管。
- **仍拒绝**：`Map`/`Set`、嵌套 `Vec` 超过一层或内层元素非白名单、struct 含 `str`/容器字段、
  回调形参/返回容器、变参额外实参容器（`LX0321`/`LX0331`）。

## 1. 实现

- `crates/lx/src/sema.rs`：`ffi_vec_elem_ok` 加入 `Ty::Str` 与
  `Ty::Named { name: "Vec", args }` 递归检查（内层仍须满足白名单）；沿用该白名单的
  `Vec<T>`/切片借用形参与 C 返回 `Vec<T>` 全部生效，诊断文案同步列出 `str` 与嵌套 `Vec<T>`。
- `crates/lx/src/codegen.rs`：
  - `collect_extern` 返回 `Vec<Vec<T>>` 时递归 `ensure_vec(inner)` 并把内层 `Vec<T>` 先登记进
    `ffi_vec_returns`，保证内层 copy helper 先定义。
  - `lx_ffi_vec_copy_<T>` 生成按元素类型分支：`str` 逐元素 `lx_ffi_str_copy`；`Vec<inner>`
    逐元素递归调用 `lx_ffi_vec_copy_<inner>`；其余保持 `memcpy`。
  - borrow Vec/切片路径复用既有 `elem.c()`（`str` → `lx_str`、`Vec<inner>` → `lx_vec_<inner>`），
    `lx_gc_keep(data)` 保活底层数组，无需额外改动。

## 2. 边界与后续

- struct 含 `str`/容器字段、回调形参/返回容器、变参额外实参容器/含 str 或容器字段的 struct、
  `extern fn` 泛型声明、保活池固定 64 槽仍不支持。`Map`/`Set` 直接映射与 C 返回切片已于 12-18 拍板归入
  《FFI 剩余边界-v1》§3「已拍板不放开」，不再当作待补缺口。
- C 侧借用 `Vec<Vec<T>>` 时不得修改内层 `len`/`cap` 或 `data` 指向已失效内存；返回视图中的内层
  `data` 仅用于读取 `len` 个元素。

## 3. 测试与文档

- `crates/lx/tests/ffi.rs` 新增 `stage17_vec_str_and_nested_vec_elements`（FFI 共 63 例）：
  `Vec<str>`/`&[str]` borrow 元素长度求和；C 返回 `Vec<str>` 含空串并逐元素核对深拷贝结果；
  `Vec<Vec<i32>>`/`&[Vec<i32>]` borrow 求和；C 返回嵌套 Vec 深拷贝后索引求和。
- 教程 23.1/23.2/23.7；`DESIGN.md`、FFI 总稿进展；阶段 16 设计稿边界备注；示例
  `examples/ffi/ffi_nested_vec.lx`、夹具 `tests/core/ffi_nested_vec.lx`。
