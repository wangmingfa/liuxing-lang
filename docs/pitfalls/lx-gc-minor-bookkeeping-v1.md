# lx GC 分代 minor 簿记 O(新生代) 与 keepbuf 老条目位图

## 背景与验收目标

阶段 3 的非移动分代让 minor 只标记新生代与记忆集里的老对象，但 `lx_gc_objs` 仍混存全部对象、`lx_gc_build_starts`/`lx_gc_rebuild_old` 每轮重建，阶段 3 实测老年代 20 万 `Node` + 80MB 新生垃圾场景 minor 模式 0.81s、major 模式 0.21s，验收要求该场景 **minor 总耗时不超过 major 模式**。目标是不改变地址稳定与原有 GC 语义，把 minor 的清标记、清扫、哈希/起点索引维护与根扫描都收敛到 O(新生代)。

## 测量 / 复现口径

- 2026-12-27，worktree 分支 `perf/gc-minor-bookkeeping`（基于 `ff20545b`），debug `lx`，默认 `lx build`；`LX_BUILD_CACHE_DIR` 用独立目录避免缓存串味。
- 基准 `/tmp/gc-bench/node_churn.lx`：先用 `make_node` 向 `Vec<Node>` 压 20 万个 `Node`（每个含两个 16 字节字符串，共约 40 万老字符串指针），再 `churn(4000, 20000)` 每轮分配 20KB 新生字符串共 80MB。
- 两套编译（`LX_GC_THRESHOLD`/`LX_GC_NURSERY` 是编译期替换，必须分别 `lx build`）：
  - minor 模式：`LX_GC_THRESHOLD=1000000000 LX_GC_NURSERY=1048576`
  - major 模式：`LX_GC_THRESHOLD=20000000 LX_GC_NURSERY=1000000000`
- 运行 `LX_GC_STATS=1` 取统计行，墙钟 `/usr/bin/time -p`，输出与基线 `cmp`；机器负载会影响绝对时间（同一二进制前后可差 30%），对比取相邻交替运行。

## 现象与证据

- 优化前（`ff20545b` + 阶段 4 表拆分但未处理 keepbuf）stats 完全一致：
  - minor 模式：119 次 minor、`minor_ns` ≈ 3.7–4.1s（均 ~33ms/次）、墙钟 4.3–4.5s
  - major 模式：8 次 major、`major_ns` ≈ 0.50s、墙钟 0.94s
- 对生成 C 插桩分段（119 次 minor 合计）：mark ≈ 0.95s（占 ~86%）、clear 0.9ms、wb 97ms、sweep 2.4ms、tab memset 24ms、sort 20ms、oldtab sync 24ms、merge 6ms。簿记本身经拆表已经降到 ~66ms，剩余热点全在 mark。
- mark 计数（119 次累计）：`lx_gc_mark_word` 调用 52.6M 次，其中 `keepw=42.1M`（keepbuf 每轮 ~35 万条）、`oldhit=45.5M`、`younghit=0.81M`、`find=0`。即绝大多数调用是对 keepbuf 中早已晋升为老对象的字符串指针做哈希查找，查到老对象再直接跳过。
- 根因：`lx_make_node` 这种没有词法块的简单函数不发射 `scope_push/pop`，`lx_str_repeat` 内 `lx_gc_new_raw` 的 `lx_gc_keep` 会把 40 万字符串指针记在 `main` 整个作用域的 keepbuf 里直到程序结束；原 minor 每轮都全量扫 keepbuf 并对每个字做 `lx_gc_slot`（先查新生代表，未命中再查老年代哈希）。这些条目指向的老对象在非移动分代下永远保持老年代身份、条目值在作用域弹出前也不变，重复判定是纯浪费。

## 改动与效果

- 运行时（`crates/lx/src/codegen.rs` 内嵌 C runtime）：
  - 阶段 4 拆表：`lx_gc_objs` 只存新生代；`lx_gc_old` + `lx_gc_old_new`（晋升增量，minor 只排序增量并在达到基准一半时线性归并）；`lx_gc_oldtab` 老年代常驻精确哈希（增量插入、装载超 7/10 整表重建）；`lx_gc_old_owner` 基准+增量各二分；`lx_gc_starts` 按需构建（minor 只含新生代、major 含全堆）；major 把全部存活对象收进 `lx_gc_old` 并重建索引。
  - keepbuf 位图：`lx_gc_tls` 新增 `uint64_t *keep_old`（1 位/条目，随 keepbuf 扩容、线程退出释放），压入统一走 `lx_gc_keep_put` 清位；`lx_gc_mark_word` 改为返回 1/0 区分「不可能再指向新生代（非堆内/未命中/老对象）」与「命中新生代」；minor 的 `lx_gc_scan_keeps` 对返回 1 的条目置位，后续按 64 位掩码整字跳过；major 仍全量扫描 keepbuf，兜根语义不变。
- 效果（相邻交替运行）：
  - minor 模式：119 次 minor、`minor_ns` ≈ 0.19s（均 ~1.6ms/次，较优化前 -95%）、墙钟 0.57–0.58s
  - major 模式：8 次 major、`major_ns` ≈ 0.53s、墙钟 ~1.0s
  - 输出与全部统计字段（`runs/live/committed/freed/peak/reused/pool/minor/major/promoted`）与基线逐字节一致，minor 总耗时已低于 major 模式。
- 回归：`cargo test -p lx --bin lx` 777 绿（新增 `gc_minor_bookkeeping_is_young_only`），GC 相关集成套件全绿。

## 失败尝试与边界

- 不能把 keepbuf 老条目删掉或搬进永久列表来「减根」：keepbuf 条目是兜根，major 仍必须扫到；作用域 pop 依赖 `keep_n` 水位回退，搬到别处会让循环内的临时指针永久根化而泄漏。原位 1 位位图只跳过 minor 判定、保留 major 语义，是最小且安全的改法。
- 不能依赖 `lx_gc_slot` 先查新生代表来做快速拒绝：40 万条老指针每次都 miss 新生代哈希再查老年代哈希，两次随机访存正是 ~22ns/次 的来源；位图把重复判定摊到条目生命周期一次。
- 位图判定后条目值不会变回新生代（非移动、OLD 位不复位；新压入清位），因此无需 generation 校验；若未来引入对象移动/老年代压缩需重新审视该假设。
- 记忆集仍是老对象粒度（大老对象字段写入会扫整个 payload），卡页/槽位细化是独立后续项；`lx_gc_oldtab_sync` 每次 minor 仍有少量摊还插入成本，但已不在热点。

## 后续可复用清单

1. 改 minor 卡顿时先分段/计数插桩，确认热点在 mark、簿记还是索引同步，不要凭直觉优化 sweep。
2. 保守根缓冲（keepbuf）跨长作用域会累积大量重复老指针：为「已判定非新生代」的条目加快路径位图，比每轮做哈希查找便宜两个数量级。
3. 任何跳过根条目的优化都要保证 major 仍能扫到它，且作用域水位回退后新条目必须重置标记位。
4. 固定场景验收要分别构建 minor/major 二进制（GC 参数进 codegen 缓存键），并交替运行降低机器负载对绝对耗时的影响。
