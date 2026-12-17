# 流星语言 FFI 阶段 23 设计 v1：纯标量 struct 支持嵌套纯标量 struct 字段

> 本文件是**设计稿**，承接阶段 2/15/18 的 struct 白名单，把「字段只能是标量、`Ptr<T>`、
> 标量定长数组」放宽到「字段还可以是嵌套的纯标量 struct」。基线：阶段 0–22 已落地，
> FFI 集成测试 68 例全绿。

## 0. 结论摘要

- 若 `struct Outer { inner: Inner, arr: [i32; 2] }` 且 `Inner` 自身满足纯标量白名单，
  则 `Outer` 也可按值跨 FFI（传参/返回、`Vec<Outer>`/切片借用元素、回调参数/返回、
  `...` 变参额外实参），C 侧对应嵌套 struct 按值布局。
- 嵌套深度上限 16（`ffi_scalar_struct_ok_depth`），防自引用/递归类型导致无限递归；
  泛型 struct、含 `str`/容器字段或引用的 struct 仍报 `LX0321`。

## 1. 实现

- `crates/lx/src/sema.rs`：`ffi_scalar_struct_ok` 改为调用带深度参数的
  `ffi_scalar_struct_ok_depth`；原自由函数 `ffi_scalar_field_ok` 收进方法并允许
  `Ty::Named` 非泛型字段递归检查 `ffi_scalar_struct_ok_depth(name, depth + 1)`；
  `LX0321` 回调返回文案补上 `str`（阶段 22 遗留）。

## 2. 边界

- 只接受「纯标量 struct」的嵌套：含 `str`、`Vec<T>`、`Map`、`Set`、枚举、引用或其他
  非白名单字段的 struct 仍拒绝（`LX0321`）；C 侧字段顺序/对齐须与 lx 生成的 typedef 一致。

## 3. 测试与文档

- `crates/lx/tests/ffi.rs` 新增 `stage23_nested_scalar_struct_fields`（FFI 共 69 例）：
  覆盖嵌套 struct 来自 C 返回、按值传参求和、回调形参/返回按值搬运。
- 教程 23.1/23.7；`DESIGN.md`、FFI 总稿进展；示例 `examples/ffi/ffi_nested_struct.lx`、
  夹具 `tests/core/ffi_nested_struct.lx`。
