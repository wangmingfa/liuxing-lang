# 流星语言 GC 演进设计 v1

> 状态：设计稿（阶段 1、阶段 2 已落地）
> 日期：2026-12-24
> 关联：`docs/design/DESIGN.md` §13–20、`docs/tutorial/18.runtime.md` §18.4、
> `crates/lx/src/codegen.rs` 内嵌 C runtime

## 1. 背景

看板待认领池有一条 P3 汇总项：

> GC 无分代、无压缩/移动、无真正 safepoint，根是词法作用域式
> （教程 18.runtime.md:65、DESIGN §13–20）。

这条把四类不同性质的问题放在了一起，需要先拆开判断「哪些是真缺口、哪些是
有意的设计取舍」，避免为了「完整」二字过度设计。本文先盘点现状，再逐项给出
结论与分阶段计划。

## 2. 现状盘点

实现位于 `crates/lx/src/codegen.rs` 内嵌 C runtime 与代码生成侧：

| 维度 | 现状 | 位置 |
|---|---|---|
| 回收算法 | 非移动 Mark-Sweep，单代（无分代） | `lx_gc_collect_locked` |
| 标记精度 | 按 payload 逐字扫描（保守扫描堆内字，对象本身精确可知） | `lx_gc_mark_word` / `lx_gc_scan` |
| 对象识别 | 对象表 `lx_gc_objs` + 按起点排序的二分索引 `lx_gc_build_starts` / `lx_gc_find_containing` | 同上 |
| 根 | 编译期显式登记的栈槽区间（`lx_gc_push` / `lx_gc_keep` / `lx_gc_scope_push`）+ 全局根槽 + 刚分配对象按值兜根 | `lx_gc_mark_all` |
| 根生命周期 | 词法作用域式：块进入 `scope_push`、每条出口 `scope_pop`；阶段 2 起对块内普通 `let` 绑定做保守活跃性分析，最后一次使用后 `lx_gc_root_release` 提前摘根；函数形参/帧值槽常驻到函数返回 | `gen_block_impl_ctx` / `gc_emit_releases` / `lx_gc_root_release` |
| 安全点 | 分配、`keep`/`scope_pop`、运行时调用等 GC 操作点；多线程阻塞等待点 | `lx_gc_safepoint` |
| 停世 | STW：请求 → 等 `parked + safe_blocked >= others` → 持 `alloc_mtx` 回收 → 放行 | `lx_gc_collect_stw` |
| 触发 | 自适应阈值 `H_next = committed + max(committed × 50%, 1MiB)`，另支持 `LX_GC_MAX_HEAP` | `lx_gc_collect_locked` / `lx_gc_alloc_slow` |
| 分配器 | 16B 对齐；16B–512B 每 16B 一档；512B–32KiB 细档位；>32KiB 独立路径；空闲链复用 | `lx_gc_alloc_slow` / `lx_gc_alloc_impl` |
| 统计 | `LX_GC_STATS` 输出 runs/live/committed/freed/peak/threshold/reused/pool/blocked | `lx_gc_report` |

### 2.1 四个「无」逐项判断

**① 无分代**

- 现状：每次回收都扫全堆；存活堆大时回收成本随存活对象数线性增长。
- 是否真缺口：对当前语言形态（短生命周期脚本、工具、UI 事件循环、服务端请求）
  属于**性能优化项**，不是正确性缺口。自适应阈值已经把「存活堆大」时的回收频率
  压下来（阈值随 `committed` 增长），但单次 STW 时长仍随存活堆增长。
- 引入代价：需要写屏障（堆字段赋值、全局槽、根栈、FFI 回调、`Vec`/`Map` 内部
  写入全部要拦），或需要对象年龄位与晋升策略；同时非移动语义下「老年代满」
  仍要退化为全堆回收。收益依赖真实分配模式，当前没有 profile 证据。
- 结论：**暂不做**。先补可观测性（见阶段 0），有数据证明 STW 是瓶颈后再立项。

**② 无压缩/移动**

- 现状：对象地址稳定，内部指针（切片、字段指针、`Vec` 数据指针）长期有效。
- 是否真缺口：**不是**。语言当前明确依赖地址稳定：借用与切片可跨 GC 存活、
  `rawbuf` / FFI 把堆指针交给外部、`Map`/`Set` 键哈希与对象表索引、`lx_gc_find_containing`
  按地址区间解析内部指针。移动式回收需要全量指针更新（根、栈帧、堆字段、外部
  句柄、FFI 借出指针），会破坏 `rawbuf` 与 FFI 的地址承诺，属于语言语义级变更。
- 结论：**不做**。若未来要解决碎片，优先做 size-class 内的空闲块合并/整理或
  独立大对象路径，而不是移动对象。

**③ 无真正 safepoint**

- 现状：安全点只挂在「会碰 GC 的点」（分配、`keep`、`scope_pop`、运行时调用）
  与阻塞等待点；**纯计算循环回边没有安全点**。
- 是否真缺口：**是**，且是正确性问题。多线程下若某线程进入一个不含任何 GC 操作
  的长循环（例如 `while i < N { sum += a[i]; i += 1 }`，或 `try_gen_vec_push_while`
  的批量写入快路径），回收线程请求停世后会一直等 `parked + safe_blocked >= others`，
  该线程永远不会停车 → **STW 卡死**。单线程程序不触发停世，所以现有测试与基准
  没有暴露。
- 结论：**阶段 1 落地**。在循环回边插入轻量安全点检查，单线程零语义变化。

**④ 根是词法作用域式**

- 现状：块内中间对象保活到块结束（或下一轮回收）；函数形参/帧值槽保活到函数返回。
- 是否真缺口：**不是正确性缺口**，是内存驻留偏高。对长循环里逐轮创建临时对象的
  场景，如果临时对象绑定在循环外作用域或函数帧值槽里，会延迟回收；但循环体本身
  每轮有 `scope_push/pop`，块内临时量在轮末释放。教程 §18.4 已如实说明。
- 结论：**阶段 2 已落地**（活跃性收窄）：编译期块级保守活跃性分析在局部量最后
  一次使用后提前摘根，不改运行时根模型；只影响驻留量，不影响正确性。

## 3. 阶段划分

### 阶段 0：基线锚点与可观测性（随阶段 1 一起）

- 现有 `LX_GC_STATS` 已覆盖 runs/live/committed/freed/peak/threshold/reused/pool/blocked。
- 补一条多线程回归：一个线程跑纯计算长循环，主线程分配触发回收，验证不会卡死。
- 补一条单线程回归：循环内分配/保活行为与现有语义一致（`LX_GC_THRESHOLD=1`）。

### 阶段 1：循环回边安全点（本次落地）

**目标**：任何循环在每轮回边处都能响应停世请求；单线程路径无行为变化。

**运行时**：

- `lx_gc_safepoint` 标记 `__attribute__((noinline))`，保证调用是编译器内存屏障：
  根槽经 `volatile` 指针写入，调用点前后编译器不会把根槽值长期留在寄存器里。
  停车即承诺此前写入对回收者可见（HB 经 `park_mtx`）。
- 保留 `if (lx_gc_mt_load()) lx_gc_safepoint();` 快路径：单线程只多一次原子读，
  不进函数、不拿锁。

**代码生成**：

| 循环形态 | 插入点 | 说明 |
|---|---|---|
| `while` / `for` / `loop` 语句 | `gen_loop_body` 的 `lx_cont_<id>: ;` 之后 | 每轮正常回边与 `continue` 都经过；`break`/`return` 不经过 |
| `loop { break v }` 值循环（无值/有值两分支） | `gen_loop_value_inner` 的 `lx_cont_<id>: ;` 之后 | 同上 |
| `try_gen_vec_push_while` 批量写入快路径 | `for _k` 循环每 1024 轮检查一次；`while` 循环用独立计数器每 1024 轮检查一次 | 快路径跳过循环体每轮 scope/GC，必须单独补；每轮检查会伤基准，按 1024 轮摊销 |

**边界**：

- 安全点只在「本轮全部写入完成后」执行：放在 `lx_cont` 标签处，此时循环体
  已结束、下一轮尚未开始；`continue` 已跳到该标签，等价于本轮写入完成。
- 不改变根集合、不改变标记/回收算法、不改变单线程分配路径。
- 循环内若已有分配点，安全点会多一次检查，但快路径只是一次原子读 + 分支。

**验收**：

1. 新增 `crates/lx/tests/gc_safepoint.rs`：
   - 多线程纯计算循环 + 主线程堆压力，限时完成不挂起（超时判失败）。
   - 单线程循环 + `LX_GC_THRESHOLD=1`，结果与现有语义一致。
2. 现有 GC 相关测试（`globals.rs`、`ffi.rs`、`rawbuf*.rs`、`unwind_empty_frame.rs`）
   全绿；`unwind_empty_frame` 对空帧不含 `lx_gc_scope_push` 的断言不受影响。
3. 六条门禁全绿；bench 不出现明显回退（单线程快路径仅多一次原子读）。

**风险与回滚**：

- 风险：热循环每轮多一次 `lx_gc_mt_load()`。若基准回退明显，可改为每 N 轮
  检查（引入计数器）或把 `mt` 读降为 relaxed（可见性由 `park_mtx` 保证）。
- 回滚：删除三处插入与 `noinline` 即可，无运行时状态变更。

### 阶段 2：根活跃性收窄（已落地）

**目标**：块内局部量在最后一次使用之后即可不再保活，降低长循环临时对象的
驻留峰值；不改变根栈 LIFO 模型，也不改变 GC 的正确性边界。

**编译期分析（`GcLiveness`）**：

- 每个块进入 `gen_block_impl_ctx` 时做一次块级保守活跃性分析：只记录名字在
  **顶层语句**中的最后一次出现下标 `last_use`，以及不能提前释放的名字集合
  `unsafe_names`。
- 嵌套块里的语句统一记到外层同一条语句的下标上；嵌套块自己的释放由它自己的
  `gen_block_impl_ctx` 负责。空帧块（`frameless`）压 disabled 条目，不参与分析。
- 保守排除：被闭包/`spawn` 任务体捕获、被取址（`&`/`&mut`）、出现在
  `defer`/`errdefer` 中的名字不提前释放；`Dsl` 无法静态判断，整块禁用。
- 非块语句循环（状态机 `gen_sm_stmts`、`gen_drop_body` 两遍、值块
  `gen_block_value_inner`、`gen_value_body`）压 disabled 条目，防止内层 `let`
  误登记到外层块。

**候选与发射**：

- 只收「需要根、但没有显式析构清理」的普通 `let` 绑定（`needs_root &&
  !needs_release`）：带析构的局部量在块尾还要按原值释放，提前摘根会让回收器
  先收走对象、析构再碰悬垂指针。`captured_now`（捕获单元）、状态机 `sm`、
  `payload_home` 值槽、`drop` 提升路径当前不登记候选。
- 在块内第 `i` 条顶层语句之后，若候选的 `decl_idx < i` 且 `last_use == i`，
  发射 `lx_gc_root_release(&slot);`。最后一条语句紧接 `scope_pop` 不发射；
  `return`/`break`/`continue` 之后是死代码，也不发射。

**运行时（`lx_gc_root_release`）**：

- 按槽位地址在 `rb[0..top)` 中定位条目，左移覆盖并 `top -= 1`，同步把
  `mstack[k].top > i` 的条目减 1，保持作用域还原栈一致。
- 摘根时清理 `keepbuf` 中与槽位值相同的条目（`lx_gc_keep_drop_ptr`，同步调整
  `mstack[k].keep`）：函数返回的托管值会在 `scope_pop` 时被 `lx_gc_keep_region`
  按值兜进调用方 `keepbuf`，只摘根不摘它，值仍然活着、收窄无效。
- 多线程时在摘根后检查 `lx_gc_mt_load()` 并走 `lx_gc_safepoint()`。

**边界与限制**：

- 只覆盖普通 `let` 绑定、块顶层语句边界；`for` 绑定、`payload_home` 值槽、
  带析构类型、状态机路径不参与收窄（保持原有作用域式根，正确性不受影响）。
- 名字级分析对遮蔽保守处理（同名变量的使用会合并到同一个 `last_use`），只会
  延迟释放，不会提前释放。
- 不改变标记/回收算法与单线程分配路径；提前摘根只减少驻留量。

**验收**：

1. 新增 `crates/lx/tests/gc_liveness.rs`：
   - `root_liveness_narrows_peak`：同一循环内先释放再分配 vs 先分配后使用，
     `LX_GC_STATS` 的 `peak` 从约 2MB 降到约 1MB（`narrow_peak * 2 <= wide_peak`）。
   - `root_liveness_preserves_semantics`：`LX_GC_THRESHOLD=1` 下覆盖结构体移动、
     闭包捕获、`defer`、同名遮蔽、嵌套块与 `continue`/`break`，输出与语义一致。
2. 现有 GC 相关测试全绿（`gc_safepoint`、`globals`、`ffi`、`rawbuf*`、
   `unwind_empty_frame` 等）。
3. 六条门禁全绿。

### 阶段 3：分代 / 增量标记（可选，需数据驱动）

- 前置：阶段 0 的统计或真实负载 profile 证明 STW 是瓶颈。
- 若做，优先「非移动 + 写屏障 + 老年代按需回收」，不做移动/压缩。
- 验收：明确的前后对比数据与写屏障正确性回归。

## 4. 明确不做

- **压缩/移动式 GC**：与地址稳定承诺（借用/切片/FFI/`rawbuf`/哈希）冲突。
- **为「完整」而引入分代**：当前无 profile 证据，写屏障成本高，先观测再决定。
- **公开手动 GC 接口**：DESIGN §19 已决议只自动触发。

## 5. 文档同步

- `docs/design/DESIGN.md` §13.1 / §16.2 / §18 更新实现现状（循环回边安全点）。
- `docs/tutorial/18.runtime.md` §18.4 补充多线程循环安全点说明（如涉及用户可见行为）。
- `.agents/TASKS.md` 归档时记录阶段 1 已落地与剩余可选阶段。
