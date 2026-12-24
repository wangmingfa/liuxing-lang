# Liuxing 基准套件（`examples/bench/`）

`lx bench` 用子命令运行 `#[bench]` 函数；每个 `#[bench]` 单独起进程，默认 `LX_OPT_LEVEL=2`。
套件按 core 能力分文件：

| 文件 | 覆盖 |
| --- | --- |
| `bench_str.lx` | `str.replace`（带吞吐）、`str.split` |
| `bench_vec.lx` | `Vec::push`（`bench_batched`）、`Vec::sort` 256/1k |
| `bench_map.lx` | `Map::insert`、`Map::get_or` 查找 |
| `bench_json.lx` | `json::parse`（带吞吐）、`json::stringify` |
| `bench_sort.lx` | i64 / str 排序（`bench_batched`，256/1k） |
| `bench_stress.lx` + `bench.sh` | 编译器全阶段压测（与 `lx bench` 独立的脚本） |
| `rust/` | 同名的 12 项 Rust 基准（同一套校准/热身/采样/统计协议，`opt-level=2`） |
| `go/` | 同名的 12 项 Go 基准（标准库 `encoding/json` / `slices` / `strings` / 原生 map，release 构建） |
| `moonbit/` | 同名的 12 项 MoonBit 基准（native / release；JSON 结果从 stdout 输出） |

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

根目录的 `bench-compare.sh` 会依次运行 Lx、Rust、Go、MoonBit 的同名 12 项基准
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

`vec/push 1k i64` 用四语典型的 `while i < 1000 { xs.push(i); i += 1 }` 循环，
返回最后一个已 push 的元素。**注意**：该负载测的是“循环构造 Vec”的整体性能，
Lx 代码生成对该固定形态有 `reserve + 连续区间写入` 特化，因此 Lx 的数字包含这项
编译器优化，不能解读为单次 `Vec::push` API 的微基准；后者需要另设负载，让循环边界
或 push 参数对编译器不可见。

数据分布已分化：`sort/256 i64` 与 `sort/1k i64` 用「每 8 个元素块内逆序」的近有序序列，
`vec/sort 256 i64` 与 `vec/sort 1k i64` 继续用 `(i * 1103515245 + 12345) % 2147483647` 的伪随机序列，
两组不再重复。

跨语言对比仍需留意以下系统性差异：

- **析构 / 回收记账**：Rust 容器在计时语句结束前 drop，MoonBit 由引用计数在计时闭包内释放
  （含全局 sink 替换旧值）；Go 与 Lx 由 GC 延迟回收，单次调用通常不承担释放成本。
- **`json/parse` 数据结构**：Rust `serde_json::Value` 用 `BTreeMap + owned String`；Lx `Json::Object`
  为 `Vec<(str, Json)>` 且字符串/数字直接切片源文本；Go 为 `map[string]any`，MoonBit 为 `@json.Json`。
- **`json/stringify` 吞吐分母**：四语统一用输入文档字节数，而非实际输出字节数（当前文档输出长度一致）。
- **执行模型**：Lx 每个 `#[bench]` 单独起进程，其余三语单进程连跑，warmup 可缓解但不完全等价。
- **Go `json/parse` setup**：返回 `[]byte`，`string → []byte` 转换在计时区外。

`bench_str.lx` 等文件也可由 `lx test` 之外的 `lx check examples/bench` 正常检查；`#[bench]` 函数不会被 `lx run` 调用。
