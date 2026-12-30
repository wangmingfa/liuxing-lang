# 流星语言 trait 泛型参数设计 v1

> 状态：实现稿（2026-12-18）。对应看板「trait 剩余缺口第三批：trait 泛型参数」。

## 1. 目标与范围

让 trait 声明带类型参数，并让参数在 impl、泛型约束、trait object 中贯通：

```lx
trait Convert<T> {
    fn convert(&self, x: T): T
}

struct Num { v: i64 }

impl Convert<i64> for Num {
    fn convert(&self, x: i64): i64 { x + self.v }
}

fn twice<C: Convert<i64>>(c: &C, x: i64): i64 {
    c.convert(c.convert(x))
}

fn run(c: &dyn Convert<i64>) {
    println(c.convert(1))
}
```

本期支持：
- `trait Trait<T, U>` 声明；trait 自身泛型参数（可带 `: Bound` 约束）。
- `impl Trait<i64> for X`、`impl<U> Trait<U> for Wrap<U>`（impl 泛型实参）。
- 泛型参数约束 `T: Trait<i64>`、约束里的方法调用与关联类型投影。
- 父 trait 带实参：`trait Child<U>: Parent<U>`，向上强转按实例化后的父 trait 计算。
- trait object：`&dyn Trait<i64>` / `&mut dyn Trait<i64>` / 拥有式 `dyn Trait<i64>` / `Box<dyn Trait<i64>>`；vtable、调用 helper、析构 shim 按实例化后的 trait 生成。
- 默认方法体里可以使用 trait 泛型参数（具体 impl 和泛型 impl 的回落路径都覆盖）。
- 现有非泛型 trait、内建 trait 行为不变；模块作用域/同名消歧沿用既有 trait 键。

本期不做：
- trait 方法自己的泛型参数（`fn m<U>(...)`）由后续设计稿《流星语言 trait 方法泛型参数设计 v1》补齐，本稿不涉及。
- trait 泛型参数默认值、const 泛型参数、HRTB。
- `IntoIterator` trait object、多 trait object（仍在后续清单）。
- 泛型 trait 的关联类型界限里跨参数依赖的复杂约束求值（先支持可解析的 trait 约束）。

## 2. 语法与 AST

语法沿用现有尖括号泛型写法：
- trait 声明：`trait Trait<T, U: Bound> { ... }`（`TraitDecl.generics: Vec<GenericParam>`）。
- trait 引用统一为 `TraitRef { path: Path, args: Vec<Type> }`：
  - `impl Trait<A, B> for Type` 的 `trait_path: TraitRef?`；
  - `GenericParam.bounds` / `AssocDecl.bounds` 改成 `Vec<TraitRef>`；
  - `TraitDecl.supers` 改成 `Vec<TraitRef>`；
  - `Type::Dyn(path, args, bindings)` 增加 trait 泛型实参 `args`（`dyn Trait<A, B>`；`<Assoc = Ty>` 仍作为关联绑定，二者可共存，用「标识符后是否紧跟 `=`」区分）。
- 解析错误：trait 声明缺 `>`、`impl Trait` 缺少实参、`dyn Trait` 实参与绑定混淆等走既有 `LX10xx` 语法诊断。

## 3. 语义模型（sema）

### 3.1 泛型 trait 键与实例化

- trait 声明登记在 `traits` / `trait_method_sigs` / `trait_assocs` / `trait_defaults` 的基键（模块全路径键）上；新增 `trait_generics` 记录基键 → 泛型参数列表（名字、约束），`trait_super_refs` 记录父 trait 的 `TraitRef` 模板。
- 所有 trait 引用（impl、约束、父 trait、dyn、关联类型界限）统一走 `resolve_trait_ref(path, args_ast, generics, span) -> String?`：
  - 解析基键、校验可见性；
  - 校验实参个数（泛型 trait 少/多给报 `LX0238`；非泛型 trait 给实参报 `LX0238`）；
  - 把实参按当前泛型上下文降级为 `Ty`，生成规范化实例键 `基键<arg1, arg2>`（`Ty::render()` 作为规范化文本；非泛型 trait 仍用基键，保持既有键和诊断不变）；
  - 首次遇到实例键时登记 `trait_method_sigs` / `trait_assocs` / `trait_assoc_defaults` / `trait_assoc_bounds` / `trait_defaults` / `trait_supers` / `trait_ancestors` 的实例化副本：把 trait 泛型参数名在 AST 方法签名/默认体签名/关联类型默认值/父 trait 实参里替换成实参 AST（能用 `ty_to_ast` 规范化的用规范化路径，参数用 `Ty::Param` 保留名字），再走既有登记逻辑。
  - 泛型参数自带的约束在实例化时检查实参 `Ty` 是否 `satisfies` 每个约束键（不满足报 `LX0255`）；约束里的 trait 引用可依赖前面的 trait 参数，按参数顺序替换。
- 实例化键是普通字符串键：`trait_method_sigs.get(&key)`、`trait_ancestors.get(&key)`、`trait_impls`、`satisfies`、`bound_param_method_call`、`dyn_*` 全部沿用现有按字符串查表的代码路径；`trait_implies` 对实例键按 `trait_ancestors` 传递（父 trait 实例键随子 trait 实例化登记）。

### 3.2 impl 与约束

- `impl Trait<Args> for Target`：
  - `tr_key = resolve_trait_ref(...)`；`check_trait_impl_sig` 用实例化后的方法签名对比（trait 参数名替换成实参 AST 后按 impl 泛型 `tgens` 降级）；
  - `trait_impls[impl_key]` 存实例键；`trait_impl_assocs` / `trait_impl_sites` 键用实例键；
  - 泛型 impl（`impl<U> Trait<U> for Wrap<U>`）：额外登记 `generic_trait_impls[Wrap]` 模板 `(trait_base, arg_templates: Vec<Ty>)`，`arg_templates` 里 `U` 是 `Ty::Param("U")`；查询 `Wrap<i64>` 是否实现 `Trait<i64>` 时用目标泛型实参替换模板后再比较实例键（保留原有非泛型 impl 的 `trait_impls` 直查）。
  - 父 trait 实现检查按实例键：`trait Child<i64>: Parent<i64>` 要求目标同时有 `impl Parent<i64>`。
- 约束 `T: Trait<i64>`：`resolve_bounds` 返回实例键，既有 `bound_param_method_call` / `find_generic_assoc_strict` / `satisfies(Ty::Param)` 直接按实例键工作；未知 trait、实参个数错在 `resolve_trait_ref` 报。
- `satisfies` 用户 trait 分支改为带完整 `Ty` 的类型实现查询：`Ty::Named { name, args }` 先查直接 `trait_impls`，再查 `generic_trait_impls` 模板替换；`Ty::Dyn { trait_name }` 按实例键 `trait_implies`；`Ty::Param` 按 `cur_bounds` 实例键传递。

### 3.3 trait object

- `lower_dyn_type` 接收 `Type::Dyn` 的实参 AST，调用 `resolve_trait_ref` 得到实例键；`Ty::Dyn { trait_name: 实例键, bindings }`。
- 对象安全检查、关联类型绑定、`dyn_assoc_info`、向上强转全部按实例键查 `trait_method_sigs` / `trait_ancestors` / `trait_assocs`。
- `dyn Trait<i64>` 与 `dyn Trait<str>` 是不同类型/不同 vtable；`dyn Child<U>` 向上强转为 `dyn Parent<U>`（实参替换后比较）。

## 4. 代码生成（codegen）

### 4.1 实例键与参数替换

- 代码生成侧独立维护 trait 元数据：
  - `trait_generics`（基名 → 参数名列表）、`trait_super_refs`（基名 → `TraitRef` 模板）；
  - 实例化 trait 键 `trait_key(base, args: &[CTy])`：无实参保持基名（C 符号兼容），有实参生成合法 C 标识符 `base__<mangle(arg1)>__<mangle(arg2)>`；
  - `ensure_trait_inst(base, args)` 登记实例键：`trait_args_subst[inst] = {param -> CTy}`、`trait_base_of[inst] = base`、复制关联类型名/默认值 CTy，递归实例化父 trait 并填 `trait_ancestors[inst]`。
- 所有需要按 trait 取方法/关联类型/祖先的位置（`dyn_sigs_for`、`dyn_register`、`dyn_resolve_bindings`、`dyn_trait_is`、`emit_dyn_typedefs`、`emit_dyn_tables`、`call_field`、`ensure_cty_trait_method`）把实例键映射回基名读原始声明，并在 `cty_of` 时临时合并 `self.subst` 与 `trait_args_subst[inst]`，从而把方法签名里的 `T` 降级成实参 `CTy`。
- `Type::Dyn(path, args, bindings)` 在 `cty_of` 中先 `cty_of` 实参得到 `Vec<CTy>`，`ensure_trait_inst` 得实例键，再解析关联绑定、`dyn_register(&inst_key, &bindings)`；`CTy::DynRef/DynOwned` 携带实例键。
- 泛型函数调用推断 `&dyn Trait<T>` 形参里的 `T`：登记 `impl_trait_args_by_mangle[(目标 mangle, trait 基名)] = 实参 CTy`，`unify_type` 遇到 `Type::Dyn` 形参时从具体实参类型已实现的实例反推，也能从已有 `CTy::DynRef/DynOwned` 的 `trait_args_subst` 反推。
- 向上强转 `dyn Child<Args>` → `dyn Parent<Subst(Args)>`：在实例化时用实参替换父 trait 模板实参，登记 `(child_inst_key, parent_inst_key)`；调用 helper 名称沿用 `lx_dyn_upcast_<child>_<parent>`。

### 4.2 impl 方法与默认方法

- 非泛型目标的具体 impl（`impl Convert<i64> for Num`）：
  - 方法体由用户提供时类型已是具体类型，沿用现有 `methods` 登记；
  - trait 默认方法回落：取基 trait 的 `trait_defaults`，合成默认 `FnDecl` 时记录 trait 参数到实参 `CTy` 的替换表；发射默认方法时把该替换表合并进 `self.subst`，使参数/返回/函数体内的 `T` 都落到实参 C 类型。
  - 关联类型默认绑定里的 `T` 同样在 `cty_of` 前合并 trait 替换表。
- 泛型目标 impl（`impl<U> Convert<U> for Wrap<U>`）：
  - 现有泛型方法单态化路径不变，默认方法也进 `generic_methods`；把 trait 实参 AST 模板（如 `U`）随方法登记，单态化时在当前 `self.subst`（`U -> CTy`）下解析实参并补进替换表，使 trait 参数名 `T` 也落到具体 `CTy`。
- 泛型 impl 上的 trait 方法调用（`wrap.convert(...)`）沿用现有泛型方法调用/单态化路径；dyn vtable 的 `ensure_cty_trait_method` 在具体实例 `Wrap__i64` 上触发同样的单态化。

## 5. 诊断

- `LX0238`：trait 泛型实参个数不匹配（`trait Convert<T>` 写成 `Convert` / `Convert<i64, str>`；非泛型 trait 写成 `Trait<i64>`）。
- `LX0249`：trait 未定义，或泛型约束不满足（含 `T: Convert<str>` 等实例键约束；沿用既有错误码，消息展示带实参的写法）。
- `LX0255`：trait 泛型参数约束不满足（实参不满足声明处 `T: Bound`）。
- 既有 `LX0256/LX0257/LX0258` 签名/完整性、`LX0261` 父 trait impl、`LX0263/LX0264` trait object 诊断均按实例键输出，消息中 trait 名展示 `Trait<i64>` 形态。
- 既有非泛型 trait 的诊断文案与错误码保持不变（避免回归既有测试）。

## 6. 边界

- 同一类型对同一泛型 trait 支持多个实参实例（v1.53 落地）：`impl Convert<i64> for X` 与 `impl Convert<str> for X` 可共存；方法身份按 `(目标类型, 完整 trait 实例键, 方法名)` 区分，具体调用按实参类型（无参方法按期望返回类型）选择，多个候选都匹配报 `LX0262`，同一实例重复实现按 `LX0231` 报错。默认方法体、泛型约束分派、`&dyn Trait<...>` vtable 与泛型 impl 模板都按完整实参键解析；映射到 codegen 的泛型实例方法符号追加 `__tr_<mangle(实例键)>`，非泛型 trait 保持旧符号。
- trait 方法自己的类型参数见《流星语言 trait 方法泛型参数设计 v1》（v1.03 落地）；trait 方法声明/实现的既有规则不变。
- trait 泛型参数目前不支持默认值、const 泛型、嵌套 `Self` 作为实参的复杂推断；`Box<dyn Trait<...>>` 与拥有式 `dyn Trait<...>` 同样归一化。
- 泛型 trait 的 trait object 要求方法本身对象安全；关联类型绑定语法与现有一致（`dyn Convert<i64, Item = str>`）。
- 现有模块同名消歧、`use` 路径解析沿用 `resolve_trait_ref` 的基键解析结果。

## 7. 验收锚点

- 正向：`tests/core/trait_multi_instance.lx` + `crates/lx/tests/trait_multi_instance.rs` 覆盖同一类型多实参实例、无参按期望返回类型消歧、泛型约束多实例、默认方法、dyn vtable、泛型 impl 模板与泛型 trait 泛型方法共存；负向覆盖 `LX0262` 歧义与 `LX0231` 重复实例。
- 正向：`tests/core/trait_generics.lx` + `crates/lx/tests/trait_generics.rs`：
  - `trait Convert<T>` + `impl Convert<i64> for Inc`、`impl Convert<str> for Prefix` 两个实例各自工作；
  - 泛型约束 `fn apply_twice<C: Convert<i64>>(c: &C, x: i64): i64` 与约束内方法调用，以及 `Wrap<i64>` 泛型模板满足性；
  - 关联类型 + 泛型参数：`trait Batch<T> { type Out = T; ... }`、`trait Maker<T>` 与拥有式 dyn 绑定；
  - 父 trait 带泛型参数：`trait Kid<T>: Parent<T>`、`trait VecKid<T>: VecParent<T>` 向上强转；
  - `&dyn Convert<i64>` / `&mut dyn Acc<i64>` / 拥有式 `dyn Convert<i64>` / `Box<dyn Convert<i64>>` / `Vec<dyn Convert<i64>>` 方法调用与析构；
  - 默认方法体使用 trait 泛型参数（具体 impl 与 `impl<U>` 泛型 impl 各一例）；
  - `&dyn Show<T>` 形参从具体实参与已有 `&dyn Show<i64>` 值反推 `T`；
  - 模块内泛型 trait `util::Scale<i64>` 与嵌套泛型实参 `Convert<Map<str, i64>>`。
- 负向：实参个数错 `LX0238`；非泛型 trait 带实参 `LX0238`；trait 参数约束不满足 `LX0255`；约束不满足/未知 trait 带实参 `LX0249`；缺少关联类型/方法签名不一致仍按实例键报 `LX0253/LX0256/LX0257`。
- 示例：`examples/types/trait_generics.lx`；教程 12.4/12.5 增补；SPEC §4.3 第 12 条与版本表、`22.reference.md` 重生成；PROGRESS/README/TASKS 同步。
- 门禁：六条命令全绿（`./scripts/test-fast.sh`、docs `--verify-output`、`reference --check`、`lx fmt --check`、`cargo fmt --check`、无 `^AIGC:`）。
