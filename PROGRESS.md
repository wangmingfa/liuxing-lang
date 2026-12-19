## 当前进度

| 模块 | 状态 |
| --- | --- |
| 词法分析 `lexer.rs` | ✅ 完整（5 个单元测试） |
| 语法分析 `parser.rs` | ✅ 完整（递归下降，按 SPEC §3 EBNF） |
| AST 与 dump `ast.rs` | ✅ 覆盖 SPEC 全部构造；项/语句/表达式均带 span |
| 语义分析 `sema.rs` | ✅ M2：名字解析、类型检查、移动/复制、闭包捕获 |
| 借用检查（NLL 近似、字段级部分移动） | ✅ M3.1：借用区间判定 + 冲突配对（LX0216/LX0217） |
| AST 子表达式 span（`Expr { kind, span }`） | ✅ M3.2 |
| trait 约束校验（Display/Eq + 泛型 bound） | ✅ M3.3 |
| 代码生成 `codegen.rs`（AST → C99） | ✅ M3.4：标量、struct、enum + `match`、方法、数组、闭包（含捕获）；M3.5：泛型单态化、trait impl 方法体、`print` 走 Display；M3.6：泛型 struct；M3.7：泛型 enum + `match`；M3.8：泛型方法；M3.9：方法自带泛型 `U` + 块状 `match` 分支；M3.10：`if` 作为值、关联函数 `Type::func`；M3.11：`Vec<T>`（new/push/len/is_empty/clear/下标/for）；M3.12：切片 `&v[lo..hi]` / `&[T]`（范围/下标/len/is_empty/for、push 冲突检查）；M3.13：可变切片 `&mut [T]`（写入/形参/返回、容器写冲突检查）；M3.14：切片方法 `fill`/`swap`、`Vec::pop` + 内建 `Option<T>`；M3.15：`Option` 的 `unwrap_or`/`unwrap_or_else`/`expect`/`is_some`/`is_none` 与 `?` 传播（不做裸 `unwrap`）；M3.16：内建 `Result<T,E>` 代码生成（`Ok`/`Err`、`match`、`Result__T__E`）与 `Result` 的 `?` 提前返回；M3.17：`defer` 代码生成（词法作用域逆序清理，覆盖 return/break/continue/`?`）；M3.18：`Result` 安全方法族 `is_ok`/`is_err`/`unwrap_or`/`unwrap_or_else`/`expect`（不做裸 `unwrap`/`unwrap_err`）；M3.19：`Result` 转换方法 `ok`/`err` -> `Option`；M3.20：`Option::ok_or`/`ok_or_else` -> `Result`；M4.1：闭包捕获变量堆提升（外层与闭包共享状态）；M4.2：`for`/`match` 绑定捕获提升；M4.3：闭包返回闭包的类型推断；M4.4：字符串运行时（`lx_str` 长度/比较/拼接、`str.len()`/`is_empty()`）；M4.5：反引号模板插值、字符串范围切片；M4.6：`d` 模板编译期 dedent、统一 `.len()`；M4.7：`Vec` 急切迭代器组合子（`for_each`/`filter`/`fold`/`any`/`all`，闭包实参在语句表达式内展开一次循环）；M4.8：`Vec` 组合子补齐 `map`（结果元素类型由闭包体反推）/`reduce`/`take`/`skip`/`enumerate`/`zip`；M4.11：切片组合子（`&[T]`/`&mut [T]` 上 `for_each`/`any`/`all`/`fold`/`map`/`filter`/`reduce`/`take`/`skip`/`enumerate`/`zip`/`iter`，与 `Vec` 共用一份展开，结果落回 `Vec`）；M4.12：`Map`/`Set` 的迭代入口（`keys()`/`values()`/`pairs()`/`iter()` 产 `Iter` 句柄，跳过空槽与墓碑）；C12：错误处理三形状（`expr catch (e) { }` panic 边界、`{ … } catch (e) { }` 块左值、`expr or { }` 值通道兜底）；M4.10：同名重复绑定（遮蔽）与块作用域隔离（异型/同型都换 C 槽位，块结束恢复名字表）；M4.9：惰性迭代器链 `Iter<T>`（`v.iter()` + `map`/`filter`/`take`/`skip`/`enumerate`/`zip`/`chain`/`step_by`/`flat_map`/`rev` 适配器，`next`/`collect`/`fold`/`count`/`nth`/`last`/`for_each`/`any`/`all` 与 `for x in it` 消费）；C11.1：闭包环境进入 GC（非移动标记-清除 + 显式根区间，作用域式根）；C11.2：字符串/`Vec`/`Map` 数据缓冲进入 GC，标记阶段用对象起点二分索引解析内部指针（切片与 `trim` 视图保活），触发条件为 256KB 堆字节预算；C11.3：触发口径改已提交字节、阈值按 §19.2 比例增长自适应、大对象先抬阈值、分配失败先回收重试一次、`LX_GC_STATS` 诊断；S7：Unicode 字符串口径（`char` 扩到 32 位码点、`s[i]` 改返回 `u8` 并新增 `b'x'` 字面量、`chars()` 改 `Vec<char>`、`trim`/`split_whitespace` 认 Unicode `White_Space`、`to_upper`/`to_lower` 走压缩区间表、`split("")` 按码点切，见 SPEC §6.22） |
| CLI `main.rs` | ✅ `lx check` / `lx build` / `lx run` / `lx doc` / `lx lsp` |

测试：`cargo test` 共 1376 个（736 库内单测 + 640 集成：`args_cli` 5、`array_len_const` 6、`array_value` 3、`catch` 6、`check_cache` 8、`check_parallel` 7、`closure_tail_unit` 1、`codegen_determinism` 3、`const_top` 4、`core_std` 60、`defer_addr_arg` 1、`derive` 14、`doc_strict` 3、`doc_verify` 4、`doctest` 6、`dyn_trait` 16、`errdefer` 8、`ffi` 69、`float_mod` 3、`fn_mut_ref_param` 1、`fn_value` 2、`globals` 7、`http2` 7、`ignore_attr` 6、`impl_inst` 5、`int_widths` 8、`intoiterator_dyn` 6、`isize_usize` 3、`let_wild` 6、`map_field` 2、`map_for` 4、`map_hash` 12、`map_key` 4、`match_short` 6、`named_args` 8、`num_promo` 7、`ok_to_drop` 7、`option_suffix` 7、`or_else` 5、`parser_statement_sep` 6、`pkgtest` 9、`pub_all` 5、`shadow_std` 2、`spawn_closure` 4、`split_core` 5、`struct_update` 8、`test_asserts` 3、`test_parallel` 6、`test_snapshot` 4、`tls` 4、`tls_single_frame` 6、`trait_assoc` 18、`trait_bound_dispatch` 10、`trait_default` 3、`trait_impl_sig` 9、`trait_inheritance` 7、`trait_module` 8、`trait_generics` 5、`trait_method_generics` 6、`trait_async_dyn` 7、`trait_async_methods` 6、`type_alias` 10、`unit_value_slot` 6、`unwind_addr_frame` 3、`unwind_cell_ptr` 1、`unwind_empty_frame` 4、`unwind_frame_chain` 5、`unwind_prescan` 2、`unwind_scalar_frame` 7、`unwind_try_early` 1、`unwind_volatile` 1、`vec_init` 6、`xml_dsl` 4，含 NLL、字段级部分移动、span 精度、trait 约束、`self` 字段写入、`print`/`println` 只读实参、闭包环境与 `Vec` 组合子展开、`map` 元素类型反推、惰性链的状态与 `next` 展开、迭代器借用冲突、遮蔽重绑定的槽位与块作用域恢复、切片与 Map/Set 迭代的借用冲突、GC 根登记、缓冲托管与启用开关）。


## 构建与运行

用本机已有的 rustup 工具链（版本不绑定，见下）。交互式终端需自行把 cargo 放进 `PATH`（rustup 默认装好就有）；非交互 shell（脚本、CI、Agent）先加载 `env.sh`——它会按本机 `RUSTUP_HOME`/`CARGO_HOME`（已设置则尊重，否则回退 `~/.rustup`/`~/.cargo`）配好工具链，并把 `CARGO_TARGET_DIR` 指到本仓库的 `target/`：

```sh
cd <本仓库路径>          # 换成你的 checkout 位置
source env.sh

cargo build
cargo test
cargo run -p lx -- check examples/basics/scalars.lx --dump-ast
```

二进制产物默认在 `$CARGO_TARGET_DIR/debug/lx`（env.sh 已设为仓库 `target/`）；要用就直接 `cargo run -p lx -- …`。想换 target 目录就在 source 前 `export CARGO_TARGET_DIR=…`。

**测试（按二进制并行，本地与 CI 同一条路径）**：`./scripts/test-fast.sh`。`cargo test` 串行启动每个测试二进制（79 个，本机约 1:22），墙钟由「最慢的那个二进制」决定，而二进制彼此是独立进程、互不依赖——并行跑之后墙钟 ≈ 最慢二进制 × 轮数，本机实测 **1:35 → 54s（约 1.8×；测量时机器有负载，空载更高）**。脚本先把二进制编好（`--locked`），再并行启动（默认 `min(核数, 4)` 个二进制 × 每个 4 线程，CI runner 核少自动降到 2），并让测试内的 `lx` 用 `-O0` 编译生成代码（测试不关心优化级别，单个 ~7000 行 C 从 124ms 降到 85ms）。用 `TEST_PARALLEL` / `TEST_THREADS` 调并发、`LX_OPT_LEVEL=1` 关掉 O0；退出码与 `cargo test` 一致（任一二进制失败即非 0），语义与 `cargo test --locked --workspace` 完全等价（workspace 只有 `crates/lx`）。

**运行库缓存编译**：`build`/`run` 把生成 C 里的运行库（GC/字符串/panic，几千行）按「运行库全文 + cc + flags + target」缓存成 `.o`（默认 `temp_dir/lx-rt-cache`，`LX_RT_CACHE_DIR` 可覆盖），程序部分每次现编再链接；站点表（§9.3）随程序走，运行库文本因此跨程序稳定，重复构建不再重编运行库（实测 ffi 套件 user CPU 28.1s → 25.0s，约 -11%；标准 `cargo test` 墙钟受套件内并行掩盖，收益在 CPU 与快轮口径）。`--split` 同一套缓存；`--emit-c` 产物除 `LX_SITE_COUNT` 改字面计数（跨编译单元需要）外逐字节不变。

编译器 `LX_OPT_LEVEL=0|1|2|3|s` 控制生成 C 的 `cc` 优化级别（默认 1），仅影响编译速度与产物性能、不改语言语义；`LX_JOBS=N` 控制 `lx check` 的多文件检查、`lx check --verify-output` 的文档块与 `lx test` 的并行度（默认 CPU 核数，1 = 串行）；`LX_TEST_LIVE=0` 关闭 `lx test` 在交互终端里的实时进度显示，强制回到原有的顺序输出（管道/CI 下本来就按顺序重放）。`LX_GIT_CACHE_DIR` 覆盖 git 依赖缓存目录（默认 `$XDG_CACHE_HOME/lx/git` 或 `~/.cache/lx/git`），`LX_GIT` 指定 git 可执行文件（默认 `git`）。

没有 `rust-toolchain.toml`，不绑定具体版本。

## CLI

```
lx check <文件|目录>... [-j N] [--verbose] [--dump-ast] [--syntax-only] [--no-cache]   词法 + 语法 + 语义检查（多文件 .lx 默认按 CPU 核数并行，结果缓存复用）
lx build [<文件.lx>] [-o <可执行>] [--emit-c [<输出.c>]] [--locked] [--bin <名字>]
                                                  前端检查 → C99 → cc 编译 → 可执行
lx new   <目录> [--lib] [--name <包名>]           生成包骨架（lx.toml + main.lx / lib.lx）
lx run   [<文件>...] [--bin <名字>]               生成 C99 → cc 编译 → 运行 → 清理
lx fmt   <文件.lx>... [--check] [--stdout]        重排缩进与行内空格，不改变换行结构
lx doc   <文件.lx|目录>... [-o <输出.md>] [--strict]  从 `///` 注释生成 Markdown 手册（默认 stdout；`--strict` 对缺文档的 pub 项告警）
lx test  <文件.lx|目录>... [-j N] [--filter <子串>] [--list] [--ignored] [--update]
                                                  跑标了 `#[test]` 的函数（一测一进程，默认按 CPU 核数并行），并顺带跑 `///` 注释里的 ```lx 块；`--ignored` 只跑 `#[ignore]` 的测试，`--update` 生成/刷新 `#[snapshot]` 测试的快照文件
                                                  包内 `X_test.lx` 黑盒（`@X::` 只见 pub）、`X_wbtest.lx` 白盒（拼进 `mod X`，私有也可见）
lx lsp                                            语言服务器（stdio），供编辑器接入诊断/悬停/跳转
```

`check` 和 `run` 都接受多个文件，`.md` 也行：会把文档里的 lx 围栏块抽出来逐块处理，见下节「文档代码块」。`lx check` 还接受目录：递归查找目录下的 `.lx` / `.md` / `.markdown`（跳过以 `.` 开头的隐藏文件/目录和符号链接，目录内结果按路径排序），可与文件参数混用并保持命令行顺序；目录里没有可检查文件时报错退出 2。`lx check` 检查多个 `.lx` 时默认按 CPU 核数并行（受 `LX_JOBS` 与 `-j N` 控制，`-j 1` 串行）；输出仍按展开后的文件顺序回放，并行与串行的 stdout/stderr 逐字节一致。`.md` 文件保持原有的块级并行。

`.lx` 检查结果默认缓存到 `target/lx-check-cache/v1/`（编译器二进制所在 target 下，已忽略），未变化的源文件直接回放上次诊断，重复 `check` 不再重跑语义分析。缓存键覆盖源文件内容、展开时读到的模块文件、`lx.toml` 依赖图、二进制指纹、影响输出的选项与颜色状态；改依赖或重建编译器都会失效。`--no-cache`（或 `LX_NO_CHECK_CACHE=1`）强制全量重查，`LX_CHECK_CACHE_DIR` 可换目录，`LX_CHECK_CACHE_STATS=1` 在 stderr 打命中/未命中计数。`.md` 代码块走同一套缓存：键额外覆盖文档原文、生效的 `lx.dsl.toml`、`--verify-output` 用的 `CC`，改文档/改配置/换 cc 都会重查；74 个 md、358 个块的文档集重查从约 15 s（release）降到几十毫秒。

默认只显示 warning / error 与末尾汇总（`Check Files`、有 `.md` 时加 `Blocks`、非零的 `Warnings` / `Errors`，交互终端再加 `Duration`），逐文件「检查通过」和 `.md` 块通过/跳过明细都不打印；加 `--verbose`（`-v`）恢复完整明细（汇总仍保留）。

`lx build` 默认把可执行文件放在**源文件同目录、同名**（`examples/basics/hello.lx` → `examples/basics/hello`），`-o` 可改名或换路径；`--emit-c`（或 `--c <路径>`）只生成 C99 源码、不编译，用于看中间产物或自己调 `cc` 参数。

`lx doc` 把源码里的文档注释整理成 Markdown：`///` 是项说明（紧贴在被说明的 `fn`/`struct`/`enum` 上方，`#[test]` 这类属性行不算断开），`//!` 是文件说明，`//` 普通注释不进手册，空行会断开注释块。签名从 AST 渲染（`pub fn fib(n: i32): i32` 这样的标题），`impl` 里的方法各自成小节。手册开头自动生成目录（文件→项两级，GitHub 风格锚点，重名加 `-1`/`-2`）。给目录时只看该目录下直接的 `*.lx`（不递归），有 `lx.toml` 就用它的 `[package] name` 当手册标题。语法有错时不产出文档、直接报诊断（退出码 1）。

`lx doc --strict` 额外检查所有 `pub` 项（含 `impl` 内的 pub 方法）：缺 `///` 的给 `W0120` 告警写到 stderr，**只告警不阻断**（退出码仍 0，手册内容不变）。无话可写的项放一行空的 `///` 即算显式占位、不告警；这条是「先告警、存量补齐后再转门禁」的文档质量线入口。

丢弃 `Result`/`Option` 的语句位置会给 `W0121` 告警（只告警不阻断）。确实是有意丢弃时，在**同一行末尾**写行内豁免标记 `// ok-to-drop: <原因>` 压掉它，原因限 `cleanup` / `error-slot-taken` / `no-channel` / `logging` 四值；测试文件（`*_test.lx`/`*_wbtest.lx`/`tests/` 目录）零容忍，单文件超过 3 处也会告警——豁免是约定，不是白名单。详见教程 15 §15.8。

`lx run` 用 `$CC`（缺省 `cc`，macOS 上是 clang）编译到临时目录，跑完删除可执行文件和中间 `.c`。`run` 不接受 `--c`/`-o`，要留产物请用 `build`。

不给文件时 `build`/`run` 按当前目录 `lx.toml` 的 `[[bin]]` 选入口：只有一个直接用，多个要 `--bin <名字>`，产物名用 `[[bin]]` 的 `name`；`[package] kind = "lib" | "bin" | "lib+bin"` 声明包的类型（省略则按文件推断），声明与磁盘不符报 `LX0294`。见 `examples/multi_bin/`。

产物位置：`build` 的中间 `.c` 也在临时目录，源码树里只有最终可执行文件；`--emit-c` 才会在源码旁留 `.c`。

退出码：0 通过 / 程序返回 0，1 有诊断或程序返回非 0，2 用法错误。程序被信号杀掉（崩溃、`kill` 等）时按 shell 惯例给 `128 + 信号号`——段错误是 139——并在 stderr 打一行 `error: 程序被信号 11（SIGSEGV）终止`，不会压成普通的 1。

```sh
lx run examples/basics/hello.lx
# → Hello, Liuxing
# → 3

lx doc examples/multi_bin          # 目录 → 手册打到标准输出
lx doc examples/multi_bin -o multi_bin.md   # 写成文件

lx test examples/tooling/tests.lx          # 跑 `#[test]` 函数，一测一进程
lx test examples/tooling/ -j 1     # 串行跑（默认按 CPU 核数并行）
lx test examples/tooling/ --filter doc@    # 只跑 `///` 注释里的文档示例
lx test examples/tooling/ --filter vec     # 目录里名字含 vec 的测试
lx test src/                       # 包目录：收 lib.lx / main.lx / *_test.lx / *_wbtest.lx
```

## 文档代码块

教程 `docs/tutorial/` 与设计稿 `docs/design/` 里的示例都是活的：`lx check docs/tutorial/*.md docs/design/*.md` 把每个 lx 围栏块当成独立编译单元检查，`lx run docs/tutorial/*.md` 把教程里能运行的那部分真的跑一遍。诊断行号直接指向 `.md` 里的真实行，不是块内偏移。

再带上 `--verify-output`，会把每块真的执行一遍，逐行核对行尾的 `// 输出` 注释。注释里写的就是实际结果，改了语言行为却忘了改注释时会直接报错。目前 18 章有 52 个块、137 行输出参与核对。块与块之间无依赖，**默认按 CPU 核数并行检查**（本机 14 核对全量教程+设计稿从 32s 降到约 6s），诊断按原顺序回填，输出与串行逐字节一致；`LX_JOBS=N` 可覆盖并行度（`LX_JOBS=1` 为串行）。

注释写法：

| 写法 | 含义 |
| --- | --- |
| `// 输出 3`、`// 输出 "hello"` | 该行恰好产生一行输出；含空格、标点的文本要用引号括起来 |
| `// 依次输出 0 1 2` | 循环之类一次产生多行 |
| `// 输出 4 行` | 只断言这一行产生 4 行（HTML、JSON 这类多行文本），不比对内容 |
| `// 本分支不执行` | 该行不该有输出（没走到的 `match` 分支） |
| `// 不产生输出` | 该行不该有输出（只定义不调用的闭包、`panic` 之前的求值） |
| `// 输出 25（dist 返回平方和）` | 中文括号是解释，比对的是括号前的 `25` |

整行注释（含被注释掉的 `// println(...)`）不算输出行，不会被要求写期望值。

以下情况不参与核对，输出里会标“输出未校验”：注释含中文说明（如 `// 输出传入的标签`）、函数体里有 `println`（行数取决于调用次数）、用了不换行的 `print`、多个 `defer println`（后登记先执行，输出顺序与代码行序不同）、`should-fail` 反例块（校验对象是诊断而不是运行输出）、以及超出代码生成覆盖范围的块。

围栏可以带标记：

| 标记 | 含义 |
| --- | --- |
| `lx` | 默认。能独立编译就检查，不能就按片段处理 |
| `lx no-run` | 纯示意（语法速查表、占位符），整块跳过 |
| `lx should-fail` | 反面示例，必须检查报错；通过反而算失败 |
| `lx warn-ok` | 块本身在演示某个告警（如 `W0111`），告警不算文档缺陷，只卡错误 |
| `lx should-panic` | 反面示例，必须跑起来并**非零退出**（越界、没兜底的 `match`）；正常退出反而算失败，与 `#[should_panic]` 同义 |

标记按词精确匹配；写了上表以外的词（比如手滑成 `lx warn`）直接报 “未知的围栏标记”，
不会静默退化成普通 `lx` 块——否则那一块的告警就会被当成文档缺陷。

每块的判定规则：

- 含顶层 `fn main`：完整检查，`run` 时执行并打印 stdout。
- 只含 `fn`/`struct`/`enum`/`impl` 等项：完整检查（库式代码，不需要 main）。
- 纯语句片段：包进 `fn main` 后检查；诊断出现未定义名字/类型（`LX0206`/`LX0207`/`LX0249`）时视为“引用了上文块”，跳过而不报错。
- 项和语句混在同一块：lx 不支持嵌套 `fn`，无法独立成编译单元，跳过。

`run` 里分三种结果：正常执行、跑不通（前端或 `cc` 报错、运行时非零退出）、超出代码生成覆盖范围（前端过了但 C99 生成不了，属实现限制，不计为文档错误）。

`--verify-output` 下**跑不通就算失败**，不再降级成「跳过」：编不过、运行时 panic、非零退出都会让门禁变红，诊断里带 `.md` 行号和退出码。要演示 panic 的示例在围栏写 `should-panic`，那种块反过来要求非零退出——否则「示例跑不起来」会一直躲在「跳过」里（`08.collections.md` 的 `drain` 越界示例就这么漏过一次）。

CI 里跑 `lx check docs/tutorial/*.md docs/design/*.md` 即可挡住“改了语言行为、文档没跟上”。

**设计稿的门禁口径**：`docs/design/` 描述的是目标语法，不可能全部可编译——闭包参数类型推断、
`fn(...) { ... }` 匿名函数、`defer`、`fn mut(...)` 的借用调用目前都还没实现。这类块标 `no-run`，
并在块首用一行注释写清卡在哪条能力上；实现落地后删掉标记就自动变成真门禁。设计稿里已经能编译的
部分（类型语法、已实现的闭包形式、`Vec` 基本操作）正常参与检查，改坏了会当场变红；演示「旧行为
不再合法」的块标 `should-fail`，将来语义再变也能发现。当前 44 个块里 12 个真检查、32 个显式跳过。

## 格式化（`lx fmt`）

`lx fmt` 基于词法记号重排源码，**不建 AST**：

- **只改空白**：行首缩进（花括号深度 + 未闭合 `(`/`[` 的续行）、行内 token 之间的空格、行尾空白、连续空行、文件末尾换行。
- **不动换行结构**：不主动拆行或合行，因此不会因为排版把一行长表达式打散。
- **字面量与跨行注释整行原样保留**：字符串、模板字符串（`\`...\``/`d\`...\``）、字符字面量、跨行块注释所在的行一个字符都不改。
- **注释按列对齐保留**：行尾注释前的空白原样搬运，`println(x)      // 说明` 这类对齐不会被压成一个空格。
- **token 无法区分的写法保守处理**：`Vec<i32>`（泛型）与 `a < b`（比较）两边的空白保持原样；行首的 `-`/`+`/`*`（负号还是跨行续写）也按原样保留。

```sh
lx fmt $(find examples -name "*.lx" | sort)   # 就地格式化，只打印实际改过的文件
lx fmt examples/basics/hello.lx --check # 只检查；需要格式化时退出码 1 并列出文件
lx fmt examples/basics/hello.lx --stdout # 结果打到标准输出，不落盘
```

幂等性是被测出来的：`examples/` 下的 `*.lx` 示例与 `docs/tutorial/*.md` 里 275 个 ```lx 代码块，除 `docs/tutorial/21.appendix.md` 的两段纯表达式片段外经 `lx fmt` **全部零差异**——格式化器的输出就是仓库现有风格。单测里另有对全部示例的“格式化两次结果相同”断言。

已知边界：`fmt` 只处理 `.lx`，不接受 `.md`（文档里的代码块请用 `lx check` 校验）；源码有词法错误时跳过该文件、原样保留，退出码 1。

## 用 `lx.sh` 当“已安装的 lx”

仓库根目录的 `lx.sh` 把构建 + 运行包在一起，用法跟正式发布的 `lx` 一样，可从任意目录调用：

```sh
./lx.sh check examples/types/shape.lx --dump-ast
./lx.sh build examples/basics/hello.lx                  # → examples/basics/hello
./lx.sh build examples/basics/hello.lx --emit-c         # → examples/basics/hello.c（只看 C）
./lx.sh run   examples/basics/hello.lx          # → Hello, Liuxing / 3
./lx.sh check docs/tutorial/*.md docs/design/*.md --verify-output  # 检查教程与设计稿代码块
./lx.sh reference --check                # 校验 22 章 Reference 与源码一致
```

- 自动加载 `env.sh` 里的 Rust 工具链（交互式 zsh 已有的话不会重复设置）。
- 二进制缺失或源码比它新时，自动 `cargo build -q`；之后直接执行，不再构建。
- 参数原样转发给编译器，**退出码也原样透传**，能直接用在脚本和 CI 里。
- `./lx.sh --help` 打印完整命令表（子命令、各自参数、环境变量、退出码）；帮助文案只有一份、放在编译器里，脚本不会和二进制写成两套。
- `LX_BIN=/path/to/lx` 可指定现成二进制（跳过构建）；`LX_PROFILE=release` 用 release 构建。
- `./lx.sh install` 把脚本软链成 PATH 里的 `lx`（默认落到 `$CARGO_HOME/bin`，其次 `~/.local/bin`），之后任意目录都能直接 `lx check ...`；`./lx.sh uninstall` 只移除指向本仓库的链接。
- 装一次就够了：源码更新后脚本会自己比对时间戳并重建，不用重跑 `install`。只有仓库搬家、或软链被删掉时才需要再执行一次。

## CI 与发布

GitHub Actions 配置在 `.github/workflows/`：

- `ci.yml`：`push main`、`pull_request`、手动触发都跑。必过门禁是四平台（`ubuntu-latest`、`macos-15-intel`、`macos-latest`、`windows-latest`）的 `cargo build` / `scripts/test-fast.sh`（按二进制并行，语义同 `cargo test`）、教程与设计稿代码块的 `lx check docs/tutorial/*.md docs/design/*.md --verify-output`、`lx reference --check`（22 章手册与 core/sema 源码一致）、示例冒烟，以及 tree-sitter 语料测试。Windows runner 只有 MinGW 的 `gcc`、没有 `cc` 别名，job 里显式设 `CC=gcc`；调用编译器统一走 `cargo run`，避开 `lx.sh` 不带 `.exe` 的路径问题。`rustfmt` / `clippy` 单独一个 job，**只报告、不阻断**——存量告警清理完再转为门禁。
- `release.yml`：推 `v*` tag 或在 Actions 页面手动输入版本号触发。先校验 tag／输入版本与 `crates/lx/Cargo.toml` 一致，再四平台构建 `lx`，最后汇总上传到一个 GitHub Release。

发布一个版本：

```sh
# 1. 改 crates/lx/Cargo.toml 的 version（如 0.1.0），提交并推送
git tag v0.1.0
git push origin v0.1.0
# → 自动产出 lx-0.1.0-{linux-x86_64,macos-x86_64,macos-aarch64}.tar.gz
#           及 lx-0.1.0-windows-x86_64.zip
```

每个包内含 `lx` 二进制（Windows 上是 `lx.exe`）、`README.md`、`LICENSE`；解压后把 `lx` 放进 `PATH` 即可。Windows 用户需自备 MinGW `gcc`（runner 上验证过 GCC 15.2.0 可用），因为 `lx run` / `build` 靠外部 C 编译器把生成的 C99 编成可执行；生成的 C 依赖 GCC/Clang 的语句表达式 `__extension__ ({ … })`，MSVC 不可用。手动触发适合重发产物：在 Actions 页选 Release workflow → Run workflow，输入与 `Cargo.toml` 相同的版本号；若该 tag 的 Release 已存在，`gh release create` 会失败，需先删除旧 Release 再重跑。

## 编辑器扩展（Zed / VSCode）

`extensions/` 下有 Zed 与 VSCode 两套扩展，共用编译器内置的 `lx lsp`（诊断、悬停、跳转、补全、大纲）。两者都接入了 `lx.dsl.toml`：独立配置语言（Zed 为 `lx DSL Config` 复用 tree-sitter-toml；VSCode 为 `lx-dsl` 按文件名关联并配专用 TextMate 语法）、配置诊断与补全（节头/键名/`base`/`roots`/`render`/`text_render`/`prefix`），`render`/`text_render` 候选同时扫描已打开文档与配置目录/工作区根下的 `.lx` 文件符号，改配置会联动刷新已打开 `.lx` 文档的 DSL 诊断。文件图标用项目 logo：`.lx` 与 `lx.dsl.toml` 在 Zed 里选 `Liuxing Icons` 图标主题即可，VSCode 走 `contributes.languages[].icon`（浅色/深色各一份），见 `assets/logo.png`。

跳转分四类，都在 `lx lsp` 里实现：

- **限定路径**：`@shape::make_rect(...)`、`@shape::poly::name()`，按 `<包根>/shape.lx`、`<包根>/shape/poly.lx` 定位；
- **`use` 后裸名**：`use @lib::fib;` 之后写 `fib(10)`，跳到 `lib.lx` 里 `fib` 的定义；`use @lib::Color::Red;` 之后用 `Red` 跳到枚举变体；
- **`use` 行本身**：光标落在 `use @geo::poly::tri_area;` 的 `poly` 上跳模块文件、落在 `tri_area` 上跳函数定义；
- **依赖别名**：`use libpkg::hi;` 按当前 `lx.toml` 的 `[deps]` 找到依赖包，再用依赖自己的 `[lib] path`（或默认 `lib.lx`）定位源码。

包根按"最近的 `lx.toml` 所在目录"算，`@`/`self::`/`super::` 都相对它解析；inline `mod util {}` 仍在本文件内解析。诊断按模块展开后的源码计算，再经 `SourceMap` 还原到各原文件，`@` 路径不会被误报为语法错误；子文件的诊断归子文件，不混入父文件。改动子模块时，依赖它的已打开文件会连带重算诊断（含 `main -> shape -> poly` 这种多跳链，中间模块不必打开）；展开读的是编辑器缓冲区，所以**未保存**的改动也会立即反映到父文件诊断里。安装与开发说明见 `extensions/README.md`。

VSCode 从源码软链安装（改扩展时最方便，在仓库根执行）：

```sh
mkdir -p ~/.vscode/extensions
ln -sfn "$PWD/extensions/vscode-lx" \
  ~/.vscode/extensions/wmf.liuxing-lang-0.0.1
```

VSIX 打包与安装：

```sh
cd extensions/vscode-lx
npm run package                      # 用 npx 调 vsce，不生成 node_modules
# → liuxing-lang-0.0.1.vsix（被 .gitignore 忽略）

code --install-extension liuxing-lang-0.0.1.vsix --force
code --uninstall-extension wmf.liuxing-lang       # 卸载
```

没有 `code` 命令时，在 VSCode 扩展面板选 `…` → `Install from VSIX...`，手动选生成的 `.vsix`。安装后重开窗口；语言服务器按 `lx.languageServer.path` → PATH 里的 `lx` → 仓库根 `lx.sh` 的顺序定位。详情见 `extensions/vscode-lx/README.md`。

## 目录

```
Cargo.toml            workspace
crates/lx/
  src/main.rs         CLI（check / build / run）
  src/lexer.rs        词法（Newline 记号、`(`/`[` 内抑制换行）
  src/parser.rs       递归下降语法分析
  src/ast.rs          AST 定义 + tree dump
  src/sema.rs         语义分析（名字解析 / 类型 / 移动 / 捕获 / 借用 / trait）
  src/codegen.rs      AST → C99（M3.4 + M3.5 单态化）
  src/diagnostics.rs  错误渲染
examples/
  hello.lx            函数、let、println（可 `lx run`）
  const_top.lx        顶层 `const`：编译期折叠、按值内联、前向引用、结构体/元组/数组常量（可 `lx run`）
  scalars.lx          整数/浮点/bool、while、loop、if、递归调用（可 `lx run`）
  records.lx          struct、`impl` 方法、`&T` 参数、数组、下标、`for-range`（可 `lx run`）
  or_match.lx         或模式 `|`：无绑定并列、各备选同名绑定共用分支体、字段/标量/守卫（可 `lx run`）
  enums.lx            enum 三种变体形态 + `match` 面积计算 + enum 数组（可 `lx run`）
  shape.lx            struct/enum/impl/match/while/for/range/无捕获闭包（可 `lx run`）
  borrows.lx          部分移动 + NLL + `*r = 2`（可 `lx run`）
  closure.lx          闭包工厂 `fn mut(): i32`（DESIGN §7 / P1-09）（可 `lx run`）
  closures.lx         捕获闭包：计数器（`fn mut`）与加法器（`fn`）（可 `lx run`）
  closure_shared.lx   捕获变量堆提升：外层读闭包修改、两个计数器实例相互独立（可 `lx run`）
  for_match_capture.lx `for` 范围/切片绑定与 `match` 分支绑定的捕获提升（可 `lx run`）
  nested_closure.lx   闭包返回闭包：`make(start)` 返回带捕获环境的计数器（可 `lx run`）
  traits.lx           trait 声明、`impl Display`/`impl Measurable`、泛型 `show<T: Display>`
  generics.lx         `id<T>` 在 5 种具体类型上单态化 + `show<T: Display>`（可 `lx run`）
  generic_structs.lx  `Pair<T>` 字段推断/期望类型/嵌套实例/泛型函数返回（可 `lx run`）
  generic_enums.lx    `Maybe<T>` 载荷推断/`match` 分支/`Maybe__i32`/`__f64`/`__s`（可 `lx run`）
  generic_methods.lx  `impl Pair<T>` / `impl Maybe<T>`、`fn map<U>`（含闭包实参）、块状 `match` 分支、右值接收者（可 `lx run`）
  if_expr.lx          `if` 作为值（含 `else if` 链、块内 `let`）、`Point::new` / `Pair::new` 关联函数（可 `lx run`）
  vecs.lx             `Vec<T>`：new/push/pop/下标赋值/len/for，含 `Option` 解构、`Vec<Point>` 与 `Vec<f64>`（可 `lx run`）
  option.lx           `Option`：unwrap_or / unwrap_or_else / expect / is_some / is_none、`?` 提前返回（可 `lx run`）
  result.lx           `Result`：Ok/Err 构造、match 解构、`?` 提前返回（可 `lx run`）
  catch.lx            `expr catch (e) { … }` panic 边界：正常取值、接住并绑 `e`、省略绑定、块左值、再抛（可 `lx run`）
  or_else.lx          `expr or { … }` 就地兜底：`Result` 绑 `e`、`Option` 无载荷、嵌套/当实参（可 `lx run`）
  defer.lx            `defer`：逆序清理、return/continue 路径（可 `lx run`）
  drop.lx             析构顺序：用户 `drop` → 逆序字段 → `defer` 先于局部量 → 形参最后（可 `lx run`）
  drop_exits.lx       出口释放：`?` 提前返回释放已初始化局部量、语句级临时值在语句末释放（§4.2、§4.3）（可 `lx run`）
  enum_drop.lx        枚举载荷析构：按 tag 分派活跃变体、载荷逆声明序递归（§3.5）（可 `lx run`）
  match_move.lx       `match` 的 move 追踪：分支绑定接管载荷、被匹配值按掩码让位（§7.2）（可 `lx run`）
  close_contract.lx   `close()` 契约：幂等收尾、defer 注册、未关闭告警 W0101（§6）（可 `lx run`）
  panic_drop.lx       清理期 Panic：失败不中断、延迟重抛（退出码 101）、双重 Panic abort（§5）
  drop_gc.lx          析构期间的 GC 根：析构体内分配触发回收，被析构对象自己的缓冲仍存活（可 `lx run`）
  drop_partial_move.lx 部分移动：`drop` 内 move 出字段、glue 跳过该字段、局部量先释放（§7.1-7.4）（可 `lx run`）
  drop_move_panic.lx  move 出的局部量在 `drop` 体 Panic 时仍释放（§7.3）（退出码 101）
  drop_field_chain.lx 字段链部分移动：`self.cfg.backend` 只让位自己，同级字段照常释放（§8.3）（可 `lx run`）
  cleanup_report.lx   清理报告：站点表还原 文件:行/类型/路径，`cleanup_total/failures/detail` 读取接口（§9）（可 `lx run`）
  cleanup_boundary_report.lx 报告跨保护边界汇聚：正常返回 / Panic 展开 / 取消三条路径（§9.6、§10.4）（可 `lx run`）
  tests.lx            `#[test]` 全场景：普通通过、`assert_eq`、`#[should_panic]`（panic 与断言失败两种来源）、`#[ignore]` 跳过、`#[snapshot]` 快照（`lx test`，`--update` 刷新 `.snap`；预期失败的 `assert`/panic 示例见 `failing/tests_failing.lx`，`failing/map_subscript_missing.lx` 演示缺键下标 panic 退出 101）
  gc_closures.lx        GC：闭包环境/捕获单元的分配与回收压力（可 `lx run`）
  slices.lx           切片：`&a[1..4]` / `&a[..]` / `&a[..=2]` / `&v[1..]`、`&[T]` 与 `&mut [T]` 形参、`s[i]` 读写、`len`/`is_empty`、`fill`/`swap`（可 `lx run`）
  print_lines.lx      `print` 不换行 / `println` 末尾换行 / 无参 `println()`（可 `lx run`）
  strings.lx          字符串运行时：长度/拼接/比较、反引号 `${}` 插值、`d` 模板编译期 dedent、`s[lo..hi]` 切片（可 `lx run`）
  unicode_str.lx      Unicode 字符串口径：`char` 码点、`b'x'` 字节字面量、`s[i]` 是字节、`chars()`、`from_chars`、`to_bytes()`（可 `lx run`）
  collections_iter.lx 切片组合子 + Map/Set 迭代入口（`keys`/`values`/`pairs`/`iter`、墓碑跳过、链式消费）（可 `lx run`）
  gc_medium.lx         中对象档位与大对象路径：4KB/6KB 走档位复用、40KB 走独立路径（可 `lx run`）
  gc_views.lx 字符串/`Vec`/`Map` 缓冲的回收与视图保活（`trim` 视图跨作用域、切片跨垃圾分配）（可 `lx run`）
  vec_iter_mut.lx     `Vec::iter_mut` 就地改元素：`&mut Vec<T>` helper、struct 字段、`str` 元素、`&mut [T]` 切片、`next` 手工推进、空集合与 `break`（可 `lx run`）
  iter_lazy.lx        惰性迭代器链：`v.iter().map().filter().take().collect()`、`next` 手工驱动、`for x in it`、`enumerate`/`zip` 元组、链上可变捕获（可 `lx run`）
  iterators.lx        `Vec` 急切组合子：`filter`/`fold`/`reduce`/`map`/`take`/`skip`/`enumerate`/`zip`/`any`/`all`/`for_each`、捕获谓词、反推元素类型、元组元素（可 `lx run`）
  multi_bin/          一个包两支入口：`[[bin]]` 登记 `tool`/`bench`，共用 `lib.lx`（`lx run --bin tool`）
  multi_file/         跨文件模块：`main.lx` + `geom.lx` + `shape.lx` + `shape/poly.lx`，按 `@` 路径自动加载，只跑入口即可（可 `lx run`）
  更多特性场景（均与 `tests/core` 对拍，可 `lx run`，除非另注）：
  errdefer.lx         错误路径清理：`errdefer` 只在 `?`/panic 出错时执行，正常返回只跑 `defer`；嵌套块、局部捕获、循环出口
  let_wild.lx         `let _ = expr`：求值并丢弃、不绑定不进借用表，副作用照常
  for_index_bind.lx   `for i, v in xs` 下标+元素双绑定：Vec/数组/切片/iter_mut/pairs/结构体/通配符/break-continue
  for_tuple_binding.lx `for (k, v) in ...` 元组解构：Map.pairs/数组/Vec/iter_mut/通配符/嵌套元组
  loop_match_break.lx `match` 分支里的 `break`/`continue`/带值 `break` 作用于外层循环（含 defer）
  match_short.lx      match 变体短写（省略枚举名）与全名混用
  block_expr_body.lx  块表达式/语句体与半角分隔写法
  statement_sep.lx / item_sep.lx / for_temp_iter.lx / defer_addr_arg.lx  语句与项分隔、for 临时迭代器、defer 捕获地址
  num_promo.lx        统一数值提升与符号混合规则（已有示例，含浮点 `%`；边界见 float_mod.lx）
  float_mod.lx        浮点 `%`：libm fmod 结果符号跟随被除数
  int_widths.lx       i8/i16/u8/u16/isize/usize 真宽度、回绕、`as` 截断、打印符号扩展、窄类型容器/数组/元组与 match
  isize_usize_impl.lx `impl isize` / `impl usize` / `impl i64` 各自独立、容器与字段反推表键、64 位边界
  fn_value.lx / type_alias.lx / fn_mut_ref_param.lx / fn_shadow.lx / closure_tail_unit.lx  函数值（含字段/下标/调用结果间接调用、泛型函数作值）、类型别名、`&mut` 形参、同名函数遮蔽、unit 尾表达式闭包
  const_top.lx        顶层 `const`：按值内联、前向引用、窄类型回绕、结构体/枚举/元组/数组常量、`&常量`
  pub_all.lx          `pub(all)` 一键公开 struct 字段 / enum 变体字段
  mut_receiver.lx     `&mut self` 写入穿透调用方句柄（Vec/Map）
  ord_cmp.lx / ord_then.lx  Ordering 三态、`reverse`、`then`/`then_with` 延迟求值与链式排序
  option_suffix.lx    `T?` 后缀糖：返回/let/字段/泛型实参/元组/fn 返回位/双层 Option/数组载荷与 `?` 传播
  derive.lx           `#[derive(Eq, Ord, Display)]` 结构体/枚举/嵌套/泛型约束、排序与 assert_eq
  trait_default.lx / trait_default_generic.lx / trait_assoc.lx / trait_assoc_default.lx / trait_assoc_bound.lx / trait_assoc_bounds.lx / trait_assoc_polish.lx / trait_inheritance.lx / trait_bound_dispatch.lx / trait_generics.lx / dyn_trait.lx
                      trait 默认方法回落/覆盖、泛型默认方法、关联类型声明与绑定、默认体里的 Self::Item、关联类型界限全量强制（Copy/Display/Eq/Ord/Hash/用户 trait，含默认回落与泛型 impl）、泛型 impl 关联类型、trait 单/多重继承与父关联类型/约束传递、泛型 bound 方法解析与关联类型投影单态化
  impl_inst_container.lx / impl_inst_key.lx / impl_inst_mixed.lx / impl_inst_trait.lx / impl_method_generics.lx
                      impl 实例化/容器/键/混合/trait 组合、泛型关联函数与实例方法
  vec_get.lx          Vec::get/get_mut/first_mut/last_mut 与 Map::get 的 Option 借用口径（越界、负下标、空表、结构体改字段）
  vec_min_max.lx      min/max/min_by/max_by/binary_search_by（Ord/闭包/空表/命中与插入点）
  vec_more.lx         swap/extend/dedup/Vec<str>::join
  vec_sort.lx / vec_sort_cmp.lx  sort/sort_by/sort_unstable/dedup_by 与按 cmp 排序稳定/降序
  vec_search.lx       binary_search/sort_unstable/dedup_by/contains/index_of
  vec_key.lx          sort_by_key/sort_unstable_by_key/dedup_by_key/binary_search_by_key
  vec_slices.lx       split_at/chunks/windows/rotate_left/rotate_right 视图与原地旋转
  vec_drain.lx        drain(begin,end)：取出一段并收缩源向量（裁剪/空段/所有权搬运）
  vec_iter_mut.lx     Vec::iter_mut 就地改元素（&mut helper、结构体字段、str、切片、next、break）
  vec_mut.lx / vec_init.lx / vec_ord_struct.lx  Vec 改内容方法、初始化方法、`impl Ord` 结构体排序
  map_core.lx / map_get_mut.lx / map_sorted.lx / map_values_mut.lx / map_upsert.lx / map_field.lx / map_subscript.lx / set_ops.lx
                      Map 基础、get_mut、按键排序、values_mut/iter_mut/get_or_insert、get_or_insert_with/and_modify、作为字段、下标读写、集合交并差/子集
  char_core.lx / str_core.lx / str_split.lx  char 方法、字符串核心方法、split_once/rsplit_once/splitn/trim_matches
  json.lx             core::json::Json 解析/序列化/格式化/深比较/读取辅助/错误偏移/深度上限（配合 json_literal.lx 构造字面量、json_pattern.lx 模式匹配、json_derive.lx 派生、json_stream.lx 增量解析）
  args_core.lx / env_core.lx / random_core.lx / wallclock_core.lx  命令行参数、环境变量、可复现随机数、UTC 墙钟/单调时钟
  async_main.lx       `async fn main` 入口与 task_group/spawn
  spawn_baseline_forms.lx / spawn_inline_await_value.lx / spawn_inline_closure.lx  spawn 各种形态与内联 await/闭包
  iter_chain_step.lx / iter_flat_map.lx / iter_nth_last.lx / iter_rev.lx  惰性迭代器 chain/step_by、flat_map、nth/last、rev（构造期物化）
  io.lx               文件读写内建 write_file/append_file/read_file/read_file_or_panic（会在当前目录生成 io_demo.txt）
  ffi_stage4.lx       extern type、null、Ptr↔usize 转换
  failing/tests_failing.lx     真实失败测试演示（预期 2 failed，退出码 1）
  failing/map_subscript_missing.lx  `m[k]` 缺键 panic 通道（退出码 101）
  failing/io_panic.lx  `read_file_or_panic` 缺文件直接 panic
assets/               logo（`logo-source.png` 原图、`logo.png` 透明主标志、`logo-badge.png` 深色底板、`gen_logo.py` 生成脚本）
docs/tutorial/        官方教程（按学习顺序拆分，入口 docs/tutorial/00.index.md）
docs/design/          设计文档：DESIGN.md（总体设计）、SPEC-CORE.md（语言规范）、资源/异步/并发专题
extensions/           编辑器扩展：Zed（tree-sitter + lsp）与 VSCode（TextMate + lsp）
env.sh                非交互 shell 的工具链路径
```

## 代码生成覆盖范围（M3.4–M4.5）

直接把 AST 降成 C99，不经过 MIR，够跑通标量与记录程序：

- **函数**：顶层 `fn` 与 `impl Type` 的固有方法；参数/返回类型：`i32`/`i64`/`usize`/`f64`/`f32`/`bool`/`char`/`str`、struct、`&T`/`&mut T`、定长数组、泛型函数、泛型 struct、泛型 enum 与泛型方法（含方法自身 `U`）都单态化；`match` 分支可写块，`if` 可作值；关联函数 `Type::new(...)`（含 `impl Pair<T>` 的目标类型推断）。`Vec<T>` 已支持 `new/push/pop/len/is_empty/clear/下标/for`，`pop` 返回内建 `Option<T>` 可 `match`；切片 `&v[lo..hi]` / `&[T]` / `&mut [T]` 已支持范围、下标读写、`len`/`is_empty`、`fill`/`swap`、`for`。
- **struct**：`typedef struct Name { … } Name`，字段可为标量、嵌套 struct、定长数组；结构体字面量生成 C99 指派初始化 `(Point){ .x = …, .y = … }`；带 `..base` 的函数式更新走语句表达式（先算显式字段、再算基值、最后补未覆盖字段，数组字段用 `memcpy`）。泛型 struct 每个实参组合生成独立 typedef（`Pair__i32`、`Pair__TPair__i32`），实参从字段初值或期望类型推断。
- **enum**：标签联合 `typedef struct Shape { int32_t tag; union { struct { … } Circle; … } u; }`；构造 `Shape::Circle(p, r)` → `((Shape){ .tag = 0, .u.Circle = { .f0 = p, .f1 = r } })`；纯 unit 的 enum 只保留 `tag`。
- **match**：枚举被匹配值且无守卫时降级成 `switch (m_scrut.tag)`，元组变体字段绑定为 `T v_name = m_scrut.u.V.fN;`；被匹配值是标量/元组/结构体/定长数组/切片/`Vec`、或带守卫、或出现结构体/数组/字面量嵌套模式时，按源码顺序生成 if 链，守卫失败会继续尝试下一条分支；数组模式对静态数组走编译期长度校验（`m_scrut` 用 `const elem *` 别名按下标访问），对 `Vec`/切片自动生成 `(m_scrut).len ==/>= N && …` 的运行期长度守卫（`&&` 短路保护后面的 `((elem*)m_scrut.data)[i]` 取值）；if 链没有兜底分支时末尾补运行期 panic；作为值使用时借助 Clang/GCC 的语句表达式 `__extension__ ({ … })`，因此 `match` 是函数尾表达式时能直接返回，无期望类型时先按各分支模式登记绑定变量类型、再从分支体推断结果类型；语句位置、`let` 初值、`return` 和简单左值赋值右侧的 `match` 改为直接语句降低（结果落临时变量，臂块直接按普通块展开），这些位置的臂块及块内 `while`/`if` 继续走函数级单帧，不再多发块级 `lx_setjmp`。
- **闭包**：参数类型可省略，按调用处形参 `fn(T): U` 的期望类型逐个推断；统一表示 `typedef struct lx_closure { void *fn; void *env; }`。无捕获闭包 `.env = NULL`；有捕获闭包生成 `lx_env_N` 结构体并 `malloc` 到堆，捕获变量按值拷入，闭包体内读写作 `((lx_env_N*)_env)->name`；调用统一走 `((R (*)(void*, …))v_f.fn)(v_f.env, …)`。
- **方法**：`impl Type` 里的 `self`/`&self`/`&mut self` 方法生成 `static <ret> Type_m(<self>, …)`；`x.m(a)` 生成 `Type_m(&v_x, a)`，方法体内 `self.x` 生成 `v_self->x`。内建类型的 impl 用 `lx_impl_{类型名}` 做前缀、`self` 按值传（见下条）。
- **模块**：`mod NAME { … }`（可嵌套，文件内分组）在代码生成阶段被递归**摊平到顶层**——模块内的 `fn`/`struct`/`enum`/`impl`/`trait`/常量提升到外层，`mod` 本身消失，C 符号取内层自身名字（`mod m { fn f }` → `lx_f`）。路径调用 `@m::f(...)`（`@` 是包根哨兵段，sema/codegen 仍按**最后一段**查表）：先命中 `Vec::new`/变体构造/关联函数等特殊形态，否则查末段是否为已注册的顶层/泛型函数，命中即调用其实例（泛型 `@bx::id::<T>` 正常单态化），未命中报 `LX0250`。`pub` 暂不作为可见性强制检查；类型位置的限定名（`@m::Rect` 注解）尚未支持，类型请直接写摊平后的顶层名。
- **跨文件模块（C13.1）**：目录即模块树、文件即模块（`shape/poly.lx` = `@shape::poly`），不再有 `mod NAME;` 与 `mod.lx` 入口文件（旧写法报 `LX0274` 并提示改成 `use @NAME::…`）。加载器（`crates/lx/src/module.rs`）从入口文件出发做词法扫描，收集 `@`/`self::`/`super::` 路径引用，逐级折算成 `<包根>/a/b.lx` 递归读入（BTreeMap 去重、深度上限 32 报 `LX0271`），再拼成 inline `mod a { mod b { … } }` 走原有管线，因此 lexer/parser/AST 完全复用。`lx check/build/run` 只给入口，未被引用的 `.lx` 不参与编译；路径指不到文件时引用处的名字报 `LX0206`。拼接会让偏移量脱离原文件，故同时返回 `SourceMap`（合并片段 ↔ 原文件 + 局部偏移），诊断按原文件名与行号渲染。`use @a::b;` 校验末段存在（`LX0272`）并把名字带入作用域；符号表仍是扁平的（同名冲突、`pub` 不生效、`use ... as` 报 `LX0273`），全路径键与可见性检查留给 C13.2。
- **引用**：`&x` 生成 `&v_x`，`*r` 生成 `(*r)`，`a.x` 经引用自动用 `->`。
- **数组**：字面量生成复合字面量 `((T[n]){…})`，`a[i]` 直接下标，`a.len()` 折叠成常量 `n`（因为数组定长）；结构体数组字段用花括号初始化；`for x in a` 先取首元素指针 `T *__a = (a)` 再按 `n` 索引（长度编译期已知，不会每轮重算数组表达式）。
- **标量方法（S1）**：整数（`i8`–`i64`、`u8`–`u64`、`isize`/`usize`）与 `f64`/`f32` 上提供 `abs`/`min`/`max`/`clamp`，整数另有 `pow(u32)`。接收者先绑进语句表达式临时，`f().abs()` 只求值一次；参数要求同类型（不隐式提升，`LX0211`），无符号整数没有 `abs`（`LX0251`）。`pow` 展开成快速幂循环，不依赖 libm；浮点 `sqrt`/`floor`/`ceil`/`pow`/`powf` 走 libm（`f32` 用 `sqrtf`/`floorf`/`ceilf`/`powf`，`lx run`/`lx build` 自动链 `-lm`）；`f32` 为真 4 字节单精度（C `float`），方法同型进出。
- **字符串解析与切分（S2）**：`to_i32`/`to_i64`/`to_f64` 返回 `Option`，整串必须是数字（允许一个前导 `+`/`-`、不 trim、不容尾随字符），越界得 `None`；`chars()` 返回 `Vec<char>`（`char` 是 32 位码点，坏字节与代理区替换成 U+FFFD）；`lines()` 按 `\n` 切并去掉行尾 `\r`，末尾换行不产空行；`split(sep)` 非重叠切分并保留空段，`sep` 为空串时按码点边界切、首尾各补一个空段（对齐 Rust）。结果都是 `Vec`，`for` 能直接遍历它们（`for c in s.chars()`），`.len()` 也可直接链在方法调用上。
- **内建类型的 impl（S3）**：`impl str` / `impl char` / `impl bool` / `impl i8` / `impl i16` / `impl i32` / `impl u8` / `impl u16` / `impl u32` / `impl i64` / `impl u64` / `impl isize` / `impl usize` / `impl f64` 可以写方法，`self`（含 `&self`/`&mut self`）一律按值传，C 符号是 `lx_impl_{类型名}_{方法}` 且在定义前发原型。**同名方法覆盖内建方法**：`impl str { fn len(&self) }` 会接管 `s.len()`，语义分析与代码生成两侧都让用户 impl 先于内建分支——这是把标准库从编译器内建搬到 lx 的开关（演示见 `examples/types/impl_str.lx`；`tests/shadow_std/impl_str.lx` 随 `chars()` 改惰性 `Iter` 已删除）。关联函数也能挂：`str::from_byte(...)`。`isize`/`usize` 在 `CTy` 里是独立逻辑变体（C 侧仍与 `i64` 同为 `int64_t`），impl 表键各归各的，同名方法互不串台；`usize` 暂仍按有符号口径使用。不支持的：带泛型实参的目标（`impl Vec<T>`，非泛型目标上的方法自带泛型 `U` 已支持，见下条）、impl 里写 `pub`。
- **泛型目标 impl（S5）**：`impl Vec<T>` / `impl Map<K,V>` / `impl Set<T>` 可写方法（`Set` 的句柄就是 `Map<T, bool>`，调用点按名字先查 `Set` 再回落 `Map`），调用点按接收者的具体类型实参单态化——`Vec<i32>` 上的方法生成 `lx_impl_Vec__i32_{方法}`，方法体里的 `T` 被代入、`Option<T>` 等泛型返回类型同步实例化；`let out: Vec<T> = Vec::new()` 这类注解在方法体内合法。声明阶段目标里的形参名（`impl Vec<T>` 的 `T`、`impl Vec<i32>` 的 `i32`）在方法体内都按类型参数处理。方法也可自带泛型参数 `U`（87bc350）：非泛型目标、泛型目标与内建容器上都能写，调用点按非 `self` 实参推断 `U` 后拼进单态化前缀（`Holder__i32_wrap`、`Vec__i32__i32_sort_by_key`）。**接收者按声明走**：内建标量（`str`/`char`/整数/浮点）的 `self` 一律按值传，`Vec`/`Map` 这类句柄容器则 `&self` → `const 句柄 *`、`&mut self` → `句柄 *`，方法体里的写入直接落在调用方的句柄上（`len`/`cap` 就在句柄里，按值传副本会让 `&mut self` 静默失效，S5.1 修掉了）。`core/vec.lx` 的 `first`/`last`/`index_of`/`contains`/`position`/`count_if`、`core/map.lx` 的 `any`/`all`/`count_if`/`retain`/`extend` 都走这条路。**impl 头上可以写界限**（S8）：`impl<T: Ord> Vec<T>` 的解析、方法体上下文与调用点校验都已落地——方法体里对 `T` 做大小比较只有声明了 `T: Ord` 才放行（否则 `LX0221`，诊断里提示补界限），调用点按接收者实参复核（没有 `impl Ord` 的结构体 `Vec<Point>.sort()` 报 `LX0249`，写了 `impl Ord for Point {}` 就通过）。同一个类型可以同时有带界限与不带界限的 impl 块。
- **字符串**：`str` 生成 `lx_str { const char *data; int64_t len; }`，字面量带字节长度；`s.len()` / `s.is_empty()`、`s1 + s2` 拼接、`==`/`!=` 与 `< <= > >=` 按字节字典序比较；拼接用 `lx_str_concat` 分配新缓冲（尚未接 GC）。**方法库**（B7，查找类按字节、`trim`/大小写走 Unicode）：`trim`/`trim_start`/`trim_end` 按 Unicode `White_Space` 去空白并返回原串视图（不分配）、`to_upper`/`to_lower` 走 Unicode 简单大小写映射并复制新串、`starts_with`/`ends_with`/`contains` 返回 `bool`、`index_of`（返回 `i64`，未命中 `-1`）/`count`（返回 `usize`，非重叠）返回整数、`replace(from,to)`（非重叠、从左到右）/`repeat(n)`（`n<0` 视作 0）返回新串，对应 `lx_str_starts_with`/`lx_str_index_of`/`lx_str_replace` 等运行期 helper；这些方法可在 sema 内建分支按参数个数/类型校验（谓词参数须 `str`、`repeat` 次数须整数，否则 LX0211；个数错报 LX0210）。反引号模板 `` `hello ${name}` `` 在 parser 展开为 `str + to_string(expr)`；`d` 模板在 parser 阶段做编译期 dedent，纯字面量折叠为常量 C 字符串；`s[lo..hi]` 走 `lx_str_slice`，下标按字节并做越界检查。
- **切片**：`{ void *data, int64_t len }` 胖指针 `lx_slice_T`；`&a[lo..hi]` / `&v[..]` / `&a[..=n]` 生成 `lx_slice_T_range` 并做区间检查（基址本身是引用时先解一层，`&mut self[..]` 在 `&mut self` 方法里可直接用）；`s[i]` 带越界检查、可作左值读写；`&mut [T]` 形参/返回共用同一表示；`s.len()`/`s.is_empty()`；`&mut [T]` 另有 `fill`/`swap`；`for x in s`。`&slice`/`&mut slice` 是恒等操作，不再取地址。
- **Map / Set（B8 / B9.2c）**：`Map<K, V>` 落地成 `lx_map_<K>_<V>` 开放地址哈希表（`keys`/`vals` 平行数组 + `st` 状态字节，容量为 2 的幂、负载 0.75 触发重排、删除置墓碑复用）；`Set<T>` 复用同一句柄，等价 `lx_map_<T>_b`（值恒 `true`），方法按参数个数与名称区分。键类型支持整数/`char`/`bool`/`str`/浮点，以及满足 **Copy + Eq + Hash** 的 `copy struct`/`enum`（哈希转调 `T_hash`、相等转调 `T_eq`）——整数走混列哈希（`lx_hash_<K>`）、字符串走种子化 FNV-1a（`lx_hash_s`）、浮点按位混合，相等分别用 `==` 与 `lx_str_eq`；值可为任意类型（含 struct，按值存于 `vals` 数组）。方法：`Map::new`/`insert`(bool 是否新建)/`get_or(k, default)->V`/`contains_key->bool`/`remove->bool`/`len`/`is_empty`/`clear`；`Set::new`/`insert->bool`/`contains->bool`/`remove->bool`/`len`/`is_empty`/`clear`。另有下标读 `m[k]`：下标是**键**、取出来的是**值**（按值拷出，与 `Vec` 下标同口径），键不存在时 panic（消息指向 `get` / `get_or`）；v1 只支持读，`m[k] = v` 报 LX0203，写入用 `insert`。`new` 须标注类型（否则 LX0252）；容器是 Unique，`insert`/`remove`/`clear` 要求 `let mut`。取值入口 `get`/`get_mut`/`get_or_insert` 与迭代入口 `keys()`/`values()`/`pairs()` 见教程 §8.9。
- **借用区间的语句末尾拉伸**：限定在创建借用的那条内层语句，块 / 循环 / `if` 不再把块内借用整体撑到块末尾（`sema.rs` 的 `Borr.scope`）；`for x in v` 按贯穿循环体的共享借用处理，体内改写源向量报 `LX0217`（`for_over_vec_shares_source_for_the_whole_body`、`mut_calls_in_nested_scope_do_not_conflict`）。
- **迭代器组合子（B9 / B9.2 / B9.2c）**：`Vec<T>` 与切片上提供急切组合子 `for_each(f)`、`filter(f)->Vec<T>`、`map(f)->Vec<U>`、`fold(init, f)->A`、`reduce(f)->Option<T>`、`take(n)/skip(n)->Vec<T>`、`enumerate()->Vec<(usize, T)>`、`zip(w)->Vec<(T, U)>`、`any(f)->bool`、`all(f)->bool`，闭包实参沿用 M4 的闭包机制（可捕获外层变量，也可在 `for_each` 里改外层变量）。代码生成把一个方法调用展开为 GCC 语句表达式 `__extension__ ({ … })`：内部把接收者与闭包各绑定到一个临时，再跑一次 `for` 循环；`filter`/`map` 往新建的 `lx_vec_<…>` 里 `push`，`fold` 以 `A(*)(void*, A, T)` 回填累加器，`reduce` 额外带一个 `_has` 标记以区分空表（空表落 `Option::None`，复用内建 `Option` 的单态化实例），`take`/`skip` 先把数量夹紧到 `[0, len]`，`enumerate`/`zip` 用 `ensure_tuple` 生成的元组按 `.f0`/`.f1` 装配，`any`/`all` 命中即 `break` 短路。`map` 的结果元素类型是**反推**出来的：语义分析把闭包拆成"参数类型已知、返回类型待定"（`check_closure_given_params`），用容器元素类型填参数、跑完闭包体取回真实返回类型，再据此单态化新向量；`fold` 取初值类型、`filter` 取元素类型、`any`/`all` 为 `bool`。限制：急切组合子只做 `Vec`；返回的临时向量可以直接取 `.len()`/`.is_empty()`（代码生成先落临时），但其它方法仍需先绑定变量。`Vec` 返回值可以直接当 `for` 的迭代对象，临时向量由 `for` 自己撑住寿命、作用域退出时释放。

- **惰性迭代器链（B9.2b）**：`v.iter()` 返回 `Iter<T>`，落地成 C 结构 `lx_iter_<T> { void *st; bool (*nx)(void *, T *out); }`——一个指向堆状态的指针加一个 `next` 函数指针。适配器（`map`/`filter`/`take`/`skip`/`enumerate`/`zip`）在调用点生成一个专属状态结构体（`lx_is<N>`，记下上游句柄、闭包与游标）并返回新句柄，**不推进**；消费端（`next`/`collect`/`fold`/`count`/`for_each`/`any`/`all`，以及 `for x in it`）才展开 `while (h.nx(h.st, &out))` 循环。因为句柄是可复制的小结构，链式调用能直接接下去（`.map(f).filter(g).take(3)`），这是急切 `Vec` 组合子做不到的。`Iter` 的元素类型在语义层跟着链逐段传递，`map` 同样走闭包体反推。源向量的存活由借用系统保证：`iter()` 登记一次共享借用，句柄存活期间写源向量报 `LX0217`（同语句就地消费完不受影响）。状态对象走 `lx_gc_alloc` 并把句柄登记成 GC 根，所以链上闭包捕获的环境在句柄活着时一定不被回收。链可从 `Vec`、切片、`Map.keys()/values()/pairs()`、`Set.iter()` 起（切片上组合子的结果落回 `Vec`）；消费端另有 `nth(n)`/`last()`；适配器另有 `chain(w)`（左链掏空再接右链，两侧元素类型必须一致）、`step_by(n)`（首个必取，之后每条前丢 `n-1` 个，`n < 1` 钳到 1）、`flat_map(f)`（每个元素摊成一条子链再掏空，`f` 必须返回 `Iter<U>`，`U` 就是链的元素类型）与 `rev()`（构造期把上游整条抽进内部缓冲再倒着吐，结果同 Rust、代价是 O(n) 时间与内存）；字符串迭代器仍未提供，详见已知限制 16。
- **可变迭代（S13）**：`v.iter_mut()` 与 `s.iter_mut()`（`s: &mut [T]`）返回 `Iter<&mut T>`，复用同一个 `lx_iter_<T>` 句柄——元素类型换成 `&mut T` 后 `next` 形参自然变成 `T **out`，写的是元素地址（`*out = &data[i]`），所以 `for x in v.iter_mut() { *x = … }` 直接落回缓冲区，循环展开与 `iter()` 共用一份代码。安全性靠 borrowed-place 规则：迭代器存活期间的结构改动（`push`/`pop`/`clear`/`insert`/`remove`/`v[i] = …`/`v = Vec::new()`）落 `LX0217`，读（`v.len()`/`v[i]`）落 `LX0216`，循环结束后恢复可用；`next()` 给 `Option<&mut T>`。不提供 `iter_mut().map(…)` 这类链（闭包形参写不出 `&mut T`）。顺带修三处老问题：`for` 现在给具名迭代对象记一次访问（此前 `let it = v.iter(); v.push(2)` 因借用区间算成零长度而漏诊，实测能编过、迭代器只看到 push 前的 `len` 快照）、`&mut [T]` 上的子借用会把源向量的借用一起撑长（reborrow，`let s = &mut v[..]; for x in s.iter_mut() { v.push(1) }` 现在报错）、`&mut Vec<T>` 接收者上的组合子（`iter`/`map` 等）此前生成非法 C（接收者是句柄指针，要先解一层）。
- **GC（C11.1–C11.4）**：闭包捕获环境与捕获单元改由 `lx_gc_alloc` 分配，运行期是非移动标记-清除回收；根集合是显式登记的栈槽区间（闭包类型的局部/形参、刚分配对象的兜根），块进入取标记、每条出口（块尾、`return`、`break`/`continue`、`?`、`defer`）还原根栈。回收扩到字符串与三类容器缓冲区；C11.3 把触发口径改成已提交字节并按 DESIGN §19.2 自适应抬阈值，C11.4 压对象头到 8 字节并上固定尺寸等级 + 空闲链复用；开发可用 `LX_GC_THRESHOLD` / `LX_GC_REUSE` / `LX_GC_STATS` 三个环境变量调节，见 docs/tutorial/18.runtime.md。
- **Option / Result / pop**：预置 `enum Option<T> { Some(T), None }` 按泛型 enum 单态化成 `Option__i32` 等；`v.pop()` 生成 `lx_vec_T_pop`，空时 `None`，否则取尾部元素装进 `Some`，可直接 `match`。`unwrap_or`/`unwrap_or_else`/`expect`/`is_some`/`is_none` 与 `?` 已落地；裸 `unwrap` 报 LX0250。`Result<T,E>` 的 `Ok`/`Err`、`match`、`Result` 的 `?` 以及 `is_ok`/`is_err`/`unwrap_or`/`unwrap_or_else`/`expect` 安全方法族与双向转换（`ok`/`err`、`ok_or`/`ok_or_else`）已落地；裸 `unwrap`/`unwrap_err` 报 LX0250。`defer` 按词法作用域收集调用，在正常退出、`return`、`break`、`continue`、`?` 提前返回时逆序清理。`Option<T>`/`Result<T, E>` 的载荷也可以是定长数组（如 `[i32; 3]?`）：构造与 `match` 解构可用（字段声明保留维长、构造走 `memcpy`、数组值拷贝一律 `memcpy`），但会把载荷复制进临时量的方法（`unwrap_or`/`unwrap_or_else`/`expect`/`ok`/`err`/`ok_or`/`ok_or_else`）对数组载荷报 `LX0251`；`&Option<T>`/`&Result<T, E>` 上的内建方法（`is_some`/`is_none`/`unwrap_or`、`is_ok`/`is_err`/`unwrap_or`）按解引用后的值生成。
- **语句**：`let`（简单名字绑定，含同作用域重复绑定/遮蔽）、赋值与复合赋值、`return`、`defer`（词法作用域逆序清理）、`errdefer`（只在 `?` 早退 / panic 展开时执行的清理，同层先 `defer` 后 `errdefer`、各段逆序；顶层报 `LX0307`，无错误退出路径告警 `W0122`）、`while`、`loop`、`for i in a..b`、`for x in 数组/Vec/切片`（迭代对象按**求值后的类型**分派，不要求裸变量名：方法返回值、字段、下标、切片借用、函数返回值都能直接写，临时序列由 `for` 撑住寿命并在作用域末释放）、`for i, v in 数组/Vec/切片/迭代器`（双绑定：第一个模式是**下标**、类型 `usize`，第二个是**元素**，可继续解构成元组；范围只产生一个值，不接受双绑定，报 LX0241）、`if`/`else if`/`else`、`break`/`continue`；块表达式 `let x = { …; expr }` 的类型由尾表达式推断，生成 `__extension__ ({ … })`。`loop` 作表达式时可 `break 值` 产出结果（`let x = loop { … break v }`），编译成语句表达式里的 `while (1)` + 结果变量，带值 `break` 先写结果再跑本轮 `defer` 再跳出；`while`/`for` 与语句位置的 `loop` 不带值（`break 值` 报 `LX0240`）。
- **内建**：`print`（不换行）、`println`（末尾换行），格式符 `%d`/`%lld`/`%g`/`%c`，`str` 用 `%.*s` 按长度输出，`bool` 打 `true`/`false`；另有 `panic`、`assert`、`to_string`；清理报告接口（§9）：读取 `cleanup_total`/`cleanup_failures`/`cleanup_overflow`/`cleanup_detail(i)`/`cleanup_panic`（读当前函数的报告：明细 ≤ 8 条 + 溢出计数，站点表还原 文件:行/类型/字段路径）；堆收集 `cleanup_spill()`（当前报告并入进程级堆收集并清空，须在清理之外调用）与读取 `cleanup_spilled`/`cleanup_spilled_detail(i)`；`main` 返回时自动并入，进程退出钩子把堆收集渲染到 stderr。边界报告（§9.6）：`cleanup_task_total(&h)`/`cleanup_task_panic(&h)`/`cleanup_task_cancelled(&h)` 读任务 / 线程句柄上的报告（取消不计入 total）。见 `examples/memory/cleanup_report.lx`、`examples/memory/cleanup_boundary_report.lx` 与 docs/tutorial/18 §18.11。
- **布局约定**：lx 局部变量在 C 里叫 `v_<名字>`，函数叫 `lx_<名字>`；`fn main` 被包装进真正的 `int main(void)`。同一作用域里重复绑定同一个名字时，后面那次会换成 `v_<名字>_r<n>`（C 里同一个块不能有两个同名声明，同型也不行），读侧经名字表自动跟到新槽位。
- 超出范围的构造报 `LX0250`/`LX0251` 并拒绝生成，而不是产出错误的 C 代码。

## 语义分析覆盖范围（M2/M3）

**名字解析**：局部变量（含遮蔽）、函数、常量、全局、struct 字段、enum 变体、`Type::method` 与 `x.method()` 两种方法解析、`self`。重复定义报 LX0231。

**类型检查**：字面量按期望类型取整型宽度（缺省 i32 / f64）；算术要求同类型；比较要求 Copy/Share 且同型（浮点可直接 `==`）；`as` 只放行数字互转与 `char`↔`u32`；struct/enum 是名义类型；泛型用实参替换检查（不做单态化展开）。

**四类复制语义**：Copy / Share(`str`) / Move(struct、enum) / Unique(`Vec<T>`、`&mut`、`fn mut`)。非 Copy 值在赋值、传参、返回、字段构造、数组元素、模式移出时被标记移动，再用报 LX0201；`copy struct|enum` 的字段不是 Copy/Share 时报 LX0205。

**闭包**：捕获按自由变量自动判定；任一捕获被写（赋值、`&mut`、可变方法）即判为 `fn mut`，否则 `fn`；无捕获自然退化为 `fn`。`fn mut` 是 Unique：拷贝即移动，调用的句柄必须是可变位置。子类型关系是单向的：`fn` 可协变成 `fn mut`（不修改捕获的闭包能顶替「可能修改」的位置），反向被拒（`LX0211`）。

**借用**：`&mut` 的目标必须是可变位置（LX0204）；同一语句内重复 `&mut` 同一变量报 LX0216；借用期间读/写/移动同一位置报 LX0216/LX0217；借用区间到"持有者最后一次访问"为止（逃逸到函数末尾）；字段级部分移动。`&mut T → &T` 的协变已实现。

**trait**：`trait` 声明与 `impl Trait for Type` 登记；方法可带默认体，`impl` 缺省该方法时回落到默认体、主动覆盖则用实现体；`Display`/`Eq`/`Ord`/`Hash`/`IntoIterator` 五个内建 trait 按类型规则判定；泛型函数在调用点推断实参类型并检查 `T: A + B`。`#[derive(Eq, Ord, Display, Hash)]` 在声明期为具名 `struct`/`enum` 展开等价的 `impl`（见教程 12.7）。trait 支持继承：`trait B: A` 单继承与 `trait D: A + B + C` 多重继承；父 trait 必须已声明（否则 `LX0249`），继承成环报 `LX0259`；实现子 trait 时缺少任一父 trait 实现报 `LX0261`（父 impl 可写在子 impl 之后）；父 trait 的关联类型绑定与约束传递给子 trait（`T: B` 同时满足 `A`），子 trait 默认方法可调用父 trait 方法并使用 `Self::Item`。泛型约束上可直接调用 trait 方法（含默认方法与父 trait 继承方法）：`fn f<T: A>(x: &T) { x.m() }`，无约束/约束未声明该方法报 `LX0246`、多约束同名方法报 `LX0262`；`T::Item` / `Self::Item` 关联类型投影在调用点按具体类型的 impl 绑定解析（含泛型 impl 与嵌套投影），泛型体内只能与同一投影兼容。`dyn Trait` 借用胖指针（用户 trait + 内建 `Display`/`Eq`/`Hash`/`Ord` trait object + 关联类型绑定 `&dyn Trait<Item = T>`）：`&dyn Trait` / `&mut dyn Trait` 参数、变量、结构体字段与返回值，`&T`/`&mut T` 强转 `&dyn`/`&mut dyn`，`&dyn Child` 向上强转 `&dyn Parent` 且绑定投影；对象安全要求仅 `&self`/`&mut self` 接收者、签名不含裸 `Self`（允许 `Self::Assoc`）、父 trait 也对象安全（不满足 `LX0264`，未知/不支持内建 trait `LX0263`）；关联类型绑定缺失 `LX0253`、未知 `LX0254`、不满足界限 `LX0255`、具体 impl 绑定不一致 `LX0211`；内建 trait object 操作符与方法：`&dyn Eq` 支持 `==`/`!=`（跨具体类型 `false`），`&dyn Ord` 支持 `cmp(other: &dyn Ord): Ordering` 与 `<`/`<=`/`>`/`>=`（同一具体类型比较，跨具体类型运行时 panic；`Ord` 不蕴含 `Eq`），继承 `Eq`/`Ord` 的用户 trait object 通过 upcast 使用；codegen 用 `lx_dyn_<Trait__Assoc_Type>` 胖指针与参数化 `lx_vtable` 静态表，支持默认方法、父 trait upcast 与泛型 impl 单态化。trait 按模块作用域解析（跨模块同名 trait 消歧）：用户 trait 以声明模块全路径键登记（根级 trait 与内建 trait 保持裸名），`impl`/泛型约束/父 trait/`dyn Trait`/关联类型投影统一按路径或 `use` 绑定解析（`use` 绑定在签名阶段即可用），同模块重复声明报 `LX0231`、跨模块访问私有 trait 报 `LX0277`；modnames 把 trait 声明与引用改写为模块唯一名，vtable/shim 符号按唯一名分家。关联类型界限全量强制：`type Item: Copy/Display/Eq/Ord/Hash/IntoIterator` 或已声明用户 trait 在 impl 绑定时都按具体类型校验，显式绑定与回落默认绑定都检查，不满足报 `LX0255`；泛型 impl 绑到类型参数 `T` 按 `T` 的约束判定；未知界限报 `LX0249`；校验在签名登记之后，impl 顺序无关。拥有式 trait object 与 `Box<T>`（v0.98）：裸 `dyn Trait` 与 `Box<dyn Trait>` 归一化为同一拥有式类型，`Box::new(x)` 构造 `Box<T>`（参数须为具体拥有值，拒绝嵌套 `Box`/`dyn`/引用/切片/数组/函数 `LX0211`，参数个数错 `LX0210`）；`T`/`Box<T>` 可隐式装箱为拥有式 `dyn Trait`（复用盒指针或分配 GC 单元），`dyn Child` 向上强转 `dyn Parent`，`&owning_dyn`/`&mut owning_dyn` 借出 `&dyn`/`&mut dyn`，`&Box<T>`/`&mut Box<T>` 按 `T` 参与分派；拥有式对象支持方法调用与内建 `Display`/`Eq`/`Ord`/`Hash` trait object 分派，`println`/字符串插值只读不移动；vtable 新增 `drop` 槽与 `lx_dyn_drop` helper，离开作用域析构堆上具体值（用户 `drop`/`close` 与字段析构，`Box<T>` 析构 `T`），移动后不重复析构；GC 根扫描覆盖拥有式胖指针与盒指针；拥有式 trait object 仍禁止作全局变量类型（`LX0372`）；`Box<T>` 暂不提供字段访问/`*b` 解引用。泛型 trait（v1.02）：`trait Trait<T>` 支持 `impl Trait<i64> for X`、`impl<U> Trait<U> for Wrap<U>`、泛型约束 `T: Trait<i64>`、trait 参数约束 `T: Bound`、父 trait 实参替换（含 `Parent<Vec<T>>`）与向上强转、默认方法/关联类型/默认绑定按实参替换；`&dyn Trait<i64>` / `&mut dyn` / 拥有式 `dyn` / `Box<dyn Trait<i64>>` / `Vec<dyn Trait<i64>>` 与泛型函数 `&dyn Show<T>` 实参推断（具体 impl 或已有 dyn 值）；sema 实例键 `Trait<Args>`、codegen `Trait__mangle`；`LX0238` 覆盖 trait 实参个数、`LX0255` 覆盖 trait 参数约束、`LX0249` 覆盖约束不满足/未知 trait；边界为同类型同 trait 仅一个实参实例。trait 方法自身的泛型参数（v1.03）：`fn m<U: Bound>(&self, x: U): U` 声明/impl/默认体回落，方法泛型与 trait 泛型组合（`Pair<T, U>`），泛型约束分派调用泛型方法；impl 方法类型参数按位置映射并校验个数/约束（`LX0257`），bounds 未知 trait/约束不满足 `LX0249`，与 trait/impl 目标泛型重名 `LX0231`；带泛型方法的 trait 不满足对象安全（`LX0264`）；`tests/core/trait_method_generics.lx`、`crates/lx/tests/trait_method_generics.rs`（6 例）、`examples/types/trait_method_generics.lx`。trait 方法 `async`/`blocking`（v1.04）：trait 声明/impl/默认体支持 `async fn` 与 `blocking fn`，修饰必须匹配（`LX0257`）、互斥（`LX0302`）；async 默认体支持 trait 泛型参数与 `Self::Out` 替换、泛型约束分派；带 async 方法的 trait 不满足对象安全（`LX0264`），泛型 async 方法/泛型 impl 目标沿用 `LX0301`；blocking trait 方法 async 上下文调用 `E0520`，支持默认体/约束分派/trait object；新增 `tests/core/trait_async_methods.lx`、`tests/core/trait_blocking_methods.lx`、`crates/lx/tests/trait_async_methods.rs`（6 例）、`examples/types/trait_async_methods.lx`、`examples/types/trait_blocking_methods.lx`。trait 异步方法支持 trait object（v1.06）：带 `async fn` 的 trait 不再因 async 报对象安全 `LX0264`，`&dyn` / `&mut dyn` / 拥有式 `dyn` / `Box<dyn>` 可调用异步方法并 `.await`；dyn vtable 异步槽统一返回擦除后的 `lx_future *`，为具体实现生成构造 Future 的 shim（按状态机 env 布局填接收者/参数并挂 poll/cancel），dyn 调用返回 `Future<T>`、`.await` 沿用既有状态机边界（`yield_now()` 真挂起、嵌套 `E0408`、非 async `E0404`）；支持多实现类型、同步/异步/blocking 混用、默认 async 方法、trait 泛型参数、关联类型绑定、父 trait 向上强转与 `with_timeout`；`&mut self` 仍须 `&mut dyn`（`LX0204`），泛型方法对象安全 `LX0264`、泛型 async 方法/泛型 impl 目标 `LX0301` 边界保持；新增 `tests/core/trait_async_dyn.lx`、`crates/lx/tests/trait_async_dyn.rs`（7 例）、`examples/types/trait_async_dyn.lx`，设计稿《流星语言 trait 异步对象设计 v1》、教程 12.4/12.5、SPEC v1.06 同步。内建 `IntoIterator` trait object（v1.09）：`IntoIterator` 补齐内建协议 `type Item; fn into_iter(&self): Iter<Self::Item>`，impl 走通用关联类型/方法完整性与签名校验（`LX0253`/`LX0256`/`LX0257`）；`&dyn IntoIterator<Item = T>` / `&mut dyn` / 拥有式 `dyn` / `Box<dyn>` 支持用户类型与内建容器（`Vec`/数组/切片/`Iter`）vtable shim，`for x in dyn` 与显式 `into_iter()` 经 vtable 取 `Iter<T>` 句柄后走既有迭代器循环；`IntoIterator::Item` 对内建容器解析为元素类型，支持子 trait 继承向上强转、泛型 impl 与用户类型 `for x in f`/`for x in &f`；迭代器句柄 `lx_iter_T` typedef 前移到 dyn vtable typedef 之前；新增 `tests/core/intoiterator_dyn.lx`、`crates/lx/tests/intoiterator_dyn.rs`（6 例）、`examples/types/intoiterator_dyn.lx`，设计稿《流星语言 IntoIterator trait object 设计 v1》、教程 12.4/12.5/12.6、SPEC v1.09 同步。多 trait object（v1.11）：支持 `&dyn A + B` / `&mut dyn A + B` / 拥有式 `dyn A + B` / `Box<dyn A + B>` / `Vec<dyn A + B>`，成员顺序无关、去重、蕴含成员自动省略；每个成员对象安全（`LX0264`）、跨成员关联类型重名 `LX0264`；`&T` 强转、交集到成员/祖先、单 trait object 到交集、交集之间按蕴含转换；方法沿成员解析，同名歧义 `LX0262`；内建 trait 可作成员（`Display`/`Eq`/`Ord`/`Hash`/`IntoIterator`）；泛型 trait 成员与实参推断、async trait 方法可用；交集 vtable 复用胖指针布局（只含 `super_*` 与 `drop`），动态源到交集目标强转在 GC 堆构造交集 vtable；新增 `tests/core/multi_dyn_trait.lx`、`crates/lx/tests/multi_dyn_trait.rs`（11 例）、`examples/types/multi_dyn_trait.lx`，设计稿《流星语言多 trait object 设计 v1》、教程 12.5、SPEC v1.12 同步。

## 影子 std（标准库迁到 lx 的过渡形态）

标准库现在是「编译器内建」：`str`/`Vec` 的方法在 `sema.rs` 里按名字分派、在 `codegen.rs` 里内联成 C。方法一多这条路就贵了——加一个方法要改两个 Rust 文件、没法用 lx 写库的测试、用户也不能自己扩展。最终要把**算法层**（切分、组合子、排序、格式化）搬到 lx，只把分配 / 指针 / UTF-8 解码这类原语留在运行库。

搬之前先用影子实现验证可行性：

- `tests/shadow_std/shadow_str.lx`：用 lx 重写的 `chars`/`lines`/`split`（含 UTF-8 解码），与内置实现逐字节对齐；
- `tests/shadow_std/diff.lx`：同一批用例（空串、只有换行、CRLF、多字节、从字符中间切出来的非法 UTF-8、空分隔符、自重叠分隔符）分别跑内置实现与影子实现，长度和逐元素内容都要一致；
- `cargo test --test shadow_std`：驱动整条链路（lx 源码 → C → cc → 运行），两边语义分叉就红。也可以直接 `lx run tests/shadow_std/diff.lx` 看 `shadow-std: OK` / `FAIL n`；
- `tests/shadow_std/impl_str.lx`（已删除）：曾是「`impl str { fn chars }` 同名覆盖内置」预演——`chars()` 改惰性 `Iter` 后 lx 写不出 Iter 句柄，覆盖通道对该方法永久关闭，实验连同 `shadow_std.rs` 第二条用例一并移除；「标准库完全用 lx 写」的预演改由 free 函数影子（`shadow_str.lx`）继续承担。

写这一版暴露出的语言缺口（按阻塞程度排，修之前 std 搬不过去）：

1. ~~**内建类型的 `impl` 只差代码生成**~~（已修，见下条）：`impl str { … }` 现在能编能跑，并且**同名覆盖**内建方法（`impl str { fn len(&self) }` 会接管 `"abc".len()`）。支持的目标类型：`str`/`char`/`bool`/`i8`/`i16`/`i32`/`u8`/`u16`/`u32`/`i64`/`u64`/`isize`/`usize`/`f64`；窄整数与 `u64` 的 `self` 按真宽度传（C 里是 `uint8_t v_self` / `uint64_t v_self`），方法体内的算术按本类型回绕。`isize`/`usize` 是 `CTy` 里的独立逻辑变体（C 侧仍落 `int64_t`），impl 表键独立，`impl i64`/`impl isize`/`impl usize` 互不串台。内建目标的 impl 方法**不能写 `pub`**（parser 报 `LX1002`），`self` 一律按值传（`str` 是 16 字节可复制视图），C 符号前缀是 `lx_impl_{类型名}` 以避开 `lx_str_*` 运行期 helper。
2. ~~**`char` 是有符号单字节**~~（已修，S7 起 `char` 是 32 位 Unicode 标量值，`s[i]` 直接返回 `u8`，`b'x'` 是字节字面量；详见已知限制 14 与 SPEC §6.22）。
3. **`as` 紧跟比较运算符解析错**：`c as u32 < 128` 报「这里需要一个类型，实际是整数 128」，必须写 `(c as u32) < 128`。
4. **元组字面量在 `return` 位置不按声明类型 coerce**：声明 `(u32, i64)`、写 `return (cp, len)` 会生成 `lx_tup_i64_i64`，C 侧类型不匹配；只能给元素逐个显式标注。
5. **单出口限制**：在分支里 `return out` 之后再在主路径用 `out` 会报值已移动（NLL 不流敏感），只能改写成单出口。

顺手修掉的两个编译器 bug（写影子 std 才暴露出来）：语句位置的 `if` 分支块尾表达式会被当成函数返回值（`if c { v.push(1) }` 生成 `return lx_vec_push(...)`，unit 函数里静默提前返回、非 unit 函数直接 C 编译失败）；`c_char` 缺 `\r`/`\0`/不可打印字节的转义（`'\r'` 会把真回车写进 C 源码，截断字面量）。

## 预置标准库 core（S4）

`core/` 放**用 lx 写的**标准库算法层。编译器用 `include_str!` 把这些文件内嵌进二进制，加载器展开入口文件后立刻把它们拼成 `mod core { mod str { … } }` 注入到展开结果的**最前面**，再接用户程序：

- **无条件参与编译**：`impl str` 是全局扩展，任何程序里的 `"abc".len()` 都得看到它，不能按「本文件有没有引用」决定加不加载。
- **用户优先**：core 先注册、用户后注册，同名方法由用户覆盖（`sema` 的 `overrides_core` 放行，`codegen` 只生成用户那份声明），所以 `impl str { fn chars }` 依旧能接管。
- **`core` 是保留名**：用户写 `core.lx` 或 `mod core { … }` 报 `LX0295`；诊断路径显示成 `@core/str.lx`。
- **改完必须重建编译器**：`include_str!` 是编译期嵌入，改 `core/*.lx` 后不 `cargo build -p lx` 会跑到旧副本。外置盘（exFAT/NTFS/网络盘）上文件 mtime 精度低，cargo 可能认定没变而不重编 `module.rs`，改完 core 用 `touch crates/lx/src/module.rs && cargo build -p lx` 更稳妥。

`core/str.lx` 当前覆盖 28 个方法，语义与内建逐项对齐：`chars` / `lines` / `split` / `split_once` / `rsplit_once` / `splitn` / `split_whitespace` / `trim` / `trim_start` / `trim_end` / `starts_with` / `ends_with` / `contains` / `index_of` / `rindex_of` / `count` / `replace` / `strip_prefix` / `strip_suffix` / `is_ascii` / `trim_matches` / `trim_start_matches` / `trim_end_matches` / `len_chars` / `to_bytes` / `ascii_case_eq` / `to_upper` / `to_lower`；另有 5 个模块内私有辅助：`core_is_ws`、`core_fold_byte`、`core_matches_at`、`core_index_of`、`core_utf8_decode`（UTF-8 解码，坏字节落 U+FFFD）。

原语层仍留在运行库：`lx_str_concat` / `lx_vec_push` / `lx_str_slice` / `lx_str_from_char`、GC、`panic`——分配与指针这些 lx 自己写不了。

`core/vec.lx`（S5）用 **`impl Vec<T>`** 提供两组方法。只读组合子：`first` / `last`（返回 `Option<T>`）、`index_of(x)`（`i64`，未命中 `-1`）、`contains(x)`、`position(f)`（首个满足谓词的下标）、`count_if(f)`（满足个数）。这是泛型目标 impl 的落地——方法按接收者的具体类型实参单态化（`Vec<i32>` → `lx_impl_Vec__i32_first`），方法体里的 `T` 被代入，`Option<T>` 一并实例化。

构造器 `Vec::filled(n, x)`（按长度 + 初值，要求 `T: Copy`）与 `Vec::from_fn(n, f)`（按长度 + 下标闭包，元素不必 Copy）也在这里：前者给位图/占位表这类「n 个一样初值」的场合，后者给结构体/内嵌 `Vec` 等非 Copy 元素，对标 V 的 `[]T{len: n, init: x}` 而不新增语法；为此补齐了内建约束 `T: Copy`（Copy/Share 类型，`Vec::filled` 不满足报 `LX0249`）。

会改内容的一组（S8）：`reverse()`、`insert(at, x)`、`remove(at) -> Option<T>`、`truncate(n)`、`retain(f)`、`swap(i, j)`、`extend(other)`、`dedup()`。之前判断这组"需要 `Copy`/`Ord` 界限、泛型目标上写不出来"，实际不需要：`&mut self[..]` 拿到可变切片后用切片自带的 `swap(i, j)` 按字节换位，元素所有权始终留在向量里，既不读值也不比较值，所以 `str`、结构体、带堆数据的元素都能直接反转/插入/删除。`remove` 的做法是把目标一路 swap 到末尾再 `pop()`（`pop` 正好返回被搬走的那个），保持其余元素顺序；`truncate` 循环 `pop`；`retain` 从尾部往前删，保证尚未判定的下标不被挪动。边界口径：`insert` 的 `at` 超过长度按追加处理（不 panic），`remove` 越界得 `Option::None`，`truncate` 的 `n` 不小于长度时不动。这组方法还依赖于 codegen 的一个修复：`ExprKind::Slice` 现在接受引用基址（`&mut self[..]` 在指针接收者里先解一层），与 Index 的处理一致。`swap` 越界不动（内建 slice 的 `swap` 不检查，core 先挡一层）；`extend(other)` 收同元素的 `Vec<T>` 并按 Unique 移交；`dedup()` 只并相邻重复（与 Rust 同口径），靠内建 `==` 判等，所以整数、`str`、`char` 元素都能用。切视图（S12）：`split_at(at) -> (&[T], &[T])`（`at` 超过长度按长度处理，不 panic）、`chunks(n) -> Vec<&[T]>`、`windows(n) -> Vec<&[T]>`，三个都返回借自向量的切片视图、零拷贝，`n == 0` 得空；原地旋转 `rotate_left(k)` / `rotate_right(k)`（先按长度取模，三次反转完成、不分配、不要求元素 `Copy`，`rotate_right` 走 `rotate_left(n - k % n)`）。另有 `impl Vec<str>` 的 `join(sep) -> str`（用 `+` 拼，每次拼都走 `lx_str_concat`，元素多时是 O(n²) 拷贝）——拼接只对字符串有意义，正好用具体元素类型作 impl 目标。`Map::get_mut(key) -> Option<&mut V>`（S11）：命中就给槽位地址，值（含结构体字段）直接就地改；`get` / `get_mut` 的借用现在挂到结果上——绑成具名变量后，在它最后一次使用前 `insert`/`remove`/`clear`（会重排桶数组）报 `LX0217`，`match m.get(k) { .. }` 这种一次性用法不受限。实现上 `user_method` 遇到返回类型含引用（`Option<&T>` 这类）就登记一个“绑成变量即逃逸”的借用：NLL 追不到经 `match` 解构/解引用转手后的最后一次使用，宁可多报也不放过悬垂指针。挑极值与按比较器查找（S11）：`min` / `max` 挂在 `impl<T: Ord> Vec<T>` 上，`min_by` / `max_by` / `binary_search_by` 收三态比较器 `fn(&T[, &T]): Ordering`，四个都返回 `Option<&T>` / `Result<i64, i64>`（借出不复制，空表落 None）。顺带修了 C 侧 `&临时值`（原先 `&3` 直接生成非法 C）：现在按 SPEC-CORE 的做法包成 `&((T[]){ e })[0]` 复合字面量，所以 `x.cmp(&3)` 这类写法不用先 `let k = 3`。借出元素（S11）：`get(i) -> Option<&T>`、`get_mut(i) -> Option<&mut T>`、`first_mut()` / `last_mut()`——越界落 `None` 不 panic，借的是向量里那份值，所以带堆数据的元素也能取；`first` / `last` 仍返回值（老口径）。`Map` 侧同步补了内建 `get(key) -> Option<&V>`（codegen 的 Map 分支直接给槽位地址），这是 `Option` 第一次装引用——`None` 不再需要 `V` 当载体，原先“没有 `Map::get`”的限制随之解除。（稳定插入排序、原地、不分配），`sort_by(less: fn mut(&T, &T): bool)` 挂在无界限的 `impl Vec<T>` 上——前者靠 `Ord` 界限放开 `>`，后者把顺序交给闭包，所以结构体元素也能排。`Ord` 覆盖标量（整数/浮点/`bool`/`char`）、`str`（走 `lx_str_cmp`）与**写了 `impl Ord` 的结构体**（S9）。结构体的 `Ord` 是空体标记：`impl Ord for Point {}` 之后 codegen 按字段声明顺序生成 `lx_ord_Point(const Point*, const Point*)`（先发全部原型再发定义，嵌套 struct 字段落 `lx_ord_<内层>`，`str` 字段落 `lx_str_cmp`），`<`/`<=`/`>`/`>=` 与 `==`/`!=` 都落成它的三态结果；sema 侧登记 `Ord` 进内建 trait、`check_ord_impls` 校验"空体 + 具体 struct + 每个字段可比较"（否则 `LX0249`），并让 `Ord` 蕴含 `Eq`，所以 `Vec<Point>` 排完还能 `dedup()`。比较按借比较处理——`binary()` 里 `Eq`/`Ne`/`Lt`…`Ge` 两个操作数改用 `read_arg_expect`（只读，不触发移动），否则结构体 `a < b` 会把 `a` move 走、第二次比较报 `LX0201`。caveat：浮点字段 NaN 一律按相等处理；泛型 struct 与 enum 的序 v1 未定义。配套的查找与变体（S9）：`binary_search(&x) -> Result<i64, i64>`（要求已排序，命中 `Ok(下标)`、未命中 `Err(应插入位置)`，相等用 `!(a < b) && !(b < a)` 判）、`sort_unstable()` / `sort_unstable_by(less)`（与 `sort` / `sort_by` 同一份插入排序，v1 本来就稳定，留名只是对齐 Rust 调用点）、收三态比较器的 `sort_by_cmp(cmp)` / `sort_unstable_by_cmp(cmp)`（与 Rust 的 `sort_by` 同语义：`(a, b) => a.cmp(b)` 直接给 `Ordering`，不用再转布尔；`Ordering` 不能 `<`，实现里 `match` 落成布尔再决定交换）、`dedup_by(same)`（闭包收 `&T, &T`——Rust 的 `&mut` 在 v1 会撞可变借用，和 `retain` / `sort_by` 同口径）；struct 元素的 `contains` / `index_of` 也随 `Ord` 蕴含 `Eq` 一起可用。投影版（S10）：`sort_by_key(key)` / `sort_unstable_by_key(key)`（键 `K: Ord`，元素本身不必有 `Ord`）、`dedup_by_key(key)`（键 `K: Eq`）、`binary_search_by_key(k, key)`（等价于把 `key` 作用在每个元素上再找 `k`；Rust 传 `&k`，这里收值——`Ord` 本来就是借比较）。这四个方法自己带类型参数 `K`，走的是本轮补进 codegen 的「方法自带泛型参数」：非泛型 impl 目标（`impl Holder { fn f<U> }`）、泛型 impl 目标（`impl Pair<T> { fn map<U> }`）与内建容器（`impl<T> Vec<T> { fn sort_by_key<K> }`）三种情形统一到 `instantiate_with_own`——按非 `self` 形参推断方法自己的泛型（闭包字面量按声明形参 `fn(&T): K` 绑定参数、窥探体类型得到 `K`），再把 mangle 后的实参拼进单态化前缀（`Holder__i32_wrap`、`Vec__i32__i32_sort_by_key`）。方法级界限（`K: Ord` / `K: Display`）由 sema 在调用点校验，codegen 只负责生成。顺带补了 `peek_ty` 的两处推断能力：`Index` 取 `Vec`/切片元素（原先只有数组）、方法调用在内建接收者（`str`/`Vec`/`Map`/切片）上按内建键名查签名（`len` 落 i64），这样 `(s) => (*s).len()` 这类键也能推断出 `K`。

`core/map.lx`（S7）用 **`impl Map<K,V>`** 补两块内建没有的东西。其一是逐条目的遍历与判定：`for_each(f)` / `any(f)` / `all(f)` / `count_if(f)`，闭包口径与 `Vec` 的组合子一致（元素是 `(K, V)`），空表口径也一致（`any` 假、`all` 真）。其二是就地改写：`retain(f)`（`fn(&K, &V): bool`，先收集要删的键再统一 `remove`，迭代中改表会打乱游标）与 `extend(other)`（另一张表并进来，同名键覆盖，`other` 按 Unique 移交）。按键有序输出（S11）：`keys_sorted() -> Vec<K>` / `pairs_sorted() -> Vec<(K, V)>` 挂在 `impl<K: Ord, V> Map<K, V>` 上，把内建 `keys()` / `pairs()` 的桶序换成键序，打印与逐条对比才稳定。两者都先拷进 `Vec` 再排，结果与表没有借用关系（`keys()` 迭代器活着时改表会报 `LX0217`，这两个方法不受限）。`pairs_sorted` 没法转交 `Vec::sort_by`——泛型体里把闭包字面量递给泛型方法时形参类型推不出来（`LX0214`），所以它自己写了一份按 `ps[i].0` 比较的插入排序；内建 `keys()` 返回的是惰性 `Iter<K>`，`keys_sorted` 要先收进 `Vec` 才能 `sort`。`for k in m.keys_sorted()` 这种临时值也能直接当循环对象（按求值后的类型分派，不再需要先 `let ks = ...`）。`retain` 的闭包收引用是硬要求：键判完还要拿去 `remove`，按值传会被当成移出、第二次用直接报 `LX0201`；`&p.0` 的借还得落在一条独立语句里（NLL 不流敏感，写进 `if` 条件会让借用撑到整块结束，报 `LX0217`）。组合子的闭包统一写成 `mut f: fn mut(…)`：`fn` 能协变成 `fn mut`（语义层的 `fn → fn mut` 协变），所以普通闭包与「改外层变量」的闭包都能传，与内建 `Vec` 组合子的接收面一致。也没有 `get`：返回 `Option<V>` 需要一个 `V` 当 `None` 的载体，泛型上造不出来，取值继续用 `get_or`.

`core/set.lx`（S13）用 **`impl<T: Ord> Set<T>`** 补集合代数：`is_subset` / `is_disjoint` / `union` / `intersection` / `difference`，名字与口径对齐 Rust 的 `HashSet`（空集是任何集合的子集、`is_disjoint` 遇空集即为真）。这里先有个代码生成的关键改动：`Set<T>` 在 codegen 里没有独立句柄，它就是「值恒为 bool 的 `Map<T, bool>`」，早先调用点只按 `Map` 查方法表，`impl Set<T>` 里写的方法永远解析不到（报「只支持直接函数调用」）。现在 `instantiate_container_method` 先按名字查 `("Set", 方法名)`，命中就按 `Set__<T>` 单态化，否则回落到 `Map` 的两参形态。方法体还撞到两条语言现状：`Set` 只有惰性 `Iter<T>`（先 `let it = self.iter()` 再 `for`），以及泛型体里**循环变量只能用一次**——`contains(v)` 读走之后再 `insert(v)` 报 `LX0201`（`T: Ord` 不保证 `Copy`，sema 按移动算）。所以并集/差集都写成「每个元素只移动一次」的形态，交集 `A ∩ B` 转成两次差集 `A \ (A \ B)`。另注意结果集的迭代序是哈希桶序，需要稳定输出要先转 `Vec` 再排；也别在临时值上直接接链（`a.union(&b).len()` 会生成取右值地址的 `&f(...)`，cc 直接拒），先 `let u = a.union(&b)`。

`core/json.lx`（JSON v1）用纯 lx 实现 RFC 8259 的 `parse` / `stringify` / `stringify_pretty`：`pub enum Json` 含 `Null`/`Bool(bool)`/`Number(f64, str)`/`Str`/`Array(Vec<Json>)`/`Object(Vec<(str, Json)>)`（数字为数值+原始文本双字段：匹配/比较按数值，`stringify` 输出原文，`as_i64`/`as_f64` 按需取值，避免 i64/f64 截断），对象保留键顺序（重复键全部保留、`get` 取最后一次）；解析支持完整转义与 UTF-16 代理对、UTF-8 校验、错误带字节偏移（`JsonError.offset`/`msg`/`describe`）、嵌套深度上限 128；`stringify` 输出紧凑 JSON 并转义引号/反斜杠/控制字符，`stringify_pretty` 输出两空格缩进的多行格式（空容器保持 `[]`/`{}`、无尾随换行）；`Json::eq` 做深比较（对象忽略键顺序、重复键按多重集合配对、数字按数值），`at`/`len`/`as_bool`/`as_str`/`get` 提供读取辅助。另提供 `number_i64`/`number_f64`（NaN/±inf 落 `null`）。当期望类型是 `Json` 时，支持 JSON 构造字面量（`let j: Json = {"a": [1, true, null]}`、`stringify(&{"k": 1})`）；`match Json` / `match &Json` 支持 JSON 模式匹配：对象模式 `{ "k": pat, .. }`（键可为字符串字面量或编译期 str 常量、始终开放匹配且 `..` 可省略、重复数据键按最后一次查找、模式重复键/非法常量键报 LX0241；穷尽性细看 Bool/数组长度/对象键存在性分区，不可达分支报 W0127）；`expr is 模式` 布尔表达式与 `if expr is 模式 [&& 守卫] { ... }` 绑定条件（独立 is 不允许绑定，报 LX1010）、数组模式 `[...]`（复用语法，`..` 首中尾对齐）、枚举构造器模式尾部 `..` 省略字段（如 `Number(n, ..)`）、字面量模式（字符串/数字按数值比较/`true`/`false`/`null`）与 `as name` 整体值绑定，原有 `Json::Array` 等枚举变体模式继续可用，穷尽性按 `Json` 六变体统计。设计稿 `docs/design/流星语言JSON设计-v1.md`，用法见教程 8.17；`core_std::core_json_parse_stringify_match_expectation` 精确比对 `tests/core/json.lx`，`core_json_literal_match_expectation` 覆盖 `tests/core/json_literal.lx` 与 `LX0337`/`LX0338` 诊断，`core_json_pattern_match_expectation` 覆盖 `tests/core/json_pattern.lx` 与 `LX0237`/`LX0241`/`LX1009` 诊断，`core_is_pattern_expectation` 覆盖 `tests/core/is_pattern.lx` 与独立 `is` 绑定 `LX1010` 诊断。`#[derive(Json)]` 为非泛型具名字段 struct/enum 生成 `to_json()` / `from_json(&Json)`（外部标记枚举：无载荷变体为字符串、单字段 `{"V": x}`、多字段 `{"V": [..]}`、结构体变体 `{"V": {..}}`；支持 bool/各宽度整数/浮点/str/`core::json::Json`/`Option`/`Vec`/嵌套派生类型，Option 字段缺失为 None、未知字段忽略；错误类型 `JsonDecodeError` 带 `$.path`，不支持类型/泛型/元组结构体报 LX0311），`core_json_derive_expectation` 覆盖 `tests/core/json_derive.lx`，`core_json_derive_expectation` 与 `crates/lx/tests/derive.rs` 的 `LX0311` 负向用例配合。`JsonStream` 增量解析器（`JsonStream::new()` / `feed(chunk)` / `finish() -> Result<Json, JsonError>`）只保留状态、未完成 token 与已完成容器节点、不保留完整输入；字符串/转义/代理对、数字、字面量和对象键可跨任意 chunk 边界，语法错误即时报且具粘性、偏移按累计绝对字节，深度上限同 `parse`（128 层），成功后可重复 `finish` 并校验尾随内容；`core_json_stream_expectation` 覆盖 `tests/core/json_stream.lx` 的分块/错误粘性/不完整 finish/深度 128 与 129。

`core/char.lx`（S6）给 `char` 加 10 个 ASCII 判定/转换：`is_ascii`、`is_ascii_digit`、`is_ascii_lowercase`、`is_ascii_uppercase`、`is_ascii_alphabetic`、`is_ascii_alphanumeric`、`is_ascii_whitespace`、`to_ascii_lower`、`to_ascii_upper`、`to_digit(radix)`（`Option<u32>`，`'0'-'9'` 得 0–9、字母得 10–35，值必须小于 `radix` 才是 `Some`，`radix == 0` 一律 `None`；`radix > 36` 不 panic，与按 36 算一致）。`char` 是 32 位码点，实现直接 `self as u32` 取值；`is_ascii_whitespace` 只认 ASCII 四个空白（空格 / `\t` / `\n` / `\r`，不含 VT/FF），Unicode 空白判定走 `core/str.lx` 的 `core_is_ws_cp`。`to_upper`/`to_lower` 是 codegen 内建（查压缩区间表）。

`core/ord.lx`（S11）给出三态比较：`pub enum Ordering { Less, Equal, Greater }` + `reverse` / `is_lt` / `is_eq` / `is_gt` / `then` / `then_with`（多键比较：相等才让位给下一级；`then_with` 的闭包延迟求值，前一键分出胜负就不跑），以及 `i32` / `u32` / `i64` / `f64` / `char` / `bool` / `str` 的 `fn cmp(&self, other: &T): Ordering`（内建目标里 `self` 按值看待，所以实现写成 `self < *other`）。结构体的 `cmp` 不在这里写：写过 `impl Ord for P {}` 后由 sema 补签名、codegen 按字段字典序生成 `P_cmp(const P*, const P*)`，与 `lx_ord_P` 同一份比较逻辑，返回值落 `Ordering` 的 tag（`Less`=0 / `Equal`=1 / `Greater`=2）。补签名这件事必须发生在 impl 收集完之后、函数体生成之前——顺序错一位调用点就只会报"代码生成只支持直接函数调用"，这条踩过。两条 v1 边界：`Ordering` 自己不能 `<`（`impl Ord` 只接受具体 struct，要当排序键先映射成 i32）；浮点的 `cmp` 沿用 `<` / `>`，NaN 落 `Equal`，与 `sort` 同口径。

验证：`tests/core/str_core.lx`（107 行）、`tests/core/str_split.lx`（47 行，`split_once`/`rsplit_once` 首次末次与未命中、`splitn` 的 n 边界、`trim_matches` 族按谓词修剪）、`tests/core/vec_core.lx`（34 行）、`tests/core/vec_mut.lx`（140 行，五个改内容方法含空表、越界、`str` 与 struct 元素）、`tests/core/vec_more.lx`（96 行，swap/extend/dedup/join）、`tests/core/vec_sort.lx`（105 行，i32/f64/str/char 排序、空表单元素、`sort` 后 `dedup`、`sort_by` 升降序与稳定性）、`tests/core/vec_ord_struct.lx`（66 行，`impl Ord for Point` 的六种比较、`Vec<Point>::sort`、排序后 `dedup`、嵌套 struct+`str` 字段的字典序）、`tests/core/vec_search.lx`（102 行，`binary_search` 命中/未命中/空表、`str` 与 struct 元素、`sort_unstable(_by)`、`dedup_by`、struct 的 `contains`/`index_of`）、`tests/core/vec_key.lx`（84 行，`sort_by_key` 按字段/稳定性/`str` 长度键、`sort_unstable_by_key`、`dedup_by_key`、`binary_search_by_key` 命中与未命中）、`tests/core/impl_method_generics.lx`（76 行，非泛型目标上的泛型关联函数/实例方法/返回类型带 `U`、同一方法两次不同实例化、`K: Ord` 与 `K: Display` 界限、泛型目标+方法自带泛型）、`tests/core/map_get_mut.lx`（58 行，`get_mut` 命中改整数/结构体字段/整串、未命中落 None、随后 `get` 读到改后的值）、`tests/core/map_sorted.lx`（59 行，`keys_sorted` / `pairs_sorted` 对 `str` 键与整数键、值非标量、空表与单条目）、`tests/core/vec_sort_cmp.lx`（65 行，升序/降序/稳定性（同键保持插入顺序）/空表与单元素/`sort_unstable_by_cmp`）、`tests/core/vec_min_max.lx`（98 行，`min`/`max` 对 i32 与 str、空表、`impl Ord` struct 字典序、相等保留先出现者、`min_by`/`max_by` 按字段、`binary_search_by` 命中/未命中/空表/按字段）、`tests/core/vec_slices.lx`（91 行，`split_at` 首/尾/越界、`chunks` 与 `windows` 的步长/边界/空参数、`str` 元素的视图拼接、`rotate_left`/`rotate_right` 的位移/取模/空表单元素）、`tests/core/vec_get.lx`（105 行，`get`/`get_mut`/`first_mut`/`last_mut` 的命中、越界、负下标、空表、结构体改字段，`Map::get` 命中/未命中/空表/`str` 值）、`tests/core/ord_cmp.lx`（56 行，struct 字典序三态、`reverse`/`is_*`、`match` 到三个变体、`i32`/`str`/`char`/`bool`/`f64` 的 `cmp`、用 `cmp` 当 `sort_by` 谓词）、`tests/core/ord_then.lx`（43 行，`then` 三态让位、`then_with` 延迟求值（用捕获计数器证明不相等时不跑）、`sort_by_cmp` 里两键链式排序）、`tests/core/char_core.lx`（36 行）、`tests/core/map_core.lx`（71 行）、`tests/core/set_ops.lx`（114 行，五个集合运算对 i32 与 str、空集的子集/相交/并交差、`dump` 排序后逐行比对）、`tests/core/mut_receiver.lx`（`&mut self` 写入必须穿透到调用方句柄，Vec/Map 各一）、`tests/core/json.lx`（JSON 解析/序列化/格式化、深比较、读取辅助、数字保真、转义与代理对、错误偏移、深度上限）、`tests/core/json_literal.lx`（JSON 构造字面量：对象/数组/标量/空对象/重复键/`&{...}`/数字保真/多行尾随逗号）、`tests/core/json_pattern.lx`（JSON 模式匹配：对象/数组/字面量/`as`/`&Json`/守卫/`|`/重复键/穷尽性）、`tests/core/json_derive.lx`（`#[derive(Json)]` 结构体/枚举/可选/容器/嵌套/模块与错误路径）、`tests/core/json_stream.lx`（`JsonStream` 分块解析、token 跨界、错误粘性、不完整 finish、深度上限）、`impl_generic_bounds_are_checked`（`impl<T: Ord>` 正向、缺界限 LX0221、无 `impl Ord` 的 `Vec<P>.sort()` LX0249）、`ref_returning_method_borrow_escapes_into_binding`（`let r = m.get(k)` 之后写表 LX0217；一次性 `match m.get(k)` 不登记长期借用）、`impl_ord_rejects_bad_shapes`（`impl Ord` 的三种非法形态：字段含 `Vec`、写了方法、目标是 enum）、`core_ordering_cmp_match_expectation`、`core_map_sorted_expectation`、`core_vec_sort_by_cmp_expectation`、`core_map_get_mut_match_expectation`、`core_vec_min_max_and_search_by_match_expectation`、`core_vec_get_and_map_get_match_expectation`、`core_vec_search_and_dedup_by_match_expectation` 配 `cargo test --test core_std` 精确比对；`tests/shadow_std/*` 继续对拍内建与影子实现。

## 已知限制（不要在当前阶段当成 bug）

1. **NLL 是区间近似**：给语句与调用实参编号顺序点，借用区间取 `[创建点, 持有者最后一次访问点]`，逃逸则到函数末尾；不做流敏感分割（循环体、分支边都会把区间撑到最保守），因此可能比真实 NLL 多报。
2. **从借用里读字段的绑定**被标成"借用视图"：可以读、不能改、不能移出。v0 用这个近似代替 match ergonomics 的精确规则。
3. **下标与解引用路径不区分元素**：`v[0]` 与 `v[1]` 都记为 `[]` 段，`*r` 记为 `*` 段，重叠判定偏保守。
4. **诊断定位粒度**：表达式级错误已精确到子表达式（`Expr` 带 span），但项级（`fn`/`struct`/`impl`）与部分语句级错误仍落在整个项/语句上。
5. **泛型：调用点推断 + 约束检查 + 单态化生成已做**；函数只从参数位置推断（返回类型不反推），泛型 struct/enum 从字段初值、变体载荷或期望类型推断，不做跨函数传播；泛型方法先按接收者实参替换 `T`，再从实参推断自己的 `U`；泛型函数作值（`let f = ident`）可从后续调用实参反推类型实参，或写显式 `fn(...)` 标注，推断不出报 `LX0252`；用户声明 trait 的 `impl` 校验完整性与签名一致：缺必需方法报 `LX0256`，接收者/参数个数/参数类型/命名标记/返回类型不一致（或 impl 额外加自身泛型、`async`/`blocking`）报 `LX0257`，impl 多出 trait 未声明方法报 `LX0258`，有默认体的方法可省略；`Self::Item` 按本 impl 绑定回落比较（内建 trait 沿用专门校验）；trait 继承（`trait B: A` / `trait D: A + B + C`）要求实现子 trait 时同时实现全部父 trait（缺少报 `LX0261`），父 trait 未定义报 `LX0249`、继承成环报 `LX0259`，父 trait 关联类型绑定与约束传递到子 trait。
6. **match 只做顶层穷尽性检查**：检查枚举的每个变体是否都有分支（`LX0237`），嵌套模式内部不深究；不检查不可达分支。
7. **`defer` 在退出点求值**：v0 不保存 `defer` 语句点的实参快照，清理调用读取的是作用域退出时的变量值；`panic` 路径（v1.1）会按块作用域栈由内向外展开，逐层执行 `defer`、`errdefer` 与局部量 `drop`（设计规范 §5.7），但展开期间不检查取消位。
8. **模式匹配的覆盖范围**：标量/元组/结构体/枚举/定长数组/切片/`Vec` 作 `match` 被匹配值，或模式（`0 | 1`、`A(x) | B(x)` 共用一段体，各备选绑定必须同名）、数组模式任意位置的 `..`（`[a, .., z]`、`[.., last]`、`[..]`）、`let` 的结构体解构、元组类型/字面量/解构与打印、结构体模式（含 `..`）与具名字段变体模式、无上界的 `for i in n..`、分支守卫与嵌套变体模式都已覆盖。
13. **M4.1/M4.2 捕获提升**：参数、简单 `let`、`for` 绑定和 `match` 分支绑定的捕获变量都会提升为堆单元，闭包环境保存指针，外层与闭包共享同一份状态；`for` 每次迭代新建捕获单元。捕获单元与环境结构体自 C11.1 起由运行时回收（见主线第 18 条），不再是只分配不释放；复杂嵌套解构仍不支持。
12. **`match` 在任意子表达式位置仍用语句表达式**：依赖 Clang/GCC 的 `__extension__ ({ … })`，不是标准 C99；MSVC 或 `-pedantic-errors` 会拒绝。语句位置、`let`/`return`/简单赋值等求值根位置已改为直接语句降低，其余子表达式位置后续想彻底标准化就要引入 MIR 或临时变量提升。
9. **数值提升（v0.71）**：算术、大小比较、相等三类二元运算按一张表取**共同类型**——同型不动；整数与单一浮点类型混合跟随浮点一侧（`i32 + f64 -> f64`、`i32 + f32 -> f32`）；`f32` 与 `f64` 混合报 `LX0211` 要求显式 `as`；两侧同为整数且**同符号** → 取宽的那个（`i16 + i32` 是 `i32`、`u8 + u32` 是 `u32`，同宽时 `isize`/`usize` 优先）。**符号混合不提升**：`i32` 与 `u32`、`i64` 与 `u64` 仍报 `LX0211`，要求显式 `as`（C 里 `-1 < 1u` 是 false，静默转换是 bug 温床）。无后缀整数字面量跟随对面类型落地（`u8 + 1` 的 `1` 是 `u8`、`1 + 2.5` 的 `1` 是 `f64`），字面量范围仍按落地类型检查；窄类型结果按自身宽度回绕（`200u8 + 200u8` 是 `144`）。提升只发生在二元运算节点上：赋值、传参、返回位置仍要求同型（`let x: i64 = n` 要 `as`），`f32` 仍是保留位，链式表达式按左结合逐级提升（`1 + 2 + 3.5` 是 `3 + 3.5`，不会把整条链回溯成浮点）。规则见 SPEC §12 第 10 条。
10. **GC 边界（v0.51）**：回收是自动的非移动标记-清除（闭包捕获环境与捕获单元、字符串缓冲、`Vec`/`Map`/`Set` 数据缓冲都会回收，见主线第 18 条），但**分代、移动、安全点仍未实现**；按 DESIGN §19.3 决议只提供自动 GC，语言层不开放 `gc.collect()` 一类手动回收入口（`LX0206`）。
11. **`print`/`println` 只读实参（v0 口径，见 SPEC §11）**：两者都不移动实参；但函数调用传 Move 类型仍按值移动。
14. **字符串仍无完整 Unicode 支持**：S7 起 `char` 是 32 位码点、`s[i]` 返回 `u8`、`chars()` 返回 `Vec<char>`、`trim` 系列与 `split_whitespace` 认 Unicode `White_Space`、`to_upper`/`to_lower` 走简单大小写映射、`split("")` 按码点切（口径见 SPEC §6.22）。仍然缺的：**完整大小写折叠**（`ß`→`SS` 这类一码点对多码点的展开、`İ` 的土耳其语规则）、**字素簇**（`é` 的合成形式仍算 2 个码点）、**归一化**（NFC/NFD）、**Unicode 通用类别**（`is_alphabetic`/`is_numeric` 等只提供 ASCII 版）、**按码点随机访问**（`s[i]` 是 O(1) 字节，按字符要 `chars()` 一次性解码）。`starts_with`/`ends_with`/`contains`/`index_of`/`count`/`replace` 仍按字节匹配（对合法 UTF-8 的语义与按码点一致）。`trim` 系列返回的是指向原缓冲的视图，视图可达期间原缓冲不会被回收（C11.2 起）；也没有字符串迭代器组合子（属于 B9 迭代器范围）。
15. **Map/Set v1 边界**：`Map<K,V>`/`Set<T>` 的键/元素支持整数、`char`、`bool`、`str`、浮点；非泛型具名的自定义类型（`struct`/`enum`）作键要同时满足 **Copy + Eq + Hash** 三条——`copy struct`/`copy enum`、`impl Eq` 或 `#[derive(Eq)]`、`impl Hash for T { fn hash(&self, seed: u64): u64 }` 或 `#[derive(Hash)]`，缺哪条报 `LX0313`、`hash` 签名不对报 `LX0314`；口径见《Map/Set 键设计 v1》与教程 §8.9.1；「相等的键必须哈希相同」是契约、编译器不验证、v1 不做运行期一致性检测（违反会让 `get` 找不到已插入的键）；泛型 `struct`/`enum` 键 v1 不支持（即便手写 `impl Eq`/`impl Hash` 也报 `LX0313`），元组结构体 `#[derive(Eq/Hash)]` 报 `LX0311`、手写 `impl Eq`+`impl Hash` 可作键；不可变借用 / 切片 / 元组不作键；`new` 必须标注类型；`keys()`/`values()`/`pairs()`（`Set` 上是 `iter()`）已可用，`Map` 也能直接作 `for` 的迭代对象（元素是 `pairs()` 的 `(K, V)`，见 §8.14），`Map` 上不给 `iter()` 这个名字（与 `Set` 含义冲突）。表在负载 0.75 时重排、删除置墓碑；键表/值表/状态表自 C11.2 起也是可回收对象，托管模式下 `clear` 与重排只丢引用、不释放旧表。
16. **迭代器组合子（B9 / B9.2）**：`Vec<T>` 上提供两组能力。**急切**组合子（`for_each`/`filter`/`map`/`fold`/`reduce`/`take`/`skip`/`enumerate`/`zip`/`any`/`all`）每次调用各自展开一遍循环并直接给出结果，返回的临时向量可以直接取 `.len()`/`.is_empty()`（`v.take(3).len()` 合法），其它方法仍要先绑定到变量。**惰性**链走 `Iter<T>` 句柄（`v.iter()` + 适配器 + 消费端），可以 `.map(f).filter(g).take(3)` 一路接下去；但链只能从 `Vec` 起，`Iter` 复制后共享同一个游标（不会各自独立重放），同一个迭代器消费两次是接着上次的位置继续。`map`/`reduce` 的闭包在**未标注返回类型**时，闭包体内不能写 `return`——此时 `return` 的值会按 `()` 校验而报类型不符；块尾表达式正常，需要 `return` 就给闭包标注返回类型（`(a, b): i32 => { … }`）。惰性 `Iter<T>` 链现在可从 `Vec`、切片、`Map.keys()/values()/pairs()`、`Set.iter()` 起链（切片的组合子结果一律落回 `Vec`；`Iter` 状态存句柄副本，源容器存活期的 `LX0217` 同样适用）。适配器已提供 `map`/`filter`/`take`/`skip`/`enumerate`/`zip`/`chain`/`step_by`/`flat_map`（`chain` 要求两侧元素类型一致，`step_by(n)` 首个必取、`n < 1` 钳到 1，`flat_map(f)` 要求 `f` 返回 `Iter<U>` 并逐个掏空子链，`rev()` 构造期把上游抽进内部缓冲再倒序吐，语义均同 Rust），消费端已提供 `next`/`collect`/`fold`/`count`/`nth`/`last`/`for_each`/`any`/`all`。字符串迭代器已提供（2026-12-18）：`chars()`/`lines()`/`split(sep)` 返回惰性 `Iter`（`Iter<char>` / `Iter<str>`），可直接接组合子（`s.chars().filter(f).take(3)`、`s.split(",").count()`），materialize 用 `.collect()`；`split_whitespace()` 仍是急切 `Vec`。共享游标语义同 `Iter`（复制后接着上次位置）。`Map` 本身可以直接作 `for` 的迭代对象，元素是 `pairs()` 的 `(K, V)`：`for k, v in m` 的第一个模式绑**键**、第二个绑值（与 `for i, v in xs` 的「索引 + 元素」同一形状，Map 的索引概念就是键），`for (k, v) in m` 与 `for pair in m` 按元组走；三种写法都落到 `m.pairs()` 这条路径，顺序与显式 `pairs()` 一致，遍历期间按贯穿循环体的共享借用处理（体内 `insert`/`remove`/`clear` 报 `LX0217`），遍历结束后表照常可用。`Set<T>` 不走这条（C 侧同为 `lx_map_T_bool`、元素是裸键），仍用 `s.iter()`。消费端另有 `nth`/`last` 返回 `Option<T>`，空流/越界/负数得 `None`，`nth` 取到后游标停在元素之后，`last` 跑完整条链、不拦无限流。
17. **模块系统 v2 / C13.1**：目录即模块树、文件即模块，`@` 表示包根（`use @geo::poly::tri_area;`），另有 `self::`/`super::` 相对路径；路径引用到的文件按需加载，没有 `mod NAME;`、没有 `mod.lx` 索引文件（旧写法 `LX0274`）。inline `mod NAME { … }` 保留。C13.2 把符号表换成全路径键：裸名字只在当前模块与祖先可见，跨模块写 `@a::b::f` 或 `use`，类型位置支持 `@m::Rect`。C13.3 补上代码生成侧：进 codegen 前有一遍 AST 改名（`crates/lx/src/modnames.rs`），把模块摊平、每个项改成包内唯一名（`@a::b::f` → `a__b__f`，C 符号 `lx_a__b__f`），引用同步改写，因此**跨模块可以重名**（`@a::f` 与 `@b::f`、`@a::P` 与 `@b::P` 并存），`@m::Color::Red` 的构造与 `match` 模式也已接通；`lx test` 的测试名按模块路径显示（`m::ok`）。标识符禁用 `__`（留给 mangle，`LX0275`）；中间层目录不需要自己的 `.lx`；同一层既写 `mod a { … }` 又有 `a.lx` 会报 `LX0276`。C13.4/C13.5 把可见性与别名补齐：`pub` 现在**强制生效**（私有 = 本模块 + 其子模块，`pub` = 整包，跨模块访问私有项报 `LX0277`，父模块看不了子模块的私有项、子模块能看父模块的）；`use @a::f as g;` 可用，绑定名只有别名。C13.6 补上依赖：包根 `lx.toml` 的 `[deps]`（别名 → 目录）把依赖并进模块树，别名就是引用首段（`json::parse`），依赖的根模块文件是 `<目录>/lib.lx`、其余 `<目录>/a/b.lx` 就是 `json::a::b`；依赖内部的 `@`/裸名字只看它**自己的**包根，依赖看不到入口包的项、入口包也看不到依赖的私有项；本地模块与别名同名报 `LX0279`，清单写坏报 `LX0278`。依赖可以多层（每个包按自己的 `lx.toml` 解析 `[deps]`，传递依赖拼在声明者别名前缀下，见教程 02）。`examples/deps/` 可直接跑。尚未完成：模块独立编译单元（每个 `.lx` 单独出目标文件再链接）。诊断的行号/文件名经 `SourceMap` 还原。
18. **GC v2（C11.1–C11.4）**：被回收的对象包括闭包捕获环境与捕获单元、字符串缓冲（拼接/模板/`to_upper`/`repeat` 等）、`Vec` 数据缓冲、`Map`/`Set` 的键表/值表/状态表。根集合仍是编译期显式登记的栈槽区间（托管类型的局部变量、形参、刚分配对象的兜根），**不做 C 栈保守扫描**；标记阶段另建一份按对象起点排序的二分索引，把切片 `v.data + k`、`trim` 视图这类**指向对象内部**的指针解析回所属对象，所以视图不会导致提前释放。`Vec` 增长在托管模式下改为"新块 + 拷贝"而不是 `realloc`，因为换块会改变对象起点、让已有视图悬垂。触发条件是堆字节预算（自上次回收起新增 256KB），不是分配次数——按次数触发时几何增长的 `Vec` 会在一个周期内把堆撑满，实测反而比关回收更占内存。C11.3 把这条预算改成按 DESIGN §19.2 自适应：触发口径是**已提交字节**（§24.7 P1-07：非移动堆不缩，只看存活会低估），回收后把阈值抬到 `存活堆 + max(存活堆 × 50%, 256KB)`，免得大存活集程序每攒一点垃圾就重扫全部对象——同一份"10 万字符串常驻 + 30 万轮小字符串"的程序，固定阈值 0.77s / 58.1MB，自适应 0.33s / 48.8MB、只回收 21 次。口径换成已提交字节之后阈值必须跟着抬，否则存活堆本身就已超过固定阈值，触发条件对每次分配都成立，退化成"分配一个对象回收一次"（同一程序这样跑了 8 分钟没结束）。单块分配吃掉阈值一半以上时先抬阈值（§19.1 末句）；分配失败先回收重试一次，仍失败才 `panic("out of memory")` 终止（§24.7）。开发用环境变量 `LX_GC_THRESHOLD` 覆盖阈值初值、`LX_GC_STATS` 在退出时打一行统计。根的作用域是词法块，因此**允许超额存活**（对象可能比"最后一次使用"活得更久），但不会提前释放。C11.1 里"闭包进了 `Vec`/`Map`/切片就整体停用回收"的兜底已撤除：缓冲本身被扫描后不再需要。成本方面，C11.4 把托管对象头从 24 字节压到 8 字节（标记位占 `size` 最低位，因此尺寸一律向上取整到 16 的倍数），侵入式全局链表换成统一登记数组，回收的块按 16B 一档、512B 封顶挂进空闲链复用（DESIGN §20.1/§20.2）：同一压测从自适应阈值的 48.8MB 降到 35.0MB，与关回收的 35.9MB 持平，耗时 0.77s → 0.19s。空闲链复用会把悬垂句柄的读取从 ASan 可捕获变成静默读零，所以留了 `LX_GC_REUSE=0` 退回"清扫即 free"供调试。C11.5 把 512B–32KiB 也纳入固定档位：640B–4KiB 用 1.25–1.5 倍级差（600B 的对象不会被舍入成 4KiB），4KiB 以上一律整页，>32KiB 走独立路径（不 Pool、清扫即 free）；释放时按精确尺寸找档位，5000B 的块不会挂到 6144B 的链上。实测中对象 churn（20 万轮 4KB）峰值 2.42MB → 0.99MB，混合尺寸（600B+5000B）2.32MB → 0.99MB，大对象与小对象路径无回归。另加 `LX_GC_MAX_HEAP` 堆上限（逼近先回收，仍不够则 `panic: out of memory (heap cap)`）与 §24.8 的 `lx_gc_blocking_enter/exit`（阻塞期内三条回收触发路径全部让位，退到最外层补一次）。析构（§4.2–§4.5）排在根栈还原之后，所以每段析构外面另套一层临时根作用域：先把待析构的槽位重新登记成根，析构跑完再还原——否则析构体内一分配就会把被析构对象自己的缓冲回收掉（`examples/memory/drop_gc.lx`，见 docs/tutorial/18 §18.9）。分代、移动、安全点仍未实现；按 §19.3 的决议**只提供自动 GC**，语言层不开放 `gc.collect()` 一类手动回收入口。

19. **测试（C12）**：`#[test]` 标在**无参、无返回值、非泛型、非 async** 的顶层函数上（违反分别是 `LX0283`/`LX0284`，`main` 不能标，`LX0285`），`lx test <文件|目录>` 收集它们（inline `mod` 里的也算，目录展开成其中的 `*.lx`、不递归；有 `lx.toml` 的包目录只收 `lib.lx` / `main.lx` 与 `X_test.lx` / `X_wbtest.lx`，`util.lx` 这类模块文件不再当入口），生成测试驱动后**每个测试单独起一个进程**：默认按 CPU 核数并行（`-j N` 调并行度、`-j 1` 串行；`--update` 是写操作，默认串行），管道/CI 下打印仍按「文件顺序 + 测试声明顺序」重放，并行不改变看到的输出；交互终端（stdout 是 TTY）里则切换成 vitest 风格的实时报告：逐条测试完成就打印 `✓ <文件> › <测试> (<耗时>)`，文件跑完打一行 `✓ <文件> (N tests) <耗时>`，底部原地刷新 `Test Files / Tests / Duration` 三行汇总，结束后清掉页脚保留最终汇总（设 `LX_TEST_LIVE=0` 可强制关闭）；失败行用红色 `×` 并缩进打印失败详情；`assert` 不成立或 `panic` 都会让该进程 `exit(1)`，失败/崩溃不影响其余测试，也顺带让每个测试从干净的 GC 状态开始。`--filter <子串>` 只跑名字匹配的，`--list` 只列名字（名字带模块路径，如 `m::ok`）；失败时把该测试进程的 stdout/stderr 缩进打出来，最后汇总 `test result: ok. N passed; 0 failed; M ignored` 或 `FAILED. …`（`M ignored` 只在有跳过时出现），有失败退出码 1。不想跑的测试标 `#[ignore]`：默认跳过并在汇总报 `M ignored`，`--ignored` 反过来只跑它们（`--list` 补注「忽略」、`--list --ignored` 只列它们）；`#[ignore]` 只能标在 `#[test]` 上（否则 `LX0296`）。输出要**比对**的测试标一行 `#[snapshot]`：`--update` 把通过的 `#[snapshot]` 测试的 stdout 写到源文件旁 `<文件>.snap`，下次跑与快照比对，缺快照或快照不符都算失败；`#[snapshot]` 只能标在 `#[test]` 上（否则 `LX0289`）。普通 `build`/`run` 不调用测试函数，入口仍是 `fn main`；`build`/`run` 遇到 `*_test.lx` / `*_wbtest.lx` 直接报错退出 2。包内还可按文件名分黑盒/白盒：`X_test.lx` 本身是入口，用 `@X::` 只访问 `pub` 项（私有项报 `LX0277`，诊断指回测试文件自己的行）；`X_wbtest.lx` 的内容连同诊断一起拼进 `mod X` 的模块体，可访问 `X` 的私有项，测试名带模块前缀（`X::t_helper`），缺同目录的 `X.lx` 时报错退出 2。白盒用例不用写 `fn main`（写了也只会变成 `X::main` 这个普通函数，不生效）。`<文件>.lx` 里 `///` / `//!` 注释中的 ```lx 块也会收集成测试（名字 `doc@<行号>`，`--filter doc@` 只跑它们）：只判「能编、能跑完」，块里输出对不对仍归 `lx check --verify-output` 管；块内没有 `fn main` 的自动包一层，`no-run` 跳过、`should-fail` 反向判（编不过才算过）、`warn-ok` 允许告警，写错标记直接报错；只有项定义、没有可跑语句的块不当程序跑（归 `lx check`）。暂不支持：参数化测试、`#[test]` 返回 `Result`、测试专用依赖（`test-import`/`wbtest-import`：测试与正式代码共用 `lx.toml [deps]`）。
20. **清理报告按函数一份（§9）**：前 8 条失败保留明细（站点编号 + 类别 + code），之后只累加 `overflow`；站点编号查生成代码里的静态站点表还原 `文件:行/类型/字段路径`，记录本身无指针。读取接口 `cleanup_total/failures/overflow/detail(i)/panic` 读的是**当前函数**的报告——同一函数内的块作用域共享一份，块退出后可读；跨函数归并有两条路：显式 `cleanup_spill()`（§9.4 堆收集，报告整体并入并清空，Panic 载荷复制进独立缓冲）与 `main` 返回时的自动并入；进程退出钩子（§9.5）在正常返回后把堆收集逐报告渲染到 stderr（panic 退出不经过）。Task / 线程 / 组三个保护边界（§9.6）：边界指针走 TLS `lx_cleanup_sink`，函数体出口 `flush` 并入并清空源（多个出口不重复计数），子任务报告在 `lx_task_group_task_done` 里 O(1) 归并到组；`flush`/`merge` 都是定长写入，`spill()` 不在清理路径上。见 `examples/memory/cleanup_boundary_report.lx`。
21. **多线程运行时（M1，§17.1 前提）**：GC 已多线程安全（停世握手：回收者等全部注册线程在 GC 操作出口停车、执行器等待点计为"已停稳"），执行器运行时（`lx_rt_*`：N worker = 默认核数、`LX_THREADS` 覆盖；本地 deque + 注入队列 + 队尾窃取；worker 内 Panic 记 outcome 不杀线程；句柄等待 = 同步阻塞，决定 B 的 v0 偏差）已落地并经 TSAN 手跑验证（4/2/8 worker × 数百任务含 Panic，全绿）。`spawn_thread`（M3）与 `spawn`/`task_group`（M4）已接线，`lx_rt_*` 有了语言层调用点；生成的 C 无条件包含这套运行时并加 `-pthread` 编译。已知边界：长阻塞（FFI/I/O）且不分配的线程会推迟回收。
22. **`share` 推导（M2，§17.2）**：编译器自动推导跨线程能力标记——值类型 share、struct/enum 按成员传染、容器按元素、借用与泛型参数不 share、`unsafe share struct/enum` 是唯一手写入口（作者承担责任）。字段路径树诊断的触发面是 M3/M4 的提交点检查：`spawn_thread` 报 E0503、`spawn` 报 E0502（捕获）/E0504（结果类型）。v1 无 FFI 裸指针，规范中「外部句柄默认不 share」暂无对应类型。
23. **`spawn_thread`（M3，§17.4）**：`spawn_thread { 块体 }` 返回 `JoinHandle<T>`，`h.await` 取回结果（v0 = 同步阻塞，决定 B 偏差）；块体按 0 参闭包建模，捕获值必须 share（否则 E0503 带字段路径树，可变捕获也拒）；线程体 Panic 在等待方重新抛出；**句柄绑定的局部量在作用域退出自动 join**（等待而非取消）——裸语句位置不绑定句柄则没有 join 点，不要那么写。线程创建失败规范要求返回 Err，v0 偏差为 panic。GC 停世握手覆盖 spawn_thread 线程；TSAN（60 顺序 + 3 并发线程）全绿。

24. **core 现状（S4–S6）**：`str`、`Vec<T>` 的只读层、`char` 的 ASCII 判定已搬进 core。`Vec` 的 `map`/`filter`/`fold` 等仍是 codegen 的语句表达式实现（它们要反推新元素类型，lx 方法表达不了）；`impl Vec<T>` 现在可写，但只能对元素做值操作，改内容的方法需要元素可复制、排序需要可比较，这类约束在泛型目标上无处可写。`replace`/`repeat`/`to_upper`/`to_lower` 走 codegen 内建（单次分配 + 线性复制，O(n)），core 里不留同名 impl——impl 会盖住内建、退化成逐段拼接的 O(n²)。core 里构造 `Option` 必须写全 `Option::Some`/`Option::None`——构造位置不认变体短写；`match` 模式里可以只写 `Some`/`None`，枚举由被匹配值的类型给出（见教程 10.2.1）。

25. **`--split` 与 runtime 的切分口径（C14.1）**：切分模式把 runtime 拆成 `lx_rt.h`/`lx_rt.c`、程序按模块拆成一个编译单元。切分不认识 C 语法，靠行首形状判断：因此**跨行函数头**（`static X *f(a,\n  b) {`）与**跨行注释**（`/* 说明\n 续行 */`、`int managed; /* 注释\n 续行 */`）都按整块处理，注释里的 `=`、`;` 不参与声明判断。core 的方法体跟用户代码一样落在某个单元里，整个程序只定义一次（`impl` 的目标类型是内建类型时落在包根单元，泛型实例落在 `*inst*` 单元），多单元链接不重复。

26. **闭包捕获即交托管堆（§17.7，`W0111`）**：被闭包捕获的绑定（`let`、`for`/`match` 绑定、形参都一样）被提升成 GC 共享单元，作用域退出时只回收存储、不跑它的 `drop()`。类型带用户 `drop()` 时给告警 `W0111`；要确定性析构就只捕获所需字段，或用 `defer` 注册收尾。`MustClose` 漏 `close()` 仍归 `W0101`，同一处不重复报。示例 `examples/memory/capture_drop.lx`。按逃逸分析在捕获单元上析构排在后续。

27. **`setjmp`/`longjmp` 的局部量可见性**：展开路径上按值读「跨 `setjmp` 被赋值」的局部量，C 标准认为值不确定（clang `-O2` 实测会把只在一侧赋值的量留在寄存器）。现在走 **TLS 帧值槽**（阶段 1–3 已落地，见 `docs/design/流星语言TLS帧链设计-v1.md`）：`defer` 体按值读的块内局部量——标量、聚合量、以及**取过地址的量**——都搬进 `__thread` 静态存储期的帧 arena，C11 7.13.2.1 只管自动存储期，`longjmp` 回来读到的必定是最后写进去的值。`volatile` 只剩三处走不了块帧的残留：形参、`drop` hoist 槽位、捕获堆单元（函数级帧是阶段 4）；句柄释放站点对链上槽位直接读，对残留仍走 `LX_RELOAD`。取过地址的槽位进链后地址有效期是「到帧回收（清理序列跑完）」，GC 根在回收之前弹出。设计规范 §5.7。
28. **一次性文件 IO 与 stdin**：内建 `read_file`/`write_file`/`append_file`/`read_line`/`read_file_or_panic` 各做一次「打开 → 读写 → 关闭」，不暴露长生命周期句柄（因此不接入 `MustClose`/`drop` 体系）。失败以 `Result::Err(<可打印消息>)` 返回，stdin 的 EOF 用 `Option::None`；错误分类码在 C 侧由 errno 映射（`ENOENT` → 不存在、`EACCES`/`EPERM` → 无权限），lx 侧只看到消息文本。
29. **`set_env` 的空值在 Windows 上不可表示**：Windows 的 `_putenv_s(name, "")` 语义是**删除**该键，所以 `set_env("K", "")` 之后 `env("K")` 拿到 `Option::None`，而不是 POSIX 上的 `Option::Some("")`。要“设一个空值”，在 Windows 上做不到；判空请用 `env(k).unwrap_or("")`，需要区分“缺键”与“空值”的程序应自己用哨兵值（例如 `"-"`）。CI 的 `env_core.lx` 因此只验可移植路径。



30. **可寻址全局量（顶层 `let` / `let mut`，v0.81）**：顶层 `let` 只读、`let mut` 可变，落真实静态存储，初值可为任意运行期表达式；依赖按全局之间的**直接引用**做拓扑排序（允许前向引用，循环依赖报 `LX0373`），间接调用依赖由 initialized 标志在运行期兜底（初始化完成前访问会 panic）。`&G` / `&mut G` 地址稳定；不可变写入报 `LX0204`；Vec/Map/Ptr/Future/非 Copy struct 不能按值移出报 `LX0374`；借用/切片/Future/Unit 作槽类型报 `LX0372`；`let mut` 全局归属初始化线程，其它线程访问 panic，不可变全局初始化后可跨线程读；GC 会把所有可能含托管指针的槽登记为根；`lx test` 每测试独立进程全新初始化，`--split` 下定义只生成一次。示例 `examples/memory/global_storage.lx`，回归 `tests/core/global_storage.lx`。
31. **子进程管理 v1 边界**：`spawn_process` / `spawn_process_or_panic` / `proc_wait` / `proc_output` / `proc_kill` 已落地（OS 进程，与 `spawn`/`spawn_thread` 的任务/线程区分；句柄 `ProcHandle` 编译期内建、离开作用域 kill+回收不留僵尸；退出码走 `Ok`、fork/管道失败走 `Err`、命令不存在以 127 回给调用方；argv 用 `vec_of(…)` 构造，`proc_output` 捕获 stdout 为 `Vec<u8>`）。尚未做：**仅 POSIX**（Windows 的 CreateProcess 留待后续，Windows 上 `spawn` 以错误码 9 回绝）、stdin 管道与 stderr 捕获（现继承父进程的）、按 PID 查找已有进程、进程组/session 控制。

36. **`drop()` 不 await（永久限制，规范 v1.1 §11.1/§11.2 明确不提供）**：`drop()` 同步执行——体内不能 `.await`、不能调用会挂起的 API、也不能做可能无限阻塞的 I/O；清理阶段屏蔽取消（Task 停在清理中不响应取消，v1 不承诺清理超时）。这不是待办而是**永久限制**：未来 async drop 卡在三个未解难题——(1) **能力传染**：类型间接包含需异步清理的资源则整条包含链变「异步析构类型」，几乎所有函数被迫 async（Rust 的 async Drop 同卡在此）；(2) **自引用**：`drop()` 跨 `await` 持有 `self` 字段借用时挂起点无栈状态机可存引用，对象移动即悬垂，要么禁跨 `await` 借用字段、要么上 pin 语义，两者都显著改变语言规则；(3) **清理超时**：清理期屏蔽取消后某 `await` 碰上对端不响应则 Task 永久停在清理中、整棵任务树卡住，「超时后放弃」本身泄漏资源。重新立项的准入条件（规范 §11.3）：三条各有可实现方案且互不冲突（传染方案与自引用方案共用同一套 move 跟踪）、有一套不依赖 async 的等价路径稳定运行至少一个发布周期（本 v1 已满足）、有真实用例证明「延迟清理队列」的不确定时机不可接受。需要异步收尾的资源走既有路径：`close()` + `defer`（协议级收尾）或一次性接口（打开→读写→关闭一次完成）。规范 §11.1 另钉死：异步析构能力不自动传递、`Cleaning` 状态已删除（同步清理有界无需可观察状态）、`drop` 内 `spawn` 永久禁止、`drop` 上报错误禁止（错误通道是 `close()`）、清理路径堆分配禁止、清理超时语义不提供。

37. **泛型名义类型别名（`type Name[T] = Target[T]`，纯书写别名）**：与函数类型别名（限制 36 之前的口径）并列第二类。RHS 必须是带同名泛型参数的目标类型路径（`type Text[T] = Widget[T]`；非泛型别名也可指向全实例化路径 `type Numbers = Vec<i32>`），引用/切片不成别名目标（`LX0298`）。调用点把实参替换进目标类型（`Text<str>` 展开成 `Widget<str>`，别名嵌套别名同样递归展开），别名名**不进方法表**——方法登记键是（所有者, 名），别名参与登记会与目标撞车（MoonUI 在 `declarative.mbt` 头注里记录的放弃原因），所以 `impl Text` 报 `LX0251`（写目标类型）、`Text::new` 直接构造结构体字面量报 `LX0381`（写 `Widget`）；调用侧限定符同样被擦除，别名只用于类型位置。函数类型别名不接受类型实参（`LX0238`）、别名不能作 `impl` 目标（`LX0251`）、循环引用报 `LX0299`。跨模块 `pub type` 可用（未标 `pub` 报 `LX0277`），与 struct/enum 重名报 `LX0231`。实现：parser `type_alias_decl` 解析泛型参数 + RHS 限定 fn/路径；sema `AliasInfo` 记泛型参数、`resolve_alias_ty` 按调用点实参实例化（外层泛型参数串接，嵌套别名的实参里的外层参数按 `Ty::Param` 解析）、声明校验路径用 Param 占位；modnames `alias_body_generic` + `subst_and_rewrite` 在 codegen 前把使用点替换成目标类型（实参个数不符跳过，sema 已报）。回归 `tests/core/generic_type_alias.lx` + `crates/lx/tests/generic_type_alias.rs` 5 例（端到端/实参数量/impl 拒绝/直接构造拒绝/非路径 RHS），SPEC §3.1、教程 06、参考手册同步。

39. **字符串迭代器接惰性链（`chars()` / `lines()` / `split(sep)` 返回 `Iter`）**：三个方法从急切 `Vec` 改为惰性 `Iter<char>` / `Iter<str>`——codegen 按 `iter_state_expr` 生成状态机（码点解码 / 按行切 / 按子串切，空分隔符按码点边界且首尾各补一个空段），sema 签名同步，`is_iter_expr` 认这三个方法名（`for x in s.chars()` 直接可用）。链可接适配器与消费端（`take`/`filter`/`count`/`collect`…），materialize 用 `.collect()`：`s.chars().take(2).count()`、`let v: Vec<char> = s.chars().collect()`。**共享游标**同 `Iter`（collect 两次第二次为空——先绑定一次再用）。配套：`str::from_chars` 接受 `Vec<char>`（`chars().collect()` 直传）；`len_chars()` 仍是 O(1) 计数。**不再提供**这三个方法的 lx 影子实现（`core/str.lx` 里删掉 `impl str { chars/lines/split }`——lx 写不出 Iter 句柄，内建优先；影子对拍 `tests/shadow_std/diff.lx` 相应三条移除）。回归：`tests/core/str_core.lx`（惰性链 4 例 + 全部边界）、`unicode_str.lx`、`vec_core.lx` 改 `.collect()` 形态；示例 `str_core.lx`/`string_parse.lx` 同步；SPEC §6.22、教程 05、参考手册同步。**合 main 时修 lines 状态机 bug**：return 条件误用更新后的 `st`，尾段元素被产出却报「没有更多」（`"a\nb"` 丢 `"b"`）；修复为产出前先算 `_has`、统一 return `_has`（语义 = Rust `lines`：首尾空段规则见上）；快照 `core_std.rs` 相应 3→4；`core/http.lx`（main 新带进）改 `.lines().collect()`；`tests/shadow_std/impl_str.lx` 覆盖实验删除（lx 写不出 Iter 句柄）。

38. **`lx.dsl.toml` 配置驱动自定义 DSL**：在项目目录放 `lx.dsl.toml` 用 `[[dsl]]` 注册前缀（`prefix`）、选基座（`base = "str"` 不校验内容、按普通模板规则拼字符串，可选 `render` 把字符串交给函数；`base = "xml"` 走内建 XML 子集，`roots = "single"`/`"fragment"` 决定单根 `T` 还是多根 `Vec<T>`，`text_render` 指定文本子节点渲染，默认 `text`），`base = "xml"` 必须用 `[[dsl.node]]` 登记允许的 `tag` 与 `render`（`fn`/`mod::fn`/`Type::new`），可选 `attrs = ["kind", "data-id"]` 逐标签声明属性白名单（归一比较，白名单外属性即使渲染函数有形参也报 `LX0365`，空数组不允许任何属性，非法/重复属性名报 `LX0366`）；TOML 值子集扩展为字符串/整数/浮点/布尔/数组（跨行、尾逗号）/内联表（无尾逗号），字段值按类型校验并报 `LX0366`。作用域：每个源文件按自己所在目录向上找 `lx.dsl.toml`，遇 `lx.toml` 停并只看包根同目录；一次展开涉及的入口、同包子模块、依赖包各用各的目录作用域配置（依赖包可自带 `lx.dsl.toml`，入口配置不泄漏给依赖包，子目录配置覆盖包根且兄弟目录互不串用），所有作用域配置路径+原文进缓存键、配置错误都输出诊断并中止构建/运行/测试；LSP 按多作用域展开并联动刷新用到被改配置的已打开文档。子标签按父 `render` 的 `children~: Vec<T>` 检查返回类型，不合格在子标签位置报 `LX0365`（别名/泛型跳过交 sema `LX0211` 兜底）；未登记标签 `LX0365`；配置错误 `LX0366`；前缀覆盖内置或重复 `LX0360`；未注册前缀 `LX0361` 文案提示 `lx.dsl.toml`。`lx check`（含 `.lx` 与 Markdown 文档模式）、`build`、`run`（含 `lx run <md>`）、`lx test`（含 `///` 文档示例）自动加载配置，检查缓存键含配置内容；LSP 支持配置文档诊断、键名/取值/函数名/前缀占用补全与配置变更联动 `.lx` 诊断。示例 `examples/dsl/dsl_config/`，回归 `tests/core/dsl_config/` + `crates/lx/tests/dsl_config.rs`（35 例含大量反面用例）、`dslcfg` 单测 15 例、LSP 单测 9 例；教程 §5.13/§20.3、设计稿 §7.4/§11.3、附录 `LX0366`。

40. **async 状态机 poll / 任务体接入函数级单帧（§9.7 补口）**：`gen_async_poll_key`（async fn 与 async 方法共用）与 `gen_spawn_taskified`（任务体）在生成 body 前建 `FnFrame`（`single=true`），体内循环/分支块经 `gen_stmt_block` → `gen_block_impl_ctx` 自动接入 `_lx_st` 分派（块入口赋号、块尾回退、`goto _lx_clean_{fid}` 与清理标签照旧；挂起点只在顶层语句——E0408 挡死块内 await，挂起出口 `_lx_st` 恒 0）；`_lx_usm` 的 else 分支按 cases 发 `switch (_lx_st)` 分派表（`errdefer` 标志同 §9.4 提到函数作用域），cases 空（体内无块需帧）整段不发、C 与旧形态逐字一致；占位符装配同 `fn_frame_finish`（`strip_st_placeholders` 删冗余 `_lx_st` 复位、`POP_FN_TOKEN` 换 `lx_unwind_top = _lx_usm.prev;`）。**坑**：`fn_frame_begin` 返回的是换下来的外层帧（cases 恒空），块生成期推进的是新帧——装配必须取 `self.fn_frame.cases` 而误读旧帧，会让「块发了 `_lx_st` 语句却没声明」直接编译报错（undeclared identifier）。收益：`main_poll` 2 → 1 个 `lx_setjmp`，poll 与同步函数形态统一。回归：`tls_single_frame.rs` 新增 `poll_functions_are_single_frame`（每个 poll ≤ 1 setjmp、状态机 poll 恰好入口 `_lx_usm` + `switch (e->_state)`、无块级 `lx_frame_enter`）；`unwind_single_frame.lx` 三档 `-O` 逐字节一致；async/net 套件全绿；TLS 设计稿 §9.7 落地记录。

42. **DSL `ui` 扩展形态（属性/子节点 spread、`{expr}`、无值布尔属性、标签路径）**：`ui` 转换器补齐 lxui 稿里的通用形态（内建 `xml` 与配置 `base = "xml"` 保持严格 XML 子集不变）：属性值可写引号内 `{expr}` 插值与 `${expr}` 并存、无引号 `name={expr}`/`name=${expr}`、无值布尔属性 `name`（只接 `bool`/`Option<bool>`，否则 `LX0365`）；属性 spread `...${base}`/`...{base}` 展开为 struct 字面量 rest（显式属性覆盖，最多一次；Fn/Ctor 目标报 `LX0365`）；子节点 spread `...${expr}` 生成 `for v in expr { push(v) }`，根级单 spread 直接透传、多纯 spread 根无锚报 `LX0365`；标签名支持 `mod::fn`/`@` 包根路径（按 `pkg_prefixes` 包边界解析，依赖包内 `@` 指自己包根，单冒号仍 `LX0364`），`parse_program_with_scopes_and_prefixes` 在 DSL 展开前传入 `man.prefixes`（main 的 check/build/run/test 与 lsp 同步）。`&mut str` 属性绑定源变量生成 `&mut expr`。回归 `crates/lx/tests/ui_dsl.rs` 新增 5 例（含依赖包 `@` 解析、xml 严格性）、`tests/core/ui_dsl.lx` 扩到 §12、`examples/dsl/ui_dsl.lx` 同步；教程 §5.11、附录 `LX0362/0364/0365`、设计稿 §11.1/§11.4、参考手册重生成。仍未做：lxui `LX0346–LX0359` 专属错误码拆分、P14=B struct 字段默认值、Fn/Ctor 目标属性 spread。
41. **`lx run` 慢的根因与修复（清扫改清单口径）**：`run_cmd` 每次调用先 `sweep_stale_temp_exes()`——初版全扫 `TMPDIR`（实测 11.5 万条目，1.8 万 `lx-<stem>-<pid>` 候选各一次 `metadata` stat，脏 TMPDIR 下 run 多花 ~2.7s 系统时间；干净 0.5s vs 脏 3.4s，禁用清扫归因实验坐实）。修复两代：①按小时限频（marker mtime）；②**清单口径**——每次 run/build 把临时路径（临时 exe、`lx-build-*`/`lx-split-*` 目录、test/doc 的 `.c`）经 `note_temp_path` 追加进 `$TMPDIR/lx-temp-manifest`，清扫只 stat 清单条目（千级）并按年龄删（文件 `remove_file`、目录 `remove_dir_all`——清单是自己的路径，删目录也安全），处理完回写清单（文件没了/已删的条目丢弃，清单随 24h 窗口自压缩）；清单不存在（部署前攒下的泄漏）做一次全扫 bootstrap 兜底；清扫仍按小时限频。教训：锦上添花的清理逻辑别放每次调用的必经路径；「只清自己的文件」让清单口径取代盲扫成为可能。

44. **增量编译（codegen 产物缓存）**：`lx build`/`lx run` 的 codegen 产物（`generate_located` 的 C 代码）按源内容 + deps + DSL 配置 + 二进制指纹 + 构建 flag 缓存到 `target/lx-codegen-cache/v1/`（可用 `LX_CODEGEN_CACHE_DIR` 覆盖、`LX_NO_CODEGEN_CACHE=1` 关闭、`LX_CODEGEN_CACHE_STATS=1` 看命中统计）。命中时跳过 DSL scopes + lex + parse + sema + codegen，直接用缓存的 C 代码走 cc+link；miss 时走完整管线并 store。key 用 `RecordingResolver` 记录模块展开读到的所有文件（依赖内容进 key），DSL 配置用 `dsl_config_key` 进 key，`split` 模式不走缓存（`build_split` 调 `generate_split` 是不同 codegen 路径）。实测：首跑 miss（写缓存 ~1MB C 源码），二跑三跑 hit；缓存 C 源码与新鲜生成逐字节一致。运行库 `.o` 早已按内容缓存（`LX_RT_CACHE_DIR`），本条目补的是用户代码的 codegen 层——两层合起来，未改源时 `lx build` 只跑 cc（用户代码 .o）+ link。

45. **FFI 剩余边界拍板（`Map`/`Set` 映射、切片返回收口为设计边界）**：这两项从《FFI 剩余边界-v1》§1「能力缺口」移入 §3「已拍板不放开」，不再是待排期缺口——**根因不是白名单遗漏**：`Map`/`Set` 的 C 侧没有可承诺的哈希表布局，lx 的 `lx_map_<k>_<v>` 是托管句柄（开放寻址 + 插入序账本 + 用户 `Hash`/`Eq` 回调），直接暴露等于锁死 GC 生命周期与内部实现，违背方案 C；统一绕行为「C 侧摊成键值数组 → lx 自行建表」。**C 返回切片**的 `lx_slice_T = { void *data; int64_t len; }` 不含 owner，指向 C 缓冲随时可悬垂且 lx 无生命周期标注能约束，深拷贝路线与阶段 10 的 `extern fn -> Vec<T>` 完全重复、零拷贝违背方案 C；统一绕行为「返回 `Vec<T>`（视图 + 深拷贝）或 `Ptr<T>` + 长度」。诊断同步：`sema.rs` 返回分支把切片 `&[T]`/`&mut [T]` 的 `LX0321` 从与 `&str` 混用的旧文案里拆出，分别给出各自绕行提示。教程 23.1/23.7、阶段 9/10/17 设计稿、FFI 总稿与 DESIGN 进展同步；无语义行为变更（三项仍报 `LX0321`），纯口径收口。

46. **`lx run` / `lx build` 接受包目录位置参数**：`lx run packages/lxui/examples/png_demo` 不再报 `Is a directory (os error 21)`。根因在参数入口：`run_cmd` 把位置参数一律当源文件交给 `build()` 直接 `read_to_string`，目录没被识别。把 `pick_entry_bin` 泛化成 `pick_entry_bin_in(dir, want)`（复用 `manifest::load_dir` + `select_bin`，`Bin.path` 已拼好包目录），两个子命令的位置参数若是目录就先按该目录 `lx.toml` 的 `[[bin]]` 解析成入口文件，再走原有清单/依赖/缓存链路；产物名用 bin 名（`-o` 仍优先）。解析放在参数循环之后，`lx run dir --bin x` 与 `lx run --bin x dir` 都生效；`--bin` 配源文件路径仍按旧规则拒绝。无 `lx.toml` 或无 `[[bin]]` 的目录给明确诊断（退出码 2），不再抛底层 IO 错。回归：`args_cli.rs` 新增 4 例（单入口 + 程序参数、多入口两种 `--bin` 位置、无清单目录诊断、`build` 产物按 bin 名命名）；教程 02/20/22/24 与 USAGE 同步。

47. **LSP 诊断严重级与 CLI 对齐（`W` 前缀告警不再画红线）**：`lsp.rs` 的 `publish_diagnostics` 原先把所有诊断硬编码 `"severity": 1`（LSP 1=Error、2=Warning），而 CLI 按 `Diag::is_warning()`（`W` 前缀）显示黄色 `warning[W0121]` 且不计入错误数——同一条 `W0121` 在终端是 warning、在 Zed/VSCode 里却是红色错误波浪线（VSCode 扩展也按 2→Warning、其余→Error 映射）。改为按 `d.is_warning()` 发 2/1，与 CLI 共用同一判据；`lsp.rs` 新增 `warning_code_publishes_warning_severity`（`W0121` 断言 2），既有 `broken_code_reports_diagnostics` 仍断言 `LX` 错误为 1；教程 20.3 同步。CLI 行为不变。

48. **`lx check --stream`：边检查边输出诊断**：默认 `check` 是「先攒后放」——每个文件的输出存 `CheckBuf`，全部查完再按命令行顺序统一回放（为了兑现「并行与串行逐字节一致」）。文件多时进度条在走、诊断要等最后才一起蹦。`--stream` 作为 opt-in：复用 `parallel_map_live` 的主线程完成回调，每查完一个文件就先清进度行、立刻 `buf.emit(verbose)`、再重绘进度；`.md` 串行循环同样即时输出。用一个与 `results` 同索引的 `streamed: Vec<bool>` 标记已即时输出的文件，最后统一回放时跳过它们，保证每条诊断只输出一次（既不丢也不重复），汇总与非零退出码语义不变。代价：`--stream` 下输出变成完成顺序，不再保证与 `-j 1` 逐字节一致（不带该 flag 时保证不变）。回归 `check_parallel.rs` 新增 3 例：单 worker 流式与非流式逐字节一致且各诊断恰好一次、并行流式诊断不重复且汇总在末尾一次、`.md` 混用不重复。USAGE、教程 20/22 同步。

49. **DSL `ui` 专属错误码拆分（`LX0346`–`LX0352`）**：此前 `ui` 转换器与配置 `base = "xml"` 的所有展开失败共用一个 `LX0365`，编辑器无法按原因分流。按 lxui 稿 §5.10 的编号（不新开码段）拆出六类：`LX0346` 未知属性（函数/`Type::new` 未知形参、struct 字面量未知字段、配置 `[[dsl.node]]` 的 `render` 目标同口径）、`LX0347` 属性值映射不到枚举变体（变体名不存在 / 带载荷变体需 `${expr}`）、`LX0348` 未知 `on_*` 事件属性（普通未知属性仍 `LX0346`）、`LX0349` 子节点无法按父 `children: Vec<T>` 收拢（返回类型 ≠ `T`、`children` 非 `Vec<T>`、缺类型标注）、`LX0351` 属性值形态与声明类型不匹配（整数/浮点/`bool` 字面量解析失败、必须用 `${expr}`、字面量映射不到类型、无值布尔属性目标不是 `bool`/`Option<bool>`、回调值不是合法函数名、数值属性与文本插值拼接）、`LX0352` `&mut str` 属性的绑定目标不是变量/字段路径（实测新增：字面量文本原先落到 `&mut "..."` 交 sema 报借用错，现在展开期直接报）。`LX0350`（列表插值缺 key，W 级）/`LX0353`（`Theme` 查不到 `class`）留给 lxui 运行时；`LX0354` 不占用（`ui` 单冒号标签与 DOCTYPE 仍 `LX0364`）；`LX0355`–`LX0359` 未分配。仍报 `LX0365` 的是找不到符号、节点未登记、`attrs` 白名单外、重复属性、`content` 双来源、无 `children` 形参、spread 重复/目标不支持、struct 缺无法补常量的字段、多纯 spread 根无锚、空片段、str fragment 空段与 `render` 无返回类型。实现上给 `UiCtx` 加 `err_at(code, …)`，`err()` 仍发 `LX0365`。回归：`ui_dsl.rs` 新增 `ui_dsl_dedicated_codes`（5 例：未知 `on_*`、struct 未知字段、`&mut str` 字面量、子节点类型、`children` 非 `Vec`）并把既有断言改到新码、多错误收集用例改判码集合；`dsl_config.rs` 37 例同步（子类型不匹配用例更名 `…_lx0349_…`）。文档：设计稿新增 §8.2.1 对照表并同步 §11.1/§11.3/§11.4 与剩余缺口，lxui 稿 §5.10 补落地状态，教程 §5.11/§5.13、附录新增 `LX0346`–`LX0352`、参考手册重生成（160 码）。

50. **文档代码块检查提速：`.md` 接入结果缓存 + 文档门禁改走 release 编译器**：`lx check docs/tutorial/*.md docs/design/*.md` 原先把每个 lx 块当独立编译单元——`format!("{块}{core_prelude()}")` 后从头 lex/parse/sema，74 个 md、358 个块各重跑一遍 6203 行 `core` 前端（release 下每块约 0.16 s，语义分析占九成），块之间零复用；而 `check_file` 在 `is_markdown` 分支直接 return，连已有的 `CheckCache` 都绕过了（`LX_CHECK_CACHE_STATS=1` 恒为 `0 hit, 0 miss`）。两处修：**① 文档块进缓存**——`CheckCache::key` 加 `extra` 槽，`.md` 分支用「路径 + 文档原文 + 生效的 `lx.dsl.toml` 路径与原文 + `dump`/`syntax_only`/`verify`/颜色 + 二进制指纹 + `CC`」作键（`--verify-output` 会用 `CC` 编译示例，换 cc 不能互相顶替），命中直接回放 `CheckBuf`（含 `is_md` 与 Blocks 统计），失败结果同样缓存并保持非零退出码；**② CI 文档/示例门禁改 release**——新增 `cargo build --release --locked -p lx` 步骤，`check --verify-output`、`reference --check`、示例冒烟都改 `cargo run --release`。实测（74 md / 358 块 / 152 跳过）：`check` 47.7 s → 15.1 s（release），`--verify-output` 169.3 s → 49.6 s；改完后同一份文档重查 release 下 0.02 s（74 命中）、debug 下 0.09 s。测试 `crates/lx/tests/check_cache.rs` 新增 4 例（命中与 `--no-cache` 输出逐字节一致且汇总仍是 Blocks 口径、失败回放保退出码、键覆盖 `lx.dsl.toml` 变更、`--verify-output` 与只检查是两把键）；教程 §20/§24、`--no-cache` 帮助文案、`.agents/TASKS.md` 与 22.reference 同步。

51. **文档块只拼用得到的 core：基础层快路径 + 缺名回退全量**：50 条把 `.md` 接进了结果缓存，但每个块仍要吞下全部 6203 行 `core`——而 `core/json.lx`(1974) + `core/http.lx`(989) + `core/http_async.lx`(616) + `core/net.lx`(481) + `core/http2.lx`(470) 合计 4530 行（占 73%）文档示例基本不用。`module.rs` 加分层表：`CORE_BASE`（`str`/`vec`/`ord`/`char`/`map`/`set`/`ffi`，1644 行）、`CORE_JSON`（`json`/`xml`）、`CORE_NET`（`net`/`http`/`http_async`/`http2`）；`core_prelude_base()` 只拼基础层，`docmd::check_block` 先按基础层查。**兜底**（这一步是方案能成立的前提）：漏拼的模块会让 prelude 自身报 `LX0206`/`LX0207`/`LX0249`，而 `docmd` 把这三个码当「依赖上文块」降级成跳过——漏拼不会红，只会**静默少查**（实测只拼 `str,vec` 时 320 个本来通过的块全变跳过）。所以快路径命中这三个码时先抽诊断里反引号内的缺失名字，名字在 core 声明表里（`core_prelude()` 一次性 lex，收集 `fn`/`struct`/`enum`/`trait`/`mod` 后面的标识符）说明是我们少拼了模块 → 用全量 prelude 重查该块、以全量结论为准；不在表里才是真的跨块依赖，照旧跳过。逃生开关 `LX_DOC_FULL_PRELUDE=1` 全量跑（与优化前行为一致）。实测（release、`--no-cache`、75 md / 510 块 / 358 通过 / 152 跳过）：`check docs` 15.1 s → **3.3 s**，`--verify-output` 49.6 s → **37.8 s**（其余是 206 个可运行块的 `cc`）；两种模式的 `--verbose` 输出逐字节一致。测试 `crates/lx/tests/doc_core_subset.rs` 新增 3 例：基础层闭包（扫基础层文件里 `core::x::` 引用、且 `core/` 下每个模块都必须挂在某一层）、快路径与 `LX_DOC_FULL_PRELUDE=1` 输出与退出码逐字节一致、用到 `core::json` 的块必须真被检查而不是被当成跨块依赖跳过。教程 §20 同步。
52. **`lx check` 语义分析逐阶段插桩（`LX_SEMA_PROFILE=1`）——prelude 复用的可行性取证**：`run()` 的 18 个阶段逐个计时、跑完再打印全局表规模，`LX_SEMA_PROFILE=1` 时走 stderr；开关是 `OnceLock<bool>`，关掉时只有一次原子读，`check docs` 计时不变（3.7 s vs 3.4 s，同一噪声区间）。实测（release、`--no-cache`、单块 md）：全量 prelude 6203 行的 sema 共 **132.8 ms**——`bodies` 66.5（50%）、`declare`+`collect_module_uses`+`signatures` 24.2（18%）、全表后置扫描 41.7（31%：`check_trait_assoc_bounds` 8.4 / `check_derive_eq_impls` 7.9 / `check_ord_impls` 7.3 / `check_consts` 7.2 / `check_derive_hash_impls` 6.1 / `resolve_borrows` 4.8），`install_builtin_types`/`lower_aliases`/`drop_analysis`/`infer_globals`/`check_dyn_traits`/`suspend_analysis` 合计 0.4；基础层 1644 行对应 19.0 ms、`bodies` 7.2。表规模 `fns=116` `methods=198` `structs=14` `enums=6` `traits=5` `pub_keys=68` `drop_infos=14`，约 420 项。结论：这 132.8 ms 在「prelude 只检查一次 + 每块 fork」下几乎全省，单块落 1 ms 量级，`check docs` 3.3 s → 0.4–0.6 s 的预估成立；设计稿《流星语言文档块检查prelude复用设计-v1》§1.1 记录数据、§7 标 S0 完成并 GO 进 S1。
53. **文档块检查 prelude 复用：全量 core 只 sema 一次、块级 clone 基线**：条目 51 之后每块仍各自重做一遍 6203 行 `core` 的前端与 sema（S0 实测单块 0.14 s，其中 `bodies` 66.5 ms、后置全表扫描 41.7 ms、声明/签名 24.2 ms）；现在 `sema` 新增 `pub(crate) PreludeEnv`（`Mutex<Checker>` 包住检查完的基线）与 `check_after(env, prog)`（锁内 clone 基线 + `reset_program_state` 复位约 52 个每程序态字段 + 跑 `run`），`Checker::new` 改走 `thaw(empty_env(), prog)` 保持单一初始化源；后置阶段按基线键集过滤——`check_rawbuf_unsafe_share` 跳过 `base_keys`、`check_trait_supertrait_impls` 只取 `trait_impl_sites[base_trait_impl_sites..]`、`drop_analysis` 以基线 needs_release 键为种子并跳过基线键、`suspend_analysis` 把闭包结果存进 `suspending` 随基线继承；`reset_program_state` 先摘掉根级软内建 `Option`/`Result`/`Timeout`（块重定义 `enum Option<T>` 不再撞 `LX0231`，`install_builtin_types` 再补缺）。`docmd`：`prelude_env()` 进程级一次（`core_prelude()` → lex → parse → `PreludeEnv::build`，失败告警并回退子集路径）、`attempt_block_reuse` 只 lex/parse 块源码再 `check_after` + `lint::audit`，块含 `mod core` 回退旧路径；块数阈值 `PRELUDE_REUSE_MIN_BLOCKS=8`，`main.rs check()` 汇总所有待查 md 的 `count_checkable_blocks` 调 `configure_prelude_reuse`；开关优先级 `LX_DOC_FULL_PRELUDE=1` > `LX_DOC_PRELUDE_REUSE=1/0` > 阈值默认。实测（release、`--no-cache`）：`check docs` 3.3 s → **0.77–0.87 s**（全量拼接 17–19 s），块级 sema 0.31–0.43 ms（原 136 ms）。对拍：仓库 85 个 md / 516 块在复用、分层子集、全量拼接三模式下 `--verbose` 输出与退出码逐字节一致，`-j 1`/`--stream` 一致，边界夹具（语法错误、`should-fail`、`mod core`、重定义 `Option`）一致；`tests/doc_core_subset.rs` 新增 2 例（共 5 例全绿）。设计稿新增 §10 实施记录，教程 §20 同步。
54. **`.lx` 检查也复用 prelude 基线 + 检查缓存失效粒度收窄**：条目 53 只让 `.md` 的块复用基线，`.lx` 仍每个文件把 6203 行 `core` 拼进程序从头 lex/parse/sema（占冷检查约 89% CPU）。两处改：**① 基线设施从 `docmd` 抬到新模块 `prelude.rs`，`.lx` 一起用**——进程级 `PreludeEnv` + 阈值 `MIN_UNITS=8`（「md 可查块数 + 非 `core/*.lx` 的 `.lx` 文件数」合计，只查一两个文件时不为建基线付 0.14 s），`module.rs` 拆出 `reject_core_names`/`expand_file_with_opts` 并新增 `expand_file_without_core`（跳过 `inject_core`）与 `expand_core_only`（生成与拼接路径逐字同构的 core 段，供基线使用），`check_file` 按 `dump || syntax_only || core 源` 回落旧路径、否则 `expand_file_without_core` + `sema::check_after`；`docmd` 删掉本地复用设施改用 `crate::prelude::*`，`mod core` 块与基线失败仍回退分层子集。踩坑：`--verbose` 记号数与拼接路径差 12，成因是 `emit` 比旧的 `core_prelude()` 每模块多一行 `// # @core/x.lx` 注释（lexer 为换行产 `Newline`，13 模块 +13、开头多一个 `\n` 再 −1），改用 `expand_core_only()` 后仍差 +1——各 lex 一次各带 1 个 `Tok::Eof`，`core_token_count()` 过滤 `Eof` 才对齐。**② 缓存指纹从「整份 exe 字节」改为「版本 + `CACHE_RULES_VERSION` + `src/` 除 `main.rs` 的源码哈希 + 内嵌 core 内容哈希」**——新增 `crates/lx/build.rs` 在编译期算 `src/**/*.rs`（排除 `main.rs`）的 FNV-1a 哈希写进 `LX_FRONTEND_HASH`，`main.rs` 的 `lx_binary_fingerprint()` 改名 `compiler_fingerprint()` 并换组成，`LX_CHECK_CACHE_STRICT=1` 退回严格指纹（exe 路径 + 整份字节）作保险阀；排除 `main.rs` 的代价是「只改 main.rs 里影响结论的东西（诊断文案、过滤、汇总）」不会自动失效，靠 `CACHE_RULES_VERSION` 手工 +1 兜底（常量旁写明规则）。实测（`--no-cache`，debug）：`check docs examples core tests`（508 文件 / 510 块）**107.98 s → 4.85 s**、`check --verbose examples`（241 文件）**31.36 s → 1.07 s**；release 同口径 **31.18 s → 1.89 s**、`check examples` 8.74 s → 0.44 s，单文件（低于阈值）0.16 s → 0.17 s 不变。对拍：examples / tests / `docs examples core tests` 全量 `--verbose` 输出与退出码与 `LX_FULL_PRELUDE=1` 逐字节一致，`-j 1`/`--stream`（排序后）/`--dump-ast`/`--syntax-only` 一致，`mod core;` 两模式同为 rc=1，`impl str` 覆盖与内联 `mod core` 两个关键语义点单独对拍一致；缓存实验：只改 `main.rs` 重建仍 36 hit、改 `sema.rs` 变 36 miss。新增 `crates/lx/tests/lx_prelude_reuse.rs` 4 例（12 夹具逐字节对拍 / 单文件 / dump / `mod core` 拒绝）；设计稿新增《流星语言检查prelude复用推广到-lx-设计-v1》，教程 §20 同步。

## 语法要点（与实现一致）

- 语句以换行分隔，`;` 可选；块值 = 最后一条不带 `;` 的表达式语句，因此函数末尾的 `counter()` 需要写 `counter();` 才是 `()`。
- 二元运算符必须与左操作数同一行，跨行表达式要加括号。
- 闭包只有一种写法：`(args) => expr` 或 `(args) => { ... }`，无参写作 `() => ...`；参数类型可省，但只在有 `fn(...)` 期望类型时才能推断。
- 类型后缀糖：`T?` 等价 `Option<T>`（`fn head(s: str): str?`），解析期直接归一成同一个 Option 类型，`match`/`?` 传播/安全方法照用；`?` 贴紧左侧最近的类型（`&T?` 是 `&Option<T>`、`fn(): T?` 是返回 Option 的函数，可选借用/函数写 `(&T)?`/`(fn(): T)?`），不能写 `T??`（两层写 `Option<Option<T>>`）。
- `pub(all)`：把 `struct` 的全部字段 / `enum` 全部变体的具名字段展开成 `pub`（解析期糖，等价于逐字段写 `pub`；字段可见性 v0 尚未强制，当前影响 `lx doc` 展示的签名）。只能用在 `struct` / `enum` 前，`pub(crate)` 等其它 `pub(...)` 形态报 `LX0297`。
- `#[derive(Eq, Ord, Display, Hash, Json)]`：写在 `struct` / `enum` 前，声明期展开成等价的 `impl`。`Json` 生成 `to_json` / `from_json` / `from_json_at`（见 JSON 段与教程 8.17.5）；`Display` 生成 `to_string`（默认格式 `Point { x: 1, y: a }`、`Event::Num(3)`、`Event::Move { dx: 4, dy: 5 }`，零字段不带括号）；`Eq` 生成逐字段 `eq`（字段限标量或已实现 `Eq`/`Ord` 的具名类型，否则 `LX0244`）；`Ord` 生成空体 `impl Ord for T {}`（仅 `struct`，按字段声明顺序比较；用在 `enum` 上报 `LX0249`）；`Hash` 生成 `fn hash(&self, seed: u64): u64`（字段按声明顺序链式混合 `self.y.hash(self.x.hash(seed))`，枚举把变体序号混进 seed；字段限标量或已实现 `Hash` 的具名类型，否则 `LX0315`）。v1 只支持非泛型、具名字段的 `struct`/`enum`（泛型或元组结构体 `LX0311`）；未知/重复/空列表/缺括号 `LX0310`，放错位置 `LX0281`。
- 函数类型别名：`type EventCb = fn(i32): bool`，纯书写别名，参数/返回/字段/`let` 标注等类型位置直接按等价 `fn(...)` 处理（不参与方法登记，不能 `impl`）。目前只支持函数类型（`type N = i32` 报 `LX0298`），不接受类型实参（`LX0238`），循环引用报 `LX0299`；`pub type` 可跨模块引用（未标 `pub` 报 `LX0277`）。`type` 是上下文关键字，仍可作标识符（`let type = …`）。
- `errdefer <调用>`：只在错误退出路径（`?` 早退与 `panic` 展开）执行的清理；正常块尾、`return`、`break`、`continue` 只跑 `defer`。同层先逆序发 `defer` 再逆序发 `errdefer`，然后才释放局部量；`?` 早退先构造错误值（托管值挂 GC 根）再清理。顶层写 `errdefer` 报 `LX0307`；返回类型不是 `Result`/`Option` 且块内没有 `?` 时告警 `W0122`（只告警不阻断）。
- `fn mut(...)` 表示会修改捕获环境的闭包类型（标记在 `fn` 之后）。**`fn` 可协变成 `fn mut`**：形参写 `mut f: fn mut(...)` 时普通闭包也传得进去；反向不行（`fn mut` 是 Unique，当 `fn` 传会把同一份捕获环境变成两个可变别名）。
- 反引号模板 `` `hello ${name}` `` 支持 `${表达式}` 插值，模板内可用 `\`` 和 `\${` 转义反引号与插值起始符；模板可跨行。
- `d` 模板写作 `d\`...\``，`d` 必须紧贴反引号；parser 在编译期去掉开头/结尾换行和公共前导缩进，纯字面量折叠为常量，插值表达式结果不参与 dedent。
- 字符串范围切片写成 `s[lo..hi]` / `s[..hi]` / `s[lo..]` / `s[lo..=hi]`，按字节下标并做越界检查；`&s[lo..hi]` 也等价于 `str` 切片。`s[i]` 返回第 `i` 个字节的 `u8`（要字符用 `s.chars()[i]`），只读。
- `str` 方法：`.len()`（字节数，`usize`）、`.is_empty()`，以及 `trim`/`trim_start`/`trim_end`（按 Unicode `White_Space` 去空白，返回视图）、`to_upper`/`to_lower`（Unicode 简单大小写映射）、`starts_with`/`ends_with`/`contains`（返回 `bool`）、`index_of`/`rindex_of`（返回 `i64`，未命中 `-1`）、`count`（非重叠计数，`usize`）、`replace(from, to)`、`repeat(n)`、`split_whitespace()`、`split_once(sep)`/`rsplit_once(sep)`（返回 `Option<(str, str)>`，首次/末次一刀）、`splitn(n, sep)`（最多 n 段）、`trim_matches(f)`/`trim_start_matches(f)`/`trim_end_matches(f)`（按谓词修剪）、`strip_prefix(p)`/`strip_suffix(p)`（返回 `Option<str>`）、`is_ascii()`、`chars()`（`Vec<char>`）、`len_chars()`（码点数）、`to_bytes()`（`Vec<u8>`）、`str::from_chars(v)`（`Vec<char>` → `str`）、`ascii_case_eq(other)`。`char` 另有 `is_ascii_digit()`/`is_ascii_alphabetic()`/`to_ascii_upper()`/`to_ascii_lower()`/`to_digit(radix)`（见上节 core），以及 `to_uppercase()`/`to_lowercase()`/`is_uppercase()`/`is_lowercase()`/`is_whitespace()`（Unicode 口径）。查找类方法按字节，可链式调用；其中 28 个已由 `core/str.lx` 实现（`repeat` 有意留在内建层，见 core 里的注释）（见上节）。
- 哈希容器：`let mut m: Map<i32, str> = Map::new()`、`m.insert(k, v)`、`m.get_or(k, default)`、`m.contains_key(k)`、`m.remove(k)`、`m.len()`/`is_empty()`/`clear()`；`let mut s: Set<T> = Set::new()`、`s.insert(x)`/`s.contains(x)`/`s.remove(x)`/`s.len()`/`is_empty()`/`clear()`。键须为整数/`char`/`bool`/`str`/浮点，或满足 Copy + Eq + Hash 的 `copy struct`/`enum`（见教程 §8.9.1）；v1 不支持迭代与 `get()->Option`。
- 模块：`mod NAME { … }` 文件内分组（可嵌套）；跨文件不写任何声明，`geo/poly.lx` 就是 `@geo::poly`，`use @geo::poly::tri_area;` 或 `@geo::poly::tri_area(...)` 会自动把文件读进来，只跑入口文件即可。`@` = 包根，`self::`/`super::` = 模块相对；裸名字只在本模块与祖先模块可见，别的模块要么带路径要么 `use`，跨模块重名合法；可见性强制（没写 `pub` 只能本模块及子模块用，`LX0277`）；`use @a::f as g;` 给名字起别名；依赖写在包根 `lx.toml` 的 `[deps]`，别名即引用首段（`json::parse`），依赖根模块文件默认是 `lib.lx`（依赖可用 `[lib] path` 改名）、内部 `@` 指它自己的包根。
- `<<`/`>>` 在词法层是两个 `Lt`/`Gt`，语法层按相邻性合并，`Vec<Vec<i32>>` 与 `a >> b` 都能解析。
- 结构体字面量不能出现在 `if`/`while`/`match` 条件位置（需加括号）。
- 结构体函数式更新：`Style { size: 20, ..base }`，`..base` 写在字段列表**末尾**，把 `base` 里没显式给出的字段逐个搬出来（`..` 之后不得再有字段，否则 `LX1001`）。搬移语义与字段级移动检查一致：`base` 是 Move 类型时被部分移动、之后不能整体再用（`LX0201`），`copy` 类型等价于复制；`base` 类型必须是目标结构体（`LX0222`）；有 `..` 时不再要求写全字段；枚举变体（`E::V { .. }`）不支持（`LX0226`）。
- `&self` 方法里 `match self { Shape::Circle(_, r) => … }` 会自动解引用；从借用里绑定的字段只能读。
- `match` 臂里可以省掉枚举名，直接写变体：`match k { Row => …, Text(s) => … }`，枚举由**被匹配值的类型**给出
  （纯类型驱动，不做「全局变体名唯一匹配」那类猜测）；首字母大写才当变体，小写与 `_` 开头仍是绑定；
  短写与全名可混用；被匹配值不是枚举、或该枚举没有这个变体报 `LX0209`；构造位置（`Kind::Row`、`f(Kind::Text("x"))`）仍要全名。
- `match` 的被匹配值可以是枚举、元组、结构体、标量，以及数组 / 切片 / `Vec`（模式里 `..` 可在任意位置）；结构体模式 `P { x, y: 0, .. }` 按字段名匹配，枚举具名字段变体 `Color::Rgb { r, .. }` 同理；`let` 也能用结构体/元组模式解构；`A | B` 可把多个模式并进同一条分支，绑定同组名字时分支体共用（`Circle(r) | Square(r)`，含守卫）。

## 已落地的主线

- **模块系统 v2（C13–C16）**：全路径符号键、C 符号 mangle、跨模块同名、`@m::T`/`@m::Color::Red`、`pub` 强制、`use ... as`、`lx.toml [deps]`、多层依赖（传递依赖键带声明者前缀，间接依赖不可直引 `LX0290`、成环 `LX0291`）、模块独立编译单元（`lx build --split`）；依赖可写语义化版本要求（`{ path = "../json", version = "^0.3" }`，不满足 `LX0292`），解析结果落 `lx.lock`，`lx build --locked` 只校验（不一致 `LX0293`）；支持 git 仓库依赖（`{ git = "…", rev/branch/tag = "…" }`，镜像缓存 + 按 commit 只读检出，锁定 commit 记入 `lx.lock`，缓存命中后离线/无 git 可重复构建，失败报 `LX0300`）。
- **模式匹配（C17）**：`|` 分支可带绑定（同名即可共用分支体，守卫按备选各判一次，名字不一致 `LX0251`）；数组 / 切片 / `Vec` 模式里 `..` 可在任意位置（`[.., last]`、`[a, .., z]`），第二个 `..` 报 `LX1010`。
- **工具链**：`lx new <目录>` 生成可执行包（`lx.toml` + `main.lx`），`--lib` 生成库包（`lib.lx`）；`lx test` 收集 `#[test]` 逐个进程跑（默认并行）；`lx doc` 把 `///` 注释整理成 Markdown 手册（`lx doc examples` 直接出 780 行）。
- **`RawBuf<T>` 无托管数据块（《流星语言 f32 与无托管数据块设计 v1》阶段 B）**：编译期内建泛型 `RawBuf<T>`（唯一所有权 Unique，元素限标量 Copy，其它 `LX0390`/实参个数不符 `LX0392`），C 布局 `{ T *data; int64_t len; int64_t cap; }`，64 字节对齐 malloc/free、不经 GC 扫描/搬动；构造 `with_capacity`/`zeroed`/`filled`/`from_slice`，方法 `len`/`is_empty`/`capacity`/`clear`/`reserve`/`resize`/`push`/`pop`/`free`/`fill`/`copy_from_slice`/`copy_within`/`as_slice`/`as_mut_slice`/`to_vec`，下标读写与 `&b[..]`/`&b[lo..hi]`/`&mut b[..]`/`&mut b[lo..hi]` 切片；move 后使用 `LX0201`、借用期间扩容 `LX0217`；进入 `Vec`/`Map`/`Set`/`Box`/迭代器、闭包捕获或 `unsafe share` 类型报 `LX0391`；局部量/形参/struct 字段/`Option`/`Result`/`match` 绑定在作用域退出、提前 `return` 与 panic 展开时确定性释放，`free()` 幂等；`LX_RAW_STATS=1` 输出 allocs/frees/live。阶段 C 已补齐 FFI 互通：`#[ffi(borrow)]` 的 `RawBuf<T>` 形参展开为 `(T *data, int64_t len)`、不移动不 `lx_gc_keep`，`&[T]`/`&mut [T]` 切片借用可用，`LX0393` 覆盖所有 FFI 越界（缺 `borrow`/`owned`/返回/struct/回调/函数指针/变参），`borrow` 实参 move 分析按只读处理不误漏释放，`LX_RAW_STATS` 多线程原子计数；`RawBuf` 不进 `spawn`/`spawn_thread`/`unsafe share`（`LX0391` + `E0502`/`E0503`）。已知边界：`split_at_mut` 未实现、运行期边界 panic 直接 `exit(1)`、C 侧保存裸指针契约靠文档。示例 `examples/memory/rawbuf.lx` 与 `examples/ffi/ffi_rawbuf_borrow.lx`，回归 `tests/core/rawbuf.lx` + `crates/lx/tests/rawbuf.rs`（13 例）+ `crates/lx/tests/rawbuf_ffi.rs`（7 例），教程 §17.17 与 23.2、附录与 `22.reference.md` 同步。

- **稳定帧零分配观测（《流星语言 f32 与无托管数据块设计 v1》阶段 D 语言/运行库侧，P8=B）**：`LX_ALLOC_STATS=1` 开启运行期分配计数（未开启/其它值关闭，默认仅惰性开关判断、无原子累加）；`lx_gc_alloc` 每次逻辑分配、`lx_rawbuf_alloc` 每次实际分配、运行库内部 `malloc`/`calloc`/`realloc`（宏旁路）均计数，`lx_gc_alloc`/`lx_rawbuf_alloc` 底层取内存不重复计数；内建 `alloc_count(): i64`（未开启返回 `-1`，开启时原子计数可跨线程观察）；稳定帧 `RawBuf` 复用容量前后差 0。示例 `examples/memory/alloc_stats.lx`，回归 `tests/core/alloc_stats.lx` + `crates/lx/tests/zero_alloc.rs`（6 例），教程 §18.7.2、附录/`22.reference.md` 与环境变量表同步；lxui 侧 bench/C 内核/池化/事件循环待 lxui 仓库。

- **lxui 渲染核心首批（`packages/lxui/`，设计稿《流星语言 lxui 设计 v1》阶段 1 起步）**：按 P9=A 以单包普通 lx 包落库（不塞 `core/`，后续可整目录独立成仓）；含 `geom`/`color`/`bitmap`（预乘 RGBA8、source-over、合成、`changed_rect`）/`path`/`raster`（抗锯齿矩形、圆角矩形、圆、圆头线、非零环绕路径填充）/`png`（纯 lx RGBA8 编码：CRC32/Adler32/stored DEFLATE）；示例 `examples/png_demo` 离屏渲染 160×120 帧并写 PNG（示例用本地 `[[ffi]]` C shim 写二进制文件，库本身保持纯 lx），回归 `crates/lx/tests/lxui.rs`。尚未做：文本栈、平台层、框架/widget。

- **lxui 阶段 1 对拍基线（`packages/lxui/tools/parity/`）**：与 cpui-render 同图逐像素对拍落地。`scene.rs` 用 cpui-render 原样重画 `png_demo` 的 160×120 场景（矩形、半透明叠加、圆角矩形、圆、圆头线段、三角形路径、半透明合成块），`check.py` 按 ±1px 边界容差校验（尺寸一致、参考帧 3×3 纯色非边界像素逐字节一致、边界差异 ≤2% 且最大通道差 ≤32），`parity.sh` 一键跑 lxui 示例 + 参考渲染 + 比较。基线：19200 像素中 249 差异（1.30%）、最大通道差 22、非边界差异 0；差异仅在四处抗锯齿边缘，内部与纯色/半透明/合成块逐字节一致。设计稿 §4.2 文件表与 §10 验收口径同步。
- **lxui 阶段 3 框架骨架第一批（`packages/lxui/`）**：新增 `style.lx`（`Style` 链式布局/外观配置、`Sizing`/`Direction`/`Align`/`BorderStyle`/`Edges`/`Corners`/`Shadow`/`Border`/`Gradient`/`Inset` 与 `dup`/`gaps`/`main_gap`/`grid_cols`/`grid`/`item`/`focus_ring`/`dimmed`）、`theme.lx`（`Theme` 亮/暗色板与尺寸）、`id.lx`（`Id` 稳定派生，FxHash 对齐 cpui）、`widget.lx`（`Content`/`Widget` 值树）、`layout.lx`（`LayoutTree` 与 flex/stack/grid 求解：fit/grow/place、wrap/span、绝对定位 inset、`layout_widget`）。示例 `examples/framework_demo` 输出布局矩形/Id/像素校验，回归 `crates/lx/tests/lxui.rs` 新增 1 例。尚未做：布局 float/pin/scroll/PairLayout、文本栈、平台层与 108 widget 全量。设计稿 §4.2 文件表同步。
- **lxui 阶段 3 布局求解收尾（`packages/lxui/`）**：在 `style.lx` 增加 `Place`/`Side`/`Pin`/`PairLayout`，在 `widget.lx` 增加 `float`/`pin`/`pinned`/`line_break`/`pair_list`/`pair_row`/`wrap_leaf`/`baseline`/`scroll`/`scroll_both`/`pan`/`yields`，在 `layout.lx` 对齐 cpui 补齐双栏列表（共享标签列宽、按比例分栏与 min/max 回退堆叠）、浮层定位（Below/Anchored/At/Center/Fill/Edge + `float_room`）、`Pin` 角标、滚动偏移与按块平移（`layout_widget_scaled`）、基线对齐、`breaks` 行首换行与可收缩文本叶。`examples/framework_demo` 追加 10 行布局输出校验，`crates/lx/tests/lxui.rs` 断言同步；设计稿 §4.2 与 `packages/lxui/lib.lx` 文档同步。尚未做：文本栈、平台层与 108 widget 全量。
- **lxui 阶段 3 交互骨架（`packages/lxui/`）**：新增 `event.lx`（`Event`/`Key`/`MouseButton` 事件模型与跨帧 `InputState`：指针、按键位图、hover 链、焦点、连击计数、滚轮/键盘边沿）、`response.lx`（对齐 cpui `Response` 的 18 个结果方法 + `mark_changed`）、`dispatch.lx`（`LayoutTree::hit_test` 命中测试、`dispatch` 帧内派发：`on_*` 一次性回调、点击/Enter 取焦与失焦沿、Tab 焦点循环、滚轮冒泡、`run_stable` 稳定帧重建 P13=A 上限 8 轮、`find_response` 按 Id 查询）；`widget.lx` 补 `focusable`/`closable` 与 `on_click`/`on_dblclick`/`on_secondary_click`/`on_middle_click`/`on_press`/`on_release`/`on_hover`/`on_leave`/`on_focus`/`on_blur`/`on_wheel`/`on_key`/`on_char`/`on_submit`/`on_paste`/`on_close` 构建方法。`examples/framework_demo` 追加 8 行交互输出校验，`crates/lx/tests/lxui.rs` 断言同步；设计稿 §4.2 与 `packages/lxui/lib.lx` 文档同步。尚未做：文本栈、平台层与 108 widget 全量。
- **lxui 阶段 2 第一批：字素簇分割（`packages/lxui/text.lx`）**：新增 `graphemes(str): Vec<str>` / `grapheme_count(str): usize`，纯 lx 按 UAX #29 扩展字素簇规则子集切分（GB3/4/5、GB6–8 韩文、GB9/9a/9b、GB11 emoji ZWJ、GB12/13 区域指示符），不动 core 的码点级口径（《Unicode 字符串设计 v1》§4.6 的「字形簇走第三方库」由 lxui 包承担）。属性表为子集（常见组合标记块 + 变体选择符 + emoji 修饰子 + 主流 emoji 块），非完整 ~1400 条，边界写进模块注释；踩坑：`is_control` 曾误纳 U+200D（ZWJ）致 emoji 序列被 GB5 拆散，已排除。示例 `examples/text_demo`（逐簇打印码点数，全 ASCII），回归 `crates/lx/tests/lxui.rs` 新增 1 例（29 行输出断言）；设计稿新增 §7.1 落地记录、`packages/lxui/lib.lx` 文档同步。阶段 2 剩余：字形 shaping（FFI HarfBuzz）、行排版、bidi 仍未做。
- **lxui 阶段 2 第二批：bidi 双向文本（`packages/lxui/bidi.lx`）**：新增 `bidi_reorder(cps, base_level): Vec<i64>`（视觉顺序码点下标）、`bidi_levels(cps, base_level): Vec<i32>`（resolved level，X9 移除为 -1）、`bidi_str(s, base_level): str`。纯 lx 实现 UAX #9（Rev 52 / Unicode 18.0）：X1–X10 显式格式（LRE/RLE/LRO/RLO/PDF + LRI/RLI/FSI/PDI）、W1–W7、BD16+N0 括号对、N1/N2、I1/I2、L1/L2；方向属性表为区间表，覆盖 19 个 Bidi_Class 常用区间，无归属按 ON、字母列明确 L 区间，不动 core。边界：auto 方向（P2/P3）不做（base_level 显式传）、ES/ET/CS 按 W6 归 ON、深层嵌套 isolate（官方 12 例）与 3 层以上嵌套括号不覆盖。对拍锚点取自 Unicode 官方 `BidiCharacterTest.txt`（18.0）：7 类锚点逐行断言 + 随机 300 例过 298。踩坑三处：默认 class 必须从 ON 起（曾默认 L 把 U+2680 骰子符号误判、base=1 下 level 错升）、`200B–200D` 属 BN 需移除、`&mut struct` 的 Vec 字段先写后跨循环读会触发 lx 借用误判（合并循环规避）。示例 `examples/bidi_demo`（全 ASCII），回归 `crates/lx/tests/lxui.rs` 新增 1 例（15 行输出断言）；设计稿 §7.2、`packages/lxui/lib.lx` 同步。阶段 2 剩余：字形 shaping（FFI HarfBuzz）、行排版。
- **lxui 阶段 5 第一批：布局组 widget 构造函数（`packages/lxui/widget.lx`）**：新增布局组 17 标签中的 16 个构造函数（`container` 已存在保留）：`row`/`column`/`flow`/`grid`/`grid_cols`/`stack`/`card`/`scroll`/`overlay`/`resizable`/`available_width`/`segmented`/`steps`/`breadcrumb`/`separator`/`spacer`。容器类带 `gap`/`p`/`children`（或 `cols`/`children`），特殊类带特定属性；形参表按 DSL 稿 §5.4 命名规则，命名参数 + 默认值由阶段 4 DSL 展开器承担。差异在 Style（`row()`/`column()`/`stack()`/`grid_cols()`/`flex_wrap()`/`rounded()`/`shadow()`/`absolute()`/`w_fill()`）与 Content（Box/Rule）。踩坑：`scroll` 与阶段 3 链式方法同名冲突（lx 不支持重载），容器构造函数用 `scroll`、链式方法改名 `scroll_to`（framework_demo 同步改）；`flex_wrap` 是实例方法非关联函数（`Style::row().flex_wrap()`）。`resizable`/`available_width`/`segmented`/`steps`/`breadcrumb` 为简化实现（容器类 + 特定 Style 配置），后续按 cpui 语义细化。示例 `examples/widget_demo`（全 ASCII：direction/gap/wrap/columns/both_axes），回归 `crates/lx/tests/lxui.rs` 新增 1 例（17 行断言）；设计稿 §7.3、`packages/lxui/lib.lx` 同步。阶段 5 剩余：文本 14 / 输入 25 / 浮层 17 / 数据 8 / 自绘 3；阶段 4 DSL 内置映射待命名参数 + 默认值落地。
- **lxui 阶段 5 第二批：文本与展示组 widget 构造函数（`packages/lxui/widget.lx`）**：新增文本与展示组 14 标签中的 12 个构造函数（`text`/`image` 已存在保留）：`heading`/`title`（大字号 + `w_fill` + `wrap`）/`icon`/`avatar`（图像占位，avatar 圆形裁剪）/`badge`（小号 + `bg` + 圆角）/`alert`（按 level "info"/"warning"/"error" 映射背景色）/`kbd`（键帽风格）/`skeleton`/`spinner`（尺寸占位）/`progress`（按 value/max 比例生成 Rule 厚度）/`empty`（弱化色）。差异在 Content（Text/Image/Drawing/Rule）与 Style（`w_fill()`/`rounded()`/`bg()`/`p()`）。踩坑：`Color::black()` 需 `use lxui::color::Color`；`Sizing` 与元组不能插模板字符串（demo 用 match 打印）；Content 枚举字段须 match 提取（无 `intrinsic_size_text` 之类方法）。`rich-text` 依赖行排版（阶段 2 剩余），本轮不实现。示例 `examples/text_widget_demo`（全 ASCII：内容类型与关键参数），回归 `crates/lx/tests/lxui.rs` 新增 1 例（11 行断言）；设计稿 §7.4、`packages/lxui/lib.lx` 同步。阶段 5 剩余：输入 25 / 浮层 17 / 数据 8 / 自绘 3；阶段 4 DSL 内置映射待命名参数 + 默认值落地。
- **lxui 阶段 5 第三批：输入与控件组 widget 构造函数（`packages/lxui/widget.lx`）**：新增输入与控件组 25 标签中的 23 个构造函数（`check`/`radio`/`switch` 已存在保留）：`button`（按 variant "primary"/"secondary"/"danger" 映射背景色与前景色）/`toggle`（on/off 样式）/`toggle_group`/`checkbox`（复用 Check 变体）/`radio_group`/`slider`/`range_slider`/`color_picker`/`number_input`/`text_input`/`textarea`/`select`/`combobox`/`date_picker`/`date_range_picker`/`calendar`/`time_input`/`tabs`/`sidebar_item`/`collapsible`/`accordion`/`form`/`field`。差异在 Content（Text/Check/Drawing/Box）与 Style（`bg()`/`rounded()`/`h()`/`row()`/`column()`/`gap()`）。踩坑：`Style::row()`/`column()` 是关联函数非实例方法（`Style::default().row()` 报 LX0246，须 `Style::row()`）。示例 `examples/input_widget_demo`（全 ASCII：内容类型与关键参数），回归 `crates/lx/tests/lxui.rs` 新增 1 例（23 行断言）；设计稿 §7.5、`packages/lxui/lib.lx` 同步。阶段 5 剩余：浮层 17 / 数据 8 / 自绘 3；阶段 4 DSL 内置映射待命名参数 + 默认值落地。
- **lxui 阶段 5 第四批：浮层与菜单组 widget 构造函数（`packages/lxui/widget.lx`）**：新增浮层与菜单组 17 标签构造函数：`popover`/`dialog`/`alert_dialog`/`sheet`/`drawer`/`dropdown_menu`/`context_menu`/`menu_bar`/`menu`/`menu_item`/`submenu`/`menu_label`/`menu_separator`/`toast`/`tooltip`/`hover_card`/`floating_panel`。浮层类（popover/dialog/alert_dialog/sheet/drawer/dropdown_menu/context_menu/menu/hover_card/floating_panel）为带阴影背景的容器（Content::Box + children）；菜单项（menu_item/submenu/menu_label）为 label 文本（Content::Text）；menu_separator 为 Rule；toast/tooltip 为文本提示；menu_bar 为水平容器。示例 `examples/overlay_widget_demo`（全 ASCII：内容类型与关键参数），回归 `crates/lx/tests/lxui.rs` 新增 1 例（17 行断言）；设计稿 §7.6、`packages/lxui/lib.lx` 同步。阶段 5 剩余：数据 8 / 自绘 3；阶段 4 DSL 内置映射待命名参数 + 默认值落地。
- **lxui 阶段 5 第五批：数据组 widget 构造函数（`packages/lxui/widget.lx`）**：新增数据组 8 标签构造函数：`list`/`keyed_list`/`table`/`table_column`/`tree`/`tree_item`/`pagination`/`description_list`。均为容器类（Content::Box + children）：list/keyed_list/table/table_column/tree/tree_item/description_list 为垂直容器（`Style::column()`），pagination 为水平容器（`Style::row()`）。`keyed_list` 按 key 复用子节点（key 由上层 Id 派生）；`tree`/`tree_item` 为嵌套容器，层级由 children 表达。示例 `examples/data_widget_demo`（全 ASCII：子节点数与方向），回归 `crates/lx/tests/lxui.rs` 新增 1 例（8 行断言）；设计稿 §7.7、`packages/lxui/lib.lx` 同步。阶段 5 剩余：自绘 3；阶段 4 DSL 内置映射待命名参数 + 默认值落地。
- **lxui 阶段 5 第六批：自定义绘制组 widget 构造函数（`packages/lxui/widget.lx`）**：新增自定义绘制组 3 标签中的 2 个构造函数（`custom` 已存在保留，带 Style 参数）：`canvas`/`painter`（Content::Drawing 尺寸占位，`w`/`h` 固定尺寸）。`custom` 为第三方自定义控件逃生舱（Content::Custom：key + revision + 固有尺寸）。踩坑：`custom` 与现有低级构造函数同名冲突（lx 不支持重载），复用现有的（带 Style 参数），只新增 canvas/painter。示例 `examples/custom_widget_demo`（全 ASCII：内容类型与关键参数），回归 `crates/lx/tests/lxui.rs` 新增 1 例（3 行断言）；设计稿 §7.8、`packages/lxui/lib.lx` 同步。阶段 5 六组全部落地（布局 17 / 文本与展示 14 / 输入与控件 25 / 浮层与菜单 17 / 数据 8 / 自定义绘制 3）；阶段 4 DSL 内置映射待命名参数 + 默认值落地。
- **lxui 阶段 5 验收：gallery 示例（`packages/lxui/examples/gallery/`）**：按设计稿 §10.2 建 gallery 示例，用六组 widget 构造函数搭真实 UI 树（布局 column/row/card/scroll、文本 heading/title/badge/empty、输入 button/toggle/text_input/select/slider、浮层 dialog/menu/toast、数据 list/table/tree、自绘 canvas/painter/custom），`layout_widget` 求解后打印节点数与根矩形。踩坑：lx 无 `vec!` 宏（须 `Vec::new()` + `push`）；`Widget::text` 需 4 参（带 Style）。示例 `examples/gallery`（全 ASCII：节点数与根矩形），回归 `crates/lx/tests/lxui.rs` 新增 1 例（2 行断言：27 节点、根 320x480）；设计稿 §7.9、`packages/lxui/lib.lx` 同步。后续：§10.2 其余九个示例（hello/catalog/list/canvas/icons/theme/windows/overlay/i18n）逐个移植；阶段 0 FFI 地基待落地。
- **lxui 阶段 5 验收：hello 示例（`packages/lxui/examples/hello/`）**：按设计稿 §10.2 建 hello 示例，最小 UI 树——column 根 + heading + text，`layout_widget` 求解后打印节点数与根矩形。示例 `examples/hello`（全 ASCII：节点数与根矩形），回归 `crates/lx/tests/lxui.rs` 新增 1 例（2 行断言：3 节点、根 320x200）；设计稿 §7.10、`packages/lxui/lib.lx` 同步。后续：§10.2 其余八个示例（catalog/list/canvas/icons/theme/windows/overlay/i18n）逐个移植；阶段 0 FFI 地基待落地。
- **lxui 阶段 5 验收：catalog 示例（`packages/lxui/examples/catalog/`）**：按设计稿 §10.2 建 catalog 示例，组件目录——用六组 widget 构造函数搭分类目录（布局/文本/输入/浮层/数据/自绘各一类），`layout_widget` 求解后打印节点数与根矩形。踩坑：`section` 构造函数未实现（§5.1 导航行标签未落地），改用 `Widget::card` 作分类容器。示例 `examples/catalog`（全 ASCII：节点数与根矩形），回归 `crates/lx/tests/lxui.rs` 新增 1 例（2 行断言：26 节点、根 320x480）；设计稿 §7.11、`packages/lxui/lib.lx` 同步。后续：§10.2 其余七个示例（list/canvas/icons/theme/windows/overlay/i18n）逐个移植；阶段 0 FFI 地基待落地。
- **lxui 阶段 5 验收：list 示例（`packages/lxui/examples/list/`）**：按设计稿 §10.2 建 list 示例，列表示例——用数据组 widget 构造函数搭列表/树/表格，`layout_widget` 求解后打印节点数与根矩形。踩坑：`leaf` 向量被 move 两次（lx 值语义），须每个 item 用独立 leaf。示例 `examples/list`（全 ASCII：节点数与根矩形），回归 `crates/lx/tests/lxui.rs` 新增 1 例（2 行断言：20 节点、根 320x480）；设计稿 §7.12、`packages/lxui/lib.lx` 同步。后续：§10.2 其余六个示例（canvas/icons/theme/windows/overlay/i18n）逐个移植；阶段 0 FFI 地基待落地。
- **lxui 阶段 5 验收：canvas 示例（`packages/lxui/examples/canvas/`）**：按设计稿 §10.2 建 canvas 示例，画布示例——用自绘组 widget 构造函数搭绘制区域（canvas/painter/custom），`layout_widget` 求解后打印节点数与根矩形。示例 `examples/canvas`（全 ASCII：节点数与根矩形），回归 `crates/lx/tests/lxui.rs` 新增 1 例（2 行断言：5 节点、根 320x480）；设计稿 §7.13、`packages/lxui/lib.lx` 同步。后续：§10.2 其余五个示例（icons/theme/windows/overlay/i18n）逐个移植；阶段 0 FFI 地基待落地。
- **lxui 阶段 5 验收：icons 示例（`packages/lxui/examples/icons/`）**：按设计稿 §10.2 建 icons 示例，图标示例——用图标相关 widget 构造函数搭图标网格（icon/avatar/badge），`layout_widget` 求解后打印节点数与根矩形。示例 `examples/icons`（全 ASCII：节点数与根矩形），回归 `crates/lx/tests/lxui.rs` 新增 1 例（2 行断言：9 节点、根 320x120）；设计稿 §7.14、`packages/lxui/lib.lx` 同步。
- **lxui 阶段 5 验收：theme 示例（`packages/lxui/examples/theme/`）**：按设计稿 §10.2 建 theme 示例，主题示例——用带颜色的 widget 构造函数搭亮/暗色板布局（heading/button/badge/card），`layout_widget` 求解后打印节点数与根矩形。示例 `examples/theme`（全 ASCII：节点数与根矩形），回归 `crates/lx/tests/lxui.rs` 新增 1 例（2 行断言：9 节点、根 320x200）；设计稿 §7.15、`packages/lxui/lib.lx` 同步。
- **lxui 阶段 5 验收：windows 示例（`packages/lxui/examples/windows/`）**：按设计稿 §10.2 建 windows 示例，窗口示例——用浮层类 widget 构造函数搭对话框/抽屉/底部表单（dialog/alert_dialog/sheet/drawer），`layout_widget` 求解后打印节点数与根矩形。示例 `examples/windows`（全 ASCII：节点数与根矩形），回归 `crates/lx/tests/lxui.rs` 新增 1 例（2 行断言：10 节点、根 320x240）；设计稿 §7.16、`packages/lxui/lib.lx` 同步。
- **lxui 阶段 5 验收：overlay 示例（`packages/lxui/examples/overlay/`）**：按设计稿 §10.2 建 overlay 示例，浮层示例——用浮层类 widget 构造函数搭气泡/提示/悬停卡（popover/tooltip/hover_card），`layout_widget` 求解后打印节点数与根矩形。示例 `examples/overlay`（全 ASCII：节点数与根矩形），回归 `crates/lx/tests/lxui.rs` 新增 1 例（2 行断言：6 节点、根 320x160）；设计稿 §7.17、`packages/lxui/lib.lx` 同步。后续：§10.2 仅剩 i18n 示例（依赖 P12 CLDR 复数规则子集，待落地）；阶段 0 FFI 地基待落地。

## 下一步

1. C11.6（性能向，可选）：分代假设的测量验证、GC 安全点、移动/压缩；GC 的分配—回收—阈值—上限—阻塞点链路已齐（C11.1–C11.5）。
2. 编辑器扩展：Zed/VSCode 的语法高亮与 LSP 随语言特性持续对齐（`lx lsp` 已可用）。
26. **`blocking fn` + `spawn_blocking`（M5，§17.5）**：API 侧 `blocking fn` 标注（顶层函数与 impl 方法），`spawn_blocking <expr>` 提交阻塞池——与工作池分离的独立队列 + 独立线程（懒启动，默认 2×核数，`LX_BLOCKING` 覆盖），排队不占用工作线程、work stealing 不会搬走阻塞任务；返回 `TaskHandle<T>`，`.await` 同步阻塞取回，块外调用合法（组为 NULL，句柄释放路径兜底等待），组内调用计入 drain。清理段类型化禁令：`drop` 内调用 blocking fn 报 **E0214**、`drop` 内 `spawn_blocking` 报 **E0210**、黑名单函数给 **W0110** 告警（补充）；**E0520**（async 上下文调 blocking）自 M6 异步接线起生效（任务体豁免，§17.1 既定语义）。捕获/结果 share 检查与 `spawn` 同管线（E0502/E0504）。TSAN（阻塞池默认 5 轮 + `LX_BLOCKING=1` 排队竞争 3 轮 + M3/M4 回归各 3 轮）全绿。
27. **`async fn` + 匿名 `Future<T>`（M6，§16）**：决定 B 偏差 v0——调用 `async fn` 只构造状态机值不执行函数体，`.await` 在调用点同步执行到完成（M6 v0 无真挂起；waker/任务化/挂起态搬移自 M7 落地，见 28 条）。诊断族全落地：**E0401**（Future 进容器）、**E0402**（直接递归）、**E0403**（少写 `.await` 专门提示）、**E0404**（Future 的 await 限 async 上下文：async fn 体与任务体；句柄 await 保持全局合法）、**E0405**（`.await()` 非法）、**E0406**（借用跨挂起点）、**E0520** 生效、**L0401**（await 不在链尾 lint）。LX0301 收窄为只拒 async 方法与泛型 async fn（顶层具型 async fn 收下）。**E0407**（self 借用跨挂起点）机制就位但暂无触发面（随方法开放自动生效）；双 await 未拦；Future 不 share。运行时：`lx_future`（trampoline + env + 内联结果槽）GC 分配、per-site trampoline 同步执行。TSAN（async 示例 5 轮 + `LX_THREADS=1` + M3/M4/M5 回归）全绿。
28. **真挂起：waker + 执行器任务化（M7，§17.18）**：`yield_now()` 内建挂起源（poll 一次 Pending 并唤醒 waker、再 poll Ready），poll 协议三参化（`int (*fn)(env, ret, waker)`，0=Ready/1=Pending）。双形态编译：非 suspending async fn 保持 M6 trampoline 形态零回归；suspending async fn（await 链可达 yield_now）编译为 poll 状态机（env 携参数 + `_state` + `_pK` 槽 + 提升局部量，case 0 序言、边界 k 在 case k+1、Pending 存点让出、GC 作用域每次 poll 调用严格配对）。真挂起 await 仅限函数体顶层语句位置：嵌套位置报 **E0408**，`spawn_thread`/`spawn_blocking` 任务体真挂起报 **E0409**（无可重入队列）；传染不一致 fail loud（**LX0251**）。任务体含真挂起 await 时整体任务化：任务包装改 poll 循环，Pending 时 `suspended=1` + GC 持久根（`lx_gc_proots`）保活并让出 worker，waker 唤醒后重新入队——挂起态搬移 = 重新入队，任意 worker 可窃取恢复（work stealing 兼容）。句柄 await 保持同步阻塞（M3/M4/M5 语义不动）；计时器 / with_timeout / race 留 M8。TSAN（stress 五任务交错 5 轮 + async_suspend/t1/t3 + `LX_THREADS=1` + M6 回归）全绿。
29. **计时器系挂起源（M8，§17.19）**：`sleep(ms)` / `deadline_in(ms)` 接入运行时计时器（单调时钟 + 按 deadline 排序的最小堆 + 懒启动的计时器线程），任务睡到点不占线程：首次 poll 注册、到点 waker 重新入队、再 poll Ready。时长单位后缀（`ms`/`seconds`/`minutes`/`hours`）在 parser 层折算成 i64 毫秒，**没有 Duration/Deadline 单位类型**（不做单位检查）。`lx_task_handle` 加计时器引用计数（`timer_refs`/`released`），避免“future 被丢弃但计时器还握着 waker”的 use-after-free。组合子 `with_timeout`/`race` 见第 30 条；`async fn main` 的真挂起缺驱动循环，请走 `spawn` 任务体；顺带修掉 M7 的 poll 前置声明缺陷（poll 之间相互引用时按 HashMap 顺序输出会 `use of undeclared identifier`）。
30. **超时与竞速组合子（M8，§16.7 + §17.20）**：`with_timeout(deadline, fut)` 返回 `Future<Result<T, Timeout>>`，`race(a, b)` 返回 `Future<T>`，两者都收 Future、返回 Future，可嵌套也可继续 `.await`；实参形状检查：deadline 不是 `i64` → `LX0211`，内层不是 Future → `LX0251`，`race` 两支输出类型不一致 → `LX0211`。结果槽按站点不同，所以 poll 是**站点级**的（`lx_wtpoll_N` / `lx_racepoll_N`，外壳 `lx_wt_env` / `lx_race_env`）；`with_timeout` 先 poll 内层：Ready 写 `Ok`，到点取消自己的计时器写 `Err(Timeout::Expired)`；`race` 每次先 a 后 b，先 Ready 者胜。三处 v0 边界：**① 超时错误形状**——规范写 `Result<T, Timeout<E>>`，v1 的 `Future<T>` 只有一个类型参数、拿不到内层错误类型，所以取内建单变体 `Timeout { Expired }`（不携带内层错误；要区分错误类型得等 `Future<T, E>`）；**② `race` 是内建挂起源**——规范本意是库函数（泛型 + trait 即可），v0 无 trait 泛型支撑；**③ §16.7 的 `W0101`**（落败分支持 `MustClose` 且无 `defer`）未实现——编译器看不到内层 future 体内的资源持有，做只能做成误报或漏报的半成品 lint。落败分支的 future 就地取消（同步清理，见第 32 条），计时器当场摘掉，不留陈旧唤醒。顺带修掉状态机体的匹配绑定缺陷（提升进 env 的槽位是 `e->v_*` 字段表达式，之前按声明写成 `int32_t (e->v_v)`）。
31. **task_group 取消语义（M8，§16.6 + §17.7）**：组级取消沿 `kids` 链（组内直接 spawn 的句柄）逐个置位并唤醒，再递归进 `first_child`（嵌套子组），睡着的孙子任务也立即醒；`check_cancelled()` 沿 TLS 当前组 → `parent` 链上溯，所以子任务看得见祖先组的取消。取消是协作式的：任务只在取消点收尾，**不中止、不伪造结果**（被取消的 `sleep` 立即 Ready，`.await` 拿到的仍是任务自己产出的值）；`cancel()` 幂等（`was` 位判重），对已完成 / 未挂起任务调用无害。块提前退出：`return` / `?` 在 defer 链**之前**先发 `lx_task_group_cancel`，再走 `lx_task_group_abort`（= 取消 + drain）——否则内层句柄释放的 drain 会阻塞等长任务跑满，取消形同虚设；`break` / `continue` 由 defer 链上的 abort 项负责；正常路径仍只 `end`（drain，不取消）。锁序固定「组锁 → 句柄锁」，release 摘链只取组锁，不嵌套反序。v0 边界：取消不是强杀（不检查取消点、也没处在挂起中的纯计算任务照常跑完；`spawn_blocking` / `spawn_thread` 的任务体不在取消面内）；`with_timeout` / `race` 不向下取消内层任务的组（future 级取消钩子见第 32 条：只解除注册、不穿透内层组）。顺带修掉两个既有缺陷：`task_group` 块作值时块值变量活在内层语句表达式里、外面取不到（现落到组外层临时变量），以及块尾有清理时整块降为 `void` 导致类型不符（现在末尾总补一次 `var;`）。
32. **future 级取消（M8，§16.7 + §17.20.4）**：`lx_future` 加 `cancelled` 位与 `cancel` 钩子——`lx_future_cancel` 置位后调钩子，重复调用是 no-op（幂等）；`sleep` / `with_timeout` / `race` 三个构造点各挂 `lx_sleep_cancel` / `lx_wt_cancel` / `lx_race_cancel`（`yield_now`、匿名 future、trampoline 三类只置位）。触发点：`lx_wtpoll_N` 到点取消内层（超时 = 取消没等到的东西）、`lx_racepoll_N` 任一支 Ready 取消另一支；`lx_wt_cancel` / `lx_race_cancel` 递归下传，与 task_group 的向下传播同构。取消后的 poll 幂等：`sleep` 的 `st == 2` 直接 Ready（不再注册计时器，之前会一直 Pending 挂死），`with_timeout` 拿内层的值写 `Ok`、`race` 取 `a` 的值，都不伪造结果。新增调试内建 `pending_timers() -> i64`（读运行时计时器队列长度），用来验证“取消后队列归零”——语言面扩展，理由是 v0 没有别的可观测手段。v0 边界：取消不向下穿透到内层任务组（内层 `spawn` 的任务照常跑完，组级取消仍是 `handle.cancel()` 的职责）。示例 `examples/async/future_cancel.lx` 覆盖 `race` 落败 / `with_timeout` 超时 / 组取消三条路径与重复 poll，`cargo test -p lx` 520+7+2+2 全绿。
33. **句柄 `.await` 真挂起（M10，§16.3 + §17.16.4）**：`TaskHandle` 在 `async fn` 体 / 任务体的顶层语句位置不再阻塞线程——`is_suspending_base` 认句柄类型，语句臂自动切出边界（`_pK` 存 `lx_task_handle *`，`case k+1` 调 `lx_task_await_poll(h, waker)`，Pending 就 `return 1` 让出 worker）；运行时新增 `lx_hwait` 等待链与 `lx_task_finish` 统一完成出口（置 `done` + broadcast + 锁外 `lx_waker_wake`），登记与 `done` 判定同锁完成，无丢唤醒窗口，重复 poll 按 waker 去重；三处任务体尾部（直跑 / poll Ready / poll Panic）收敛到同一出口，与 `lx_task_resubmit` 的入队+唤醒无锁重叠。sema 侧新增伪挂起源 `lx@handle-await` 保证传染分析与 codegen 集合一致。v0 边界：`if`/`while`/`for`/裸块内、`let` 绑定的 `task_group` 与表达式中间的句柄 await 仍是同步等待，`ThreadHandle` 不参与真挂起（语句位置 `task_group` 的组体顶层自 M11 起是真边界，见第 34 条）。新示例 `examples/async/handle_await.lx`（1/4 worker 输出一致，`tick` 恒在 `after` 之前，`pending_timers()` 归零）。
34. **组内 `.await` 真挂起（M11，§16.3 + §16.6）**：语句位置的 `task_group { .. }` 不再整体当嵌套块切边界——组体语句展平进外层状态机的 `case` 序列，组上下文（`lx_task_group_new/enter`、drain 计数、defer 栈项、子句柄登记）只在进组之前初始化一次，于是组体顶层 `.await`（句柄与 Future 一样）也切边界：挂起时 worker 让出、组内其它任务照常推进，取消传播与 drain 顺序不变。展平组的组指针存 env 槽 `_gK`（独立计数器，不动 `_pK` 布局）；Pending 出口按内→外 `lx_task_group_suspend(g)` 把 TLS 退回父组，`case k+1` 开头按外→内 `lx_task_group_resume(g)` 接回来（挂起中任务不在任何线程上，worker 不能带别人的取消位）；`gen_sm_block` 拆出 `gen_sm_stmts` 供组体复用，最后一个 `case` 的关闭移交调用方，展平 epilogue（组体 defer LIFO + 局部量析构 + `lx_task_group_end`）才能留在本 case 内。sema 用 `group_stmt_root` 同判据把组体顶层按语句根检查（不增 `nest_depth`），E0408 文案改说「嵌套位置」。残留边界：`let v = task_group { .. }` 与控制流块内的 `.await` 仍是同步等待。新示例 `examples/async/task_group_await.lx`（1/4 worker 输出一致，覆盖运行中/已完成/被取消任务、defer 混用、嵌套组，`pending_timers()` 归零）。

35. **可寻址全局量（SPEC-CORE v0.81，§10 第 6 条）**：顶层 `let` / `let mut` 落地为真实静态存储的全局变量（不新增 `static` 关键字），`let` 只读、`let mut` 可变。运行期初始化函数 `lx_init_globals()` 在普通 main / async main / 测试驱动执行用户代码前调用一次：初值支持任意运行期表达式，全局间直接引用按稳定 DFS 拓扑排序（允许前向引用，环报 `LX0373`），未标注类型由初值推断；`&G`/`&mut G` 取静态槽稳定地址，非 Copy 值（Vec/Map/Ptr/Future/非 Copy struct）不能按值移出（`LX0374`，只能字段/下标/方法/借用访问），不可变全局写入或 `&mut` 借用报 `LX0204`，借用/切片/Future/Unit 作全局槽类型复用 `LX0372`。运行期：槽带 initialized 标志（初始化前访问 panic）、`let mut` 槽记录初始化线程（跨线程访问 panic；不可变全局初始化后可跨线程读）、所有含托管指针的槽登记到 GC 全局根表每轮扫描；`--split` 下存储与初始化函数只落 `*entry` 单元一次，单单元与 split 输出一致。非法类型旧诊断 `LX0372`（顶层 let 暂不支持）改为「全局变量类型非法」。新示例 `examples/memory/global_storage.lx`、回归 `tests/core/global_storage.lx` 与集成测试 `crates/lx/tests/globals.rs`。
