# 流星语言 trait 方法泛型参数设计 v1

> 状态：实现中；适用版本 v1.03。目标是把 trait 方法自己的类型参数（`fn m<U: Bound>(&self, x: U): U`）打通到声明、impl、默认体、泛型约束分派与代码生成；trait 方法泛型参数不参与 trait object 虚表，因此带泛型方法的 trait 不满足对象安全（`LX0264`）。

## 1. 语法与语义

- trait 方法声明可带自己的类型参数：`trait Trait<T> { fn m<U: Bound>(&self, x: U): U; fn n<U>(&self, x: U): U { x } }`。
- impl 方法可提供同名同元数的方法：`impl Trait<i64> for X { fn m<U: Bound>(&self, x: U): U { ... } }`。
- 方法类型参数与 trait 类型参数独立组合：
  - 方法签名里可以同时出现 trait 参数 `T` 与方法参数 `U`（如 `fn pair<U>(&self, x: U): Pair<T, U>`）；
  - 泛型 trait 实例化时只替换 trait 参数 `T`，方法参数 `U` 保持为待推断参数；
  - 方法参数可带约束（`U: Display`、`U: Convert<T>` 等，`T` 按 trait 实例化后的实参替换）。
- 调用方式沿用现有泛型函数/泛型方法：从实参推断方法类型参数，没有 turbofish 语法；约束在调用点检查，不满足报 `LX0249`，无法推断报 `LX0250`。
- 默认方法体可带方法类型参数；impl 未提供时按具体目标类型单态化生成。
- 边界：
  - trait 方法的 `async` / `blocking` 由后续设计稿《流星语言 trait 异步方法设计 v1》（v1.04）补齐，本稿不涉及；
  - 不支持 trait object 上的泛型方法分派：trait 只要声明了泛型方法，`&dyn Trait` / `&mut dyn Trait` / 拥有式 `dyn Trait` / `Box<dyn Trait>` 均按对象安全报 `LX0264`；普通泛型约束 `T: Trait` 与具体类型静态分派仍支持；
  - 不支持方法类型参数带默认类型、显式 turbofish、高阶类型参数。

## 2. AST / parser / modnames

- `ast::FnSig` 增加 `generics: Vec<GenericParam>`（与 `FnDecl.generics` 同形）。
- parser 的 `trait_decl` 在方法名后解析 `self.generics()?`，写入 `FnSig.generics`；impl 方法由现有 `fn_decl` 解析，天然支持。
- `modnames::rewrite_fnsig` 需要同时把 trait 泛型参数与方法泛型参数放进作用域：重写方法泛型参数的 bounds（trait 引用）、参数/返回类型，并把方法泛型名加入函数体作用域，避免与方法体局部/模块类型冲突。
- `lower.rs` 的 trait 方法签名 lowering 透传 `FnSig.generics`（类型 lowering 不需要额外处理，签名里的泛型名由后续 sema/codegen 识别）。

## 3. sema

### 3.1 trait 声明与实例化

- `register_trait_shell` 原样保存带 `generics` 的 `FnSig`；`trait_defaults` 同样保存 `FnSig`。
- `ensure_trait_instance(base, key, ...)` 首次实例化泛型 trait 时，除替换参数/返回类型里的 trait 参数外，也要替换方法泛型参数 `bounds` 里的 trait 引用实参（如 `U: Convert<T>` 中的 `T`）；方法泛型参数名本身保留。
- trait 声明阶段对方法泛型 bounds 的校验：在 trait 签名循环里按“trait 泛型名 + 方法泛型名”解析每个方法的 `generics` bounds，提前报未知 trait / 实参个数错误（`LX0249` / `LX0238`）；`resolve_bounds` 需要支持额外可见泛型名（trait 参数）。

### 3.2 impl 签名校验（`check_one_trait_method_sig`）

- 去掉「trait 方法不支持自己的类型参数」的拒绝。
- 方法泛型参数个数必须一致：不一致报 `LX0257`（`类型参数个数不一致（trait 要求 N 个，impl 写了 M 个）`）。
- 按位置把 trait 方法泛型名映射到 impl 方法泛型名（允许命名不同），用映射后的类型比较参数/返回类型；比较时 impl 侧泛型作用域 = impl 方法泛型名 + impl 目标泛型名（`tgens`），trait 侧 = 映射后的方法泛型名 + `tgens`。
- 约束覆盖：解析 trait 方法泛型 bounds 与 impl 方法泛型 bounds，对每个位置、每个 trait 要求的约束键，impl 对应参数必须包含同一约束键；缺失报 `LX0257`（`第 N 个类型参数的约束不一致`）。impl 可额外加更严格约束。
- 缺少必需方法仍 `LX0256`；impl 多出方法仍 `LX0258`；接收者/参数/返回类型不一致仍 `LX0257`。

### 3.3 MethodInfo 与调用

- 具体 impl 提供的方法：现有 `MethodInfo` 已经带 `own_generics` / `bounds`，`user_method` 已实现方法泛型实参推断与 `check_generic_call`，保持不变。
- trait 默认方法回落：合成 `MethodInfo` 时从 `dsig.generics` 取 `own_generics`，`bounds = resolve_bounds(&dsig.generics, ...)`；参数/返回 lowering 的作用域包含方法泛型名 + 目标泛型名（`tgens`），并保留 trait 实例替换后的 AST。
- 泛型约束上的方法调用（`T: Trait`，`dyn_method_call` 之外）：
  - `bound_method_call` 构造 `MethodInfo` 时使用 `sig.generics` 的 `own_generics` 与 `bounds`；
  - lowering 参数/返回时把方法泛型名并入当前泛型作用域（`self.cur_generics` + own 名），使 `U` 落成 `Ty::Param("U")`；
  - 之后复用 `user_method` 的泛型调用推断/约束检查/替换逻辑。
- trait object 方法调用（`dyn_method_call`）不提供泛型方法分派：对象安全检查会在 `&dyn` 构造处报 `LX0264`；若仍走到调用，直接报同一诊断并返回 `Ty::Error`。

### 3.4 对象安全

- `check_dyn_trait` 遍历方法签名时，若 `sig.generics` 非空，报 `LX0264`：
  `trait `{tr}` 的方法 `{mname}` 不满足对象安全：泛型方法不能用于 trait object`，并把该 trait 标记为不通过。
- 泛型 trait 实例键（`Trait<i64>`）同样检查其实例化后的签名。

## 4. codegen

- trait 默认方法声明合成 `FnDecl` 时复制 `m.generics`（当前写死 `Vec::new()` 必须改），否则默认体单态化时方法泛型参数无法落入 `subst`。
- 具体目标（非泛型 impl 目标）的 trait 默认方法回落：
  - `ddecl.generics` 非空时，不插入 `methods`/`fallback_methods`，而是登记到 `generic_methods_plain[(key, dname)] = (self_cty, ddecl)`；若 trait 带泛型实参，同时登记 `generic_method_trait_args[(key, dname)] = [(trait_param, impl_arg_ast)]`，让 `instantiate_method_cty` 在单态化时把 trait 参数并入替换表。
  - `ddecl.generics` 为空保持现有回落路径不变。
- 泛型 impl 目标的 trait 默认方法回落已登记进 `generic_methods` + `generic_method_trait_args`，随 `ddecl.generics` 修复即可工作。
- 具体 impl 提供的泛型方法：现有 `generic_methods_plain` / `generic_methods` 路径已支持方法自身泛型参数推断与单态化；trait impl 方法复用同一路径，无需新增表。
- `instantiate_generic_method` 在推断方法自身泛型参数之前，先把 `generic_method_trait_args[(base_key/ty, name)]` 的 trait 实参并入 `map`（`instantiate_method_cty` 里的合并保留为兜底），保证签名同时含 trait 参数与方法参数时（如 `fn pair<U>(&self, x: U): Pair<T, U>`）推断不受未解析 `T` 干扰。
- dyn 虚表/`emit_dyn_tables` 不为泛型方法生成 shim：对象安全检查已阻止这类 trait 进入 dyn 路径；防御性地跳过 `!sig.generics.is_empty()` 的签名即可（若存在）。

## 5. 诊断

- `LX0257`：impl 方法泛型参数个数/约束与 trait 声明不一致，或既有参数/返回类型不一致。
- `LX0256` / `LX0258`：缺失必需方法 / 多出方法（沿用）。
- `LX0264`：trait 方法带泛型参数时不能作为 trait object（新增对象安全分支）。
- `LX0249` / `LX0250`：泛型方法约束不满足 / 无法从实参推断方法泛型参数（沿用 `check_generic_call` / `instantiate_with_own`）。
- `LX0238` / `LX0249`：方法泛型 bounds 里 trait 实参个数错 / 未知 trait（沿用）。

## 6. 验收锚点

- 正向：`tests/core/trait_method_generics.lx` + `crates/lx/tests/trait_method_generics.rs`：
  - trait 方法泛型声明与具体 impl 调用：`fn id<U>(&self, x: U): U`、`fn pair<U>(&self, x: U): Pair<T, U>`；
  - 默认泛型方法回落（具体目标与泛型 impl 目标各一例）；
  - 泛型约束分派：`fn use_t<C: Trait>(c: &C, x: i64): i64 { c.conv(x) }` 与带方法泛型参数的方法；
  - 方法泛型参数带约束 `U: Display` 且实参满足；
  - 泛型 trait + 方法泛型参数组合（`trait Convert<T> { fn wrap<U>(&self, x: U): Pair<T,U> }`）；
  - 模块内 trait 方法泛型与跨模块路径。
- 负向：
  - impl 少写/多写方法泛型参数 → `LX0257`；
  - impl 方法缺少 trait 要求的泛型约束 → `LX0257`；
  - 方法泛型约束不满足（如 `U: Display` 传入无 Display 类型）→ `LX0249`；
  - 带泛型方法的 trait 用作 `&dyn Trait` / `Box<dyn Trait>` → `LX0264`；
  - trait 方法泛型 bounds 未知 trait → `LX0249`。
- 文档：教程 12.4/12.5 增补；SPEC §4.3 第 12 条扩展 / 第 13 条新增与诊断表；设计稿本文件；`22.reference.md` 重生成；PROGRESS/README/TASKS 同步。
