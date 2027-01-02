# 任务看板（多 agent 并行开发用）

这个文件是**索引**，不是权威状态。权威状态永远是 Git：分支还在不在、有没有新提交。
两边不一致时以 `git branch -r --no-merged origin/main` 和 `git log` 为准。

**硬规则见 [`AGENTS.md`](../AGENTS.md) 的「任务认领：别做别人已经在做的事」，这里只放清单和格式。**

**当前 main**：`c66812d0`（2027-01-02 核对；以 `git rev-parse --short origin/main` 为准）。`git status --short` 0 行。
- 仓库已拆分为 `liuxing-lang`、`lxui`、`linc`、`lxpf` 四个独立仓库；Linc 的任务看板在 `wangmingfa/linc` 的 `.agents/TASKS.md`，主仓只维护语言/编译器/核心库以及跨仓的 lxpf/lxui 任务。
- 开工前以 `git worktree list`、`git branch -r --no-merged origin/main` 和 `git log` 为准；历史 worktree 若已并入 main 可随时清理。
- 门禁分两级：本地改完源码跑「3 分钟快检」`bash scripts/check-quick.sh <分组或套件>`（只改文档/规则用 `--only-checks`），全量六条交给 GitHub CI。


## 进行中

当前没有进行中的任务。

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
| P1 | 自举 M4 阶段二：接入共享 runtime ABI（`runtime/lx_rt.{h,c}`）；补 `Vec`/`Option`/`Result`/`Map` 容器布局与 `enum`/完整 `match`；闭包/`T raise E`/`or`/`?`/GC 根/unwind/`defer`/`errdefer`；泛型单态化；补齐剩余 `tests/core` 差分快照（阶段一已交付标量/结构体/方法/基础控制流/字符串与门禁） | 大 | `selfhost/codegen/c.lx`、`selfhost/codegen/layout.lx`、`selfhost/codegen/driver.lx`、`runtime/` | 阶段一验收已通过：6 个语料 stdout/退出码与 stage0 一致，emit-c 确定性；阶段二已合入（自包含 C helper 路线）：支持 `Vec`/`Option`/`Result` 基础/`Map` 基础与下标、`enum`/嵌套 `match`、`raise`/`or`/`?`、作用域 `defer`/`errdefer` 清理、`char` 方法、`Vec` 切片及 get_mut/swap/reverse/extend/dedup/sort/join/drain、`str` replace_n/pad/split_terminator/to_u*/from_utf8、模板字符串插值、隐式 `self` 与字面量期望类型、带值 `loop`/`for _ in range`、`Map` get_mut 与 `for k,v` 遍历、`Set` 基础与集合运算、utc_iso/unix_*/monotonic 与 `core::path` 辅助；`selfhost/tests/codegen/phase2_smoke.lx` 及 13 个 core 回归纳入 manifest（20 语料差分通过），`tests/core` 109 语料中 47 个 stdout/退出码差分通过、62 个构建失败；闭包/fn 值/泛型推断、惰性迭代器组合子与错误传播、Vec/Map/str 方法、`Ordering`/`cmp`、数组字面量、`for` 元组/索引解构、`map_for`、`spawn`/`spawn_blocking`/`task_group`/`await` 语法与错误路径清理已实现，manifest 扩至 49 个语料自举与 stage0 输出/退出码一致（补短写/结构体变体模式与枚举结构体构造）；仍需共享 runtime ABI 与 GC 根清理；阶段二验收：Bootstrap LX 子集对应的剩余 `tests/core` 用自举编译器编译后输出快照一致 |
| P1 | 自举 M5 自举闭环：stage0→stage1→stage2→stage3；`scripts/selfhost-check.sh` 跑固定点比较；记录编译耗时/二进制大小/内存基线 | 大 | `scripts/selfhost-check.sh`、`.github/workflows/`、`selfhost/`、`tests/` | 验收：stage2/stage3 生成的 C 输出一致，stage2 测试全绿，固定点门禁可重复运行 |
| P1 | 自举 M6 切换默认：CI 接入分层自举门禁（PR 快检 / main 夜间 / release）；release 由自举产物构建；冻结 Rust stage0 为引导种子 | 大 | `.github/workflows/`、`scripts/selfhost-check.sh`、`lx.sh`、`README.md` | 验收：release 包安装的 `lx` 能编译自身与测试集；Rust 编译器仅保留引导/兜底用途，不 force push |
| P3 | 自举 M7 周边能力迁 LX：在多包/依赖/锁文件/FFI/bundle/fmt/LSP/docgen/du/dev/缓存/增量/跨平台等完整对齐后，逐项替换 Rust 周边工具 | 大 | `selfhost/`、`crates/lx/`、`crates/lx-bundle/`、`docs/design/流星语言自举设计-v1.md` | 不阻塞 M5/M6；按真实替换需求分批推进；验收：每迁一项都有与 Rust 版对照的回归，最终移除 Rust 编译器依赖 |
| P2 | lxpf Linux/Windows 平台实现（GTK/Cairo 与 Win32/DirectWrite）：`packages/lxpf/ffi/platform.c` 非 `__APPLE__` 分支目前为 stub，需补齐窗口/事件/剪贴板/字体度量与光栅化等平台实现（本机仅 macOS，标记待办不做） | 大 | `packages/lxpf/ffi/platform.c`、`packages/lxpf/*.lx`、`packages/lxpf/lx.toml` | 12-22 用户指示：非 macOS 平台实现标记为待办任务、本机不做；验收：Linux/Windows 上 `lxpf` 平台 API 与 macOS 行为一致、对应测试通过 |
| P2 | Windows `lxpf_window_e2e_presents_lxui_frame` 失败（platform ffi） | 中 | `packages/lxpf/ffi/platform.c` | 12-27 用户明确 platform ffi 先不用管；暂缓，待后续 Win32 平台层实机处理 |
| P3 | 网络剩余缺口（L2 async socket、取消联动与 `quiesce`、异步 DNS resolver、`AsyncTcpListener`、`core::http_async`、事件驱动 poller、TLS 客户端/服务端与 mTLS 阶段 1、HTTP/2 多路复用与连接池、HTTP/1.1 keep-alive 与连接池、socket 选项、UDP `UdpSocket`/`AsyncUdpSocket`、Unix domain socket `UnixStream`/`UnixListener`/`AsyncUnixStream`/`AsyncUnixListener`、Unix `SOCK_DGRAM` `UnixDatagram`/`AsyncUnixDatagram`、TLS over Unix socket、HTTP over Unix socket 与 HTTP/2 over Unix socket、Unix 抽象命名空间（Linux `@name`）、Unix socket 凭据（`peer_credentials` + Linux 同步/异步 `SCM_CREDENTIALS`）均已落地，见已完成）：Windows AF_UNIX | 中 | `core/net.lx`、`core/http_async.lx`、`crates/lx/src/codegen.rs`、`docs/design/流星语言系统接口分层设计-v2.md`、`docs/design/流星语言TLS服务端与mTLS设计-v1.md`、`docs/design/流星语言网络UDP与UnixSocket设计-v1.md`、`docs/design/流星语言UDP组播广播设计-v1.md` | 12-21 TLS 服务端/mTLS 阶段 1、阶段 2a（ALPN/对端信息）、HTTPS 服务端阶段 2b（`core::http_server`）、UDP 组播/广播与 Unix 抽象命名空间已归档；验收沿用设计 v2 §6.2/§6.3、TLS 设计 v1 与 UDP/Unix 设计 v1 剩余边界 |
| P3（最低） | 包管理：中心化 registry（crates.io 式远程仓库：包发布、版本解析与下载缓存） | 大 | `crates/lx/src/manifest.rs`、`semver.rs`、`lockfile.rs`、`newpkg.rs` | 12-18 拆分新增，优先级最低（远期，本期不做）；git 依赖已于 12-18 落地（前提已满足），仍维持远期 P3（最低）不主动排期；12-31 盘点维持不做，等 `lxpkg` 与首批独立包成熟后再评估；设计先行：仓库协议、发布流程、semver 版本求解、校验与离线缓存 |
| P3 | 属性测试（QuickCheck）：`check(prop, count, seed)` 自动生成输入、`report` 找反例，需 `Arbitrary`/`Shrink`/`Debug` 生成器体系 | 大 | `core/`（新 `quickcheck` 模块）、`sema.rs`/`codegen.rs` | 12-13 MoonBit 测试机制对比新增；设计先行，生成器 + 收缩 + 反例报告 |
| P3 | `lxpkg` 预编译包后续：按真实包需求分期补多文件纯库、依赖、FFI、泛型/trait、全局、跨平台与远程下载；先不建中心化 registry | 大 | `crates/lx/src/manifest.rs`、`packages/`、`docs/design/流星语言lxpkg预编译包设计-v1.md` | 12-31 盘点新增：完成首批纯 lx 包后按痛点推进，不提前做全量设计；当前 MVP 限制见设计稿与已完成记录（单文件纯库、无 deps/ffi/泛型/trait/全局/跨平台/远程下载）；验收：每个阶段有真实消费方夹具与回归，与 git 依赖/锁文件兼容，不回归非 lxpkg 构建 |
| P2 | Windows 子进程支持：`spawn_process` / `spawn_process_or_panic` / `proc_wait` / `proc_output` / `proc_kill` 在 Windows 实现 `CreateProcess` + 管道 stdout 捕获与退出码/kill/防僵尸回收 | 大 | `crates/lx/src/codegen.rs`、`crates/lx/tests/proc.rs` | 12-27 对账补登：`codegen.rs` 子进程运行库 Windows 分支目前直接返回错误码 9「`spawn_process: 此平台暂不支持子进程（v1 仅 POSIX）`」，PROGRESS 已知限制 31 记「Windows 的 `CreateProcess` 留待后续」。注意与 `lxpf` Win32 GUI（已有暂缓行）及 ConPTY 终端（PTY 伪终端）是不同层，互不覆盖；认领需有 Windows 实机或靠 GitHub CI Windows job 验证。验收：Windows 上 stdout 捕获、正常/非零退出码、`proc_kill`、未 wait 离开作用域回收均无僵尸/泄漏，POSIX 用例不回归 |
| P3 | GC 记忆集细化：从老对象粒度收窄到卡页/槽位，降低老对象内写大数组时 minor 扫描整个 payload 的成本（移动/并发 GC 仅作远期方向记录） | 大 | `crates/lx/src/codegen.rs`、`docs/design/流星语言GC演进设计-v1.md` | 12-27 对账补登：原 12-24 看板行「GC 分代后续」把 minor O(N) 与记忆集卡页/槽位细化写在一行，minor O(新生代) 阶段 4 归档时整行删除，把卡页细化这半条带丢；GC 演进设计阶段 4「边界与限制」明确「记忆集仍按老对象粒度登记，后续细化不在本阶段」。移动/压缩（PROGRESS 下一步 C11.6）与并发标记/清扫（DESIGN §22.3）同属未做的可选性能向，不捆绑进本行，要做另出设计稿。验收：卡页标记与写屏障正确性、`gc_generational`/`gc_liveness`/`gc_safepoint` 全绿、写入密集型 churn 基准改善且无误收 |
| P3 | 闭包捕获的逃逸分析确定性析构（消除 `W0111` 根因）：仅当捕获环境确认不逃逸出当前生命周期时在作用域退出执行 `drop`，而非一律提升托管堆只回收存储 | 大 | `crates/lx/src/sema.rs`、`crates/lx/src/codegen.rs`、`docs/tutorial/18.runtime.md`、`docs/design/SPEC-CORE.md` | 12-27 对账补登：PROGRESS 已知限制 26 写「按逃逸分析在捕获单元上析构排在后续」，现 `sema.rs` 对一切捕获提升托管堆单元并报 `W0111`。涉嵌套闭包捕获与 GC 根生命周期，认领前先出小设计稿钉死逃逸判据，宁可保守漏析构也不能提前析构。验收：不逃逸捕获在作用域退出精确析构一次、逃逸捕获仍安全由 GC 托管、既有 `W0111`/drop 测试按新口径更新 |
| P3 | 多 trait object 同名方法显式消歧：`&dyn A + B` 等多 trait object 两个成员声明同名方法时提供显式选择语法（或明确推荐先转成员 trait object 的路径）；当前调用报 `LX0262`，可先用 upcast/单 trait 设计绕开，优先级较低 | 小 | `crates/lx/src/sema.rs`、`crates/lx/src/codegen.rs`、`tests/core/`、`docs/tutorial/12.traits.md`、`docs/design/SPEC-CORE.md` | 12-30 讨论登记：触发频率低且有绕行写法，不适合优先投入；验收：显式限定调用的语法/诊断一致、成员方法分派与父 trait 提升不回归、文档与 `22.reference.md`/SPEC 同步 |

> 01-02 自举路线（M0–M7）已登记，M0/M1/M2/M3 已完成，M4 C 代码生成阶段一（标量/结构体/方法/基础控制流/字符串/emit-c 确定性与差分门禁）已完成，阶段二进行中（容器/枚举匹配/异常路径/defer/errdefer/字符/模板字符串、闭包与惰性迭代器组合子、数组/for 解构、spawn/task_group 等已自包含实现，manifest 49 个语料自举差分通过，尚待共享 runtime ABI 与 GC 根清理）；语言层仍有并行缺口时优先保证自举基线不被新特性破坏。
> 12-31 语言成熟度盘点后的排期建议：优先推进 ① 错误路径 `T raise E` 剩余位置收口、② 泛型 `async fn` / 泛型 impl async 方法、③ 首批标准库独立包（regex → CSV/哈希）与 `lxpkg` 按真实需求增量；Windows 运行时/GC 细化/NLL 收紧等按实际平台目标或性能/误报样本触发，语法糖与多 trait object 同名消歧暂不优先。
> 12-24 拍板：FFI v1 剩余边界不主动排期（§3 已拍板不放开；§1 均为缺 ABI/生命周期契约的缺口，有适配层绕行，按具体绑定需求再出设计稿），从待认领池移除；清单保留在 `docs/design/流星语言FFI剩余边界-v1.md`。
> 12-24 拍板：DSL `Fn`/`Type::new` 目标属性 spread 不做（语言层无字段反射，展开期无法校验 `base` 字段；设计稿 §11.1 已记为设计边界），从待认领池移除。
> 12-27 对账确认维持设计稿「明确不做/非目标」，不进待认领（重启需先拍板）：本地时区/夏令时/tzdb 与格式化本地化（时间数学设计 D1）、Unicode 完整大小写折叠（`ß`→`SS`）与 NFC/NFD 归一化、Unicode 通用类别、字素簇进 `core/str`（Unicode 字符串设计 v1 §9 P3/§10 划为不做或留 v2）、STARTTLS（TLS 服务端设计 v1 非目标）、FFI `Map`/`Set` 映射与 C 返回切片（FFI 剩余边界 §3 已拍板不放开）。
> 12-24 标准库广度盘点（对照 Rust/Go/MoonBit 标准库，逐模块核 `core/*.lx` 与 `sema.rs` 内建表）：新增 11 条到待认领池，按本表优先级口径（P0 专留给正确性缺陷 / CI 红 / 悬垂指针）定级 P1/P2/P3；注意 `packages/core` 不存在，标准库实际在根 `core/`（15 个 `.lx` 约 1 万行，编译期 `include_str!` 内嵌）。
> 表中 xiaobai 12-12 提的三条：`async fn main`、`lx run` 吞信号、unit 文案**均已完成**（12-27 对账核实 unit 文案：`sema.rs` 有专门注释与单测确保「期望 `()`，实际 `()`」自相矛盾诊断不再出现），此前注释误写「仍在 P2」，现更正销账。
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
- ~~错误处理要不要从 `Result` 路线扩到「具名错误类型 + 效应标注」~~ **2026-12-26 已拍板：走方案 B（`T raise E` + `raise`/`or {}` + 隐式自动上抛 + `raise?` 多态一期做），`Result` 表面硬切退役**；设计稿 `docs/design/流星语言错误路径设计-v2.md`（§11 D1–D12 决策记录、§10.3 阶段 P0–P6）；实施按设计稿推进（本条目即关闭，P1 起才动 `sema.rs` 类型表示）。
- `pub(open)`/默认 sealed 的 trait 可见性要不要引入：MoonBit 用 `pub(open) trait Backend` 显式
  表达「欢迎第三方实现」、内部 trait 默认封闭，对框架类库是刚需；但 lx 当前 trait 一律可实现，
  收紧是破坏性变更（存量 `impl` 会报错）。`pub(all)` 已落地（12-27 对账注），本条只剩 `pub(open)`/默认 sealed 本身待拍板。
- 三个 SPEC 标为「设计草案 / 当前未实现」的语法糖与推断便利要不要做（均有等价现有写法、不阻塞主线，12-27 对账补登待拍板）：
  ① `fn(a: i32): i32 { ... }` 匿名函数表达式（实测报 `LX1009`，现等价写法是 `(a: i32): i32 => ...` 闭包，SPEC §6.1 标 `no-run` 草案）；
  ② `Vec::new()` 无类型标注的局部类型推断（实测报 `LX0252`，SPEC §11 注明当前需 `let v: Vec<i32>`；lxui P10 选 A 时亦确认不依赖它）；
  ③ `Set`/`Map` 集合初始化字面量（lxui P10 备注「集合初始化字面量待做」，现走位置式构造，V 借鉴盘点曾列 P2 后看板丢行）。
  拍板「不做」的移入上方非目标注释块，拍板「做」的拆进待认领池。

## 已完成（历史记录，Linc 相关条目已迁至独立仓库看板）

| 任务 | owner | 分支 | 完成 | 提交 |
| --- | --- | --- | --- | --- |
| 自举 M4 阶段一 C 代码生成：新增纯 LX `selfhost/codegen/layout.lx`/`c.lx`/`driver.lx`，按 M2 AST+M3 符号表生成确定 C99（标量/结构体/impl 方法/关联函数/`&self`/`&mut self`/`const`/`if`/`while`/`for range`/`loop`/块与 if 表达式/字符串拼接与 `len`/`to_string`/`println`/`&mut` 指针参数/浮点 `fmod`）；`main.lx` build/emit-c/run 切换到新驱动；新增 `selfhost/tests/codegen/{bootstrap_smoke.lx,manifest.txt}` 与 `scripts/selfhost-codegen-check.sh`，接入 `selfhost-check.sh --codegen` 默认门禁（emit-c 重复/换路径逐字节一致；6 个语料自举与 stage0 stdout/退出码一致） | wangmingfa | `feat/selfhost-m4` | 01-02 | 本提交 |
| 自举 M3 语义分析与降级：新增纯 LX `selfhost/types.lx`（类型解析/规范化）、`selfhost/resolve.lx`（模块/项收集、名字解析、trait/impl/泛型校验、布局与 Copy）、`selfhost/sema.lx`（类型检查、模式匹配穷尽、`T raise E`/`or`/`?` 错误路径、内置方法）；`selfhost/lower.lx` 输出 `ir v1` 稳定文本 IR（类型布局/签名 + 归一化 AST body，无路径/span/时间戳）；`selfhost/frontend.lx`/`main.lx` 新增 `check-sema`/`emit-ir`/`lower` CLI；新增 `selfhost/tests/sema/negative`（24 负例 + manifest）与 `positive`、`scripts/selfhost-sema-check.sh` 并接入 `selfhost-check.sh --sema` 默认检查（core 24 + selfhost 15 语料通过、24 负例诊断码与 stage0 对齐、IR 重复/换路径稳定）；同步自举设计稿 M3 交付记录 | wangmingfa | `feat/selfhost-m3` | 01-02 | 本提交 |
| 自举 M2 前端完整化：新增纯 LX 前端模块 `source`/`diagnostic`/`token`/`lexer`/`ast`/`parser`/`frontend`（span 诊断渲染、嵌套块注释/字符串/字符标签/多字符运算符、顶层项与泛型/where/impl、完整表达式优先级与模式/`or` 兜底/`return ()` LX1012）；M1 编译器拆到 `m1_codegen.lx`，`selfhost/main.lx` 提供 `check`/`build`/`emit-c`/`run` CLI；新增 `scripts/selfhost-frontend-check.sh` 并通过 `selfhost-check.sh --frontend` 并入默认检查（core 24 文件、selfhost 10 文件、17 个负例诊断码与 stage0 对齐，语料在 `selfhost/tests/frontend/`）；同步自举设计稿 M2 交付记录 | wangmingfa | `feat/selfhost-m2` | 01-02 | 本提交 |
| 自举 M1 垂直切片：新增纯 LX 最小编译器 `selfhost/main.lx` 与 `selfhost/lx.toml`（词法/递归下降解析/C99 生成/`cc` 驱动，支持 `build`/`emit-c`/`run`）；stage0 构建自举编译器并编译 `examples/basics/hello.lx` 输出正确；`scripts/selfhost-check.sh --stage1` 接入并纳入默认检查；同步自举设计稿 M1 交付记录 | wangmingfa | `feat/selfhost-m1` | 01-02 | 本提交 |
| 自举 M0 基线与公共契约：落地自举设计稿与 Bootstrap LX 子集清单（含内置面契约）；冻结 stage0 `v0.1.1`（`selfhost/stage0.lock`）；从 stage0 导出共享 `runtime/lx_rt.{h,c}` 并加 `scripts/sync-selfhost-runtime.sh` 漂移检查；新增 `scripts/selfhost-check.sh` 骨架（stage0 冒烟 + runtime 漂移 + 后续 stage 入口） | wangmingfa | `feat/selfhost-m0` | 01-02 | 本提交 |
| 版本元数据命令行覆盖：允许 `-D PKG_VERSION=...` / `--define` 与 `LX_DEFINE_PKG_VERSION`（及 `PKG_NAME`）覆盖入口包的 `LX_PKG_VERSION` / `LX_PKG_NAME` 与入口 `{ pkg = "version" / "name" }` 规则，值恒按 `str`、不要求 semver、可补缺失 `[package] version`；只作用于 `pkgs[0]`，依赖包保持各自 `lx.toml` 版本且不影响依赖校验/锁文件；`OS`/`ARCH`/`TARGET` 仍禁止覆盖；新增 `pkg_version_override` 集成测试 2 例（含 CLI/环境优先级、缓存失效、数字 tag、缺 version 覆盖），同步教程 3.5.1/24.build/附录/SPEC v1.60/参考手册/README/USAGE | wangmingfa | `feat/pkg-version-override` | 12-31 | 本提交 |
| 编译期变量按目标系统区分：新增内置 `LX_OS`/`LX_ARCH`/`LX_TARGET`（目标 `--target` > `LX_TARGET` > 宿主，`lx build`/`run`/`check` 支持 `--target`，别名 darwin/osx→macos、win/win32→windows），清单新增 `[consts.<os>]` 子表命中目标 OS 时覆盖/补充基础 `[consts]`，优先级 `-D` > 环境 > `[consts.<os>]` > `[consts]`，只在其它 OS 定义且无默认值引用报 `LX0292` 并提示所在小节/当前系统；目标纳入 PackageGraph 与缓存键；新增 `consts_target` 集成测试 3 例，同步教程 3.5.1/24.build/附录/SPEC v1.59/参考手册/README/USAGE | wangmingfa | `feat/const-os-target` | 12-31 | 本提交 |
| 编译期变量通用化：新增内置 `LX_PKG_NAME`，任意 `LX_<KEY>` 可由 `lx.toml [consts]` 声明（字符串/i64/bool 或 `env`/`git`/`date`/`pkg` 规则 + env/git `default`），并可由 `-D KEY=VALUE`（build/run/check/test/bench）与环境 `LX_DEFINE_<KEY>` 全局覆盖（`-D` > 环境 > `[consts]`，内置不可覆盖）；只注入被引用变量、规则引用时求值，缺值 `LX0292`、清单非法 `LX0278`；检查缓存键改用展开后源码，代码生成/测试缓存同步失效；新增 `compile_consts` 集成测试 4 例，同步教程 3.5.1/24.build/附录/SPEC v1.58/参考手册/README/USAGE | wangmingfa | `feat/compile-time-consts` | 12-31 | 本提交 |
| 编译期内置包版本常量 `LX_PKG_VERSION`：源码引用时在展开阶段把所属包 `lx.toml` `[package] version` 注入包根模块，子模块按裸名向上查找、各依赖包各自取自己的版本；不引用零注入，缺 version 报 `LX0292`；修正 `check_consts` 按模块解析常量初值；linc/lxui `version()` 改走常量；新增 `pkg_version` 集成测试（含改清单版本自动生效、依赖包与缺 version），同步教程 3.5.1/SPEC v1.57/参考手册/README | wangmingfa | `feat/pkg-version-const` | 12-31 | 本提交 |
| 正则表达式进入编译器与核心标准库（v1.56，取代原 P3 独立 `packages/regex` 方案）：新增 JS 风格字面量 `/pattern/flags`（`i`/`m`/`s`/`g`）、词法消歧与编译期 `LX1011` 校验并降级为 `core::regex::regex_literal`；纯 lx `core/regex.lx`（解析器 + Thompson NFA + Pike VM，捕获组/非捕获组/惰性/字符类/`\b`/`\B`/替换模板/`split`/限制），`Regex` 进入 prelude；`lx fmt` 保留字面量原文；Linc `search.lx` 迁移到 `core::regex`、`syntax.lx` 识别字面量高亮；新增 `crates/lx/tests/regex_literal.rs` 4 例；同步 SPEC v1.56、教程 5.16、README、PROGRESS、设计稿与 `22.reference.md`；原待办的 CSV/哈希独立包仍保留为后续独立事项 | wangmingfa | `feat/regex-literal` | 12-31 | 本提交 |
| 泛型 `async fn` 与泛型 impl 的 `async` 方法（P3，v1.54）：泛型自由 `async fn` 按实参单态化状态机 poll；泛型 impl 目标的固有/关联/自身泛型 async 方法、async trait impl 与默认 async 方法按实例登记并延迟生成 poll；泛型 async 调用返回替换后的 `Future<T>`，支持 `.await`、真挂起、`spawn`/`with_timeout`、`raise E`；trait 声明中方法自身带泛型参数的 async 方法与内建类型（`Vec`/`Map`/`Set`）async 方法仍报 `LX0301`；新增 `tests/core/generic_async.lx` 与 `crates/lx/tests/generic_async.rs`（5 例含 `--split` 与负向诊断），同步 SPEC v1.54、README、PROGRESS 410、教程 19、trait 异步方法设计稿、`22.reference.md` | wangmingfa | `feat/generic-async` | 12-31 | 本提交 |
| `lx du` 目录占用统计：源码 / LX 缓存/产物 / Rust 缓存/产物 / 其他分类汇总 + 按大小倒序文件树，`--depth N`/`--no-tree`/`--no-cache`，全局 LX 与 Rust/Cargo 缓存摘要（尊重 `LX_CACHE_ROOT`/`LX_*_CACHE_DIR`/`CARGO_HOME`/`CARGO_TARGET_DIR`），不跟随符号链接；新增 `crates/lx/src/du.rs` 与 `crates/lx/tests/du_cli.rs` 5 例，同步教程 20.7 / `22.reference.md` / README / PROGRESS 450；验证 `du_cli` 5 passed、`lx check docs/tutorial/20.toolchain.md --verify-output`、`lx fmt --check`、`cargo fmt --check` | wangmingfa | `feat/lx-du` | 12-30 | 本提交 |
| 桌面应用打包（`[bundle]`）：`lx.toml` 新增声明式 `[bundle]` 与 `[bundle.macos/windows/linux]`（name/identifier/icon/resources/description/publisher/out_dir、签名身份/最低系统版本、Windows 桌面快捷方式、Linux 分类）；新增独立 `crates/lx-bundle`，`lx build` 成功后按宿主 OS 生成 macOS `.dmg`（`.app` + Info.plist + hdiutil + codesign，ad-hoc 默认）、Windows NSIS 安装器 `-setup.exe`（`makensis`，按用户安装+开始菜单/卸载项）、Linux `AppImage`（标准 AppDir + desktop/hicolor 图标 + `appimagetool`）；新增 `--no-bundle`（`--emit-c`/`--dev-module`/`lx run` 自动跳过），编译前预检配置/图标资源/宿主平台/工具，诊断码 `LX0410`–`LX0414`；生成运行库在 `LX_PACKAGE_ROOT` 未设时自动探测 `Contents/Resources`/`resources`/`usr/share/<bin>`；`packages/linc/lx.toml` 接入 `[bundle]`；新增 `crates/lx/tests/bundle_cli.rs`（5 例含假工具编排与 macOS 资源根启动）、lx-bundle 17 例与 manifest 解析单测，同步 `docs/tutorial/24.build.md`、SPEC §17 与 `22.reference.md`；实机 `lx build packages/linc` 产出 6.1MB dmg 校验/挂载/签名通过，打包后 `Linc.app` 无头启动成功 | wangmingfa | `feat/lx-bundle` | 12-30 | 本提交 |
| 同一类型实现同一泛型 trait 的多个实参实例（P3，方案 B）：解除「每类型每 trait 仅一个实参实例」限制，`impl Convert<i64> for X` 与 `impl Convert<str> for X` 共存；方法身份按 `(目标类型, trait 实例键, 方法名)` 区分，具体调用按实参类型 probe 选择、无参方法按期望返回类型消歧，多候选均匹配报 `LX0262`、同实例重复实现报 `LX0231`；默认方法体绑定当前实例并支持父 trait 回落、泛型约束多实例、`&dyn Trait<...>` vtable、泛型 impl 模板与关联类型投影按完整实参键分派；泛型 trait 实例符号追加 `__tr_<实例键>`，modules/Display/async 状态机 lookup 对齐；`Lowered::MethodTrait`（astcodec tag 8）与 fcache MAGIC 升 `LXFEC012`/`LXFEZ012`；新增 `tests/core/trait_multi_instance.lx` + `crates/lx/tests/trait_multi_instance.rs`（7 例含 `--split`），同步教程 12、trait 泛型设计稿、SPEC v1.53、README、PROGRESS 409；`check-quick.sh trait_multi_instance dyn_trait multi_dyn_trait trait_assoc trait_async_dyn trait_async_methods trait_bound_dispatch trait_default trait_generics trait_impl_sig trait_inheritance trait_method_generics trait_module` 仅既有 `trait_default_generic` Box 冲突基线失败，其余全绿 | wangmingfa | `feat/trait-multi-instance` | 12-30 | `32b8efe0` |
| Map/Set 泛型 `struct`/`enum` 键与元组结构体派生：泛型具名 `struct`/`enum` 的具体实例与元组结构体现在可作 `Map`/`Set` 键（手写 `impl Eq`/`Hash` 与 `#[derive(Eq, Hash)]` 均支持，派生 impl 自动并入 `T: Eq`/`T: Hash` 界限并按具体实例 key helper 单态化）；元组结构体新增位置构造 `Pair(a, b)` 与 C 字段名 `f0`/`f1` 映射，泛型枚举具名字段变体构造支持推断；`#[derive(Json)]` 等其它派生对泛型/元组仍报 `LX0311`；新增/更新 `map_hash`、`derive` 回归，教程 8/12/21、SPEC v1.52、MapSet 键设计稿与 `22.reference.md` 同步；`check-quick.sh map_hash map_key derive trait_module globals type_alias pkgtest` 全绿 | wangmingfa | `feat/map-generic-key` | 12-30 | `97d75a4b` |
| `pub use` 模块重导出：支持 `pub use path;` / `pub use path as Name;` 单项重导出函数/struct/enum/trait/常量/类型别名；解析重导出路径并校验目标 `pub`（否则 `LX0277`）、同模块重名冲突/循环重导出诊断，`as` 别名不泄漏原名，原定义路径仍可用且类型/符号身份一致；`pub use` 自身也在本模块绑定短名并写入重导出表；modnames 按重导出表解析到规范键后改写，LSP/docgen/前端缓存识别并 bump cache MAGIC；新增 `tests/core/pub_use*.lx`、Rust 集成/前端缓存回归、教程 02、SPEC v1.51、`22.reference.md` 同步 | wangmingfa | `feat/pub-use` | 12-30 | `a7277aae` |
| Windows 命令行参数 UTF-8 解码（P0）：`lx_args_capture` 在 Windows 用 `GetCommandLineW` + `CommandLineToArgvW` 取宽字符 argv，经 `WideCharToMultiByte(CP_UTF8)` 转 UTF-8 保存（跳过程序名，进程生命周期有效）；POSIX 保持原 `argv + 1` 视图；生成代码补 `#include <shellapi.h>`，Windows `ldflags` 补 `-lshell32`；新增 `args_cli.rs::unicode_program_args_preserve_utf8`（普通/`--split` 中文、空格、emoji）与 codegen/buildcfg 单测；同步教程 18.14、系统接口分层 v2、SPEC v1.50 与 `docs/pitfalls/lx-windows-argv-utf8-v1.md`；`check-quick.sh args_cli` 全绿，Windows 实机由 CI 验证 | wangmingfa | `feat/win-argv-utf8` | 12-30 | `36433bdf` |
| socket 选项可配补齐（P3）：新增 `core::net::SocketOptions`（`copy struct`，`new()` 默认 `reuse_addr=true`/`reuse_port=false`）与 `bind_with_options`，覆盖 `TcpListener`/`AsyncTcpListener`/`UdpSocket`/`AsyncUdpSocket`/`TlsListener`/`AsyncTlsListener`，bind 前设置 `SO_REUSEADDR`/`SO_REUSEPORT`；POSIX/Windows 双平台运行时与异步 UDP 状态机支持，Windows 与缺 `SO_REUSEPORT` 平台返回 `reuse_port: 当前平台不支持`；旧 `bind` 语义不变；新增内建 `net_listen_options_fd`/`net_udp_bind_options_fd`/`net_async_udp_bind_options`；新增 `crates/lx/tests/net_socket_options.rs` 与 TLS 用例，教程 17/19、三份设计稿、SPEC v1.49 与 22.reference 同步；`check-quick.sh net_udp_unix net_socket_options tls_server` 全绿 | wangmingfa | `feat/socket-reuse-options` | 12-30 | `0434b3e1` |
| `DateTime` 与 `Duration` 线性时间轴运算（P3）：`DateTime::add(d)`/`sub(d)` 按 UTC 固定时长加减（`time_split_nanos` 拆向下取整秒与 `[0,1e9)` 余数，覆盖 `i64::MIN`/`MAX` 与跨 epoch 0/负秒/纳秒进位借位），字段非法与超出 0000-9999 年域确定性 panic；`a.diff(b)` 返回有符号 `Duration`，超出 Duration 范围 panic `DateTime::diff: 溢出`；不做日历月/本地时区/夏令时；扩充 `tests/core/time_core.lx` 与 `crates/lx/tests/time.rs`，教程 18.13.1、时间设计稿、SPEC v1.48 与 22.reference 同步；`check-quick.sh time` 全绿 | wangmingfa | `feat/datetime-linear` | 12-30 | `02790e18` |
| `RawBuf<T>::split_at_mut` 补齐（P3）：按给定中点拆成两段不重叠 `&mut [T]`；两半引用绑定共同承载原 `RawBuf` 的借用区间（解构载体含元组中转），借用存续期间扩容/移动/读取报 `LX0217`/`LX0216`、结束后按 NLL 恢复，负值/越界运行期 panic `rawbuf split_at_mut out of bounds`；新增 `rawbuf.rs` 借用/越界/统计用例并扩充 `tests/core/rawbuf.lx`（含首尾空切片），教程 17.17、RawBuf 设计稿与 SPEC v1.47 同步；`check-quick.sh rawbuf rawbuf_ffi` 全绿 | wangmingfa | `feat/rawbuf-split-at-mut` | 12-30 | `5f6c49d6` |
| 泛型 `struct` 模式（P2）：`match`/`let`/`if x is 模式` 支持泛型具名结构体字段解构，按匹配实例实参替换字段类型（含嵌套泛型字段）；支持 `..`、嵌套模式与跨模块限定路径结构体解析，限定路径按规范结构体键匹配避免同名结构体误判；引用上的 `let` 元组/结构体解构先解引用字段；新增 `tests/core/generic_struct_pattern.lx` 与 `crates/lx/tests/generic_struct_pattern.rs`（4 例）、SPEC-CORE v1.46、教程 10 同步 | wangmingfa | `feat/generic-struct-pattern` | 12-30 | `58c1ea7a` |
| 时间与数学延后标量方法补齐（P2）：浮点新增 `tan`/`asin`/`acos`/`atan`/`atan2`/`log2`/`log10`/`is_finite`/`is_infinite`，整数新增 `trailing_zeros`/`rotate_left`/`rotate_right`；沿用全内联 lowering（`f32` 走 `*f`、复用 `-lm`，`isfinite`/`isinf`，`trailing_zeros` 零输入返回位宽，`rotate_*` 按位宽掩码取模）；扩充 `tests/core/math_methods.lx` 的 NaN/±inf/±0/位宽倍数移位等边界测试，同步教程 04、SPEC-CORE v1.45 与 22.reference 校验 | wangmingfa | `feat/math-scalar-deferred` | 12-30 | `e1d9cce7` |
| 范围模式补全半开/开上界（P2）：`Pat::Range` 增加可选上界与 `inclusive`，支持整数/`char` 的 `lo..hi`、`lo..`、`..hi`，与既有 `lo..=hi`/`..=hi` 共用 parser、边界校验（半开下界须严格小于上界）、astcodec/lower/modnames/codegen/liveness/`pat_text` 与嵌套/`|`/守卫/`as` 路径；浮点范围仍报 LX0241；`lx fmt` 新增 `RangeDots`/`Literal` 分类保证 `0..4`、`..-3`、`-3..-1`、`4.. =>` 间距与幂等；扩充 `crates/lx/tests/match_range.rs` 至 10 例（半开/开上界整数/字符/负数/u8、嵌套与守卫、空范围/越界/负无符号/后缀/浮点/裸 `..`/非 match 诊断）并新增 fmt 单测；教程 10.11/10.12、SPEC v1.44、`22.reference.md` 同步；`check-quick.sh match_range` 全绿 | wangmingfa | `feat/match-range-pattern-open` | 12-30 | `ca7bc057` |
| 循环标签 `break 'outer` / `continue 'outer`（P2）：lexer/parser/AST/astcodec/fmt/lower 支持 `'name:` 标签与 `break 'label`/`continue 'label`（含表达式位置 `'label: loop`、`'x'` 字符字面量消歧）；sema 校验未定义/重复活跃标签与带值 break 必须指向 `loop`，跨层退出按目标循环累计 move 记账并隔离闭包 `loop_exit`；codegen 以平行循环标签栈解析目标、按目标循环基线逐层执行 `defer`/局部量 `drop`/unwind 清理，带值 `break 'label 值` 支持嵌套循环内的类型推断，异步状态机同样生效，带标签 `while` 跳过丢标签的向量化快路径；新增 `tests/core/loop_labels.lx` 与 `crates/lx/tests/loop_labels.rs`（9 例：普通/split/异步/负向），教程 7.5、SPEC v1.43、22.reference 同步；`check-quick.sh loop_labels` 全绿 | wangmingfa | `feat/loop-labels` | 12-30 | `6d9a0a2d` |
| 补记本轮 CI 跨平台修复踩坑（P1）：在 `docs/pitfalls/lx-ci-cross-platform-v2.md` 补写①`lx_env_get`/`lx_utc_iso` 返回缓冲未 keep 被 GCC 参数求值顺序触发 GC 回收（改用分配即兜根的 `lx_gc_new_raw`）②`tests/core/bench.lx` 与 `file_fd` 硬编码 `/tmp` 改 `TMPDIR`/`TEMP` 回退③Linc `short_name`/`parent_dir` 与展示路径兼容 Windows 反斜杠及盘符根，含现象/根因/修复/复现命令与可复用清单；同步 `docs/pitfalls/README.md` 索引；自查 `time` 2 passed、`bench_cli` 9 passed、`model_check=ok` | wangmingfa | `docs/ci-cross-platform-pitfalls` | 12-30 | `fc5e52a9` |
| `Box<T>` 补全字段访问与 `*b` 解引用（P1）：具体 `Box<T>` 支持 `*b` 复制读/非 Copy 移出与 `*b =` 赋值、`b.field` 自动解引用读写/嵌套字段/部分移动、`b.method()` 自动解引用（含按值消费移出）、`&*b`/`&mut *b` 与 `&Box<T>`/`&mut Box<T>` 形参；递归 `Node { next: Box<Node>? }` 用 `struct Tag *` + 前向声明支持构造/按值/按引用遍历；部分移动/整体移出时 Box 与内层析构跳过已移出值、用户 `drop` 恰一次；`Box<dyn Trait>` 仍只走 trait object 方法分派（字段/普通解引用报 LX0228）；新增 `tests/core/box_owned.lx` + `crates/lx/tests/box_owned.rs`（含 `--split` 与 3 组负向），教程 12/17、SPEC v1.42 同步；`check-quick.sh box_owned dyn_owned` 全绿 | wangmingfa | `feat/box-owned-access` | 12-30 | `27e31fa9` |
| lx 构建提速第四轮：开发构建 clang 参数分级——`lx.toml` 支持 `[dev] opt_o0` 冷模块列表；声明该配置的包在 `lx run`/`lx dev` 默认 `-O1` 上追加 `-fno-inline-functions`，命中冷模块单元逐单元降 `-O0` 且 unit flags 进对象键，运行库固定 `-O1`、FFI 与生产构建不变；linc 配置保守冷模块集合并排除 png/terminal/git/settings 等交互模块；冷构建 21.37s→17.90s、无头截图哈希一致；新增 manifest/buildcfg 单测，`cargo test -p lx --bin lx` 795 passed，`unwind_volatile`/`incremental_build`/`hot`/`bench_cli` 全过；同步 `docs/pitfalls/lx-build-linc-speed-v2.md` | wangmingfa | main | 12-29 | 本提交 |
| 开发环境热重载 M3：Linc 迁移 lxui 统一运行时 + 宿主资源表 + 自定义渲染钩子：`lx-dev-host` 扩展 `LxHotHostOps` 资源表与 drag/ime 回调、`lxui/ffi/hot_abi.c` 桥接/回退、新增 `lxui/resource.lx` 并让 Linc PTY/LSP/插件/SFTP 改 `ResourceHandle`；`app_runtime.lx` 新增 `render_custom`/`run_app_window_custom`/先渲染后等待，`bitmap_crop_rgba`/`bitmap_clone` 快速复制，热拖拽/滚轮事件补齐；Linc `LincState`+四个回调迁移统一运行时并全数据层派生 Hot，主进程副作用延迟首 tick，端到端 `lx dev` 热切换 `restore ok=1`/`reloaded`；同步设计稿 §6.4/§6.6、lxui/linc README、PROGRESS 389；已 rebase 适配 main 终端多标签/标签菜单公共化（`TabMenuState` 派生 Hot）；`check-quick.sh hot lxui dev_cli dev_module` 全绿、`interaction_check=ok`、linc 套件相关重跑通过 | wangmingfa | `feat/lxui-hot-runtime` | 12-28 | 本提交 |
| 开发环境热重载：Hot 派生 char 与 Vec<u8> 原生字节快照修复：`derive.rs` HotTy 新增 `Char`/`Bytes`（`Vec<u8>` 走 `TAG_BYTES` 单帧，避免 TLV 膨胀与 O(n^2) 恢复），`core/hot.lx::Decoder::as_bytes` 校验并 `raise HotError`，同步 hot_core 测试、SPEC v1.39/§6.23、参考模板与 22.reference.md；Linc 快照 9.2MB→625KB 且热恢复成功；`check-quick.sh hot lxui dev_cli dev_module` 全绿 | wangmingfa | `feat/lxui-hot-runtime` | 12-28 | `153ea27f` |
| 开发环境热重载 M2 续：`#[derive(Hot)]` 元组支持 + lxui 过渡状态入根快照：`derive.rs` HotTy 支持 `Type::Tuple` seq 编解码（tests/hot 回归 + 参考模板/22.reference.md 同步）；geom/style/transition 类型派生 Hot，新增 `transition_state_dup`，`app_runtime.lx` RuntimeSlot 内置 TransitionState + 私有 prev_view 并每帧自动 apply_transitions，根快照新增 transition 字段（恢复清空 prev_view）；新增 `app_runtime_hot_snapshot_preserves_transition_state` 验证过渡中快照跨模块恢复一致且继续推进；同步设计稿、lxui README、PROGRESS 382；边界：prev 树/退场幽灵不持久化，Linc `run_window` 迁移待完成 | wangmingfa | `feat/lxui-hot-runtime` | 12-28 | 本提交 |
| 开发环境热重载 M2 续：热模块窗口偏好（`WindowConfig`）透传宿主建窗：lxui `RuntimeSlot` 保存标题/宽高/坐标并导出可选 `lx_hot_window_*`，`hot_abi.c` 新增 `lxui_hot_copy_str`，`lx-dev-host` 解析窗口偏好、新增 `PlatformWindow::create_at` 与 `HotWindowHost::open_preferred`，`lx dev` 按模块 `WindowConfig` 建窗并打印实际尺寸；回归断言窗口偏好导出、真实冒烟验证 240x160 建窗；同步设计稿、lxui README、PROGRESS 381；边界：过渡状态编码与 Linc `run_window` 迁移仍待完成 | wangmingfa | `feat/lxui-hot-runtime` | 12-28 | 本提交 |
| 开发环境热重载 M2 续：lxui 热 ABI 补齐宿主事件桥接与 on_tick：ABI 扩展 MENU/IME 预编辑/提交事件类型与指针按键高位（仍 v1），`hot_abi.c` 新增事件文本/按键/修饰键访问器，`platform.rs` 补 IME 预编辑与光标，`window_host.rs` 转发 KEY 文本/IME/FOCUS/MENU/RESIZE scale/鼠标按键与滚轮；`app_runtime.lx` `HostEvent` 新增 `focus`，热事件标准化并调用 `on_host_event`、同步 lxui 事件队列，`lx_hot_frame` 每帧调用 `on_tick`；新增 `app_runtime_hot_delivers_host_events_and_ticks` 回归；同步设计稿进展、lxui README、PROGRESS 380；边界：过渡状态编码与 Linc `run_window` 迁移仍待完成 | wangmingfa | `feat/lxui-hot-runtime` | 12-28 | 本提交 |
| 开发环境热重载 M2：`lx-dev-host` 真实窗口宿主 + `lx dev` 自动 lxui 热模块模式：macOS `build.rs` 静态编译 lxpf `platform.c` 链接 Cocoa/CoreText，新增 `platform.rs`/`window_host.rs`（`HotWindowHost` 窗口创建、高 DPI 帧缓冲送显、事件映射、`handoff` 保留窗口、`run_loop`/`retire`）与 CLI `--title/--width/--height/--smoke-ms`；`HotModule::frame` 与 `lxui_hot_frame_impl` 按物理位图尺寸修复 Retina 热帧；`dev.rs` 新增 `uses_lxui`/`build_dev_module`/`run_hot` 自动识别 lxui 并进入后台构建热模块 + 主线程窗口宿主事务切换（失败保留旧模块，热构建暂设 `LX_NO_FRONTEND_CACHE=1` 规避 Hot 派生 LX0308）；`main.rs` 让 `dev` 在真实主线程运行；同步 lxui README、设计稿进展、PROGRESS 378；验证窗口宿主冒烟、`lx dev` 启动/源码修改 `reloaded`/SIGINT `stopped`；边界：仅 macOS 窗口宿主、lxui 热事件/tick 未补齐、Linc `run_window` 迁移待完成 | wangmingfa | `feat/lxui-hot-runtime` | 12-28 | 本提交 |
| 开发环境热重载 M2/M3 衔接：lxui 统一运行时接管 lxpf 窗口事件循环与宿主钩子：lxui 增加 `lxpf` 依赖；`app_runtime.lx` 新增 `WindowConfig`/`HostEvent`/`EventOutcome`/`TickResult`、`App::on_host_event`/`on_tick`、`run_app_window` 与 `run_window_loop`（创建窗口、事件等待与标准化映射、resize/高 DPI 送帧、tick 主动退出、`run_app` 普通模式接管窗口而热启动只注册）；根快照与帧管线纳入 `scale` 并新增 `app_runtime_frame_scaled`；新增统一窗口冒烟回归 `app_runtime_window_runs_hooks_and_quits`；同步 lxui/lxpf README、设计稿进展、PROGRESS 376；边界：过渡状态、`lx-dev-host` 窗口宿主、`lx dev` 自动识别与 Linc 迁移仍待完成 | wangmingfa | `feat/lxui-hot-runtime` | 12-28 | 本提交 |
| 开发环境热重载 M2 续：HUD 状态入 lxui 根快照与统一运行时悬浮 HUD：`HudState` 派生 `Hot` 并改 `copy`；`app_runtime.lx` 的 `RuntimeSnapshot` 纳入 `hud`/`hud_enabled`，新增 `set_hud_enabled`/`hud_enabled`/`app_runtime_frame_at(width,height,now_ms)`，开启后在右上角叠加不挤压布局的 FPS 浮层并按 `time_ms` 采样；扩展热模块端到端测试验证 HUD 像素、FPS 状态入快照与恢复一致；同步 lxui README、设计稿进展、PROGRESS 375；边界：过渡状态编码、窗口事件循环、`lx dev` 自动识别与 Linc 迁移仍待完成 | wangmingfa | `feat/lxui-hot-runtime` | 12-28 | 本提交 |
| 开发环境热重载 M2 续：lxui 根快照纳入框架持久状态 + 依赖包 `lx::hot` 路径修复：`modnames.rs` 依赖包根回落补 `lx` 修复 `lx::hot::Type::assoc()` 关联调用改名（新增单测）；`Color`/`Theme`/`Appearance`/`ThemeRuntime` 派生 `Hot`（`ThemeRuntime` 改 `copy`）；`app_runtime.lx` 新增 `InputPersist` 与 `RuntimeSnapshot`，槽级快照/恢复纳入应用根字节 + `ThemeRuntime` + 逻辑尺寸 + 输入稳定子集，坏快照返回 3 保留旧状态；`lxui.rs` 夹具热模块端到端扩展验证主题/计数变化、指针事件入快照、恢复字节一致；同步 SPEC v1.38、lxui README、热重载设计稿进展、PROGRESS 373；边界：过渡/HUD 状态、窗口事件循环、`lx dev` 自动识别与 Linc 迁移仍待完成 | wangmingfa | `feat/lxui-hot-runtime` | 12-28 | 本提交 |
| 开发环境热重载 M2：lxui 内置热运行时与 `HotState` 根状态 ABI：`core/hot.lx` 新增 `HotState` trait，`#[derive(Hot)]` 同步生成 trait 实现，依赖包可 `use lx::hot::…`；`lx build --dev-module` 生成 `lx_hot_boot` + C 构造器初始化运行时（dlopen 安全）并自动收集依赖包 `[[ffi]]`；新增 `lxui/app_runtime.lx`（App/AppWrapper/RuntimeSlot/run_app/app_runtime_frame/统一帧管线/8 个 `lx_hot_*` ABI 导出）与 `lxui/ffi/hot_abi.c`；夹具热模块经 `lx-dev-host` 加载并 ctypes 验证 init/frame/save/restore/坏快照保留；新增 hot/lxui 回归；同步 SPEC v1.38、README、参考手册与设计稿进展；边界：框架持久状态快照、窗口事件循环、`lx dev` 自动识别与 Linc `run_window` 迁移待后续 | wangmingfa | `feat/lxui-hot-runtime` | 12-28 | `e9cdec2` |

| 开发环境热重载 M2：`#[derive(Hot)]` 自动快照编解码：`crates/lx/src/derive.rs` 新增 Hot 派生（非泛型具名 struct/enum 生成 `lx_hot_encode/lx_hot_decode/lx_hot_to_bytes/lx_hot_from_bytes`），支持 bool/整数/浮点/str/ResourceId/Option/Vec/Set/Map/嵌套 Hot 类型与枚举 unit/tuple/struct 变体（null/seq/object 载荷），按字段名兼容、缺失字段零值/空容器/None 补全，类型变化/载荷个数不匹配/未知变体报 HotError；同步 parser 提示、SPEC v1.36、README、refgen 模板/22.reference.md，扩展 hot_core 与 hot 双路径测试；`check-quick.sh hot` 全绿、三套件 12 例通过；边界：`lx dev` 热构建自动可达派生与描述符、lx-dev-host、共享库热模块、lxui 内置热运行时仍待后续 | wangmingfa | `feat/lx-hot-derive` | 12-28 | `d606aeb` |
| 开发环境热重载 M2 基础：`lx::hot` 快照编码层：新增 `core/hot.lx` 仅以 `lx::hot` 注入（新增保留根 `lx`/`HOT_SOURCE`，`module.rs` 两条展开路径与 prelude/LSP 同步，不暴露 `core::hot`）；小端 TLV `Encoder`/`Decoder`（bool/i64/u64/f32/f64/str/bytes/object/seq/set/map/enum/option/ref、按字段名读取/未知跳过/缺失 None）、`HotError`、`encode_snapshot`/`decode_snapshot`（`LXHOT001`+version）、`ResourceId`/`ResourceRegistry`；`codegen.rs` 运行时新增 `static inline` f32/f64 位模式 helper；新增 `tests/core/hot_core.lx` 与 `crates/lx/tests/hot.rs` 2 例覆盖复用/整段 core 路径；同步 SPEC v1.35 §6.23、README、`22.reference.md`（重生成）与 `CORE_HOT` 分层；`check-quick hot doc_core_subset lx_prelude_reuse` 全绿（17.6s）；边界：编译器类型描述符/自动编解码、`lx-dev-host`、共享库热模块/lxui 热运行时与 Linc `run_window` 迁移未开始 | wangmingfa | `feat/lx-hot-core` | 12-28 | `89f8aeb` |
| 开发环境热重载 M1：通用 `lx dev` supervisor：新增 `crates/lx/src/dev.rs`（`lx dev` 监视入口包与本地 path 依赖的源码/清单，防抖增量构建临时产物，构建失败保留旧进程，成功回收旧子进程组并重启，快速退出不循环重启，SIGINT/SIGTERM 清理并解除继承屏蔽掩码，日志含构建耗时/重启次数/PID）；`main.rs` 接入 `dev` 子命令与 USAGE；新增 `crates/lx/tests/dev_cli.rs` 4 例覆盖用法错误/重载与失败保留/快速退出/path 依赖与信号回收；同步 README、PROGRESS 363；`bash scripts/check-quick.sh dev_cli` 全绿（4 passed） | wangmingfa | `feat/lx-dev-hot-reload` | 12-28 | `9d8d504` |
| 拆出 `lxpf` / `lxui` / `linc` 三个独立仓库：按 `git filter-branch --subdirectory-filter` 各自保留历史，推送 `wangmingfa/lxpf`、`wangmingfa/lxui`、`wangmingfa/linc`（各带独立 `lx.toml`、`.gitignore` 与 `rust-tests/`）；`lxui` 接收 lxpf 的 `window_e2e` 示例并补直接 lxpf 依赖，`linc` 依赖锁定 git rev 与场景锁文件同步；主仓 `lxpf` 以 submodule 挂在 `packages/lxpf`（供 `lx-dev-host/build.rs` 与 `lx.sh` 的 `platform.c`），移走 `packages/lxui`、`packages/linc`；`collect_package_ffi` 改为沿依赖图递归收集（覆盖 git 依赖，按 canonical 路径去重）并补 `git_deps::git_dependency_ffi_is_collected`；CI checkout 开 `submodules: recursive`；教程 02/03/20/23/24、AGENTS 与看板同步新路径；原 `lxui.rs`/`linc.rs` 回归迁到各自仓库 `rust-tests/`（`LX_BIN` 指定编译器），依赖 `lx-dev-host` 的热模块 3 例留在主仓 `crates/lx/tests/lxui_hot.rs`（`LXUI_ROOT` 指向 lxui 源码树，未提供则跳过） | wangmingfa | `chore/split-packages` | 01-01 | `crates/lx/src/main.rs`、`crates/lx/tests/git_deps.rs`、`crates/lx/tests/lxui_hot.rs`、`.gitmodules`、`.github/workflows/ci.yml`、`docs/tutorial/*.md`、`AGENTS.md` |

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
