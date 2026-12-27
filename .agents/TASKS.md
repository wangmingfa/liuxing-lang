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
| 新增 `docs/design/流星语言错误路径设计-v2.md`（`T raise E` 错误模型设计稿，P0）：12-26 作者拍板方案 B（`raise` 效应 + 内部降级 `Result` ABI）、就地处理只用 `or {}`、E 为任意普通类型（不做 Error 顶类型/隐式 From/错误并集）、隐式自动上抛（`?` 只留 `T?`）、`raise?` 多态一期同做、语法 `T raise E`/`raise expr`；设计稿 13 节覆盖现状基线（542 个 Result 函数、905 行 `return Result::…`、1597 行尾 Ok/Err、0 处 `raise` 标识符冲突、编译器落点 ast/parser/sema/lower/codegen）、效应 `Eff{Pure,Raise(E),Poly(α)}` 与自动上抛、`or` 双基底先错误后 `T?` 消歧与 `fallible or None` 提升、`raise?` 单效应变量合一与实例化（Pure→T / Raise(E)→内部 Result，mangle/ABI 不变；with_timeout/race v1 内层不抛）、defer/errdefer 清理报告、W0121/W0122/W0130/W0131、硬切迁移规则表、阶段 P0–P6、决策 D1–D12、诊断码 LX0350–LX0358、验收 12 条；关闭 TASKS 待决项 Result→raise；P0 无代码改动，`lx check` 该 md 块、AIGC 与 diff 检查通过；同步 PROGRESS 311 | wangmingfa | `docs/result-raise-design` | 12-26 | `6934730c` |
| 窗口默认居中显示：`lxpf_window_create`（macOS）新增 `lxpf_center_window`，按屏幕 `visibleFrame` 把窗口 frame 居中（避开菜单栏/Dock，超大窗口贴左上角），lxui/Linc 默认居中；同步 lxpf/linc README、`window.lx` 注释、PROGRESS 267 | wangmingfa | `feat/window-center` | 12-25 | `4102014` |
| Linc 点 Dock 图标立即回到前台（真正根因）：`lxpf` 事件循环把 `NSEventTypeAppKitDefined`(13)/`NSEventTypeSystemDefined`(14) 交回 `[NSApp sendEvent:]`，修复 `NSApp isActive`/keyWindow/mainWindow 不更新导致窗口等约 1 秒 reopen 才置前；调试日志改 opt-in `LXPF_DEBUG_LOG`；新增踩坑记录 `docs/pitfalls/linc-dock-activation-v2.md` 与索引、PROGRESS 266 | wangmingfa | `fix/linc-dock-event-forward` | 12-25 | `a4bdb3b` |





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
| P2 | Winc M7 剩余边界：Windows ConPTY 实机验证（代码已写，本机 macOS 未编译） | 中 | `packages/lxpf/ffi/platform.c` | 12-23 远端终端鼠标/尺寸与插件 OS 级沙箱（macOS sandbox-exec）已收口（`m7_mouse_check`/`m7_plugin_sandbox` 与 `linc.rs` 回归）；验收：Windows 上 ConPTY 跑通交互终端 |
| P3 | Winc M6 预览富渲染剩余边界：PDF Type3/TrueType/CFF（Type1C、OTTO、CID-keyed CIDFontType0、Type2 全套曲线与 hintmask、实数与定点数）、Type0/CIDFontType2、软蒙版（Alpha/Luminosity、嵌套 Form、/BC、/TR 线性与任意指数、遮罩内图像 XObject）均已落地；仅剩非 macOS OCR 与已知简化边界 | 小 | `packages/lxui/pdf.lx`、`packages/lxpf/ocr.lx` | 12-23 第十四～二十一批收口；验收：pdf_demo 新增 PDF 回归全绿 |
| P2 | lxpf Linux/Windows 平台实现（GTK/Cairo 与 Win32/DirectWrite）：`packages/lxpf/ffi/platform.c` 非 `__APPLE__` 分支目前为 stub，需补齐窗口/事件/剪贴板/字体度量与光栅化等平台实现（本机仅 macOS，标记待办不做） | 大 | `packages/lxpf/ffi/platform.c`、`packages/lxpf/*.lx`、`packages/lxpf/lx.toml` | 12-22 用户指示：非 macOS 平台实现标记为待办任务、本机不做；验收：Linux/Windows 上 `lxpf` 平台 API 与 macOS 行为一致、对应测试通过 |
| P3 | 网络剩余缺口（L2 async socket、取消联动与 `quiesce`、异步 DNS resolver、`AsyncTcpListener`、`core::http_async`、事件驱动 poller、TLS 客户端/服务端与 mTLS 阶段 1、HTTP/2 多路复用与连接池、HTTP/1.1 keep-alive 与连接池、socket 选项、UDP `UdpSocket`/`AsyncUdpSocket`、Unix domain socket `UnixStream`/`UnixListener`/`AsyncUnixStream`/`AsyncUnixListener`、Unix `SOCK_DGRAM` `UnixDatagram`/`AsyncUnixDatagram`、TLS over Unix socket、HTTP over Unix socket 与 HTTP/2 over Unix socket、Unix 抽象命名空间（Linux `@name`）、Unix socket 凭据（`peer_credentials` + Linux 同步/异步 `SCM_CREDENTIALS`）均已落地，见已完成）：Windows AF_UNIX | 中 | `core/net.lx`、`core/http_async.lx`、`crates/lx/src/codegen.rs`、`docs/design/流星语言系统接口分层设计-v2.md`、`docs/design/流星语言TLS服务端与mTLS设计-v1.md`、`docs/design/流星语言网络UDP与UnixSocket设计-v1.md`、`docs/design/流星语言UDP组播广播设计-v1.md` | 12-21 TLS 服务端/mTLS 阶段 1、阶段 2a（ALPN/对端信息）、HTTPS 服务端阶段 2b（`core::http_server`）、UDP 组播/广播与 Unix 抽象命名空间已归档；验收沿用设计 v2 §6.2/§6.3、TLS 设计 v1 与 UDP/Unix 设计 v1 剩余边界 |
| P3（最低） | 包管理：中心化 registry（crates.io 式远程仓库：包发布、版本解析与下载缓存） | 大 | `crates/lx/src/manifest.rs`、`semver.rs`、`lockfile.rs`、`newpkg.rs` | 12-18 拆分新增，优先级最低（远期，本期不做）；等 git 仓库依赖落地后再议；设计先行：仓库协议、发布流程、semver 版本求解、校验与离线缓存 |
| P3 | 属性测试（QuickCheck）：`check(prop, count, seed)` 自动生成输入、`report` 找反例，需 `Arbitrary`/`Shrink`/`Debug` 生成器体系 | 大 | `core/`（新 `quickcheck` 模块）、`sema.rs`/`codegen.rs` | 12-13 MoonBit 测试机制对比新增；设计先行，生成器 + 收缩 + 反例报告 |
| P3 | 标准库时间与数学扩展：结构化时间/Duration/RFC3339，浮点 `round`/`trunc`/`is_nan`/`sin`/`cos`/`log`/`exp`，整数 `checked_*`/`wrapping_*`/`div_ceil`/`count_ones`/`leading_zeros`/`from_str_radix` | 大 | `core/time.lx`（新）、`core/str.lx`、`crates/lx/src/{sema,codegen,refgen}.rs`、`docs/tutorial/{04,05,18,22}.*`、`docs/design/SPEC-CORE.md` | 12-24 标准库盘点新增；现仅 unix_sec/unix_ms/monotonic_*/utc_iso + abs/min/max/clamp/pow/sqrt/floor/ceil/powf；12-27 设计稿已出 `docs/design/流星语言标准库时间与数学设计-v1.md`（P1 数值：浮点 7 方法 + 整数 checked 8/wrapping 6/div_ceil/位计数 2 + `core/str.lx` 的 `to_i64_radix`/`to_u64_radix`，不建 core/math.lx；P2 `core/time.lx`：DateTime/Duration/RFC3339/now_utc，纯 lx 不改编译器；错误口径解析 raise / 域越界与 Duration 溢出 panic），待作者拍板 §9 D1–D9 后另开 worktree 分 P1/P2 实施 |
| P3 | 标准库正则/压缩/哈希/CSV：以 `packages/` 独立包提供，不进 `core/` | 大 | `packages/`（新包）、`packages/linc/search.lx` | 12-24 标准库盘点新增；对照 Go `regexp`/`compress`/`crypto`/`encoding/csv`，`linc/search.lx` 已有正则实用子集可提炼；建议拆成多轮独立任务，设计先行 |
| P2 | 整数 `/` 与 `%` 运行期检查：零除数与有符号 `MIN / -1` 当前直接落 C `/` `%`（`codegen.rs` 40589 二元运算 lowering，实测生成 `(v_a / v_b)` 无守卫），运行期是未定义行为（SIGFPE/UB），与 `rand_range`/`utc_iso` 的确定 panic 口径不一致；补齐运行期检查并 panic（文案如 `整数除法: 除数为零`/`溢出`），同步教程 04 §4.6 | 小 | `crates/lx/src/codegen.rs`（二元运算 lowering）、`docs/tutorial/04.scalars.md`、测试 | 12-27 设计稿《流星语言标准库时间与数学设计-v1》§2.4/§10 发现并拆出；验收：`/`/`%` 零除数与 `MIN / -1` 打印固定 panic、回归测试覆盖、模板/快检不回归 |

> 12-24 拍板：FFI v1 剩余边界不主动排期（§3 已拍板不放开；§1 均为缺 ABI/生命周期契约的缺口，有适配层绕行，按具体绑定需求再出设计稿），从待认领池移除；清单保留在 `docs/design/流星语言FFI剩余边界-v1.md`。
> 12-24 拍板：DSL `Fn`/`Type::new` 目标属性 spread 不做（语言层无字段反射，展开期无法校验 `base` 字段；设计稿 §11.1 已记为设计边界），从待认领池移除。
> 12-24 标准库广度盘点（对照 Rust/Go/MoonBit 标准库，逐模块核 `core/*.lx` 与 `sema.rs` 内建表）：新增 11 条到待认领池，按本表优先级口径（P0 专留给正确性缺陷 / CI 红 / 悬垂指针）定级 P1/P2/P3；注意 `packages/core` 不存在，标准库实际在根 `core/`（15 个 `.lx` 约 1 万行，编译期 `include_str!` 内嵌）。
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
- ~~错误处理要不要从 `Result` 路线扩到「具名错误类型 + 效应标注」~~ **2026-12-26 已拍板：走方案 B（`T raise E` + `raise`/`or {}` + 隐式自动上抛 + `raise?` 多态一期做），`Result` 表面硬切退役**；设计稿 `docs/design/流星语言错误路径设计-v2.md`（§11 D1–D12 决策记录、§10.3 阶段 P0–P6）；实施按设计稿推进（本条目即关闭，P1 起才动 `sema.rs` 类型表示）。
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

| 任务 | owner | 分支 | 完成 | 提交 |
| --- | --- | --- | --- | --- |
| GC 分代 minor 簿记 O(新生代)（阶段 4）：`lx_gc_objs` 只存新生代，老年代改 `lx_gc_old` + 晋升增量 `lx_gc_old_new`（达基准一半线性归并）+ 常驻精确哈希 `lx_gc_oldtab`（增量插入/装载过高重建），起点索引 `lx_gc_starts` 按需构建（minor 只含新生代、major 全堆），写屏障归属对基准+增量各二分；keepbuf 每条目 1 位 `keep_old` 位图，`lx_gc_mark_word` 返回 1/0 区分非新生代/命中，minor 按 64 位掩码整字跳过已判定老对象/非指针条目（major 仍全量扫描，新条目清位、随 keepbuf 扩容、线程退出释放）；新增 codegen 单测 `gc_minor_bookkeeping_is_young_only`；20 万 `Node` + 80MB 新生垃圾实测 minor 模式 119 次 `minor_ns` 3.7–4.1s→~0.19s（墙钟 4.3–4.5s→0.57–0.58s）低于 major 模式（~0.53s / ~1.0s），输出与统计逐字节一致；记忆集仍老对象粒度（卡页/槽位细化留后续边界） | wangmingfa | `perf/gc-minor-bookkeeping` | 12-27 | `333f8dcf` |
| 错误路径 v2 P6 严格清理 + CI 修复：移除 parser `cfg(test)` 旁路、8 个旧 Result codegen 内部 ABI 单测迁到 `T raise E`/自动上抛（`gen_lowered_c` 走完整前端）；修复 P5 迁移残留 6 个失败套件（encoding `?` 字面量、fileio 重复 helper、match_short `None` 标注、pub_all scrutinee、unwind_try_early Option `?`、const_top 断言）与 2 处旧 Result 文档代码块；单测 776 绿、受损 6 套件修复后绿、文档 88 文件 379 块/参考/fmt 绿 | wangmingfa | `main` | 12-27 | `8fcebc08` |
| 错误路径 v2 P5 全仓迁移 + P6 硬切收口：全仓 `.lx`/文档代码块迁到 `T raise E`/自动上抛/`or`、删 `core/result.lx`；parser 硬切旧 `Result` 表面（LX0358 改写建议）、移除 sema 旧 Result/Option ok_or 兼容分支、修 `with_timeout` 缺参 panic；定向套件 + 文档/参考/fmt 全绿 | wangmingfa | `feat/raise-model` | 12-27 | `b86c7e1c` |
| lx 链接期 section 死段裁剪（B 项 Phase 3 / D1-C）：`BuildSpec::default_for_with_section_gc` 默认编译追加 `-ffunction-sections -fdata-sections`、链接按目标追加 `-Wl,-dead_strip`（macOS）/`-Wl,--gc-sections`（Linux/Windows），`LX_NO_SECTION_GC=1` 关闭，旗标进 cflags/ldflags 自动入对象/运行库/FFI/链接缓存键；不改生成 C/单元文本；新增 `section_gc` 集成（缩体 + 开关缓存键）与 buildcfg 跨目标单测；实测 hello 单文件 326,616→45,464 B（-86.1%）、`--split` 378,656→45,488 B（-88.0%），collections_iter 396,144→72,152（-81.8%），dsl 1,545,848→492,456（-68.1%），冷构建耗时 ±0.1s；`cargo test -p lx --bin lx` 776 绿 + 构建/缓存/FFI/GC/运行时/raise 套件全绿；同步教程/参考/设计稿 §12/踩坑 | wangmingfa | `perf/link-section-gc` | 12-27 | `5a161726` |
| lx 死代码裁剪 Phase 2（split 整单元淘汰）：`dce::trim_split_units` 扫描各单元顶层非 static 函数与对外变量定义（typedef/static/extern/预处理忽略、未知对外声明整单元当根、`always_inline`/`unused` 不误当根），全文标识符从 main 单元/根单元（站点表）/公共头与运行库引用/`__attribute__` 根求单元级可达闭包；`generate_split` 过滤不可达整单元，保留单元文本逐字节不变（跨程序 `.o` 复用）、fail-open、`LX_NO_DEADCODE_TRIM=1` 关闭、开关进 split codegen 缓存键；合并 main raise P5/P6 后复测：hello/collections_iter 单元 23→4（单元 C -96.2%/-94.4%，冷 split 构建 7.91→3.45s / 7.66→3.48s，切分 exe 2.53MB→379KB / 2.55MB→396KB），dsl 48→23（-60.1%，11.98→6.60s，exe 3.85→1.55MB）；新增 dce 单测 4 例 + `deadcode_trim` 集成 3 例；`cargo test -p lx --bin lx` 775 绿，split/增量/缓存/FFI/raise/bench_cli/core_std/check_snapshots 全绿 | wangmingfa | `perf/deadcode-trim-split` | 12-27 | `90e5ac0e` |
| lx 可达性死代码裁剪（B 项 Phase 1）：非 split 生成 C 程序段字节级扫描 + 从 main/test/bench/非 static/`__attribute__`/顶层声明引用求标识符可达闭包，删不可达 `static` 函数及对应原型（运行库段/类型/静态表/可达函数保留，fail-open，`LX_NO_DEADCODE_TRIM=1` 关闭，开关入非 split codegen 缓存键，`--emit-c` 输出裁剪版，单测线程 `cfg(test)` 关闭钩子）；hello C 2.31MB→612KB（-73.5%）、`cc -O0 -c` 0.91→0.26s、codegen 键 317KB→138KB（-56.4%），rt 共享 blob 不变；新增 `dce.rs` 7 单测 + `deadcode_trim` 4 集成；独立 `fix(ci)` `8e2eb61f` 同步 P5 后 3 个 codegen 单测断言；既有 main 红：`bench_cli`/`core_std iter_consumers`/`check_snapshots` 与本改动无关 | wangmingfa | `perf/deadcode-trim` | 12-27 | `5cad4f3a` |
| lx 编译缓存减占用（A+C）：非 split 整段 codegen `.bin` 改 `LXCGEZ03` 分块索引 + CDC 共享块池（`chunks/<xx>/<hash>.c`，2K/32K/128K 切块、引用保护清理、缺块按 miss 回退、旧整份仍可读且首次写新格式清旧 `.bin`、内容哈希 SHA-256→双 SipHash）；运行库 `.o` 缓存迁入 `<cache_root>/rt/v1`，`rt-<key>.ref`+`blob-<hash>.o` 内容去重并纳入 `LX_RT_CACHE_MAX_BYTES`（32MiB）清理；dev profile 开 `miniz_oxide` opt-level 3 消除分块小流解压回退；30 例对拍生成 C 逐字节一致、codegen 10MB→4.3MB、冷 21.74→17.51s、热 1.50→1.06–1.13s；新增 codegen_cache_cdc 集成与两项单测，同步教程/参考/设计稿 §8/踩坑/看板；B（可达性死代码裁剪）已单独立项进待认领 | wangmingfa | `perf/lx-cache-cdc-rt` | 12-27 | `0ea1136a` |
| 新增 `scripts/check-quick.sh` 本地「3 分钟快检」一键脚本：git 自动算改过文件 → 增量 `cargo build -p lx` → 便宜四项（AIGC 必跑，cargo fmt / lx reference / lx fmt 按改动触发，QUICK_ALL 强制）→ 改过的 docs/tutorial 与 docs/design md 块检查 → 定向测试（`@tls`/`@platform`/`@gc`/`@docs` 分组或套件名，一次编译、并行跑、LX_OPT_LEVEL=0、单套件超时 240s）；结束对照 QUICK_BUDGET=180s 超预算告警「套件选重了」；支持 `--list`/`--only-checks`/`QUICK_BASE`；同步 AGENTS.md 流程①与 test-fast.sh 头注（本地全量→CI 全量）；实测热缓存 args_cli 全流程 4.6s、QUICK_ALL=1 --only-checks 4.2s；同步 PROGRESS 310 | wangmingfa | `chore/check-quick` | 12-26 | `76af2282` |
| 门禁规则改为「本地 3 分钟快检 + GitHub CI 全量」：AGENTS.md 把六条全量门禁整体移到 GitHub CI（push/PR 自动跑，唯一权威），本地改完源码只跑增量编译 + 定向 `cargo test -p lx --test <套件…>`（附模块→套件对照表）+ 改过的 md 检查 + 便宜四项，硬预算 ≤3 分钟；同步改写标准流程、main 必须绿、冲突/反合/远端前进复验口径，并更正过期的 M4 Max 15 秒基线为本机实测（一轮全量 20–30 分钟）；同步 PROGRESS 309 | wangmingfa | `docs/fast-gate-5min` | 12-26 | `29467537` |
| OpenSSL 4 候选加载补齐（TLS 动态库兼容）：macOS 动态库候选补 `openssl@4`（`/opt/homebrew/opt/openssl@4/lib`、`/usr/local/opt/openssl@4/lib` 及 `/opt/homebrew/lib`、`/usr/local/lib` 下的 `libssl.4.dylib`/`libcrypto.4.dylib` 与裸名，`openssl@3` 仍优先）及 `openssl@4` CA 路径；缺库文案与教程/设计文档同步为 1.1/3.x/4.x；同步 PROGRESS 308；验证 `tls`/`tls_server`/`http_server`/`http2` 全绿、全量 `test-fast.sh` 121 个二进制 0 失败、文档/格式/reference/AIGC 门禁全绿 | wangmingfa | `fix/tls-openssl4-candidate` | 12-26 | `443ecf2` |
| Linc remote SFTP 断线重连回归失败修复：`packages/linc/examples/remote_check/fake_ssh` 自 12-23 入库起 git mode 为 `100644`，`sftp_spawn_argv` 经 `execvp` 直启时 EACCES 子进程立即退出，握手读 EOF 报 `sftp connection closed`；改成 `100755`，无需改代码；同步 PROGRESS 306；验证 `remote_check=ok`、无头 remote `status=Reconnected u@host` / `remote=connected:u@host:/remote`（需系统 python3 优先的 PATH，本机沙箱 python3 未签名卡死） | wangmingfa | `fix/linc-fake-ssh-exec` | 12-26 | `95c51bf` |
| lxpf macOS x86_64 窗口创建崩溃修复（CGRect 返回值 ABI）：`platform.c` 15 处 `CGRect` 返回值误 cast `CGRect(*)(id, SEL)` 走普通 `objc_msgSend`（x86_64 上 >16 字节结构体必须 `objc_msgSend_stret`），新增 `lxpf_msg_rect` helper（`__x86_64__` 走 stret，其余架构沿用旧路径）并替换 15 处调用；新增踩坑记录 `docs/pitfalls/lxpf-objc-msg-send-stret-v1.md` 与索引，同步 PROGRESS 305；手工构建验证 `platform_demo` rc=0、`window_e2e=ok`（初始 pos 差异为台前调度环境），`cargo test`/`test-fast` 待系统恢复后补跑 | wangmingfa | `fix/lxpf-rect-return-x86_64` | 12-26 | `eb66829` |
| 可选值表面语法重构（Option 半边）：`T?` 唯一可选类型、裸 `Some/None`、`T→T?` 单层提升、`label?: T` 可选命名参数、`or` 表达式/块惰性右结合、DSL 不再包 `Some`；旧 `Option<T>`/`Option::Some`/`Option::None` 硬切报错并给建议；全仓迁移 + tree-sitter + `option_surface` 回归。按用户要求跳过完整 `test-fast`/CI 直接合入；已局部验证 `cargo test -p lx --bin lx`、`option_surface`、`let_wild`、`check_snapshots`、`lx check docs --verify-output`、`reference --check`、`lx fmt`、`cargo fmt`、AIGC 门禁，完整套件待补跑 | wangmingfa | `feat/optional-type` | 12-25 | `20e75e2` |
| Linc 插入符白色化与失焦/非编辑区隐藏：`view.lx` 暗色插入符改纯白 `#ffffff`（亮色 `theme.foreground`）；`lxpf` 新增 `window_is_active`（NSApp isActive 且 window isKeyWindow）；`Editor` 新增 `window_active`/`editor_focused`/`caret_focused()`，`app.lx` 每轮轮询激活态、失活/失焦/点击终端侧栏/palette 打开隐藏插入符，恢复焦点重绘并重置闪烁；`interaction_check`/`window_e2e` 回归与 README/设计稿 §28/PROGRESS 304 同步 | wangmingfa | `fix/linc-caret-color-focus` | 12-25 | `647d99f` |
| Linc 无溢出内容空滚滚轮不打断插入符闪烁：`app.lx` 的 `blink_activity` 移除无条件 `EVENT_SCROLL`，仅 `EVENT_SCROLL` 实际滚动（`scrolled=true`）时重置闪烁计时并显示插入符；新增 `check_no_overflow_scroll_is_noop` 回归 `scroll_by`/`scroll_sidebar_by` 空滚返回 false；同步 README、设计稿 §27、PROGRESS 303 | wangmingfa | `fix/linc-caret-blink` | 12-25 | `0a77525` |
| Linc 岛式浮起面板（island 布局，参照 Winc）：`view.lx` 改为窗口底上两座圆角浮岛（`ISLAND_MARGIN/GAP/RADIUS/TOP=6`、`CHROME_EVENT_H=38`、`TABS_TOP=10`），左岛侧栏、右岛统一容纳标签/编辑/预览/终端（同岛色），状态栏移至岛外底部去分隔线，新增 `editor_origin_x`/`main_island_width`/`workspace_height`/`main_content_height`/`in_sidebar_x`/`island_background`/`preview_pane_left`/`terminal_top`；`app.lx` 适配终端顶与鼠标局部坐标；`interaction_check` 坐标断言与岛边界/滚动条/关闭 ×/文件图标回归同步；同步 README、设计稿 §26、PROGRESS 302 | wangmingfa | `feat/linc-island-panels` | 12-25 | `81eeee2` |
| Linc 顶栏交通灯垂直居中 + lxui 交通灯布局 API：`lxpf_window_set_traffic_lights`/`_current` 保存布局并按未翻转标题栏坐标换算、窗口回调重应用；新增纯 lx `lxui::window_chrome`（默认 x=7/y=6/spacing=20、`center_traffic_lights`/`center_traffic_lights_at`、宿主 applier）；Linc 以顶栏中心 18 对齐折叠按钮；新增 `stage8_window_chrome` 示例与回归、`window_e2e` 断言；同步 README/设计稿 §7.189/§25/踩坑/PROGRESS 300 | wangmingfa | `feat/linc-traffic-light-layout` | 12-25 | `a0b4257` |
| Linc 等宽 `i`/`l` 字形实心粗条修复：`glyph_scaled_cache` 键补 family/weight/italic（原只有码点+字号桶，UI SF Pro 字形被 SF Mono 复用），`clear_glyph_cache`/覆盖注册/淘汰同步失效预缩放条目，斜体不走预缩放快路径；interaction_check 新增 `check_mono_glyph_families` 像素回归，新增踩坑记录 `docs/pitfalls/linc-glyph-scaled-cache-family-v1.md`，同步 lxui README、设计稿 §7.190 与 PROGRESS 301 | wangmingfa | `fix/linc-glyph-i` | 12-25 | `cca36bc` |
| Linc 每帧慢帧优化：`Bitmap` 裁剪矩形 + `paint_widget_clipped` 脏矩形局部重绘、`paint_node` 子树裁剪、`clip_direct` 裁剪直绘（消除侧栏 node#6 每帧离屏图层）；补齐 damage 的 look 哈希与覆盖层 ink；新增踩坑记录 `docs/pitfalls/linc-paint-partial-repaint-v1.md`，同步 lxui README、设计稿 §7.188、PROGRESS 299 | wangmingfa | `fix/linc-paint-opt` | 12-25 | `e5875e0` |
| Linc 文字不可见热修：字形预缩放 alpha 截断为 0（正文消失），改 `(v + 0.5f32) as u8`；interaction_check 新增 `check_text_render_pixels` 强像素回归（双向验证） | wangmingfa | `fix/linc-text-invisible` | 12-25 | `7ef01a0` |
| Linc 慢帧二次优化：图标字号桶 alpha 蒙版缓存 + 平台字形目标字号预缩放缓存 + 相邻同色 span 合并；stage8_icons/interaction_check 像素回归全过；同步 lxui README、设计稿 §7.70 续三与 PROGRESS 293 | wangmingfa | `perf/linc-render-opt` | 12-25 | `be94b82` |
| Linc 沉浸式顶栏 / 侧栏折叠 / 标签胶囊（参照 Winc）：macOS 全尺寸内容视图 + 透明标题栏隐藏标题去分隔线，交通灯浮在深色顶栏；`build_chrome`（CHROME_H=36）含折叠按钮、EXPLORER、文件图标 + 自适应宽度活动胶囊标签（关闭 ×、非活动降对比、+ 打开快速选择）；`lxpf_window_begin_drag` 顶栏空白原生拖窗；`Editor.close_tab_at`；新增 `check_immersive_chrome` 回归，同步 README/设计稿 §24/PROGRESS 298/踩坑文档 | wangmingfa | `feat/linc-immersive-chrome` | 12-25 | `35766ca` |
| Linc 滚动条 hover 降亮与拖拽跟手：hover 色改 `border_strong.mix(muted_foreground, 0.6)`（暗色 #7d7d85）不再发白；`lxpf_coalesce_motion_event` 在 macOS 事件循环合并连续拖动/移动事件只留最新（mouseUp/按键放回队首），解决慢帧下滚动条拖动积压滞后；新增 `docs/pitfalls/linc-scrollbar-drag-latency-v1.md`，同步 lxpf/linc README、Winc 设计稿 §23、PROGRESS 294 | wangmingfa | `fix/linc-scrollbar-drag` | 12-25 | `df198c0` |
| Linc 滚动条滑块 hover 反馈：hover 滑块再加宽 2px（6→8px，右缘保持贴右 2px 向左扩）且颜色 `border_strong`→`muted_foreground`；新增 `Editor.scrollbar_hover`、`scrollbar_thumb_hover_at`、`SCROLLBAR_HOVER_W`，app.lx 鼠标事件维护；interaction_check 补 hover 命中/加宽/变色像素回归；同步 linc README、Winc 设计稿 §22、PROGRESS 291 | wangmingfa | `fix/linc-scrollbar-hover` | 12-25 | `30f92ac` |
| Linc 滚动条样式调整：滑块 4→6px，右缘距侧栏分割线/编辑区右边界 2px，去掉轨道只留胶囊滑块；新增 `Editor.scroll_hover` + `scroll_hover_region_at`，默认隐藏、鼠标进入滚动区域才显示；interaction_check 补几何/隐藏显示/无轨道/间距像素回归；同步 linc README、Winc 设计稿 §21、PROGRESS 289 | wangmingfa | `fix/linc-scrollbar-style` | 12-25 | `e7277aa` |
| Linc LX 完整内置支持：syntax.lx 跨行状态机（嵌套注释/三引号/模板插值/属性/文档注释/全量关键字/类型/内建值）+ 命令面板 LX Run/Check（argv 启动 lx run/check 进终端）；同步 README、设计稿与 PROGRESS 290 | wangmingfa | `feat/linc-lx-support` | 12-25 | `8324b7a` |
| Linc 角缩放热区与光标不一致修复：`lxpf_resize_edge_at` 改用 `NSWindow _getEdgeResizingRects:` 的 8 个热区矩形（边 3pt 内 + 4pt 外，角 16×16 / 右下 19×19），角区任意位置都能同时拖宽高，回退 4pt 边 / 16pt 角 + 8pt 外扩；同步踩坑记录、lxpf README 与 PROGRESS 296 | wangmingfa | `fix/linc-resize-corner` | 12-25 | `901ba3b` |
| Linc 拖动窗口尺寸仍拉伸修复（外缘缩放热区）：`lxpf_resize_edge_at` 增加 `LXPF_RESIZE_OUTER=8pt` 外扩容差，窗口外 1~3pt 的按下也进入自跟踪缩放会话（避免交回 AppKit live-resize 跟踪循环），仍排除远距离异常事件；同步踩坑记录 `docs/pitfalls/linc-window-resize-live-v1.md`、lxpf README 与 PROGRESS 292 | wangmingfa | `fix/linc-resize-hotzone` | 12-25 | `e40a8f6` |
| Linc 拖动窗口尺寸内容被拉伸/压缩修复：`platform.c` 平台自跟踪四边/四角 4pt 缩放会话（吞 mouseDown、消费 dragged/up 并合并到最新、每步 `setFrame:display:` 后投递 `EVENT_RESIZE` 实时重绘），改 frame 前 layer `contentsGravity` 切 `topLeft` 不拉伸旧帧，最小 120×100；新增踩坑记录 `docs/pitfalls/linc-window-resize-live-v1.md`，同步 lxpf README 与 PROGRESS 287 | wangmingfa | `fix/linc-window-resize-live` | 12-25 | `42efaee` |
| Linc 侧栏文件图标对齐 Winc：`fileicons.lx` 改为独立语义符号（git_branch/hash/info_letter/award/prompt/lock/cube/gear/braces 等）+ 语言彩色缩写（LX/RS/PY/JS/TS/GO/C/C++/C#/KT/SW/RB/TEX，`file_monogram_widget`）+ Winc 深浅成对配色；interaction_check 更新 `check_file_icons`；同步 linc README、Winc 设计稿 §20、PROGRESS 286 | wangmingfa | `fix/linc-file-icon-style` | 12-25 | `ef5d54d` |
| Linc 慢图层优化：lxui paint_node 新增 clip 图层快路径（子树不溢出则跳过离屏图层），消除侧栏/编辑区滚动容器每帧全视口图层；慢图层日志补节点信息；同步 lxui README、设计稿 §7.70 续二与 PROGRESS 288 | wangmingfa | `perf/linc-layer-skip` | 12-25 | `d702e2b` |
| Linc 侧栏文件/文件夹图标：新增 `fileicons.lx` 映射常见文件到 `lxui::icons` 并配主题/语言色，文件夹折叠 `folder`/展开 `folder_open` 与行首 chevron 并存，`view.lx` 文件行绘制并对齐；`interaction_check` 新增 `check_file_icons`；同步 linc README、Winc 复刻设计稿 §19、PROGRESS 285 | wangmingfa | `feat/linc-file-icons` | 12-25 | `6ee46d3` |
| Linc 窗口边缘有缩放光标却拖不动修复：`lxpf_route_window_chrome_event` 改用 `NSThemeFrame hitTest:` 判定内容区/窗口 chrome，缩放热区交回 AppKit；新增踩坑记录 `docs/pitfalls/linc-window-edge-resize-v1.md`，同步 lxpf README 与 PROGRESS 283 | wangmingfa | `fix/linc-window-edge-resize` | 12-25 | `52e1825` |
| Linc 中文/emoji 密集文档慢帧优化：lxui 平台字形 4×4→2×2 超采样（单帧 300ms→约 110ms），新增慢绘制明细/慢图层/慢节点日志；同步 lxui README、设计稿 §7.70 续与 PROGRESS 284 | wangmingfa | `perf/linc-slow-frame` | 12-25 | `5dbc25a` |
| Linc markdown checkbox ✅ 白块修复：lxpf 新增 `font_rasterize_rgba`，lxui 增加 RGBA 彩色字形注册与混合路径，linc 按需光栅化彩色 emoji；interaction_check 新增绿色像素回归；同步 README、两份设计稿与 PROGRESS 282 | wangmingfa | `fix/linc-emoji-glyph` | 12-25 | `52e71df` |
| Linc 编辑区鼠标拖拽选择文字：`view.lx` 字形宽度感知列换算（ASCII 0.6em/中文 1em）、`editor_drag_pos_at_in` 越界钳制、`apply_selection_bg` 选区背景叠加并保留原样式、`build_shell` 行选区交集绘制；`app.lx` 拖出上下边缘自动滚动；`interaction_check` 新增 `check_editor_mouse_drag_selection`；同步 linc README 与 PROGRESS 281 | wangmingfa | `feat/linc-text-select` | 12-25 | `bdc6da0` |
| Linc 标签栏改为固定高度水平 row，修复多标签竖排溢出到正文导致的文字重叠；interaction_check 新增 `check_tabs_layout` 像素回归；同步 linc README、设计稿 §15 与 PROGRESS 280 | wangmingfa | `fix/linc-tabs-overlap` | 12-25 | `2fe36b6` |
| lxui 退出快捷键与退出拦截：`lxui::quit`（`is_quit_shortcut` 识别 Cmd+Q/Alt+F4，`QuitState` 默认退出/回调拦截/挂起确认取消/`on_quit` 自定义动作）；lxpf(macOS) Cmd+Q、`windowShouldClose:`、`applicationShouldTerminate:` 统一转 `EVENT_QUIT`；linc 未保存文档拦截并提示、退出前动作与清理；新增 quit_demo 与回归（PROGRESS 279） | wangmingfa | `feat/lxui-quit` | 12-25 | `0e63040` |
| Linc 插入符闪烁、垂直居中与当前行高亮：`cursor_blink_on` + 空闲 530ms 翻转（输入/点击重置），插入符高 12/偏移 0.5 对齐 13px 字形行盒中心，当前行 accent 10% 整行淡色背景；interaction_check 增加像素与缓存帧 damage 回归（PROGRESS 277、设计稿 §16） | wangmingfa | `fix/linc-caret-blink` | 12-25 | `a559f4c` |
| Linc 侧栏/标签栏选中行去 `* ` 改蓝色背景并保持对齐；lxui 增加按需字形提供器、linc 接入系统中文字体按需光栅化非 ASCII 字形消除中文文档白色方块；同步 README、两份设计稿与 PROGRESS 278 | wangmingfa | `fix/linc-sidebar-cjk` | 12-25 | `db18e20` |
| Linc 聚焦行行号错位与光标重叠：当前行 gutter 标记与面板选中前缀 `› ` 改 ASCII `> `（字体缺 `›` 字形渲染成 tofu 灰块且不等宽，导致行号右移、正文顺移而光标压字）；interaction_check 增加光标右侧正文像素回归（PROGRESS 274） | wangmingfa | `fix/linc-gutter-caret` | 12-25 | `62752ec` |
| Linc 字体对齐 Winc 默认字体：lxpf 增加系统 UI 字体/weighted 可变字重加载/ascent FFI，lxui 增加比例字宽表、字形族与 em 口径字形（基线对齐 + 双线性采样），linc 侧栏改 SF Pro 13/行高 24、编辑区 SF Mono Regular 13 且中文按需共享 em 字形；无头快照、interaction_check、linc/lxui 回归与文档同步（PROGRESS 280、设计稿 §17、lxui §7.187） | wangmingfa | `feat/linc-winc-font` | 12-25 | `d4fc86c` |
| Linc 侧栏文件行 hover：参考 Winc 圆角浅底（非选中行叠 6% 前景色、选中行蓝底优先），Editor.sidebar_hover + app MOUSE_MOVE 命中/展开折叠/滚动重算，interaction_check 像素回归；同步 README、设计稿 §18、PROGRESS 281 | wangmingfa | `feat/linc-sidebar-hover` | 12-25 | `93229fe` |
| Linc 侧栏展开/折叠图标改用 `lxui` 内置矢量 `chevron_down`/`chevron_right`，替换 `v `/`> ` 字符标记，保持行高/缩进/点击命中与活动标记不变；同步 linc README、设计稿 §15 与 PROGRESS 275 | wangmingfa | `fix/linc-tree-icons` | 12-25 | `9025fc4` |
| lxui 默认日志：非 release 默认开启 `lxui::log`（宿主注入 sink、`LXUI_LOG` 开关、`LX_RELEASE`/`LX_PROFILE=release` 默认关闭），lxui 首帧/慢帧/慢布局与 linc 启动/窗口流程打点；同步 lxui/linc README、回归测试、PROGRESS 276 | wangmingfa | `feat/lxui-log` | 12-25 | `ac54656` |
| 撤掉 `[package] gui`，`lx run` 改为按 stdin TTY 判定默认超时：TTY（GUI/TUI/REPL）不设墙钟超时、非交互仍默认 300 秒、显式 `LX_RUN_TIMEOUT` 始终生效；移除 Manifest/PkgNode `gui` 字段与 linc `lx.toml` 配置，同步 24.build/22.reference/linc README（PROGRESS 273） | wangmingfa | `fix/run-timeout-tty` | 12-25 | `3163e09` |
| `lx run` 对 GUI 程序默认不设 300 秒墙钟超时：`lx.toml [package] gui = true`（linc 启用），显式 `LX_RUN_TIMEOUT` 仍生效；同步 24.build/22.reference/linc README（PROGRESS 272） | wangmingfa | `fix/run-gui-timeout` | 12-25 | `3610226` |
| Linc 侧栏文件树展开/折叠与点击修复：TreeEntry.depth + Workspace.expanded/flatten_dir（含远端 flatten_remote_dir），侧栏命中计入 sidebar_scroll 偏移并排除视口下方，点击文件夹/箭头切换展开态并缩进显示 v /> 标记；新增 check_sidebar_tree_expand（PROGRESS 271、设计稿 §15） | wangmingfa | `fix/linc-sidebar-tree` | 12-25 | `75e529b` |
| Linc 界面三项修复：去掉窗口内自绘菜单条（macOS 用原生菜单）、侧栏/编辑区滚动条可拖动且滚轮生效、编辑区绘制可见光标；同步几何/命中测试与回归（PROGRESS 270、设计稿 §14） | wangmingfa | `fix/linc-ui-fixes` | 12-25 | `3c8a9ad` |
| 消除 `#pragma clang loop unroll_count(4)` 无法展开时的 `-Wpass-failed` 编译警告：默认 cflags 与文档块编译参数加 `-Wno-pass-failed`；同步 PROGRESS 269 | wangmingfa | `fix/loop-unroll-warning` | 12-25 | `fd02647` |
| 窗口位置 API：`window_create` 命名参数默认值（title/width/height/x/y，x/y 成对可选，不传默认居中）；新增 `window_set_position`/`window_x`/`window_y`/`window_center`；Linc 支持 `--x`/`--y`；同步 README/PROGRESS 268 | wangmingfa | `feat/window-position-api` | 12-25 | `dca7b29` |
| Linc 点 Dock 图标立即回到前台：`lxpf_activate_app` 改用 `activateIgnoringOtherApps:YES` 替代 macOS 14 协作式 `activate`，消除约 1 秒延迟；新增踩坑记录 `docs/pitfalls/linc-dock-activation-v1.md` 与索引、PROGRESS 265 | wangmingfa | `fix/linc-dock-activate-fast` | 12-25 | `57b2d90` |
| Linc 点 Dock 图标回到前台：`lxpf` 安装 `NSApplication` delegate（`applicationDidBecomeActive:` / `applicationShouldHandleReopen:hasVisibleWindows:`），恢复最小化/隐藏的主窗口并置前；同步 lxpf/linc README、PROGRESS 264 | wangmingfa | `fix/linc-dock-activate` | 12-25 | `e264d7c` |
| Linc 应用名与 Dock 图标：`lx run` 包入口临时可执行文件改为 `lx-run-<pid>/<BinName 首字母大写>`（Dock 显示 `Linc`）、`lxpf_window_create` 在 `sharedApplication` 前设进程名、新增 `lxpf::window::app_set_icon` 并加载改色自 Winc 的 `packages/linc/assets/linc.icns`；`lx run` 注入 `LX_PACKAGE_ROOT`；同步 README/教程 §24.4/设计稿/PROGRESS 263 | wangmingfa | `feat/linc-app-identity` | 12-25 | `4904475` |
| benchmark 24 项相对 Rust/Go/MoonBit 三列全部 ≤ +10%：默认 C 标准 `-std=c11`（sieve 循环自动展开）、四语 `sort/heap` 统一洞式下滤、codegen 提前摘根按 `suffix_alloc` 门控 + `core/json.lx` skip_ws 前置（`json/parse` 20.4→16.0–16.4µs）；踩坑记录 `docs/pitfalls/benchmark性能优化-v2.md` 与索引、`PROGRESS.md` 262 同步 | doubao-agent | `perf/bench-all-langs-10pct` | 12-25 | `8052a78` |
| AGENTS.md 新增规则：疑难问题解决、踩坑与优化经验必须记录到 `docs/pitfalls/`（触发条件、写法、索引、提交与看板要求） | doubao-agent | `docs/agents-pitfalls-rule` | 12-25 | `4ed5933` |
| 新增 `docs/pitfalls/` 踩坑与优化记录目录，记录 benchmark 相对 Rust 10% 的根因、优化与失败尝试（含目录 README 与写法约定，`docs/README.md` 索引入口） | doubao-agent | `docs/pitfalls-benchmark` | 12-25 | `82e50b2` |
| benchmark 24 项相对 Rust ≤10%（循环安全点倒计数/分块快路径/加法归约、clang unroll+对齐、noinline 防内联寄存器退化；合入 main 分代 GC 后补 `lx_gc_wb_buf`、标量 Map 免写屏障、默认 nursery 1MiB；bench-compare 24 项全部 ≤+10%，最大 json/parse +8.9%） | doubao-agent | `perf/bench-rust-10pct` | 12-24 | `d312754` |
| 标准库集合边角补齐（`Map::from_entries`/`get_key_value`/`entry` + `or_insert`/`or_insert_with`/`and_modify` 与内建句柄 `MapEntry<K, V>`；`Set::is_superset`/`symmetric_difference`；`Vec::split_off`/`splice`/`partition`/`resize`；新增 `collections_edges.lx` + `collections.rs` 回归、`examples/std/collections_edges.lx`、教程 §8.9.2/§8.10.1/§8.16） | wangmingfa | `feat/std-collections` | 12-24 | `4e01765` |
| 标准库 `core/xml.lx` 解析与序列化：`parse`/`serialize`/`escape_xml`/`unescape_xml` + `XmlNode.text()`；注册进 CORE_BASE；新增 xml_core.lx + core_std 20 项断言、examples/std/xml.lx、22.reference.md 同步 | WorkBuddy | `feat/std-xml` | 12-24 | `feat/std-xml`（已合入 main） |
| 标准库 `core/fmt.lx`（简易格式化：`fmt_fixed`/`fmt_ns`/`pad_left`/`pad_right`/`json_quote`，替换 bench.lx 手写实现） | WorkBuddy | `feat/std-fmt` | 12-24 | `9069207` |
| 标准库文件 I/O 扩展（`create_dir(_all)`/`remove_dir`/`remove_file`/`rename`/`copy_file`/`metadata`/`read_bytes`/`write_bytes`、`File::seek`/`flush`；新增 `file_mkdir`/`file_remove_*`/`file_rename`/`file_metadata`/`file_seek_fd`/`file_flush_fd` 内建与双平台实现；新增 `fileio_core.lx` + `fileio.rs` 回归、`examples/std/fileio.lx`、教程 §17.13） | wangmingfa | `feat/std-fileio` | 12-24 | `d0c6a97` |
| 标准库 `core/path.lx`（公开 `join_path` 并让 file.lx 复用；`dirname`/`basename`/`extension`/`clean`/`is_absolute`，POSIX/Windows 分隔符、盘符/UNC 根、`.`/`..` 归一化；新增 `path_core.lx` + `path.rs` 回归、`examples/std/path.lx`、教程 §5.15） | wangmingfa | `feat/std-path` | 12-24 | `7d790a0` |
| 标准库 `core/encoding.lx`（hex/base64/URL 编解码：RFC 4648 向量与严格解码、RFC 3986 percent-encoding、`url_decode_bytes`、json.lx 复用公开 hex；新增 `encoding_core.lx` + `encoding.rs` 回归、`examples/std/encoding.lx`、教程 §5.14） | wangmingfa | `feat/std-encoding` | 12-24 | `2eee3d9` |
| 标准库 `str` 常用补齐：`replace_n`/`pad_left`/`pad_right`/`split_terminator`（纯 lx）+ `to_u8`/`to_u16`/`to_u32`/`to_u64`/`to_f32`/`to_bool`/`to_hex`/`str::from_utf8`（C 运行期 + sema/codegen）；教程 §5.9、参考手册、回归与 2 条 LX0211 诊断快照同步 | WorkBuddy | `feat/str-common` | 12-24 | `d85132f` |
| 标准库 `str` 常用补齐：`replace_n`/`pad_left`/`pad_right`/`split_terminator`（纯 lx）+ `to_u8`/`to_u16`/`to_u32`/`to_u64`/`to_f32`/`to_bool`/`to_hex`/`str::from_utf8`（C 运行期 + sema/codegen）；教程 §5.9、参考手册、回归与 2 条 LX0211 诊断快照同步 | WorkBuddy | `feat/str-common` | 12-24 | `d85132f` |
| GC 演进-阶段 3 非移动分代（写屏障 `lx_gc_wb_region` + 记忆集，minor 只标新生代、存活晋升老年代（`LX_GC_OLD`），老年代仅 major 清扫；`LX_GC_NURSERY` 与 minor/major/promoted/ns 统计；缓存键补 GC 环境变量与 `lx_rt.h`；新增 `gc_generational.rs` 3 例） | wangmingfa | `feat/gc-stage3` | 12-24 | `fccf26b` |
| 标准库 `Iter` 消费与适配：14 个消费/适配方法（find/find_map/position/partition/reduce/sum/product/min/max/take_while/skip_while/peekable/peek/flatten）与句柄单元素预取槽；教程 §8.12、参考手册、回归与 4 条 LX0211 诊断快照同步 | WorkBuddy | `feat/iter-consumers` | 12-24 | `44df603` |
| 标准库 `Option`/`Result` 组合子：`core/option.lx` 8 个 + `core/result.lx` 8 个高阶组合子（泛型目标 impl），内建补 `Option::flatten`/`Result::flatten`；教程 §15、参考手册、端到端回归与两条 LX0211 诊断快照同步 | WorkBuddy | `feat/opt-res-combinators` | 12-24 | `e5d39a8` |
| benchmark 第二批扩展（6 项四语同名：sort/quick 1k i64、sort/shell 1k i64、sort/radix 1k i64、primes/sieve 100k、matrix/mul 64 f64、str/join 1k；README 24 项与保活口径、PROGRESS 252） | doubao-agent | `feat/extra-bench2` | 12-24 | `b9e5995` |
| benchmark 第一批扩展（6 项四语同名：fib/recursive 30、fib/iter 1M、sort/insertion 256 i64、sort/heap 1k i64、sort/merge 1k i64、bytes/checksum 1MB；README 18 项与保活口径、PROGRESS 251） | doubao-agent | `feat/extra-bench` | 12-24 | `88be0ac` |
| GC 演进-阶段 2 根活跃性收窄（块级保守活跃性分析：普通 `let` 绑定最后一次使用后 `lx_gc_root_release` 提前摘根并清理 keepbuf；新增 `gc_liveness.rs` 回归，长循环峰值约减半；设计稿/DESIGN/教程 18.7 同步） | wangmingfa | `feat/gc-liveness` | 12-24 | `6022509` |
| Winc lx 插件目录扁平化（`extensions/winc-lx` 自身作为插件根，修复 Winc 开发插件报「目录中需要有普通的 plugin.json 文件」；校验/打包路径同步） | doubao-agent | `fix/winc-lx-plugin-root` | 12-24 | `05f654f` |
| Winc 声明式 lx 语言插件 MVP（`extensions/winc-lx/plugins/lx`：`lx.syntax` 高亮、`lx lsp`、Run/Check/Test/Build/Format 命令与工具栏/菜单/快捷键、`lx fmt {temp-file}`、问题匹配、snippets/locales/README；`winc plugin check` 0 error/0 warning、`winc plugin pack` 成功） | doubao-agent | `feat/winc-lx-plugin` | 12-24 | `d3a65e2` |
| GC 演进-阶段 1 循环回边安全点（设计稿盘点：不做分代/压缩；语句式循环/值 loop 回边与 Vec push 快路径插入 `lx_gc_mt_load()` 检查，多线程纯计算长循环可响应停世，新增 `gc_safepoint.rs` 回归） | wangmingfa | `feat/gc-evolve` | 12-24 | `e55611e` |
| Winc 复刻包改名 Linc（`packages/winc`→`packages/linc`，包名/可执行名、`use linc::`、`.linc` 配置/插件目录与协议、CLI/应用名、测试文件与文档同步；README 注明 lx + Winc 来源，上游 Winc 与设计稿文件名保留） | doubao-agent | `chore/rename-winc-to-linc` | 12-24 | `4d7cad5` |
| Winc/UI 剩余边界收口（不含 Windows/Linux 平台实现）：Winc M6 PDF 复合字形/CFF/Type0 与软蒙版复杂 Form 已收口（第十四～二十一批）；lxui 其余 cpui 集成测试主题（文本输入/富文本/省略号/圆角裁剪、控件级 paint/dispatch 路由）已收口；Winc M7 终端鼠标/尺寸/插件沙箱、lxpf macOS 事件模型剩余缺口已清零 | doubao-agent | `feat/winc-ui-remaining` | 12-24 | `fcf2dd0` |
| benchmark 20% 保底优化：json 字符串快路径、scalar-let 空帧放宽、str.split.collect 直通、JSON 栈缓冲 builder、GC always_inline/1MB 增长/入口 TLS 初始化、Vec push 向量化；四语言 12 项全部 ≤ Rust×1.2（PROGRESS 247） | doubao-agent | `perf/bench-rust-20pct` | 12-24 | `98a5ea3` |
| lxui 真实渲染接入-阶段 5 窗口端到端冒烟（`damage::render_frame_cached` 离屏帧缓存 + `lxpf::present::present_frame_rgba` 送帧，`stage8_window_e2e`/`lxpf window_e2e` 示例与回归，设计稿 §7.186） | wangmingfa | `feat/lxui-render-stage5` | 12-24 | `232ddb1` |
| lxui 真实渲染接入-阶段 4 并行条带真实化（`StripParallelState` 改走真实 `Bitmap` 分条带 `spawn_thread` 光栅 + 主线程 `composite` 拼接，串行/并行逐像素一致，记录 lx 共享缓冲约束，设计稿 §7.185） | wangmingfa | `feat/lxui-render-stage4` | 12-24 | `ee10a3e` |
| lxui 真实渲染接入-阶段 3 画布记录真实化（`CanvasRecordState` 改走 `Widget::canvas`+`on_paint`+`render_widget` 真实位图与未变跳过重绘，`faded_canvas_pixel` 改走真实 `Bitmap::blend_pixel` 合成，设计稿 §7.184） | wangmingfa | `feat/lxui-render-stage3` | 12-24 | `130140a` |
| lxui 真实渲染接入-阶段 2 位图缩放真实化（`BitmapData` 持有真实 `Bitmap`，`bitmap_draw_nearest`/`bitmap_draw_averaged` 改走 `paint_bitmap_scaled` 最近邻/面积平均采样，设计稿 §7.183） | wangmingfa | `feat/lxui-render-stage2` | 12-24 | `7527e08` |
| lxui 真实渲染接入-阶段 1 增量重绘真实化（六个状态改走真实 `Bitmap`+`raster`/`damage`，真实像素/alpha/脏区矩形断言，设计稿 §7.182） | wangmingfa | `feat/lxui-render-stage1` | 12-24 | `fb6d8f9` |
| lxui 真实渲染接入-阶段 0 基线（像素格式转换/对比辅助、Canvas 与 Bitmap 互转、像素 diff、模拟模块盘点，设计稿 §7.181） | wangmingfa | `feat/lxui-render-stage0` | 12-24 | `c95d56c` |
| bench-compare 对比表非 Lx 列百分比左对齐：每语言列先按最大耗时宽度补齐，±X% 从固定起点左对齐（着色/纯文本一致） | doubao-agent | `fix/bench-table-pct-align` | 12-24 | `051fda4` |
| Go/MoonBit benchmark 补充 + bench-compare 多语言对比表：Go 1.27.5 安装、Go/MoonBit 同名 12 项同协议基准、四方对比表去掉相对列改为「耗时 ±X%」四色着色（绿/青/黄/红）、PROGRESS 246 | doubao-agent | `feat/bench-go-moonbit` | 12-24 | `4d93f1c` |
| benchmark 根因优化四步（基准口径对齐；热循环放宽空帧去每轮 GC scope/状态机；Vec i64/str C 级单态化排序 + join 单次分配 + JSON builder；str memchr/split/JSON parse 快路径 + GC 分配单线程 fast path；PROGRESS 245） | doubao-agent | `perf/bench-root-causes` | 12-24 | `0f6cbe0` |
| DSL 空片段上下文推断（`ui` 与配置 xml fragment 空片段展开为无标注 `Vec::new()`，上下文推断 `Vec<T>`，无上下文 sema 报 `LX0252`；Fn/Ctor spread 仍按设计不支持） | wangmingfa | `feat/dsl-empty-fragment` | 12-24 | `fbca07d` |
| Rust vs Lx benchmark 对比（Rust 同名 12 项基准 + 同协议校准/采样/统计 + 根目录 `bench-compare.sh` 并排表格与快/慢百分比 + PROGRESS 243） | doubao-agent | `feat/bench-compare` | 12-24 | `7a30eda` |
| `linc_lsp_cli_connects_editor_and_shows_diagnostics` 并行门禁抖动（LspWait 轮询到诊断出现并放宽等待预算） | wangmingfa | `fix/winc-lsp-wait` | 12-24 | `981eb8c` |
| lxui 增量重绘与并行光栅状态机（复用像素重建位图重绘/部分帧与全量帧一致/透明部分帧保持 alpha/挤压文本溢出全清/紧排文字变色全清/移动阴影无残留/自定义绘制仅重画脏区/滚动与虚拟列表与对角与半像素复制/串行与多线程条带像素一致）（§7.180） | wangmingfa | `feat/lxui-partial-parallel` | 12-24 | `1cd6bbc` |
| lxui API 与文本布局状态机（条件标签不抢输入焦点/键控项重排保持焦点/画布记录绘制与未变跳过/半透明画布混合/长标签换行/列表行单行省略/行高设置/行数限制/换行对齐/按需帧计时/焦点检查器历史与原因/检查器绘制与关闭覆盖）（§7.179） | wangmingfa | `feat/lxui-api` | 12-24 | `0ec95d0` |
| lxui 交互与滚动状态机（点击计数与松开目标/输入聚焦与按字素编辑/点击他处失焦/虚拟列表可见行与滚动夹取/滚动到行/变高行/键控列表保持位置/列表重开位置/滚动入视口/甩动与接住/滚轮滑行与按下停止/关闭滑行/边缘停止/手势区域与斜向/触控板窗格/手势丢弃/捏合/覆盖层指针优先/同帧点击计数/重复聚焦空闲/消失滚动区忘偏移/锚定覆盖层跟随）（§7.178） | wangmingfa | `feat/lxui-interaction` | 12-24 | `229e471` |
| lxui 窗口与标题栏状态机（窗口打开与关闭请求/宿主报告与窗口自身界面/位置与尺寸与点击穿透请求/标题栏内边距与控件避让/拖动空白标题栏移动窗口/双击与右键菜单/仅移动窗口保留点击/禁用标题栏/最小化最大化与焦点/装饰请求末次生效）（§7.177） | wangmingfa | `feat/lxui-window-flow` | 12-24 | `764e7c7` |
| lxui 帧流程与交互状态机（同帧状态反映输入/连续点击计数与双击/键盘与辅助点击计一次/悬停文本输入光标/次要点击菜单与选择关闭/中键在按下控件上松开/方向键与 Enter 选菜单/置顶请求同帧到达/焦点与注意请求/标题与徽标变化才送达/拖放文件与全屏请求/滚动条拖拽滚动/唤醒退出与标题/横向滚轮两轴滚动）（§7.176） | wangmingfa | `feat/lxui-frame-flow` | 12-24 | `d2243ba` |
| lxui 基础控件集成状态机（滑块跟随指针并吸附步长/标签页点击与同帧导航键顺序/进度条分数与未知长度移动/位图尺寸校验与未变不重绘/位图缩小平均像素与滚动保持平均/位图图标等比缩放/可关闭标签页滚动到选中与关闭/标签变化保持选中可见）（§7.175） | wangmingfa | `feat/lxui-widgets` | 12-24 | `114cc5a` |
| lxui 控件集成状态机（开关扩大命中区不拉伸轨道/单选/折叠仅展开构建与高度动画/数字输入步进解析夹取/表格可见行与点击与方向键与翻页与滚动可见/禁用作用域/填充宽度/双击与 Enter 激活/次要点击菜单/行悬停提示/列表悬停与菜单）（§7.174） | wangmingfa | `feat/lxui-controls` | 12-24 | `c2b8338` |
| lxui 自定义控件与绘制区状态机（画布 Tab 停靠与按键/画布无障碍自描述/自定义区域聚焦与禁用/提示延迟与跟随指针/布局与绘制文本度量一致/跟踪指针请求重绘）（§7.173） | wangmingfa | `feat/lxui-custom-widgets` | 12-24 | `752127b` |
| lxui 动作与键位映射状态机（按键/按钮触发一次/禁用忽略/聚焦文本输入保留字符与全选/模态隔离/同帧报告/快捷键解析与显示/keymap 文本往返与问题报告/后绑定覆盖/减号键往返/未知键保留旧键/BOM 忽略）（§7.172） | wangmingfa | `feat/lxui-actions` | 12-24 | `c38565c` |
| lxui 应用请求状态机（焦点请求同帧先于文本生效/禁用目标丢弃/Tab 下一可用/复制文本与图片只写一次且后者覆盖/同帧读回/定时重绘取最早截止/聚焦滚动入视口/inset 收缩重新入视口/指针按下不滚动）（§7.166） | wangmingfa | `feat/lxui-requests` | 12-24 | `3d7b658` |
| lxui 控件局部状态存储（按 key 跨帧保留/同帧读取同值/帧内声明/未声明帧末丢弃并计守卫/不重复丢弃/多实例互不干扰）（§7.165） | wangmingfa | `feat/lxui-local-state` | 12-24 | `00cd3a1` |
| lxui 文本光标闪烁与失焦按键状态机（聚焦即显示/0.53s 亮暗交替且不逐帧重绘/输入与移动重启半周期/IME 组合持续显示/窗口失焦隐藏/焦点恢复立即显示/失焦清空按键并结束拖动/恢复后移动不再拖动）（§7.164） | wangmingfa | `feat/lxui-caret` | 12-24 | `ec9cd1d` |
| lxui 滚动条显隐与吸附状态机（Hover 悬停显示并保留 1s/Scroll 滚动后保留 0.9s 与贴边显示/Auto 溢出常显/Never 不显示但滚轮仍滚/gutter 预留 14px/贴边报告变化与按下抓取/吸附延迟 0.3s 对齐行/代码设置偏移不吸附/触摸甩动单调前进并落到行上/换行区域偏移与视口裁剪及隐藏后 None）（§7.163） | wangmingfa | `feat/lxui-scrollbars` | 12-24 | `9fdbd69` |
| lxui 焦点归还与展开动画状态机（弹出层归还触发器/触发器移除清空/Escape 只关最上层/遮罩关闭/Reveal 淡出惰性/淡出中重开续进度/隐藏后不构建/无动效立即关闭/内部归还外部保留）（§7.162） | wangmingfa | `feat/lxui-focus-return` | 12-24 | `8f3ea5f` |
| lxui 表格选择与列宽状态机（点击单选/Command 切换/Shift 从锚点扩展/键盘移动与扩展/SelectAll 幂等/行消失清理/次要点击保留/拖出源/列宽拖拽与最小 40/双击恢复/键盘 16px 与 Enter/绑定宽度 -1/Splitter 无障碍）（§7.161） | wangmingfa | `feat/lxui-table-selection` | 12-24 | `1f20313` |
| lxui 颜色选择器状态机（hex 3/6/8 位解析与大写格式化/HSV 往返/面板开合与 Escape 不改色/区域点击与方向键 1% 与 Shift 10%/Hue 0..360/可选 Opacity 0..100/预设按钮与 Tab 顺序/changed 仅变色时置真）（§7.160） | wangmingfa | `feat/lxui-color-picker` | 12-24 | `b39269e` |
| lxui 数字输入状态机（步进按钮三种位置/按住重复 400ms 后每 80ms/移开不补步/松开停止/触摸取消不步进抬起步进一次/两端禁用/方向键止于边界/内容宽度估算/无按钮仍可键盘步进）（§7.159） | wangmingfa | `feat/lxui-number-input` | 12-24 | `c6bc4f0` |
| lxui 模态焦点状态机（打开提名一次/默认按钮与 Tab 循环/遮罩与内边距点击保持焦点/Enter 确认与取消区分/嵌套对话框逐层归还/关闭后显式 focus 生效/背景 autofocus 等待模态关闭/无障碍树保留）（§7.158） | wangmingfa | `feat/lxui-modal-focus` | 12-24 | `e993aa8` |
| lxui 粘性滚动状态机（粘性起始在末尾/跟随新增内容/滚离停止跟随/滚回或 scroll_to_end 恢复/不足一像素逐帧滚离/内容不足一屏视为在末尾/横向同轴/请求幂等不重绘）（§7.157） | wangmingfa | `feat/lxui-stick-to-end` | 12-24 | `43a2613` |
| lxui 选择器状态机（长列表虚拟化/焦点项越界保留/按下松开选中/宽度随标签/禁用项跳过保留/列表无障碍计数）（§7.156） | wangmingfa | `feat/lxui-select` | 12-24 | `51d9010` |
| lxui 下拉菜单状态机（触发器开合/按住松开选中/选项与 Escape 关闭归还焦点/方向键跳过禁用/勾选项保持打开/高亮滑动动画与变高行）（§7.155） | wangmingfa | `feat/lxui-dropdown-menu` | 12-24 | `1812aba` |
| benchmark API 全套实现：`monotonic_ns`/`black_box` 内建 + `core/bench.lx`（`Bench`/`Stats`/`Throughput`/`Timer`/结果协议）+ `#[bench]`/`lx bench`（`--json`/baseline/`--threshold`/`--allocs` 等）+ `examples/bench/` 完整套件、`bench_cli` 9 例与文档同步（PROGRESS 214） | doubao-agent | `feat/bench-api` | 12-24 | `ad0d485` |
| lxui 侧边面板状态机（四边停靠/8px 边距与 48px 留白/滑入偏移/遮罩与 Escape 与自身按钮关闭/阻止下层点击/焦点归还/底部留白）（§7.154） | wangmingfa | `feat/lxui-sheet` | 12-24 | `2b50634` |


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
