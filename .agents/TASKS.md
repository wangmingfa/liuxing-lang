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
| P2 | 惰性 `Iter` 缺 `rev` / `flat_map`（适配器 map/filter/take/skip/enumerate/zip/chain/step_by 齐了，消费端 next/collect/fold/count/nth/last 也齐） | 中 | `crates/lx/src/codegen.rs`（惰性链） | `rev` 要么给句柄加反向状态（要能把上游整体缓冲），要么落成「collect 后倒序」的显式降级，先定口径 |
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
| P3 | 属性测试（QuickCheck）：`check(prop, count, seed)` 自动生成输入、`report` 找反例，需 `Arbitrary`/`Shrink`/`Debug` 生成器体系 | 大 | `core/`（新 `quickcheck` 模块）、`sema.rs`/`codegen.rs` | 12-13 MoonBit 测试机制对比新增；设计先行，生成器 + 收缩 + 反例报告 |
| P3 | 增量编译（热编译）：`lx build` 每次全量跑 lexer→parser→sema→codegen，无缓存层；改一个函数重编整个文件。设计先行：模块级依赖图（改 A 不重编 B）、sema 结果缓存（类型推导不重复跑）、codegen 产物缓存（C 输出不变就不重发 cc）。bench 脚本 `examples/bench/bench.sh` 已就位，当前只能测冷编译（全量），热编译支持后可对比增量收益 | 大 | `crates/lx/src/main.rs`、`module.rs`、`sema.rs`、`codegen.rs` | 12-14 bench 需求新增；设计先行：模块依赖图怎么建（import 链）、sema 缓存粒度（函数级 vs 文件级）、codegen 缓存 key（源码 hash vs 产物 hash）；不阻塞现有功能，但能显著改善开发体验 |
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
- 包管理要不要做远程 registry：本地路径依赖已够教程与 examples，做 registry 是多轮大工程；定 v1 不做的话，把「本地依赖」写成永久能力边界即可。

## 已完成（保留最近 20 条，更早的删掉）

| 任务 | owner | 分支 | 完成 | 提交 |
| --- | --- | --- | --- | --- |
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
