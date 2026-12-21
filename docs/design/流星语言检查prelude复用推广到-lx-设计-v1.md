# 流星语言检查 prelude 复用推广到 `.lx` 设计 v1

> 状态：设计稿 + 实施记录（2026-12-19）。承接 PROGRESS 条目 53（文档块检查 prelude 复用：
> `.md` 的每个块不再各自从零跑一遍 `core`）与同日对 `bash lx.sh check docs examples core tests`
> 的耗时拆解。本稿定两件事：**① 把 prelude 基线复用到 `.lx` 的检查路径**；
> **② 把检查缓存的失效判据从「整份 exe 字节」换成「前端源码哈希 + 内嵌 core 内容哈希」**。
> 不改语言语义，不改 `lx build` / `lx run` / `lx test` / `lx lsp` 的编译路径。

## 0. 一句话

`lx check` 对每个 `.lx` 文件同样把 6203 行 `core` 拼进程序、从头 lex/parse/sema 一遍，
占冷检查约 89% 的 CPU；把这份 `core` 在进程内只跑一次、冻结成基线后让每个 `.lx` 只查自己，
再把缓存指纹从「整份二进制」收窄到「前端源码 + core 内容」，
debug 冷检查 `docs examples core tests`（508 文件 / 510 块）**107.98 s → 4.85 s**，
release 同口径 **31.2 s → 1.89 s**；`examples`（241 文件）debug **31.36 s → 1.07 s**。

## 1. 现象与拆解（实测，本机 wmf 的 Mac Pro）

复现：`bash lx.sh check docs examples core tests`（`lx.sh` 默认 debug 构建），热缓存 0.25 s、
冷缓存 55.2 s；`target/debug/lx check --no-cache docs examples core tests` 95–108 s；
`target/release/lx check --no-cache …` 23–31 s。

| 观测 | 数据 | 说明 |
| --- | --- | --- |
| 单个 `.lx` 的冷检查 | 36–45 ms CPU（debug） | 其中 `core` 的 lex+parse+sema ≈ 32–40 ms |
| 非 core 的 `.lx` 文件数 | examples 241 / tests 50 / docs 0 | 每个都重跑一遍全量 core |
| `core/*.lx` 自身 | 13 个文件 | 走 `force_std` 路径，本来就不拼 prelude |
| `--syntax-only` | 单文件 3 ms | 只剩 lex+parse，可见 sema 是大头 |
| 文档块 | 已在条目 53 复用 | 508 文件里 510 块只占小头 |

**结论**：慢的不是「文件多」也不是「md 块」，而是「同一份 core 被 300 次从零跑前端」。
条目 53 已经证明「一次 sema、冻结基线、逐块 clone 检查」这条路可走且结论逐字一致，
本条只是把同一设施从 `docmd.rs` 抬到 `prelude.rs`，让 `.lx` 也走它。

## 2. 语义契约（必须逐字一致）

| 编号 | 契约 | 校验手段 |
| --- | --- | --- |
| S1 | 复用路径与全量拼接路径的诊断（文案、顺序、行号、列号、退出码）逐字节一致 | `LX_PRELUDE_REUSE=1` vs `LX_FULL_PRELUDE=1` 全量 diff |
| S2 | 用户代码对 core 的覆盖（`impl str for …` 之类）注册顺序不变：core 先注册、用户后注册 | `examples/types/impl_str.lx` 对拍 |
| S3 | `mod core` 保留名（`LX0295`）在两模式下都拒（内联 `mod core { … }` 块本身合法） | `mod_core_module_is_rejected_in_both_paths` |
| S4 | 例外入口不复用：`--dump-ast`（要看拼接后的完整 AST）、`--syntax-only`（不跑 sema）、`core/*.lx`（`force_std`） | `dump_ast_matches_full_prelude` + 手工对拍 |
| S5 | `--verbose` 的「N 个记号」与拼接路径数字相同（基线记号数 + 文件自身记号数） | `--verbose` 输出 diff |
| S6 | `-j 1`、`-j N`、`--stream`（排序后）内容一致 | 对拍 |

S5 有个坑：基线是用 `module::expand_core_only()` 生成的「与拼接路径同构」的 core 段文本，
但每条路径各 lex 一次就各带 1 个 `Tok::Eof`，所以 `core_token_count()` 过滤掉 `Eof` 才对齐
（最初差 12，是 `emit` 比旧 `core_prelude()` 每模块多一行 `// # @core/x.lx` 注释 ×13、再 −1）。

## 3. 改造清单

### 3.1 新增 `crates/lx/src/prelude.rs`（进程级基线，md 与 `.lx` 共用）

```rust
pub(crate) const MIN_UNITS: usize = 8;              // md 可查块数 + 非 core 的 .lx 文件数
static ELIGIBLE: AtomicBool = AtomicBool::new(false);
static ENV: OnceLock<Option<Arc<sema::PreludeEnv>>> = OnceLock::new();
static CORE_TOKENS: OnceLock<usize> = OnceLock::new();

pub(crate) fn configure(units: usize);              // check() 入口按本次要查的单位数配置
pub(crate) fn full_requested() -> bool;             // LX_FULL_PRELUDE（兼容旧 LX_DOC_FULL_PRELUDE）
pub(crate) fn reuse_enabled() -> bool;              // LX_PRELUDE_REUSE（兼容旧 LX_DOC_PRELUDE_REUSE），未设则看阈值
pub(crate) fn baseline() -> Option<Arc<sema::PreludeEnv>>;  // = 非 full 且 enabled
pub(crate) fn core_token_count() -> usize;          // 基线记号数（已去掉 Eof），给 --verbose 对齐
```

`env()` 在 `OnceLock` 内做 `lex` + `parse` + `PreludeEnv::build`，core 自身有诊断就
`eprintln` 一条警告并返回 `None`（所有调用点自动回落旧路径，不 panic、不静默出错）。

### 3.2 `crates/lx/src/module.rs`

- `inject_core` 里的保留名检查抽成 `fn reject_core_names(&BTreeMap<String, LoadedFile>) -> Result<(), ModuleError>`（`LX0295`，消息不变）；
- `expand_file_with_extra` 改为委托 `fn expand_file_with_opts(…, with_core: bool)`；
- 新增 `pub fn expand_file_without_core(src, path, res, graph)`：只做 `reject_core_names` + emit 用户模块，跳过 `inject_core` 与 core 段；
- 新增 `pub fn expand_core_only() -> (String, SourceMap)`：用 `inject_core` + 与 `expand_file_with` 同构的 emit（含 `// # @core/x.lx` 来源注释、`mod core {\n` 开头、`\n}\n` 结尾）生成 core 段，保证基线与拼接路径**逐字相同**。

### 3.3 `crates/lx/src/main.rs`

```rust
// check()：统计本次要查的单位数（md 可查块 + 非 core 源 .lx 文件）
if !syntax_only {
    prelude::configure(md_blocks + lx_files_not_core);
}

// check_file()：展开前决定走哪条路
let core_src = module::is_core_source_path(path);
let env = if dump || syntax_only || core_src { None } else { prelude::baseline() };
if let Some(env) = &env {
    program = module::expand_file_without_core(...);
    diags.extend(sema::check_after(env, &program));
} else {
    program = module::expand_file_with(path, ...);   // 旧路径：inject_core
    diags.extend(if core_src { sema::check_std(&program) } else { sema::check(&program) });
}
```

`--verbose` 的记号数改为 `tokens.len() + if env.is_some() { prelude::core_token_count() } else { 0 }`。

### 3.4 `crates/lx/src/docmd.rs`

删掉条目 53 留在 `docmd` 的本地设施（`PRELUDE_REUSE_MIN_BLOCKS` / `REUSE_ELIGIBLE` /
`configure_prelude_reuse` / `full_prelude_requested` / `reuse_enabled` / `prelude_env`），
`check_block` 改为 `if !syntax_only && !src.contains("mod core") && let Some(env) = crate::prelude::baseline()`，
`attempt_block` 用 `crate::prelude::full_requested()`。`count_checkable_blocks` 留在 `docmd`。

## 4. 缓存失效粒度

### 4.1 现状问题

旧指纹 = `lx_binary_fingerprint()`：exe 路径 + **整份 exe 字节**的哈希。改一行注释重建二进制，
508 条 `.lx` 缓存全部 miss（debug 下等于多花 90 s）。

### 4.2 方案比较

| 方案 | 做法 | 优点 | 缺点 | 结论 |
| --- | --- | --- | --- | --- |
| A | 手工 `CACHE_RULES_VERSION` 常量 | 极简、零构建脚本 | 靠人记，忘了就回放旧结论（**静默错**） | 只作兜底 |
| B | `build.rs` 在编译期算 `src/**/*.rs`（排除 `main.rs`）的哈希塞进 `rustc-env` | 改前端自动失效，改动精确到「是否影响检查结论」 | 新增构建脚本；`main.rs` 要排除否则本优化归零 | **采用** |
| C | 运行时按源码 mtime/大小判断 | 不用构建脚本 | 只在本机有效，CI/发布二进制没有源码 | 否 |

`main.rs` 为什么可以排除：它只做命令行解析、并行调度、诊断回放与汇总，不参与 lex/parse/sema。
代价是「只改 main.rs 里影响结论的东西（诊断文案、过滤口径、汇总）」不会自动失效——
用 A 兜底：这类改动必须把 `main.rs` 的 `CACHE_RULES_VERSION` 加一，常量旁的注释已写明这条规则。

### 4.3 落地

`crates/lx/build.rs`（新增）：`cargo:rerun-if-changed=src`，递归收集 `src/**/*.rs`、排除 `main.rs`、
按路径排序，FNV-1a 哈希（`\r` 归一）→ `cargo:rustc-env=LX_FRONTEND_HASH={h:016x}`。

`main.rs`：`compiler_fingerprint()` 组成 =

```
CARGO_PKG_VERSION + CACHE_RULES_VERSION + env!("LX_FRONTEND_HASH") + hash(module::core_prelude())
```

- `core_prelude()` 是内嵌 `core/*.lx` 的哈希，`include_str!` 改动自动跟随，改 `core` 也会失效；
- `LX_CHECK_CACHE_STRICT=1` 时额外追加 exe 路径 + 整份 exe 字节（保险阀：怀疑缓存串味时用，代价是重建即全 miss）。

实测（`examples/basics` 36 文件，`LX_CHECK_CACHE_DIR=/tmp/cachetest`）：冷查 0 hit/36 miss；
`touch crates/lx/src/main.rs` 重建（binary md5 变了）→ **仍 36 hit**；
往 `sema.rs` 追加注释重建 → **0 hit，36 miss**。

## 5. 开关与阈值

| 变量 | 作用 |
| --- | --- |
| `LX_PRELUDE_REUSE=1/0` | 强制开/关基线复用（旧名 `LX_DOC_PRELUDE_REUSE` 仍认）；不设则看阈值 |
| `LX_FULL_PRELUDE=1` | 强制全量拼接（旧名 `LX_DOC_FULL_PRELUDE` 仍认），对拍与排查用 |
| 阈值 8 | 「md 可查块数 + 全部 `.lx` 文件数」合计 ≥ 8 才建基线；只查一两个文件时不为建基线付 0.14 s |
| `LX_CHECK_CACHE_STRICT=1` | 缓存指纹退回「exe 路径 + 整份字节」 |
| `LX_NO_CHECK_CACHE=1` / `--no-cache` | 不复用缓存 |

阈值为什么是「合计」而不是各自算：`check docs examples` 这种混查里 md 块与 `.lx` 文件共享同一份基线，
合计才有意义；普通 md 块与 `.lx` 共用普通基线，core 源按需使用独立 `check_std` 基线（两个 `OnceLock`）。

## 6. 实测

debug（`--no-cache`）：

| 场景 | 优化前（`LX_FULL_PRELUDE=1`） | 优化后 | 倍数 |
| --- | --- | --- | --- |
| `check docs examples core tests`（508 文件 / 510 块） | 107.98 s | **4.85 s** | 22× |
| `check --verbose examples`（241 文件） | 31.36 s | **1.07 s** | 29× |

release（`--no-cache`）：

| 场景 | 优化前 | 优化后 | 倍数 |
| --- | --- | --- | --- |
| `check docs examples core tests` | 31.18 s | **1.89 s** | 16× |
| `check examples` | 8.74 s | **0.44 s** | 20× |
| `check examples/basics/hello.lx`（单文件，低于阈值） | 0.16 s | 0.17 s | 不变（不进复用路径） |

当时 `core/*.lx` 13 个文件仍走 `force_std` 旧路径，是剩下的主要固定成本（debug 约 2.4 s）；§9 已用独立标准库基线消除这项重复工作。

## 7. 边界与未做

- **`core/*.lx` 使用独立标准库基线（§9）**：基线构建与根文件检查都带 `force_std`，既不重复检查整份 core，也不把标准库豁免泄漏给普通文件；
- **`--dump-ast` / `--syntax-only` 不复用**：前者要输出拼接后的完整 AST（S4），后者本就不跑 sema；
- **`lx build` / `lx run` / `lx test` / `lx lsp` 未接**：仍走 `module::expand_file_with` + `sema::check`，语义不变，只是没提速；接线复用要先确认这些路径对「AST 全景」的依赖（codegen 需要 core 的 impl/单调态化信息）；
- **缓存键不含「是否复用」**：因为 S1 保证两模式结论逐字一致，同一份源码在两模式间共享缓存条目是安全的；若将来 S1 不再成立，必须把模式位加进 key；
- **`main.rs` 排除在指纹外**：见 §4.2，靠 `CACHE_RULES_VERSION` 人工兜底；
- **阈值固定 8**：没有做「按核数/文件平均成本自适应」，数据不够，先固定；
- 没有做的事：增量编译（模块级重编）、sema 结果按依赖图缓存、`core` 按文件粒度复用——都属另一条线（看板 P3「增量编译」）。

## 8. 验收

1. `examples`（241 文件）复用 vs 全量：`--verbose` stdout/stderr 逐字节一致，rc 均 0；
2. `docs examples core tests` 全量一致：`Check Files 508 passed (508)` / `Blocks 358 passed | 152 skipped (510)` / `Warnings 3`；
3. `-j 1`、`--stream`（`sort` 后）一致；`--dump-ast`、`--syntax-only` 一致；
4. `mod core;` 文件模块两模式均 rc=1 且输出一致；内联 `mod core { … }` 两模式均通过；
5. `crates/lx/tests/lx_prelude_reuse.rs` 5 例：前四例覆盖 12 夹具逐字节对拍、单文件、dump 与 `mod core` 拒绝，新增 `core_source_uses_std_prelude_and_matches_full` 验证标准库豁免与全量路径一致；
6. 缓存粒度实验：只改 `main.rs` 重建 → 全 hit；改 `sema.rs` → 全 miss；
7. 六条门禁全过（`scripts/test-fast.sh` 仅既有 `tls` 2 + `http2` 7 环境性失败）。

## 9. 第二轮：全量无缓存检查压到约 1 秒

以 `lx check docs tests packages examples/ core --no-cache`（618 文件、533 个文档块）为基准，继续消除三类固定成本：

1. **统一文件调度**：`.lx` 与 `.md` 进入同一个文件级并行队列，不再先查完源码再逐份查文档。多文件时每份 md 内串行查块，单份 md 仍保留块级并行；结果下标不变，非 stream 输出顺序不变。终端进度条最多每 50 ms 刷新一次，避免逐文件 flush 自身成为瓶颈。
2. **标准库基线 + 线程本地快照**：`prelude` 拆成普通与 `check_std` 两个按需 `OnceLock`，后者构建和后续根文件检查均带 `force_std`。每个工作线程首次从全局基线克隆并保存本地快照，同线程后续文件不再抢全局基线 Mutex；基线以递增 id 区分，避免地址复用串快照。
3. **日常 dev 编译器对齐 release 运行参数**：仅 `[profile.dev.package.lx]` 使用 `opt-level=3`、16 个 codegen units，关闭 dev 的 debug 断言与溢出检查；test profile 不变。`lx.sh` 默认路径因此获得与 release 相同的检查速度，代价是编译器源码变动后的构建时间增加。

实测同一台 14 核机器：优化前用户基线 4.59 s；优化后默认 dev 二进制后三轮 **0.909 / 0.985 / 0.917 s**，release 约 0.8–1.1 s（并行任务负载会影响单轮数值）。`core` 单独对拍从 2.31 s 降到 0.91 s（未优化 dev 阶段测得），stdout/stderr 与 `LX_FULL_PRELUDE=1` 逐字节一致；去掉线程本地快照后同机回升到 1.7–2.2 s，因此保留该项。
