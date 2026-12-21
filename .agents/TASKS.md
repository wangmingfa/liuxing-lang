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
<<<<<<< HEAD
| P3 | 增量编译后续批次：前端 lex/parse/sema 按文件/模块依赖缓存；收窄 `--split` 公共头失效面（async env typedef、迭代器状态类型、`with_timeout`/`race` 站点 poll 等移入单元或改构造 helper，避免新增声明让全部单元重编）；评估默认多模块构建自动切分并控制冷编译开销 | 大 | `crates/lx/src/main.rs`、`crates/lx/src/codegen.rs`、`crates/lx/src/sema.rs`、`crates/lx/src/module.rs`、`docs/design/流星语言增量编译设计-v1.md` | 第一批（对象/链接缓存 + `--split` 模块 `.o` 复用，见已完成 `8fab19b`）已落地；边界见设计稿 §5：前端仍全量、公共头声明变化仍全量失效、泛型实例集中 `*inst`、默认构建不自动切分 |
| P3 | 网络剩余缺口（L2 async socket、取消联动与 `quiesce`、异步 DNS resolver、`AsyncTcpListener`、`core::http_async`、事件驱动 poller、TLS 客户端、HTTP/2 多路复用与连接池、HTTP/1.1 keep-alive 与连接池、socket 选项、UDP `UdpSocket`/`AsyncUdpSocket`、Unix domain socket `UnixStream`/`UnixListener`/`AsyncUnixStream`/`AsyncUnixListener` 均已落地，见已完成）：TLS 服务端/mTLS 未支持；UDP 组播/广播；Unix 抽象命名空间、`SOCK_DGRAM`、传递 fd/凭据（`SCM_RIGHTS`/`SCM_CREDENTIALS`）；Windows AF_UNIX；TLS/HTTP over Unix socket | 中 | `core/net.lx`、`core/http_async.lx`、`crates/lx/src/codegen.rs`、`docs/design/流星语言系统接口分层设计-v2.md`、`docs/design/流星语言网络UDP与UnixSocket设计-v1.md` | 12-21 按实现回写；验收沿用设计 v2 §6.2/§6.3 与 UDP/Unix 设计 v1 剩余边界；TLS 服务端/mTLS 需先出设计稿 |
=======
| P3 | 网络剩余缺口（L2 async socket、取消联动与 `quiesce`、异步 DNS resolver、`AsyncTcpListener`、`core::http_async`、事件驱动 poller、TLS 客户端/服务端与 mTLS 阶段 1、HTTP/2 多路复用与连接池、HTTP/1.1 keep-alive 与连接池、socket 选项、UDP `UdpSocket`/`AsyncUdpSocket`、Unix domain socket `UnixStream`/`UnixListener`/`AsyncUnixStream`/`AsyncUnixListener` 均已落地，见已完成）：TLS 服务端阶段 2（服务端 ALPN 选择、对端证书/ALPN 查询、HTTPS 服务端）；UDP 组播/广播；Unix 抽象命名空间、`SOCK_DGRAM`、传递 fd/凭据（`SCM_RIGHTS`/`SCM_CREDENTIALS`）；Windows AF_UNIX；TLS/HTTP over Unix socket | 中 | `core/net.lx`、`core/http_async.lx`、`crates/lx/src/codegen.rs`、`docs/design/流星语言系统接口分层设计-v2.md`、`docs/design/流星语言TLS服务端与mTLS设计-v1.md`、`docs/design/流星语言网络UDP与UnixSocket设计-v1.md` | 12-21 TLS 服务端/mTLS 阶段 1 已归档；验收沿用设计 v2 §6.2/§6.3、TLS 设计 v1 阶段 2 与 UDP/Unix 设计 v1 剩余边界 |
| P3 | 去掉 `match` 的 `__extension__ ({ … })`：MSVC / `-pedantic-errors` 会拒 | 大 | parser/sema/codegen | 要引 MIR 或临时变量提升；和「类型转换表」一起做才划算 |
>>>>>>> feat/tls-server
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

<<<<<<< HEAD
| lxui 输入控件细化第四批：TextInput/Textarea/NumberInput/Select/Combobox/TimeInput Content 变体 + paint 真实绘制 + 无障碍角色 + frame kind + demo/回归 | wangmingfa | `feat/lxui-inputs` | 2026-12-21 | `45200dc` |
| 增量编译第一批（对象缓存 + 链接缓存 + `--split` 单元复用）：`BuildCache` 按「生成 C/公共头/cc/flags/target」缓存 `obj-<key>.o`，按「有序对象键 + FFI 源摘要/cc/ldflags/target」缓存 `bin-<key>`，失败/不可写回退现编现链；`codegen.rs` 切分模式局部计数器按顶层 C 函数隔离、辅助符号/编号加单元前缀、闭包/spawn env typedef 与静态原型/async poll 定义回所属单元、iter 状态类型按单元命名；`LX_NO_BUILD_CACHE`/`LX_BUILD_CACHE_DIR`/`LX_BUILD_CACHE_STATS`；新增 `incremental_build.rs` 3 例与设计稿《流星语言增量编译设计-v1》；验证单文件热构建/热 run 零 cc、`--split` 改 A 仅重编 A 单元 + 链接（2 miss）、改 async main 仅重编 root 单元；`test-fast.sh` 99 二进制全绿、docs 78 文件/360 块、reference/双 fmt/AIGC 全过 | doubao-agent | `feat/incremental-build` | 12-21 | `8fab19b` |
| lxui 输入控件细化第三批：ColorPicker/DatePicker/DateRangePicker/Calendar Content 变体 + paint 真实绘制 + 无障碍角色 + frame kind + demo/回归 | wangmingfa | `feat/lxui-pickers` | 2026-12-21 | `6d5a332` |
| lxui 输入控件细化第二批：Progress/Spinner/Skeleton Content 变体 + paint 真实绘制 + 无障碍角色 + frame kind + demo/回归 | wangmingfa | `feat/lxui-progress` | 2026-12-21 | `456de1c` |
| lxui 输入控件细化第一批：Slider/RangeSlider Content 变体 + paint 真实绘制 + 无障碍角色 + frame kind + demo/回归 | wangmingfa | `feat/lxui-slider` | 2026-12-21 | `c4e8e82` |
| lxpf 平台字体光栅化：`font_rasterize` CoreText → 8-bit alpha 位图 + demo/回归 | wangmingfa | `feat/lxpf-raster` | 2026-12-21 | `a821995` |
| 去掉 `match` 的 `__extension__ ({ … })`：任意子表达式位置统一降为普通语句块 + `_mv{id}` 块级临时量（`Codegen.hoist` 提升缓冲由 `gen_stmt` 前置；`&&`/`||` 右操作数、`while` 条件、else-if、守卫/臂体、块值尾表达式、闭包、catch、defer、async 状态机挂起点、spawn 任务体各自 `hoist_scope` 隔离，defer 体内联块保持退出时求值）；数组返回值走临时数组 + `emit_val_assign`；带守卫 if 链改用块内 `_md{id}` 标志收敛分支，去掉 `m_end_*` goto 避免 defer 双份内联撞标签；嵌套 match 取号改为先自增 `block_id` 修掉 JSON derive/lxui dispatch 回归。新增 `tests/core/match_hoist.lx` + `crates/lx/tests/match_hoist.rs`（运行输出 + `--emit-c` 断言 match 块不在 `__extension__` 内、纯 match 函数零 `__extension__`/无 `m_end_`），更新 codegen 单测期望；TLS 设计 §9.4/§9.6/§9.8、PROGRESS、SPEC-CORE 同步。验证：`test-fast.sh` 98 个测试二进制全绿、docs 77 文件/360 块（154 跳过）、reference、双 fmt、AIGC 全过 | doubao-agent | `feat/match-hoist` | 12-21 | `0d62762` |
| lxpf macOS 真实现收尾：字体 `font_glyph_info` ABI 修正 + 已加载字体度量 + 剪贴板 UTI 往返 + 无障碍注册/焦点校验 | wangmingfa | `feat/lxpf-macos` | 2026-12-21 | `57f5c7c` |
=======
| P3 TLS 服务端与 mTLS 阶段 1：`core::net::{TlsClientAuth, TlsServerConfig, TlsClientConfig, TlsListener, AsyncTlsListener}`、`TcpStream`/`AsyncTcpStream` `connect_tls_with`/`start_tls_with`；运行时 OpenSSL 服务端 ctx/证书私钥 CA/`SSL_accept`/同步 accept 握手超时联动/异步 accept 握手 future（取消只清理本次连接）与 mTLS 分级错误；修复 `TcpStream::connect_tls` 构造流 UAF；新增 `examples/std/tls_server.lx`、`examples/async/async_tls_server.lx`、`tests/core/net_tls_server.lx`、`crates/lx/tests/tls_server.rs`；教程 17.16.6/19.9、设计 v2 §6.3、TLS 设计 v1、SPEC v1.19 与 22.reference 同步；六条门禁全绿（98 测试二进制，docs 78 文件/361 块）。阶段 2 剩余服务端 ALPN、对端证书/ALPN 查询、HTTPS 服务端 | doubao-agent | `feat/tls-server` | 2026-12-21 | `7e4c516` |
>>>>>>> feat/tls-server
| lxui 阶段 2/6 图标几何表：`lxui::icons` 内置 18 图标路径表 + paint 按名描边 `Content::Image` | wangmingfa | `feat/lxui-icons` | 2026-12-21 | `0dc3151` |
| P3 网络 UDP：`core::net::UdpSocket` / `AsyncUdpSocket` 完整基础集（bind/connect/send/recv/send_to/recv_from/local_port/set_timeout/close，异步收发与取消语义，65507 上限、`max` 截断与 `max==0` 固定错误，空 host bind 通配，bind/connect/send_to 域名解析）；运行时同步 POSIX/Windows `lx_net_udp_*` 与异步 `lx_anet_udp_*`/`lx_anet_res_*`，内建 `net_udp_*_fd` / `net_async_udp_*`；测试/示例/教程 17.16.4、19.9、设计稿与 SPEC v1.17 同步；六条门禁全绿（97 测试二进制，docs 77 文件/359 块） | doubao-agent | `feat/net-udp-unix` | 2026-12-21 | `ffb24dd` |
| P3 网络 Unix domain socket：`UnixStream`/`UnixListener`/`AsyncUnixStream`/`AsyncUnixListener`（POSIX AF_UNIX 完整、Windows stub，路径校验/不自动 unlink/不删路径，异步 connect EINPROGRESS + SO_ERROR，accept 取消只摘 waiter）；内建 `net_unix_connect_fd`/`net_unix_listen_fd`/`net_unix_accept_fd` 与 `net_async_unix_connect`/`net_async_unix_accept`；测试/示例/教程 17.16.5、19.9、设计稿与 SPEC v1.18 同步；六条门禁全绿（97 测试二进制，docs 77 文件/360 块） | doubao-agent | `feat/net-udp-unix` | 2026-12-21 | `f364586` |
| lxui 阶段 3 第六批：文本排版接入绘制（UAX#14 像素断行 + bidi 重排 + 文本对齐） | wangmingfa | `feat/lxui-textlayout` | 2026-12-21 | `162b3bb` |
| lxui 阶段 8 第一批：测试 harness `lxui::frame`（element 断言 + 位图快照） | wangmingfa | `feat/lxui-frame` | 2026-12-21 | `517447e` |
| lxui 文本绘制（内置 8×8 点阵字体）：新增 `font.lx`（ASCII 0x20–0x7E 点阵字形表 + `glyph_rows`/`glyph_pixel`/`text_width`/`text_height`/`grapheme_advance`），`paint.lx` 的 `paint_text` 改画真实字形（缩放、换行、折行、line_clamp、非 ASCII 回退占位块）；示例 `examples/font_demo/` 与回归同步 | wangmingfa | `feat/lxui-font` | 12-21 | `e8a3884` |
| lxui 绘制通道（paint pass）：`paint.lx` 把 `Widget` 值树按 `LayoutTree` 绝对矩形画进 `Bitmap`（背景/圆角/渐变/边框/焦点环/阴影/裁剪/透明度/缩放 + Content 形状：Rule/Check/Radio/Switch/Image/Text 占位，Check/Radio/Switch 主题色，`paint_widget`/`render_widget`）；示例 `examples/paint_demo/` 与回归同步 | wangmingfa | `feat/lxui-paint` | 12-21 | `4cf9d03` |
| P0 fix(ci) 红灯清零：①`codegen.rs` 生成的运行库头把 `#include <sys/wait.h>` 移入 `#ifndef _WIN32`（MinGW 无此头，Windows 所有生成程序与文档校验此前全灭）；②`codegen.rs` 的 Windows 网络运行时补 `lx_net_detail`（TLS 运行时同步/异步共用，Windows 分支此前只定义了 `lx_net_lit`/`lx_net_err_win`）；③`buildcfg.rs` 两个单测去掉「`linux-x86_64`/`macos-aarch64` 一定不是宿主」的写死假设，改为按宿主动态选 OS/arch 不同的目标；④`build_target.rs` 的 run 端到端测试不再拿空目录当宿主 `--sysroot`（GCC 15 会丢系统头），改测 `--target` 成功路径 + 假 `--cc` 验证 `--sysroot/--cc` 被接受，交叉提示/显式 cc 静默测试也改用与宿主不同的目标（避免 ubuntu 上假通过）；⑤lxpf macOS 实现合并后 CI 余红：`platform.c` 的 `lxpf_font_load` 非 Apple 分支误写 `(void)len` 改为 `path_len`，`platform_ffi.rs` 加 `#![cfg(target_os = "macos")]`（其他平台是 stub）并 `cargo fmt` 过代码质量 job；⑥Windows 余红：`lx test` 编译测试/文档示例补 `.args(&spec.ldflags)`（此前缺 `-lws2_32` 导致一批 suite 链接失败），Windows DNS 解析前调 `lx_net_wsa()`（异步 h2 在建 socket 前解析域名未初始化 Winsock），`proc.rs` 加 `#![cfg(unix)]`（v1 仅 POSIX），LSP `path_to_uri` 先 normalize 路径（Windows `\` 与 `/` 生成 URI 不一致导致 Overlay 找不到已打开配置），`check_parallel.rs` 断言前把 `\` 归一到 `/`；⑦`http2.rs` 测试服务器 delayed_resp 改为先递减 `open` 名额再发响应（避免客户端收到 END_STREAM 立刻发下一流时被误判超限的 Windows 竞态，且不在持有 stat_lock 时做 socket 发送）。验证：本机 buildcfg 9/9、build_target 7/7、platform_ffi 1/1、platform.c 两分支 `-fsyntax-only` 通过、`test-fast.sh` 95 二进制仅既有 tls 2 + http2 7 环境性失败、docs 76 文件/510 块（358 通过/152 跳过）、reference、双 fmt、AIGC 全过；CI run 50613572015（head `8c77925`）全部 17 个 job 绿（ubuntu/macos-15-intel/macos-latest/windows-latest 测试分片 + 四平台文档门禁 + 代码质量/Tree-sitter/ASan） | doubao | `fix/ci-red` | 12-20 | `8c77925`（分支已反合 main） |
| P2 CI 提速（保持全部测试）：`scripts/test-fast.sh` 增 `TEST_PROFILE=release`（release lx/测试二进制，本地实测 ffi 89→25s、core_std 79→13s）、`TEST_SHARDS/TEST_SHARD`（按套件历史耗时 LPT 均衡分片，并集=全集、每二进制只跑一片）、`TEST_TIMEOUT`（超时杀进程树记 rc=124，防 Windows 网络测试挂死）、`TEST_LOG_DIR`（失败日志留存）；`ci.yml` 的 test 按 OS 分片（ubuntu/intel 3、macos-latest 2、windows 2）走 release + 300s 超时并删单独 debug/release 构建步，文档/参考手册/示例冒烟/丢弃审计拆成独立 checks job 与 test 并行，失败诊断不再重跑整轮 cargo test。验证：分片并集 95/95 无重无漏（2 片 49+46）；本地 release 两片全量跑完（仅既有 tls 2 + http2 7 环境性失败，墙钟 74.1/92.6s，合计 637.7s vs debug 1098s）；超时假二进制验证 rc=124；docs 76/358、reference、双 fmt、AIGC 全过；CI run `50602951342`（057fa89）：ubuntu 三分片 3m13/3m38/2m57（运行墙钟 104.6/127.4/95.9s）、intel 三分片 5m27/4m38/4m45（86.3/84.2/59.8s）、macos-latest 分片 2m20/3m13（56.9/88.3s）、Windows 分片 8m25/8m55（net/net_options 各 300s 超时按预期 rc=124，不再拖满 55 分钟）；文档与门禁 checks job 1m43–2m43 并行完成；剩余红均为 main 既有回归（ubuntu build_target/buildcfg、macos-latest buildcfg、Windows 多数套件 rc=101） | doubao | `perf/ci-test-speed` | 12-20 | `8649a00` |
| P2 `test-fast.sh` 耗时统计：Python worker 跨平台量每个二进制墙钟（含子进程），跑完即打印 `test-fast: [  12.3s] rc=0 <name>`（job 被取消/超时也能在日志看到已完成与卡住的二进制），结束后按耗时降序汇总全部二进制并给运行墙钟/二进制耗时合计/并行度；失败详情改由 `<name>.fail` 标记文件驱动避免 Windows 并发追加抢锁；PROGRESS 同步。验证：本机墙钟 294.1s / 合计 1097.9s / 3.73×（仅既有 tls 2 + http2 7 环境性失败）；CI run `50595093228` 读到三平台耗时表（ubuntu 362.7s/1437.4s、macos-latest 328.3s/974.0s、intel 522.1s/2062.0s；Windows 93/95 完成、仅 net/net_options 未跑完即被新 push 取消），并暴露 main 既有 CI 回归（buildcfg/build_target 在 ubuntu/arm64 失败、Windows 多数二进制 rc=101） | doubao | `chore/test-fast-timing` | 12-20 | `b11d445` |
| P0 Linux 数组值语义失效（CI ubuntu 恒红）+ Linux/CI 余量：①数组值 codegen 改包装 struct 右值 `.a`（`arr_unwrap`/`arr_yield_tail`，覆盖 block/catch/if/loop/match/guarded match/`?`/await/闭包调用/task_group），`tests/array_value.rs` +2 断言/1 例，教程 §8.1 同步，云主机 gcc 11.4 `-O0/-O1/-O2` 验证；②链接把 ldflags 放到对象文件之后（Linux 默认 --as-needed 不再丢弃 `-lm`，修 lxui/f32 的 `floorf/ceilf/sqrtf/powf` undefined reference）；③POSIX 启动 `lx_runtime_init` 忽略 SIGPIPE（修 TLS/http2 写已关闭连接 exit 141）；④`http2_close_all_and_idle_eviction` 两次 `close_all()` 改显式顺序求值（不依赖 C 实参求值顺序）；⑤tls/http2 测试服务器改 bind 0 + ready 文件回写实际端口，TLS 桩服务器去掉 10s 自动退出；⑥`test-fast.sh` 失败时打印对应二进制输出尾部。验证：CI `50583834990` ubuntu/macOS/intel 全绿、Windows 仍超时（main 既有）；本地 docs 76 文件/358 块、lxui 22/22、reference、双 fmt、AIGC 全过 | doubao | `fix/ci-linux-array-value` | 12-20 | `crates/lx/src/{codegen,main}.rs`、`crates/lx/tests/{array_value,http2,tls}.rs`、`scripts/test-fast.sh`、`docs/tutorial/08.collections.md`（合并见 main） |
| `.lx` 检查复用 prelude 基线 + 缓存失效粒度收窄（条目 54）：新增 `crates/lx/src/prelude.rs`（进程级 `PreludeEnv`，阈值 `MIN_UNITS=8` = md 可查块数 + 非 `core/*.lx` 的 `.lx` 文件数，开关 `LX_PRELUDE_REUSE`/`LX_FULL_PRELUDE`，旧 `LX_DOC_*` 仍兼容）与 `crates/lx/build.rs`（编译期算 `src/**/*.rs` 除 `main.rs` 的 FNV-1a 哈希 → `LX_FRONTEND_HASH`）；`module.rs` 拆 `reject_core_names`/`expand_file_with_opts` 并新增 `expand_file_without_core`/`expand_core_only`；`check_file` 在 `dump`/`syntax_only`/`core` 源之外走 `expand_file_without_core` + `sema::check_after`；`docmd` 删本地复用设施改用 `crate::prelude::*`；`main.rs` 缓存指纹改 `compiler_fingerprint()`（版本 + `CACHE_RULES_VERSION` + 前端哈希 + 内嵌 core 哈希，`LX_CHECK_CACHE_STRICT=1` 退回整份 exe）；踩坑 `--verbose` 记号数差 12（`emit` 每模块多一行来源注释）再差 +1（`Tok::Eof`，`core_token_count()` 过滤）。实测（debug、`--no-cache`）`check docs examples core tests` 107.98→4.85 s、`check --verbose examples` 31.36→1.07 s；release 31.18→1.89 s、examples 8.74→0.44 s；`LX_FULL_PRELUDE=1` 全量对拍逐字节一致（examples/tests/docs+core+tests、`-j 1`、`--stream` 排序后、`--dump-ast`、`--syntax-only`、`mod core;` rc=1）；缓存实验只改 `main.rs` 仍 36 hit、改 `sema.rs` 36 miss；`tests/lx_prelude_reuse.rs` 4 例；设计稿《流星语言检查prelude复用推广到-lx-设计-v1》、PROGRESS 条目 54、教程 §20 同步 | doubao | `perf/lx-prelude-and-cache` | 12-19 | `76ec5df`（fast-forward 至 main `76ec5df`） |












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
