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
- [22.11 生成器自检](#2211-生成器自检)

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

fn add(a: i32, b: i32): i32 { a + b }
fn log(msg: str) { println(msg) }
async fn work() { ... }          // 异步函数
blocking fn io() { ... }         // 阻塞函数（async 里须走 spawn_blocking）

struct Point { x: f64, y: f64 }
copy struct Pair { a: i32, b: i32 }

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
Option::Some(x)  Result::Ok(x)
[1, 2, 3]  [0; 4]               // 数组字面量 / 重复
(x: i32) => x + 1               // 闭包
```

### 字符串与集合

```lx no-run
s.len()  s.is_empty()
s + t                            // 拼接
s[lo..hi]  s[i]                  // 切片 / 单字节（只读）
let mut v: Vec<i32> = Vec::new()
v.push(1); v.pop()               // pop -> Option<i32>
v[0] = 9
for x in v { ... }               // 消费 v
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
Type<T>         泛型实例
Option<T> / Result<T, E>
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

## 22.6 Option / Result

```lx no-run
Option::Some(x)
Option::None
opt.unwrap_or(0)
opt.unwrap_or_else(() => 0)
opt.expect("message")
opt.is_some()  opt.is_none()
opt.ok_or("err")  opt.ok_or_else(() => "err")

Result::Ok(x)  Result::Err(e)
r.is_ok()  r.is_err()
r.unwrap_or(0)  r.unwrap_or_else(() => 0)
r.expect("message")
r.ok()  r.err()

let x = opt?       // 在返回 Option 的函数里传播
let y = res?       // 在返回 Result 的函数里传播
```

不支持裸 `unwrap` / `unwrap_err`，会报 LX0250。

---

## 22.7 诊断码表

分三组：`LX` 通用前端诊断、`E` 资源/借用/async 与并发诊断、`W` 告警（不阻断编译）。
完整权威表见 [SPEC-CORE.md §17](../design/SPEC-CORE.md) 与 [21.appendix.md §21.9](21.appendix.md)。

### LX 系列（常用）

```text
LX0201  使用已移动的值
LX0204  &mut 目标不可变
LX0205  copy 类型含不可复制字段
LX0210  内建方法参数个数不对
LX0211  内建方法参数类型不对
LX0216  重复/冲突可变借用
LX0217  借用期间访问
LX0231  重复定义
LX0235  不支持的 as 转换
LX0237  match 没有覆盖所有变体
LX0241  模式形状/类型与值不符
LX0249  引用了上文块的名字（文档检查时跳过）
LX0250  当前版本不支持
LX0251  当前版本不支持
LX0260  不支持 len(x)，改用 x.len()
LX0270  模块文件不存在
LX0271  模块引用循环 / 嵌套超过 32 层
LX0272  use 引用的名字不存在
LX0274  mod NAME; 已删除，改用 use @NAME::… 
LX0275  标识符含 __（留给模块 mangle）
LX0276  模块既有内联定义又有同名文件
LX0277  访问了别的模块的私有项（需要 pub）
LX0278  lx.toml 读不了或写错了
LX0279  本地模块名与依赖别名冲突
LX0280  未知属性
LX0281  属性只能用在函数上
LX0282  属性带参数（暂不支持）
LX0283  #[test] 函数不能有参数
LX0284  #[test] 函数不能有返回类型/泛型/async
LX0285  main 不能标 #[test]
LX0286  await 只能用于句柄或 async fn 的 Future
LX0287  TaskHandle 只支持 cancel()
LX0288  #[should_panic] 只能用在 #[test] 上
LX0289  #[snapshot] 只能用在 #[test] 上
LX0290  直接引用了间接依赖
LX0291  依赖成环或嵌套超过 16 层
LX0292  依赖版本不满足 version 要求
LX0293  lx.lock 与当前依赖不一致
LX0294  清单声明与磁盘不符
```

### E 系列（资源 / 借用 / async 与并发）

```text
E0210  drop 内不得 spawn 新任务
E0211  drop 内不得调用自身的 close()
E0212  drop 内不得手动调用字段的 drop()
E0213  drop 不得返回业务值或向外传播错误
E0214  drop 不能标 blocking，drop 内也不得调 blocking fn
E0301  使用了已 move 的字段
E0302  drop 内从 self 派生的借用不得逃逸
E0401  Future 作为容器元素类型
E0402  async fn 直接递归
E0403  Future 被当普通值使用（多半缺 .await）
E0404  .await 只在 async 上下文合法
E0405  .await() 不是方法，调用括号非法
E0406  局部借用跨越挂起点
E0407  self 字段借用跨越挂起点
E0408  挂起点只能切在任务体顶层语句上
E0409  spawn_thread / spawn_blocking 任务体不支持真挂起
E0410  spawn 只能写在 task_group 块内
E0411  裸语句 / let _ = spawn 丢弃句柄
E0501  类型不是 share，不能跨线程共享
E0502  spawn 捕获的外层局部量不是 share
E0503  spawn_thread 块体捕获的每个外层局部量必须 share
E0504  任务结果类型也要 share
E0520  async 上下文直接调用 blocking fn（应走 spawn_blocking）
```

### W 系列（告警，不阻断）

```text
W0101  类型声明了 close()（自动是 MustClose），但值离开作用域前没有 close()
W0110  drop 内调用黑名单函数（sleep/read/write/connect/...，按函数名近似匹配）
W0111  被捕获的绑定提升到托管堆，失去确定性析构
```

---

## 22.8 CLI 命令与选项

```text
lx check <文件>... [--dump-ast] [--syntax-only] [--verify-output]
      只做词法/语法/语义检查；文件可为 .lx 或 .md（抽取 lx 代码块）
lx build [<文件.lx>] [-o <可执行>] [--emit-c [<.c>]] [--split] [--locked] [--bin <名字>]
      生成可执行文件；不给文件按 lx.toml 的 [[bin]] 选入口
lx run   [<文件>...] [--split] [--bin <名字>]
      生成 C99 → cc 编译到临时目录 → 运行 → 清理，透传退出码
lx new   <目录> [--lib] [--name <包名>]
      生成最小包骨架
lx fmt   <文件.lx>... [--check] [--stdout]
      重排缩进与行内空格，不改换行结构
lx doc   <文件.lx|目录>... [-o <输出.md>]
      从 /// 文档注释生成 Markdown 手册
lx test  <文件.lx|目录>... [-j N] [--filter <子串>] [--list] [--update]
      运行 #[test] 函数；每测试独立进程
lx reference [-o <输出.md>] [--check]
      从源码生成/校验本参考手册（见页首）
lx lsp  启动语言服务器
lx --help / -h       显示帮助
lx --version / -V    显示版本
```

---

## 22.9 属性（Attribute）

目前只支持写在函数上的三个属性，且不能带参数：

| 属性 | 用途 | 约束 |
| --- | --- | --- |
| `#[test]` | 标记测试函数 | 无参数、无返回类型/泛型/async；`main` 不能标 |
| `#[should_panic]` | 期待该测试发生 panic | 只能用在 `#[test]` 函数上 |
| `#[snapshot]` | 快照测试（配 `--update` 生成快照） | 只能用在 `#[test]` 函数上 |

其它写法会报 LX0280（未知属性）/ LX0281（只能用函数上）/ LX0282（暂不支持参数）。

---

## 22.10 环境变量

```text
CC                  指定 C 编译器（默认 cc；Windows CI 用 gcc）
CARGO_TARGET_DIR    Rust 构建产物目录；env.sh 默认指到各 worktree 自己的 target
LX_BIN              指定现成的 lx 可执行文件（仅 lx.sh 用）
LX_PROFILE=release  用 release 构建（仅 lx.sh 用）
LX_REPO             env.sh 导出的仓库根路径（文档/脚本引用它代替绝对路径）
LX_THREADS          执行器 worker 数（默认 CPU 核数）
LX_GC_ON            关/开 GC（调试用）
LX_GC_THRESHOLD     覆盖 GC 阈值初值（字节，非法值退回 262144）
LX_GC_MAX_HEAP      GC 堆上限（逼近先回收，仍不够则 panic）
LX_GC_STATS         非空时退出前在 stderr 打一行 GC 统计
LX_GC_REUSE=0       退回「清扫即 free」，供 ASan 调试悬垂句柄
LX_GC_GROWTH_PCT    回收后阈值抬升比例
LX_GC_CLASS_MIN/MAX/STEP  固定尺寸档位参数
LX_GC_NCLASSES      GC 尺寸档位数
LX_GC_BIG_MAX       大对象阈值（超过走独立路径）
```

GC 相关变量详见 [18.runtime.md](18.runtime.md) 与 [DESIGN §19–20](../design/DESIGN.md)。

---

## 22.11 生成器自检

生成器的内建描述表会与 `sema.rs` 的内建方法分支交叉核对。若发现描述表里的名字已不在
编译器中（改名/移除），会在这里列出，提醒同步 `refgen.rs`：

{{DRIFT}}

> 上方的 `lx reference --check` 门禁在文档与源码不一致时返回非零退出码。若此节列出条目，
> 请核对 `sema.rs` 后更新 `refgen.rs` 的描述表并重跑生成。
