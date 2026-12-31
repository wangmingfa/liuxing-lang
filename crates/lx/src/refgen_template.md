# 22 · 完整参考手册（Reference）

本页是 Liuxing 的**单页速查手册**：语法、内置 API、诊断码、CLI、属性与环境变量一页查全。

> **本页由生成器维护**：API 表（`lx reference` 从 `core/*.lx` 与 `sema.rs` 自动抽取）与静态正文
> （本模板）合并生成 `docs/tutorial/22.reference.md`。**不要直接编辑生成的 `.md`**——
> 改 API 就改 `core/*.lx` / `refgen.rs` 的描述表，改正文就改 `refgen_template.md`，然后重跑：
>
> ```sh
> ./target/debug/lx reference -o docs/tutorial/22.reference.md
> ./target/debug/lx reference --check        # 门禁：确认文档与源码一致
> ```
>
> 语法块多为纯示意，标了 `lx no-run`；要逐句学见 [官方教程](00.index.md)，权威规范见
> [SPEC-CORE.md](../design/SPEC-CORE.md)（§17 是诊断码表），设计决议见 [DESIGN.md](../design/DESIGN.md)。

## 目录

- [22.1 语法速查](#221-语法速查)
- [22.2 类型](#222-类型)
- [22.3 内置全局函数](#223-内置全局函数)
- [22.4 内置类型方法](#224-内置类型方法)
- [22.5 标准库方法（core）](#225-标准库方法core)
- [22.6 Option / Result](#226-option--result)
- [22.7 诊断码表](#227-诊断码表)
- [22.8 CLI 命令与选项](#228-cli-命令与选项)
- [22.9 属性（Attribute）](#229-属性attribute)
- [22.10 环境变量](#2210-环境变量)
- [22.11 退出码](#2211-退出码)
- [22.12 生成器自检](#2212-生成器自检)

---

## 22.1 语法速查

只列常用、当前可用的写法；更多见 [21.appendix.md](21.appendix.md)。

### 字面量与注释

```lx no-run
42                 // i32
1_000_000          // 下划线分组
42i64 9usize       // 后缀指定类型
0xFF 0o17 0b1010   // 十六/八/二进制
3.14 1e-3 2.5f32   // 浮点
true false         // bool
'A' '\n'           // char，1 字节
"hello\n"          // 普通字符串，支持转义
`hi ${name}`       // 模板字符串，支持插值
/\d+/g             // 正则字面量（表达式起始位置；i/m/s/g 标志）
d`
    <html>
`                  // 编译期 dedent 模板
// 行注释        /* 块注释 */
```

### 声明

```lx no-run
let x = 1
let mut n = 0
let v: Vec<i32> = Vec::new()
let (q, r) = divmod(17, 5)      // 解构元组
const VERSION: str = LX_PKG_VERSION  // 编译期内置常量：当前包 lx.toml 的 [package] version（入口包可用 -D PKG_VERSION=v1.2.3 覆盖）
const APP_NAME: str = LX_APP_NAME    // 自定义编译期变量：lx.toml [consts] / [consts.<os>] / -D / LX_DEFINE_APP_NAME 注入（另有 LX_PKG_NAME）
const OS: str = LX_OS                // 编译期内置常量：目标系统 macos / windows / linux（另有 LX_ARCH / LX_TARGET）

fn add(a: i32, b: i32): i32 { a + b }
fn log(msg: str) { println(msg) }
async fn work() { ... }          // 异步函数
blocking fn io() { ... }         // 阻塞函数（async 里须走 spawn_blocking）
type EventCb = fn(i32): bool     // 函数类型别名（类型位置直接展开成 fn(...)）
type Text[T] = Widget[T]   // 泛型名义类型别名（实参替换进目标，Text<str> = Widget<str>）

struct Point { x: f64, y: f64 }
copy struct Pair { a: i32, b: i32 }

#[derive(Eq, Ord, Display, Json, Hot)]   // 为具名 struct/enum 展开等价的 impl
struct Tag { name: str, id: i32 }

enum Shape { Circle(f64), Rect(f64, f64), Empty }

trait Measurable { fn measure(&self): f64 }

impl Point {
    fn new(x: f64, y: f64): Point { Point { x: x, y: y } }
    fn norm2(&self): f64 { self.x * self.x + self.y * self.y }
}
impl Display for Point { fn to_string(&self): str { "point" } }
```

### 语句与表达式

```lx no-run
// 语句：换行分隔，分号可选；块末无分号表达式是块值
b = 3
b += 1
return expr
break
continue
defer println("cleanup")        // 块退出时执行（后登记先执行）
errdefer rollback()              // 只在 ? 早退 / panic 展开时执行

while cond { ... }
loop { ... }
for i in 0..n { ... }            // 左闭右开
for i in 0..=n { ... }           // 左闭右闭
for x in collection { ... }

if cond { a } else { b }         // if 是表达式
match value {
    Pattern => expr,
    Variant(Inner(..)) => expr,
    Name { f, g: 0, .. } => expr,
    _ => expr,
}

1 + 2 * 3
a == b && c || !d
&x  &mut x  *r                   // 借用 / 可变借用 / 解引用
x as i64                         // 类型转换
arr[i]  arr[lo..hi]  p.x
f(a, b)  p.method()  Type::new()
Some(x)  None
[1, 2, 3]  [0; 4]               // 数组字面量 / 重复
(x: i32) => x + 1               // 闭包
```

### 字符串与集合

```lx no-run
s.len()  s.is_empty()
s + t                            // 拼接
s[lo..hi]  s[i]                  // 切片 / 单字节（只读）
let mut v: Vec<i32> = Vec::new()
v.push(1); v.pop()               // pop -> i32?
v[0] = 9
for x in v { ... }               // 遍历 v（不消费，之后仍可用）
for k, v in m { ... }            // Map：键、值（等价 for (k, v) in m.pairs()）
for x in &v[..] { ... }          // 借用遍历
let sl = &a[1..4]
sl.fill(9); sl.swap(0, 2)        // 仅 &mut [T]
```

---

## 22.2 类型

```text
i32 i64 usize u32 f64 f32 bool char str
[T; N]          定长数组
&[T] / &mut [T] 切片
Vec<T>          可增长向量
Map<K, V>       哈希映射
Set<T>          集合
(T1, T2)        元组，按位置取 .0 / .1
& T / &mut T    只读 / 可变借用
fn(T): R        函数/闭包类型
fn mut(...): R  会修改捕获环境的闭包类型
type Cb = fn(T): R   函数类型别名；泛型名义别名 `type Name[T] = Target[T]`（不挂方法/不能 impl/不能直接构造）
Type<T>         泛型实例
T?              可选值类型（str?；Vec<T?> 表示元素可选；&T? 是 &(T?)，可选引用写 (&T)?）
Iter<T>         惰性迭代器
Future<T>       异步计算（.await 取结果）
ThreadHandle / TaskHandle / TaskGroup
```

---

## 22.3 内置全局函数

编译器内建、无需 import、无需接收者的全局函数。

{{BUILTIN_GLOBALS}}

`print` 不换行、`println` 末尾换行；`str` 按长度输出，`bool` 打 `true`/`false`。
不支持裸 `unwrap` / `unwrap_err`（LX0250）；只提供 `unwrap_or` / `expect` 这类安全方法。

其中 `spawn_thread { … }`、`spawn_blocking <expr>`、`task_group { … }`、`spawn <expr>`
是**并发语法构造**（不是普通函数），分别用于起 OS 线程、提交阻塞池、建立结构化并发作用域、
在组内派生任务；句柄一律绑定后 `.await` 取结果。详见 [19.concurrency.md](19.concurrency.md)。

---

## 22.4 内置类型方法

定义在标量、str、Vec、Map、Set 与迭代器等类型上的原语方法。core 标准库在此基础上补充了
算法层方法（见 22.5）；同名时用户/标准库实现覆盖内建。

{{BUILTIN_METHODS}}

---

## 22.5 标准库方法（core）

以下由 `lx reference` 从 `core/*.lx` 的 `impl` 块**自动抽取**，签名与说明均来自源码。
`core` 是编译器预置模块，无需 import；标注 `&self` / `&mut self` 的方法是最常见的接收者形式。

{{CORE_API}}

---

## 22.6 可选值（`T?`）与 `raise` / `or`

```lx no-run
Some(x)  None
opt.unwrap_or(0)
opt.unwrap_or_else(() => 0)
opt.is_some()  opt.is_none()
opt or 0             // 空值兜底（惰性表达式或块）
opt or { return None }

fn load(): i64 raise str { raise "bad" }
let v = load() or 0                         // 失败时就地兜底
let w = load() or { println(e); -1 }        // 兜底块可读错误值 e
// fn pass(): i64 raise str { load() }      // 自动上抛：把 load() 直接作为尾表达式

let x = opt?       // `?` 只在返回 T? 的函数里传播可选值
```

不支持裸 `unwrap` / `unwrap_err`，会报 LX0250；`raise e` 抛出任意类型错误值，
`T raise E` 表示成功得 `T`、失败带出 `E`。

`core/option.lx` 提供组合子（按值消费接收者，与 Rust 同名同语义）：
`T?` 有 `map` / `map_or` / `map_or_else` / `and_then` / `or_else` / `filter` /
`is_some_and` / `is_none_or` / `flatten`。
`flatten` 由编译器内建提供，要求 `(T?)?`，否则报 LX0211。

```lx no-run
fn some(): i64? { 3 }
fn none(): i64? { None }
fn inc(x: i64): i64? { x + 1 }

fn main() {
    println(some().map((x) => x + 1).unwrap_or(0))
    println(none().and_then(inc).unwrap_or(0))
    println(some().filter((x) => *x > 2).unwrap_or(0))
    println(none().or_else(() => 8i64).unwrap_or(0))
    let nested: (i64?)? = Some(Some(7))
    println(nested.flatten().unwrap_or(0))
}
```

闭包的返回类型暂不参与方法自带泛型参数的反推：当回调返回枚举字面量时，
请给字面量加数值后缀（如 `8i64`）或改用带返回类型标注的具名函数。

---

## 22.7 诊断码表

分三组：`LX` 通用前端诊断、`E` 资源/借用/async 与并发诊断、`W` 告警（不阻断编译）。
本表由 `lx reference` **自动抽取**：LX 语义码取自 [SPEC-CORE.md §17](../design/SPEC-CORE.md)
的码表（含章节），LX 模块码与 E/W 系列取自 [21.appendix.md §21.9](21.appendix.md)。
新增码只要写进这两处权威文档，重跑生成器即同步到本页。

{{DIAGNOSTICS}}

---

## 22.8 CLI 命令与选项

下表由 `lx reference` 从 `main.rs` 的 `USAGE` 常量**自动抽取**（即 `lx --help` 的同一份文案），
新增/改动命令或参数、改了帮助文案，重跑生成器即同步，无需手抄。

{{CLI}}

---

## 22.9 属性（Attribute）

目前支持的属性：测试属性只写在函数前且不带参数；`#[derive(...)]` 写在 `struct` / `enum` 前，带 trait 列表；`#[export(symbol = "...")]` 写在顶层函数前导出精确 C 符号。

| 属性 | 用途 | 约束 |
| --- | --- | --- |
| `#[test]` | 标记测试函数 | 无参数、无返回类型/泛型/async；`main` 不能标 |
| `#[should_panic]` | 期待该测试发生 panic | 只能用在 `#[test]` 函数上 |
| `#[snapshot]` | 快照测试（配 `--update` 生成快照） | 只能用在 `#[test]` 函数上 |
| `#[ignore]` | 默认跳过该测试 | 只能用在 `#[test]` 函数上 |
| `#[derive(Eq, Ord, Display, Hash, Json, Hot)]` | 为具名 `struct` / `enum` 展开等价的 `impl` | 非泛型、具名字段（`LX0311`）；`Ord` 仅 `struct`（`LX0249`）；`Eq` 字段限标量或已实现 `Eq`/`Ord` 的具名类型（`LX0244`）；`Json` 支持 bool/整数/浮点/str/Json/Option/Vec 及已派生 Json 的具名类型；`Hot` 生成 lx::hot 快照编解码方法（支持标量含 char/元组/Option/Vec（Vec<u8> 走 TAG_BYTES 原生字节）/Set/Map/ResourceId/嵌套具名类型与枚举）并实现 `lx::hot::HotState`；只能用在类型前（`LX0281`） |
| `#[export(symbol = "...")]` | 把顶层函数导出为精确 C 符号（共享库/热模块入口） | 只能用在顶层非 `extern` 函数（`LX0320`）；不支持泛型与 `raise`；签名限标量/`bool`/`char`/`Ptr<T>` 与指向它们的引用；`symbol` 须为合法 C 标识符且不能与 `lx_<函数名>` 生成符号同名 |

其它写法会报 LX0280（未知属性）/ LX0281（用错位置）/ LX0282（不支持参数）/ LX0310（`#[derive(...)]` 列表未知、重复、为空或缺括号）/ LX0311（泛型或元组结构体不支持 derive）/ LX0320（`#[export(...)]` 用法或签名不合法）。

`#[derive(Display)]` 的默认格式：具名 struct 为 `Point { x: 1, y: a }`（零字段为 `Point`），枚举为 `Event::Num(3)`、`Event::Move { dx: 4, dy: 5 }`（零字段变体为 `Event::Ping`）；`Ord` 按字段声明顺序比较；合成 `impl` 不出现在 `lx doc` 手册里。

---

## 22.10 环境变量

与 22.8 同源，从 `main.rs` 的 `USAGE` 常量**自动抽取**（仅列帮助文案里声明的常用变量）。
更多 GC 调试变量详见 [18.runtime.md](18.runtime.md) 与 [DESIGN §19–20](../design/DESIGN.md)。

{{ENV_VARS}}

---

## 22.11 退出码

同样取自 `USAGE` 的「退出码」段（这一节以前手抄版整段缺失）。

{{EXIT_CODES}}

---

## 22.12 生成器自检

生成器的内建描述表会与 `sema.rs` 的内建方法分支交叉核对。若发现描述表里的名字已不在
编译器中（改名/移除），会在这里列出，提醒同步 `refgen.rs`：

{{DRIFT}}

> 上方的 `lx reference --check` 门禁在文档与源码不一致时返回非零退出码。若此节列出条目，
> 请核对 `sema.rs` 后更新 `refgen.rs` 的描述表并重跑生成。
