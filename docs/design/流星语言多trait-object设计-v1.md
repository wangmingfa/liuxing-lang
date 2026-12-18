# 流星语言多 trait object 设计（v1）

## 1. 目标与范围

在既有单 trait object（`&dyn Trait` / `&mut dyn Trait` / `dyn Trait` / `Box<dyn Trait>`）之上，
支持用 `+` 组合多个 trait 的交集 trait object：

- 借用：`&dyn A + B`、`&mut dyn A + B`
- 拥有式：`dyn A + B`、`Box<dyn A + B>`，以及与 `Vec<dyn A + B>` 等容器组合
- 每个 trait 可以带泛型实参和关联类型绑定：`&dyn Convert<i64> + Show`、
  `&dyn A<Item = i64> + B<Out = str>`
- 内建 trait object（`Display`/`Eq`/`Hash`/`Ord`/`IntoIterator`）可作为交集成员：
  `&dyn Display + Named`、`&dyn IntoIterator<Item = i64> + SizedLike`

本批不做：

- 多 trait object 的方法消歧语法（两个成员声明同名方法时，调用报 `LX0262`）；
- 跨 trait 的关联类型重名消歧（同名关联类型报 `LX0264`）；
- 对 `dyn A + B` 做显式 `as` 转换语法（沿用现有 `&T` 强转与向上强转路径）。

## 2. 语法

类型位置的 `dyn` 后跟一个或多个 trait 引用，用 `+` 连接：

```lx no-run
trait Named { fn name(&self): str }
trait Area { fn area(&self): f64 }

fn describe(x: &dyn Named + Area) {
    println(x.name())
    println(x.area())
}

fn main() {
    let c = Circle { r: 2.0 }
    describe(&c)
    let d: &dyn Named + Area = &c
    let m: &mut dyn Named + Area = &mut c
    let o: dyn Named + Area = Circle { r: 1.0 }
    let b: Box<dyn Named + Area> = Box::new(Circle { r: 1.0 })
}
```

语法细节：

- 每个成员沿用单 trait 的 `Trait` / `Trait<Args>` / `Trait<Assoc = Ty, ...>` 形态。
- `+` 只在 `dyn` 类型内部消费，不与类型位置的其他语法冲突；`trait B: A + C` 的父 trait 列表不变。
- 成员顺序不影响类型身份：`dyn A + B` 与 `dyn B + A` 是同一类型；重复列出的同一 trait 去重。
- 若成员 `B` 已被成员 `A` 蕴含（`A: B`，含内建父 trait），`dyn A + B` 规范化为 `dyn A`；
  同理 `dyn Display + Named` 中若 `Named: Display` 则规范化为 `dyn Named`。

## 3. 语义与检查

### 3.1 成员与规范化

1. 逐个解析成员 trait 引用（含泛型实参与关联类型绑定），沿用 `LX0263`（未知/不支持）、
   `LX0238`（泛型实参个数）、`LX0253`/`LX0254`（关联类型绑定缺失/未知）。
2. 成员去重、按 trait 键排序、消除被其他成员蕴含的冗余成员，得到规范成员集。
3. 规范化后只剩一个成员时，类型退化为普通单 trait object（不产生新 vtable 身份）。
4. 规范化后仍有两个及以上成员时，内部以「交集 trait 键」作为该 trait object 的身份：
   - 该身份没有自己的方法槽，方法调用沿成员及其祖先解析；
   - 该身份登记所有成员及其祖先为祖先集合，用于方法解析、强转与 vtable 头部指针。

### 3.2 对象安全（`LX0264`）

- 每个成员 trait（以及它们的父 trait）都必须满足既有对象安全规则；
  任一成员不对象安全时按既有 `LX0264` 报错（带具体 trait/方法名）。
- 成员 trait 的关联类型名不能在不同成员之间重名：同一关联类型名由两个不同 trait 声明时，
  报 `LX0264`（例如 `&dyn A<Item = i64> + B`，其中 `A` 与 `B` 都声明 `type Item;`）。
  同一 trait 在菱形继承里被重复看到不算冲突。

### 3.3 强转与兼容

| 源 | 目标 | 条件 |
| --- | --- | --- |
| `&T` / `&mut T` | `&dyn A + B` | `T` 实现了所有成员 trait；绑定与 impl 一致 |
| `&mut T` | `&mut dyn A + B` | 同上 |
| `&dyn A + B` / `&mut dyn A + B` | `&dyn A` / `&dyn B` / 成员祖先的 `&dyn C` | 目标是源成员或成员的祖先 |
| `&dyn A + B` | `&dyn A + C` | 源蕴含目标每个成员（含祖先） |
| `&dyn Child` | `&dyn A + B` | `Child` 蕴含目标每个成员（`Child: A + B`） |
| `&dyn A + B` | `&mut dyn A + B` | 禁止（共享不能升可变） |
| `T` / `Box<T>` | `dyn A + B` / `Box<dyn A + B>` | 与借用同口径，含隐式装箱 |

关联类型绑定兼容沿用既有规则：目标绑定必须由源绑定覆盖且类型兼容；同身份要求双向兼容。

### 3.4 方法调用

- 通过 `&dyn A + B` 可调用任一成员及其祖先声明的方法、默认方法与内建父 trait 方法
  （如 `to_string()`、`hash(seed)`、`eq(other)`、`cmp(other)`、`into_iter()`）。
- 同一方法名被两个不同成员/祖先声明时，调用报 `LX0262` 并列出声明它的 trait。
- 找不到方法报 `LX0246`；`&mut self` 方法只能经 `&mut dyn A + B` 或拥有式 `dyn A + B` 调用（`LX0204`）。
- 方法签名里的 `Self::Assoc` 按交集统一的关联类型绑定解析。

### 3.5 内建操作

- `&dyn A + B` 若蕴含 `Display`：可用于 `println`、模板插值与 `.to_string()`。
- 若蕴含 `Eq`/`Ord`：支持 `==`/`!=` 与 `<`/`<=`/`>`/`>=`（跨具体类型的语义与单 trait object 一致）。
- 若蕴含 `IntoIterator<Item = T>`：可用于 `for` 遍历。
- 若蕴含 `Hash`：支持 `.hash(seed)`。

## 4. 代码生成

沿用单 trait object 的胖指针布局 `{ void *data; const lx_vtable_<key> *vt; }`，
不改变既有单 trait object 的符号与内存布局：

- 交集身份生成 `lx_vtable_<join_key>`，其结构只包含所有成员/祖先 vtable 的 `super_<ancestor_key>`
  指针与 `drop` 槽，不重复声明方法槽（方法调用统一向上强转到声明 trait 的 vtable）。
- 具体类型到 `&dyn A + B` 的 vtable `lx_vt_<join_key>_<Type>` 的 `super_*` 指向各成员/祖先的
  具体 vtable（递归生成）。
- `&dyn A + B -> &dyn A`（及祖先）走既有 `lx_dyn_upcast_<join>_<target>`，从交集 vtable 取
  `super_<target>`。
- `&dyn Child -> &dyn A + B`、`&dyn A + B -> &dyn A + C` 等动态源到交集目标的转换生成
  `lx_dyn_upcast_<src>_<join>`：在 GC 堆上构造一份交集 vtable，把源 vtable 对应槽位填入
  `super_*` 并复制 `drop`（交集 vtable 没有方法槽，只需这些指针；GC 负责回收）。
- 拥有式 `dyn A + B` 复用同一 vtable 与 `lx_dyn_drop_<join_key>`；`&mut dyn A + B` 与
  `&dyn A + B` 共享 vtable 实例。
- 交集身份的身份键由规范化成员键排序拼接，sema 与 codegen 各自内部一致；C 符号由既有
  `sanitize` + 绑定后缀规则派生。

## 5. 兼容与边界

- 既有单 trait object 的类型、vtable 布局、符号名与诊断保持不变。
- 泛型 trait 成员在具体实参下工作；在泛型函数体里以含类型参数的成员实例化时，沿用单 trait
  object 的既有口径（调用点实参推断与显式标注）。
- 交集 vtable 不新增方法槽，因此不会因成员方法同名而生成重复 C 槽；冲突只在调用点诊断。
- 后续若引入方法消歧语法（如 `A::m(x)`）或关联类型重名消歧，可在此交集身份上扩展，
  无需改变胖指针布局。

## 6. 测试与文档

- 单元/集成测试：`crates/lx/tests/multi_dyn_trait.rs` 覆盖语法、方法调用、歧义诊断、
  对象安全、关联类型冲突、强转（含 `&dyn Child -> &dyn A + B` 与交集之间）、owned/Box、
  内建 trait 组合、async 方法与 `IntoIterator`。
- 回归：`tests/core/multi_dyn_trait.lx`。
- 示例：`examples/types/multi_dyn_trait.lx`。
- 文档：教程 `docs/tutorial/12.traits.md` §12.5、`docs/design/SPEC-CORE.md` §4.3 第 10 条
  （v1.10）、`docs/tutorial/22.reference.md`（如参考页列出相关诊断则重生成）、`PROGRESS.md`、
  `README.md` 已知限制同步。
