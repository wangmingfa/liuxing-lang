# 流星语言 IntoIterator trait object 设计 v1

> 状态：实现中；适用版本 v1.09。目标：把内建 `IntoIterator` 从“仅供 `for` / 约束判定的标记 trait”补齐为带 `Item` 关联类型与 `into_iter` 方法的完整协议，并支持它作为 trait object（`&dyn IntoIterator<Item = T>` 等）在 `for` 循环与显式 `.into_iter()` 中使用。

## 1. 协议与语义

- 内建 `IntoIterator` 的固定声明（用户无需在源码中重复声明，也允许显式声明覆盖以兼容旧写法）：
  ```lx no-run
  trait IntoIterator {
      type Item
      fn into_iter(&self): Iter<Self::Item>
  }
  ```
- 关联类型 `Item` 无默认值，作为 trait object 时必须绑定：
  - `&dyn IntoIterator<Item = i32>` / `&mut dyn IntoIterator<Item = i32>` / 拥有式 `dyn IntoIterator<Item = i32>` / `Box<dyn IntoIterator<Item = i32>>`；
  - 缺少 `Item` 绑定报 `LX0253`。
- 用户类型实现：
  ```lx no-run
  impl IntoIterator for Foo {
      type Item = i32
      fn into_iter(&self): Iter<i32> { ... }
  }
  ```
  与普通 trait 一样校验：缺 `Item` 报 `LX0253`、缺 `into_iter` 报 `LX0256`、签名不一致报 `LX0257`。
- 内建可迭代类型（数组、切片、`Vec<T>`、`Range<T>`、`Iter<T>`）仍自动满足 `IntoIterator`；`IntoIterator::Item` 对这些类型解析为元素类型 `T`。用户显式 `impl IntoIterator` 也按 `trait_impl_assocs` 解析 `Item`。
- `for x in iter`：
  - `iter` 为 `&dyn IntoIterator<Item = T>` / `&mut dyn` / 拥有式 `dyn` / `Box<dyn>`（或继承 `IntoIterator` 的子 trait trait object）时，元素类型为 `T`；codegen 先经 vtable 调 `into_iter(&self)` 得到 `Iter<T>` 句柄，再走既有迭代器循环路径。
  - `iter` 为用户类型（`T` 或 `&T`）且 `impl IntoIterator` 时，同样调用其 `into_iter()` 得到 `Iter<T>` 再迭代。
  - 原有数组 / 切片 / `Vec` / `Range` / `Iter` / Map 等 `for` 路径保持不变。
- 显式调用 `it.into_iter()` 在 trait object 上返回 `Iter<T>`（dyn 方法分派走 vtable）；同步/泛型约束分派照常。
- 对象安全：`into_iter(&self)` 满足对象安全；`&mut self` 等限制仍由既有 `LX0204`/`LX0264` 规则约束。泛型方法、裸 `Self` 等其他对象安全限制不变。

## 2. sema

- `Checker::new` 注入内建 `IntoIterator` 元数据：`trait_method_sigs["IntoIterator"]["into_iter"]` 为 `fn into_iter(&self): Iter<Self::Item>`，`trait_assocs["IntoIterator"] = ["Item"]`。
- `resolve_projections`：`IntoIterator::Item` 对 `Array` / `Slice` / `Vec<T>` / `Range<T>` / `Iter<T>`（含其引用）直接解析为元素类型；用户类型走 `trait_impl_assocs`。
- `satisfies(..., "IntoIterator")`：支持 `Ty::Dyn`（及 `&dyn`）与泛型 impl 的 `type_impls_trait`；`iter_elem` 增加 `Ty::Dyn`（含 `Item` 绑定）、`Ty::Ref` 到 `Dyn` / 用户 `impl IntoIterator` 类型、`Ty::Named` 用户 `impl IntoIterator`（解析 `Item`）。
- `check_dyn_trait` / `dyn_method_call` 走通用 trait 路径：`IntoIterator` 的合成签名通过对象安全检查，`dyn_method_call` 返回 `Iter<Item>`；错误文案列出支持的内建 trait 时补上 `IntoIterator`。
- `impl IntoIterator` 的关联类型/方法完整性/签名校验复用 `check_trait_impl_sig`（`LX0253`/`LX0256`/`LX0257`）。

## 3. codegen

- 内建 `IntoIterator` 元数据注入 `trait_method_sigs` / `trait_assoc_names` / `trait_supers`，与 sema 同步；`dyn_sigs_for` 走用户 trait 通用路径得到 `into_iter` 槽（返回 `Iter<Item>`）。
- typedef 顺序：迭代器句柄 `lx_iter_T` 的 typedef 前移到 dyn vtable typedef 之前发射，保证方法签名中出现 `Iter<T>`（含 `IntoIterator` 与任意用户 trait）时 vtable 字段类型可见；`ensure_dyn_trait_sig_ctys` 在发射前已登记所需 `iter_order`。
- vtable shim：
  - 用户类型（含泛型 impl 实例化）：走通用薄 shim，调用具体 `into_iter(&self)`；
  - 内建容器/句柄：`emit_builtin_intoiter_shim` 为 `Vec<T>` / `Slice<T>` / `[T; N]` / `Iter<T>` 生成 vtable shim，返回一个 `lx_iter_T` 句柄（自建 GC 状态 + `nx` 函数；`Iter<T>` 直接复制句柄）。
- 强转：`&dyn IntoIterator<Item = T>` 从 `&Vec<T>`、`&[T; N]`、`&[T]`（C 侧按值 `lx_slice_T`，用 GC 临时句柄承载 `data`）、`&Iter<T>`、用户类型引用均可构造；拥有式 `dyn` / `Box<dyn>` 走既有 GC 装箱与 vtable 析构。
- `for` 循环：
  - 新增 `for_into_iterator` 判定：dyn trait object（含子 trait）或用户类型存在 `into_iter` 方法；
  - 新增 `gen_for_iter_handle` 复用原迭代器句柄循环（绑定元素/下标、`next` 直到耗尽）；
  - `gen_stmt_for` 在 `is_iter_expr` / `for_seq_operand` 之后、Range 回退之前，对上述对象调用 `call_field(..., "into_iter", ...)` 取句柄再走 `gen_for_iter_handle`。
- 父 trait 继承：子 trait dyn 通过既有 `dyn_upcasts` 上转到 `IntoIterator` vtable；`Item` 绑定随祖先关联类型注入。

## 4. 诊断

- 沿用：`LX0253`（缺少 `Item` 绑定 / impl 缺关联类型）、`LX0256`（impl 缺方法）、`LX0257`（签名不一致）、`LX0211`（trait object 绑定/强转类型不匹配）、`LX0204`、`LX0264`、`LX0263`。
- 内建 trait object 不支持列表文案更新为 `Display`/`Eq`/`Hash`/`Ord`/`IntoIterator`。

## 5. 验收锚点

- 正向：
  - `tests/core/intoiterator_dyn.lx` + `crates/lx/tests/intoiterator_dyn.rs`：
    - 用户类型 `impl IntoIterator`：`for x in f` / `for x in &f` / `f.into_iter()`；
    - `&dyn IntoIterator<Item = i32>` 来自用户类型、`Vec`、数组、切片、`Iter` 句柄；`for x in dyn` 与显式 `it.into_iter()`；
    - `&mut dyn IntoIterator`、拥有式 `dyn IntoIterator`、`Box<dyn IntoIterator>`；
    - 子 trait `Source: IntoIterator` 的 `&dyn Source<Item = i32>` 迭代与向上强转；
    - 泛型 impl `impl<T> IntoIterator for Wrap<T>`；
    - 多实现类型混合遍历。
  - `examples/types/intoiterator_dyn.lx` 可 `lx run`。
- 负向：
  - `&dyn IntoIterator` 缺 `Item` 绑定 `LX0253`；
  - `impl IntoIterator` 缺 `type Item` `LX0253`、缺 `into_iter` `LX0256`；
  - `&Vec<i32>` 强转到 `&dyn IntoIterator<Item = str>` 报 `LX0211`。
- 文档：教程 12.4/12.5（`IntoIterator` 协议与 trait object）、SPEC v1.09、`22.reference.md`、PROGRESS/README/TASKS 同步。
