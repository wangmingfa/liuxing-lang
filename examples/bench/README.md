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

`bench_str.lx` 等文件也可由 `lx test` 之外的 `lx check examples/bench` 正常检查；`#[bench]` 函数不会被 `lx run` 调用。
