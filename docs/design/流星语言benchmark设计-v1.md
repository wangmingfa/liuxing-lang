# 流星语言 benchmark API 设计-v1

> 状态：设计稿（12-23 作者已拍板主方案、默认预算与 v1 范围；待拆批实现），2026-12-23。
> 关联：`.agents/TASKS.md`（实现待认领项）、`docs/tutorial/20.toolchain.md`（`lx test` 同构入口）、
> `docs/tutorial/22.reference.md`（内建与 core 手册）。
> 现状基线：`main` `76a04be`（本机副本，无 remote）；文中行号以该提交为准，实现前请重新核对。
> 约定：文中 Liuxing 片段标 `text`（属性 / API 尚未实现，不参与 `lx check` 校验）；shell 片段标 `sh`。

## 0. 结论摘要

12-23 作者已确认以下口径，本稿按此展开：

1. **主形态取方案 B**：`#[bench]` 属性 + `core::bench::Bench` 上下文 + 自动校准 / 采样统计 + `lx bench`
   子命令。`Timer` 分阶段计时（V 风格）只作同模块 P2 补充，criterion 的 baseline 对比放 P1，不做全量移植。
2. **独立属性**：写 `#[bench] fn f(b: &mut core::bench::Bench)`，不复用 `#[test]` 带参数的形态。
3. **单层入口**：`b.bench(name, f)` 与 `b.bench_batched(name, setup, f)`，不做 `Criterion` / `Bencher::iter` 两级 API。
4. **默认预算**：`samples=10`、`sample_ms=50`、`warmup_ms=100`，`lx bench` 默认把被测代码的 `LX_OPT_LEVEL`
   补成 `2`；全部可用 CLI 覆盖。
5. **v1 范围**：`--json` 进 v1；`Throughput` 吞吐列与 `--save-baseline/--baseline` 回归对比放 P1；
   `Timer` / `alloc_count` 指标列放 P2。
6. **`black_box` 定稿为全局内建**（与 `println` / `to_string` 同列，进 §22.3 内置全局函数表）。
   评审稿里写作 `core::bench::black_box`，合入时按内建惯例归一为全局名，少一层转发、不与内建重名；
   示例统一写 `black_box(x)`。

## 1. 目标与非目标

### 1.1 目标

- 用一行注册就能测出某个函数 / 操作的单次耗时，并给出可信的统计（`mean ± σ`、`min … max`，加
  `median` / `MAD` / `IQR`），自动校准迭代次数，不需要手写循环与计时。
- 防止编译器把被测计算优化掉（返回值自动过 `black_box`，提供 `black_box()` 给输入常量）。
- 支持「每次迭代要重建状态、setup 不计时」的场景（排序、建容器、解析带可变态的输入等）。
- 工具链形态与 `#[test]` / `lx test` 同构：`lx bench` 收集 `#[bench]` 函数、逐函数子进程隔离、
  `--filter` / `--list` / `--ignored` / `-j N`、机器可读 `--json`。
- 也能不依赖 CLI：`Bench::new()` + `b.bench(...)` + `b.report()` 在普通程序里直接跑。

### 1.2 非目标（v1）

- 不做 criterion 的分组对象、`BenchmarkId` 泛型、`SamplingMode`、slope 回归、离群点检测、置信区间；
  这些需要时在 P1/P2 以「加列 / 加选项」方式演进，不推翻 v1 API。
- 不做硬件性能计数器（RDTSC / perf）、采样 profiler、多线程基准聚合——那是 profiler 的职责。
- 不解析 `#[test]` 函数：`lx test` 与 `lx bench` 各管各的属性，互不收集（`#[bench]` 函数在 `lx test` 里
  就是普通函数）。
- 不做 benchmark 结果上传、CI 服务、HTML 报告。

## 2. 参考：Rust / V / MoonBit 的 benchmark API

### 2.1 三家对照

| 维度 | Rust（std `#[bench]` / criterion） | V（`benchmark` / `v.bench`） | MoonBit（`@bench`） |
| --- | --- | --- | --- |
| 形态 | std 的 `#[bench] fn(b: &mut Bencher)` 只在 nightly；实际用 criterion：`c.bench_function("name", \|b\| b.iter(...))` | 过程式秒表：`mut b := benchmark.start()`，`b.measure("code_1")`，`b.show_total()` | 测试块注入：`test (b : @bench.T) { b.bench(fn() { b.keep(fib(20)) }) }`，由 `moon bench` 驱动 |
| 校准 / 统计 | 自动选迭代数；mean、median、MAD、slope 回归、置信区间、离群点、与 baseline 比较涨跌 | 不校准、不统计，只打印 `SPENT 1500.063 ms in code_1` 和总计；`v.bench` 另记每阶段耗时、内存、分配数、指令数 | 自动加迭代直到测量够长；输出 `mean ± σ`、`min … max`、`10 × 4619 runs`；`single_bench` 返回可 JSON 化的 `Summary`（median、MAD、四分位、IQR 等） |
| 输入 / 分组 | `benchmark_group` + `BenchmarkId` + `bench_with_input`；`Throughput::Bytes/Elements`；`iter_batched(setup, routine, BatchSize)` | 没有，靠标签字符串区分 | `name=` 区分同块内多个 bench；没有输入参数化、没有 throughput |
| 防优化 | `black_box`（对输入和结果）；criterion 自带 re-export | 无 | `b.keep(x)` 手动防空算消除 |
| 工程重量 | criterion 很重（`harness=false`、宏注册、`target/criterion` 报告） | 一个普通标准库模块，极轻 | 一个包 `@bench` + 内置 `moon bench`，开箱即用 |

来源：criterion 文档（<https://bheisler.github.io/criterion.rs/book/print.html>）、
V 标准库（<https://modules.vlang.io/benchmark.html>、<https://modules.vlang.io/v.bench.html>）、
MoonBit 文档（<https://docs.moonbitlang.com/en/latest/_sources/language/benchmarks.md>）。

### 2.2 对 LX 的取舍

1. **入口学 MoonBit**：`b.bench(name, f)` 一行注册、自动校准、自动出 `mean ± σ`；LX 已有 `#[test]` + `lx test`
   （属性收集、逐测试子进程隔离、`--filter` / `--list` / `--ignored`），`#[bench]` + `lx bench` 直接复用这套，
   不需要 criterion 的 `benches/` 目录、`harness=false` 与宏注册（LX 也没有宏系统）。
2. **用泛型省掉 `keep`**：MoonBit 闭包只能是 `() -> Unit`，所以要 `b.keep` 手动保活；LX 支持
   `b.bench<R>(&mut self, name: str, mut f: fn mut(): R)`，可以直接把 `f()` 的返回值交给 `black_box`，
   默认路径不用手动 keep。`black_box()` 留给输入常量（防循环外提）。
3. **抄 criterion 三样**：`black_box`、`bench_batched`（setup 不计时）、`Throughput`（P1）；分组 / `BenchmarkId`
   不抄——字符串名加前缀约定就够。
4. **V 的定位是秒表不是微基准**：它测「程序各阶段花了多久」，保留为同模块 `Timer` / `lap` 的 P2 补充，
   不作为主 API。

## 3. 方案比较

| 维度 | A：V 风格秒表 | **B：`#[bench]` + `Bench` + 自动采样（采用）** | C：criterion 全量移植 |
| --- | --- | --- | --- |
| 度量对象 | 程序阶段耗时 | 函数 / 单次操作 | 函数 / 单次操作 |
| 自动校准 / 采样 | 无 | 有：mean±σ、min…max、median、MAD、IQR | 最全：再加 slope、离群点、置信区间、baseline 涨跌 |
| 防优化删除 | 不解决 | 内建 `black_box`，返回值自动过 | 内建 `black_box` |
| setup 排除计时 | 无 | `bench_batched` | `iter_batched` |
| 编译器 / 工具链成本 | 几乎为零 | 小：一个属性 + 一个子命令，复用 `lx test` 框架 | 大：宏 / 注册、`benches/` 布局、报告文件、基线存储 |
| 与 LX 现有习惯 | 弱 | 强（与 `#[test]` / `lx test` 同构） | 弱（Rust 另起一套 bench 入口） |

**结论：采用 B。** A 的秒表作 P2 补充；C 的 baseline 对比在 P1 以 `--save-baseline/--baseline` 叠加在 B 上。

## 4. API 设计（对用户）

### 4.1 总览

| 组成 | 位置 | 作用 |
| --- | --- | --- |
| 内建 `monotonic_ns(): i64` | 编译器 / C 运行时 | 纳秒单调时钟，基准计时地基 |
| 内建 `black_box<T>(v: T): T` | 编译器 / C 运行时 | 优化屏障，结果原样返回 |
| `core::bench` 模块 | `core/bench.lx` | `Bench`、`Stats`，校准 / 采样 / 统计 / 输出（P1 加 `Throughput`，P2 加 `Timer`） |
| `#[bench]` 属性 | 编译器 | 标记基准函数，签名固定为 `fn(b: &mut core::bench::Bench)` |
| `lx bench` 子命令 | CLI | 收集 `#[bench]`、逐函数子进程运行、汇总表与 `--json` |

普通 `lx run` / `lx build` 不执行 `#[bench]` 函数（同 `#[test]`）；`lx test` 不收集 `#[bench]`。

### 4.2 写法示意

```text
// 最小用法：一个 #[bench] 函数可以连续注册多个待测项
#[bench]
fn bench_json(b: &mut core::bench::Bench) {
    let input = make_json_input(1024)

    // 闭包返回值自动过 black_box；常量输入也包一层，防止被循环外提
    b.bench("json/parse 1KB", () => json::parse(black_box(input)))
    b.bench("json/stringify 1KB", () => json::stringify(black_box(doc)))
}

// setup 不计入计时：每轮迭代用全新的随机数组排序
#[bench]
fn bench_sort(b: &mut core::bench::Bench) {
    b.bench_batched("sort/1k i32", () => random_vec(1024), (v) => sort_once(v))
}

// 不走 lx bench 也能独立用
fn main() {
    let mut b = core::bench::Bench::new()
    let s = b.bench("fib(20)", () => fib(20))
    b.report()
    println("median(ns) = " + to_string(s.median_ns))
}
```

### 4.3 API 清单

| 名称 | 签名 / 字段 | 说明 |
| --- | --- | --- |
| `Bench::new` | `(): Bench` | 独立使用入口；从环境变量读配置（见 §5.4），未设置用默认预算 |
| `Bench::bench` | `<R>(&mut self, name: str, mut f: fn mut(): R): Stats` | 自动校准 + 采样，登记一行，返回统计；每迭代把 `f()` 的返回值交给 `black_box` |
| `Bench::bench_batched` | `<S, R>(&mut self, name: str, mut setup: fn mut(): S, mut f: fn mut(S): R): Stats` | 每轮迭代调 `setup()` 重建状态、不计入计时；只计 `f(s)` 的耗时；结果同样过 `black_box` |
| `Bench::report` | `(&self)` | 打印结果表。`lx bench` 驱动的进程里由 CLI 汇总而不直接打印；独立使用时手动调 |
| `black_box` | `<T>(v: T): T`（全局内建） | 优化屏障：返回 `v` 本身，编译器不能看穿 |
| `Stats` | `pub name: str`、`pub samples: usize`、`pub iters: usize`、`pub mean_ns: f64`、`pub stddev_ns: f64`、`pub min_ns: f64`、`pub max_ns: f64`、`pub median_ns: f64`、`pub mad_ns: f64`、`pub q1_ns: f64`、`pub q3_ns: f64` | 单次 bench 的统计结果；`*_ns` 均为「单次调用归一后的纳秒」 |
| `Throughput`（P1） | `Bytes(i64)` / `Elements(i64)` | 给结果表加吞吐列（MiB/s、ops/s） |

约定：

- 闭包形参写 `mut f: fn mut(): R`，普通闭包与 `fn mut` 闭包都能传（`fn` 能协变成 `fn mut`）。
- `b.bench` 返回的 `Stats` 可直接参与计算（如 `s1.mean_ns / s2.mean_ns`）；忽略返回值也不会报错。
- 不设 `b.keep()`：把值作为闭包返回值交出来即可（`() => parse(s)`）；闭包返回 `()` 且丢弃纯计算结果时，
  需要自己 `black_box(parse(s))`。

### 4.4 运行与统计语义

每个 `b.bench` 独立走完四步（`bench_batched` 采样方式不同，见下）：

1. **时钟与开销标定**：运行时读 `monotonic_ns()`；`Bench` 首次使用时测一组「连续两次读时钟」的中位数作为
   `overhead_ns`（通常几十纳秒），每批计时扣除它，扣后为负按 0 计。
2. **校准（兼预热）**：`iters` 从 1 起翻倍（取 2 的幂），每轮计时一批 `iters` 次调用，直到单批耗时
   ≥ `sample_ms`（默认 50 ms）。上限保护：`iters` 达到 `2^30` 或单批已超过 2 s 即停；慢操作自然落到
   `iters = 1`。
3. **稳定热身**：用校准后的 `iters` 跑满 `warmup_ms`（默认 100 ms）。
4. **采样与统计**：跑 `samples` 批（默认 10），第 i 批耗时 `t_i`，单次耗时
   `x_i = max(0, t_i − overhead_ns) / iters`；对 `x_i` 求：
   - `mean_ns = Σx_i / n`；
   - `stddev_ns = sqrt(Σ(x_i − mean)² / (n − 1))`（`n ≤ 1` 时为 0）；
   - `min_ns` / `max_ns` 为 `x_i` 极值；`median_ns` 为排序后中位数（线性插值）；
   - `q1_ns` / `q3_ns` 为 25% / 75% 分位（线性插值）；`mad_ns = median(|x_i − median|)`；
     `iqr = q3_ns − q1_ns`（不单独存字段，需要时算）。
   - `Stats.samples = n`，`Stats.iters` = 每批迭代次数。

默认预算合计约 0.65 s/项（校准 ≤ 50 ms + 热身 100 ms + 10 × 50 ms），CLI 选项可覆盖。

**`bench_batched`**：每轮迭代先调 `setup()`（不计时），再单独用一对 `monotonic_ns()` 计 `f(s)` 的耗时并扣
`overhead_ns`；`iters` 与样本的归一口径同上。因为每次 `f` 都要单独读时钟，它适合单次耗时远大于时钟开销
（约 > 1 µs）的场景；更小的操作请把状态重置放进 `bench` 的闭包体（计时包含重置）或提到批量外。

**防优化**：`bench` / `bench_batched` 每次迭代都 `black_box(f(...))`；被闭包捕获的常量输入若可能被循环外提，
在闭包里写 `black_box(input)`。与 Rust `black_box` 一样是 best-effort：不保证阻止所有优化，只把常见路径
（结果未用被 DCE、纯函数被常量折叠 / 外提）堵住。

**顺序效应**：同一个 `#[bench]` 函数里的多个 `b.bench` 按声明顺序在同一进程里先后运行，共享 CPU 频率、
缓存与分配器状态；对顺序敏感的两组对比，拆成两个 `#[bench]` 函数（进程隔离）。

### 4.5 输出格式

```text
$ lx bench tests/bench_json.lx
lx bench · -O2 · 3 benches

name                    mean ± σ              min … max              samples
json/parse 1KB       12.43 µs ± 0.21 µs   12.10 µs … 12.90 µs    10 × 4023 iters
json/stringify 1KB   31.02 µs ± 0.54 µs   30.60 µs … 32.00 µs    10 × 1613 iters
sort/1k i32          84.10 µs ± 1.30 µs   82.00 µs … 87.30 µs    10 ×  595 iters
```

- 表头打印实际优化级别；数值单位自动缩成 ns / µs / ms / s（保留两位小数）。
- `--verbose` 追加 `median`、`MAD`、`IQR` 列；有 `Throughput` 时追加吞吐列（`MiB/s` 或 `ops/s`）；`--allocs` 追加每迭代分配列 `allocs`；`--baseline` 追加 `change` 列（相对基线的 `median_ns` 变化百分比，缺失对齐项显示 `-`）。
- `--json PATH` 写数组，每项一个对象（`throughput_value`/`throughput_unit` 与 `allocs_per_iter` 仅在实际测量时出现）：

```json
[
  {"name":"json/parse 1KB","samples":10,"iters":4023,"mean_ns":12430.0,"stddev_ns":210.0,
   "min_ns":12100.0,"max_ns":12900.0,"median_ns":12420.0,"mad_ns":150.0,
   "q1_ns":12300.0,"q3_ns":12550.0}
]
```

- 子进程与 CLI 之间的结果通道不走 stdout（被测代码可能自己打印），见 §5.4 的 `LX_BENCH_REPORT` 文件协议。
- 失败项在表格里占一行 `name … FAILED`（同一 `#[bench]` 在 panic 前已完成的行仍保留），子进程 stderr 另起段回放；退出码 1。
- **基线格式与对齐规则（P1 定稿）**：`--save-baseline PATH` 写出的文件就是 `--json` 的 JSON 数组（按本次运行顺序，含全部完成行），不另加包装层；`--baseline PATH` 读入数组，按 `name` 建 `name -> median_ns` 表（重复 name 后者覆盖）；每行 `change = (current.median_ns - baseline.median_ns) / baseline.median_ns * 100`，基线缺失或 `median_ns <= 0` 时显示 `-` 且不参与阈值判定；`--threshold P` 要求同时给 `--baseline`，任一行 `change > P` 即退出码 1 并在 stderr 列出超阈值项。

### 4.6 `lx bench` 命令行

```sh
lx bench [文件.lx|目录]... [-j N] [--filter <子串>] [--list] [--ignored]
         [--samples N] [--warmup-ms N] [--sample-ms N] [--verbose] [--json <路径>]
         [--save-baseline <路径>] [--baseline <路径>] [--threshold <百分比>] [--allocs]
```

| 选项 | 行为 |
| --- | --- |
| 位置参数 | 同 `lx test`：文件、目录递归（跳过隐藏项与符号链接）、包目录（`lx.toml`）；按命令行顺序回放结果 |
| `-j N` | 并行度，默认 CPU 核数的 1/3（最小 1）；`-j 1` 串行；并行时输出按声明顺序重放，串行 / 并行逐字节一致 |
| `--filter <子串>` | 只跑名字包含该子串的 `#[bench]` 函数（名字带模块路径，如 `m::bench_parse`） |
| `--list` | 只列出 `#[bench]` 名字，不运行（`#[ignore]` 的补注「忽略」） |
| `--ignored` | 只跑 `#[ignore]` 的 bench（默认跳过它们，对齐 `lx test`） |
| `--samples N` | 采样批数，默认 10（→ `LX_BENCH_SAMPLES`） |
| `--warmup-ms N` | 稳定热身毫秒数，默认 100（→ `LX_BENCH_WARMUP_MS`） |
| `--sample-ms N` | 单批采样目标毫秒数，默认 50（→ `LX_BENCH_SAMPLE_MS`） |
| `--verbose` | 表格追加 median / MAD / IQR 列 |
| `--json <路径>` | 写机器可读 JSON（§4.5），`-j` 下仍按命令行顺序合并 |
| `--save-baseline <路径>` | 把本次 JSON 存为基线（与 `--json` 同格式的数组） |
| `--baseline <路径>` | 与基线按 `name` 对齐比较 `median_ns`，结果表加 `change` 列 |
| `--threshold <百分比>` | 配合 `--baseline`：任一行变慢超过该百分比时退出码非 0（必须先给 `--baseline`） |
| `--allocs` | 给子进程设 `LX_ALLOC_STATS=1` 与 `LX_BENCH_ALLOCS=1`，结果表/JSON 增加每迭代分配数（平台不支持 `alloc_count` 时自动省略） |

- 优化级别：编译器全局默认 `LX_OPT_LEVEL=1`；`lx bench` 启动的被测子进程在 `LX_OPT_LEVEL` 未设置时补成 `2`
  （显式设置的 `LX_OPT_LEVEL` 优先），表头打印实际级别。
- 退出码：全部 bench 正常跑完为 0；任一 `#[bench]` 函数 panic / 崩溃为非 0（已完成的行保留、失败项标
  `FAILED`；v1 不因「变慢」判失败，阈值门禁留给 P1 baseline）。
- `--list` / `--filter` 与 `lx test` 同语义；`#[bench]` 函数体里的 `assert` 失败按 panic 处理（该函数失败）。

### 4.7 属性 `#[bench]` 与诊断

- `#[bench]` 只能标在自由函数（含 `mod` 内）上，要求：**恰好一个形参**，类型为 `&mut core::bench::Bench`
  （经 `use` / `@` 别名解析到同一类型后比对）；无返回类型、非泛型、非 async、不能是 `main`。
- 与 `#[test]` 互斥（同时标报错）；`#[should_panic]` / `#[snapshot]` 仍只允许挂在 `#[test]` 上；
  `#[ignore]` 放开给 `#[bench]`（`LX0296` 的约束文案改成「`#[test]` 或 `#[bench]` 函数」）。
- `lx check` 照常检查函数体；`lx run` / `lx build` 正常编译该函数但不会调用它。
- `#[bench]` 加入 `parser.rs` 的属性白名单与 LX0280 的提示文案；`lsp` / tree-sitter 的属性规则是按名字
  通用解析的，补一条 corpus 即可。
- 新增诊断（编号实现时从当前未占用段分配，避开 `LX0365`、`LX0370`–`LX0393`）：`LX0395` `#[bench]` 标在非自由函数 / `main` / 与 `#[test]` 混用；`LX0396` 参数个数不对；`LX0397` 参数类型不是 `&mut core::bench::Bench`（或缺类型标注）；`LX0398` 带返回类型、泛型或 async。诊断文案直接给出正确签名示例 `#[bench] fn bench_name(b: &mut core::bench::Bench) { ... }`。

## 5. 实现落点

### 5.1 现状盘点

| 能力 | 现状（`main` `76a04be`） | 设计怎么接 |
| --- | --- | --- |
| `#[test]` 收集 | `main.rs:5230` `TestInfo`、`:5242` `collect_tests`、`:5248` `collect_tests_in`（含 `mod` 路径） | 照搬为 `BenchInfo` / `collect_benches`，收集 `#[bench]` |
| `lx test` 驱动 | `main.rs:4248` `test_cmd`（选项解析、并行、`--filter/--list/--ignored`）、`:4057` 实时进度、`:4888` `run_one_test` 子进程执行 | `bench_cmd` 复刻同一套调度：逐 `#[bench]` 函数起子进程、按命令行顺序回放结果 |
| 测试 C 驱动 | `codegen.rs:1557` `generate_tests`、`:1570` `test_main`（`lx_test_dispatch` 按名字分派、`argv[1]` 跑单个）、`:19109` 发射；单测 `:42221` | 加 `generate_benches` / `bench_main`：`argv[1]` 指定 bench 名，构造 `Bench`、调用该函数、退出 |
| 属性校验 | `parser.rs:1091` 白名单（LX0280）；`sema.rs:5258–5345` 校验 `#[test]` 签名与修饰属性 | 白名单加 `bench`；`sema.rs` 加 `#[bench]` 签名校验，扩展 `LX0296` |
| 单调时钟 | 运行时 `codegen.rs:11315` `lx_now_ms`（POSIX `CLOCK_MONOTONIC` / Windows `GetTickCount64`）；`sema.rs:13008`、`codegen.rs:30203`、`:35163`、`refgen.rs:145` 登记 `monotonic_ms` | 新增 `monotonic_ns`（§5.2） |
| 黑盒屏障 | 无（`black_box` 全仓无实现） | 新增内建（§5.3） |
| 分配计数 | `alloc_count(): i64`（`sema.rs:13050`，需 `LX_ALLOC_STATS=1`，进程级计数） | P2 可选指标列，v1 不用 |

### 5.2 内建 `monotonic_ns(): i64`

- C 运行时加 `lx_now_ns()`（放在 `lx_now_ms` 旁边，`codegen.rs:11315` 之后）：

```c
static int64_t lx_now_ns(void) {
#ifdef _WIN32
    /* QueryPerformanceCounter 换算纳秒：用 __int128 或先除后乘避免 ticks * 1e9 溢出 */
#else
    struct timespec _ts;
    clock_gettime(CLOCK_MONOTONIC, &_ts);
    return (int64_t)_ts.tv_sec * INT64_C(1000000000) + (int64_t)_ts.tv_nsec;
#endif
}
```

- Windows 走 `QueryPerformanceCounter` / `QueryPerformanceFrequency`（频率缓存为静态量）；POSIX（含 macOS）
  走 `CLOCK_MONOTONIC`，与 `lx_now_ms` 同源。`i64` 纳秒可表示约 292 年，无溢出风险。
- 登记点与 `monotonic_ms` 一一对应：`sema.rs:13008`（无参 → `i64`）、`codegen.rs:30203`（类型）、
  `codegen.rs:35163`（借 `time_builtin_no_args` 发射 `lx_now_ns()`）、`refgen.rs:145`（§22.3 手册行）。
- 单测：生成 C 含 `lx_now_ns()`；运行断言连续调用非递减、差值 > 0（同 `codegen.rs:45484` 的时钟单测写法）。

### 5.3 内建 `black_box<T>(v: T): T`

- 语义：恒等函数，结果与实参逐位相同；类型为实参类型 `T`；恰好一个实参。它是通用内建，sema 类型检查
  放在 `println` / `to_string` 一类的通用内建分派处，返回类型取实参类型。
- codegen：按实参的 C 类型（含 monomorph 实例）惰性发出按类型命名的助手，缓存避免重复：

```c
static inline int64_t lx_bb_i64(int64_t v) {
    volatile int64_t t = v;
    return t;
}
```

  `volatile` 临时量对标量、指针、`str`、结构体 / `Vec` 等按值类型都成立，GCC / Clang / MinGW 行为一致；
  `T = ()` 直接退化为空操作（不求值额外代码）。GCC / Clang 上对标量可选用内联汇编寄存器约束
  （`__asm__ __volatile__("" : "+r"(v))`）减少一次栈往返；以 `volatile` 为跨编译器基线。
- 开销：一次 `volatile` 存 + 载（约几个 ns）会计入被测闭包外的迭代开销，文档明说；`bench_batched` 的
  每次调用计时也包含它。
- 手册：`refgen.rs` 的 §22.3 内建表加 `black_box<T>(v: T): T`；教程 §22.3 同步。
- 测试：`black_box(42) == 42`（各标量类型）、`str` / 结构体 / `Vec` 往返相等；生成 C 含
  `volatile` 助手；`-O2` 下 `black_box(f(x))` 不被消掉（可用 `f` 里累加全局计数验证）。

### 5.4 `core/bench.lx`

- 模块路径 `core::bench`（文件 `core/bench.lx`，改完按约定 `touch crates/lx/src/module.rs` 重新嵌入）。
- 结构：
  - `pub struct Bench`（字段私有）：`rows: Vec<...>`、`samples: usize`、`warmup_ms: i64`、`sample_ms: i64`、
    `overhead_ns: f64`、`report_path: str?`、`reported: bool`。
  - `pub struct Stats`（字段 `pub`，见 §4.3）。
  - 内部工具：`now_ns()` 包装 `monotonic_ns()`；`calibrate`、`measure_samples`、`stats_from_samples`、
    `fmt_ns(f64): str`、JSON 行拼装（名字按 JSON 字符串转义，`core::json` 可用则复用之）。
- 配置从环境变量读（`Bench::new()` 时快照，避免运行中被 `set_env` 影响）：
  `LX_BENCH_SAMPLES`（默认 10）、`LX_BENCH_WARMUP_MS`（100）、`LX_BENCH_SAMPLE_MS`（50）、
  `LX_BENCH_REPORT`（CLI 设置的结果文件路径）。解析失败回退默认值，不 panic。
- **结果协议**（`LX_BENCH_REPORT` 有值时）：每完成一个 `b.bench`，立刻以一行 JSON 追加写入该文件
  （`O_APPEND` 追加），保证后续 bench panic / 崩溃时已完成的记录不丢；`report()` 在 CLI 模式下是空操作
  （表格由父进程 `lx bench` 统一排版）。`LX_BENCH_REPORT` 未设置时：`report()` 在 stdout 打印 §4.5 的表格，
  供 `Bench::new()` 独立使用。
- 排序：`f64` 不实现 `Ord`，样本升序用 `Vec::sort_by` 的布尔谓词（`(a, b) => a < b`）；`median` / 分位数
  用线性插值（n=1 时全部统计等于该值，stddev = 0）。
- 统计函数要可单测：`stats_from_samples(&[f64]) -> Stats` 抽出成独立函数，用固定样本断言 mean、样本
  标准差、median、MAD、Q1/Q3。
- 稳定性：`Bench` 的方法签名与 `Stats` 字段按本稿冻结；`bench` / `bench_batched` 增加参数只走新增方法
  （不破坏已有调用）。
- 测试（`tests/core/bench.lx` 一类，`#[test]` 里直接 `Bench::new()`）：用 `set_env` 把
  `LX_BENCH_SAMPLES=3`、`LX_BENCH_WARMUP_MS=1`、`LX_BENCH_SAMPLE_MS=1` 后再 `Bench::new()`，断言
  `bench` 返回的 `Stats` 字段为正且 `samples == 3`、`iters` 为 2 的幂、`min_ns <= mean_ns <= max_ns`、
  `q1_ns <= median_ns <= q3_ns`；`bench_batched` 断言 setup 次数 ≥ 采样总迭代数且结果正确。

### 5.5 编译器：`#[bench]` 与 `lx bench`

| 位置 | 改动 |
| --- | --- |
| `crates/lx/src/parser.rs:1091` | 白名单加 `"bench"`；LX0280 / LX0282 提示文案同步列出 `#[bench]` |
| `crates/lx/src/sema.rs:5258` 附近 | 加 `#[bench]` 校验：恰好 1 个形参、类型为 `&mut core::bench::Bench`（解析别名后比对）、无返回类型、非泛型、非 async、非 `main`；与 `#[test]` 互斥；`#[ignore]` 的 LX0296 约束放开到 `#[bench]` |
| `crates/lx/src/codegen.rs:1557/1570/19109` | 加 `generate_benches(prog, benches)` 与 `bench_main(&[String])`：生成 `lx_bench_dispatch(name)`（逐名字 mangle 调用 `lx_<fn>(&mut b)`），`argv[1]` 指定单个 bench；无参顺序全跑。驱动流程：`Bench::new` → 逐个 `fn(&mut b)` →（独立运行时的）`report` → 退出。仿 `test_main` 的单测在 `:42221` 旁补一条 |
| `crates/lx/src/main.rs:4248` | 加 `bench_cmd(args)`：选项解析同 `test_cmd`；阶段 A 复用「展开 → 检查 → 生成测试驱动 → cc」（`:4337`、`:4538`）的流程，只是生成入口换 `generate_benches`；每个 bench 名起一个子进程（`argv[1] = name`），环境注入 `LX_BENCH_REPORT`（临时文件）与预算变量，`LX_OPT_LEVEL` 未设置时设 `2`；`-j` 并行调度、输出按命令行顺序回放、`--json` 合并写出；失败项（子进程非零退出）标 `FAILED` 并令退出码非 0 |
| `extensions/tree-sitter-lx/test/corpus/attributes.txt` | 补 `#[bench]` 用例（grammar 的 `attribute` 规则是通用的，不改语法） |
| `crates/lx/tests/bench_cli.rs` | 新增集成测试：fixture 文件含 2 个 `#[bench]`、1 个 `#[ignore]`、1 个会 panic 的 bench；断言 `--list`、`--filter`、`--ignored`、`--json` 结构、表格列、退出码；`-j 1` 与 `-j 4` 输出逐字节一致 |

### 5.6 文档同步清单（与代码同一笔提交）

- `docs/tutorial/06.functions.md`：属性表加 `#[bench]`；`docs/tutorial/02.syntax.md` 属性速查同步。
- `docs/tutorial/20.toolchain.md`：§20.5 旁加 `lx bench` 用法、默认预算、`--json`、`LX_OPT_LEVEL` 默认 2 说明。
- `docs/tutorial/22.reference.md`：由 `lx reference` 重生成（`core::bench` 进 §22.5、`monotonic_ns`/`black_box`
  进 §22.3、新增诊断码进 §22.7、`LX_BENCH_*` 进 §22.10）。
- `examples/tooling/bench.lx`（用户侧可跑示例 `lx bench`）+ `tests/core/bench.lx`（回归）；
  文件放 `examples/tooling/` 与 `tests/core/`，命名跟特性走。
- `README.md` 状态表 / 限制；`PROGRESS.md` 条目；`.agents/TASKS.md` 归档与剩余缺口拆行。

## 6. 分阶段与验收

### 6.1 P0（v1，待认领）

按三个独立可认领单元推进，每单元自带测试与文档：

1. **前置内建**（§5.2–5.3）：`monotonic_ns(): i64` + `black_box<T>(v: T): T`，含 C 运行时、sema/codegen/refgen
   登记、单测与 §22.3 手册行。
2. **标准库 `core/bench.lx`**（§4.3–4.4、§5.4）：`Bench` / `Stats` / 校准 / 采样 / 统计 / 格式化 / 结果协议，
   依赖 1；用 `#[test]` 直接调 `Bench::new()`（短预算）做回归。
3. **工具链**（§4.5–4.7、§5.5）：`#[bench]` 属性校验 + codegen bench 驱动 + `lx bench`（含 `--json`、`-j`、
   失败退出码、默认 `LX_OPT_LEVEL=2`），依赖 1、2；新增 `examples/tooling/bench.lx`、`tests/core/bench.lx`、
   `crates/lx/tests/bench_cli.rs`，同步教程 06/20/22 与 `reference --check`。

验收锚点（三单元都完成后）：`lx bench examples/tooling/bench.lx` 输出 §4.5 表格；
`lx bench --json out.json` 字段齐全；`--list` / `--filter` / `--ignored` / panic 退出码符合 §4.6；
`-j 1` 与 `-j 4` 输出一致；六条门禁全绿（`./scripts/test-fast.sh`、`lx check docs/... --verify-output`、
`lx reference --check`、`lx fmt --check ...`、`cargo fmt --check`、AIGC grep）。

### 6.2 P1（v1 之后，待认领）

- `Throughput`（`Bytes(i64)` / `Elements(i64)`）：结果表追加吞吐列（MiB/s、ops/s），`--json` 加
  `throughput_value` / `throughput_unit`（字段名 P1 开工前定稿）。
- baseline 对比：`--save-baseline PATH` 把本次 JSON 存到 `PATH`；`--baseline PATH` 按 `name` 对齐比较本次与基线
  的 `median_ns` / `mean_ns` 变化百分比，结果表加 `change` 列；`--threshold PERCENT` 超过阈值退出码非 0。
  实现前把 JSON 存储格式与对齐规则细化进本稿 §4.5/§4.6。

### 6.3 P2（按需，待认领）

- `Timer` / `lap`（V 风格分阶段计时）：`Timer::start()`、`lap(label)`、`elapsed_ms()`、`report()`，用于程序
  阶段耗时，不参与统计采样。
- `alloc_count` 指标列：`lx bench --allocs` 在子进程设 `LX_ALLOC_STATS=1`，对比被测闭包前后 `alloc_count()`；
  注意它是进程级累计、`bench_batched` 的 setup 分配不计入的口径要写清。

### 6.4 不做项

- 硬件性能计数器（RDTSC / perf）、采样 profiler、火焰图。
- 多线程基准聚合与并发基准原语（`b.bench` 是单线程顺序执行）。
- slope 回归、离群点剔除、置信区间、HTML 报告、结果上传。

## 7. 风险与已知边界

- **`black_box` 是 best-effort**：常量捕获不包 `black_box(input)` 时仍可能被外提；文档示例统一演示输入也包。
- **开销计入**：报告值含一次闭包函数值调用 + 一次 `black_box` 的开销（数 ns）；对 < 10 ns 的极短操作，
  结果应看作「含调用开销的上界」，需要更细粒度时用内联手写循环或换测量方法，本 API 不承诺突破该下限。
- **`bench_batched` 的时钟开销**：每次 `f` 单独读一对时钟并扣标定值，适合 > 1 µs 的操作；更小的操作
  把状态重置放进 `bench` 闭包或提到批量外。
- **顺序 / 缓存效应**：同一 `#[bench]` 函数内多个 bench 共享进程；进程隔离以 `#[bench]` 函数为粒度。
- **平台时钟**：Windows 的 QPC 频率与换算要防 64 位溢出；POSIX / macOS 走 `CLOCK_MONOTONIC`。
- **默认优化级别差异**：`lx bench` 缺省 `LX_OPT_LEVEL=2`，与 `lx run` / `lx build` 默认的 1 不同；表头明示，
  显式设置的环境变量优先。
- **`f64` 精度**：纳秒值在 2^53 内（约 104 天）精确表示，采样时间远小于该范围。
- **C 侧 `volatile` 结构体拷贝**：按值传大结构体时黑盒成本随结构体大小增长；需要测结构体返回的基准应在
  结果解读时计入这一点。

## 8. 决策记录

| 日期 | 决策点 | 结论 |
| --- | --- | --- |
| 12-23 | 主形态 | **B**：`#[bench]` + `core::bench::Bench` + `lx bench`；A 作 `Timer` 补充，C 的 baseline 对比放 P1 |
| 12-23 | 属性形态 | 独立 `#[bench] fn f(b: &mut core::bench::Bench)`，不复用 `#[test]` 带参数形态 |
| 12-23 | 入口层级 | 单层 `b.bench(name, f)` / `b.bench_batched(name, setup, f)`，不做 `Criterion` / `Bencher::iter` 两级 |
| 12-23 | 默认预算 | `samples=10`、`sample_ms=50`、`warmup_ms=100`；`lx bench` 缺省 `LX_OPT_LEVEL=2`；CLI 可覆盖 |
| 12-23 | v1 范围 | `--json` 进 v1；`Throughput` 与 baseline 对比 P1；`Timer` / `alloc_count` 指标列 P2 |
| 12-23 | `black_box` 名字 | 定为全局内建 `black_box<T>(v: T): T`（§22.3）；评审稿的 `core::bench::black_box` 归一为全局名 |