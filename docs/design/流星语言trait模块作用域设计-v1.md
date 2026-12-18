# 流星语言 trait 模块作用域设计（v1 · 跨模块同名 trait 消歧）

## 1. 背景与问题

函数、结构体、枚举、类型别名在 sema 里都按「模块全路径键」登记（`a::f`、`a::S`），
跨模块同名互不干扰；trait 却一直只按裸名 `t.name` 建表：

- `sema` 的 `traits` / `trait_method_sigs` / `trait_supers` / `trait_ancestors` /
  `trait_assocs` / `trait_defaults` / `trait_impl_assocs` 等全部以裸名作键；
- `impl`、泛型约束 `T: Trait`、`dyn Trait`、父 trait `trait B: A` 都只取路径末段；
- `modnames` 改写函数/类型/枚举时跳过 `Item::Trait` 与 `Type::Dyn`，codegen 拿到的
  trait 名也是裸的。

后果是**静默的错误行为**而不是报错：`mod a { pub trait Show { fn show(&self): str } }`
与 `mod b { pub trait Show { fn show(&self): i64 } }` 同时存在时，后登记的把先登记的
覆盖掉，`a::A.show()` 会按 `b::Show` 的签名与默认体检查/生成；`&dyn a::Show` 与
`&dyn b::Show` 会共用同一个 `lx_vtable_Show` 符号，C 侧类型冲突或分派到错误方法。

本批目标：让 trait 与其它项一样遵循模块命名空间，同一包内不同模块可以各自声明
同名 trait，各自 `impl`、约束、`dyn` 与 `use` 互不串台。

## 2. 语义口径

### 2.1 trait 键

- 用户 trait 的符号键是声明处模块的全路径键：包根 trait 仍是裸名 `Show`，模块里的
  trait 是 `a::Show` / `a::b::Show`。
- 内建 trait（`Display`/`Eq`/`Hash`/`Ord`/`IntoIterator`）仍用裸名，作为全局预置项
  参与同一套名字解析（`name_keys` 在模块链末尾回落到包根裸名）。
- 同一模块重复声明同名 trait 报 `LX0231`（`trait \`X\` 重复定义`）；与内建 trait 同名的
  根级用户 trait 维持现状（不额外报错）。

### 2.2 名字解析

trait 引用统一走与函数/类型相同的路径解析：

| 写法 | 解析 |
| --- | --- |
| `Show` | 当前模块链逐级向上找 `Show`；再查 `use` 绑定；最后包根 |
| `a::Show` / `@a::Show` / `self::Show` / `super::Show` | `path_keys` 同口径 |
| `use a::Show;` 后写 `Show` | `use_bindings` 映射到 `a::Show` |

覆盖的位置：

- `trait B: A + C` 的父 trait（未解析到报 `LX0249`）；
- `impl Trait for T` 的 trait（未解析到报 `LX0249`；`use` 私有 trait 报 `LX0277`）；
- 泛型参数约束 `T: Trait`（函数、方法、impl 头、关联类型界限）；
- `&dyn Trait` / `&mut dyn Trait`（未解析到仍由 `check_dyn_trait` 按 `LX0263` 报
  未知 trait 或内建 trait 不支持）；
- 关联类型投影 `T::Item` / `Self::Item` 携带的 trait 键。

### 2.3 语义一致性

- `trait_impls` 的值、`trait_supers`/`trait_ancestors` 的元素、`cur_bounds`、
  `MethodInfo.bounds`/`target_bounds`、`Ty::Dyn.trait_name`、`Ty::Projection.trait_name`
  全部改用解析后的 trait 键；`satisfies` / `trait_implies` / `named_impls_trait`
  因而自然按键比较，不会把 `a::Show` 与 `b::Show` 混为一谈。
- `use a::Show;` 的 `pub` 可见性检查复用现有 `require_visible`（trait 在 `declare`
  阶段登记 `pub_keys`）。
- 诊断文案里的 trait 名使用解析后的键（根级 trait 与既有文案完全一致；模块 trait
  显示为 `a::Show`，便于定位）。

## 3. 代码生成（modnames 改名）

codegen 拿到的是摊平改名后的 AST，因此 modnames 需要补齐 trait 相关改写：

1. `Renamer` 收集 `Item::Trait` 的全路径键（`traits: HashSet<String>`），`is_item`
   纳入 trait，使 `use a::Show;` 能建立绑定、裸名能解析到 trait。
2. 改写 `Item::Trait`：trait 名改成 `unique_name(key)`；父 trait 路径、关联类型
   默认类型与界限路径、trait 方法参数/返回类型与默认体里的类型/表达式都按定义模块
   上下文改写。
3. 改写 `Item::Impl`：`trait_path` 末段改成 trait 唯一名；impl 泛型约束、关联类型
   绑定类型、方法签名与函数体（把 impl 泛型参数并入保护集合）一并改写。
4. 改写 `Type::Dyn(path, bindings)`：trait 路径解析到 trait 键后改成唯一名，绑定
   类型递归改写；内建 trait 名（不在用户 trait 集合里）保持不变。
5. 泛型参数 `bounds` 路径在函数/方法/impl 上统一改写成 trait 唯一名。

codegen 现有的 `trait_defaults` / `trait_method_sigs` / `trait_assoc_names` /
`trait_ancestors` / `dyn_key_of` 等表无需改结构：trait 名已经唯一，`lx_dyn_<key>`、
`lx_vtable_<key>`、shim 与静态 vtable 符号随之分家（根级 trait 名不变，既有 C 符号
保持兼容）。

## 4. 边界与已知限制

- 本批不改 trait 方法签名在**使用点**按调用方模块上下文降级的现状：跨模块 trait
  的方法签名如果引用了 trait 声明模块里的私有短名类型，impl/调用方模块仍需能解析
  该类型（写全路径或 `use` 导入即可）。后续可把 trait 方法签名在声明时预降级为
  `Ty` 并缓存，一并消除。
- 泛型约束上的 `pub` 可见性暂未强制（与既有函数泛型约束口径一致），仅 `use`、
  `impl` 与 `dyn` 引用检查可见性。
- 本批不涉及拥有式 `dyn Trait` / `Box<dyn Trait>`、trait 泛型参数、`IntoIterator`
  trait object、`&dyn A + B` 多 trait object；这些仍留在 trait 剩余缺口清单里，
  后续按《流星语言 dyn-Trait 设计 v1》的扩展方向分批推进。

## 5. 验收锚点

- `tests/core/trait_module.lx` + `crates/lx/tests/trait_module.rs`：
  - `mod a` / `mod b` 各自声明同名 `trait Show`（方法签名不同），分别 `impl` 到各自
    结构体；`x.show()` / `y.show()` 各自按本模块 trait 分派与校验；
  - `use a::Show;` 后在本模块 `impl Show for S`，与 `b::Show` 并存；
  - 泛型约束 `fn f<T: a::Show>(x: &T)` 与 `T: b::Show` 各自解析；
  - `&dyn a::Show` 与 `&dyn b::Show` 各自生成 vtable 并正确运行；
  - 子 trait 继承与关联类型绑定在模块内同名 trait 下各自工作；
  - 负向：同模块重复声明 trait 报 `LX0231`；`use` 私有 trait 报 `LX0277`；
    `impl a::NoSuch for S` 报 `LX0249`；`&dyn a::NoSuch` 报 `LX0263`。
- `examples/types/trait_module.lx` 可 `lx run` 直接演示。
- 六条门禁全绿；SPEC §4.3 与教程 12 同步，README 计数随新增测试更新。
