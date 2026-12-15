# 任务看板（多 agent 并行开发用）

这个文件是**索引**，不是权威状态。权威状态永远是 Git：分支还在不在、有没有新提交。
两边不一致时以 `git branch -r --no-merged origin/main` 和 `git log` 为准。

**硬规则见 [`AGENTS.md`](../AGENTS.md) 的「任务认领：别做别人已经在做的事」，这里只放清单和格式。**

## 进行中

| 任务 | owner | 分支 | 开始 | 涉及文件 |
| --- | --- | --- | --- | --- |
| 教程通读精简：删掉编译器 / 运行时内部实现外泄（GC 停世协议、`lx_rt_*` 执行器、waker/poll、对象头档位表、spill 堆收集、符号 mangle、C 侧发射细节）、开发里程碑标记（`（M2）`/`（§18.1 前提，v0）`/`C11.4`/`§9.4`）、版本演进痕迹（`适用版本 v0.51`、`按 v0.36 之后持续更新`）、重复叙述（20.5 与 6.9 的 `lx test` 长段）。「已知边界」/「当前限制」压成一句「注意」。尺度：温和，只动叙述与标记，**所有 ` ```lx ` 代码块与行尾输出注释全保留**，预计减 700–800 行（约 10%）。重灾区 19 并发（约 -400）/ 18 运行时（约 -100）/ 17 资源（约 -50）/ 08 集合 / 13 所有权 / 02 语法 / 07 控制流 / 20 工具链 / 21 附录，按章节分批提交 | tutorial-trim-agent | wb/tutorial-trim | 12-14 13:10 | `docs/tutorial/*.md`（19 / 18 / 17 / 08 / 13 / 02 / 07 / 20 / 21 / 00） |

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
| P3 | 无 FFI：`extern fn` / 裸指针在代码里没有生成路径，DESIGN §24 把「闭包与 FFI 交互」「FFI 函数指针兼容」「FFI 线程注册注销」列为待定 | 大 | `crates/lx/src/parser.rs`、`sema.rs`、`codegen.rs`、`docs/design/DESIGN.md` | 12-13 全局差距盘点新增；设计先行：先定 ABI、裸指针所有权（`share` 推导见资源规范 §17）与线程注册协议，否则生成非法 C。**12-14 MoonBit 调研给出现成蓝本**（不另立条）：`extern "c" fn f(a: T) -> R = "symbol"` 的重命名形态（MoonUI 靠它给 C 符号统一加前缀避免污染）+ `#borrow(path, mode)` 借用契约注解，后者声明「C 侧只借用、不保存指针」，于是能安全递出 `&str` 底层缓冲而不必转移所有权——正是 lx 保守 NLL 近似缺的「人替编译器补信息」出口，建议一并写进 ABI 设计；lx 后端本就吐 C99，FFI 成本显著低于 LLVM 系实现 |
| P3 | 包管理只有本地路径依赖：`lx.toml [deps]` 是别名→目录，无远程 registry、无包发布、无版本解析（`semver.rs` 只做版本比较） | 大 | `crates/lx/src/manifest.rs`、`semver.rs`、`lockfile.rs`、`newpkg.rs` | 12-13 全局差距盘点新增；设计先行：仓库协议、依赖解析与校验、离线缓存；本地依赖已够教程用，不阻塞前面的语言能力 |
| P3 | GC 无分代、无压缩/移动、无真正 safepoint，根是词法作用域式（教程 18.runtime.md:65、DESIGN §13–20） | 大 | `crates/lx/src/codegen.rs`（内嵌 runtime）、`docs/design/DESIGN.md` | 12-13 全局差距盘点新增；当前自适应阈值已缓解存活堆大的场景，先确认是否真需要，别为「完整」二字过度设计；要动先出设计稿 |
| P3 | `async drop` 未定：资源规范 v1.1 的 11.2 三个未解难题仍未解，当前 `drop()` 不 `await`、清理阶段不可取消（规范 1703 行） | 大 | `crates/lx/src/sema.rs`、`codegen.rs`、`docs/design/流星语言资源、异步与并发设计规范-v1.1.md` | 12-13 全局差距盘点新增；规范已明确 v1.1 不解决，要动先出设计稿；否则在文档里写「永久限制」把预期钉死，别悬着 |

| P2 | `examples/` 的 md5 门禁不可靠：`lx build --emit-c` 输出依赖哈希迭代顺序，同一份二进制连跑两次 md5 也不同（多个 `lx_*_poll` 的发射顺序会变） | 小 | `crates/lx/src/codegen.rs`、`AGENTS.md` | 门禁口径已改为「旧/新 codegen 各生成 → `cc -O1` 编译 → 跑 → 比对 stdout + 退出码」（2026-12-13：75 个 example 全部一致）。**已量化**：`lx build examples/race.lx --emit-c` 同一二进制连跑 8 次拿到 8 个不同 md5，差异全在 `lx_*_poll` 的前置声明与定义顺序——根因是 `poll_cache: HashMap<String, (String, usize)>` 的迭代顺序。要根治就把 `poll_cache` / `lambdas` 等依赖 HashMap 迭代的发射点换成有序容器（`BTreeMap` 或按字母序排一遍） |
| P3 | 属性测试（QuickCheck）：`check(prop, count, seed)` 自动生成输入、`report` 找反例，需 `Arbitrary`/`Shrink`/`Debug` 生成器体系 | 大 | `core/`（新 `quickcheck` 模块）、`sema.rs`/`codegen.rs` | 12-13 MoonBit 测试机制对比新增；设计先行，生成器 + 收缩 + 反例报告 |
| P3 | 增量编译（热编译）：`lx build` 每次全量跑 lexer→parser→sema→codegen，无缓存层；改一个函数重编整个文件。设计先行：模块级依赖图（改 A 不重编 B）、sema 结果缓存（类型推导不重复跑）、codegen 产物缓存（C 输出不变就不重发 cc）。bench 脚本 `examples/bench/bench.sh` 已就位，当前只能测冷编译（全量），热编译支持后可对比增量收益 | 大 | `crates/lx/src/main.rs`、`module.rs`、`sema.rs`、`codegen.rs` | 12-14 bench 需求新增；设计先行：模块依赖图怎么建（import 链）、sema 缓存粒度（函数级 vs 文件级）、codegen 缓存 key（源码 hash vs 产物 hash）；不阻塞现有功能，但能显著改善开发体验 |
| P1 | `try { … } catch { … }` 表达式：局部捕获 panic。现在 `?` 只能在返回 `Option`/`Result` 的函数里用，`fn main`、测试驱动、事件循环这类拿不到返回类型的边界只能让 panic 直接终止 | 中 | `crates/lx/src/codegen.rs`（复用降落垫）、`sema.rs`、`docs/design/SPEC-CORE.md` | 12-14 MoonBit 借鉴评估新增。**基建已在**：codegen 已有 `lx_setjmp`/`longjmp` + `lx_unwind_top` 帧链 + 块级降落垫，`panic` 路径会按块作用域由内向外跑 `defer`/`drop`（已知限制 7），本条等于把内部机制开放成语法，成本远低于一般「加错误机制」。**定位要说清**：这是 Result 主线之外的兜底入口，对齐「系统接口分层」v1 已定案的「错误一律 `Result` 为主、`panic` 成对便利入口」，不是给常规错误开第二条路——常规失败仍走 `Result` + `?`。`catch` 臂建议复用现成 `match` 管线（MoonBit 正是 `catch { e => e.msg() }` 的匹配臂形状）。验收：panic 路径能取到消息、块内 `defer` 照常展开、`--split` 产物与整段一致。坑：捕获点之后局部量的可见性依赖已有的值槽/`volatile` 规则（TLS 帧链设计阶段 3），新降落垫必须走同一条，否则 `-O2` 下读回寄存器残值 |。**口径已定：见 `docs/design/流星语言错误路径设计-v1.md`（12-15）**
| P1 | `errdefer <stmt>`：仅错误/panic 退出路径执行的清理（与 `defer` 对称） | 中 | `crates/lx/src/parser.rs`、`sema.rs`、`codegen.rs`（退出路径）、`docs/design/SPEC-CORE.md` | 12-14 vlang 借鉴评估新增（V 本身没有 `errdefer`，来自 Zig；这条记的是**缺它的实测代价**——`moonui-port-probe/COST-V.md` §5-③：V 侧只能「`mut committed` 标志 + `defer` 里判」手写，探针首版漏写 `committed = true`，`defer` 在**正常返回时**把刚建好的 3 行全关掉，15 条断言只有 3 条变红、前 11 条全绿，作者原话「不是写不出来，是写错了不报错」）。lx 已有 `defer` + panic 展开（帧链按块作用域由内向外跑 `defer`/`drop`），本条只是在同一批退出点上多挂一类「仅异常路径」的动作，与 P1 `try/catch` 共用降落垫。**建议与 `try/catch`、`or {}` 合成一份「lx 错误路径设计稿 v1」一次定清**，别分三次动 `codegen.rs` 的帧链。验收：错误路径跑、正常路径不跑；与 `defer` 混排的次序有明确定义；`--split` 与整段产物一致。坑：退出点求值 vs 语句点实参快照的问题同已知限制 7，要和 `defer` 一起定口径 |。**口径已定：见 `docs/design/流星语言错误路径设计-v1.md`（12-15）**
| P2 | `expr or { … }` 就地兜底块：把「传播 / 就地处理」写在一个表达式里 | 中 | `crates/lx/src/parser.rs`、`sema.rs`、`codegen.rs` | 12-14 vlang 借鉴评估新增（V 的 `c.close_tree() or {}`、`x := f() or { return error(包装) }`；MoonBit 侧是 `try/catch`——两家独立收敛到同一个形状，说明是真需求）。补的是 lx 现在两头都不到岸的空档：只有 `?`，要求返回类型匹配，就地降级与改写错误都写不了（15.option-result.md 里 10 处全靠 `match` 展开）。块内要能拿到错误值（对齐 V 的 `err`）。与 P1 `try/catch` 同属错误路径设计稿，口径一起定。坑：`or` 块类型得与表达式类型可统一，`Result`/`Option` 两种目标的语义都要定 | 。**口径已定：见 `docs/design/流星语言错误路径设计-v1.md`（12-15）**
| P2 | 丢弃 `Result`/`Option` 静默通过；`let _ = expr` 通配在代码生成里不支持 | 小 | `crates/lx/src/sema.rs`（告警）、`codegen.rs`（通配 `let`） | 12-14 vlang 借鉴评估实测（在 main `35f6880` 上跑过）：语句位置裸写 `f()`（返回 `Result` 或 `Option`），`lx check` 全绿零告警；而想显式丢弃写 `let _ = 1` / `let _ = f()` 反而报 `LX0251 代码生成暂不支持复杂 let 模式`。**当前口径等于「隐式丢弃放过、显式丢弃写不出来」**。本条是错误路径设计稿里**可以先行的最薄一片**（不依赖语法新增）：先给「丢弃带错误/缺失语义的返回值」加告警，再把 `let _ =` 通配补上，等 `or {}` 落地才升级为强制。坑：告警得排除 `assert`/`print`/`close` 这类有意不管结果的调用，豁免名单口径先定 |。**口径已定：见 `docs/design/流星语言错误路径设计-v1.md`（12-15）**
| P2 | `pub(all)`：一键公开 struct 全部字段 / enum 全部变体 | 小 | `crates/lx/src/parser.rs`、`sema.rs` | 12-14 MoonBit 借鉴评估新增。MoonUI 用了 113 处，专治「跨包要能构造就得逐字段 pub」的样板（典型场景正是 FFI 适配层要构造 Core 的错误值、以及 `pub(all) struct FsEntry` 这类数据载体）。纯解析糖，展开成逐字段 pub 最省事。验收：`pub(all) struct P { x: i32 }` 的 `x` 跨包可读；`lx doc` 输出的签名里能看到实际可见性。与「黑盒/白盒测试」（P2）同属可见性体系，两条一起做划算；`pub(open)` 另见待决问题 | 
| P2 | `#derive(Eq, Ord, Display)` 注解式 trait 派生 | 中 | `crates/lx/src/sema.rs`（声明期展开成 impl AST）、`docs/design/SPEC-CORE.md` | 12-14 MoonBit 借鉴评估新增。MoonUI 79 处 derive **全是** `#derive(Debug, Eq)`，说明这就是最高频的那两个，lx 现在 Display/Eq/Ord 都得手写 impl（教程 12 章就是手写的）。建议照 MoonBit 在 sema 声明阶段展开成等价 `impl` 块，**不必动 codegen**；与已有的 `copy struct`（按声明推导能力）同一哲学。坑：`Ord` 要求字段全部可比较、`Display` 对多字段 struct 的默认输出格式要先定口径（否则 derive 出来的东西没法进 `print`）；带泛型参数的类型 derive 要跟着单态化走 | 
| P2 | 结构体函数式更新 `Type { ..base, field: v }` | 中 | `crates/lx/src/parser.rs`、`sema.rs` | 12-14 MoonBit 借鉴评估新增。MoonUI 的外观链靠它写稀疏覆盖（`Style::{ ..sparse_style(), font_size: Some(v) }`，只改这一格、其余原样保留），lx 现在构造 struct 必须写全字段，配 `Option` 字段时尤其累。**先定语义再动**：是「复制 base 再覆盖」（那就要要求 `copy`）还是「搬移 base 其余字段」（与移动语义冲突，会撞 `LX0201` 使用已移动的值）；`..base` 之后不得再出现同名字段。与 `m[k]` 下标、`Map::get` 一样属于「口径未定的语法」，别先写 parser | 
| P2 | 工具链 lint 线②：丢弃错误的行内豁免审计（照搬 V 侧 orlint 的三层机制）。① `lx doc --strict` 已落地归档（12-15），此条只剩 ② | 小 | `crates/lx/src/sema.rs`、新增 `crates/lx/src/lint.rs`、`.github/workflows/ci.yml` | 12-14 MoonBit + vlang 两轮评估合并登记，共用「先告警不阻断 → 存量补齐转门禁」机制；① pub 项缺文档告警已先行落地，见已完成表。`moonui-port-probe/OR-POLICY.md` 给了一套可直接落地的三层机器闸：行内标记要求丢弃错误的语句**同一行末尾**带 `// ok-to-drop: <kind>`（理由很硬：行号会漂，集中白名单文件里写 `ownership.v:288` 任何人插一行就指向别处，且「删一条豁免」与「新增一处丢弃」会互相掩盖）；kind 限 `cleanup` / `error-slot-taken` / `no-channel` / `logging` 四值，其中 `no-channel` 还要求同文件存在上报调用作补偿；**判据文件（`*_test.lx`、`tests/`）零容忍，带标记也红**；再加计数阈值——单点是例外，成片出现就是错误处理被系统性绕过。最合 lx 胃口的纪律：**白名单的目标是让自己的条目归零**。验收：先以告警形态进 `lx check`，不阻断 | 
| P3 | 泛型类型别名 `type Text[T] = Widget[T]` | 中 | `crates/lx/src/parser.rs`、`sema.rs`、`modnames.rs` | 12-14 MoonBit 借鉴评估新增，**自带一条现成的踩坑记录**（MoonUI 在 `declarative.mbt` 头注里详细记了为什么放弃）：别名是透明的，方法登记键是（所有者, 名），别名在登记前先被归一化回目标类型，第二个定义必撞重复定义错（**签名不同也拦不住，因为登记不看签名**）；且调用侧的限定符同样被擦除，`Button::new` 会静默命中 `Text::new` 的定义体。所以 lx 若做别名，**建议先只做「不参与方法登记」的纯书写别名**，别顺手开限定构造族；`impl Text` 支持与否要先定。**12-14 vlang 一轮已拆出安全子集**：不带方法的**函数类型别名**另立一条（见下方 P2），那部分不涉方法登记，可以先做；本条只留「带方法的具名别名」等设计 |
| P2 | 函数类型别名 `type EventCb = fn(ev: Event): bool`（从上面 P3 泛型别名拆出的安全子集） | 小 | `crates/lx/src/parser.rs`、`sema.rs`、`docs/design/SPEC-CORE.md` | 12-14 vlang 借鉴评估新增（V 有 `type EventCb = fn (ev Event) -> bool`，集中定义回调类型是它的常规写法）。**这是别名最安全的切入点**：函数类型不参与方法登记、不产生限定构造族歧义，正好绕开 MoonUI 在 `declarative.mbt` 头注里记的两个坑（别名归一化导致方法登记撞车、限定符被擦除导致静默命中别家定义体）。先只做「类型位置可替换」，**不要顺手给别名挂 `impl`**。与 P2 `#derive`、待决问题的可见性体系同属「减样板」一条线 |
| P2 | 集合初始化字面量：按长度 + 初值构造（V 的 `[]bool{len: n, init: false}`） | 小 | `core/vec.lx`、`crates/lx/src/sema.rs`、`codegen.rs` | 12-14 vlang 借鉴评估新增。lx 现状实测无任何 `len:`/`init:` 形态（SPEC §3 与 08.collections.md 全无），建位图/占位表/固定窗口只能 `Vec::new()` + 循环 `push`，或写死字面量。**优先做成 `core` 里的构造方法/组合子而不是新语法**（成本低的多的多，也不进 EBNF 而丢向后兼容性）；要动语法得先定与定长数组 `[T; N]` 字面量的关系。坑：非 `copy` 元素给不了统一初值（同 `fill` 要复制元素的口径），得配一个按下标构造的闭包形态才算完整 |
| P2 | `match` 臂里省略类型名的变体写法（V 的 `.row`/`.spacer` 等价 `Kind::Row`） | 中 | `crates/lx/src/parser.rs`、`sema.rs`、`docs/design/SPEC-CORE.md` §3 | 12-14 vlang 借鉴评估新增。V 里 `match k { .row, .spacer { true } else { false } }` 是真语法；lx 现在必须写全名（`Option::Some(x)`、`Shape::Circle { r }`），教程 10/15 章满屏全名。被匹配值的类型在 `match` 处已知，可安全推断。**依赖「期望类型向下传播到模式」这条链**，与已知限制 5（泛型不从返回类型反推）、P3 类型转换表是同一类基建，别单独硬做；有载荷的变体 `.Some(x)` 要一并支持才算完整 |
| P2 | `for i, v in xs` 双绑定（下标 + 元素） | 小 | `crates/lx/src/parser.rs`、`sema.rs`、`docs/design/SPEC-CORE.md` §3 | 12-14 vlang 借鉴评估新增。SPEC 的 `for_stmt` 只收单个 pattern（实测 `for i, x in v` 报 3 个错）；`v.enumerate()` 已可用但元素是元组、要写 `p.0`/`p.1`（08.collections.md:697 就是这个形状）。纯语法糖：展开成「`enumerate` + 元组解构」即可，前提是 `for` 的模式位置支持元组解构（`let (a, b) = …` 已支持，见 21.appendix §21.3）。与「`Iter` 缺 `chain`/`rev`/`step_by`」同属迭代体验线 |
> 表中 xiaobai 12-12 提的三条：`async fn main`、`lx run` 吞信号已完成，unit 文案仍在 P2（原文保留）。
> 其余候选来自 README「已知限制」逐条核对、本会话 `iter_mut` 的遗留（闭包 `&mut` 形参、逃逸收紧）、以及 CI/工具链现状。
> 12-13「距离完整语言还差什么」盘点：新增 9 条（P1 文件 I/O；P2 trait/整数/教程 match 措辞；P3 标准库广度/FFI/包管理/GC/async drop），备注标「全局差距盘点新增」；已在表的候选（如 P0 `&mut` 逃逸、Unicode、类型转换表）不重复登记。
> 12-13 同日把「标准库广度」1 条拆成 8 条：P2 argv/env/随机数/墙钟时间（可直接落地），P3 JSON/网络/子进程/系统接口分层设计稿（设计先行）。拆分后本盘点净增 16 条；文件 I/O 最小集仍在上面 P1，不因拆分重复。
> 12-14 MoonBit 借鉴评估（通读 MoonUI 工程，662 个 `.mbt` + `declarative.mbt`/`error.mbt`/`backend.mbt` 的取舍注释）：新增 6 条——P1 `try/catch`；P2 的 `T?` 后缀糖、`pub(all)`、`#derive`、结构体函数式更新、`lx doc --strict`；P3 泛型类型别名。另：FFI 的设计蓝本（`extern "c" … = "symbol"` + `#borrow`）**补进已有的 FFI 条备注**，不重复登记；`fn raise E`/`suberror`/`pub(open)` 的路线争议进「待决问题」（与「系统接口分层」v1 已定案的「错误一律 `Result` 为主」有张力，需作者拍板，未定前不动 `sema.rs` 类型表示）。
> 同次评估明确**不借鉴**的四项（别再提）：① C 风格 `for i = 0; i < n; i = i + 1`——lx 已有 `0..n`/`0..=n`/`..n`，不可能写错边界，加它是倒退；② 方括号泛型 `fn[B] …`——纯风格差异，lx 尖括号已铺满 `sema`/`codegen`/tree-sitter 语法与两个编辑器扩展，改一遍成本巨大收益为零；③ `pub extend X with Trait::{m}`——MoonBit 用它是为了绕过「trait 方法不自动进作用域」，lx 的 `impl Trait for Type` 已经把方法挂上类型，属冗余入口；④ trait 不是类型、无 `dyn`、走泛型静态分发——lx SPEC D-05 已是同一口径，两家判断一致，无需改动。
> 12-14 vlang（V）借鉴评估：材料主要来自本机 `moonui-port-probe/`（`COST-V.md` 361 行 + `ownership.v` 1023 行 + `OR-POLICY.md`，是跑通 15/15 断言、与 Zig/MoonBit 对照组同源可比的实测移植实验，比读官网硬）。新增 7 条——P1 `errdefer`；P2 的 `expr or {}` 兜底、丢弃告警与 `let _` 通配、函数类型别名、集合初始化字面量、变体短写法、`for i, v` 双绑定；`T?` 后缀糖已有（上轮登记，V 独立佐证，补了注）。两处按「不重复登记」原则**改写已有条而不是新建**：orlint 式容错审计**并入 `lx doc --strict`**（同一套告警转门禁机制），泛型别名**拆出函数类型别名安全子集**；`errdefer`/`or {}`/`try/catch` 三条建议合成一份「lx 错误路径设计稿 v1」（同一批评改 `codegen.rs` 帧链的活）。
> 同轮明确**不借鉴**的 V 特性（别再提）：① `mut` 传播（接收者 + 调用处显式 `mut`）——V 自己算过账：这套语法噪音让框架比 Zig 版多 84 行、贵 14%，闭包省下的跳板全吃回去还倒欠（`COST-V.md` §5-⑥），lx 现有 `&mut` 借用更好；② 默认 boehm GC 的「销毁不还内存」——§8.4 结论是「确定性释放这条 V 没解」（默认下 `free()` 是空操作、实测 free 后仍读到 42，`-d gcboehm_leak` 被 v3 直接拒），lx 自研 GC + `MustClose`/`drop` 是更对口的答案；③ `-enable-globals` 实验开关——lx 已有 `global_let`（SPEC §3）且顶层 `mut` 直接表示线程受限全局，不需要开关，**这条 lx 领先**；④ `-os`/`-arch` 一条命令交叉编译——差异在 V 自带 tcc 与预置 sysroot（且它 linux arm64 也不支持），lx 同样生成 C 交给系统工具链，属外部工具链问题不是语言层能给的；⑤ 0.035s 编译速度——是单遍、无依赖解析的架构结果，不是语言特性，lx 对应项是已登记的 P3 增量编译。

## 待决问题（要作者拍板，不能认领）

- 借用检查的「逃逸近似」要不要细化到真正的 NLL（在 `match` 解构、解引用转手处记录 carrier 访问）。
  现在是保守近似，会多报。收紧力度已定：`&mut` 一律不可存储（`LX0303`，见已完成表），
  放开要等显式生命周期（`&'a mut T`）——那时才谈 `Vec<&'a mut T>`。
- `Vec::sort_by` 收的是布尔谓词，Rust 同名方法收 `Ordering`——要不要改名对齐（`sort_by` 保留、
  另给 `sort_by_cmp` 已是现状的折中）。
- `Set` 是否要从内置迁到 `core/set.lx` 自写（现在全靠代码生成的特殊处理）。
- `Map::get(k) -> Option<V>` 要不要做：按值给要求 `V: Copy`，否则得给 `Option<&V>`（借用进 `Option` 又是一整套规则）。
- Unicode 排进 v1 还是 v1.5：影响 `str` 下标、`char` 宽度、`split` 语义，定了才好排 P3 那条；也决定 P2 整数类型里 `char`/`u8` 的口径怎么收。
- 包管理要不要做远程 registry：本地路径依赖已够教程与 examples，做 registry 是多轮大工程；定 v1 不做的话，把「本地依赖」写成永久能力边界即可。
- 错误处理要不要从 `Result` 路线扩到「具名错误类型 + 效应标注」（MoonBit 的 `fn() raise UiError`、
  `suberror`）。MoonUI 全库 `raise` 出现 2639 处、`raise UiError` 941 处，是它最核心的机制：
  错误类型进签名、编译期可见，尤其**闭包能带错误位**——现在 lx 的 `v.map(f)` 里 `f` 想失败
  就得手写 `Result` 再手工 flatten，组合子生态被这一条卡住。但「系统接口分层」v1 已定案
  「错误一律 `Result` 为主、`panic` 成对便利入口」，引入 `raise` 等于改主线口径；`suberror`
  还要动类型系统 + `?` 的隐式转换 + 单态化命名（错误位得进 mangle）。可参考的既有机制：
  lx 已有 `fn → fn mut` 协变，能类比做 `fn → fn raise E` 的子类型关系。
  **要作者拍板**：维持 Result 路线 + 补 try/catch 兜底（已登记 P1），还是走具名错误路线？
  折中备选：不上 effect，只允许 `Result<T, 自定义 enum>` 并在 `?` 处做一次 `From` 式转换，
  可拿到分层库的大部分收益。**未定之前不要动 `sema.rs` 的类型表示。**
  12-14 vlang 一轮的补充证据（影响上面那个选项集）：V **没有** effect 标注，只有 `!` 类型 + `or {}` 兜底，也没有 `errdefer`；实测下来「就地兜底 + 显式丢弃」这套轻量组合已能覆盖分层库的大部分需求，而 `raise` 的边际收益主要在**闭包带错误位**那一块。所以拍板时可以把「先做 `or {}` + `errdefer` + 丢弃告警（均已登记），后议 `raise`」当成一个独立选项——前者不动类型表示，不跟本条最后一句冲突。
- `pub(open)`/默认 sealed 的 trait 可见性要不要引入：MoonBit 用 `pub(open) trait Backend` 显式
  表达「欢迎第三方实现」、内部 trait 默认封闭，对框架类库是刚需；但 lx 当前 trait 一律可实现，
  收紧是破坏性变更（存量 `impl` 会报错）。与上面 `pub(all)`（已登记 P2）合起来才是完整的
  可见性体系，建议一并拍板再动。

## 已完成（保留最近 20 条，更早的删掉）

| 任务 | owner | 分支 | 完成 | 提交 |
| --- | --- | --- | --- | --- |
| CI 两条跨平台假红收尾（Windows `参考手册与源码一致`、Linux `单元测试`）：① `const TEMPLATE = include_str!("refgen_template.md")` 把字节原样嵌进二进制，`core.autocrlf` 下模板是 CRLF，生成物整篇带 CRLF（实测 `gen.reference.md` 含 275 个 CRLF，按行归一后与仓库 746 行完全一致）——加仓库根 `.gitattributes`（`* text=auto eol=lf`），模板改走 `template()`（`OnceLock` + CRLF→LF），`module.rs` 内嵌 `core/*.lx` 一并归一；② LP64 上 `int64_t` 是 `long`，`printf("%lld", int64_t)` 触发 `-Wformat`，而 `int_widths_run` 断言 stderr 无 `warning:`——i64 打印实参统一加 `(long long)`。顺带补可观测性：`test` job 加 `if: failure()` 上传 `diag-<os>`（`gen.reference.md`/`test.log`/`git status`），`refgen` 三处错误返回走 `emit_fail()` 并发 `::error::` 注解（私有仓库 job 日志需 admin，403）。验证：七 job 全绿（run `49442603629`），本地 765 passed / 22 套件 | doubao-agent | doubao | 12-15 10:05 | `e92d775` |
| 修 `T?` 暴露的两处 codegen：① `&Option<T>`/`&Result<T,E>` 上调内建方法（`is_some`/`is_none`/`unwrap_or`、`is_ok`/`is_err`/`unwrap_or`）按 `by_ref` 先解一层，不再生成 `(v_r).tag` 非法 C；② 定长数组当枚举载荷：`emit_enum_tag`/元组 typedef 字段改用 `payload_field_decl` 保留维长，新增 `enum_ctor`（数组载荷落语句表达式逐字段赋值/`memcpy`），`decl_assign` 与 let 的数组分支改「字面量花括号、其余声明+`memcpy`」，会复制载荷进临时量的方法（`unwrap_or`/`unwrap_or_else`/`expect`/`ok`/`err`/`ok_or`/`ok_or_else`）对数组载荷报 `LX0251`。验证：`tests/core/option_suffix.lx` 追加数组字面量/变量构造与解构，`tests/option_suffix.rs` 新增 2 例（引用接收者实跑输出、数组载荷构造/解构/字段拷贝 + `unwrap_or` 负向），772 项测试全绿；教程 15.1、README 计数同步 | workbuddy-agent | wb/opt-codegen | 12-15 10:20 | `fa67645` |
| `T?` 后缀糖：类型文法改为 `type = type_core [ "?" ]`，`str?`/`Vec<i32>?`/`(i32, str)?`/`Vec<i32?>`/`Option<i32?>` 在解析期直接归一成 `Type::Path{path:["Option"],args:[T]}`，不新增 AST/类型变体（sema/codegen/mangle/LSP 零改动）；`?` 贴紧左侧最近的类型（`&str?` = `&Option<str>`、`fn(): i32?` 返回 Option，可选借用/函数写 `(&str)?`/`(fn(): i32)?`），连续 `??` 报 LX1006 并引导写 `Option<Option<T>>`，表达式 `?` 传播不变。验证：`tests/core/option_suffix.lx` 覆盖返回/let/字段/泛型实参/元组/fn 返回位/Option<fn>/双层/impl/传播，`tests/option_suffix.rs` 5 例（运行输出、fmt 保留糖且幂等、`??` 负向、优先级正反例、doc 渲染展开）。文档：SPEC-CORE §3.4 EBNF、教程 15.1、README 语法要点与计数（770 = 634 + 136）、refgen 模板 §22.2 重跑 reference。五条门禁全绿 | workbuddy-agent | wb/option-suffix | 12-15 09:45 | `11547a6` |
| 惰性 `Iter` 补适配器 `rev()`：句柄没有反向游标、上游长度也未知，所以构造期就把上游整条抽进内部 `Vec<T>` 缓冲再按下标倒着吐（结果同 Rust `iter().rev().collect()`，代价 O(n) 时间与内存，`rev().take(3)` 也会先抽完整条链）。codegen 状态 `{lx_vec_T buf; int64_t i}`，`pre` 里 `while (up.nx(...)) push`，`next` 体 `if (s->i < 0) return false; *out = buf.data[s->i]; s->i -= 1;`；sema 无参校验（多传报 `LX0210`），`is_iter_expr` 白名单补 `rev`（`for` 里直接用不误报 `LX0251`）。回归 `tests/core/iter_rev.lx`（25 行：基本倒序/`nth`/`last`/`collect`/空链/结构体元素/叠 `map`、`flat_map`、`chain`、`step_by`、`take`/`rev().rev()`/手写 `next`）+ `core_std` 断言 + codegen 单测；GC 压测 20 万次建链（`runs=128`）输出正确、峰值 262KB；教程 §8.12 方法表/示例/注意事项（标注「唯一不惰性的适配器」）与 README 计数（756 = 628 + 128）、能力表、已知限制 16 同步；`--split` 切 7 单元一致 | doubao-agent | doubao | 12-15 00:40 | `14769d2` |
| `lx doc --strict`：pub 项缺 `///` 文档注释告警（W0120），走 stderr、**不阻断**（退出码仍 0、手册内容不变）；把 docgen 的行收集抽成公共 `doc_block_above`，生成与 lint 共用「紧邻 doc 块」口径（属性行不断开、`////` 断开、空 `///` 算显式占位）。走 lexer token 找 `pub` 起点，不碰 parser/AST，trait 这类无 span 项也能定位；覆盖顶层 pub fn/struct/enum/trait/const/let 与 impl 内 pub 方法。13 条 docgen 单测 + `doc_strict.rs` 3 条端到端；CLI USAGE / README / 教程 20.4 / 21.appendix W 码表同步，重跑 reference 生成器纳入 W0120。五条门禁全绿。 | workbuddy-agent | wb/doc-strict | 12-15 08:45 | `0cc93a7` |
| 放开窄整数 `impl`：`impl i8`/`i16`/`u8`/`u16` 不再报 `LX0251`（`codegen` 的 `builtin_impl_cty`/`builtin_impl_key_cty` 双向表补窄类型 + 报错文案改写），`self` 按真宽度（C 侧 `uint8_t v_self`）、返回值留在本类型、同名方法只管本类型且仍可承接内建方法；`isize`/`usize` 继续拦（与 `int64_t` 同型，调用点反推不出 impl 表键，硬放会错调 `impl i64`），`impl Ord for u8` 仍 `LX0249`。回归：`tests/core/int_widths.lx` 四个宽度各一条方法调用 + 链式/容器元素/结构体字段接收者；`int_widths.rs` 新增 isize/usize/Ord 三条负向锁；`codegen` 单测从「拒绝折叠标量」改成「窄整数真宽度」+「isize/usize 仍拒」。文档：README S3/已知限制、教程 04/09、SPEC 宽度与 impl 白名单两处。顺带刷新 `22.reference.md`（main 上 `a9cfcc5` 加了 `--ignored` 等 CLI 但没重跑生成器，`reference --check` 本来就是红的） | xiaobai | xiaobai/int-impl | 12-14 23:35 | `fb40aae`（+ 归档） |
| 惰性 `Iter` 补适配器 `flat_map(f)`：每个元素摊成一条子迭代器再逐个掏空（同 Rust），子链为空跳过。sema 从闭包体反推返回值，要求 `Iter<U>`，`U` 即链的元素类型，返回别的类型报 `LX0211`（非闭包同码，每种情况只一条）；codegen 状态 `{上游句柄; 当前子句柄; 闭包; has}`，`has` 为真先取子链、取空才向上游要下一个元素换新子链；`is_iter_expr` 白名单补 `flat_map`（`for` 里直接用不误报 `LX0251`）。顺带补 `peek_ty` 的 `iter()`/`iter_mut()` 句柄类型，块体闭包 `(row) => { row.iter() }` 才推得出来（块里 `let` 新 `Vec` 再 `iter()` 仍推不出，错误文案写明改法）。回归 `tests/core/iter_flat_map.lx`（21 行）+ `core_std` 断言 + codegen 单测，教程 §8.12 方法表/示例/注意事项与 README 计数（748 = 623 + 125）、能力表、已知限制 16 同步；四门禁全绿，22 个教程 docs gate 0 失败，`--split` 切 7 单元一致 | doubao-agent | doubao | 12-14 23:40 | `fed6adb` |
| 把 vlang（V）借鉴评估登记进看板：材料主要是本机 `moonui-port-probe/` 的实测移植（`COST-V.md`/`ownership.v`/`OR-POLICY.md`，15/15 断言跑通，与 Zig/MoonBit 同源可比）。新增 7 条——P1 `errdefer`；P2 的 `expr or {}` 兜底、丢弃 `Result`/`Option` 静默通过（**本会话实测复现：`lx check` 全绿零告警，而 `let _ = 1` 反而报 LX0251**）、函数类型别名、集合初始化字面量、`match` 变体短写法、`for i, v` 双绑定。按「不重复登记」原则**改写而非新建**两处：orlint 式容错审计并入 `lx doc --strict`（合成「工具链 lint 线」一条）、P3 泛型别名拆出函数类型别名安全子集；`errdefer`/`or {}`/`try/catch` 注明应合成一份错误路径设计稿。`T?` 条补 V 独立佐证；待决问题的错误处理条补上「V 无 effect 也能走通大部分分层需求，可先做轻量三件、后议 raise」的新选项。另记 5 项**明确不借鉴**（`mut` 传播贵 14%、默认 boehm 无确定性释放、`-enable-globals` lx 已有且领先、`-os/-arch` 属外部工具链、编译速度非语言特性）。本轮只改看板，五条门禁全绿，35 条候选列数校验通过 | loomy | docs/tasks-vlang-notes | 12-14 21:20 | `dbdf8ed` |
| 把 MoonBit/MoonUI 借鉴评估登记进看板：通读 MoonUI（662 个 `.mbt`）后新增 6 条候选——P1 `try/catch`（已核到 codegen 有 `lx_setjmp`/`longjmp` + 帧链 + 块级降落垫，基建已在，成本意外地低）、P2 `T?` 后缀糖 / `pub(all)` / `#derive(Eq,Ord,Display)` / 结构体函数式更新 / `lx doc --strict`、P3 泛型类型别名（连带录入 MoonUI 记录的「别名被归一化导致方法登记撞车」踩坑结论）。FFI 蓝本（`extern "c" … = "symbol"` + `#borrow`）按「不重复登记」原则**补进已有 FFI 条备注**；`fn raise E`/`suberror`/`pub(open)` 三项与「系统接口分层」v1 已定案的「错误一律 Result 为主」有张力，放进**待决问题等作者拍板**并写明未定前不动 `sema.rs` 类型表示。表下注记额外记下四项**明确不借鉴**及理由（C 风格 for、方括号泛型、`pub extend`、无 `dyn`），防止后人重复提案。修一处表格坑：备注里的 `///` 占位标记含竖线会把表格切断，改为文字描述；纯文档改动，五条门禁全绿 | loomy | docs/tasks-moonbit-notes | 12-14 20:56 | `6b3d17e` |
| LSP 自动补全 `textDocument/completion`：取光标前缀，收集关键字(38)+内建类型/函数(39)+当前文档符号，过滤/去重/截断 100 条，返回 CompletionList；通告 completionProvider(trigger=[":"])。关键字词表单测反查 lexer::keyword 抗漂移（keyword 放宽到 pub(crate)）。4 新单测，LSP 22 个全过；教程 20.3 同步 | loomy | ref/lsp-doc-enhance | 12-14 20:35 | `494bc44` |
| LSP 查找引用 + 重命名：references 遍历所有打开文档的词流（idents 只含 Tok::Ident）收集同名 span、按 uri+偏移排序返回 Location[]；rename 生成 WorkspaceEdit{changes}，空 newName 回 null；通告 referencesProvider/renameProvider。4 新单测（跨文档查找/批量编辑/能力通告），LSP 25 个全过。v0 局限写进教程 20.3：纯词法匹配、只覆盖已打开文档 | loomy | ref/lsp-doc-enhance | 12-14 20:38 | `320209f` |
| `lx doc` 手册开头生成目录（索引页）：收集各文件文档段后 build_toc 从 `## file`/`### 签名` 标题抽两级目录，slug() 按 GitHub 规则生成锚点、重名追加 -1/-2；从已生成标题反推目录、零侵入 emit_items。4 新单测，docgen 9 个全过；教程 20.4、README 同步 | loomy | ref/lsp-doc-enhance | 12-14 20:42 | `c7f756b` |
| 22 章 CLI/环境变量/退出码三段改为自动抽取：`refgen.rs` 新增 `parse_usage_sections`，从 `main.rs::USAGE` 常量按「子命令/环境变量/退出码/示例」四锚点切三段、dedent 掉公共缩进后原样搬进 text 块（即 `lx --help` 同一份文案，改帮助即同步）。消除了旧手抄段与 USAGE 的参数出入（build --c/--locked/--bin、test --filter/--list 等），并补上手抄版整段缺失的退出码表；22.11 退出码为新增节，原自检节顺延 22.12。新增 2 个纯函数单测（切三段/缺锚点报错），refgen 共 9 单测；五条门禁全绿，纳入 `reference --check` | loomy | ref/cli-autogen | 12-14 20:15 | `a115b7e` |
| 补齐整数宽度：`i8`/`i16`/`u8`/`u16` 落真宽度（`int8_t` 等）、`isize`→`int64_t`，`usize` 不动；同型算术按 2^N 回绕（含一侧是字面量：`200u8*2` 得 144）、到窄类型的 `as` 为掩码截断而非实现定义、`println` 按符号扩展；字面量超出目标范围在语义阶段报新码 `LX0304`（`u32`/`i32`/`i64` 一并收口，不再涋到 clang 警告）。真宽度暴露的接口缺口一并补：数组字面量/重复、元组、`match` 与模式里的窄字面量、标量方法白名单、`abs`/`pow` 回绕、`for` range 不把计数器落窄。回归 `tests/core/int_widths.lx`（51 行）+ `tests/int_widths.rs`（5测试，含 11 个 `LX0304` 负例与 `char as u8` 仍 `LX0235`）；未放开窄整数 `impl`（`LX0251`）、Unicode、32 位、FFI。门禁 727 全绿、clippy 与 main 基线去行号净增 0 | xiaobai | xiaobai/int-widths | 12-14 23:10 | `1ba69b7`（合入 `484b9fb`） |
| 测试属性 `#[ignore]` + `--ignored`（对齐 cargo）：默认跳过并汇总报 `N ignored`、`--ignored` 只跑被忽略的；`--list` 补注「忽略」、`--list --ignored` 只列它们；`--filter` 只命中被忽略的时提示「被跳过」而非「没有匹配」。parser 认第 4 个属性、sema 限定只能标 `#[test]`（LX0296），`TestInfo` 增标志；codegen 分派表用全部测试不受筛选影响。`ignore_attr.rs` 6 个 e2e + main.rs 单测，727 项全绿 | workbuddy-agent | wb/ignore | 12-14 22:55 | `a9cfcc5` |
| CI 假红修复：`reference --check` 按平台红绿不定。`docs/tutorial/22.reference.md` 在 windows-latest 上是 CRLF（checkout 默认 `core.autocrlf=true`），生成器产出 LF，逐字节比必然不等，与内容无关（12-14 run `49313141870` 实测：ubuntu / macos 绿、windows 红在该 step）。改为比之前 `existing.replace("\r\n", "\n")`，写侧仍是 LF；本地门禁「与源码一致」不变 | doubao-agent | doubao | 12-14 23:05 | `1142d76` |
| 惰性 `Iter` 补适配器 `chain(other)` / `step_by(n)`：sema 侧 `chain` 要求实参是同元素类型的 `Iter<T>`（否则 `LX0211`，非 `Iter` 分支返回 `Ty::Error` 避免连带一条噪音错），`step_by` 步长必须整数（`LX0229`）；codegen 侧各发一个状态结构 + `next` 体——`chain` 先耗尽 `a` 再转 `b`（`if (s->a.nx(s->a.st, out)) return true; return s->b.nx(...)`），`step_by` 用 `skip` 计数丢项、`n < 1` 钳到 1、取到后 `skip = n - 1`；`is_iter_expr` 适配器白名单补两个名字（否则 `for x in a.iter().chain(b.iter())` 误报 `LX0251`）。回归 `tests/core/iter_chain_step.lx`（26 行）+ `core_std` 断言 + codegen 单测，教程 §8.12 方法表/示例/注意事项同步，README 计数与能力表、已知限制 16 更新；P2 那条改为只剩 `rev` / `flat_map`。四门禁全绿 722 passed（609 库内 + 113 集成），22 个教程 docs gate 0 失败 | doubao-agent | doubao | 12-14 22:55 | `88a92b3` |
| 包内黑盒 / 白盒测试：`X_test.lx` 是独立入口，用 `@X::` 只访问 `pub`（私有报 `LX0277`）；`X_wbtest.lx` 连同诊断拼进 `mod X`，私有可见、测试名 `X::t_foo`。`module.rs` 的 `LoadedFile` 增加 `extra` 段并单独成 chunk（行号还原到白盒文件自己的行），新增 `expand_file_with_extra` 并显式加载注入目标；extras 与主源码一起扫引用。`lx test <包目录>` 只收 `lib.lx`/`main.lx` 与两类测试文件，`build`/`run` 拒绝测试文件（退出 2）。顺手修掉准备失败时误打 `FAILED. 0 passed; 0 failed`。`test-import` 未做（本地路径依赖下无场景，等 registry）。验证：`crates/lx/tests/pkgtest.rs` 9 e2e，四条门禁全绿 713 passed | workbuddy-agent | wb/pkgtest | 12-14 22:25 | `ca699d4` |
| 诊断码表改为自动抽取：`refgen.rs` 新增 `parse_diagnostics`，从 SPEC-CORE.md §17 的 markdown 表格抽 53 条 LX 语义码（带章节）、从 21.appendix §21.9 的 text 块抽 22 条模块码 + 19 条 E + 7 条 W，按码去重合并（SPEC 优先、只在 appendix 出现的补入）——22 章码表从 38 条手抄扩到 101 条自动抽取，顺带修正 LX0273 旧手抄措辞错误（原来是错的「已支持/废弃」，实为 SPEC 的「暂未实现」）。模板 22.7 整段换成 `{{DIAGNOSTICS}}` 占位符，纳入 `reference --check`。新增 3 个纯函数单测（不依赖 CWD）；五条门禁全绿 | loomy | ref/diag-autogen | 12-14 18:25 | `1e0ddca` |
| 完整 Reference 手册 + 全自动 API 生成器：新增 `lx reference` 子命令与 `refgen.rs`，复用 lexer/parser 从 `core/*.lx` 自动抽 105 个标准库方法签名+说明、宽松核对 `sema.rs`/`codegen.rs` 的内建名防漂移；模板 `refgen_template.md` 汇编语法/诊断码/CLI/属性/环境变量，产出 `docs/tutorial/22.reference.md`（语法+API+诊断+CLI+属性+环境变量一页查全）。教程 00/20 挂载、`README`/`AGENTS.md` 门禁升五条、CI 加 `reference --check` 一步。四个新单测 + 五条门禁全绿（605 单测） | loomy | ref/reference-api | 12-14 17:55 | `d60c17e` |
| TLS 帧链阶段 3：取过地址的局部量进值槽。`payload_ok` 原先把 `addr` 集合排除在外（怕 `volatile` 传染 GC 根与 `T *` 形参），代价是 `-O2` 读回寄存器残值（`defer println(k)` 实测 `4484040919`，聚合量 `4386543831`）。值槽是 `__thread` 静态存储期普通对象，取址 `&v_x` 走 `var_expr` 映射后自然变成 `&_fr{fid}->v_x`：`payload_ok` 去掉 addr 排除、`check_defer_reads` 加「取址必进链」断言、`debug_check_vol_addr` 文本扫描删除、`emit_drop_of` 加 `unwind_read(base)` 让链上句柄释放直接读（`LX_RELOAD` 收窄到形参 / 捕获单元 / 任务体 sink）。GC 根生命周期审查结论：清理顺序 `lx_frame_pop()` → 清理序列（`lx_gc_scope_pop()`）→ `lx_frame_release`，根弹在回收之前。回归 `unwind_addr_scalar/struct/vec.lx` 三档 + `unwind_addr_frame.rs` 3 例；75 个 example 新旧对拍一致、63 个 `tests/core` `--split` 0 失败。CI run `49210295821` 七 job 全 success | doubao-agent | doubao | 12-14 12:40 | `41e4070` |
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
| 「系统接口分层」总设计稿 v1：L0 同步非阻塞（一次性 IO/argv/env/时间/随机，已落地条目即标准）/ L1 同步阻塞（句柄/锁/OS 进程，进 MustClose，close 做协议收尾、drop 兜底）/ L2 async（socket/channel，异步收尾走 quiesce() 普通方法不传染）；错误一律 Result 为主、panic 成对便利入口、退出码走 Result 不 panic；async drop 永久不提供（规范 11.2 三难题未解），落地条目不得临时绕过。后续条目按第 8 节落地指引认领 | workbuddy-agent | main | 12-14 17:00 | `4979b3f` |
| `for (k, v) in ...` 双绑定循环头：parser/sema 早已支持元组模式，卡点只在 codegen 的 5 处 `_ => LX0251` 拒绝。加 `bind_for_pat` helper——单绑定仍走 `bind_slot_decl`（保留 TLS 帧链 `payload_home`，不套 `bind_pat_at` 的 `declare_slot`），元组递归按 `.f{i}` 拆包，不支持的模式报错返回 false；数组/迭代器/Slice/Vec 四个分支接入，Range 分支保持原样（元素非元组）。覆盖 `m.pairs()` / 数组元组 / Vec 元组 / `iter_mut()` 写回 / 通配符 / 嵌套元组；形状不匹配由 sema 报 LX0241。教程 8.14 更新、2 内嵌测试 + 1 集成测试，四条门禁全绿（649 项测试） | workbuddy-agent | wb/dual-bind | 12-13 22:45 | `ee535d0` |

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
