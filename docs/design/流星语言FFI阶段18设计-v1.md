# 流星语言 FFI 阶段 18 设计 v1：C 变参额外实参支持纯标量 struct

> 本文件是**设计稿**，承接阶段 5 的 C 变参 `...` 与阶段 14 的额外实参放宽，把纯标量
> struct 纳入变参额外实参白名单。基线：阶段 0–17 已落地，FFI 集成测试 63 例全绿。

## 0. 结论摘要

- **按值传入 `...`**：`extern fn f(n: i64, ...)` 调用时额外实参可以是纯标量 struct
  （字段白名单与阶段 15 相同：标量、`Ptr<T>`、标量/Ptr 定长数组；布局与 C 同名 struct 一致）。
  codegen 直接把 struct 值作为 C 变参实参传入，C 侧用 `va_arg(ap, S)` 按同布局读取。
- **所有权/生命周期**：结构体按值拷贝，无借用标记，无 GC 缓冲保活需求（纯标量字段不含托管
  数据）；C 侧只能就地读取副本，修改不回写 lx 值。
- **仍拒绝**：容器（`Vec`/切片/`Map`）、含 `str`/容器字段或嵌套 struct 字段的结构体、
  `extern fn` 泛型声明（`LX0331`；函数指针额外实参已由阶段 19 放开）。

## 1. 实现

- `crates/lx/src/sema.rs`：变参额外实参白名单在标量、`Ptr<T>`、`str`/`&str` 之外加入
  `Ty::Named { name, args }`（`args` 为空且 `ffi_scalar_struct_ok(name)` 为真）；`LX0331`
  文案同步列出纯标量 struct。
- codegen 无需新增分支：变参实参本就走通用 `CTy::Named` 声明与 C 调用实参列表，C 默认
  实参提升不改变 struct 值语义。

## 2. 边界与后续

- 变参额外实参仍不支持容器、含 `str`/容器/嵌套 struct 字段的结构体（`LX0331`；函数指针已由阶段 19 放开）。
- C 侧 `va_arg(ap, S)` 的类型必须与 lx 结构体字段顺序/宽度完全一致，属调用方契约；
  跨编译器 ABI 差异不在 v1 承诺范围内（与阶段 2 纯标量 struct 约束一致）。

## 3. 测试与文档

- `crates/lx/tests/ffi.rs` 新增 `stage18_variadic_scalar_struct_args`（FFI 共 64 例）：
  `sum_pairs(2, p1, p2)` 经 `va_list` 读取两个 `Pair` 按字段加权求和；零个额外实参；
  内联结构体字面量作额外实参。
- 教程 23.1/23.7；`DESIGN.md`、FFI 总稿进展；阶段 14/17 边界备注；示例
  `examples/ffi/ffi_variadic_struct.lx`、夹具 `tests/core/ffi_variadic_struct.lx`。
