# 流星语言 Bootstrap LX 子集 v1

> 状态：v1 草案（2027-01-02）。
> 用途：约束 `selfhost/` 编译器本体可使用的语言能力，并作为 stage0 与自举编译器差分测试的共同边界。
> 设计稿：[流星语言自举设计 v1](流星语言自举设计-v1.md)。

## 1. 原则

Bootstrap 子集不是「LX 全部语法」，而是「让自举编译器能编译自身的最小集合」：

- 先窄后宽：每加入一项能力，必须同步更新本文档、stage0 回归用例、`selfhost/` 自解析语料；
- 编译器本体不得使用未列入本表的语法或内置；
- 暂不支持的能力给出稳定诊断，不静默降级。

## 2. 语法与语义范围

### 2.1 词法

- 行注释 `//`、块注释 `/* ... */`；
- 标识符、模块路径 `@a::b` / `pkg::mod`；
- 整数字面量（十进制/下划线）、浮点字面量、布尔、字符、字符串（含常见转义）；
- 常见运算符：`+ - * / % == != < <= > >= && || ! & | ^ << >>`、赋值与复合赋值、`?`/`unwrap` 相关语法按阶段引入。

### 2.2 项与声明

- `fn` 自由函数、`pub fn`、参数/返回类型标注；
- `struct` 具名字段、元组结构体（基础）；
- `enum` 带载荷变体与具名字段变体（基础）；
- `impl` 固有方法与 `&self`/`&mut self` 方法；
- `const` 顶层常量（编译期整数/字符串）；
- `use` / `use ... as ...` 最小模块导入；
- `trait` 与 `impl Trait for Type` 在 M3 按自举实际需要引入，不提前扩面。

### 2.3 语句与控制流

- `let` / `let mut`、类型标注与必要时的显式初始化；
- 赋值、复合赋值、表达式语句；
- `if` / `else if` / `else`（表达式与语句两用）；
- `while`、`for x in expr`、`for i, x in expr`；
- `match`（字面量、枚举、结构体、`_`、`Some/None` 基础模式）；
- `return`、`break`、`continue`；
- `defer` / `errdefer` 按 M3/M4 需要引入。

### 2.4 表达式

- 字面量、变量、块表达式、元组、定长数组；
- 函数调用、方法调用、字段访问、下标、`&`/`&mut` 借用（仅按 LX 现有借用规则使用）；
- 二元/一元运算、类型转换 `as`；
- 闭包按实际需求最小引入（优先用普通函数）；
- `raise` / `?` / `or {}` 先只覆盖 stage0 对齐所需的错误路径，M3 完整化。

### 2.5 类型

- 基础类型：`i32` / `i64` / `usize` / `bool` / `char` / `f32` / `f64` / `str`；
- 容器：`Vec<T>`、`Option<T>`（`T?`）、`Result<T, E>`、`Map<K, V>`（按需）；
- 具名结构体/枚举/别名；
- 泛型：基础单态化泛型 `struct`/`enum`/`fn`/`impl`（M3 起按实际语料引入）。

## 3. Bootstrap 内置面（共同契约 v1）

下表是 Bootstrap v1 首批允许在 `selfhost/` 使用的内置能力；实现顺序按 M1→M4 逐步补齐，未落地前不得在编译器本体中引用。

| 类别 | 名称 | 说明 / 备注 |
| --- | --- | --- |
| 输出 | `print` / `println` | 只读实参，支持多参数；M1 起必需 |
| 集合构造 | `vec_of(...)` | 构造 `Vec`；M1 起必需 |
| 文件 | `read_file(path)` / `write_file(path, data)` / `append_file` / `read_file_or_panic` | 编译器读源码、写 C 文件；M1 起必需 |
| 进程 | `spawn_process(cmd, args, capture)` / `proc_wait` / `proc_output` | 调用 `cc` 编 C；M1 起必需 |
| 命令行 | `args()` | 读取 CLI 参数；M1 起必需 |
| `str` | `len` / 下标 / `starts_with` / `ends_with` / `contains` / `split` / `to_string` 等常用只读方法 | 词法、路径与错误消息拼接 |
| `Vec` | `new` / `push` / `len` / 下标 / `iter` / `iter_mut` / `collect` | AST、符号表、Token 流 |
| `Option` / `Result` | `Some`/`None`、`Ok`/`Err`、`match`、`or {}`、`?` | 错误路径；按 M3 对齐 stage0 |
| 断言/诊断 | `panic` / `assert` | 编译器内部不变量与测试 |
| 常量 | `usize`/`i64` 基本方法 | 索引与长度计算 |

不在首批清单的内置（网络、TLS、HTTP、async、FFI、JSON/XML/Regex、时间日期、线程/任务组等）不进入 Bootstrap v1；若后续编译器需要，先扩表并补差分测试。

## 4. 明确排除（Bootstrap v1 不做）

- `async fn` / `.await` / `spawn` / `task_group` / 定时器；
- FFI、`extern` 块、原生库链接细节（由 `cc` 命令与现有 runtime 承担）；
- `dyn Trait` 多 trait object、复杂关联类型；
- 宏/代码生成 DSL 解析（`ui`、`code` DSL 等）；
- 包管理/远程依赖/锁文件/缓存/增量编译；
- 跨平台条件编译与 Windows/macOS 差异分支（M6 前只保证当前宿主）；
- 未在 stage0 对齐过的语法糖（例如复杂闭包捕获、默认参数等）。

## 5. 分阶段允许面

| 阶段 | 新增允许能力 |
| --- | --- |
| M1 | 函数、`let`、字符串/整数、`println`、`read_file`/`write_file`、`spawn_process`、`args`、`if`/`while`、`Vec`、`str` 基础 |
| M2 | 完整词法/表达式/语句、struct/enum/match、多文件模块、span 与诊断收集 |
| M3 | 类型检查、模式匹配、错误路径、Bootstrap 用到的泛型/trait、名字解析 |
| M4 | C 代码生成所需全部语义：闭包/异常/GC 根/defer/字符串/容器布局 |
| M5 | 自解析所需全部语法（不得超出本子集） |
| M6+ | 冻结子集；新增语言特性另开子集 v2 并先过 stage0 |

## 6. 验证要求

- 每阶段在 `tests/core/` 或 `selfhost/tests/` 增补正例，输出快照可复现；
- 负例至少覆盖：非法 token、语法错误、未定义名、类型不匹配、错误路径诊断；
- 自解析语料：`selfhost/**/*.lx` 必须能被 stage0 和自举编译器同时检查通过；
- `scripts/selfhost-check.sh` 必须能复跑上述检查并报告 stage 差异。
