# 流星语言拥有式 trait object 设计（v1 · `dyn Trait` 与 `Box<dyn Trait>`）

## 1. 目标与范围

前两批只支持借用胖指针 `&dyn Trait` / `&mut dyn Trait`，裸 `dyn Trait` 报 `LX0225`。
本批补齐拥有式 trait object：

- 裸 `dyn Trait`（含 `dyn Trait<Assoc = Ty>`）作为**拥有式** trait object 类型。
- 内建泛型堆盒 `Box<T>` 与构造入口 `Box::new(x)`；`Box<dyn Trait>` 与裸 `dyn Trait`
  视为**同一拥有式 trait object 类型**（`Box<dyn Trait>` 是显式写法，`dyn Trait` 是简写），
  运行时布局与 vtable 完全一致。
- 拥有式转换：具体值 `T`（`T: Trait`）或 `Box<T>` → `dyn Trait`；`dyn Child` → `dyn Parent`
  向上强转；`Box<T>` 具体类型在类型系统中可传递，`Box<dyn Trait>` 与 `dyn Trait` 等价。
- 借用与调用：`&owning_dyn` / `&mut owning_dyn` 借出 `&dyn Trait` / `&mut dyn Trait`；
  拥有式 trait object 可直接调用 trait 方法（`&self`/`&mut self`，`&mut self` 要求
  绑定可变或临时值）；`println`/`Display`、`Hash`、`Eq`、`Ord` 操作符沿用内建 trait
  object 口径。
- 生命周期：拥有式 trait object 离开作用域时按 vtable 的 `drop` 槽析构堆上具体值
  （用户 `drop`/`close` 与字段析构），内存由 GC 回收；`Box<T>` 同理析构 `T`。

本批不做：trait 泛型参数、`IntoIterator` trait object、`&dyn A + B` 多 trait object；
`Box<T>` 的显式 `*b` 解引用/字段投影（仅支持 `Box<dyn Trait>` 的 trait 方法与借用；
`Box<T>` 具体类型可构造、传递、移动、析构，但暂不提供字段/解引用语法）；全局变量
持有拥有式 trait object（沿用全局禁止 `dyn` 的口径，避免全局根/析构顺序问题）。

## 2. 语法与类型

```lx
trait Shape { fn area(&self): f64 }
struct Circle { r: f64 }
impl Shape for Circle { fn area(&self): f64 { 3.14 * self.r * self.r } }

fn main() {
    // 显式 Box::new，再装箱为拥有式 trait object
    let a: Box<dyn Shape> = Box::new(Circle { r: 2.0 })
    let b: dyn Shape = Box::new(Circle { r: 1.0 })
    // 直接由具体值装箱
    let c: dyn Shape = Circle { r: 3.0 }
    // Box<T> 具体类型先绑定再转
    let boxed: Box<Circle> = Box::new(Circle { r: 4.0 })
    let d: dyn Shape = boxed
    // 借用拥有式对象
    let r: &dyn Shape = &d
    println(a.area())
    println(r.area())
}
```

类型口径：

- `Box<T>`：`Ty::Named { name: "Box", args: [T] }`；`Box<dyn Trait>` 在语义降级时
  归一化为拥有式 `Ty::Dyn { trait_name, bindings }`，因此 `Box<dyn Trait>` 与
  `dyn Trait` 是同一类型，`&Box<dyn Trait>` 与 `&dyn Trait` 同型。
- `Box<T>` 的 `T` 必须是拥有值：拒绝嵌套 `Box`、引用、切片、数组、函数类型（后续可放开）；`Box<dyn Trait>` 归一化为拥有式 `Ty::Dyn`，不算嵌套。
- 裸 `dyn Trait` 降级为 `Ty::Dyn`（不再报 `LX0225`），对象安全/名字/关联类型绑定检查
  沿用 `dyn_refs` 与 `check_dyn_trait`。
- `Box::new(x)`：返回 `Box<T>`（`T` 为 `x` 的类型）；若 `x` 是 `dyn`/`Box` 报
  `LX0211`。`Box::new` 实参按普通值消费（非 Copy 值移动）。
- 兼容规则（`compatible`）：
  - `Box<T>` → `dyn Trait`：要求 `T` 满足 `dyn_inner_compatible`；
  - 具体值 `T`（非引用/非 `dyn`）→ `dyn Trait`：要求 `dyn_inner_compatible`；
  - `dyn Child` → `dyn Parent`（含关联类型绑定投影）沿用现有 `Ty::Dyn`/`Ty::Dyn` 规则。

## 3. 内存模型与代码生成

### 3.1 C 表示

- 拥有式 trait object `CTy::DynOwned(tr, bindings)`：C 类型与借用胖指针相同
  `lx_dyn_<key>`（`{ void *data; const lx_vtable_<key> *vt; }`），但语义上拥有 `data`。
  它作为 GC 根（`root_scan`/`holds_ptr` 为真），`needs_release` 恒为真。
- 具体 `Box<T>` `CTy::Box(CTy)`：C 表示为 `T *`（GC 堆对象），mangle 为
  `bx<mangle(T)>`；`root_scan`/`holds_ptr` 为真，`needs_release` 跟随 `T`。
- 装箱分配走 `lx_gc_new(sizeof(T))`（当前作用域 keep + GC 对象注册），GC 扫描胖指针
  的 `data` 指针时自动保活堆上具体值，并扫描其内部指针字段。

### 3.2 vtable `drop` 槽

`lx_vtable_<key>` 在 `super_*` 之后固定新增：

```c
void (*drop)(void *_p, lx_cleanup_report *_r);
```

每个 `(dyn key, 具体类型)` 的静态 vtable 初始化 `.drop = lx_vt_drop_<mangle(T)>`；
`lx_vt_drop_<mangle(T)>` 按具体类型 `T` 的析构（用户 `drop`/`close` 与字段析构）生成，
参数 `_p` 指向堆上的 `T`。为了在 `emit_dyn_tables` 里可调用后置的 `lx_drop_<Type>`，
drop glue 的原型提前到 `emit_dyn_tables` 之前发射。

另生成 inline 辅助：

```c
static inline void lx_dyn_drop_<key>(lx_dyn_<key> *_d, lx_cleanup_report *_r) {
    if (_d->vt) _d->vt->drop(_d->data, _r);
}
```

`emit_drop_of` 对 `CTy::DynOwned` 调 `lx_dyn_drop_<key>(&base, rep)`；对
`CTy::Box(inner)` 在 `needs_release(inner)` 时对 `(*base)` 递归析构。移动后的值按现有
moved 跳过逻辑不重复析构。

### 3.3 装箱与强转

- `Box::new(x)`：`__extension__ ({ T *_bx = (T*)lx_gc_new(sizeof(T)); *_bx = (x); _bx; })`，
  类型 `CTy::Box(T)`。
- `Box<T>` → `dyn Trait`：复用盒指针，
  `((lx_dyn_<key>){ .data = (void *)(box_ptr), .vt = &lx_vt_<key>_<mangle(T)> })`。
- 具体值 `T` → `dyn Trait`：分配 GC 单元并把值写入，
  `((lx_dyn_<key>){ .data = bx, .vt = &lx_vt_<key>_<mangle(T)> })`。
- `dyn Child` → `dyn Parent`：复用现有 `lx_dyn_upcast_<child>_<parent>`（值进值出），
  拥有权随胖指针转移。
- `&owning_dyn` / `&mut owning_dyn`：直接复用胖指针值（类型变 `CTy::DynRef`，不取地址）。
- `&Box<T>` / `&mut Box<T>` → `&dyn Trait` / `&mut dyn Trait`：解引用一层取盒指针 `*(&box)` 作为 `data`，vtable 按 `T` 生成。

### 3.4 方法调用与内建 trait object

- `call_field` 同时识别 `CTy::DynRef` 与 `CTy::DynOwned`，都按 `lx_dyn_call_<key>_<m>`
  调用（胖指针值传递）。
- 内建 trait object（`Display`/`Hash`/`Eq`/`Ord`）的显示、哈希、比较、操作符分支把
  `CTy::DynOwned` 与 `CTy::DynRef` 同等处理。
- `dyn_method_call`：拥有式 `recv = Ty::Dyn` 时 `recv_mut` 视为可变占位，`&mut self`
  的不可变绑定由 `user_method` 的 `borrow(base, true)` 统一报可变性诊断。

### 3.5 发射顺序

1. `emit_dyn_tables` 之前先发射 `lx_drop_<Type>` 原型（原定义位置不变）。
2. `emit_dyn_tables` 内：先发射各具体类型的 `lx_vt_drop_<m>` 定义与
   `lx_dyn_drop_<key>` helper，再发射 vtable 结构体、静态 vtable 与 upcast helper。
3. 其余 typedef/函数体顺序不变。

## 4. 边界与后续

- `Box<T>` 具体类型暂不支持字段访问/`*b` 解引用与 `Box<T>` 方法自动解引用；后续可
  在 `call_field`/`expr` 层补自动解引用。
- 不支持 `Box<dyn Trait>` 与 `dyn Trait` 的显式类型转换语法以外的反向拆箱（`dyn` 无法
  静态还原具体类型）。
- `Vec<dyn Trait>` 等容器按现有元素析构/GC 根扫描规则工作（元素类型 `CTy::DynOwned`
  参与 `emit_drop_of`），但跨模块/跨泛型的复杂嵌套仍在后续验证。
- 拥有式 trait object 仍禁止作全局变量类型（沿用 `global_ty_invalid`）。
- 后续批次：trait 泛型参数、`IntoIterator` trait object、`&dyn A + B` 多 trait object。

## 5. 验收锚点

- `tests/core/dyn_owned.lx` + `crates/lx/tests/dyn_owned.rs`：
  - `Box::new` 装箱、`Box<dyn Trait>`/`dyn Trait` 互转与直接值装箱；
  - `dyn Trait` 方法调用（`&self`/`&mut self`）、`&owning_dyn` 借出后传入 `&dyn Trait` 参数；
  - `dyn Child` → `dyn Parent` 向上强转、关联类型绑定 `dyn Seq<Item = i64>`；
  - `Display`/`Hash`/`Eq`/`Ord` 内建 trait object 拥有式形式（`println(d)`、`d == e` 等）；
  - 用户 `drop`/`close` 在拥有式对象离开作用域时被调用（计数/输出验证一次）；
  - `Vec<dyn Trait>` 元素遍历与析构；
  - 负向：`Box::new(dyn)` / `Box<Box<T>>` 报 `LX0211`；`Box::new` 参数个数错误 `LX0210`。
- `examples/types/dyn_owned.lx` 可 `lx run` 演示。
- 六条门禁全绿；SPEC §4.3 增补条目、教程 12.5 增补小节、`22.reference.md` 重生成、
  PROGRESS/README/TASKS 同步。
