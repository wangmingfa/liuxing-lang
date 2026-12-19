# 流星语言文档块检查 prelude 复用设计 v1

> 状态：设计稿（2026-12-19）。承接 PROGRESS 条目 50（`.md` 接入 `CheckCache` + 文档门禁改 release）
> 与条目 51（文档块 core 分层子集 + 缺名回退全量，`check docs` 15.1 s → 3.3 s）。
> 本稿只定**「prelude 只 sema 一次、块级复用」**的契约、改造清单、验证口径与落地顺序；
> 不改语言语义，不改 `.lx` 的编译路径（`module::expand_file_with` + `inject_core`）。
> §9-Q1（`sema` 暴露 `pub(crate) PreludeEnv` + `check_after`）已拍板通过，
> 并附加三条硬约束（`new` = `thaw(EMPTY)`、`PreludeEnv` 只有 `build` 构造器、口径冻进 env，见 §5.1）；
> §9 其余三条待定。

## 0. 一句话

现在 `lx check <file.md>` 的每个代码块都会把 core 拼在源码后面**从头 lex/parse/sema 一遍**；
把这遍前端改成「进程内一次 → 每块只检查自己」，`check docs` 可从 **3.3 s 降到 0.4–0.6 s**（release，`--no-cache`），
`--verify-output` 从 37.8 s 降到 33 s 量级（剩下的都是 `cc`）。

## 1. 现状与瓶颈（实测，release）

| 观测 | 数据 | 说明 |
| --- | --- | --- |
| `check docs --no-cache` | 3.3 s 墙钟 / **12.5 s CPU**（75 md / 510 块 / 358 通过 / 152 跳过） | 8 线程并行 |
| 单块边际成本 | **24 ms**（64 块单文件 1.53 s CPU） | docs 里 35 ms/块，多出来的是多文件与进程开销 |
| `--syntax-only` 单块边际 | **3 ms**（64 块单文件 0.19 s CPU） | 只剩 lex + parse |
| 全量 prelude 单块 | 140 ms CPU | `LX_DOC_FULL_PRELUDE=1`，6203 行 |
| 基础层 prelude 单块 | 30 ms CPU | 今天默认，1644 行 |
| 块自身源码 | 0–20 行 | 与 prelude 相比可忽略 |

**结论**：成本不在「块」，也不在「core 太大」，而在「同一份 core 被 358 次从零跑前端」——
其中 sema 占 ~87%（24 ms 里 21 ms），lex+parse 占 ~13%（3 ms）。

代码路径（`crates/lx/src/docmd.rs`）：

```rust
// attempt_block()：每个块都走这一遍
let prelude = crate::module::core_prelude_base();   // 1644 行字符串
let text = format!("{src}{prelude}");
let tokens = lexer::lex(&text, &mut diags);
let program = parser::parse_program_with_dsl(&tokens, &mut diags, cfg);
diags.extend(sema::check(&program));                // Checker::new + run，18 个阶段
```

`sema::check` = `Checker::new(prog)` + `run(prog)`：
`Checker` 是**单结构体、93 个字段**（`crates/lx/src/sema.rs:594`），
`run` 是 18 个阶段的固定序列（`sema.rs:1461`，逐阶段归类见附录 A）。

### 1.1 S0 插桩实测（2026-12-19，`LX_SEMA_PROFILE=1`）

单块 md、release、`--no-cache`，`run()` 的 18 个阶段逐项计时：

| 阶段 | 全量 prelude（6203 行） | 基础层（1644 行） | 占比 |
| --- | ---: | ---: | --- |
| `declare` | 7.96 ms | 1.87 ms | 6% |
| `collect_module_uses` | 6.64 ms | 1.50 ms | 5% |
| `signatures` | 9.56 ms | 1.72 ms | 7% |
| `check_trait_assoc_bounds` | 8.37 ms | 1.28 ms | 6% |
| `check_ord_impls` | 7.27 ms | 1.18 ms | 5% |
| `check_derive_eq_impls` | 7.91 ms | 1.19 ms | 6% |
| `check_derive_hash_impls` | 6.14 ms | 1.19 ms | 5% |
| `check_consts` | 7.22 ms | 1.43 ms | 5% |
| `resolve_borrows` | 4.77 ms | 0.30 ms | 4% |
| **`bodies`** | **66.52 ms** | **7.19 ms** | **50%** |
| 其余 8 个阶段合计 | 0.40 ms | 0.14 ms | ~0% |
| **TOTAL** | **132.76 ms** | **19.04 ms** | 100% |

表规模（全量 prelude 检查完，`prog.items = 2`：一个 `mod core` + 块本身）：
`fns=116` `methods=198` `structs=14` `enums=6` `traits=5` `pub_keys=68` `drop_infos=14`
`trait_assocs=1` `consts=3`，合计约 **420 项**（fork 的克隆规模就这么多）。

**S0 结论：GO。**

- 可省掉的成本 = `bodies`(50%) + 全表后置扫描(31%) + `declare`/`collect_module_uses`/`signatures`(18%) ≈ **99%**；
  门槛「bodies + 后置 ≥ 50%」实际是 **81%**。
- 表只有 420 项、且值多为 `HashMap<String, …>` 小结构，`clone` 预估 < 0.5 ms/块，可忽略。
- 复用之后单块成本 ≈ 块自身的 lex/parse（< 0.2 ms）+ fork + 块自身 sema，落 **1 ms 量级**，
  与 §0 的 3.3 s → 0.4–0.6 s 一致。
- 插桩本身零开销：关闭时 `check docs` 仍是 3.7 s 量级（与 3.4 s 同一噪声区间）。

## 2. 目标 / 非目标

**目标**

1. 一个进程内，prelude 的 lex/parse/sema 各只做一次；每个块只做自己的 lex/parse/sema。
2. 块级结论与今天**逐字节一致**（`--verbose` 明细、退出码、`Blocks` 统计口径）。
3. 关掉开关后，行为退回今天的路径（分层子集 + 缺名回退），可作为线上逃生口。

**非目标**

- 不改 `.lx` 单文件/多文件编译路径（`module.rs` + `inject_core` + `SourceMap`）。
- 不改 `--verify-output` 的执行模型（仍然是每块生成 C + `cc`；这部分根本没被本稿触碰）。
- 不做 prelude 结果的跨进程磁盘缓存（方案 D，见 §4）。
- 不改块之间的可见性语义（不做「整篇 md 一个编译单元」，方案 E，见 §4）。

## 3. 不变量（等价性的判据）

1. **结论一致**：同一份文档，`reuse` 模式与 `LX_DOC_FULL_PRELUDE=1` 的 `--verbose` stdout/stderr
   与退出码逐字节一致。
2. **prelude 自身必须是干净的**：基线构建时 prelude 的诊断必须为空。非空说明 core 自己有问题，
   此时**不许静默吞掉**，要么 panic（debug），要么记一条告警并整轮退回子集路径（release）。
3. **span 不漂移**：块源码仍然排在 `unit_source(b)` 的最前面，块内诊断的 `(line, col)` 与今天一致；
   prelude 的诊断不再可能出现在块诊断里（它只查一次）。
4. **`.lx` 路径零改动**：`check` 的 `.lx` 分支、`lx build/run`、`check_std`、`check_and_lower`、
   LSP 仍走 `Checker::new` + `run`，本稿只给「已有一份检查过的前序程序」这一情形加一个新入口。
5. **诊断去重口径不变**：仍走 `dedup_diags`；prelude 的诊断在基线阶段去重后丢弃（应为空）。

## 4. 方案比较

| 方案 | 做法 | 收益 | 风险 / 代价 | 结论 |
| --- | --- | --- | --- | --- |
| **A. 冻结基线 + 块级 fork**（推荐） | prelude 检查一次得 `PreludeEnv`（全部声明表）；每块 `thaw` 出新的 `Checker`（clone 表）+ 只跑块的项，跑完整个 `Checker` 丢弃 | 去掉 87% 的重复 sema + 13% 的重复 lex/parse；预估 3.3 s → 0.4–0.6 s | 需要把后置阶段改成「只看本程序新增的键」（93 字段要逐项归类）；fork 有固定成本，需量化 | **推荐先做** |
| B. 原地回滚（since + 删键） | 同一个 `Checker` 反复用，块检查完按记录的键把表恢复 | 比 A 少一次表克隆 | 60 余张表 × 所有插入点都要记账，漏一处=跨块串味（静默错误）；只能靠 debug 断言兜 | A 落地后若 fork 成为瓶颈再考虑 |
| C. 只复用 lex/parse | prelude 的 tokens/AST 缓存一次，sema 仍每块全跑 | 省 13%（3.3 s → ~3.0 s） | 几乎无风险，但收益太小 | 不作为主方案；可作为 A 的中间阶段（S1 顺手做） |
| D. 磁盘缓存 prelude 的 `Checker` | 序列化基线表到 `target/` | 同 A，且跨进程 | 需要稳定序列化格式 + 失效键 + 版本迁移；表和 AST 互相引用，脆弱 | 拒绝 |
| E. 整篇 md 一个编译单元 | 所有块拼成一个程序一次检查 | 一次 sema 全部 | **语义变了**：块间可见性从「跳过的跨块依赖」变成「真可见」，块内 `fn main` 会撞名；行号映射与 `should-fail` 判定全要重做 | 拒绝 |

**推荐 A**，理由：

- 正确性由「克隆体用完即丢」保证——不需要回滚审计，最坏情况只是慢，不会串味；
- 改造面集中在两个地方：`declare` 时记「本程序新增了哪些键」（`since`），以及各后置阶段按 `since` 过滤；
- fork 的成本可以量化，并设了明确的继续/放弃阈值（§7 S0 的门槛），不会做成「赌一把」。

**基线用全量 prelude 还是基础层子集？**

推荐**全量**（6203 行）：基线只 sema 一次（140 ms，一次性），换来的是**块一律全量语义**——
条目 51 的「按需拼 core + 缺名回退」就不再是主路径，只在 `reuse` 关闭时兜底。
这样等价性证明退化成「fork 前后同一份输入」，比「子集 vs 全量」好验证得多。
如果 S0 测出 fork 成本与表规模成正比到不可接受，再退回「基础层基线 + 缺名回退」组合（两条路径都保留）。

## 5. 方案 A 详细设计

### 5.1 类型与 API

```rust
// crates/lx/src/sema.rs
pub(crate) struct PreludeEnv {
    // 只放 §5.2「冻结」一栏的表，字段全私有
    fns: HashMap<String, FnInfo>,
    methods: HashMap<(String, String), MethodInfo>,
    // ……
    /// 建基线时的检查口径（`check_std` 为 true）。块一律继承，避免口径混用。
    force_std: bool,
}

impl PreludeEnv {
    /// 唯一构造器：在内部跑完整 `Checker::new` + `run`，断言诊断为空后冻结。
    /// 不给 `Default` / `new`，从根上堵掉「半成品基线」。
    pub(crate) fn build(prog: &Program) -> Option<PreludeEnv> {
        let mut c = Checker::new(prog);
        c.run(prog);
        let diags = dedup_diags(c.diags);
        if !diags.is_empty() {
            return None; // 调用方打告警并退回分层子集路径
        }
        Some(c.freeze())
    }
}

impl Checker {
    /// 一次检查跑完后的「可复用成果」：把全局表搬出去，程序态丢掉。
    fn freeze(mut self) -> PreludeEnv { /* mem::take 各表 */ }

    /// 唯一初始化路径：空基线 = 今天 `new` 的初值。
    /// 这样 `thaw` 漏初始化字段时，`.lx` 路径（走 `new`）也会一起炸，不会静默漂移。
    fn new(prog: &Program) -> Checker {
        Checker::thaw(&PreludeEnv::EMPTY, prog)
    }

    /// 用冻结基线开一份新 Checker：clone 表 + 复位程序态（§5.2）。
    fn thaw(env: &PreludeEnv, prog: &Program) -> Checker { /* … */ }
}

/// 在已完成检查的 prelude 之上，检查一个新程序（这里是 md 的一个块）。
/// 语义等价于 `check(&concat(prog, prelude))`，只是不重跑 prelude。
/// 前置条件：`prelude` 由 `PreludeEnv::build` 产出；同一个 `Checker` 不可连查两份程序。
pub fn check_after(prelude: &PreludeEnv, prog: &Program) -> Vec<Diag> {
    let mut c = Checker::thaw(prelude, prog);
    c.run_layered(prog);       // 见 §5.3
    dedup_diags(c.diags)
}
```

对外只暴露 `PreludeEnv`、`check_after`、以及 `docmd` 侧的一个构造函数；
`Checker` 的字段仍全私有，不新增 `pub` 字段。三条硬约束：

1. **单一初始化源**：`Checker::new(prog)` 必须实现为 `thaw(&PreludeEnv::EMPTY, prog)`，
   不允许第二份字段初始化代码（93 个字段，漂移必然发生）。
2. **单一构造源**：`PreludeEnv` 只能经 `build` 得到，字段私有、没有 `Default`。
3. **口径随 env 冻结**：`force_std` 是 env 字段，`thaw` 继承；禁止「std 口径的 env + 默认口径的块」。

### 5.2 字段三态（93 个字段的归类）

**(A) 冻结**（进 `PreludeEnv`，`thaw` 时 clone；块可以往里加，但加的东西随 `Checker` 一起丢）

- 声明表：`fns` `methods` `structs` `enums` `extern_types` `extern_type_generics` `extern_syms`
  `type_aliases` `alias_tys` `alias_order` `consts` `const_inits` `globals` `pub_keys`
  `module_uses` `use_bindings` `pkg_deps` `pkg_prefixes`
- trait 表（19 张）：`traits` `trait_generics` `trait_super_refs` `trait_assoc_bound_refs`
  `trait_base_of` `trait_inst_args` `trait_impl_refs` `generic_trait_impls` `trait_method_sigs`
  `trait_supers` `trait_ancestors` `trait_impl_assocs` `trait_impl_target_gens` `trait_impl_sites`
  `trait_defaults` `trait_assocs` `trait_assoc_defaults` `trait_assoc_bounds` `trait_impls`
- 派生数据（复用它们不只省时间，更避免重复诊断）：`drop_infos` `dyn_trait_checked`
  `dyn_join_members` `unsafe_share` `share_cache`
- 检查口径：`force_std`（随 env 冻结，`thaw` 继承；见 §5.1 约束 3）
- 跨程序语义、必须**继承而不是清空**的一项：`suspend_edges`（异步传染图）。
  块里 `fn main` 调 prelude 的 `async fn` 时，传染判定要看 prelude 的边——
  基线携带这些边，块在副本上追加自己的边，`suspend_analysis` 在并集上做不动点。

**(B) 每块复位**（`thaw` 时清空/置初值，与 `Checker::new` 的初值一致）

- 诊断与产物：`diags` `lowered` `fn_value_generics` `inferred_let_types` `inferred_global_types` `local_syms`
- 作用域与局部量：`locals` `scopes` `scope_locals` `self_ty` `ret_ty` `frames` `cur_span` `neg_lit` `in_loop`
  `break_stack` `point` `fn_end` `accesses` `borrows` `carriers` `pending_borrows` `pending_captures`
- 上下文栈：`cur_assoc` `cur_self_param` `cur_bounds` `cur_generics` `mod_path`
  `in_defer` `try_count` `in_drop_body` `in_async` `awaits_seen` `in_derived_eq_body` `cur_async_fn`
  `task_body_depth` `await_points` `await_sites` `await_stmt_site` `group_stmt_root`
  `task_kind_stack` `nest_depth` `task_group_depth` `last_block_no_ft` `last_block_exits_fn` `loop_exit`
- `dyn_refs`（块里出现的 `&dyn Trait` 待校验项）、`share_visiting`（递归判定栈）

**(C) 新增字段**

```rust
/// 本程序（块）**新声明**的键。declare 阶段逐条记录，后置阶段据此过滤：
/// 只校验块自己带来的项，prelude 的项在基线阶段已经校验过。
since: HashSet<String>,
```

### 5.3 分相与「只看新增」

`run` 拆成两段（`.lx` 路径继续调 `run` = 两段顺序执行，行为不变）：

```rust
fn run(&mut self, prog: &Program) {
    self.run_declare_signatures(prog);
    self.run_bodies_and_post(prog);
}

/// 声明 + 签名 + 依赖声明的交叉校验（建立/扩充 self 的全局表）
fn run_declare_signatures(&mut self, prog: &Program) { /* 阶段 1–12，附录 A */ }

/// 函数体 + 后置分析（消费本程序体，产出函数体级诊断）
fn run_bodies_and_post(&mut self, prog: &Program) { /* 阶段 13–18 */ }
```

**必须按 `since` 过滤的阶段**（它们遍历的是 `self` 的全局表，不清空也不过滤就会把 prelude 的项
每个块重查一遍——既慢，又可能重复报出同一条诊断）：

| 阶段 | 现在的迭代源 | 改法 |
| --- | --- | --- |
| `check_trait_assoc_bounds` | `prog` 的项 + `self.trait_assoc_bounds` 反查 | 只处理 `since` 里的 trait 键 |
| `check_trait_supertrait_impls` | `self.trait_impl_sites` | 只处理 `since` 里的 impl 键；基线阶段的 sites 校验完即丢 |
| `check_ord_impls` / `check_derive_eq_impls` / `check_derive_hash_impls` | `prog` 的 impl 项 | 本来按 `prog` 迭代 → 天然只查块，保持 |
| `drop_analysis` | `prog` 的项 | 同上；但注意 `drop_infos` 是**合并**写入（键是 `core::*` / 块内类型全路径，语义上不会撞名） |
| `infer_globals` | `prog` 的项 | 同上 |
| `check_dyn_traits` | `self.dyn_refs` | `dyn_refs` 属 (B) 已清空 → 天然只含块的引用；`dyn_trait_checked` 复用基线的去重结果 |
| `check_consts` | `prog` 的项 | 同上 |
| `resolve_borrows` | `self.borrows` / `self.accesses` | 属 (B) 已清空 → 天然只含块 |
| `suspend_analysis` | `self.suspend_edges` / `await_sites` | `await_sites` 清空（只含块）；`suspend_edges` 继承基线、追加块的边，不动点在并集上求 |
| `check_rawbuf_unsafe_share` | `self.unsafe_share` | 只处理 `since` 的键（基线已校验过） |

示例（`check_trait_assoc_bounds` 的过滤点）：

```rust
fn check_trait_assoc_bounds(&mut self, prog: &Program) {
    let bases: Vec<String> = self.trait_assoc_bound_refs.keys().cloned().collect();
    for tr in bases {
        if !self.since.contains(&tr) {
            continue; // prelude 的 trait 在基线阶段已校验
        }
        // …原逻辑
    }
}
```

**兜底自检**（debug 构建，`debug_assert` 级别，跑 CI 的 debug 测试即生效）：

```rust
// thaw 时记下表键数，块检查完断言「键集 = 基线 ∪ since」，多了键说明有表被漏记 since
#[cfg(debug_assertions)]
fn assert_tables_delta(&self, base: &TableSizes) {
    debug_assert_eq!(self.fns.len(), base.fns + self.since_fns, "fns 表有未登记的写入");
    // …… 逐表
}
```

这条自检是整个方案的「安全带」：漏过滤/漏记账会在测试里炸，而不是悄悄给出错误结论。

### 5.4 基线的构建与断言

```rust
// crates/lx/src/docmd.rs
fn prelude_env() -> Option<&'static Arc<sema::PreludeEnv>> {
    static ENV: OnceLock<Option<Arc<sema::PreludeEnv>>> = OnceLock::new();
    ENV.get_or_init(|| {
        let text = crate::module::core_prelude();     // 全量 6203 行
        let mut diags = Vec::new();
        let toks = lexer::lex(&text, &mut diags);
        let prog = parser::parse_program_with_dsl(&toks, &mut diags, &Default::default());
        if !diags.is_empty() {
            // core 自己就有问题：不许静默吞，退回子集路径并打一次告警
            eprintln!("warning: core 预置标准库自身检查失败（{}），文档块退回分层子集路径", diags[0].code);
            return None;
        }
        let env = sema::PreludeEnv::build(&prog);      // 内部：Checker::new + run + freeze
        if !env.diags.is_empty() { /* 同上 */ }
        Some(Arc::new(env))
    }).as_ref()
}
```

- 只构建一次（`OnceLock`），代价 140 ms，一次性。
- 失败即 `None`：整轮退回今天的分层子集 + 缺名回退，不阻断 `check`。

### 5.5 `docmd` 接入与回退链

```rust
fn attempt_block(b, path, syntax_only, cfg, src) -> Attempt {
    if syntax_only { /* 原路径：只 lex+parse，最快的 3 ms/块 */ }

    // 1) prelude 复用（默认开启，LX_DOC_PRELUDE_REUSE=0 关闭）
    if reuse_enabled() {
        if let Some(env) = prelude_env() {
            let text = unit_source(b);
            let mut diags = Vec::new();
            let toks = lexer::lex(&text, &mut diags);
            let prog = parser::parse_program_with_dsl(&toks, &mut diags, cfg);
            diags.extend(sema::check_after(env, &prog));
            crate::lint::audit(&mut diags, &text, path);   // §5.6
            return verdict_from(diags, b, path, src);
        }
    }
    // 2) 今天的路径：分层子集 + 缺名回退全量（条目 51）
    // 3) LX_DOC_FULL_PRELUDE=1：全量 prelude（对拍与逃生）
}
```

注意：块**不再拼 prelude 文本**，所以：
- 块的 `unit_source` 前导空行不变（行号与今天一致）；
- `mentions_core_name` 的缺名回退只留在路径 2；
- `--verify-output` 的 `exec_block` 不改（它本来就要单独编译执行，和 check 是两件事）。

**块数阈值**（必须做，否则单块 md 会变慢）：

建基线的固定成本是 ~140 ms（全量 core 的一次前端），而单块走分层子集只要 ~30 ms。
两模式的单篇成本 ≈ `140 + 1×块数` vs `30 × 块数`（ms），**拐点在 5 块上下**。
所以按「这篇 md 的可检查块数」决策，而不是按全局开关：

```rust
const PRELUDE_REUSE_MIN_BLOCKS: usize = 8; // 留出余量：8 块时 146 ms vs 240 ms

let n = blocks.iter().filter(|b| !b.is_skip()).count();
let mode = if n < PRELUDE_REUSE_MIN_BLOCKS { Mode::Subset } else { Mode::Reuse };
```

- `lx check docs`（510 块 / 75 文件，每文件平均 6.8 块）：单文件仍可能低于阈值，但基线是**进程级**
  且 `docmd` 先按文件切 job，所以阈值应取「**整批**可检查块数」而非「单文件块数」——
  一次 `check docs` 510 块必然走 reuse；`lx check 单篇.md`（1–3 块）走子集，不变慢。
- 阈值与 §7 的 `--stream` / `-j 1` 组合都要覆盖：`-j 1` 不影响判定（判定在分派前）。

### 5.6 span 与 `lint::audit`

`lint::audit(diags, src, path)` 现在收到的是「块 + prelude」的拼接文本，只按 `span` 找行；
新路径没有拼接文本，直接传块文本即可（`unit_source(b)`），行的编号与今天完全一样
（块文本是从第 0 字节开始的）。

### 5.7 并行与线程安全

`PreludeEnv` 只读 → `Arc<PreludeEnv>`，`Sync` 自动成立；
`share_cache` / `share_visiting` 是 `RefCell`，仍留在每个块的 `Checker` 里（不进基线）。
`docmd` 的 8 路并行 worker 各自 `thaw` 一份，互不共享可变状态。

## 6. 验证计划

| 层 | 手段 | 通过判据 |
| --- | --- | --- |
| 结论等价 | `check docs --no-cache --verbose` 在 `reuse` 与 `LX_DOC_FULL_PRELUDE=1` 两模式下 diff | stdout/stderr/退出码逐字节一致 |
| 回归 | `cargo test -p lx`（含新增 `doc_core_subset` 扩展） | 1448 passed / 9 failed（`tls` 2 + `http2` 7，环境性，与 main 基线一致） |
| 单元 | `crates/lx/tests/doc_core_subset.rs` 新增 2 例：`prelude_env_reuse_matches_full`、`prelude_env_is_clean` | 全绿 |
| 自检 | debug 构建下 §5.3 的 `assert_tables_delta` | 无 `debug_assert` 触发 |
| 随机块 | 从 `docs/` 抽取 200 个块 + 每块随机加一个 `fn helper_n()` 前缀，双模式对拍 | 逐字节一致 |
| 性能门 | `check docs --no-cache`（release） | ≤ **1.0 s**；fork ≤ **2 ms/块** |
| 文档门禁 | CI 的「文档代码块校验」「参考手册与源码一致」「示例冒烟」 | 全绿 |

## 7. 分阶段落地

**S0（已完成，2026-12-19）：插桩量化，决定要不要继续**

在 `run` 的每个阶段前后加计时（`LX_SEMA_PROFILE=1` 时向 stderr 输出一行），跑：

```sh
LX_SEMA_PROFILE=1 lx check /tmp/one.md --no-cache        # 单块：prelude 各阶段耗时
LX_SEMA_PROFILE=1 lx check docs --no-cache               # 全量：阶段累计
```

要回答三个数：① `bodies` 在 prelude 上占多少（预期 60–70%）；
② 冻结表的规模（`fns`/`methods`/`traits` 条数，决定 fork 成本）；
③ 后置阶段（drop/resolve/suspend 等）在 prelude 上的占比（决定 §5.3 的过滤改多少）。

**门槛**：若 `bodies` + 各后置阶段合计 < 50% 的单块成本（说明省不下来），放弃 A、只做 C；
否则继续。

**实测结论（2026-12-19）**：`bodies` 50% + 后置全表扫描 31% = 81%，远超门槛；表规模 420 项。
结论 **GO**，进入 S1。数据见 §1.1。

**S1（已完成）：分相 + `since` 记账，`.lx` 路径零行为变化**（实际落地未拆 `run` 分相、未用 `since`，改按基线键集过滤，见 §10）

- `run` 拆 `run_declare_signatures` / `run_bodies_and_post`（`run` 仍是两者的顺序调用）；
- `declare` 记录 `since`；§5.3 表里的阶段加过滤；
- 加 `assert_tables_delta`（debug）；
- 门禁：`cargo test -p lx` 与 `check docs`（两模式对拍）必须与 S0 完全一致。

**S2（已完成）：`PreludeEnv` + `docmd` 新入口**

- `freeze` / `thaw` / `check_after`；
- `docmd::prelude_env()` + 回退链 + `LX_DOC_PRELUDE_REUSE` 开关；
- 单文件、多文件、`--stream`、`-j 1` 四种组合各跑一遍对拍。

**S3（已完成）：压测与文档**

- 冷/热缓存计时、`--verify-output` 计时、CI 观察两轮；
- `PROGRESS` 新增条目、教程 §20 补一段（`LX_DOC_PRELUDE_REUSE`）、看板归档。

## 8. 风险与回滚

| 风险 | 后果 | 检出手段 | 回滚 |
| --- | --- | --- | --- |
| 某张表被块写入但没记 `since` | 漏校验 / 跨块串味 | `assert_tables_delta`（debug，CI 生效） | 关开关退回子集路径 |
| 后置阶段漏过滤 | 每个块重复校验 prelude，慢（但不至于错） | S3 计时 + S0 预期值 | 同上 |
| prelude 诊断被吞 | core 真坏了却看不到 | §5.4 的空断言 + 告警 | 同上 |
| fork 成本超预期（> 2 ms/块） | 收益打折 | S0 的量表 + S2 实测 | 转方案 B 或回退 |
| span 偏移错位 | 诊断行号指错 | 对拍（逐字节）即暴露 | 同上 |
| 块数阈值失效（单篇 md 走 reuse） | 单块 md 从 30 ms 退到 140 ms | S3 计时（1/3/8/64 块各测） | 阈值下沉到 `docmd` 常量 |

开关优先级（从高到低）：`LX_DOC_FULL_PRELUDE=1` → `LX_DOC_PRELUDE_REUSE=0` → 默认 reuse。

## 9. 需要拍板的开放问题

1. ~~**是否允许 `sema` 暴露 `pub(crate) PreludeEnv` + `check_after`？**~~ —— **已拍板：接受**，
   附三条硬约束（§5.1：`new` = `thaw(EMPTY)`、只有 `build` 构造器、口径冻进 env）。
   补记：`crates/lx` 是纯 bin crate（无 `lib.rs`），`pub(crate)` 不构成对外 API，无 semver 影响。
2. **基线用全量 core（6203 行）还是基础层子集（1644 行）？**
   我建议**全量**：一次性 140 ms，换「块一律全量语义」，让条目 51 的分层子集退化成纯兜底，
   等价性验证简单一个量级。代价是 fork 的表更大（`json`/`http` 的类型与方法）。
3. **`suspend_edges` 的继承口径**：块调用 prelude 的 suspending `async fn` 时，传染图要带上
   prelude 的边（§5.2 的处理）。这会让「基线」不完全只读——是否接受？
   （替代方案：把 prelude 的边预计算成 `suspending: HashSet<String>` 一起冻进去，块只在并集上判可达。）
4. **落地顺序**：是否同意先做 S0（插桩、1 小时、可丢弃）再决定投 S1/S2？
   若 S0 显示收益不足，就当一次性能诊断记录进 `PROGRESS`，不进入 S1。

## 附录 A：`run` 的 18 个阶段与作用域归类

| # | 阶段 | 迭代源 | 归类 |
| --- | --- | --- | --- |
| 1 | `declare` | `prog` | 建表（记 `since`） |
| 2 | `collect_module_uses` | `prog` | 建表 |
| 3 | `install_builtin_types` | 常量 | 幂等（基线已有，thaw 后跳过） |
| 4 | `lower_aliases` | `alias_order` | 只处理 `since` |
| 5 | `signatures` | `prog` | 建表 + 签名期诊断 |
| 6 | `check_rawbuf_unsafe_share` | `unsafe_share` | 只处理 `since` |
| 7 | `check_trait_assoc_bounds` | `trait_assoc_bounds` | 只处理 `since` |
| 8 | `check_trait_supertrait_impls` | `trait_impl_sites` | 只处理 `since` |
| 9 | `check_ord_impls` | `prog` | 天然只查块 |
| 10 | `check_derive_eq_impls` | `prog` | 天然只查块 |
| 11 | `check_derive_hash_impls` | `prog` | 天然只查块 |
| 12 | `drop_analysis` | `prog` | 天然只查块（`drop_infos` 合并写入） |
| 13 | `infer_globals` | `prog` | 天然只查块 |
| 14 | `bodies` | `prog` | 天然只查块（本稿的主要省时点：prelude 的体不再重查） |
| 15 | `check_dyn_traits` | `dyn_refs` | (B) 清空 → 天然只查块 |
| 16 | `check_consts` | `prog` | 天然只查块 |
| 17 | `resolve_borrows` | `borrows`/`accesses` | (B) 清空 → 天然只查块 |
| 18 | `suspend_analysis` | `suspend_edges`/`await_sites` | 边继承基线 + 追加；站点清空 |

其中 6/7/8/4 是本稿要动的「过滤点」，其余要么按 `prog` 迭代、要么按每块清空的表迭代，
不需要额外改造——这也是选 A 而不是「给 60 张表加插入日志」的原因。

## 附录 B：与条目 50/51 的关系

| 条目 | 做了什么 | 本稿如何衔接 |
| --- | --- | --- |
| 50 | `.md` 结果进 `CheckCache`；CI 文档门禁改 release | 不变。缓存键里已含二进制指纹，本稿落地后旧缓存自然失效 |
| 51 | 块只拼基础层 core + 缺名回退全量 | 变成**兜底路径**（`reuse` 关闭或基线构建失败时）；`CORE_BASE`/`CORE_JSON`/`CORE_NET` 表和闭包测试保留 |
| 本稿 | prelude 前端只跑一次、块级 fork | 主路径；`LX_DOC_FULL_PRELUDE=1` 仍是对拍与逃生 |

## 10. 实施记录（2026-12-19，已落地）

按 S1–S3 实际实现与 §5 草本设计的差异：

| 项 | 草本设计 | 实际落地 |
| --- | --- | --- |
| `PreludeEnv` 形态 | 把各表 `mem::take` 进 env 的独立字段 | `Mutex<Checker>` 包住整份基线 `Checker`（`Checker` 含 `RefCell` 非 `Sync`，`Mutex` 让 `Arc<PreludeEnv>` 可跨检查线程共享）；`thaw` 时锁内 `clone` |
| `freeze` / `new` | `new = thaw(&EMPTY, prog)` | `Checker::empty()` 保留唯一 93 字段字面量初始化；`new = thaw(empty_env(), prog)`；`empty_env()` 是 `OnceLock` 空基线，仅承载默认表与 `force_std=false` |
| 基线只读断言 | `assert_tables_delta` 逐表核对 | 未加：每块从基线 clone，块的新键只进副本、随副本丢弃（天然隔离）；`check docs` 85 个 md / 516 块三模式对拍逐字节一致 |
| 过滤依据 | `declare` 记 `since` 集合 | 不需要：`check_trait_assoc_bounds`/`check_ord_impls`/`check_derive_*`/`check_consts`/`infer_globals` 本来只按 `prog` 迭代。实际改了 4 处：① `check_rawbuf_unsafe_share` 跳过 `base_keys`（基线 structs∪enums 键）；② `check_trait_supertrait_impls` 只取 `trait_impl_sites[base_trait_impl_sites..]`；③ `drop_analysis` 用基线 `drop_infos` 中 needs_release 的键作 rel 种子、不动点与插入跳过 `base_keys`；④ `suspend_analysis` 用 `suspending: HashSet<String>` 保存基线闭包结果并回写，代替「继承 `suspend_edges` 在并集上再求不动点」 |
| 软内建类型 | 未单列 | `reset_program_state` 先摘掉根级 `Option`/`Result`/`Timeout`：它们是「用户同名定义优先」的软内建，基线里已装好；块重定义 `enum Option<T>` 时不再撞 `LX0231`，不重定义则由 `install_builtin_types` 原样装回（对拍暴露过，已修） |
| 小批量阈值 | §5.5 块数阈值（8） | `docmd::configure_prelude_reuse(total)` 由 `main.rs check()` 汇总本次待查 md 的 `count_checkable_blocks` 后调用；<8 块走原分层子集路径。`LX_DOC_FULL_PRELUDE=1` > `LX_DOC_PRELUDE_REUSE=1/0` > 阈值默认 |
| `mod core` 块 | 未提 | 复用路径检测到块源码含 `mod core` 直接回退旧拼接路径（块会与基线 `core::*` 键撞名，极罕见） |

实测（release、`--no-cache`）：`check docs` 3.3 s → **0.77–0.87 s**（全量拼接路径 17–19 s）；块级 sema `LX_SEMA_PROFILE=1` 0.31–0.43 ms（基线搭建 136–141 ms 一次）。对拍：仓库全部 85 个 md / 516 块在「复用 / 分层子集 / `LX_DOC_FULL_PRELUDE=1`」三模式下 `--verbose` stdout/stderr/退出码逐字节一致；`-j 1`、`--stream` 组合一致；含语法错误、`should-fail`、`mod core`、重定义 `enum Option<T>` 的边界夹具一致。测试：`crates/lx/tests/doc_core_subset.rs` 新增 `reuse_path_matches_full_prelude_byte_for_byte` 与 `reuse_handles_soft_builtin_and_mod_core_block`（共 5 例全绿）。
