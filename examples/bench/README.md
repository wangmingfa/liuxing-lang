# Liuxing 基准套件（`examples/bench/`）

`lx bench` 用子命令运行 `#[bench]` 函数；每个 `#[bench]` 单独起进程，默认 `LX_OPT_LEVEL=2`。
套件按 core 能力分文件：

| 文件 | 覆盖 |
| --- | --- |
| `bench_str.lx` | `str.replace`（带吞吐）、`str.split`、`Vec<str>::join` |
| `bench_vec.lx` | `Vec::push`（`bench_batched`）、`Vec::sort` 256/1k |
| `bench_map.lx` | `Map::insert`、`Map::get_or` 查找 |
| `bench_json.lx` | `json::parse`（带吞吐）、`json::stringify` |
| `bench_sort.lx` | i64 / str 排序（`bench_batched`，256/1k）与手写插入/堆/归并/快排/希尔/基数排序 |
| `bench_fib.lx` | 朴素递归 `fib(30)` 与迭代取模 `fib(1M)` |
| `bench_bytes.lx` | 1MB 字节数组逐字节校验和 |
| `bench_primes.lx` | 100k 埃拉托斯特尼素数筛计数 |
| `bench_matrix.lx` | 64x64 f64 矩阵乘法 |
| `bench_stress.lx` + `bench.sh` | 编译器全阶段压测（与 `lx bench` 独立的脚本） |
| `rust/` | 同名的 24 项 Rust 基准（同一套校准/热身/采样/统计协议，`opt-level=2`） |
| `go/` | 同名的 24 项 Go 基准（标准库 `encoding/json` / `slices` / `strings` / 原生 map，release 构建） |
| `moonbit/` | 同名的 24 项 MoonBit 基准（native / release；JSON 结果从 stdout 输出） |

常用命令：

```sh
lx bench examples/bench
lx bench examples/bench/bench_json.lx --verbose
lx bench examples/bench --json /tmp/bench.json
lx bench examples/bench --save-baseline /tmp/bench.base
lx bench examples/bench --baseline /tmp/bench.base --threshold 5
lx bench examples/bench --allocs
```

## 与 Rust / Go / MoonBit 并排对比

根目录的 `bench-compare.sh` 会依次运行 Lx、Rust、Go、MoonBit 的同名 24 项基准
（均使用同一预算，Lx 以 `-j 1` 串行运行），在 stdout 打印并排表格：

```sh
./bench-compare.sh
./bench-compare.sh --samples 3 --warmup-ms 10 --sample-ms 5   # 快速冒烟
./bench-compare.sh --samples 10 --warmup-ms 100 --sample-ms 50
FORCE_COLOR=1 ./bench-compare.sh                              # 强制彩色（重定向到文件时）
```

脚本默认预算与 `lx bench` 一致（samples=10、warmup-ms=100、sample-ms=50），
需要本机有 `cargo`、`go`（1.21+）和 `moon`（MoonBit native 工具链）；可用
`BENCH_GO_BIN` / `BENCH_MOON_BIN` 覆盖可执行文件路径。各语言的构建缓存放在
仓库 `target/bench-*` 下，不污染工作区；MoonBit 基准结果 JSON 写到 stdout，
由脚本重定向收集。

表格不再单独列「某语言相对 Lx」列，而是在每个非 Lx 语言的中位数单元格后面
附上带颜色的相对百分比，例如 `4.20ms + 10%` 表示该语言耗时 4.20ms，
`4.20ms × (1 + 10%) = 4.62ms` 才是 Lx 中位数。着色规则：

- `- X%`（绿色）：Lx 比该语言快；
- `+ 0–10%`（青色）：Lx 慢 10% 以内，轻微提醒；
- `+ 10–30%`（黄色）：Lx 慢 10% 到 30%；
- `+ >30%`（红色）：Lx 慢超过 30%。

颜色仅在 stdout 是终端时启用；`NO_COLOR=1` 关闭，`FORCE_COLOR=1` 强制启用。
Rust 侧是独立 Cargo 包（`examples/bench/rust/`），使用 `release` 配置
（`opt-level=2`、`codegen-units=1`），避免污染根工作区的 `Cargo.lock`。
四方口径逐项对齐：`vec/push` 的 setup 都用 1000 个零的 `Vec<i64>`
（Lx 为 `Vec::filled(1000, 0i64)`、Go 为 `make([]int64, 1000)`、
MoonBit 为 `Array::make(1000, 0L)`），`sort/256 str` 都用字符串长度作为标量结果。

## 四语负载口径

所有分配型负载都不只消费标量长度，而是同时**保活整个容器并读取元素内容**，避免被后端判成死代码：

| 负载 | 保活方式 | 返回值依赖 |
| --- | --- | --- |
| `vec/push 1k i64` | Lx/Rust `black_box(&xs)`、Go `blackBoxI64Slice(xs)`、MoonBit `keep_i64_array(xs)` | `xs[last]`（最后一个 push 进去的值） |
| `map/insert 1k` | Lx/Rust `black_box(&m)`、Go `blackBoxAny(m)`、MoonBit `keep_map_i64(m)` | `len + m[999]` |
| `str/split 256` | Lx/Rust `black_box(&parts)`、Go `blackBoxStringSlice(parts)`、MoonBit `keep_string_view_array(parts)` | `len + parts[0].len()` |
| `sort/*`、`vec/sort *` i64 | Lx/Rust `black_box(&xs)`、Go `blackBoxI64Slice(xs)`、MoonBit `keep_i64_array(xs)` | `xs[0] + xs[last]` |
| `sort/256 str` | Lx/Rust `black_box(&xs)`、Go `blackBoxStringSlice(xs)`、MoonBit `keep_string_array(xs)` | `xs[0].len()` |
| `sort/insertion 256 i64`、`sort/heap 1k i64`、`sort/quick 1k i64`、`sort/shell 1k i64` | 同 `sort/*` i64（保活 `xs`） | `xs[0] + xs[last]` |
| `sort/merge 1k i64`、`sort/radix 1k i64` | 同 `sort/*` i64，另保活临时数组 `tmp`（基数排序还保活 `counts`） | `xs[0] + xs[last]` |
| `primes/sieve 100k` | 返回值依赖全部筛标记，不额外保活容器 | 素数个数（9592） |
| `matrix/mul 64 f64` | Lx/Rust `black_box(&c)`、Go `blackBoxAny(c)`、MoonBit `keep_double_array(c)`；输入矩阵同样保活 | `(c[0] + c[last]) as i64` |
| `str/join 1k` | 结果字符串经 `black_box(&s)` / `blackBoxString(s)` / `keep_str(s)` 保活 | 结果字符串长度 |
| `bytes/checksum 1MB` | 返回值依赖全部字节（逐字节累加），不额外保活容器 | 滚动校验和 `h` |
| `fib/recursive 30`、`fib/iter 1M` | 参数经 `black_box` / `blackBoxU64` / `opaque_i64` 屏蔽常量 | `fib(n)` / 迭代结果 `a` |

`vec/push 1k i64` 用四语典型的 `while i < 1000 { xs.push(i); i += 1 }` 循环，
返回最后一个已 push 的元素。**注意**：该负载测的是“循环构造 Vec”的整体性能，
Lx 代码生成对该固定形态有 `reserve + 连续区间写入` 特化，因此 Lx 的数字包含这项
编译器优化，不能解读为单次 `Vec::push` API 的微基准；后者需要另设负载，让循环边界
或 push 参数对编译器不可见。

数据分布已分化：`sort/256 i64` 与 `sort/1k i64` 用「每 8 个元素块内逆序」的近有序序列，
`vec/sort 256 i64`、`vec/sort 1k i64` 与新增的手写排序（`sort/insertion`、`sort/heap`、`sort/merge`）
继续用 `(i * 1103515245 + 12345) % 2147483647` 的伪随机序列，两组不再重复。

新增的手写排序一律不使用标准库排序，四语按同一算法实现：插入排序（256 i64）、
大顶堆堆排序（1k i64）、递归归并排序（1k i64）、Lomuto 末元素主元快排（1k i64）、
增量折半希尔排序（1k i64）、4 趟 256 桶 LSD 基数排序（1k i64，仅用于非负 LCG 数据）。
归并与基数排序的临时缓冲在计时闭包内分配并同时保活，四语都把这次分配记入耗时。
`fib/iter 1M` 每次迭代对 `1000000007` 取模以避免 64 位溢出；`bytes/checksum 1MB` 在 setup 生成
`((i * 31 + 17) % 251)` 的 1MB 数据（Lx/Rust 为 `Vec<u8>`、Go 为 `[]byte`、MoonBit 为 `Array[Byte]`），
计时闭包从 `h = 5381` 开始逐字节计算 `h = (h * 33 + b) & 0xFFFFFFFF`。
`primes/sieve 100k` 在计时闭包内每次重新分配 `Vec<u8>` / `[]byte` / `Array[Byte]` 筛标记并筛到
`n = 100000`；`matrix/mul 64 f64` 在 setup 生成一块长度为 8192 的 `f64` 数据（前 4096 为 A、
后 4096 为 B，元素为 `((i * 37 + 11) % 17) * 0.25` 与 `((i * 53 + 7) % 13) * 0.25`），
计时闭包内按 i/j/k 顺序三重循环并分配输出矩阵 C；`str/join 1k` 在 setup 构造 1000 个
`item-{(i * 7919) % 1000}` 字符串，计时闭包用 `,` 连接并返回结果长度。

跨语言对比仍需留意以下系统性差异：

- **析构 / 回收记账**：Rust 容器在计时语句结束前 drop，MoonBit 由引用计数在计时闭包内释放
  （含全局 sink 替换旧值）；Go 与 Lx 由 GC 延迟回收，单次调用通常不承担释放成本。
- **`json/parse` 数据结构**：Rust `serde_json::Value` 用 `BTreeMap + owned String`；Lx `Json::Object`
  为 `Vec<(str, Json)>` 且字符串/数字直接切片源文本；Go 为 `map[string]any`，MoonBit 为 `@json.Json`。
- **`json/stringify` 吞吐分母**：四语统一用输入文档字节数，而非实际输出字节数（当前文档输出长度一致）。
- **执行模型**：Lx 每个 `#[bench]` 单独起进程，其余三语单进程连跑，warmup 可缓解但不完全等价。
- **Go `json/parse` setup**：返回 `[]byte`，`string → []byte` 转换在计时区外。

`bench_str.lx` 等文件也可由 `lx test` 之外的 `lx check examples/bench` 正常检查；`#[bench]` 函数不会被 `lx run` 调用。
