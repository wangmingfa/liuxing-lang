# 任务看板（多 agent 并行开发用）

这个文件是**索引**，不是权威状态。权威状态永远是 Git：分支还在不在、有没有新提交。
两边不一致时以 `git branch -r --no-merged origin/main` 和 `git log` 为准。

**硬规则见 [`AGENTS.md`](../AGENTS.md) 的「任务认领：别做别人已经在做的事」，这里只放清单和格式。**

**当前 main**：`3f0a639`（12-20 核对；文档代码块检查提速与文档块 core 分层子集已并入；lxui 阶段 2 bidi 双向文本重排 + 行排版（UAX #14 + rich-text，84 标签全齐）+ 字形 shaping（FFI HarfBuzz，阶段 2 文本栈四块齐）、FFI 阶段 0 完整交付（target CLI/交叉编译入口）、P14=B struct 字段默认值、lxui P11 无障碍语义层、阶段 5 六组 widget 构造函数全部落地、阶段 5 验收 gallery 与 hello 与 catalog 与 list 与 canvas 与 icons 与 theme 与 windows 与 overlay 与 i18n 十个示例已并入（i18n 模块 P12=A：CLDR 复数子集 + 消息表 + 插值）；DSL 标签绑定层 `lxui::dsl`（84 标签自由函数，含 rich-text）+ `examples/dsl` 已并入；DSL `ui` 专属错误码 `LX0346`–`LX0352` 已并入；有 remote。`lx check --stream` 边查边输出、LSP 告警严重级对齐、`lx run`/`lx build` 包目录入口、FFI 剩余边界收口、三个小缺口（字符串迭代器惰性链 / as 比较提示 / 范围双绑定）均已并入，DSL 阶段 0–4 全部完成；lxui 阶段 1 渲染核心 + 对拍基线、阶段 3 框架骨架/布局/交互骨架、阶段 2 第一批字素簇与第二批 bidi、阶段 5 六组 widget 构造函数与 gallery 与 hello 与 catalog 与 list 与 canvas 与 icons 与 theme 与 windows 与 overlay 示例已并入）。`git status --short` 0 行。
- 12-16 10:20 曾按「已并入 main / 无独有提交 / 无 worktree 占用」清理远端僵尸分支；`origin/wb/impl-key-impl` 已于 10:50 随 Impl 键实施归档删除。
- 活着的 worktree：`-doubao`（`a2aa33a`）、`-docdrain`（`736f1d9`，已合并待清）、`-docverify`（`e02c762`，已合并待清）、`-mapfor`（`wb/map-for`）、`-match-short`（`wb/match-short`）、`-numpromo`（`wb/num-promo`）、`-struct-update`（`wb/struct-update`）、`-tuttrim`（`wb/tutorial-trim`）、`-unicode`（`wb/unicode-str`）、`-coresub`（`perf/doc-core-subset`，已合并待清）。这些分支都已并入 main，worktree 只是还停在旧提交，可随时删。
- 门禁基线（`dfd82a8`，2026-12-19 本机 macOS）：`cargo test -p lx` = 92 套件 / 1433 passed / 9 failed，**这 9 个是环境性失败**：`tls` 2（`https_sync_get_post_and_verification`、`https_async_get_roundtrip`）+ `http2` 7，均为本机 TLS/localhost 用例 SIGABRT，`main` 基线（`ce68ae2`）同样失败，不是代码问题；其余套件全绿。docs `--verify-output` 74 文件 / 358 块通过、`reference --check` 一致、`lx fmt`（examples/core/packages）与 `cargo fmt` 干净。CI 侧 windows job 因 `scripts/test-fast.sh` 的 `xargs` 吃掉路径反斜杠（92/92 全灭），已由 `fix/ci-windows-testfast` 修复（`xargs` 把 `D:\a\...` 的反斜杠当转义吃掉，改成正斜杠 + 跑前 `-f` 预检）。12-19 起文档/示例门禁改走 release 二进制（`cargo build --release -p lx`），`check docs --verify-output` 实测 48.8 s（74 文件 / 358 块，`--no-cache`）；`.md` 已接入检查结果缓存，重查 0.02 s。文档块 core 分层子集并入后（`df9ccf3`）同一份文档 `check docs` 3.3 s、`--verify-output` 37.8 s（75 文件 / 510 块 / 358 通过 / 152 跳过，`--no-cache`），`cargo test -p lx` 仍是 9 个环境性失败（`tls` 2 + `http2` 7），新增套件 `doc_core_subset` 3 例全绿。

## 进行中

| 任务 | owner | 分支 | 开始 | 涉及文件 |
| --- | --- | --- | --- | --- |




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
| P3 | lxui PNG 编码剩余边界：dynamic Huffman 块与最优 LZ77 解析（当前 fixed 块 + 单候选哈希链）、PNG 其它色彩类型/位深编码、多 IDAT 分块 | 中 | `packages/lxui/png.lx` | 12-21 第十九批落地后回写；验收锚点见设计稿 §7.49 边界，编码输出需与 Python `zlib.decompress` 交叉验证 |
| P3 | 增量编译后续批次：前端 lex/parse/sema 按文件/模块依赖缓存（含改单模块时跳未改模块前端）；泛型实例共享 `*inst` 单元细化；继续收窄 `lx_prog.h` 残余失效面（FFI Vec 返回拷贝辅助等公共头保留内容及被其直接引用的类型/helper） | 大 | `crates/lx/src/main.rs`、`crates/lx/src/codegen.rs`、`crates/lx/src/sema.rs`、`crates/lx/src/module.rs`、`docs/design/流星语言增量编译设计-v1.md` | 第一至十六批已落地：对象/链接缓存 + `--split` 模块 `.o` 复用（`8fab19b`）、收窄公共头失效面（`44613ae`）、`--split` 接入 `CodegenCache`（`5828671`）、split 并行编译 + 多文件默认自动切分（`9db0e86`）、全局声明按引用注入（`406406c`）、用户类型 typedef 按引用注入（`133ca8d`）、drop glue 按引用注入（`caca824`）、dyn 声明/vtable/shim 按引用注入（`bd34b35`）、`iter`/`rawbuf` typedef 与 RawBuf 运行时 helper 按引用注入（`0e440f1`）、Vec/slice typedef 与 helper 按引用注入（`df692b1`）、Map/Set 运行时与键 helper 按引用注入（`497debd`）、JSON 模式匹配辅助按引用注入（`5070e0a`）、FFI Vec 返回拷贝辅助按引用注入（`61dad2d`）、FFI extern C 声明按引用注入（`c3e4b5e`）、切分模式占位符无条件发射稳定公共头行结构（`1edd3c0`）、FFI 回调调用点槽/保活适配器/trampoline 按引用注入（`cecf2b3`）；边界见设计稿 §5：改单模块仍重跑全量前端、泛型实例集中 `*inst`、清理站点数量变化改 `lx_rt.h` 的 `LX_SITE_COUNT` 导致全量失效、公共头仍保留 `lx_ord_<T>` 与元组 `to_string` 原型等直接内容及被其直接引用的类型/helper chunk |
| P3 | 网络剩余缺口（L2 async socket、取消联动与 `quiesce`、异步 DNS resolver、`AsyncTcpListener`、`core::http_async`、事件驱动 poller、TLS 客户端/服务端与 mTLS 阶段 1、HTTP/2 多路复用与连接池、HTTP/1.1 keep-alive 与连接池、socket 选项、UDP `UdpSocket`/`AsyncUdpSocket`、Unix domain socket `UnixStream`/`UnixListener`/`AsyncUnixStream`/`AsyncUnixListener`、Unix `SOCK_DGRAM` `UnixDatagram`/`AsyncUnixDatagram`、TLS over Unix socket、HTTP over Unix socket 与 HTTP/2 over Unix socket 均已落地，见已完成）：Unix 抽象命名空间、传递 fd/凭据（`SCM_RIGHTS`/`SCM_CREDENTIALS`）；Windows AF_UNIX | 中 | `core/net.lx`、`core/http_async.lx`、`crates/lx/src/codegen.rs`、`docs/design/流星语言系统接口分层设计-v2.md`、`docs/design/流星语言TLS服务端与mTLS设计-v1.md`、`docs/design/流星语言网络UDP与UnixSocket设计-v1.md`、`docs/design/流星语言UDP组播广播设计-v1.md` | 12-21 TLS 服务端/mTLS 阶段 1、阶段 2a（ALPN/对端信息）、HTTPS 服务端阶段 2b（`core::http_server`）与 UDP 组播/广播已归档；验收沿用设计 v2 §6.2/§6.3、TLS 设计 v1 与 UDP/Unix 设计 v1 剩余边界 |
| P3 | FFI v1 剩余边界：`Ptr` 解引用/算术/下标已拍板维持禁止（方案 C：C 适配层访问器，不引入 `unsafe`，`LX0326`/`LX0327` 不变）、`Vec<T>`、切片 `&[T]`/`&mut [T]` 借用映射与 C 返回 `Vec<T>` 已落地（阶段 8/9/10；返回按值视图结构体并深拷贝，形参/返回元素均限标量/Ptr/纯标量 struct；深层嵌套与 struct 非 `Ptr` 字段仍 `LX0321`；切片返回与 `Map`/`Set` 映射已拍板不放开，见 §3）、C 返回函数指针的返回位置 `fn mut(...)` 与 C 返回函数指针经 `ffi_cb_keep` 长期保活为 `FfiCallback` 句柄已落地（阶段 11，无需单独裸指针包装 API）；`blocking fn` 作 C 回调与 `ffi_cb_keep` 保活已落地（阶段 12）；回调与 C 返回函数指针的返回位置支持 `Ptr<T>` 已落地（阶段 13）；C 变参额外实参 `Ptr<T>`/`str`/`&str` 已落地（阶段 14，字符串按临时 NUL 拷贝调用后释放，结构体/容器/函数指针仍 LX0331）；纯标量 struct 字段包含 `Ptr<T>` 已落地（阶段 15）；`async fn` 作 C 回调与保活已落地（阶段 16，适配器同步驱动 Future 至完成）；闭包长期保活池固定 64 槽，已支持 `ffi_cb_userdata` userdata 令牌透传（阶段 7）（释放后 C 侧不得再调用旧指针） | 中大 | `crates/lx/src/sema.rs`、`codegen.rs`、`docs/design/流星语言FFI阶段23设计-v1.md` | 12-16 阶段 19 归档改写剩余缺口：阶段 0–20 已落地（阶段 6 保活池、阶段 7 userdata 令牌、阶段 8 `Vec<T>` borrow、阶段 9 切片 borrow 展开指针 + len 并 GC 保活缓冲、阶段 10 C 返回 `Vec<T>` 视图深拷贝、阶段 11 C 返回 `fn mut` 与 C 函数指针经 `ffi_cb_keep` 保活、阶段 12 `blocking fn` 作 C 回调与保活、阶段 13 回调/C 函数指针返回 `Ptr<T>`、阶段 14 变参额外实参 `Ptr`/`str`（阶段 18 放开纯标量 struct、阶段 19 放开函数指针）、阶段 15 struct `Ptr` 字段、阶段 16 async 回调、阶段 17 容器元素 `str` 与一层嵌套 `Vec<U>`、阶段 18 变参纯标量 struct、阶段 19 变参函数指针、阶段 20 嵌套回调形参、阶段 21 回调容器形参 `Vec<T>`/`&[T]`、阶段 22 回调/C 函数指针返回 `str`、阶段 23 嵌套纯标量 struct 字段，见已完成表）；直接传给 extern 的闭包仍走静态槽限同步调用，长期保存用保活池；`Map`/`Set` 映射与切片返回已于 12-18 拍板不放开（见剩余边界稿 §3），不再排期；剩余缺口/影响/绕行集中清单见 `docs/design/流星语言FFI剩余边界-v1.md` |
| P3（最低） | 包管理：中心化 registry（crates.io 式远程仓库：包发布、版本解析与下载缓存） | 大 | `crates/lx/src/manifest.rs`、`semver.rs`、`lockfile.rs`、`newpkg.rs` | 12-18 拆分新增，优先级最低（远期，本期不做）；等 git 仓库依赖落地后再议；设计先行：仓库协议、发布流程、semver 版本求解、校验与离线缓存 |
| P3 | GC 无分代、无压缩/移动、无真正 safepoint，根是词法作用域式（教程 18.runtime.md:65、DESIGN §13–20） | 大 | `crates/lx/src/codegen.rs`（内嵌 runtime）、`docs/design/DESIGN.md` | 12-13 全局差距盘点新增；当前自适应阈值已缓解存活堆大的场景，先确认是否真需要，别为「完整」二字过度设计；要动先出设计稿 |
| P3 | 属性测试（QuickCheck）：`check(prop, count, seed)` 自动生成输入、`report` 找反例，需 `Arbitrary`/`Shrink`/`Debug` 生成器体系 | 大 | `core/`（新 `quickcheck` 模块）、`sema.rs`/`codegen.rs` | 12-13 MoonBit 测试机制对比新增；设计先行，生成器 + 收缩 + 反例报告 |

| P2 | DSL `ui` 剩余边界（阶段 2 扩展形态与 `LX0346`–`LX0352` 专属码已落地）：P14=B struct 字段默认值依赖语言层默认值（当前仍 P14=C 常量兜底）；Fn/Ctor 目标属性 spread 不支持；空 `ui` 片段仍报 `LX0365`、混合根/返回类型不一致交 sema `LX0211`；验收锚点见 `docs/design/流星语言DSL设计-v1.md` §11.1/§11.4 | 中 | `crates/lx/src/dsl.rs`、`crates/lx/src/sema.rs`、`docs/design/流星语言DSL设计-v1.md`、`docs/tutorial/05.strings.md`、`docs/tutorial/21.appendix.md` | 12-19 专属码已由 `feat/dsl-ui-codes` 拆出（§8.2.1），剩 P14=B 需语言层默认字段设计先行；认领前先 grep `convert_struct`/`spread` |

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
- Unicode 排进 v1 还是 v1.5：影响 `str` 下标、`char` 宽度、`split` 语义，定了才好排 P3 那条；也决定 `char`/`u8` 互转与 `chars()` 返回口径怎么收。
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
- **lxui 复刻的口径与前置条件**（`docs/design/流星语言lxui设计-v1.md` §9 P1–P14）：要作者先拍四条——
  ①「百分百」取 A（API / 语义等价）还是同时追 B（视觉等价）/ C（内存与帧耗时指标等价）；②文本栈走
  FFI 绑系统 shaping 还是 lx 自研（直接决定 B 档能不能达）；③widget 表示用封闭 `enum Widget` 还是先修
  `LX0246` 走 trait + 泛型；④几何是全 `f64` 还是先补 `f32` 与无托管数据块。**未定之前不要动 `parser.rs`
  的模板词法，也不要开 FFI 阶段 0 的构建配置改动**（会撞 `main.rs` 五处写死的 cc / link flag）。

## 已完成（保留最近 20 条，更早的删掉）

| lxui 绘制通道细化第十九批：`png.lx` 的 `make_raw_scanlines` 逐行在 filter 0-4 中按绝对值和最小选择，新增 `BitWriter`/`deflate_fixed`/`zlib_fixed` 实现 fixed Huffman + 单候选哈希表 LZ77，`encode` 改走 `zlib_fixed`；paint_demo 追加 32×16 棋盘压缩往返断言 `png_encode=...`，png_demo 160×120 帧 76993 → 2365 字节，lxui.rs 回归同步，设计稿 §7.49/PROGRESS/lib.lx 同步；六条门禁全绿（103 测试二进制全过、docs 81 文件/365 块、packages 66 文件） | wangmingfa | `feat/lxui-png-encode` | 2026-12-21 | `4500c24` |
| lxui 绘制通道细化第十八批：新增 `copy enum ImageScale`（Nearest/Bilinear），`Content::Image` 增加 `sampling` 字段与 `Widget::image_scaled`，`image`/`image_fit`/`icon`/`avatar` 默认 Nearest；`paint_decoded_image` 按采样模式分派，Bilinear 在预乘 RGBA 上做四邻域双线性插值再反预乘；paint_demo X 段追加 `image_scale=...` 断言，lxui.rs 回归同步，设计稿 §7.48/PROGRESS/lib.lx 同步；六条门禁全绿（103 测试二进制全过、docs 81 文件/365 块、packages 66 文件） | wangmingfa | `feat/lxui-image-bilinear` | 2026-12-21 | `1bb59fa` |
| lxui 绘制通道细化第十七批：`png.lx` 新增 `row_len`/`filter_bpp`/`valid_depth`/`read_sample`，`decode` 支持灰度 1/2/4/8/16 位与调色板 1/2/4/8 位行内位打包样本，`to8` 按位深缩放到 8 位，滤波与 Adam7 pass 按位深算行宽；paint_demo 新增 `fixture_gray4.png`/`fixture_palette2.png`/`fixture_gray1_adam7.png` 与 `png_decode3=...`/`png_decode3b=...` 断言，lxui.rs 回归同步，设计稿 §7.47/PROGRESS/lib.lx 同步；六条门禁全绿（103 测试二进制全过、docs 81 文件/365 块、packages 66 文件） | wangmingfa | `feat/lxui-png-lowbit` | 2026-12-21 | `f2bbc5e` |
| 增量编译第十六批（FFI 回调调用点槽/保活适配器/trampoline 按引用注入）：切分模式下每个调用点 `static lx_closure lx_ffi_cb_slot_N;`、每个 `lx_cfn_tramp_*` trampoline 定义与每个签名的 `lx_ffi_keep_cb_save_<sig>`/`lx_ffi_keep_cb_adapters_<sig>` 保活适配器拆成 `ffi_cb_slot_chunks`/`cfn_tramp_chunks`/`ffi_keep_cb_chunks`，公共头留 `/*__LX_FFI_CB_SLOTS__*/`/`/*__LX_CFN_TRAMPS__*/`/`/*__LX_FFI_KEEP_CBS__*/` 且无条件发射，`resolve_split_parts` 扩为 24 组，固定点带出 `lx_ffi_vec_copy_*`/`lx_cfn_tramp_*` 依赖；切分模式 lambdas 原型段后的空行固定发射，删掉最后一个回调时公共头不再少一行；发射逻辑抽成 `emit_ffi_callback_sections` 避免撑大 `emit` 1MB 工作线程栈帧（`framework_demo` 曾栈溢出）；整段模式输出逐字节不变（FFI 回调探针与改动前一致）；`incremental_build.rs` 新增 `split_ffi_callback_helpers_stay_out_of_public_header`（共 19 例）：A 用闭包回调 + `ffi_cb_keep` + 嵌套回调，改为只返回标量后仅 2 miss（A + 链接），B/core 全命中，输出 `22/12` → `9/12`，公共头逐字节一致且无 `/*__LX_` 残留，初始 `u_a.c` 注入槽/trampoline/适配器，删除后 `u_a.c`/`u_b.c` 都不注入；设计稿 §0/§3/§5/§6、教程 24.3-24.4、PROGRESS 74 同步；六条门禁全绿（103 测试二进制全过、docs 81 文件/365 块/162 跳过、reference/双 fmt/AIGC 全过） | doubao-agent | `feat/incremental-fficb` | 12-21 | `cecf2b3` |
| 增量编译第十五批（切分模式占位符无条件发射稳定公共头结构）：切分模式 header 所有功能占位符（dyn forward/typedefs/tables/async、rawbuf typedef/helper、iter typedef、vec/slice typedef/helper、JSON 辅助、三个 FFI 占位符）改为无条件发射，公共头行结构固定，删掉某模块最后一次功能使用不再因空白行变化导致全部单元重编；`resolve_split_parts` 仍 21 组；整段模式输出逐字节不变（FFI/RawBuf/JSON 探针与改动前一致）；`incremental_build.rs` 新增 `split_public_header_layout_ignores_dyn_feature_presence`（共 18 例）：A 先对 `&dyn Shape` 动态派发再删整段 trait/impl/struct 只留 `fa` 后仅 2 miss（A + 链接），公共头逐字节一致、无 `/*__LX_` 残留，B/core 全命中，输出 `3/12` → `9/12`，初始 `u_a.c` 注入 `lx_dyn_a__Shape`/`lx_vtable_a__Shape`、删除后 `u_a.c`/`u_b.c` 都不注入；设计稿 §0/§3/§5/§6（补充 `LX_SITE_COUNT` 既有限制）、教程 24.3-24.4、PROGRESS 73 同步；六条门禁全绿（103 测试二进制全过、docs 81 文件/365 块/160 跳过、reference/双 fmt/AIGC 全过） | doubao-agent | `feat/incremental-stable-header` | 12-21 | `1edd3c0` |
| lxui 绘制通道细化第十六批：`png.lx` 的 `decode` 校验 chunk CRC，支持 16-bit 通道（大端取样四舍五入降 8 位）、tRNS 透明（灰度/RGB 色键、调色板 alpha）与 Adam7 隔行（7 pass 独立反滤波后散回）；paint_demo 新增四张 fixture 与 `png_decode2=...` 断言，lxui.rs 回归同步，设计稿 §7.46/PROGRESS/lib.lx 同步；六条门禁全绿（103 测试二进制全过、docs 81 文件/365 块、packages 66 文件） | wangmingfa | `feat/lxui-png-decode` | 2026-12-21 | `cf451da` |
| 增量编译第十四批（FFI extern C 声明按引用注入）：split 下 FFI `extern fn` 的 C 声明按 C 符号拆成 `ffi_extern_chunks`（公共头留 `/*__LX_FFI_EXTERNS__*/`），`resolve_split_parts` 扩为 21 组，单元在 iter typedef 后、用户原型前按引用注入声明，引用的 `lx_ffi_vec_view`/Vec/slice typedef/用户类型与 helper 由固定点带出；切分模式下 `/*__LX_FFI_VEC_VIEW__*/`/`/*__LX_FFI_VEC_COPIES__*/`/`/*__LX_FFI_EXTERNS__*/` 无条件发射使公共头行结构稳定；整段模式输出逐字节不变（FFI 探针与改动前编译器逐字节一致）；`incremental_build.rs` 新增 `split_ffi_signature_change_stays_out_of_public_header`（共 17 例）：A 把返回 `Vec<i32>` 的 extern 声明改为改符号的标量 extern 声明后仅 2 miss（A + 链接），公共头逐字节一致，B/core 全命中，输出 `2/12` → `7/12`，初始 `u_a.c` 注入 extern 声明与 i32 拷贝 helper、改后只注入标量声明、`u_b.c` 两版都不注入；第十三批用例同步断言声明按引用只注入当前符号；设计稿 §0/§3/§5/§6、教程 24.3-24.4、PROGRESS 72 同步；六条门禁全绿（103 测试二进制全过、docs 81 文件/365 块/160 跳过、reference/双 fmt/AIGC 全过） | doubao-agent | `feat/incremental-ffiext` | 12-21 | `c3e4b5e` |
| lxui 绘制通道细化第十五批：新增 `copy enum ImageFit`（Fill/Contain/Cover/None），`Content::Image` 增加 `fit` 字段与 `Widget::image_fit`，`image`/`icon`/`avatar` 默认 Fill；`paint.lx` 的 `paint_decoded_image` 按模式求目标矩形与源窗口（Contain 居中留白、Cover 居中裁剪、None 原始尺寸居中）；paint_demo X 段追加 `image_fit=...` 逐像素断言，lxui.rs 回归同步，设计稿 §7.45/PROGRESS/lib.lx 同步；六条门禁全绿（103 测试二进制全过、docs 81 文件/365 块、packages 66 文件） | wangmingfa | `feat/lxui-image-fit` | 2026-12-21 | `10a4c9d` |
| 增量编译第十三批（FFI Vec 返回拷贝辅助按引用注入）：split 下 `lx_ffi_vec_view` 视图 typedef 与 `lx_ffi_vec_copy_<T>` 深拷贝 helper 拆成 `ffi_vec_view_chunks`/`ffi_vec_copy_chunks`，公共头留 `/*__LX_FFI_VEC_VIEW__*/`/`/*__LX_FFI_VEC_COPIES__*/`；`resolve_split_parts` 扩为 20 组固定点，helper 文本带出 `lx_vec_<T>` typedef/helper、`lx_ffi_str_copy` 与内层拷贝 chunk，extern 声明引用的视图 typedef 仍按固定点注入公共头；整段模式输出逐字节不变（含 `Vec<i32>`/`Vec<Point>`/`Vec<Vec<i32>>`/`Vec<str>` 返回的 FFI 探针与改动前编译器逐字节一致）；`incremental_build.rs` 新增 `split_ffi_vec_copy_helpers_stay_out_of_public_header`（共 16 例）：A 切换调用返回 `Vec<i32>` 为返回 `Vec<f64>` 后仅 2 miss（A + 链接），B/core 全命中，公共头不含 `lx_ffi_vec_copy_`/`lx_vec_i32`/`lx_vec_f64`，`u_a.c` 只注入 f64 helper 与 Vec 类型、`u_b.c` 不注入；设计稿 §0/§3/§5/§6、教程 24.3-24.4、PROGRESS 71 同步；六条门禁全绿（103 测试二进制全过、docs 81 文件/365 块/160 跳过、reference/双 fmt/AIGC 全过） | doubao-agent | `feat/incremental-ffivec` | 12-21 | `61dad2d` |
| lxui 绘制通道细化第十四批：`png.lx` 新增 `decode`（8-bit 非交错 PNG，灰度/RGB/调色板/灰度+alpha/RGBA；zlib inflate stored/fixed/dynamic + Adler-32；filter 0–4 反滤波；预乘 RGBA8），`paint.lx` 的 `paint_image` 按路径读 PNG 解码后最近邻缩放 + 圆角裁剪绘制，失败回退占位框；paint_demo 新增三张 PNG fixture 与 X 段逐像素断言，lxui.rs 回归同步，设计稿 §7.44/PROGRESS/lib.lx 同步；六条门禁全绿（103 测试二进制全过、docs 81 文件/365 块、packages 66 文件） | wangmingfa | `feat/lxui-png-image` | 2026-12-21 | `2b1f38a` |
| P3 HTTP/2 over Unix socket：内建 `net_async_h2_request_unix` 与运行时连接池按 socket 路径隔离，复用 h2c/TLS ALPN h2 状态机；`core::http2` 新增 `request_unix`/`get_unix`/`post_unix`/`post_bytes_unix`（空路径/重定向次数校验，重定向沿用同一 socket）；示例 `examples/async/async_http2_unix.lx`、离线回归 `tests/core/http2_unix.lx`、集成测试 `crates/lx/tests/http2.rs`；同步 UDP/Unix 设计稿阶段 6、系统分层 v2 §6.3、SPEC v1.26、教程 17.16.11 与 19.9、22.reference；六条门禁全绿（103 测试二进制、docs 81 文件/365 块） | 豆包 | `feat/http2-unix` | 2026-12-21 | `ebc9602` |
| P3 HTTP over Unix socket：`core::http::HttpRequest` 增加 `set_unix_socket`/`clear_unix_socket` 与 `get_unix`/`post_unix`/`post_bytes_unix`，`core::http_async` 增加 `request_unix`/`get_unix`/`post_unix`/`post_bytes_unix`；内部统一连接包装（fd+可选 TLS 句柄）复用现有 net/TLS 内建，支持 `http://` 与 `https://` over Unix（Host 头与 TLS SNI 仍用 URL host）、连接池按 socket 路径 + host 隔离、重定向沿用同一 socket；示例 `examples/std/http_unix.lx`/`examples/async/async_http_unix.lx`、离线回归 `tests/core/http_unix.lx`、集成测试 `crates/lx/tests/http_unix.rs` + `tls_server.rs` 同步/异步 https over Unix、设计稿阶段 5/系统分层 v2/SPEC v1.25/教程 17.16.10 与 19.9、22.reference；六条门禁全绿（103 测试二进制、docs 81 文件/365 块） | 豆包 | `feat/http-unix` | 2026-12-21 | `40a4a4b` |
| lxui 通用布局容器细化第十三批：Content 新增 Row/Column/Flow/Grid{cols}/Stack/Card/Scroll{both}/Overlay 变体，paint 画 Card 圆角 surface+1px border、Grid 列间 1px 竖线、Scroll 按 scroll_x/scroll_y 画右侧/底部滚动条（滑块按 offset/(offset+extent) 移动），accessibility 映射 ROLE_GROUP、assertions KIND 68..75，paint_demo/widget_demo 与 lxui.rs 同步断言，设计稿 §7.43/PROGRESS/lib.lx 同步；六条门禁全绿（102 测试二进制全过、docs 81 文件/364 块、packages 66 文件） | wangmingfa | `feat/lxui-layout-widgets` | 2026-12-21 | `64a930a` |
| 增量编译第十二批（JSON 模式匹配辅助按引用注入）：split 下 JSON 对象模式匹配的两个 static inline 辅助 `lx_json_pat_obj_get`/`lx_json_pat_obj_only` 拆成 `json_pat_chunks` 一条 chunk，公共头留 `/*__LX_JSON_PAT_HELPERS__*/`；`resolve_split_parts` 扩为 18 组固定点，辅助文本带出 `core__json__Json`、`lx_vec_ts_Tcore__json__Json`、`lx_tup_s_Tcore__json__Json` 与对应 Vec typedef/helper；单元注入顺序 map runtime → JSON 辅助 → glue 定义；整段模式输出逐字节不变（json_pattern/json/json_literal/json_stream 逐字节一致）；`incremental_build.rs` 新增 `split_json_pat_helper_stays_out_of_public_header`（共 15 例）：A 函数内构造 Json 对象并模式匹配，改匹配 key 后公共头不变、仅 2 miss（A + 链接），B/core 全命中，公共头不含 `lx_json_pat_obj_` 与 `core__json__Json`，`u_a.c` 注入辅助与 Json/Vec/元组类型、`u_b.c` 不注入；设计稿 §0/§3/§5/§6、教程 24.3-24.4、PROGRESS 70 同步；六条门禁全绿（103 测试二进制全过、docs 81 文件/365 块/160 跳过、reference/双 fmt/AIGC 全过） | doubao-agent | `feat/incremental-json` | 12-21 | `5070e0a` |
| 增量编译第十一批（Map/Set 运行时与键 helper 按引用注入）：split 下 `lx_hash_<K>`/`lx_eq_<K>` 键 helper 与 `lx_map_<K>_<V>` 哈希表运行时函数拆成 `key_helper_chunks`/`map_runtime_chunks`，公共头留 `/*__LX_KEY_HELPERS__*/`/`/*__LX_MAP_RUNTIME__*/`；`emit_key_helpers`/`emit_named_key_helpers`/`emit_map_runtime` 改为返回文本，整段模式输出逐字节不变（map_struct_key/map_sorted/map_upsert/map_get_mut 逐字节一致）；`resolve_split_parts` 扩为 17 组固定点，Map 运行时文本引用 `lx_hash_`/`lx_eq_` 拉入键 helper chunk、引用 Map typedef，Map drop glue 的 `_clear` 拉入运行时 chunk，单元注入顺序 slice helper → key helper → map runtime → glue 定义；`incremental_build.rs` 新增 `split_map_runtime_change_stays_out_of_public_header`（共 14 例）：A 用 `Map<Bag, i32>`（手写 impl Hash/Eq），改 A 为 `Map<f64, i32>` 后公共头不变、仅 2 miss（A + 链接），B/core 全命中，公共头不含 Bag/f64 的 Map 运行时与键 helper 也不含 `static lx_map_`/`static lx_hash_`，`u_a.c` 注入对应 typedef/helper/运行时、`u_b.c` 不注入；设计稿 §0/§3/§5/§6、教程 24.3-24.4、PROGRESS 69 同步；六条门禁全绿（102 测试二进制全过、docs 81 文件/364 块/159 跳过、reference/双 fmt/AIGC 全过） | doubao-agent | `feat/incremental-map` | 12-21 | `497debd` |
| lxui 绘制通道细化第十二批：paint_box 按 Style.border_style 分派，Dashed/Dotted 走 stroke_box_dashed 沿圆角矩形边界中线按弧长布段（虚线 4 倍线宽实段 + 2 倍线宽间隔，点线直径=线宽圆点、中心间距 2 倍线宽），新增 border_midline/cum_lengths/point_at/strip_offset/dash_strip 等辅助 + paint_demo V 段逐像素断言与 lxui.rs 回归（61 行）+ 设计稿 §7.42/PROGRESS/lib.lx 同步 | wangmingfa | `feat/lxui-border-styles` | 2026-12-21 | `23db9ea` |
| 增量编译第十批（Vec/slice typedef 与 helper 按引用注入）：split 下 `lx_vec_<T>`/`lx_slice_<T>` 句柄 typedef 与 vec `new/len/check/push/pop`、slice `range/len/check/fill/swap` helper 拆成 `vec_typedef_chunks`/`slice_typedef_chunks`/`vec_helper_chunks`/`slice_helper_chunks`，公共头留 `/*__LX_VEC_TYPEDEFS__*/`/`/*__LX_SLICE_TYPEDEFS__*/`/`/*__LX_VEC_HELPERS__*/`/`/*__LX_SLICE_HELPERS__*/`；`resolve_split_parts` 扩为 15 组固定点，单元注入顺序 vec typedef→slice typedef→类型→iter →用户原型→全局→glue 原型→dyn 表/shim→async shim→vec helper→rawbuf helper→slice helper→glue 定义（rawbuf to_vec 依赖 vec `_new`）；vec helper pop 带出 `Option<T>` chunk；发射逻辑抽成 `emit_vec_slice_typedefs`/`emit_vec_helpers`/`emit_slice_helpers` 避免撑大 `emit` 的 1MB 栈帧；整段模式输出逐字节不变（rawbuf/vec_iter_mut/iter_chain_step 与 main 编译器逐字节一致）；`incremental_build.rs` 新增 `split_vec_slice_change_stays_out_of_public_header`（共 13 例）：改 A 内 `Vec<Bag>`/`&[Bag]` 为 `Vec<f64>`/`&[f64]` 后公共头不变，仅 2 miss（A + 链接），B/core 全命中，公共头不含 f64/A 的 vec/slice typedef 与任何 `static lx_vec_`/`static lx_slice_` helper，`u_a.c` 注入对应 typedef/helper、`u_b.c` 不注入；设计稿 §0/§3/§5/§6、教程 24.3-24.4、PROGRESS 68 同步；六条门禁全绿（102 测试二进制全过、docs 81 文件/363 块/158 跳过、reference/双 fmt/AIGC 全过） | doubao-agent | `feat/incremental-vec` | 12-21 | `df692b1` |
| lxui 图标几何表扩充第十一批：icons.lx 新增 42 个常用图标（arrow_up/arrow_down/edit/trash/copy/save/download/upload/refresh/share/link/external_link/filter/more_horizontal/more_vertical/success/help/lock/unlock/eye/eye_off/star/heart/bookmark/bell/grid/list/folder/file/image/calendar/clock/mail/message/phone/camera/play/pause/sun/moon/globe/shield，下标 18..59，总数 60）+ poly4/poly5/poly6/poly10/rect_path/closed_path 辅助 + icon_paths 拆 extra1..4 避免栈溢出 + examples/icons 与 lxui.rs 回归（play 描边像素）+ 设计稿 §7.41/PROGRESS/lib.lx 同步 | wangmingfa | `feat/lxui-icons-2` | 2026-12-21 | `454963d` |
| P3 TLS over Unix socket：`UnixStream`/`AsyncUnixStream` 增加 TLS/mTLS 升级与对端信息（`connect_tls`/`connect_tls_with`/`start_tls`/`start_tls_with`/`tls_peer_subject`/`tls_alpn_selected`），新增同步/异步 `UnixTlsListener`（bind/accept/set_timeout/close/is_closed/drop，失败关闭当次 fd，close 不删 socket 路径，Windows 持平台边界）；复用现有 TLS 内建与系统 OpenSSL；同步新增测试（同步/mTLS/错误、异步四路径与取消、离线回归）、示例 `examples/std/unix_tls.lx`/`examples/async/async_unix_tls.lx`、离线回归 `tests/core/tls_unix.lx`、设计稿/系统分层 v2/SPEC v1.24/教程 17.16.9 与 19.9、22.reference；六条门禁全绿（102 测试二进制、docs 81 文件/364 块） | 豆包 | `feat/tls-unix` | 2026-12-21 | `18020b9` |
| lxui 布局与输入容器控件细化第十批：Resizable/AvailableWidth/Segmented/Steps/Breadcrumb/ToggleGroup/RadioGroup/Tabs/Collapsible/Accordion/Form Content 变体 + paint 真实绘制（调整柄/宽度边界/圆角外框/竖横分隔线/面包屑箭头/步骤与单选引导线/标签页底边/折叠标题带）+ ROLE_NAVIGATION/ROLE_TABLIST/ROLE_FORM + KIND 57..67 + paint_demo U 段与 widget_demo/input_widget_demo 回归 + 设计稿 §7.40/PROGRESS/lib.lx 同步 | wangmingfa | `feat/lxui-layout-containers` | 2026-12-21 | `35dfe8f` |
| 增量编译第九批（iter/rawbuf typedef 与 RawBuf 运行时 helper 按引用注入）：split 下 `RawBuf<T>` 句柄 typedef、`Iter<T>` 迭代器 typedef、RawBuf 共享运行时（alloc/free 与统计）和每元素 helper 拆成 `rawbuf_typedef_chunks`/`iter_chunks`/`rawbuf_helper_chunks`，公共头留 `/*__LX_RAWBUF_TYPEDEFS__*/`/`/*__LX_ITER_TYPEDEFS__*/`/`/*__LX_RAWBUF_HELPERS__*/`；`resolve_split_parts` 扩为 11 组固定点，单元注入顺序 dyn 前置 typedef→rawbuf typedef→类型→iter typedef→用户原型→全局→glue 原型→dyn 表/shim→async shim→rawbuf helper→glue 定义；RawBuf 运行时与 helper 发射抽成 `emit_rawbuf_runtime_helpers` 避免撑大 `emit` 的 1MB 工作线程栈帧（framework_demo 栈溢出）；整段模式输出逐字节不变（对 rawbuf/iter 用例与 main 编译器逐字节一致）；`incremental_build.rs` 新增 `split_rawbuf_iter_change_stays_out_of_public_header`（共 12 例）：改 A 内 RawBuf 与迭代器元素类型后公共头不变，仅 3 miss（A + `lx_sites[]` 类型列变化合法重编的 `*entry` + 链接），B/core 全命中，公共头不含 rawbuf/iter 定义且 A 单元注入对应 chunk、B 单元不注入；设计稿 §0/§3/§5/§6、教程 24.3-24.4、PROGRESS 67 同步；六条门禁全绿（102 测试二进制全过、docs 81 文件/363 块/158 跳过、reference/双 fmt/AIGC 全过） | doubao-agent | `feat/incremental-rawbuf` | 12-21 | `0e440f1` |
| P3 网络 Unix domain `SOCK_DGRAM`：`UnixDatagram`/`AsyncUnixDatagram`（`bind`/`connect`/`unbound`/`send`/`send_to`/`recv`/`recv_from`/同步 `set_timeout`/`close`/`is_closed`/`drop`，POSIX `AF_UNIX`/`SOCK_DGRAM`、Windows stub，`recv_from` 返回 `(Vec<u8>, str)`，未 connect/关闭/截断/`max==0`/路径固定错误，异步取消只摘 waiter 不关 fd 不消费数据报，无 `quiesce`）；内建 `net_unix_dgram_bind_fd`/`connect_fd`/`unbound_fd`/`send_fd`/`send_to_fd`/`recv_fd`/`recv_from_fd` 与 `net_async_unix_dgram_send`/`send_to`/`recv`/`recv_from`；修复异步 `lx_anet_res_tup2` typedef 定义顺序（`-std=c99` 编译）；示例 `examples/std/net_unix_dgram.lx`/`examples/async/async_unix_dgram.lx`、离线回归 `tests/core/net_unix_dgram.lx`、集成测试 `crates/lx/tests/net_udp_unix.rs`、教程 17.16.8/19.9、设计稿/系统分层 v2/SPEC v1.23 与 22.reference 同步；六条门禁全绿 | 豆包 | `feat/unix-dgram` | 2026-12-21 | `67bea08` |
| 增量编译第八批（dyn 声明/vtable/shim 按引用注入）：split 下 `dyn Trait` 前置胖指针 typedef、vtable 结构体、`lx_dyn_call_*`/`lx_dyn_drop_*`/`lx_dyn_upcast_*`、`lx_vt_drop_*` drop shim、每个 `(trait, 类型)` 的 shim+静态 vtable 实例与 async shim 定义拆成 `dyn_forward_chunks`/`dyn_typedef_chunks`/`dyn_chunks`/`dyn_async_chunks`，公共头留 `/*__LX_DYN_FORWARD__*/`/`/*__LX_DYN_TYPEDEFS__*/`/`/*__LX_DYN_TABLES__*/`/`/*__LX_DYN_ASYNC__*/`；glue 原型/定义拆为 `glue_proto_chunks`/`glue_def_chunks`（`/*__LX_GLUE_PROTO_DECLS__*/`、`/*__LX_GLUE_DEF_DECLS__*/`），`resolve_split_parts` 扩为 8 组固定点，注入顺序 dyn 前置 typedef→类型→用户原型→全局→glue 原型→vtable 结构体/调用 helper→dyn 表/shim→async shim 定义→glue 定义；`emit_builtin_intoiter_shim` 改写 chunk buffer；整段模式输出逐字节不变；`incremental_build.rs` 新增 `split_dyn_table_change_stays_out_of_public_header`（共 11 例）：改 A 内 trait 签名仅 2 miss（A+链接），`lx_prog.h` 不含 A 的 dyn typedef/vtable/shim，`u_a.c` 注入前置 typedef/vtable/强转与调用析构 helper/两 trait 具体 vtable/drop shim，`u_b.c` 不注入；设计稿 §0/§3/§5/§6、教程 24.3-24.4、PROGRESS 66 同步；验证 102 测试二进制全绿、docs 81 文件/362 块（157 跳过）、reference/双 fmt/AIGC 全过 | doubao-agent | `feat/incremental-dyn` | 12-21 | `bd34b35` |

| lxui 浮层容器控件细化第九批：Popover/Sheet/Drawer/DropdownMenu/ContextMenu/MenuBar/Menu/HoverCard/FloatingPanel Content 变体 + paint 真实绘制（1px 圆角外框/箭头/抓取柄/侧边强调边/菜单栏底边/浮动面板标题带）+ ROLE_MENU/ROLE_MENUBAR + KIND 48..56 + paint_demo T 段与 overlay_widget_demo 回归 + 设计稿 §7.39/PROGRESS/lib.lx 同步 | wangmingfa | `feat/lxui-overlay-containers` | 2026-12-21 | `a6c92b7` |

| UDP 组播与广播选项：`core::net::UdpSocket`/`AsyncUdpSocket` 新增 `set_broadcast`、`join_multicast_v4`/`leave_multicast_v4`、`join_multicast_v6`/`leave_multicast_v6`、`set_multicast_loop_v4`/`set_multicast_ttl_v4`、`set_multicast_loop_v6`/`set_multicast_ttl_v6`；新增内建 `net_udp_option_fd`（codegen 发射抽成独立 `gen_net_udp_option_builtin` 避免 call_inner 栈溢出）与双平台运行时 `lx_net_udp_option`（POSIX `inet_pton` / Windows `InetPtonA`）；TTL 0..255、IPv4/IPv6 字面量、负接口索引与关闭后拒绝校验；设计稿 v1、示例 `examples/std/net_udp_options.lx`/`examples/async/async_udp_options.lx`、离线回归 `tests/core/net_udp_options.lx`、集成测试 `crates/lx/tests/net_udp_unix.rs`、教程 17.16.4/19.9、SPEC v1.22、设计 v2 §6.3 与 22.reference 同步；同时修正设计 v2 中 HTTPS 服务端仍标“仍缺”的过期表述 | doubao-agent | `feat/net-udp-mcast` | 2026-12-21 | `f452ce1` |

| 增量编译第七批（drop glue 按引用注入）：split 下 struct/enum/vec/map 的 drop glue 原型与定义改为 `SplitOut.glue_chunks`（原型全部先于定义），公共头留 `/*__LX_GLUE_DECLS__*/`；`generate_split` 依赖闭包升级为 `resolve_split_parts` 固定点（用户原型 + 类型/全局/glue 三组 chunk 选中，glue 定义调用 `<T>_drop` 拉入用户原型，原型签名再拉入类型 chunk，公共头已选 chunk 标识符作单元侧 `skip_idents` 防重定义）；glue 段抽成 `emit_drop_glue_section` 避免撑大 `emit` 的 1MB 工作线程栈帧（framework_demo 深层表达式 codegen 栈余量敏感）；`incremental_build.rs` 新增 `split_drop_glue_change_stays_out_of_public_header`（共 10 例）：改 A 内带用户 `drop()` 的 struct 仅 2 miss（A + 链接），其余全命中，`lx_prog.h` 不含 `a__Bag`/`lx_drop_a__Bag`，`u_a.c` 注入类型/glue 定义/带出的 `a__Bag_drop(` 原型，`u_b.c` 不注入；设计稿 §0/§3/§5/§6、教程 24.3-24.4、PROGRESS 65 同步；验证 102 测试二进制全绿、docs 80 文件/361 块（157 跳过）、reference/双 fmt/AIGC 全过 | doubao-agent | `feat/incremental-glue` | 12-21 | `caca824` |
| lx check 包内子模块按包根解析：从文件目录向上找最近 `lx.toml` 作包根，`@` 指向包根、文件按相对模块路径展开，依赖清单也从包根读；`lx check packages` 66 文件全过；新增 `crates/lx/tests/check_pkg.rs`、教程 2.8/20.1、PROGRESS 同步 | wangmingfa | `fix/check-pkg-root` | 2026-12-21 | `ae919ec` |
| 增量编译第六批（用户类型 typedef 按引用注入）：split 下 typedef 段按 `TdItem` 生成 `SplitOut.type_chunks`（主类型名 + 定义），公共头留 `/*__LX_TYPE_DEFS__*/` 占位；`generate_split` 新增 `chunk_closure`/`chunks_text`，在公共头保留文本（含注入的用户原型）与各单元文本（含私有 typedef、静态原型、注入的用户原型）上对类型/全局 chunk 求传递依赖闭包，按原序注入公共头或单元顶部，已进公共头的 chunk 不重复注入；`emit_enum_tag` 改纯文本 `enum_tag_text`，整段输出不变；`incremental_build.rs` 新增 1 例（共 9 例）：改 A 内嵌套普通 struct 仅 2 miss（A + 链接），其余全命中，`lx_prog.h` 不含 `a__Pt`/`a__Inner`，`u_a.c` 带齐依赖定义；设计稿/教程 24.3-24.4/PROGRESS 64 同步；验证 101 测试二进制全绿、docs 80 文件/361 块（157 跳过）、reference/双 fmt/AIGC 全过 | doubao-agent | `feat/incremental-types` | 12-21 | `133ca8d` |
| lxui 数据组控件细化第八批：List/KeyedList/Table/TableColumn/Tree/TreeItem/Pagination/DescriptionList Content 变体 + paint 真实绘制 + 无障碍角色 + frame kind + demo/回归 | wangmingfa | `feat/lxui-data` | 2026-12-21 | `5be9807` |
| HTTPS 服务端设计 v1 实现：`core::http_server` 新增 `HttpListener`/`HttpsListener`/`HttpServerConn`/`HttpServerRequest`/`HttpServerResponse`，拉取式异步 HTTP/1.1 明文+HTTPS 服务端（keep-alive、Content-Length/chunked、ALPN 仅 `http/1.1`、mTLS 对端证书查询、托管响应头；因 LX0215 采用 `quiesce().await` + 同步 `close()` 两段式）；`TlsServerConfig::alpn_protocols`、`core::http::bytes_to_str` 公开；示例 `examples/async/http_server.lx`/`https_server.lx`、离线回归 `tests/core/http_server.lx`、集成测试 `crates/lx/tests/http_server.rs`；教程 17.16.7/19.9、SPEC v1.21、设计 v2 §6.3、设计稿 v1 与 22.reference 同步；边界：不支持流水线请求与 HTTP/2 服务端 | doubao-agent | `feat/http-server` | 2026-12-21 | `5b9b058` |

| 增量编译第五批（全局变量声明按引用注入）：split 下 `emit_global_decls` 把每个全局的 gslot typedef/extern/accessor 原型包成 `header_chunks`（关联标识符 + 文本），公共头留 `/*__LX_GLOBAL_DECLS__*/` 与稳定 `lx_init_globals` 原型，`generate_split` 按单元/头文件文本引用注入 chunk；A 新增全局仅 3 miss（A + `*entry` + 链接），公共头不含 gslot/访问器；`incremental_build.rs` 新增 1 例（共 8 例），设计稿/教程 24.3/PROGRESS 63 同步；验证 100 测试二进制全绿、docs 79 文件/361 块、reference/双 fmt/AIGC 全过 | doubao-agent | `feat/incremental-globals` | 12-21 | `406406c` |
| 增量编译第四批（split 并行编译 + 多文件默认自动切分）：`build_split_files` 用 `std::thread::scope` 并行编译 `lx_rt.c` 与各 `u_*.c`（结果按 writes 顺序回收、错误顺序确定，14 单元冷构建 3.42s→约 1.0s）；`lx build`/`lx run` 对非 `@core` 源文件 >1 的多文件项目默认自动切分并提示，`--emit-c` 仍默认单份 C、`LX_NO_AUTO_SPLIT=1` 可关；`incremental_build.rs` 新增 1 例（共 7 例），设计稿/教程 24.3-24.4/PROGRESS 62 同步；验证 100 测试二进制全绿、docs 79 文件/361 块、reference/双 fmt/AIGC 全过 | doubao-agent | `feat/incremental-autosplit` | 12-21 | `9db0e86` |
| lxui 表单与容器控件细化第七批：SidebarItem/Field/Dialog/AlertDialog Content 变体 + paint 真实绘制 + 无障碍角色 + frame kind + demo/回归 | wangmingfa | `feat/lxui-form` | 2026-12-21 | `839c3b5` |
| 增量编译第三批（`--split` 接入 `CodegenCache`）：`CodegenCache` 新增 `key.split` 整份 `SplitFiles` 缓存（magic `LXCGEN02`，`rt_header`/`rt_source`/`prog_header` + 全部单元内容），`get_split`/`put_split` 走临时文件+rename 并校验尾长；`build()` 在展开模块后先查缓存，命中直接走抽出的 `build_split_files`（`--emit-c` 也命中），未命中才跑全量前端并在 `generate_split` 成功后写回；未改源码热构建跳过前端且零 cc，改 A 后前端重跑但对象/链接仍仅 2 miss；`incremental_build.rs` 新增 1 例（共 6 例），设计稿/教程 24.3-24.4/PROGRESS 61 同步；验证 100 测试二进制全绿、docs 79 文件/361 块、reference/双 fmt/AIGC 全过 | doubao-agent | `feat/incremental-split-cache` | 12-21 | `5828671` |
| 增量编译第二批（收窄 `--split` 公共头失效面）：`csplit::split_program` 不再自动汇总各单元函数原型进公共头，新增 `defined_prototype_pairs`，`generate_split` 按 ASCII 标识符引用把原型注入公共头/对应单元顶部；split 下 async 生成导出启动器 `lx_async_start_<key>`、env typedef/poll/cancel 单元私有，普通调用/方法/关联函数/dyn shim/FFI 同步适配器/async main 统一走 starter；新增 `suspending_fn_decls` + `ensure_async_fn_poll` 修复跨模块 async 预生成顺序 LX0251；迭代器状态 typedef/static `_nx` 与 `with_timeout`/`race` 站点 poll 落所属单元；`incremental_build.rs` 新增 2 例（共 5 例）、codegen/csplit 单测与设计稿/教程 24.3-24.4/PROGRESS 60 同步；验证 100 测试二进制全绿、docs 79 文件/361 块、reference/双 fmt/AIGC 全过。残余边界：用户类型/drop glue/全局声明/共享 `*inst` 泛型实例仍在公共头 | doubao-agent | `feat/incremental-header` | 12-21 | `44613ae` |
| TLS 服务端阶段 2a：服务端 ALPN 选择（`TlsServerConfig::set_alpn`，配置期校验空列表/空协议/超 255 字节，`SSL_CTX_set_alpn_select_cb` 按服务端顺序选择，未配置/客户端无 ALPN 返回 NOACK 继续握手）与对端证书主题/ALPN 查询（`TcpStream`/`AsyncTcpStream` 的 `tls_peer_subject()`/`tls_alpn_selected()`）；新增内建 `net_tls_ctx_add_alpn`/`net_tls_peer_subject`/`net_tls_alpn_selected` 与 OpenSSL 动态符号；新内建 codegen 处理抽成独立方法避免扩大 `call_inner` 栈帧（修复 debug 下 lxui framework demo 编译栈溢出）；新增 `tls_server_alpn_and_peer_subject` 集成测试、扩展离线回归与同步/异步示例，教程 17.16.6/19.9、SPEC v1.20、设计 v2 §6.3、TLS 设计 v1 与 22.reference 同步；`test-fast.sh` 100 二进制全绿，docs 79 文件/361 passed/155 skipped；边界：HTTPS 服务端（阶段 2b）另立设计稿 | doubao-agent | `feat/tls-alpn` | 2026-12-21 | `cc7fc67` |
| lxui 浮层与菜单控件细化第六批：MenuItem/Submenu/MenuLabel/MenuSeparator/Toast/Tooltip Content 变体 + paint 真实绘制 + 无障碍角色 + frame kind + demo/回归 | wangmingfa | `feat/lxui-overlay` | 2026-12-21 | `7977f40` |
| lxui 展示与按钮控件细化第五批：Button/Toggle/Badge/Alert/Kbd/Empty Content 变体 + paint 真实绘制 + 无障碍角色 + frame kind + demo/回归 | wangmingfa | `feat/lxui-buttons` | 2026-12-21 | `d5fe089` |
| lxui 输入控件细化第四批：TextInput/Textarea/NumberInput/Select/Combobox/TimeInput Content 变体 + paint 真实绘制 + 无障碍角色 + frame kind + demo/回归 | wangmingfa | `feat/lxui-inputs` | 2026-12-21 | `45200dc` |
| 增量编译第一批（对象缓存 + 链接缓存 + `--split` 单元复用）：`BuildCache` 按「生成 C/公共头/cc/flags/target」缓存 `obj-<key>.o`，按「有序对象键 + FFI 源摘要/cc/ldflags/target」缓存 `bin-<key>`，失败/不可写回退现编现链；`codegen.rs` 切分模式局部计数器按顶层 C 函数隔离、辅助符号/编号加单元前缀、闭包/spawn env typedef 与静态原型/async poll 定义回所属单元、iter 状态类型按单元命名；`LX_NO_BUILD_CACHE`/`LX_BUILD_CACHE_DIR`/`LX_BUILD_CACHE_STATS`；新增 `incremental_build.rs` 3 例与设计稿《流星语言增量编译设计-v1》；验证单文件热构建/热 run 零 cc、`--split` 改 A 仅重编 A 单元 + 链接（2 miss）、改 async main 仅重编 root 单元；`test-fast.sh` 99 二进制全绿、docs 78 文件/360 块、reference/双 fmt/AIGC 全过 | doubao-agent | `feat/incremental-build` | 12-21 | `8fab19b` |
| lxui 输入控件细化第三批：ColorPicker/DatePicker/DateRangePicker/Calendar Content 变体 + paint 真实绘制 + 无障碍角色 + frame kind + demo/回归 | wangmingfa | `feat/lxui-pickers` | 2026-12-21 | `6d5a332` |
| lxui 输入控件细化第二批：Progress/Spinner/Skeleton Content 变体 + paint 真实绘制 + 无障碍角色 + frame kind + demo/回归 | wangmingfa | `feat/lxui-progress` | 2026-12-21 | `456de1c` |
| lxui 输入控件细化第一批：Slider/RangeSlider Content 变体 + paint 真实绘制 + 无障碍角色 + frame kind + demo/回归 | wangmingfa | `feat/lxui-slider` | 2026-12-21 | `c4e8e82` |
| lxpf 平台字体光栅化：`font_rasterize` CoreText → 8-bit alpha 位图 + demo/回归 | wangmingfa | `feat/lxpf-raster` | 2026-12-21 | `a821995` |
| 去掉 `match` 的 `__extension__ ({ … })`：任意子表达式位置统一降为普通语句块 + `_mv{id}` 块级临时量（`Codegen.hoist` 提升缓冲由 `gen_stmt` 前置；`&&`/`||` 右操作数、`while` 条件、else-if、守卫/臂体、块值尾表达式、闭包、catch、defer、async 状态机挂起点、spawn 任务体各自 `hoist_scope` 隔离，defer 体内联块保持退出时求值）；数组返回值走临时数组 + `emit_val_assign`；带守卫 if 链改用块内 `_md{id}` 标志收敛分支，去掉 `m_end_*` goto 避免 defer 双份内联撞标签；嵌套 match 取号改为先自增 `block_id` 修掉 JSON derive/lxui dispatch 回归。新增 `tests/core/match_hoist.lx` + `crates/lx/tests/match_hoist.rs`（运行输出 + `--emit-c` 断言 match 块不在 `__extension__` 内、纯 match 函数零 `__extension__`/无 `m_end_`），更新 codegen 单测期望；TLS 设计 §9.4/§9.6/§9.8、PROGRESS、SPEC-CORE 同步。验证：`test-fast.sh` 98 个测试二进制全绿、docs 77 文件/360 块（154 跳过）、reference、双 fmt、AIGC 全过 | doubao-agent | `feat/match-hoist` | 12-21 | `0d62762` |
| lxpf macOS 真实现收尾：字体 `font_glyph_info` ABI 修正 + 已加载字体度量 + 剪贴板 UTI 往返 + 无障碍注册/焦点校验 | wangmingfa | `feat/lxpf-macos` | 2026-12-21 | `57f5c7c` |
| P3 TLS 服务端与 mTLS 阶段 1：`core::net::{TlsClientAuth, TlsServerConfig, TlsClientConfig, TlsListener, AsyncTlsListener}`、`TcpStream`/`AsyncTcpStream` `connect_tls_with`/`start_tls_with`；运行时 OpenSSL 服务端 ctx/证书私钥 CA/`SSL_accept`/同步 accept 握手超时联动/异步 accept 握手 future（取消只清理本次连接）与 mTLS 分级错误；修复 `TcpStream::connect_tls` 构造流 UAF；新增 `examples/std/tls_server.lx`、`examples/async/async_tls_server.lx`、`tests/core/net_tls_server.lx`、`crates/lx/tests/tls_server.rs`；教程 17.16.6/19.9、设计 v2 §6.3、TLS 设计 v1、SPEC v1.19 与 22.reference 同步；六条门禁全绿（98 测试二进制，docs 78 文件/361 块）。阶段 2 剩余服务端 ALPN、对端证书/ALPN 查询、HTTPS 服务端 | doubao-agent | `feat/tls-server` | 2026-12-21 | `7e4c516` |
| lxui 阶段 2/6 图标几何表：`lxui::icons` 内置 18 图标路径表 + paint 按名描边 `Content::Image` | wangmingfa | `feat/lxui-icons` | 2026-12-21 | `0dc3151` |
| P3 网络 UDP：`core::net::UdpSocket` / `AsyncUdpSocket` 完整基础集（bind/connect/send/recv/send_to/recv_from/local_port/set_timeout/close，异步收发与取消语义，65507 上限、`max` 截断与 `max==0` 固定错误，空 host bind 通配，bind/connect/send_to 域名解析）；运行时同步 POSIX/Windows `lx_net_udp_*` 与异步 `lx_anet_udp_*`/`lx_anet_res_*`，内建 `net_udp_*_fd` / `net_async_udp_*`；测试/示例/教程 17.16.4、19.9、设计稿与 SPEC v1.17 同步；六条门禁全绿（97 测试二进制，docs 77 文件/359 块） | doubao-agent | `feat/net-udp-unix` | 2026-12-21 | `ffb24dd` |
| P3 网络 Unix domain socket：`UnixStream`/`UnixListener`/`AsyncUnixStream`/`AsyncUnixListener`（POSIX AF_UNIX 完整、Windows stub，路径校验/不自动 unlink/不删路径，异步 connect EINPROGRESS + SO_ERROR，accept 取消只摘 waiter）；内建 `net_unix_connect_fd`/`net_unix_listen_fd`/`net_unix_accept_fd` 与 `net_async_unix_connect`/`net_async_unix_accept`；测试/示例/教程 17.16.5、19.9、设计稿与 SPEC v1.18 同步；六条门禁全绿（97 测试二进制，docs 77 文件/360 块） | doubao-agent | `feat/net-udp-unix` | 2026-12-21 | `f364586` |
| P2 单个模板字符串插值过多（约 20+ 处 `${...}`）时 `lx build` 代码生成栈溢出（`thread '<unknown>' has overflowed its stack`）：拆成多个 `println` 可绕开；需定位 codegen 模板插值递归/栈消耗并修复，回归可用 `packages/lxui/examples/paint_demo/main.lx` 的 X 段（22 处插值） | 小 | `crates/lx/src/codegen.rs` | 12-21 lxui 第十七批发现；验收：单模板 22+ 插值可正常编译运行，不栈溢出 |
| lxui 阶段 3 第六批：文本排版接入绘制（UAX#14 像素断行 + bidi 重排 + 文本对齐） | wangmingfa | `feat/lxui-textlayout` | 2026-12-21 | `162b3bb` |
| lxui 阶段 8 第一批：测试 harness `lxui::frame`（element 断言 + 位图快照） | wangmingfa | `feat/lxui-frame` | 2026-12-21 | `517447e` |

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
   和功能提交放在同一笔里。只动自己加的行。归档时顺手清一遍待认领池：本次做完的覆盖掉的
   行删掉，只做了一半的把行改写成剩余缺口；实现中发现的新缺口 / 已知限制，拆成一条候选
   回写进来。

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
