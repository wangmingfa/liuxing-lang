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
| Winc/UI 剩余边界收口（不含 Windows/Linux 平台实现）：Winc M6 PDF 复合字形/CFF/Type0 与软蒙版复杂 Form 已收口（第十四～二十一批）；lxui 其余 cpui 集成测试主题（文本输入/富文本/省略号/圆角裁剪已收口，Winc M7 终端鼠标/尺寸/插件沙箱已收口） | doubao-agent | `feat/winc-ui-remaining` | 12-23 | `packages/winc/`、`packages/lxui/`、`packages/lxpf/`、`crates/lx/tests/`、`docs/design/`、`PROGRESS.md` |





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
| P2 | Winc M7 剩余边界：Windows ConPTY 实机验证（代码已写，本机 macOS 未编译） | 中 | `packages/lxpf/ffi/platform.c` | 12-23 远端终端鼠标/尺寸与插件 OS 级沙箱（macOS sandbox-exec）已收口（`m7_mouse_check`/`m7_plugin_sandbox` 与 `winc.rs` 回归）；验收：Windows 上 ConPTY 跑通交互终端 |
| P3 | Winc M6 预览富渲染剩余边界：PDF Type3/TrueType/CFF（Type1C、OTTO、CID-keyed CIDFontType0、Type2 全套曲线与 hintmask、实数与定点数）、Type0/CIDFontType2、软蒙版（Alpha/Luminosity、嵌套 Form、/BC、/TR 线性与任意指数、遮罩内图像 XObject）均已落地；仅剩非 macOS OCR 与已知简化边界 | 小 | `packages/lxui/pdf.lx`、`packages/lxpf/ocr.lx` | 12-23 第十四～二十一批收口；验收：pdf_demo 新增 PDF 回归全绿 |
| P2 | lxpf 窗口事件模型剩余：macOS `wait_event`、`present_frame_rgba`、鼠标按下/抬起/拖动/移动、滚轮事件、`event_mouse_kind/button/x/y` + `event_scroll_delta` + 未取整 `event_scroll_dy/dx`/`event_scroll_precise`、`window_width/height` 实时查询 contentView bounds、键盘 UTF-8 `event_text` 与修饰键位图 `event_modifiers` + `EVENT_MODIFIER` 已落地，Winc `--window` 已支持侧栏/标签/编辑区鼠标操作、离散滚轮与触摸板精确滚动、系统剪贴板 C/X/V 桥接、resize 轮询、Shift/Ctrl/Alt/Cmd 快捷键与 UTF-8 文本输入；Winc 窗口渲染已接入 `lxui::damage` 帧缓存（`FrameState` + 上帧 Bitmap，`redrawn=false` 不送帧，首帧/尺寸/主题变化全量重绘）；已补独立窗口 resize 事件（`EVENT_RESIZE`，NSWindow delegate `windowDidResize:`，窗口可拖拽调整大小，Winc 改为事件驱动重排）与完整 IME 候选/提交（`EVENT_IME` + `event_ime_preedit/commit/cursor` + `ime_cancel`，macOS 动态 `LxpfContentView` 实现 `NSTextInputClient`，Winc 内联显示预编辑并提交落字/取消组合）；lxpf macOS 事件模型本轮剩余缺口清零 | 大 | `packages/lxpf/input.lx`、`packages/lxpf/window.lx`、`packages/lxpf/ffi/platform.c` | 12-22 Winc M2 第八批收尾：验收通过（C 探针模拟 setMarkedText/insertText、interaction_check 覆盖预编辑/提交/取消；真实窗口启动正常） |
| P2 | lxui 其余 cpui 集成测试主题缺口：IME 核心断言已移植；JPEG/WebP、rounded clip、form/field、字体继承、pointer DnD、transform 绘制、smooth scroll、popup/submenu、combobox/calendar/tree 状态机与控件级 paint/dispatch 路由（`control_route.lx`：候选/日历/树/自包含子菜单/工具提示覆盖层）、树虚拟化长列表裁剪与多选导航（§7.138）、分页状态机（§7.142）、手风琴状态机（§7.143）、单选/切换/多选组状态机（§7.144）、可调整分栏状态机（§7.145）、步骤条状态机（§7.146）、面包屑状态机（§7.147）、骨架屏状态机（§7.148）、抽屉状态机（§7.149）、文件对话框状态机（§7.150）、浮动面板状态机（§7.151）、头像与头像组状态机（§7.152）、描述列表状态机（§7.153）、侧边面板状态机（§7.154）、下拉菜单状态机（§7.155）、选择器状态机（§7.156）、粘性滚动状态机（§7.157）、模态焦点状态机（§7.158）、数字输入状态机（§7.159）、颜色选择器状态机（§7.160）、表格选择与列宽状态机（§7.161）、焦点归还与展开动画状态机（§7.162）、滚动条显隐与吸附状态机（§7.163）、文本光标闪烁与失焦按键状态机（§7.164）、控件局部状态存储（§7.165）、应用请求状态机（§7.166）、嵌套弹层与焦点隔离状态机（§7.167）、数值控件奇范围与大整数状态机（§7.168）、行高统一与线宽缩放状态机（§7.169）、内置文本与语言标签状态机（§7.170）、控件变体状态机（§7.171）、动作与键位映射状态机（§7.172）、自定义控件与绘制区状态机（§7.173）、控件集成状态机（§7.174）、基础控件集成状态机（§7.175）、帧流程与交互状态机（§7.176）、窗口与标题栏状态机（§7.177）、交互与滚动状态机（§7.178）、API 与文本布局状态机（§7.179）、增量重绘与并行光栅状态机（§7.180）已完成；cpui 集成测试主题已全部移植，剩余真实渲染器接入等更细主题（按需盘点） | 大 | `packages/lxui/*.lx`、`crates/lx/tests/lxui.rs` | 12-22 阶段 8 测试移植第一批盘点；验收：按主题分批移植，每批把可跑通断言落为示例/回归并把剩余缺口拆行回写 |
| P2 | lxpf Linux/Windows 平台实现（GTK/Cairo 与 Win32/DirectWrite）：`packages/lxpf/ffi/platform.c` 非 `__APPLE__` 分支目前为 stub，需补齐窗口/事件/剪贴板/字体度量与光栅化等平台实现（本机仅 macOS，标记待办不做） | 大 | `packages/lxpf/ffi/platform.c`、`packages/lxpf/*.lx`、`packages/lxpf/lx.toml` | 12-22 用户指示：非 macOS 平台实现标记为待办任务、本机不做；验收：Linux/Windows 上 `lxpf` 平台 API 与 macOS 行为一致、对应测试通过 |
| P3 | 网络剩余缺口（L2 async socket、取消联动与 `quiesce`、异步 DNS resolver、`AsyncTcpListener`、`core::http_async`、事件驱动 poller、TLS 客户端/服务端与 mTLS 阶段 1、HTTP/2 多路复用与连接池、HTTP/1.1 keep-alive 与连接池、socket 选项、UDP `UdpSocket`/`AsyncUdpSocket`、Unix domain socket `UnixStream`/`UnixListener`/`AsyncUnixStream`/`AsyncUnixListener`、Unix `SOCK_DGRAM` `UnixDatagram`/`AsyncUnixDatagram`、TLS over Unix socket、HTTP over Unix socket 与 HTTP/2 over Unix socket、Unix 抽象命名空间（Linux `@name`）、Unix socket 凭据（`peer_credentials` + Linux 同步/异步 `SCM_CREDENTIALS`）均已落地，见已完成）：Windows AF_UNIX | 中 | `core/net.lx`、`core/http_async.lx`、`crates/lx/src/codegen.rs`、`docs/design/流星语言系统接口分层设计-v2.md`、`docs/design/流星语言TLS服务端与mTLS设计-v1.md`、`docs/design/流星语言网络UDP与UnixSocket设计-v1.md`、`docs/design/流星语言UDP组播广播设计-v1.md` | 12-21 TLS 服务端/mTLS 阶段 1、阶段 2a（ALPN/对端信息）、HTTPS 服务端阶段 2b（`core::http_server`）、UDP 组播/广播与 Unix 抽象命名空间已归档；验收沿用设计 v2 §6.2/§6.3、TLS 设计 v1 与 UDP/Unix 设计 v1 剩余边界 |
| P3 | FFI v1 剩余边界：`Ptr` 解引用/算术/下标已拍板维持禁止（方案 C：C 适配层访问器，不引入 `unsafe`，`LX0326`/`LX0327` 不变）、`Vec<T>`、切片 `&[T]`/`&mut [T]` 借用映射与 C 返回 `Vec<T>` 已落地（阶段 8/9/10；返回按值视图结构体并深拷贝，形参/返回元素均限标量/Ptr/纯标量 struct；深层嵌套与 struct 非 `Ptr` 字段仍 `LX0321`；切片返回与 `Map`/`Set` 映射已拍板不放开，见 §3）、C 返回函数指针的返回位置 `fn mut(...)` 与 C 返回函数指针经 `ffi_cb_keep` 长期保活为 `FfiCallback` 句柄已落地（阶段 11，无需单独裸指针包装 API）；`blocking fn` 作 C 回调与 `ffi_cb_keep` 保活已落地（阶段 12）；回调与 C 返回函数指针的返回位置支持 `Ptr<T>` 已落地（阶段 13）；C 变参额外实参 `Ptr<T>`/`str`/`&str` 已落地（阶段 14，字符串按临时 NUL 拷贝调用后释放，结构体/容器/函数指针仍 LX0331）；纯标量 struct 字段包含 `Ptr<T>` 已落地（阶段 15）；`async fn` 作 C 回调与保活已落地（阶段 16，适配器同步驱动 Future 至完成）；闭包长期保活池固定 64 槽，已支持 `ffi_cb_userdata` userdata 令牌透传（阶段 7）（释放后 C 侧不得再调用旧指针） | 中大 | `crates/lx/src/sema.rs`、`codegen.rs`、`docs/design/流星语言FFI阶段23设计-v1.md` | 12-16 阶段 19 归档改写剩余缺口：阶段 0–20 已落地（阶段 6 保活池、阶段 7 userdata 令牌、阶段 8 `Vec<T>` borrow、阶段 9 切片 borrow 展开指针 + len 并 GC 保活缓冲、阶段 10 C 返回 `Vec<T>` 视图深拷贝、阶段 11 C 返回 `fn mut` 与 C 函数指针经 `ffi_cb_keep` 保活、阶段 12 `blocking fn` 作 C 回调与保活、阶段 13 回调/C 函数指针返回 `Ptr<T>`、阶段 14 变参额外实参 `Ptr`/`str`（阶段 18 放开纯标量 struct、阶段 19 放开函数指针）、阶段 15 struct `Ptr` 字段、阶段 16 async 回调、阶段 17 容器元素 `str` 与一层嵌套 `Vec<U>`、阶段 18 变参纯标量 struct、阶段 19 变参函数指针、阶段 20 嵌套回调形参、阶段 21 回调容器形参 `Vec<T>`/`&[T]`、阶段 22 回调/C 函数指针返回 `str`、阶段 23 嵌套纯标量 struct 字段，见已完成表）；直接传给 extern 的闭包仍走静态槽限同步调用，长期保存用保活池；`Map`/`Set` 映射与切片返回已于 12-18 拍板不放开（见剩余边界稿 §3），不再排期；剩余缺口/影响/绕行集中清单见 `docs/design/流星语言FFI剩余边界-v1.md` |
| P3（最低） | 包管理：中心化 registry（crates.io 式远程仓库：包发布、版本解析与下载缓存） | 大 | `crates/lx/src/manifest.rs`、`semver.rs`、`lockfile.rs`、`newpkg.rs` | 12-18 拆分新增，优先级最低（远期，本期不做）；等 git 仓库依赖落地后再议；设计先行：仓库协议、发布流程、semver 版本求解、校验与离线缓存 |
| P3 | GC 无分代、无压缩/移动、无真正 safepoint，根是词法作用域式（教程 18.runtime.md:65、DESIGN §13–20） | 大 | `crates/lx/src/codegen.rs`（内嵌 runtime）、`docs/design/DESIGN.md` | 12-13 全局差距盘点新增；当前自适应阈值已缓解存活堆大的场景，先确认是否真需要，别为「完整」二字过度设计；要动先出设计稿 |
| P3 | 属性测试（QuickCheck）：`check(prop, count, seed)` 自动生成输入、`report` 找反例，需 `Arbitrary`/`Shrink`/`Debug` 生成器体系 | 大 | `core/`（新 `quickcheck` 模块）、`sema.rs`/`codegen.rs` | 12-13 MoonBit 测试机制对比新增；设计先行，生成器 + 收缩 + 反例报告 |
| P2 | DSL `ui` 剩余边界：空 `ui`/配置 xml 片段已支持上下文推断 `Vec<T>`（12-24，`fbca07d`，无上下文 sema 报 `LX0252`）；混合根/返回类型不一致已由 sema 报 `LX0211`（实测确认）；仅剩 Fn/Ctor 目标属性 spread 不支持（设计稿 §11.1 明确：语言层无字段反射，暂报 `LX0365`，非本机小改项） | 中 | `crates/lx/src/dsl.rs`、`docs/design/流星语言DSL设计-v1.md` | 12-24 核对：剩余仅 Fn/Ctor spread，属设计拍板项 |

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

| 任务 | owner | 分支 | 完成 | 提交 |
| --- | --- | --- | --- | --- |
| DSL 空片段上下文推断（`ui` 与配置 xml fragment 空片段展开为无标注 `Vec::new()`，上下文推断 `Vec<T>`，无上下文 sema 报 `LX0252`；Fn/Ctor spread 仍按设计不支持） | wangmingfa | `feat/dsl-empty-fragment` | 12-24 | `fbca07d` |
| Rust vs Lx benchmark 对比（Rust 同名 12 项基准 + 同协议校准/采样/统计 + 根目录 `bench-compare.sh` 并排表格与快/慢百分比 + PROGRESS 243） | doubao-agent | `feat/bench-compare` | 12-24 | `7a30eda` |
| `winc_lsp_cli_connects_editor_and_shows_diagnostics` 并行门禁抖动（LspWait 轮询到诊断出现并放宽等待预算） | wangmingfa | `fix/winc-lsp-wait` | 12-24 | `981eb8c` |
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
