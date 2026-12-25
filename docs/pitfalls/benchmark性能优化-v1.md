# benchmark 性能优化-v1：24 项相对 Rust 压到 10% 以内

> 记录时间：2026-12-24（12-25 整理）
> 相关提交：`6783f3d`、`d321c12`、`d312754`、`e72da1d`
> 验收目标：`bench-compare.sh` 中 24 项同名 benchmark，Lx 相对 Rust 不超过 +10%；不修改统计口径，不靠删工作量或失真保活达标。

## 1. 背景与验收口径

项目用同一套协议对比 Lx、Rust、Go、MoonBit 四门语言：

- 每项 benchmark 使用四语同名实现，数据生成公式、规模和保活口径一致；
- 计时使用 21 次时钟读数中位数扣除 overhead，再校准到 `sample_ms` 量级；
- 先跑 `warmup_ms` 热身，再按 `samples` 批采样，分位数使用线性插值；
- 四语都用各自的防优化屏障保护结果（Lx 的 `black_box` 落到 C `volatile` 读写）；
- Lx 用 `lx bench` 默认 `-O2`；Rust `opt-level=2`；Go 默认优化；MoonBit `--target native --release`。

本轮统一复测命令：

```sh
NO_COLOR=1 ./bench-compare.sh --samples 7 --warmup-ms 60 --sample-ms 40
```

机器是 M4 Max 14 核，机器负载高时单项会有约 ±10% 波动；结论以同一时段四语交替测量、并尽量多次复测为准。早期曾出现「单看一次数字就下结论」导致把噪声当回归的情况，后续都要求至少复跑一次并对照生成的 C 代码。

最终记录的一轮结果（合并分代 GC 后的 `d312754` 代码，24 项全部 ≤ +10%）：

| 基准项 | Rust | Lx | Lx 相对 Rust |
|---|---:|---:|---:|
| bytes/checksum 1MB | 841.17 µs | 741.09 µs | -11.9% |
| fib/recursive 30 | 1.26 ms | 1.35 ms | +7.7% |
| fib/iter 1M | 2.49 ms | 2.48 ms | -0.5% |
| json/parse 64 objects | 18.72 µs | 20.40 µs | +8.9% |
| json/stringify 64 objects | 4.38 µs | 3.66 µs | -16.5% |
| map/insert 1k | 18.97 µs | 7.93 µs | -58.2% |
| map/lookup 1k | 4.57 µs | 1.05 µs | -76.9% |
| matrix/mul 64 f64 | 102.32 µs | 60.76 µs | -40.6% |
| primes/sieve 100k | 55.50 µs | 57.11 µs | +2.9% |
| sort/insertion 256 i64 | 5.57 µs | 4.89 µs | -12.3% |
| sort/heap 1k i64 | 17.54 µs | 16.68 µs | -4.9% |
| sort/merge 1k i64 | 11.23 µs | 11.58 µs | +3.1% |
| sort/256 i64 | 898.03 ns | 338.49 ns | -62.3% |
| sort/1k i64 | 3.99 µs | 2.38 µs | -40.4% |
| sort/256 str | 6.29 µs | 5.61 µs | -10.9% |
| sort/quick 1k i64 | 7.24 µs | 7.15 µs | -1.3% |
| sort/shell 1k i64 | 8.54 µs | 8.67 µs | +1.5% |
| sort/radix 1k i64 | 3.16 µs | 3.17 µs | +0.3% |
| str/replace 3KB | 2.28 µs | 1.70 µs | -25.7% |
| str/split 256 | 4.19 µs | 3.54 µs | -15.4% |
| str/join 1k | 7.65 µs | 4.66 µs | -39.2% |
| vec/push 1k i64 | 336.69 ns | 206.97 ns | -38.5% |
| vec/sort 256 i64 | 1.10 µs | 1.10 µs | -0.5% |
| vec/sort 1k i64 | 4.59 µs | 3.08 µs | -33% |

## 2. 最大根因：循环安全点的逐轮开销

Lx 的 GC 需要让长循环在回边响应停世请求，最初生成形态是在每轮循环里检查安全点。即使大多数循环是不可达 GC 的纯计算，也会留下：

- 每轮一次安全点计数/加载与分支；
- 安全点调用的寄存器保存/恢复；
- 循环出口的 panic/defer 清理检查；
- 逐轮边界检查让 clang 难以把循环向量化。

对 benchmark 里的纯计算循环，这是最主要的差距来源，不是语言语义本身。

### 优化方式

1. **安全点计数改倒计数**：循环回边不再每轮做复杂判断，统一 1024 轮一个窗口。
2. **clang 下安全点调用加属性**：`LX_SAFEPOINT_ATTR` 在 clang 下使用 `__attribute__((noinline, preserve_all))`，避免安全点调用把循环热变量的寄存器全部打散；非 clang 保留 `noinline`。
3. **无 panic 函数裁掉出口清理检查**：函数不包含 panic/defer 等可能中断正常路径的构造时，不再生成冗余的清理检查。
4. **可证明无提前退出的循环加 `#pragma clang loop unroll_count(4)`**：只在循环体没有 early-exit 时加；嵌套循环只对合适层级加，避免过度展开导致代码膨胀。

位置：`crates/lx/src/codegen.rs` 的 `LX_SAFEPOINT_ATTR`、`lx_gc_safepoint` 生成逻辑与循环生成路径。

## 3. Vec 下标/写入循环的分块快路径

### 3.1 下标只读循环与归约

`try_gen_vec_index_while` 识别「单下标变量 + Vec 只以 `v[j]` 出现」的 `while` 循环。优化前每轮既做边界检查又做安全点检查，clang 很难把它变成与 Rust/LLVM 一样的紧凑 `for`。

改动要点：

- 外层按 1024 轮分块，每块只在进入时检查一次安全点；
- 内层生成一个普通 `for` 循环，索引步长与边界对齐 Rust/LLVM 的形态；
- `block_non_idx_assigns_are_chunk_safe` 允许循环体内只对非索引局部变量做标量更新；
- `expr_pure_scalar_with_vec_read` 允许只读 Vec 元素参与的标量表达式，例如字节校验和、`primes/sieve` 的计数归约；
- 不再只有「纯拷贝」能走快路径：sieve 的加法归约和 checksum 的标量读取都进入分块路径。

### 3.2 大函数 `noinline` 是必要的防退化手段

分块循环生成的函数体较大，inline 进 benchmark 调用者后，clang 在整个大函数里做寄存器分配，热循环反而多出每轮的寄存器搬运。把这类生成函数标成 `LX_NOINLINE_ATTR` 后，checksum 类函数从约 900 µs 降到约 730 µs，与 Rust 持平。

这是一个容易误判的点：**不是越 inline 越快**。应优先看生成 C 的热循环，确认 clang 是否把循环内联进了巨大调用者，再决定 `noinline`。

### 3.3 Vec push 的分块与写屏障

`try_gen_vec_push_while` 保留 push 循环分块快路径；合并分代 GC 后，对指针元素补上元素写屏障，对纯标量元素不生成多余屏障。这里曾有冲突：分块快路径和新增 GC 写屏障同时存在时，必须保证指针元素仍逐元素屏障，否则 minor GC 漏标。

## 4. 递减 while 与排序类基准

`try_gen_vec_desc_while` 为插入排序、希尔排序等的递减内循环提供守卫快路径：进入前证明下标范围，快路径用 unchecked 访问。

但条件是 `a && b` / `a || b` 的递减循环（典型是 `sort/shell`）不适合生成双路径守卫：

- 外层每次迭代都要重算守卫并分支；
- 双份循环体让寄存器压力增大；
- 实测把这种条件直接返回 `None`，走单层带提升的检查循环更稳，shell 从约 11 µs 降到约 8.6 µs。

因此这条快路径的边界是「条件本身简单、收益明确」；复杂逻辑条件应保守退回普通循环。

## 5. 编译器参数与浮点语义

- bench 编译加入 `-falign-loops=16`，让热循环入口对齐 16 字节；
- 加入 `-ffp-contract=off`，与 Rust 的浮点收缩行为对齐，避免 FMA 融合造成浮点基准语义差异；
- 这些参数只用于 bench 生成的 C 编译，不改变语言本身的优化级别约定。

## 6. 合并分代 GC 后的性能回归

合并 main 的分代 GC（写屏障、`lx_gc_old`、minor/major 统计、默认 nursery 阈值）之后，benchmark 出现明显回归：

- `json/parse` 约 +99%；
- `map/insert` 约 +121%；
- `str/split` 约 +36%。

### 6.1 根因

1. **Map 模板对 i64 键/值也无条件发 `lx_gc_wb_region`**：标量 Map 根本不需要 GC 写屏障，却每次插入都做按槽位地址的二分查找。
2. **`lx_gc_wb_region` 走通用路径**：每次写屏障都先进入老年代集合查询；大堆下代价很高。
3. **普通局部变量槽也发写屏障**：栈上局部/全局槽本身就是 GC 根，每轮都会被扫描，不需要写屏障。
4. **默认 nursery 只有 64 KiB**：小堆分配密集的 benchmark 频繁触发 minor GC，簿记成本超过收益。
5. **`lx_gc_rebuild_old` 重建老年代集合后未排序**：`old_owner` 依赖二分查找，排序缺失会导致查找错误（不仅是慢，还是正确性隐患）。

### 6.2 修复

- 新增 `lx_gc_wb_buf(payload)`：Vec 的 data、Map 的 keys/vals/ord 已知由 GC 持有，直接看缓冲区头部的 `OLD` 位，免除按槽位地址查老年代集合。
- `lx_gc_wb_region` 增加堆地址区间 `[lx_gc_heap_lo, lx_gc_heap_hi)` 快速拒绝，栈地址和普通 malloc 句柄直接返回。
- 生成端对纯局部/全局标识符槽位跳过写屏障；Map 模板按 `needs_root(K/V)` 条件生成屏障，标量键/值不再生成无条件屏障。
- `lx_gc_rebuild_old` 内对 `lx_gc_old` 执行 `qsort`（按对象起始地址），保证 `old_owner` 二分查找正确。
- full/minor collector 进入时重置 `starts_ready = 0`、`fc_queries = 0`，保留懒起点索引的按需构建语义。
- 默认 nursery 改为 1 MiB（下限 16 KiB，`LX_GC_NURSERY` 仍可覆盖）；小堆启动先用 major，待 major 阈值自适应增长后再由 minor 承担短停顿，避免启动阶段高频 minor。

修复后 `map/insert`、`map/lookup`、`json/parse`、`str/split` 恢复到相对 Rust 持平或更快。相关同步文档：`docs/design/流星语言GC演进设计-v1.md`、`docs/tutorial/18.runtime.md`。

## 7. 失败尝试与不要重复踩的坑

1. **直接去掉嵌套循环外层 unroll**：`sort/shell`、`sort/radix` 会退化。外层展开对某些嵌套循环的地址计算有帮助，不能一刀切删除。
2. **给 `lx_gc_safepoint` 加 `#if` 条件编译**：安全点运行时代码会被 `csplit::externalize_runtime` 拆成独立片段，`#if` 容易拆坏；平台差异应走函数前的宏（`LX_SAFEPOINT_ATTR`），不要直接包 `#if`。
3. **给递减 while 的 `_ld` 指针加 `restrict`**：对 shell 没有稳定收益，反而增加生成分支复杂度，最终未采用。
4. **仅靠降低默认 nursery 阈值**：更小的 nursery 会让 minor GC 更频繁，分配密集基准抖动更大；应结合 major/minor 自适应和默认 1 MiB 的启动策略。
5. **直接删掉 `lx_gc_rebuild_old` 的排序**：`old_owner` 二分依赖有序，删掉会从性能问题变成正确性问题；要优化应改索引结构，不能省排序。
6. **把安全点计数改回逐轮检查或只改计数器不改调用约定**：只能消掉一部分计数开销，安全点调用的寄存器保存/恢复仍在；需要同时处理调用属性和循环形态。

## 8. 基准真实性方面的踩坑

性能优化必须建立在真实负载上，不能靠统计或保活漏洞「达标」：

- `vec/push` 早期只返回 `xs.len()`，四语编译器都可能把循环优化成一次预分配/批量写入，测到的是编译器优化能力而不是 `push` 单次开销。结果必须依赖元素内容（例如访问末元素/求和/校验和），并保活容器。
- 容器类基准不能只保留标量长度；`str/split` 这类把整个容器交给 `black_box` 的项要确认四语口径一致，不能只在一门语言里保活。
- `json/parse` 要关注底层库语义差异（例如 Rust `serde_json::Value` 默认 `BTreeMap`、Go `any` 是 `map[string]any`），不要把库实现差异全算成语言差异。
- 四语必须对齐子串/字符切分等语义（如 `split(' ')` 与 `split(" ")`），否则测的不是同一个 workload。
- Lx 每项 `#[bench]` 单独起进程，Rust/Go/MoonBit 通常单进程连跑；warmup 能缓解但不能完全消除冷启动和堆状态差异，跨语言结论要留出噪声余量。

## 9. 可复用检查清单

下次再做「相对 Rust 追平/压到 10%」类优化，按这个顺序排查：

1. **先看生成 C**：确认热循环是否每轮安全检查点、边界检查、panic 清理；看 clang 是否把循环内联进巨大调用者。
2. **对照 Rust 的循环形态**：Rust/LLVM 是否能向量化，Lx 的 C 循环是否被安全点或双路径守卫打断。
3. **区分固定开销与每轮开销**：安全点调用约定、写屏障、哈希查找是固定/每次操作开销；循环展开、`noinline`、`restrict` 是代码生成形态问题。
4. **GC 改动后单独复测分配相关项**：`map/*`、`json/parse`、`vec/push`、`str/split` 对写屏障与 nursery 最敏感。
5. **一次只改一个变量并交替 A/B**：机器负载高时，单独跑一次的前后对比不可靠；用同一条 `bench-compare.sh` 命令、相同 `samples/warmup/sample`。
6. **跑门禁**：`lx check docs/tutorial/*.md docs/design/*.md --verify-output`、`lx reference --check`、`lx fmt --check`、`cargo fmt --check`、AIGC 扫描；C 生成形态变化时检查相关 runtime/unwind 断言。
7. **记录失败尝试**：不要只写最终方案，把「为什么某个优化有效」和「为什么另一个无效」都留下，避免下一轮重复试验。

## 10. 验证结果

- `bench-compare.sh` 24 项相对 Rust 全部 ≤ +10%，最慢为 `json/parse` +8.9%、`fib/recursive` +7.7%；其余多项持平或明显更快（如 `map/lookup` -76.9%、`sort/256 i64` -62.3%、`vec/push` -38.5%）。
- 静态门禁：`lx check docs --verify-output` 85 文件 / 379 块通过，`lx reference --check`、`lx fmt --check`、`cargo fmt --check`、AIGC 检查通过。
- 全量 `scripts/test-fast.sh` 在合并后仅命中已知的 `net_udp_unix::unix_scm_rights_async_roundtrip_and_errors` 偶发抖动（单独运行通过，合并前 main 也会出现）；其余测试二进制通过。该问题与本次优化无关，后续可按独立缺陷继续排查。