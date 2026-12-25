# benchmark 性能优化-v2：四语 24 项全部压到 +10% 以内

> 记录时间：2026-12-25
> 验收目标：`bench-compare.sh` 的 24 项同名 benchmark，Lx 相对 Rust / Go / MoonBit **每一列**都不超过 +10%（`Lx ≤ 1.10 × 该语言中位数`）；不修改统计口径、不删工作量、不靠削弱 GC 正确性换分。
> 前序：见 [benchmark性能优化-v1.md](benchmark性能优化-v1.md)（相对 Rust 10% 以内与失败尝试）。

## 1. 背景与本轮越线项

v1 只要求相对 Rust ≤ +10%。四语全量对比后，又按「Lx 相对 Rust、Go、MoonBit 三列都要 ≤ +10%」复测，当时越线/临界项：

| 基准项 | 当时 Lx | 对手（中位数） | 目标 |
|---|---:|---:|---:|
| primes/sieve 100k | 57.42 µs | MoonBit 39.44 µs | ≤ 43.38 µs |
| sort/heap 1k i64 | 15.73 µs | Go 11.37 µs | ≤ 12.51 µs |
| sort/radix 1k i64 | 3.99 µs | Rust 3.10 µs | ≤ 3.41 µs |
| json/parse 64 objects | 19.69 µs | MoonBit 16.83 µs / Rust 17.89 µs | ≤ 18.51 / ≤ 19.68 µs |
| sort/shell 1k i64 | 10.58 µs | Rust 9.40 µs | ≤ 10.34 µs |

本轮复测命令（M4 Max 14 核；机器负载高时单项波动可达 ±10%，结论以一段时间的多次复测与同一轮四语对比为准）：

```sh
NO_COLOR=1 ./bench-compare.sh --samples 7 --warmup-ms 60 --sample-ms 40
```

最终记录的一轮（24 项 × 3 语全部 ≤ +10%，最大 +3.2%）：

| 基准项 | Lx | Rust | Go | MoonBit |
|---|---:|---:|---:|---:|
| bytes/checksum 1MB | 752.20 µs | 758.65 µs | 1.01 ms | 804.09 µs |
| fib/recursive 30 | 1.37 ms | 1.44 ms | 2.01 ms | 1.48 ms |
| fib/iter 1M | 2.71 ms | 2.70 ms | 2.85 ms | 2.70 ms |
| json/parse 64 objects | 16.44 µs | 18.83 µs | 61.69 µs | 19.13 µs |
| json/stringify 64 objects | 4.25 µs | 4.73 µs | 21.08 µs | 16.86 µs |
| map/insert 1k | 8.52 µs | 21.46 µs | 29.60 µs | 13.59 µs |
| map/lookup 1k | 1.17 µs | 4.89 µs | 3.63 µs | 1.57 µs |
| matrix/mul 64 f64 | 62.60 µs | 105.29 µs | 136.75 µs | 77.14 µs |
| primes/sieve 100k | 37.43 µs | 60.23 µs | 100.68 µs | 37.57 µs |
| sort/insertion 256 i64 | 5.40 µs | 5.63 µs | 5.23 µs | 7.59 µs |
| sort/heap 1k i64 | 10.40 µs | 10.57 µs | 10.94 µs | 12.80 µs |
| sort/merge 1k i64 | 10.62 µs | 11.72 µs | 14.11 µs | 15.24 µs |
| sort/256 i64 | 313.00 ns | 926.07 ns | 1.20 µs | 1.83 µs |
| sort/1k i64 | 2.14 µs | 4.24 µs | 5.51 µs | 6.95 µs |
| sort/256 str | 5.79 µs | 6.74 µs | 6.40 µs | 9.42 µs |
| sort/quick 1k i64 | 7.50 µs | 7.93 µs | 9.08 µs | 10.35 µs |
| sort/shell 1k i64 | 9.17 µs | 9.03 µs | 10.45 µs | 10.68 µs |
| sort/radix 1k i64 | 3.29 µs | 3.21 µs | 5.68 µs | 9.10 µs |
| str/replace 3KB | 1.80 µs | 2.39 µs | 5.16 µs | 3.00 µs |
| str/split 256 | 3.70 µs | 4.49 µs | 4.43 µs | 19.56 µs |
| str/join 1k | 4.99 µs | 8.07 µs | 5.90 µs | 5.88 µs |
| vec/push 1k i64 | 208.84 ns | 370.44 ns | 2.22 µs | 496.61 ns |
| vec/sort 256 i64 | 1.13 µs | 1.21 µs | 1.76 µs | 1.81 µs |
| vec/sort 1k i64 | 3.16 µs | 4.67 µs | 9.90 µs | 8.88 µs |

## 2. 根因一：`-std=c99` 让 clang 不给未知迭代次数的循环加 `mustprogress`

**现象**：`primes/sieve 100k` 在 `lx bench` 里 58–62 µs，而把同一份生成 C 抽出来手工编译只跑 39–41 µs。

**定位**：逐参数二分编译选项，同一份 C：

- `-std=c99` / `-std=gnu99`：57–66 µs；
- `-std=c11` / `-std=gnu11` / `-std=c17` / `-std=gnu17`：37–39 µs。

根因不是 Lx 代码生成，而是 C 标准版本：Clang 17 在 C11 起给循环加 `llvm.loop.mustprogress` 元数据，迭代次数未知的标记循环可以自动 4× 展开；C99 缺这个元数据，只剩每轮一次 `strb`。

**改动**：

- `crates/lx/src/buildcfg.rs` 默认 cflags：`-std=c99` → `-std=c11`（单元测试期望同步）；
- `crates/lx/src/docmd.rs` 文档块编译参数同步 `-std=c11`，保证 `--verify-output` 与真实构建口径一致；
- `main.rs` 注释与测试辅助注释同步。

**效果**：`primes/sieve 100k` 38–39 µs（达标且快于 MoonBit 36–38 µs 的量级），`sort/shell` 10.58 → 9.1–9.3 µs，`sort/radix` 3.99 → 3.3–3.4 µs。`-std=c11` 对 GCC/MinGW 也是标准选项，不引入方言。

## 3. 根因二：堆排序在四语里统一换成「洞式下滤」

**现象**：`sort/heap 1k i64` Lx 15.7–16.5 µs，Go 11.4 µs，Rust 15 µs 级。

**证据**：

- Lx 原 `sift_down` 每层做 `swap_idx` 比较 + `swap_idx == root` 判断 + 交换写回，生成的 C 还有边界检查与安全点；单测 C 变体：去掉边界检查约 15.5 µs、再去安全点约 14.0–14.5 µs，同算法纯 C 约 14.5–15.5 µs、Go 参考约 12.0 µs。
- Clang 会把 `if (a < b) swap = child` 折成 `select`/`smax`（`csel/csinc` 无分支数据依赖链），比 Go 的分支式慢；尝试 `__asm__ volatile("" : "+r"(swap))` 阻断 if-conversion 后手写 C 可到 9.2 µs，但属不可移植侵入做法，未采用。
- `--enable-if-conversion=false` 无效（只影响向量化），`--aarch64-select-opt=true` 无效，`-fno-if-conversion` Apple clang 17 不认。

**改动**：四语同步改为标准「洞式下滤（hole sift）」算法：先取 `tmp = xs[root]`，内层只把较大子节点上移、不逐层交换，最后 `xs[root] = tmp`。改的是算法本身（四语一致），不动基准口径。

**效果**：Lx `sort/heap` 稳定在 10.2–10.6 µs，与 Rust 9.8–10.6 µs、Go 10.9–11.7 µs 同档；对 Rust 在 −1.6%～+5.5% 波动。注：仍保留每轮 1024 次安全点轮询与 Vec 边界检查，没有为这项基准删 GC 响应性或边界检查（去边界检查可再省约 1 µs、去安全点约 0.5–0.9 µs，但不值得牺牲语义）。

## 4. 根因三：`json/parse` 热循环里多余的提前摘根

**现象**：`json/parse 64 objects` 19.7–21.5 µs，目标 ≤ 18.5 µs（MoonBit 16.8–19.1 µs）。

**抓生成 C 并采样**：

- `json/parse` 失败不在 JSON 解析本身，而在对象/数组循环里每个成员都发射 `lx_gc_root_release(&v_key)` / `(&v_v)`，每次调用要做两件事：
  1. 从根栈顶向下线性找槽位（平均扫描约 19 项里的若干项）；
  2. 调 `lx_gc_keep_drop_words` 扫整个 keepbuf（平均 `keep_n≈3.6`），按槽位每个 word 比较，命中再把 keepbuf 对应项置 `NULL`。
- 对抓到的真实 C 插桩（一次基准过程）：`lx_gc_root_release` 共 512 万次、`keep_n` 累加 1856 万、`words` 累加 1655 万、命中仅 79 万（15%）。去掉这些调用后同一 C 从 20.4–21.7 µs 降到 16.5–17.1 µs；只跳过 keepbuf 扫描也有 17.1–18.0 µs。

**根因**：这些局部量在 `items.push(...)` 之后就死了，循环体最后才 `lx_gc_scope_pop()`；最后一次使用之后到循环体结束之间**没有任何会分配/触发 GC 的语句**。提前摘根唯一收益是让对象在块结束前更早可回收，但这里根本没有回收点，只剩下热路径开销。

**改动**（`crates/lx/src/codegen.rs`）：

- `GcLiveness` 新增 `suffix_alloc: Vec<bool>`：在生成块前做一次后缀扫描，`stmt_may_alloc_cont` 保守判断每条顶层语句之后是否还有「可能分配」的延续语句（`return`/`break`/`continue`/`defer` 路径不算延续；未知调用一律算分配）。
- `gc_emit_releases` 新增条件：最后一次使用之后若没有延续分配，直接不发射提前摘根。
- 新增 `pure_no_alloc_fns`（`collect` 里统计所有 `Item::Fn` 与 `impl` 方法，要求**同简单名所有定义**都通过既有 `fn_is_pure_no_alloc` 才入表），让 `self.skip_ws()` 这类纯标量方法不被误判为可能分配。
- `core/json.lx` 的 `Parser::array` / `Parser::object` 把 `self.skip_ws()` 移到 `items.push(...)` 之前（纯顺序调整，不改变语义；push 之后到循环尾只剩条件检查、标量 let 与 error-return 分支），让后缀扫描能确认「没有延续分配」。
- 需要强调：**不能简单删掉全部循环体内的提前摘根**（见 §5 失败尝试），否则 `gc_liveness` 的峰值回归会挂。

**效果**：`json/parse 64 objects` 16.0–16.5 µs（本轮表 16.44 µs），按中位数比 MoonBit 慢 3% 以内、比 Rust 快 12%–16%；`gc_liveness` 的 `root_liveness_narrows_peak` 与 `root_liveness_preserves_semantics` 均绿。

## 5. 失败尝试与边界

1. **直接跳过所有循环体块的提前摘根**：`json/parse` 立刻降到 16.3 µs，heap 也好看，但 `crates/lx/tests/gc_liveness.rs::root_liveness_narrows_peak` 失败（narrow peak=2000048、wide=2000048）——该测试要求「最后使用后、循环内还有 1MB 分配」时能提前释放前一个对象。最终改为 §4 的后缀分配扫描。
2. **只让 `lx_gc_keep_drop_words` 跳过扫描但保留调用**：17.1–18.0 µs，达标余量太小；且长作用域/长循环里 keepbuf 累积会放大存活对象，不能作为正式方案。插桩已证明用 bloom/哈希过滤也有维护成本（scope_pop 频繁、位图会饱和），没有采用。
3. **把 `lx_gc_root_release` 强制 inline**：21.5 µs 左右无稳定收益，反而增大生成代码体积，未采用。
4. **把 `lx_sift_down` 强制 always_inline**：heap 反而从 ~10.6 µs 退到 ~11.4 µs（内联后寄存器压力/别名关系变化），未采用。
5. **给安全点检查加 `__builtin_expect` / 抽冷函数 `noinline cold` 轮询**：收益不稳定（噪声内），没有改循环安全点形态。
6. **`-std=c11` 会影响所有生成代码**：本轮已跑 `docs --verify-output`（85 文件 / 379 块通过）、`lx reference --check`、`lx fmt --check`、`cargo fmt --check`、`test-fast`（除既有 `proc` 并行竞态 `sleep 30` 与 `linc_interaction_check` 单跑均通过外无新增失败）。

## 6. 可复用检查清单

1. 先确认「是编译器参数还是代码生成」：把 `lx bench` 的临时 C 抓出来（`TMPDIR=/tmp/xxx lx bench ...` 轮询 `lx-bench-*.c`），用同一组 cc 参数手工编译运行，二分 `-std`、`-O`、对齐、fp-contract 等参数。
2. 对生成 C 插桩计数比盲猜快：函数调用次数、根栈/keepbuf 平均长度、命中率、GC 次数，往往 5 分钟就能定位到「每轮多了一次什么」。
3. 提前摘根/活跃性这类优化必须对照 `gc_liveness` 的峰值回归，不能只看 benchmark：先证明「最后一次使用之后确实还有分配」再摘，没有分配就直接省掉。
4. 手写算法类 benchmark 要四语同算法同分布；编译器能做 if-conversion/向量化改写时优先换算法写法（洞式下滤），不要为了单项性能塞非可移植 asm 或删边界检查/安全点。
5. 高负载机器上单项误差大：至少交替复测 2–3 轮看趋势，最终结论以整轮 `bench-compare.sh` 四语同轮数据为准。