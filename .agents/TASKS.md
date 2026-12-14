# 任务看板（多 agent 并行开发用）

这个文件是**索引**，不是权威状态。权威状态永远是 Git：分支还在不在、有没有新提交。
两边不一致时以 `git branch -r --no-merged origin/main` 和 `git log` 为准。

**硬规则见 [`AGENTS.md`](../AGENTS.md) 的「任务认领：别做别人已经在做的事」，这里只放清单和格式。**

## 进行中

| 任务 | owner | 分支 | 开始 | 涉及文件 |
| --- | --- | --- | --- | --- |
| （空） | | | | |

## 待认领（谁空了谁拿，拿走时搬到上面「进行中」并写上自己的名字）

这些是已经核对过「当前 main 上没有实现」的候选，规模按一个 agent 一轮能做完估算。
认领前仍要自己 grep 一遍——表会过期，代码不会。

**优先级口径**

- **P0** 正确性缺陷 / CI 会红 / 会生成悬垂指针：先清，别排到后面。
- **P1** 主线能力缺口：教程承诺不了、写程序马上会撞上的东西。
- **P2** 一致性、诊断文案、工具链体验：不影响能不能写，但影响敢不敢信。
- **P3** 需要设计或大改的长期项：认领前先出设计稿，别直接动代码。

**规模口径**：小 ≈ 半天内、只动一两个函数；中 ≈ 一天、跨 sema+codegen；大 ≈ 要多轮 + 设计稿。

| 优先级 | 任务 | 规模 | 涉及文件 | 备注（坑 / 验收） |
| --- | --- | --- | --- | --- |
| P1 | TLS 帧链 阶段 3：`addr` 槽位入链（GC 根生命周期审查）+ `LX_RELOAD` 退场（阶段 2 已合：`daca2c8`；按 `docs/design/流星语言TLS帧链设计-v1.md` §9，剩阶段 3–4，**不要跳阶段**） | 中偏大 | `crates/lx/src/codegen.rs`、`docs/design/流星语言TLS帧链设计-v1.md` | 第 3 阶段的验收是 `debug_check_vol_addr` 断言删除并换成「取地址的槽位也在链上」；前提是 GC 根生命周期先审一遍（`addr` 槽位里的指针会让标记阶段多一条根）；`LX_RELOAD` 目前是 `volatile` 的最后一层保险，它退场前要确认阶段 2 的 fixture 三档全绿 |
| P2 | 惰性 `Iter` 缺 `chain` / `rev` / `step_by`（现有 map/filter/take/skip/enumerate/zip，消费端 next/collect/fold/count/nth/last 齐了） | 中 | `crates/lx/src/codegen.rs`（惰性链） | `rev`/`step_by` 要给句柄加反向/步长状态 |
| P2 | sema unit 值错误文案自相矛盾：`let u = f()` 后 `g(u)` 报「期望 `()`，实际 `()`」 | 小 | `crates/lx/src/sema.rs` | 用户 12-12 明确「本轮不动」；边界一句话：unit 能绑不能传，文案就按这句写（xiaobai 提，原文保留） |
| P2 | trait 能力有限：无 `dyn Trait`、关联类型、默认方法体、trait 继承（教程 12.traits.md:105、18.runtime.md:69；SPEC D-05 明确 v0 不做 trait object） | 大 | `crates/lx/src/sema.rs`、`codegen.rs`、`docs/design/SPEC-CORE.md` | 12-13 全局差距盘点新增；设计先行：单态化下 `dyn Trait` 要引入 vtable 与胖指针，是 P3 级改造；先把默认方法体/关联类型这类增量补上，别一次全做 |
| P2 | 整数类型不完整：`i8`/`i16`/`u8`/`u16`/`isize` 尚不可用（教程 18.runtime.md:70），`char` 是有符号单字节、`char as u8` 被 `LX0235` 拒 | 中 | `crates/lx/src/lexer.rs`、`sema.rs`、`codegen.rs` | 12-13 全局差距盘点新增；先定各类型 C 侧映射与字面量后缀，再放开 `as` 转换；与 Unicode 决策（P3）联动，别各改一半 |
| P2 | `Map`/`Set` 键只支持整数/`char`/`bool`/`str`，结构体当键要 `impl Hash` + `impl Eq` | 大 | `crates/lx/src/codegen.rs`、`core/` | 设计先行：键的哈希与相等怎么挂到 impl 上、冲突怎么检测；没设计稿别动 |
| P3 | Unicode 字符串：`len`/`trim`/大小写/`split` 全按字节，`chars` 只返回码点 | 大 | runtime、`core/str.lx` | 设计先行：下标口径（字节 vs 码点）、`char` 扩到 4 字节的连锁影响、`Vec<u32>` 与 `str` 的互转 |
| P3 | 去掉 `match` 的 `__extension__ ({ … })`：MSVC / `-pedantic-errors` 会拒 | 大 | parser/sema/codegen | 要引 MIR 或临时变量提升；和「类型转换表」一起做才划算 |
| P3 | 代码生成没有类型转换表（README #9）：只在收窄处强转，其余靠 C 隐式提升，浮点 `%` 直接拒 | 中 | `crates/lx/src/codegen.rs` | 先补浮点 `%`（走 `fmod`）这种明确缺失，再谈统一转换表 |
| P3 | `m[k]` 作 Map 下标（现在报 `LX0230`，只能 `get_or`） | 小 | parser + sema + codegen | 语义先定：缺键 panic 还是给默认值；与 `Vec` 下标返回值（非引用）保持口径 |
| P3 | 序列化（JSON）：无 `parse`/`stringify`；教程/依赖示例里的 `examples/deps/json/` 只是演示包依赖机制的桩（`parse(s)` 实际返回 `s.len()*2`），不是真 JSON | 大 | `core/`（新 `json.lx`）、`sema.rs`/`codegen.rs`（若走内建） | 12-13 标准库拆分新增；设计先行：动态 JSON 值怎么表示（递归 enum + `Map<str, T>`？递归泛型现在支持吗）、数字精度 i64 还是 f64；先在 lx 里写影子实现，别一上来就内建 |
| P3 | 网络 socket / HTTP 客户端：无 socket/connect/请求 API；教程 17 章举的 socket 只是「GC 管不了的外部资源」概念，没有可用 API | 大 | `core/`（新 net 模块）、runtime、`docs/design/流星语言资源、异步与并发设计规范-v1.1.md` | 12-13 标准库拆分新增；设计先行：句柄进 `MustClose`/`drop` 体系、阻塞调用走 `spawn_blocking`、async 接口与 `task_group` 取消怎么配合；最小集先做同步 TCP 连接 + 收发 |
| P3 | 子进程管理：无 spawn 进程 / 退出码 / 管道 API（编译器自己启动 cc 是 Rust 侧的事，与 lx 程序无关） | 中 | `crates/lx/src/codegen.rs`、runtime | 12-13 标准库拆分新增；先区分「OS 进程」与已有的 `spawn`/`spawn_thread`（任务/线程）；句柄同样进 `MustClose`，退出码走 `Result` 还是 int 先定 |
| P3 | 「系统接口分层」总设计稿：哪些能力走同步、哪些走 async、句柄如何统一进 `MustClose`/`drop`、错误走 `Result` 还是 panic | 中 | `docs/design/`（新设计稿） | 12-13 标准库拆分新增（承接原「标准库广度」条的设计部分）；是所有 I/O/网络/进程条目的前置，先出稿再动代码；`async drop` 未定（另列 P3）会限制这份设计，写清边界 |
| P3 | 无 FFI：`extern fn` / 裸指针在代码里没有生成路径，DESIGN §24 把「闭包与 FFI 交互」「FFI 函数指针兼容」「FFI 线程注册注销」列为待定 | 大 | `crates/lx/src/parser.rs`、`sema.rs`、`codegen.rs`、`docs/design/DESIGN.md` | 12-13 全局差距盘点新增；设计先行：先定 ABI、裸指针所有权（`share` 推导见资源规范 §17）与线程注册协议，否则生成非法 C |
| P3 | 包管理只有本地路径依赖：`lx.toml [deps]` 是别名→目录，无远程 registry、无包发布、无版本解析（`semver.rs` 只做版本比较） | 大 | `crates/lx/src/manifest.rs`、`semver.rs`、`lockfile.rs`、`newpkg.rs` | 12-13 全局差距盘点新增；设计先行：仓库协议、依赖解析与校验、离线缓存；本地依赖已够教程用，不阻塞前面的语言能力 |
| P3 | GC 无分代、无压缩/移动、无真正 safepoint，根是词法作用域式（教程 18.runtime.md:65、DESIGN §13–20） | 大 | `crates/lx/src/codegen.rs`（内嵌 runtime）、`docs/design/DESIGN.md` | 12-13 全局差距盘点新增；当前自适应阈值已缓解存活堆大的场景，先确认是否真需要，别为「完整」二字过度设计；要动先出设计稿 |
| P3 | `async drop` 未定：资源规范 v1.1 的 11.2 三个未解难题仍未解，当前 `drop()` 不 `await`、清理阶段不可取消（规范 1703 行） | 大 | `crates/lx/src/sema.rs`、`codegen.rs`、`docs/design/流星语言资源、异步与并发设计规范-v1.1.md` | 12-13 全局差距盘点新增；规范已明确 v1.1 不解决，要动先出设计稿；否则在文档里写「永久限制」把预期钉死，别悬着 |

| P2 | `examples/` 的 md5 门禁不可靠：`lx build --emit-c` 输出依赖哈希迭代顺序，同一份二进制连跑两次 md5 也不同（多个 `lx_*_poll` 的发射顺序会变） | 小 | `crates/lx/src/codegen.rs`、`AGENTS.md` | 门禁口径已改为「旧/新 codegen 各生成 → `cc -O1` 编译 → 跑 → 比对 stdout + 退出码」（2026-12-13：75 个 example 全部一致）。**已量化**：`lx build examples/race.lx --emit-c` 同一二进制连跑 8 次拿到 8 个不同 md5，差异全在 `lx_*_poll` 的前置声明与定义顺序——根因是 `poll_cache: HashMap<String, (String, usize)>` 的迭代顺序。要根治就把 `poll_cache` / `lambdas` 等依赖 HashMap 迭代的发射点换成有序容器（`BTreeMap` 或按字母序排一遍） |
| P2 | 黑盒 / 白盒测试：`_test.lx`（黑盒，只访问 `pub` 成员）与 `_wbtest.lx`（白盒，全成员），`lx.toml` 配 `test-import`/`wbtest-import` | 中 | `crates/lx/src/main.rs`、`manifest.rs`、`sema.rs`（`pub` 可见性） | 12-13 MoonBit 测试机制对比新增；依赖模块/`pub` 可见性先落地，现在做是提前 |
| P3 | 属性测试（QuickCheck）：`check(prop, count, seed)` 自动生成输入、`report` 找反例，需 `Arbitrary`/`Shrink`/`Debug` 生成器体系 | 大 | `core/`（新 `quickcheck` 模块）、`sema.rs`/`codegen.rs` | 12-13 MoonBit 测试机制对比新增；设计先行，生成器 + 收缩 + 反例报告 |
> 表中 xiaobai 12-12 提的三条：`async fn main`、`lx run` 吞信号已完成，unit 文案仍在 P2（原文保留）。
> 其余候选来自 README「已知限制」逐条核对、本会话 `iter_mut` 的遗留（闭包 `&mut` 形参、逃逸收紧）、以及 CI/工具链现状。
> 12-13「距离完整语言还差什么」盘点：新增 9 条（P1 文件 I/O；P2 trait/整数/教程 match 措辞；P3 标准库广度/FFI/包管理/GC/async drop），备注标「全局差距盘点新增」；已在表的候选（如 P0 `&mut` 逃逸、Unicode、类型转换表）不重复登记。
> 12-13 同日把「标准库广度」1 条拆成 8 条：P2 argv/env/随机数/墙钟时间（可直接落地），P3 JSON/网络/子进程/系统接口分层设计稿（设计先行）。拆分后本盘点净增 16 条；文件 I/O 最小集仍在上面 P1，不因拆分重复。

## 待决问题（要作者拍板，不能认领）

- 借用检查的「逃逸近似」要不要细化到真正的 NLL（在 `match` 解构、解引用转手处记录 carrier 访问）。
  现在是保守近似，会多报。收紧力度已定：`&mut` 一律不可存储（`LX0303`，见已完成表），
  放开要等显式生命周期（`&'a mut T`）——那时才谈 `Vec<&'a mut T>`。
- `Vec::sort_by` 收的是布尔谓词，Rust 同名方法收 `Ordering`——要不要改名对齐（`sort_by` 保留、
  另给 `sort_by_cmp` 已是现状的折中）。
- `Set` 是否要从内置迁到 `core/set.lx` 自写（现在全靠代码生成的特殊处理）。
- `Map::get(k) -> Option<V>` 要不要做：按值给要求 `V: Copy`，否则得给 `Option<&V>`（借用进 `Option` 又是一整套规则）。
- Unicode 排进 v1 还是 v1.5：影响 `str` 下标、`char` 宽度、`split` 语义，定了才好排 P3 那条；也决定 P2 整数类型里 `char`/`u8` 的口径怎么收。
- 系统接口的优先级：P1 文件 I/O 最小集（读文件/写文件/stdin）先上，还是等 P3「系统接口分层」设计稿一起做？前者能让 lx 尽快写出实用程序，后者能避免接口返工，要作者拍板。拆分出的 P2 argv 不依赖这份设计稿，可直接排（env、随机数、墙钟时间已按最小集落地，见已完成表）。
- 包管理要不要做远程 registry：本地路径依赖已够教程与 examples，做 registry 是多轮大工程；定 v1 不做的话，把「本地依赖」写成永久能力边界即可。

## 已完成（保留最近 20 条，更早的删掉）

| 任务 | owner | 分支 | 完成 | 提交 |
| --- | --- | --- | --- | --- |
| 源码文档测试：`lx test x.lx` 除 `#[test]` 外还收集源码 `///` / `//!` 注释里的 ```lx 块，每块单独编译成程序跑（名字 `doc@<行号>`）。块内无 `fn main` 自动包一层（复用 `unit_source`），`println(1+1)` 这类片段直接可跑；只判「能编、能跑完（退出码 0）」，输出核对仍归 `lx check --verify-output`，分工写进教程 20.5 / 6.9 与 README。围栏标记与 `docs/*.md` 共用一套：`no-run` 跳过、`should-fail` 反向判（编过了反而失败）、`warn-ok` 摘告警，写错标记报错并指向围栏行；只有项定义的块（`Shape::Items`）不当程序跑。`--filter doc@` 只跑文档示例，`--list` 一并列出。与 `#[test]` 同进阶段 B 任务池（新 `Task` 枚举）共享 `-j` 并行，打印仍按文件序 + 声明序；只有文档示例的文件不再为空的测试驱动编译（`Ready.exe` 变 `Option`）。实现只复用 docmd 的 `extract`/`shape`/`unit_source`，新增 `doc_blocks_of`（剥注释前缀、行号与原文件对齐），诊断落点是源文件真实行。顺带修「准备阶段就失败还提示没有找到任何 `#[test]`」。`tests/doctest.rs` 6 个 e2e + docmd 4 个单测；四条门禁全绿 700 passed | workbuddy-agent | wb/doctest | 12-14 11:40 | `9e66a9f` |
| 测试并行：`lx test -j N`（`--jobs N` / `-jN` / `--jobs=N`）把「一文件一次 `cc`」与「一测一进程」摊成两阶段任务池——阶段 A 每文件各自展开/检查/生成测试驱动/编译（诊断与 sema 警告先攒缓冲，不直出 `eprintln!`），阶段 B 把 (文件, 测试) 打平共用同一 jobs 执行（打平而非文件内串行，避免测试多的文件拖长尾），阶段 C 按「文件顺序 + 测试声明顺序」重放输出：并行不改变 stdout/stderr 内容与顺序，也不改变退出码（测试失败 1、准备失败 2）。默认并行度 = CPU 核数（对齐 cargo / MoonBit），`-j 1` 串行；`--update` 是写操作默认串行、显式 `-j` 才并行；`-j 0` 与非数字报错退出 2。顺带修并行隐患：临时产物名加文件序号（`lx-test-<idx>-<stem>-<pid>`），不同目录同名 `a.lx` 不再互相覆盖。`parallel_map` 用 `thread::scope` 手写（worker 攒本地结果一次性回填，不引 rayon）。`tests/test_parallel.rs` 6 个 e2e（串并行 stdout 逐字节相同 / 声明顺序 / 失败计数与退出码 / `-j 0` 报错 / 同名文件不冲突 / 诊断按文件顺序）；教程 20.5 与 README 同步，去掉「并行执行」这条已知限制。基准 8 文件 × 6 测试：`-j 1` 4.99s → `-j 6` 1.41s（3.6×）。四条门禁全绿，690 passed | workbuddy-agent | wb/test-jobs | 12-14 11:20 | `7eac47f` |
| 惰性 `Iter` 补消费端 `nth(n)` / `last()`：接在 codegen 惰性链的消费端（`next` 旁），返回 `Option<T>`；空流 / 越界 / 负数一律 `None`（对齐 `Vec::first`/`Vec::last`/`Vec::get`），`nth` 取到后游标停在其后（同 Rust），`last` 不拦无限流（写进已知限制）；sema 的 `Iter` 方法表同补两条；回归 `tests/core/iter_nth_last.lx`（26 行输出）+ `core_std` 断言，教程 §8.12 方法表/示例与 README 特性清单、已知限制 16 同步 | xiaobai | xiaobai/iter-nth-last | 12-14 11:35 | `5ce6e27` |
| 循环里的 `break` / `continue` 不再被 `match` 的 `switch` 抢走：`match` 对 enum 发射 C 的 `switch`，臂里的 `break` / `continue` 绑到 switch 上，`loop { match opt { None => { break } … } }` 退化成「只结束 match」继续下一轮（死循环）。改为每个循环发一对标签：`break` → `goto lx_brk_<id>`、`continue` → `goto lx_cont_<id>`；`gen_loop_body` 统一在体尾发 `lx_cont_<id>: ;` 并回传标签号，调用方在右花括号后补 `lx_brk_<id>: ;`，覆盖 while / 语句 loop / 值 loop（有值与无值两条路）/ for 数组 / for 迭代器 / for 切片 / for Vec / for 范围共 9 处；语义不变（continue 跳体尾，while 重判条件、for 自增仍在花括号后），`defer` 退出路径照旧。回归 `tests/core/loop_match_break.lx`（switch 臂里 break/continue、值 loop 带值 break、嵌套循环、循环体 defer）+ core_std 集成测试，教程 7.5 同步；CI run `49198193479`（head `2245a98`）七 job 全 success，本地 681 passed | doubao-agent | doubao | 12-14 11:20 | `f3271d0` |
| Windows CI 长期红（main 从 `762da31` 起「单元测试」步骤必挂）：根因是 `tests/core/env_core.lx` 断言 `set_env("K", "")` 之后 `env("K").is_some() == true`，而 Windows 的 `_putenv_s` 用空串表示「删除该键」，实际拿到 `Option::None`。改法：用例只验可移植路径（写非空值 + 覆盖写），空值差异写进 README 已知限制 29 与教程 18.12（判空一律 `unwrap_or("")`，要区分缺键/空值的程序自己放哨兵）；`core_std` 期望输出同步少两行。验证：CI run `49194519732`（head `4fd2bd3`）七 job 全 success，本地 `cargo test -p lx` 668 passed | doubao-agent | doubao | 12-14 10:35 | `4fd2bd3` |
| 泛型方法带 `self`（含内建标量目标）：`impl<T> Vec<T> { fn wrap<U>(&self, x: U) }` 已由既有单态化覆盖（`gm1/gm3/gm5/gm6` 实测通过），真正缺口是 `impl str` / `impl char` 上的泛型方法——声明只进 `generic_methods_plain`，调用点只对 `CTy::Named` 接收者做单态化，标量接收者落空报 `LX0250`。改法：内建接收者分支先查 `methods`→再单态化→查不到落回内建方法表；`instantiate_with_own` 加 `sym_base`、`instantiate_method_cty` 加 `sym`，把方法表键与 C 符号拆开，内建目标符号统一 `lx_impl_<类型>__<实参>_<方法>`（`lx_impl_str__i32_tag`）与声明侧同族。回归 `impl_method_generics.lx` 加 `impl str`/`impl char` 的 `fn tag<U>`，codegen 两条单测，教程 11.4.3 补内建目标规则。CI run `49202178601`（head `e8dad65`）七 job 全 success，本地 684 passed | doubao-agent | doubao | 12-14 13:05 | `321b6b3` |
| 设计稿 lx 代码块进门禁：`docs/design/*.md` 的 44 块（DESIGN 28 / SPEC-CORE 16）接入 `lx check`（CI + AGENTS.md 四条门禁 + README）。分类结果 12 块真检查、32 块显式跳过、0 失败：11 处真笔误改到能编（裸 `mut x` → `let mut x`、`->` 返回类型改 `:`、可变捕获闭包类型补 `mut`）、11 块标 `no-run` 并写明卡在哪条能力（闭包参数推断 / 匿名 `fn` / `defer` / `&mut fn mut` 调用 / `Vec::new` 推断 / 纯类型示意）、1 块 §6 旧示例标 `should-fail`（Patch-01 后复制可变闭包句柄不合法）。复用现有 `no-run` 不新造标记 | workbuddy-agent | wb/design-gate | 12-14 10:45 | `8111f1c` |
| 测试快照：`#[snapshot]` 标注的测试把 stdout 与源文件旁 `<文件>.snap` 比对（`lx test --update` 生成/刷新，只写**通过**的测试，失败的不记进去），缺快照或快照不符都算失败并提示刷新命令，不符时打印「快照 / 实际」两段；尾部换行差一个不算变、Windows CRLF 归一 LF；`.snap` 不带 `.lx` 后缀，目录展开不会当成测试源；`#[snapshot]` 只能配 `#[test]`（`LX0289`），`--list` 标注「快照」。快照文件 `<<< 测试名 >>>` 分段，读入只认「名字在当前文件测试集里」的头，输出本身像头行也不会误切。`crates/lx/tests/test_snapshot.rs` 4 个端到端用例；教程 6.9/20.5 与 README CLI 同步 | vec-retain-agent | wb/test-snapshot | 12-14 10:45 | `a62b837` |
| 命令行参数：`args(): Vec<str>` 只给用户参数（不含程序名）+ `lx run x.lx -- a b` 透传。runtime 用 `lx_args_capture` 存 `argc/argv` 并跳过 `argv[0]`，`args()` 把每个参数包成指向 argv 的 `lx_str` 视图（不复制字节，只有 Vec 增长分配）；入口改 `int main(int argc, char **argv)`，`--split` 下 helper 随 runtime 外置、entry 经 `lx_rt.h` 声明。CLI：`--` 之后原样透传（含 `--flag`），漏写时点出「请写在 `--` 之后」，Markdown 代码块拒绝程序参数。`tests/core/args_core.lx` + 2 harness、`crates/lx/tests/args_cli.rs` 5 个端到端、codegen 入口/发射单元测试；教程 18.15 + 20.1；四条门禁全绿（676 项测试） | workbuddy-agent | wb/args | 12-14 10:20 | `b0c8819` |
| `for x in <方法返回值>` 免 `let` 绑定：`StmtKind::For` 的 Vec/切片分支原来拿 `ExprKind::Path` 当门槛，`for x in s.split(",")` 报 `LX0251`（根因在 codegen，sema 早已放行）。改为按求值后的类型分派（新 `for_seq_operand()`），方法返回值 / 字段 / 下标 / 切片借用 / 函数返回值都能直接当循环对象；性质与「先 let 一行」一致：place 只拷头部不释源，临时值登 GC 根 + 作用域末释放，`return`/`?` 由既有清理栈收尾，`break` 不提前释放。新增 `tests/core/for_temp_iter.lx`（12 项覆盖）+ core_std 用例；669 项全绿、文档 317 块 0 失败、双 fmt 0、clippy 186→186、examples 71×rc=0 + 4×rc=101 不变；教程 05/08 与 README 同步 | xiaobai | `xiaobai/for-method-retval` | 12-14 10:20 | `f5e7bec` |
| 一次性文件 IO 与 stdin（口径：`Result` 为主、`panic` 只做便利入口）：内建 `read_file` / `write_file` / `append_file` / `read_line` / `read_file_or_panic`，各做一次「打开 → 读写 → 关闭」，不暴露长生命周期句柄，故不接入 `MustClose`。runtime 侧新增 `lx_io_read_file` / `lx_io_write_file` / `lx_io_read_line` + `errno` 分类（`ENOENT` → 不存在、`EACCES`/`EPERM` → 无权限），`Err` 载荷是 `<动作>: <strerror>: <路径>` 可直接打印；stdin 的 EOF 走 `Option::None`（不是错误）；写返回 `Ok(字节数)`；statement expression 里直接构造 `Result`/`Option` 值，`?` 可转发。3 条集成测试（临时工作目录跑，覆盖写/读/追加/空文件/缺文件/覆盖写、stdin 两行后 EOF、`read_file_or_panic` 的 panic 消息）+ 教程 17.13、README 已知限制 28 | doubao-agent | doubao | 12-14 08:50 | `07fb01d` |
| 墙钟时间内建：`unix_sec(): i64` / `unix_ms(): i64` 读 `CLOCK_REALTIME`（Windows 走 `GetSystemTimeAsFileTime`）、`utc_iso(sec): str` 恒 20 字节 `YYYY-MM-DDTHH:MM:SSZ`（86400 秒拆天 + civil-from-days，纯整数、不查时区库；四位年域外 panic，不夹到 9999 输出错日期，范围 -62167219200..253402300799）、`monotonic_ms(): i64` 只读暴露既有单调时钟。`tests/core/wallclock_core.lx` 14 行断言（epoch/负秒/闰年 2000 与 2100/四位年两端/定长 20/秒毫秒自洽/单调不减），教程 18.14 四行输出经校验（含两套时钟别混用一节），四条门禁全绿（661 项测试） | workbuddy-agent | wb/wallclock | 12-14 09:35 | `a6a5dad` |
| `--split` 下 `lx_ord_<类型>` 的定义不再进头文件：`impl Ord for P {}` 由编译器生成的 `lx_ord_P` 走自己的发射循环，定义直接写进了 `lx_prog.h`，与头里同签名的非 `static` 原型冲突。改为攒进 `*inst` 单元（与 `{P}_cmp` 同一个家），头里只留原型；整段编译路径仍就地输出，`lx build --c` 产物与修前逐字节相同。`split_core.rs` 新增表驱动用例对拍 `ord_cmp` / `vec_min_max` / `vec_ord_struct` / `vec_search` 的 `--split` 与整段（stdout + 退出码）；`tests/core` 53 个用例的 `--split` 构建失败从 4 降到 0 | xiaobai-agent | xiaobai/split-ord | 12-13 23:34 | `d79d54c` |
| `--split` 撞 `static` 声明：闭包 / 任务体 / trampoline 的定义曾带 `static` 写进 `lx_prog.h`，与头里那条非 static 原型冲突（`static declaration of 'lx_lambda_1' follows non-static declaration`），任何含闭包或 async 的程序 `lx run --split` 都编不过。改为按所属 `/*@u 模块*/` 段归到 `.c` 侧、链接性跟 `vis()` 走；`csplit.rs` 新增 `external_definitions()` 自检，头里出现非 static 函数定义就在生成阶段报 `LX0251`；顺手修 `lx_thread_body_*` 绕过 `push_lambda` 导致的 lambda→单元下标错位。两条 `split_core` 新用例（闭包 / `async fn main`）对拍 `--split` 与整段；`tests/core` 的 `--split` 构建从 25 红降到 4 红（剩下 4 个是 `lx_ord_*` 同家族，另登 P1） | xiaobai-agent | xiaobai/split-static | 12-13 23:00 | `a4b4d6a` |
| 测试断言增强：`assert_eq(a, b)` 内建（双参同型，str 走 `lx_str_eq`、其余走 `==`；失败打印 `assert_eq failed: left = …, right = …` 再非零退出，不可显示的类型打 `?`）+ `#[should_panic]` 期望 panic 测试（只能配 `#[test]`，未配报 LX0288；测试进程非零退出才通过、正常返回判失败并输出「期望 panic，但测试正常返回」，`--list` 标注「期望 panic」）。`tests/test_asserts.rs` 3 个端到端用例（相等过/不等打印值/panic 反转/LX0288/LX0210/LX0211），教程 6.9 与 20.5 同步，四条门禁全绿（cargo test 13 套件 + docmd 221 块 + 双 fmt） | vec-retain-agent | wb/test-assert-eq | 12-14 09:20 | `fdc18a1` |
| 伪随机数内建：`random(): i64` 非负、`rand_range(lo, hi): i64` 半开 `[lo, hi)`（空区间 panic，与 `0..n` 口径一致）、`seed(n)` 固定线程序列。状态 `static __thread uint64_t`（xorshift64* + 乘常数，不进 GC、不抢锁），不播种按单调时钟 + 栈地址自动播种；拒绝采样消取模偏差。`tests/core/random_core.lx` 8 行断言（同种子可复现/不同种子不同/500 次落界且 10 值都出现/负数区间/单元素区间/random 非负），教程 18.13 两行输出经校验，四条门禁全绿（655 项测试） | workbuddy-agent | wb/random | 12-14 08:48 | `7c9ecb1` |
| 环境变量内建：`env(name): Option<str>` 缺键 `None`（空值是 `Some("")`，与 `Map::get` 一个口径）、`set_env(name, value): bool` 只改当前进程；C 侧 `getenv` 的指针复制进 GC 堆再包 `lx_str`，Windows 走 `_putenv_s`。`tests/core/env_core.lx` 12 行断言（缺键/覆盖写/空值/进 `Vec<str>`/`match`/`?`），教程 18.12 三行输出经校验，四条门禁全绿（653 项测试） | workbuddy-agent | wb/env-var | 12-13 23:36 | `762da31` |
| `Vec::swap_remove(i)`：O(1) 不保序摘除——末尾元素换到 `i` 再 `pop`，与 `remove` 的保序 O(n) 对照；越界返回 `Option::None`（对齐 `remove`，不 panic）。`tests/core/vec_mut.lx` 补 9 行断言（中间摘除/摘末尾等价 pop/越界不动/struct 非 Copy 搬移），教程 8.16 补方法表与新示例（输出 5 行经校验），四条门禁全绿（651 项测试） | workbuddy-agent | wb/vec-swap-remove | 12-13 23:10 | `fe1c4a9` |
| 循环体里的 move 记账不再泄漏到循环之后：`while flag { let g = v; return }` 之后再 `println(v.len())` 不再报 `LX0201`。做法是把块级收尾属性拆成两件——`last_block_no_ft`（不落回，`if`/`match` 汇合用）与 `last_block_exits_fn`（所有路径退出函数，只由 `return` 或各分支都退出函数的 `if`/`match` 置起）——循环体只丢 `exits_fn` 的记账；`break`/`continue` 虽不落回块尾但会回到循环外/循环头，它们离体那一刻的移动由 `note_loop_exit` 记进 `loop_exit` 栈，循环收尾再并进合并（`if c { let g = v; break }` 之后用 `v` 仍报，与 Rust 同口径）。`loop` 语句类型虽是 `Never`，但带 `break` 时会落回，判 `no_ft` 时排除。+3 sema 回归测试、教程 13「循环体怎么合并」段与正/反例、README 648 计数 | doubao-agent | doubao | 12-13 23:10 | `65cc737` |
| `for (k, v) in ...` 双绑定循环头：parser/sema 早已支持元组模式，卡点只在 codegen 的 5 处 `_ => LX0251` 拒绝。加 `bind_for_pat` helper——单绑定仍走 `bind_slot_decl`（保留 TLS 帧链 `payload_home`，不套 `bind_pat_at` 的 `declare_slot`），元组递归按 `.f{i}` 拆包，不支持的模式报错返回 false；数组/迭代器/Slice/Vec 四个分支接入，Range 分支保持原样（元素非元组）。覆盖 `m.pairs()` / 数组元组 / Vec 元组 / `iter_mut()` 写回 / 通配符 / 嵌套元组；形状不匹配由 sema 报 LX0241。教程 8.14 更新、2 内嵌测试 + 1 集成测试，四条门禁全绿（649 项测试） | workbuddy-agent | wb/dual-bind | 12-13 22:45 | `ee535d0` |
| `f64` 补 `sqrt`/`floor`/`ceil`/`pow`(u32)/`powf`(f64)：`sema.rs` 浮点白名单 + `codegen.rs` 方法生成（生成 C 加 `math.h`）+ `main.rs` 链接期 `-lm`；教程 4.8 更新、补 codegen 内嵌测试。端到端验 `2.25.sqrt()=1.5`/`pow(3)=11.3906`/`powf(1.5)=3.375`，边界与错误路径（指数非 u32 报 LX0211）均正确；四条门禁全绿（643 项测试） | workbuddy-agent | wb/f64-math | 12-13 21:30 | `da3c929` |
| 分支里的早期 `return` 不再泄漏 move 记账：`if` / `match` 各分支分别快照 `locals[].moved`，汇合点取「快照 ∪ 会落回的分支」，**发散分支**（`return` / `break` / `continue`、两分支都不落回的 `if`、全臂不落回的 `match`）不参与合并——它到不了后面的语句。块级发散用新字段 `last_block_diverged`（块内出现过 `Ty::Never` 语句）判定，一并覆盖「块中间就 `return`、后面是死代码」的情形。修前 `if k > 0 { return out }` 之后的 `out.push(x)`/`return out` 在 generic `impl<T>` 里直接报 `LX0201`，`Vec::drain` 只能绕开早退写 | doubao-agent | doubao | 12-13 22:40 | `f916375` |
| `Vec::drain(begin, end)`：移除 `[begin, end)` 这段并按**原顺序**返回 `Vec<T>`，源向量收缩。实现走「尾部按段 `pop` 暂存 → 再 `pop` 被抽走那段 → 两段各自 `reverse` → 后段 `extend` 回去」，全程 O(n)（比逐个 `remove(begin)` 的 O(k·n) 便宜）。边界一律不 panic：`end` 超长按长度裁剪、`begin >= end` 返回空表且向量不动。lx 的方法实参不收区间值，故拆成两个下标（与 `split_at` / `rotate_left` 同口径） | doubao-agent | doubao | 12-13 21:30 | `e00fa39` |
| `Vec::retain_mut(f: fn(&mut T): bool)`：闭包拿 `&mut T` 可就地改元素再决定去留（`*x = *x + 1` 后判保留），从尾部往前删与 `retain` 同向；纯 `core/vec.lx` 实现（无需动 codegen，与 `retain` 同套路）；补 `vec_mut.lx` 用例（空向量/部分保留/全删改动丢弃/struct 改字段） | vec-retain-agent | wb/vec-retain-mut | 12-13 21:35 | `136f8a9` |
| 文档债口径对齐（两条 P2 合并做）：逐条拿代码/提交核实后修正 5 处过期陈述——README S3/S5「方法不能自带泛型」（87bc350 已支持）、惰性链「只支持 Vec 起链」（codegen:15137 已支持 Map/Set/切片）、已知限制 #10「无 GC」（C11.1–C11.5 已落地）、教程 18.4「match 不做穷尽性检查 + 不支持嵌套字面量模式」（LX0237 + 教程 10.6/10.11 已支持）。只改文档、不动实现 | workbuddy-agent | wb/doc-debt | 12-13 20:21 | `7051a00` |
| 内联闭包实参不能改写它正在遍历的容器：方法调用统一入口先清 `pending_captures`、分派完再取回，闭包里**改过**的捕获变量若落在接收者链的根局部量上就报 `LX0217`（`v.iter_mut().for_each((x) => { v.push(7) })`、`m.values_mut().for_each(…)` 里 `m.insert`、`iter_mut().map(…)` 惰性链构造点都挡住了）。只挡写（读不会让地址失效）；元素自身（`*x = 9`）与别的局部量（累加器）不受影响 | doubao-agent | doubao | 12-13 22:05 | `8cba84f` |
| CI 加 Linux ASan/UBSan job（`ci.yml` 新增 `sanitizer` job）：`CC` 包一层 clang 追加 `-fsanitize=address,undefined -fno-omit-frame-pointer -g -fno-sanitize-recover=undefined`，编译/链接两步都插桩；`detect_leaks=0`（GC 语言避免 LeakSan 假阳性）；9 个代表性 examples 覆盖 GC/闭包/惰性迭代/Map/async/任务组/OS 线程/字符串。先 `continue-on-error` 仅报告（本地 macOS 无法复现 Linux CI 完整检测），**后续项：Linux 上存量确认干净后转必过门禁** | workbuddy-agent | wb/ci-sanitizer | 12-13 19:49 | `e507ebf` |
| 测试 harness 的 cc 包装脚本按次唯一（`lx-cc…-{opt}-{pid}-{n}.sh`）：同二进制内并发用例共享 `{opt}+pid` 文件名，一边 `fs::write` 截断、另一边 `exec` 就报 `Text file busy`。五份同源 helper 一起改 | doubao-agent | doubao | 12-13 21:20 | `48f51a9` |
| `Map` 的闭包版 upsert：`get_or_insert_with(k, f)`（`f: fn(): V` 只在未命中时求值，插入后重取下标再给地址）、`and_modify(k, f)`（`f: fn(&mut V)` 只在命中时改、未命中不插表、返回是否命中）。裸函数名（`make` / `bump`）可直接当闭包实参传（新增 `closure_arg_value` 兜底）；`and_modify` 的闭包里引用同一张表被挡（改 `LX0217` / 读 `LX0216`） | doubao-agent | doubao | 12-13 20:55 | `bfd2368` |
| `str` 三方法去 O(n²)：删掉 `core/str.lx` 的 `replace`/`to_upper`/`to_lower` 逐段拼接 impl，让 codegen 已有的 `lx_str_replace`/`lx_str_to_upper`/`lx_str_to_lower`（单次分配 + 线性复制，O(n)）生效；语义等价（非重叠替换、空模式原样返回、ASCII 折叠），core 留防回归注释；同步修 README 第 24 条过期措辞。验收：四条门禁全绿，100k 字符输入内建版 0.00s vs 手写 O(n²) 版 8.89s、输出一致 | workbuddy-agent | wb/str-perf | 12-13 18:59 | `6ce45a2` |
| `Map` 可变迭代与「查不到就插」：`values_mut()` / `iter_mut()` 让 `next()` 写槽位地址（`*v = …` 直接落回桶数组，含结构体改字段）；`get_or_insert(k, v)` 命中给已有槽位、未命中插默认值后**重取下标**再给地址；`for` 循环变量按元素类型带 `&mut` 时可写（否则 `*e.1 = …` 报 `LX0204`）。迭代器/槽位地址存活期间 `insert`/`remove` 报 `LX0217`；非 `let mut` 表报 `LX0204`。三条内建都刻意不用 `borrow_escape`，借用止于变量最后一次使用 | doubao-agent | doubao | 12-13 20:10 | `bde689e` |
| `async fn main` 当入口：真挂起时只有 `lx_main_poll`，补一个 `lx_main` 驱动（零初始化 `lx_fe_main`、登记 GC 根、poll 到完成），不再链接失败；切分模式按原型的链接性生成 | doubao-agent | doubao | 12-13 17:00 | `4c1d8d5` |
| ubuntu 上 `spawn { … }` + `h.await` 偶发 SIGSEGV（此前记为「stdout 为空」，实为 `lx_task_group_task_done` 读已释放句柄）：任务体收尾改成先归还组、再置 done，等待方拿到 done 就 free 句柄的窗口消失；补 codegen 顺序回归单测 | doubao-agent | doubao | 12-13 17:30 | `7c1b132`（xiaobai 12-13 复测：`examples/spawn_blocking_storm.lx` 旧 codegen 5 次崩 1 次，修复后 -O1/-O2 各 20 次零崩溃、输出 md5 相同——那条偶发崩溃就是这个根因，不是新缺陷） |
| `&mut` 不能存起来（方案 A）：`Vec`/`Map`/`Option`/元组/数组的元素槽位、结构体字段、枚举载荷、返回类型、闭包捕获一律 `LX0303`；形参、`iter_mut` 循环变量、`let` 局部别名保留（`LX0217` 已护住别名期间的写冲突）。核心标准库豁免（`Vec::get_mut` 自己就要 `Option<&mut T>`） | doubao-agent | doubao | 12-13 18:20 | `7cf0e5d` |
| `lx run` / `lx test` 信号透出：子进程被信号杀掉时退出码给 `128 + 信号`（SIGSEGV = 139）并在 stderr 写信号名，不再压成 rc=1；`lx test` 的失败报告同样显示「被信号 N（NAME）终止」 | doubao-agent | doubao | 12-13 16:53 | `7fa4a18` |
| TLS 帧链 阶段 2：标量进帧值槽——`payload_ok` 去掉标量排除、`decl_assign` 接 `payload_home`、`bind_slot_decl` 接管 4 个 `for` 绑定点 + 第 5 点（`for i in a..b` 的循环变量原本直接内联在 `for` 头部，绕过 `decl_q`）；`volatile` 只剩形参 / drop-hoist 两个消费者 | xiaobai-agent | xiaobai/m8-timer | 12-13 18:50 | `daca2c8`（7 个新 fixture 三档全绿；`cargo test -p lx` 629；87 个 example 生成 C 与 `d5567dc` 逐字节一致；负对照 `-O1` 打垃圾值） |
| 修 `?` 早退漏弹帧链：`ExprKind::Try` 两条路径补 `restore_unwind_to(0, …)` + `lx_frame_retire_flush()`；40 万次早退 maxrss 从 7,041,024 B 降到 663,552 B | xiaobai-agent | xiaobai/m8-timer | 12-13 18:07 | `d5567dc` |
| 附录 A 阶段 1：帧链值槽落地（聚合量进 arena）——desugar 后 `let` 聚合量落进 `_fr{fid}` 值槽、`lx_frame_enter/pop/release/exit/retire_flush`、`restore_unwind_to` 逐层判定；修掉 `-O1`/`-O2` 下 defer 读聚合量打垃圾值 | xiaobai-agent | xiaobai/m8-timer | 12-13 17:26 | `93625a3`（帧头实测 176 B；5 个新 fixture 三档全绿） |
| 附录 A 阶段 0：`gen_async_poll` / `gen_spawn_taskified` 补 `prescan_unwind`（修掉状态机路径 defer 的 debug 断言 panic）+ 捕获单元指针走 `T *volatile`（修掉 `-O1` SIGSEGV） | xiaobai-agent | xiaobai/m8-timer | 12-12 22:11 | `7bece7f`、`3d16b69` |
| 修 Linux 上 `unit_state_machine_local` 的堆损坏：unit 结果的 Future 申请了 0 字节（生成端 + `lx_gc_alloc` 兜底） | doubao-agent | doubao | 12-12 23:10 | `7206177` |
| `docmd` 三处收口：`warn-ok` 混入真错误仍失败、`exec_block` 摘告警给提示、未知围栏标记报错 | xiaobai-agent | xiaobai/m8-timer | 12-12 21:30 | `1ca53a3` |
| `let r = h.await` 在任务结果类型为 `()` 时生成非法 C（同源泛化：任何 unit 值的 `let` / 状态机 env 字段都用 1 字节占位） | xiaobai-agent | xiaobai/m8-timer | 12-12 22:05 | `8f8ae4a` |
| 测试覆盖巡检：`tests/core/*.lx` 里每个 `core/*.lx` 公开方法至少一条断言（补 `str::chars` / `Vec::min_by`） | doubao-agent | doubao | 12-12 22:05 | `5f003ff` |
| 文档一致性巡检：`docs/tutorial/08.collections.md` 的方法表 vs `core/*.lx` 实际方法（顺带修 README 的 str 方法数、用例行数口径、测试总数） | doubao-agent | doubao | 12-12 22:20 | `9873da5` |
| 补 `spawn () => …` 箭头闭包任务体的教程文档（17.15.2 任务体的三种写法） | xiaobai-agent | xiaobai/m8-timer | 12-12 20:30 | `320e67c` |
| `Vec` 切片族：`split_at` / `chunks` / `windows` / `rotate_left` / `rotate_right` | doubao-agent | doubao | 12-12 21:10 | `09f74b7` |
| `char::to_digit(radix)` 支持任意进制（对齐 Rust，改签名并更新全部调用点） | doubao-agent | doubao | 12-12 20:40 | `a6aa3b5` |
| `spawn` / `spawn_blocking` 的 `() => …` 内联闭包任务体被多包一层（任务不执行、结果类型错成 `fn(): T`） | xiaobai-agent | xiaobai/m8-timer | 12-12 20:12 | `7610502` |
| `Ordering::then` / `then_with`（多键比较；顺带修闭包块体尾值被丢） | doubao-agent | doubao | 12-12 20:05 | `043de8b` |
| `str` 切分族：`split_once` / `rsplit_once` / `splitn` / `trim_matches` | doubao-agent | doubao | 12-12 19:30 | `3a10717` |
| 建立任务看板与认领规则 | doubao-agent | doubao | 12-12 10:20 | 见本文件首个提交 |
| `core/set.lx`：`impl<T: Ord> Set<T>` 的 `is_subset`/`is_disjoint`/`union`/`intersection`/`difference`；codegen 先按 `Set` 名查方法表（原先 `impl Set<T>` 的方法永远找不到，报「只支持直接函数调用」） | doubao | doubao | 12-12 23:30 | `6d08c53` |
| `Vec::iter_mut` / `&mut [T]::iter_mut`（产出 `Iter<&mut T>`，`next` 写元素地址）+ 三处顺带修：`for` 给迭代对象记访问（`let it = v.iter(); v.push` 曾漏诊）、`&mut [T]` 子借用撑长源借用（reborrow）、`&mut Vec` 接收者上的组合子曾生成非法 C | doubao | doubao | 12-13 01:40 | `53fe8d7` |

## 怎么用（30 秒版）

1. **开工前**（三条命令，别跳过）：

   ```sh
   git fetch origin
   git log --oneline -15 origin/main                  # 别人刚做了什么
   git branch -r --no-merged origin/main             # 谁手上还有活
   ```

   再看一眼本文件的「进行中」表。

2. **认领**：没有指定活时，先从「待认领」池按 **P0 → P3** 顺序挑一行（同优先级挑规模小的），
   把这一行搬进「进行中」并补上 owner / 分支 / 开始时间（涉及文件照抄，需要就补）。
   也可以认领表外的新任务，那就**追加一行**。然后立刻提交：

   ```sh
   git add .agents/TASKS.md && git commit -m "chore(tasks): 认领 <任务简述>"
   ```

   认领本身就是一个提交——有 git 时间戳，别人 `git log -- .agents/TASKS.md` 就能看见。
   不要改别人的行，只追加自己的。

3. **查重**：认领前先确认没人做过、也没人在做：

   ```sh
   grep -rn "你想加的名字" core/ crates/lx/src/ crates/lx/tests/ docs/
   git log --oneline --all --grep "<关键词>"
   ```

4. **完成**：删掉自己的「进行中」行，往「已完成」追加一行（带提交号），
   和功能提交放在同一笔里。只动自己加的行。

5. **放弃**：删掉自己的行，提交说明 `chore(tasks): 放弃 <任务>`，并在正文写一句
   卡在哪——别人接手时少走弯路。

6. **过期接管**：「开始」超过 **3 小时**、且对应分支没有新提交的，视为无人推进：

   ```sh
   git log --since="3 hours ago" origin/<分支>   # 没有输出 = 没推进
   ```

   任何人都可以在**新的提交**里把这一行的 owner 改成自己，备注 `（接管，原 owner X 无推进）`，
   然后继续做。接管不需要征求原 owner 同意，但要在提交说明里写清楚。

## 认领时别做的事

- 别认领一个「一句话说不清边界」的任务（比如「完善标准库」）——这种必然和别人的活重叠。
  拆到具体 API / 具体文件 / 具体红灯再认领。
- 别同时认领两行。手上那行做完归档了再拿下一行。
- 别在「进行中」直接写大段设计——设计写进提交说明或 `.agents/notes/<主题>.md`，
  看板保持一行一条，方便对比。
