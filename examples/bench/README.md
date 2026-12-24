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

常用命令：

```sh
lx bench examples/bench
lx bench examples/bench/bench_json.lx --verbose
lx bench examples/bench --json /tmp/bench.json
lx bench examples/bench --save-baseline /tmp/bench.base
lx bench examples/bench --baseline /tmp/bench.base --threshold 5
lx bench examples/bench --allocs
```

## 与 Rust 并排对比

根目录的 `bench-compare.sh` 会依次运行 Lx 与 Rust 的同名基准（均使用同一预算，
Lx 以 `-j 1` 串行运行），在 stdout 打印并排表格，并逐项给出 Rust 相对 Lx 的
快/慢百分比（按 `median_ns` 计算）：

```sh
./bench-compare.sh
./bench-compare.sh --samples 3 --warmup-ms 10 --sample-ms 5   # 快速冒烟
./bench-compare.sh --samples 10 --warmup-ms 100 --sample-ms 50
```

脚本默认预算与 `lx bench` 一致（samples=10、warmup-ms=100、sample-ms=50）；
Rust 侧是独立 Cargo 包（`examples/bench/rust/`），默认使用 `release` 配置
（`opt-level=2`、`codegen-units=1`），避免污染根工作区的 `Cargo.lock`。
两侧口径逐项对齐：`vec/push` 的 setup 都用容量 1000 的零填充 `Vec<i64>`
（Lx 为 `Vec::filled(1000, 0i64)`），`sort/256 str` 都用字符串长度作为标量结果。

`bench_str.lx` 等文件也可由 `lx test` 之外的 `lx check examples/bench` 正常检查；`#[bench]` 函数不会被 `lx run` 调用。
