# 流星语言 `dyn Trait` 设计（v1 · 借用胖指针第一批）

## 1. 目标与范围

第一批只解决「同一位置放不同类型」的运行时多态，语法与 Rust 对齐：

- 支持 `&dyn Trait`、`&mut dyn Trait`。
- 只支持**用户自定义 trait**；内建 trait（`Display`/`Eq`/`Ord`/`Hash`/`IntoIterator`）留到第二批。
- **不做**拥有式 `dyn Trait`、`Box<dyn Trait>`、关联类型绑定（`dyn Iterator<Item = i64>`）。
- 裸 `dyn Trait` 直接报 `LX0225`，提示改成 `&dyn Trait` 或 `&mut dyn Trait`。

## 2. 语法示例

```lx
trait Shape {
    fn name(&self): str
    fn area(&self): f64
}

struct Circle { r: f64 }
struct Rect { w: f64, h: f64 }

impl Shape for Circle {
    fn name(&self): str { "circle" }
    fn area(&self): f64 { 3.14159 * self.r * self.r }
}

impl Shape for Rect {
    fn name(&self): str { "rect" }
    fn area(&self): f64 { self.w * self.h }
}

fn show(s: &dyn Shape) {
    println(s.name())
    println(s.area())
}

fn main() {
    let c = Circle { r: 2.0 }
    let r = Rect { w: 3.0, h: 4.0 }
    show(&c)
    show(&r)
    let d: &dyn Shape = &c
    println(d.area())
}
```

可变方法：

```lx
trait Counter {
    fn inc(&mut self)
    fn get(&self): i64
}

struct Tally { n: i64 }
impl Counter for Tally {
    fn inc(&mut self) { self.n = self.n + 1 }
    fn get(&self): i64 { self.n }
}

fn bump(c: &mut dyn Counter) {
    c.inc()
}

fn main() {
    let mut t = Tally { n: 0 }
    bump(&mut t)
    let mc: &mut dyn Counter = &mut t
    mc.inc()
    println(mc.get())
}
```

继承与向上强转：

```lx
trait Named { fn name(&self): str }
trait Shape: Named { fn area(&self): f64 }

struct Circle { r: f64 }
impl Named for Circle { fn name(&self): str { "circle" } }
impl Shape for Circle { fn area(&self): f64 { self.r } }

fn print_name(n: &dyn Named) { println(n.name()) }

fn main() {
    let c = Circle { r: 2.0 }
    let s: &dyn Shape = &c
    print_name(s)
}
```

## 3. 语义与检查

### 3.1 对象安全（`LX0264`）

一个 trait 能作为 `dyn Trait` 的前提：

1. 每个方法的接收者都必须是 `&self` 或 `&mut self`（`self`/无接收者都不行）。
2. 方法参数与返回类型不能出现 `Self`。
3. trait 不能声明关联类型（第一批不支持关联类型绑定）。
4. 所有父 trait 也必须对象安全。

不满足时统一报 `LX0264`，消息里指出具体 trait 名与方法名/原因。

### 3.2 trait 名字校验（`LX0263`）

`dyn` 后面的 trait 必须已声明且是用户 trait：

- 未声明名字：`&dyn NoSuch`。
- 内建 trait：`&dyn Display`（第一批仅支持用户自定义 trait）。

### 3.3 强转规则

| 源 | 目标 | 条件 |
| --- | --- | --- |
| `&T` / `&mut T` | `&dyn Trait` | `T` 实现了 `Trait` |
| `&mut T` | `&mut dyn Trait` | `T` 实现了 `Trait` |
| `&dyn Trait` | `&mut dyn Trait` | 禁止（共享不能升可变） |
| `&dyn Child` / `&mut dyn Child` | `&dyn Parent` / `&mut dyn Parent` | `Parent` 是 `Child` 的祖先 |

强转位置覆盖 `let` 变量、函数/方法实参、返回值、结构体字段初始化与赋值，走同一条 `compatible` 规则。

### 3.4 方法调用

- 通过 `&dyn Trait` 可调用该 trait 及所有父 trait 声明的方法，默认方法同样可用。
- 多个父/子 trait 声明同名方法报 `LX0262`（第一批无消歧语法）。
- trait 及其父 trait 都未声明该方法报 `LX0246`。
- `&mut self` 方法只能通过 `&mut dyn Trait` 调用，对 `&dyn Trait` 调用报 `LX0204`。
- 方法签名参数按普通方法检查类型与命名参数，返回类型取签名（对象安全已保证无 `Self`）。

## 4. 代码生成

### 4.1 C 表示

```c
typedef struct lx_vtable_Shape lx_vtable_Shape;
typedef struct { void *data; const lx_vtable_Shape *vt; } lx_dyn_Shape;

struct lx_vtable_Shape {
    const lx_vtable_Named *super_Named;
    str (*name)(void *);
    f64 (*area)(void *);
};
```

- 胖指针按**值**传递（函数形参、返回值、结构体字段均为 `lx_dyn_Trait`）。
- 每个 trait 的 vtable 头部包含全部祖先 trait 的 vtable 指针（按 `trait_ancestors` 顺序），用于向上强转。
- 具体类型 + trait 生成静态 `static const lx_vtable_Trait lx_vt_Trait_<Type>` 实例，每个方法一个薄 shim：`static Ret lx_vt_shim_... (void *p, ...) { return Type_method((const Type*)p, ...); }`；`&mut self` 方法传 `Type *`，值 self 的方法解引用传值。
- 泛型 impl 目标（`impl<T: Shape> Shape for Wrap<T>`）在具体实例化类型（`Wrap__Circle`）上按单态化方法生成 shim 与 vtable。

### 4.2 调用与强转

- 方法调用统一走 `static inline` helper：`lx_dyn_call_Trait_method(lx_dyn_Trait d, params...) { return d.vt->method(d.data, params...); }`，实参只求值一次，避免多次求值临时值。
- `&T -> &dyn Trait`：`((lx_dyn_Trait){ .data = (void *)(x), .vt = &lx_vt_Trait_Type })`。
- `&dyn Child -> &dyn Parent`：`static inline` helper 从子 vtable 的 `super_Parent` 取祖先表。

### 4.3 发射顺序与 `--split`

1. 函数体生成阶段登记所有 `(trait, 具体类型)` vtable 对与强转。
2. typedef 之前固定点单态化所需泛型方法；先输出 `lx_dyn_<Trait>` 前置 typedef（仅依赖不完整 vtable 指针），再输出普通 struct typedef。
3. 普通 typedef 之后输出 `struct lx_vtable_<Trait>` 定义。
4. 方法原型之后输出 inline 调用/强转 helper、shim 与静态 vtable；函数体最后输出。
5. `--split` 下产物沿用现有头文件/多单元切分：inline helper 与静态 vtable 保持内部链接，方法 shim 调用的方法符号按现有 `vis()` 规则导出。

## 5. 边界与后续

- 第一批不做：拥有式 `dyn Trait`、`Box<dyn Trait>`、内建 trait object、关联类型绑定、trait 泛型参数、跨模块同名 trait 消歧（沿用现有 trait 名字注册口径）。
- 后续第二批可加入内建 trait object（先 `Display`/`Eq`）与关联类型绑定（`dyn Trait<Item = T>`）。


## 6. 第二批：内建 trait object 与关联类型绑定（v0.87）

### 6.1 内建 trait object

支持 `&dyn Display` / `&mut dyn Display`、`&dyn Eq`、`&dyn Hash`、`&dyn Ord`：

- `Display`：vtable 槽 `lx_str (*to_string)(void *)`，shim 按具体类型走 `display_of`（标量/`str`/`char`/`bool`/元组/用户 `impl Display`）；`println`、模板插值与 `.to_string()` 对 `&dyn Display` 可用。继承 `Display` 的用户 trait object 也可调用 `to_string()`（向上强转到 `Display` vtable 槽）。
- `Hash`：`u64 (*hash)(void *, u64)`，标量/`str`/用户 `impl Hash` 与直接 `.hash(seed)` 同口径；用户 trait 继承 `Hash` 时也可调用。
- `Eq`：`bool (*eq)(void *, lx_dyn_Eq)`；`d.eq(other)` 的参数类型是 `&dyn Eq`。shim 先比 `other.vt` 是否指向同具体类型的 Eq vtable——不同具体类型返回 `false`，相同类型再调用具体类型的 `impl Eq`（只有 `impl Ord` 时走 `lx_ord_* == 0`）。
- `Ord`：无方法 marker，仅允许构造 `&dyn Ord` 空 vtable（`_dummy`）；~~`IntoIterator` 仍不支持 trait object（`LX0263`）~~（v1.09 起已支持，见《流星语言 IntoIterator trait object 设计 v1》）。

内建 trait 不是用户 `TraitDecl`，codegen 不为它们收集 `trait_method_sigs`，由 `dyn_sigs_for` 按固定签名合成方法表。

### 6.2 关联类型绑定语法

类型语法支持 `&dyn Trait<Assoc = Ty, ...>` / `&mut dyn Trait<...>`（parser `Type::Dyn(Path, Vec<(String, Type)>)`）：

- 绑定必须覆盖 trait 自身与全部祖先 trait 声明的关联类型；有默认值（`type Out = i64;`）可省略，缺失必需绑定报 `LX0253`，未知关联类型、内建 trait 的绑定报 `LX0254`，同一关联类型重复绑定报 `LX0264`。
- 绑定类型须满足该关联类型的界限，不满足报 `LX0255`（复用 `check_assoc_bound_ty`）。
- 绑定规范化：补齐默认值后按关联类型名排序，`Ty::Dyn { trait_name, bindings }` / `CTy::DynRef(String, Vec<(String, CTy)>, bool)` 携带完整绑定。
- 对象安全允许方法签名出现 `Self::Assoc`（已知关联类型）；裸 `Self` 或未知 `Self::X` 仍报 `LX0264`；关联类型本身不再使 trait 不对象安全。
- 强转：`&T -> &dyn Trait<Assoc = Ty>` 时除 `satisfies(T, Trait)` 外，还要校验具体 impl 的关联类型绑定与目标绑定一致（不一致报 `LX0211`）；`&dyn Child<...>` 向祖先 `&dyn Parent<...>` 强转时按祖先关联类型名投影子绑定；两个 dyn 值之间的绑定须双向兼容。
- 方法调用：`dyn_method_call` 把绑定的关联类型注入 `cur_assoc`，`Self::Item` 在签名里按绑定具体类型落 C 类型。

### 6.3 codegen 绑定参数化

- dyn 身份键 `dyn_key_of(trait, bindings)`：无绑定等于 `sanitize(trait)`（与第一批符号完全兼容），有绑定时追加 `__<assoc>_<mangle_ty(ty)>`（绑定已排序）。
- `lx_dyn_<key>`、`lx_vtable_<key>`、`lx_vt_<key>_<mangle>`、`lx_dyn_call_<key>_<method>`、`lx_dyn_upcast_<child>_<parent>` 全部以 key 为身份；`dyn_meta: key -> (trait, bindings)` 记录 trait 名与绑定。
- 子 vtable 的 `super_<ancestor_key>` 按子绑定过滤到祖先关联类型得到；`&mut dyn Trait<Item = i64>` 与 `&dyn Trait<Item = i64>` 共享同一 vtable 实例。
- 新增 dyn key 的嵌套依赖边（`dyn_deps`）：trait 方法签名里的 `&dyn Other<...>` 先于本 trait vtable 结构体 typedef 输出。
- 发射顺序：vtable 静态实例先做前置声明，解决 `Eq` shim 引用 `lx_vt_Eq_<Type>` 的自引用顺序；`collect` 把 trait 元数据收集挪到函数签名收集之前，使函数参数里的默认绑定在首次 `cty_of` 时即可解析。


## 7. 第三批：内建 trait object 操作符与方法收口（v0.88）

第三批只补齐内建 trait object 已经在语义上代表“可比较”的运行时能力，不改变对象内存布局与 vtable 结构：

- `&dyn Eq`：`==` / `!=` 落成 `Eq::eq` 调用；跨具体类型返回 `false`（与显式 `e.eq(other)` 一致）。用户 trait 继承 `Eq` 时，操作符与 `eq` 先把接收者向上强转到 `Eq` vtable 再比较。
- `&dyn Ord`：新增 vtable 方法 `cmp(&self, other: &dyn Ord): Ordering`（vtable typedef 增加 `cmp` 槽，shim 调具体类型的三态比较）；`<` / `<=` / `>` / `>=` 落成 `cmp` 后按 `Ordering` 枚举标签判断；`Ord` 不自动蕴含 `Eq`，`&dyn Ord` 的 `==`/`!=` 仍须先转成 `&dyn Eq`（或让用户 trait 同时继承 `Eq`）。用户 trait 继承 `Ord` 时同样先向上强转到 `Ord` vtable。
- `Ord::cmp` 只比较同一具体类型（`other.vt` 必须与接收者槽位一致）；跨具体类型无法给出有意义的偏序，运行时 panic（消息含 `dyn Ord`），与 `Eq` 跨类型返回 `false` 的口径区分。
- 具体类型比较表达式：整数/`bool`/`char`/`f64` 用内建三态比较，`str` 走 `lx_str_cmp`，结构体/枚举走 `impl Ord` 生成的 `lx_ord_<T>`（仅有 `cmp` 方法时回退调用该方法）。
- trait 继承内建 `Eq`/`Ord` 的 `&dyn Child` 方法调用与操作符均通过现有 `lx_dyn_upcast_<child>_<Eq|Ord>` 向上强转，不引入新的 vtable 槽或诊断码。
