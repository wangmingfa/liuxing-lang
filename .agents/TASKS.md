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
| P3 | lxui 富文本样式剩余边界：斜体仍为点阵切变近似（无独立斜体字形）；指针光标形状（link 手形/文本 I-beam）未做；hover/pressed 渐入动画未做；禁用态富文本链接不可达未做（lxui 暂无控件级 disabled 语义） | 小 | `packages/lxui/paint.lx`、`packages/lxui/dispatch.lx`、`crates/lx/tests/lxui.rs` | 12-23 §7.131 边界回写；验收：按 cpui rich_text.rs 补斜体字形/光标形状/禁用态断言 |
| P2 | Winc M7 剩余边界：Windows ConPTY 实机验证（代码已写，本机 macOS 未编译） | 中 | `packages/lxpf/ffi/platform.c` | 12-23 远端终端鼠标/尺寸与插件 OS 级沙箱（macOS sandbox-exec）已收口（`m7_mouse_check`/`m7_plugin_sandbox` 与 `winc.rs` 回归）；验收：Windows 上 ConPTY 跑通交互终端 |
| P3 | Winc M6 预览富渲染剩余边界：PDF Type3/TrueType/CFF（Type1C、OTTO、CID-keyed CIDFontType0、Type2 全套曲线与 hintmask、实数与定点数）、Type0/CIDFontType2、软蒙版（Alpha/Luminosity、嵌套 Form、/BC、/TR 线性与任意指数、遮罩内图像 XObject）均已落地；仅剩非 macOS OCR 与已知简化边界 | 小 | `packages/lxui/pdf.lx`、`packages/lxpf/ocr.lx` | 12-23 第十四～二十一批收口；验收：pdf_demo 新增 PDF 回归全绿 |
| P3 | lxui 截断省略号边界剩余：挤压按码点类别表判定而非墨迹轮廓测量（`font.lx::punct_blank`）；省略号仍按全角占位块绘制（未做窄省略号）；未做 kerning 与逐字形 RTL 镜像；`paint_text_selection` 选区高亮在 RTL/挤压下仍按线性偏移近似 | 小 | `packages/lxui/font.lx`、`packages/lxui/textlayout.lx`、`packages/lxui/paint.lx`、`crates/lx/tests/lxui.rs` | 12-22 截断省略号边界批次边界（§7.91）；验收：按 cpui `squeeze.rs` 墨迹轮廓挤压与窄省略号宽度可断言 |
| P2 | lxpf 窗口事件模型剩余：macOS `wait_event`、`present_frame_rgba`、鼠标按下/抬起/拖动/移动、滚轮事件、`event_mouse_kind/button/x/y` + `event_scroll_delta` + 未取整 `event_scroll_dy/dx`/`event_scroll_precise`、`window_width/height` 实时查询 contentView bounds、键盘 UTF-8 `event_text` 与修饰键位图 `event_modifiers` + `EVENT_MODIFIER` 已落地，Winc `--window` 已支持侧栏/标签/编辑区鼠标操作、离散滚轮与触摸板精确滚动、系统剪贴板 C/X/V 桥接、resize 轮询、Shift/Ctrl/Alt/Cmd 快捷键与 UTF-8 文本输入；Winc 窗口渲染已接入 `lxui::damage` 帧缓存（`FrameState` + 上帧 Bitmap，`redrawn=false` 不送帧，首帧/尺寸/主题变化全量重绘）；已补独立窗口 resize 事件（`EVENT_RESIZE`，NSWindow delegate `windowDidResize:`，窗口可拖拽调整大小，Winc 改为事件驱动重排）与完整 IME 候选/提交（`EVENT_IME` + `event_ime_preedit/commit/cursor` + `ime_cancel`，macOS 动态 `LxpfContentView` 实现 `NSTextInputClient`，Winc 内联显示预编辑并提交落字/取消组合）；lxpf macOS 事件模型本轮剩余缺口清零 | 大 | `packages/lxpf/input.lx`、`packages/lxpf/window.lx`、`packages/lxpf/ffi/platform.c` | 12-22 Winc M2 第八批收尾：验收通过（C 探针模拟 setMarkedText/insertText、interaction_check 覆盖预编辑/提交/取消；真实窗口启动正常） |
| P2 | lxui 其余 cpui 集成测试主题缺口：IME 核心断言已移植（自绘 `.ime()` 预编辑/提交/裁剪锚点/焦点隔离）；JPEG/WebP、rounded clip、form/field、字体继承、pointer DnD、transform 绘制、smooth scroll、popup/submenu 与 combobox/calendar/tree 状态机已移植；剩余控件状态机接入 paint/dispatch 与更细的 cpui 主题 | 大 | `packages/lxui/*.lx`、`crates/lx/tests/lxui.rs` | 12-22 阶段 8 测试移植第一批盘点；验收：按主题分批移植，每批把可跑通断言落为示例/回归并把剩余缺口拆行回写 |
| P3 | lxui 文本输入剩余缺口：IME 预编辑/提交、undo/redo、软折行下 Home/End、`max_rows` 自动增高、多行滚轮滚动与光标跟随纵向滚动 | 中 | `packages/lxui/dispatch.lx`、`packages/lxui/paint.lx`、`packages/lxui/event.lx` | 12-22 §7.95 边界回写；验收：按 cpui `editing.rs` 对应断言补示例与回归 |
| P2 | lxpf Linux/Windows 平台实现（GTK/Cairo 与 Win32/DirectWrite）：`packages/lxpf/ffi/platform.c` 非 `__APPLE__` 分支目前为 stub，需补齐窗口/事件/剪贴板/字体度量与光栅化等平台实现（本机仅 macOS，标记待办不做） | 大 | `packages/lxpf/ffi/platform.c`、`packages/lxpf/*.lx`、`packages/lxpf/lx.toml` | 12-22 用户指示：非 macOS 平台实现标记为待办任务、本机不做；验收：Linux/Windows 上 `lxpf` 平台 API 与 macOS 行为一致、对应测试通过 |
| P3 | 网络剩余缺口（L2 async socket、取消联动与 `quiesce`、异步 DNS resolver、`AsyncTcpListener`、`core::http_async`、事件驱动 poller、TLS 客户端/服务端与 mTLS 阶段 1、HTTP/2 多路复用与连接池、HTTP/1.1 keep-alive 与连接池、socket 选项、UDP `UdpSocket`/`AsyncUdpSocket`、Unix domain socket `UnixStream`/`UnixListener`/`AsyncUnixStream`/`AsyncUnixListener`、Unix `SOCK_DGRAM` `UnixDatagram`/`AsyncUnixDatagram`、TLS over Unix socket、HTTP over Unix socket 与 HTTP/2 over Unix socket、Unix 抽象命名空间（Linux `@name`）、Unix socket 凭据（`peer_credentials` + Linux 同步/异步 `SCM_CREDENTIALS`）均已落地，见已完成）：Windows AF_UNIX | 中 | `core/net.lx`、`core/http_async.lx`、`crates/lx/src/codegen.rs`、`docs/design/流星语言系统接口分层设计-v2.md`、`docs/design/流星语言TLS服务端与mTLS设计-v1.md`、`docs/design/流星语言网络UDP与UnixSocket设计-v1.md`、`docs/design/流星语言UDP组播广播设计-v1.md` | 12-21 TLS 服务端/mTLS 阶段 1、阶段 2a（ALPN/对端信息）、HTTPS 服务端阶段 2b（`core::http_server`）、UDP 组播/广播与 Unix 抽象命名空间已归档；验收沿用设计 v2 §6.2/§6.3、TLS 设计 v1 与 UDP/Unix 设计 v1 剩余边界 |
| P3 | FFI v1 剩余边界：`Ptr` 解引用/算术/下标已拍板维持禁止（方案 C：C 适配层访问器，不引入 `unsafe`，`LX0326`/`LX0327` 不变）、`Vec<T>`、切片 `&[T]`/`&mut [T]` 借用映射与 C 返回 `Vec<T>` 已落地（阶段 8/9/10；返回按值视图结构体并深拷贝，形参/返回元素均限标量/Ptr/纯标量 struct；深层嵌套与 struct 非 `Ptr` 字段仍 `LX0321`；切片返回与 `Map`/`Set` 映射已拍板不放开，见 §3）、C 返回函数指针的返回位置 `fn mut(...)` 与 C 返回函数指针经 `ffi_cb_keep` 长期保活为 `FfiCallback` 句柄已落地（阶段 11，无需单独裸指针包装 API）；`blocking fn` 作 C 回调与 `ffi_cb_keep` 保活已落地（阶段 12）；回调与 C 返回函数指针的返回位置支持 `Ptr<T>` 已落地（阶段 13）；C 变参额外实参 `Ptr<T>`/`str`/`&str` 已落地（阶段 14，字符串按临时 NUL 拷贝调用后释放，结构体/容器/函数指针仍 LX0331）；纯标量 struct 字段包含 `Ptr<T>` 已落地（阶段 15）；`async fn` 作 C 回调与保活已落地（阶段 16，适配器同步驱动 Future 至完成）；闭包长期保活池固定 64 槽，已支持 `ffi_cb_userdata` userdata 令牌透传（阶段 7）（释放后 C 侧不得再调用旧指针） | 中大 | `crates/lx/src/sema.rs`、`codegen.rs`、`docs/design/流星语言FFI阶段23设计-v1.md` | 12-16 阶段 19 归档改写剩余缺口：阶段 0–20 已落地（阶段 6 保活池、阶段 7 userdata 令牌、阶段 8 `Vec<T>` borrow、阶段 9 切片 borrow 展开指针 + len 并 GC 保活缓冲、阶段 10 C 返回 `Vec<T>` 视图深拷贝、阶段 11 C 返回 `fn mut` 与 C 函数指针经 `ffi_cb_keep` 保活、阶段 12 `blocking fn` 作 C 回调与保活、阶段 13 回调/C 函数指针返回 `Ptr<T>`、阶段 14 变参额外实参 `Ptr`/`str`（阶段 18 放开纯标量 struct、阶段 19 放开函数指针）、阶段 15 struct `Ptr` 字段、阶段 16 async 回调、阶段 17 容器元素 `str` 与一层嵌套 `Vec<U>`、阶段 18 变参纯标量 struct、阶段 19 变参函数指针、阶段 20 嵌套回调形参、阶段 21 回调容器形参 `Vec<T>`/`&[T]`、阶段 22 回调/C 函数指针返回 `str`、阶段 23 嵌套纯标量 struct 字段，见已完成表）；直接传给 extern 的闭包仍走静态槽限同步调用，长期保存用保活池；`Map`/`Set` 映射与切片返回已于 12-18 拍板不放开（见剩余边界稿 §3），不再排期；剩余缺口/影响/绕行集中清单见 `docs/design/流星语言FFI剩余边界-v1.md` |
| P3（最低） | 包管理：中心化 registry（crates.io 式远程仓库：包发布、版本解析与下载缓存） | 大 | `crates/lx/src/manifest.rs`、`semver.rs`、`lockfile.rs`、`newpkg.rs` | 12-18 拆分新增，优先级最低（远期，本期不做）；等 git 仓库依赖落地后再议；设计先行：仓库协议、发布流程、semver 版本求解、校验与离线缓存 |
| P3 | GC 无分代、无压缩/移动、无真正 safepoint，根是词法作用域式（教程 18.runtime.md:65、DESIGN §13–20） | 大 | `crates/lx/src/codegen.rs`（内嵌 runtime）、`docs/design/DESIGN.md` | 12-13 全局差距盘点新增；当前自适应阈值已缓解存活堆大的场景，先确认是否真需要，别为「完整」二字过度设计；要动先出设计稿 |
| P3 | 属性测试（QuickCheck）：`check(prop, count, seed)` 自动生成输入、`report` 找反例，需 `Arbitrary`/`Shrink`/`Debug` 生成器体系 | 大 | `core/`（新 `quickcheck` 模块）、`sema.rs`/`codegen.rs` | 12-13 MoonBit 测试机制对比新增；设计先行，生成器 + 收缩 + 反例报告 |
| P2 | DSL `ui` 剩余边界（阶段 2 扩展形态与 `LX0346`–`LX0352` 专属码已落地）：P14=B struct 字段默认值已落地（12-20，见 PROGRESS 56、设计稿 §10）；剩余 Fn/Ctor 目标属性 spread 不支持；空 `ui` 片段仍报 `LX0365`、混合根/返回类型不一致交 sema `LX0211`；验收锚点见 `docs/design/流星语言DSL设计-v1.md` §11.1/§11.4 | 中 | `crates/lx/src/dsl.rs`、`crates/lx/src/sema.rs`、`docs/design/流星语言DSL设计-v1.md`、`docs/tutorial/05.strings.md`、`docs/tutorial/21.appendix.md` | 12-22 核对：P14=B 已落地，待认领池只保留 Fn/Ctor spread、空 `ui` 片段 `LX0365`、混合根/返回类型 `LX0211`；认领前先 grep `convert_struct`/`spread` |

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
| lxui 富文本样式剩余（逐片段链接/标签 hover/pressed/焦点环、点击/中键/Enter/Space/无障碍 Click 激活、`rich_span_at` 命中、Tab 焦点序列含 link/tag）（§7.131） | wangmingfa | `feat/lxui-rich-text-style-rest` | 12-23 | `6047b58` |
| Winc M6 预览富渲染与 M7 剩余边界收口：SVG `<use>/<text>/clipPath/mask` 与图层滤镜、PDF Type3 嵌入字形轮廓/ExtGState 软蒙版、macOS Vision OCR、Office 多页分页/注册字形、WebP 全 VP8L 动画逐帧合成、lxui painter 自绘终端、Vim Visual Block/宏、远端 SFTP 文件监视、临时 sshd 真实 OpenSSH 端到端、Windows ConPTY 实现（待实机验证）；README/设计稿/PROGRESS 159/看板同步 | doubao-agent | `feat/winc-m6-m7-boundaries` | 12-23 | `62c9305` |
| Winc 全屏下交通灯按钮点击修复：`lxpf_route_window_chrome_event` 对非主窗口（全屏 `NSToolbarFullScreenWindow` 覆盖窗口）鼠标按键/拖拽事件统一交 `NSApp sendEvent:`，主窗口仍按内容视图命中分流；harness 验证全屏绿色退出、红色关闭成功，窗口化按钮回归通过；设计稿 §13、lxpf README、PROGRESS 157 同步 | doubao-agent | `fix/winc-fullscreen-buttons` | 12-23 | `bb836d2` |
| Winc 全屏切换卡顿修复：lxui `Bitmap::new` 改 RawBuf 连续清零、不透明矩形 `fill_solid_rect` 快路径、`fill_rect` 满覆盖内部块直写与亚像素边界保留、`clear`/`fill_solid_rect` 循环展开、`composite` 连续索引与整像素直拷；lxpf 注册全屏过渡 delegate，过渡期间忽略窗口 resize 并在结束后投递一次 `EVENT_RESIZE`；无头 2x 全屏渲染 5916ms→约 320ms；设计稿 §12/§7.103、lxpf README、PROGRESS 156 同步 | doubao-agent | `fix/winc-fullscreen-delay` | 12-23 | `5bbfbed` |
| Winc GUI 可用性修复：macOS 窗口补可关闭/可最小化并支持关闭退出、激活顺序；lxui `glyph_pixel` 位序修复字形水平镜像；Winc 暗色文本显式主题色、ASCII 标记；Widget `w_fill`/`h_fill`/`overflow_hidden` 与滚动容器布局修复（侧栏文件树/状态栏恢复）；设计稿/PROGRESS/看板同步 | doubao-agent | `feat/winc-ui-readable` | 12-23 | `8aecba3` |
| Winc 窗口交通灯/标题栏点击修复：按内容区命中分流鼠标事件给 `NSApp sendEvent:`（关闭/最小化/全屏/拖动），`finishLaunching` 前设置进程名使顶栏显示 Winc，激活兼容 macOS 14+；设计稿 §11/README/PROGRESS 155 同步 | doubao-agent | `fix/winc-titlebar-buttons` | 12-23 | `d4bb7eb` |
| Winc 高 DPI 清晰度与 macOS 原生顶栏菜单：lxpf `window_scale`/`contentsScale`/backing 变化重绘、NSMenu builder 与 `EVENT_MENU`、Winc CoreText 等宽字形注册与原生菜单动作派发；设计稿/README/PROGRESS/看板同步 | doubao-agent | `fix/winc-hidpi-menu` | 12-23 | `e919896` |
| Winc 默认 GUI 模式：`main.lx` 默认 `app::run_window`，新增 `--headless` 切换无头摘要/快照、保留 `--window` 兼容；`winc.rs` CLI 回归补 `--headless`；README 补完整使用命令与参数表；设计稿/PROGRESS 152 同步 | doubao-agent | `feat/winc-gui-default` | 12-23 | 616d691 |
| Winc M7-1b：`packages/winc/terminal.lx` 纯 lx 终端模型与增量 VT 解析器（网格/宽字符/回滚/选区/主备屏/颜色与 SGR/CSI/OSC/跨块序列）；`model_check` 新增 8 组录制字节流快照回归；README/设计稿/PROGRESS/看板同步 | doubao-agent | `feat/winc-m7-1b` | 12-23 | 955069c |
| Winc M7-1c～M7-4c：终端面板（真实 PTY/键盘/IME/滚动/resize）、Vim 模式（模态引擎/文本对象/寄存器/搜索/命令行）、插件协议（manifest/JSON-RPC/宿主 API/命令面板合并/示例插件）、SSH remote（SFTP v3/WorkspaceBackend/远端终端与 LSP/断线重连/fake ssh 示例）；`winc.rs` 新增 4 条 M7 CLI 回归；设计稿/README/PROGRESS 158/看板同步 | doubao-agent | `feat/winc-m7-remaining` | 12-23 | `a89a6cb` |
| Winc M7-1a：`lxpf::pty` POSIX PTY FFI（openpty/fork/setsid/控制终端、argv 直启、非阻塞读写、resize+SIGWINCH、终止/回收）+ `process` `proc_spawn_argv` 直启；`platform_demo`/`platform_ffi.rs` 回归；lxpf README、Winc M7 设计稿实施进展、PROGRESS 150 同步 | doubao-agent | `feat/winc-m7-1a` | 12-23 | `bdaf570` |
| Winc M7 设计稿：`docs/design/流星语言WincM7设计-v1.md`（PTY 终端、SSH remote、Vim 模式、插件协议方案比较/推荐、M7-1a→M7-4c 分阶段验收、缺口与风险）；同步 Winc 设计稿 M7 指引、Winc README、PROGRESS 149；归档 M6 看板并修复待认领/已完成表结构 | doubao-agent | `docs/winc-m7-design` | 12-23 | `ad55254` |
| 复刻 Winc 桌面编辑器 M1–M6（无头切片 → 交互编辑器壳 → 命令/搜索/主题/键位/文件监视 → LSP → Git → 预览含七批富预览）：M1–M6 计划项与富预览批次全部落地，设计稿/README/PROGRESS/看板同步；剩余富预览边界与 M7 见待认领 | doubao-agent | `feat/winc-replica` | 12-23 | `42c4bcb` |
| Winc M3 第一批：快速打开（工作区文件遍历 + ASCII 大小写无关子序列模糊排序）与命令面板（9 个命令，Cmd/Ctrl+P / Cmd/Ctrl+Shift+P）；`palette.lx` 数据层、`Editor` 浮层状态/过滤/选择/执行、`view.lx` 居中浮层面板与 damage、`app.lx` 点击关闭、`main.lx --keys QuickOpen/CommandPalette`、`interaction_check` 断言；设计稿/README/PROGRESS 124 同步 | doubao-agent | `feat/winc-replica` | 2026-12-22 | `47f9b4e` |
| GC 修复：`Vec::push` 扩容前将按值元素登记为 GC 根（`lx_gc_push(&x)` + `lx_gc_pop_to`，不动 `keepbuf`），修复 `v.push(temp)` 扩容触发 GC 时临时字符串/Widget 被回收；回归 `globals.rs::vec_push_roots_temporary_value_across_gc`；PROGRESS 126 | doubao-agent | `feat/winc-replica` | 2026-12-22 | `75a7486` |
| Winc M3 第二批：项目搜索（`Cmd/Ctrl+Shift+F`）——`search.lx` 的 `ProjectHit`/`search_text`/`search_files`/`search_workspace`（码点列、行预览、命中截断），`palette.lx` 命令注册表扩到 10 个，`Editor` 浮层状态 `search_hits`/`open_project_search`/回车打开并选中命中，`view.lx` 标题兼容，`main.lx --keys ProjectSearch`，`interaction_check` 断言；设计稿/README/PROGRESS 127 同步 | doubao-agent | `feat/winc-replica` | 2026-12-22 | `3b9c853` |
| Winc M3 第三批：项目替换（`Cmd/Ctrl+Shift+H`）——`search.lx` 的 `replace_all_text`/`replace_in_file`，`palette.lx` 命令注册表扩到 11 个，`Editor` 的 `replace_text`/`replace_field`/`palette_toggle_field`/`replace_project_all`（dirty 标签跳过、干净标签重载），`Document.reload_from_disk`，`view.lx` 双输入行，`main.lx --keys ProjectReplace`，`interaction_check` 断言；设计稿/README/PROGRESS 128 同步 | doubao-agent | `feat/winc-replica` | 2026-12-22 | `73f77ff` |
| Winc M3 第四批：搜索/替换选项——`search.lx` 新增 `SearchOptions` 与 `*_opts` 系列（大小写/整词/正则子集），`Editor` 新增 `search_case_sensitive`/`search_whole_word`/`search_regex` 与 `toggle_*`，`keymap.lx` 接入 Alt+C/W/R，`view.lx` 选项行，`interaction_check` 匹配/回溯/替换/面板切换断言；设计稿/README/PROGRESS 129 同步 | doubao-agent | `feat/winc-replica` | 2026-12-22 | `72dd238` |
| Winc M3 第五批：主题与配置——新增 `theme.lx`（dark/light/contrast 主题与归一化/标签/循环）与 `config.lx`（`.winc/config.json` 的 theme/show_sidebar 解析、错误回退与路径），`Editor` 新增 `theme_name`/`apply_config`/`set_theme`/`cycle_theme`，`palette.lx` 命令扩到 14 个、`Cmd/Ctrl+Alt+T` 循环主题，`view.lx` 跟随主题渲染并修复隐藏侧栏的几何/命中，`main.lx` 新增 `--theme`/`--config`/主题 keys 与 `theme=`/`sidebar=` 摘要；`interaction_check` 与 `winc.rs` 回归，设计稿/README/PROGRESS 130 同步 | doubao-agent | `feat/winc-replica` | 2026-12-22 | `49e22e6` |
| Winc M3 第六批：键位表——新增 `keys.lx`（`KeyChord`/`KeyBinding`/`Keymap`、23 个 action、默认绑定含 `Cmd/Ctrl+Shift+T` 重开、`parse_chord`/`chord_label`/`chord_text`/`find_action`/`action_hint`、`apply_keymap_overrides` 改绑/解绑/冲突校验），`config.lx` 新增 `keymap` 字段，`editor.lx` 按表分发并由 `action_hint` 提供动态提示，`view.lx` 命令面板提示跟随改绑，`keymap.lx` 新增 `clipboard_action_for` 且 `app.lx` 接入使剪贴板桥接跟随改绑；`interaction_check` 与 `winc.rs` 回归，设计稿/README/PROGRESS 131 同步 | doubao-agent | `feat/winc-replica` | 2026-12-22 | `efef587` |
| Winc M3 第七批：文件监视——新增 `lxpf::watch`（`file_mtime_ns`/`file_size`，`platform.c` 跨平台 stat：macOS/Linux 纳秒、Windows `_stat64`、缺失 -1）与 `watcher.lx`（`WATCH_INTERVAL_MS=500`、`FileStamp`/`Watcher`、`tree_signature`、`file_stamp`/`remember_doc`/`reset_watcher`），`Editor` 新增 `watcher`/`init_watcher`/`poll_watch`（树变化刷新侧栏、干净文档自动重载、脏文档保留并提示 External change、删除提示 Deleted on disk、内容一致只更新快照），`app.lx` 在 `EVENT_NONE` 按 500ms 节流轮询并仅在变化时 damage 重绘送帧，`main.lx` 加载后初始化基线；`interaction_check` 与 `platform_demo`/`platform_ffi.rs` 回归，设计稿/README/PROGRESS 132 同步 | doubao-agent | `feat/winc-replica` | 2026-12-22 | `92d40ca` |
| Winc M4 第一批：LSP 协议层与 stdio 传输基础——`lxpf::process`（POSIX `/bin/sh -c` 双向管道子进程，Windows stub；`lxpf_proc_*` FFI，lx 侧 `proc_terminate` 避开内建 `proc_kill`）与 `packages/winc/lsp.lx`（`Content-Length` 帧缓存、JSON-RPC 构造/读取/取消、URI 编解码、UTF-16 坐标换算、initialize 能力协商、文档同步通知、诊断/补全/悬浮/跳转/重命名/格式化/代码动作解析、`LspClient` 阻塞初始化与关闭）；`interaction_check` 协议与 `cat`/预写响应握手断言，`platform_demo`/`platform_ffi.rs` process 断言；设计稿/README/PROGRESS 133 同步 | doubao-agent | `feat/winc-replica` | 2026-12-22 | `fcee4ad` |
| Winc M4 第二批：LSP 编辑器接入与 UI——`Editor` 的会话/文档快照/在途请求状态，`lsp_start`/`lsp_stop`/`lsp_sync_documents`/`lsp_tick`/`lsp_wait_for_pending`/`lsp_pump`/`lsp_cancel_pending`，补全/悬浮/跳转/重命名/格式化/代码动作异步请求与 `TextEdit`/`WorkspaceEdit` 应用，`Document.set_text`，`config.lx` 的 `lsp` 字段与 `main.lx --lsp`/`Lsp*` keys/摘要，`app.lx` 每轮驱动与退出关闭，`view.lx` 诊断 gutter/状态栏与补全/悬浮 `ui` DSL 浮层；`fake_lsp_server.py` 驱动 `interaction_check` 与 `winc.rs` 回归；设计稿/README/PROGRESS 134 同步 | doubao-agent | `feat/winc-replica` | 2026-12-22 | `c0f669f` |
| Winc M4 第三批：LSP 用户交互入口——`keys.lx` 7 个 LSP action 与默认快捷键（`Alt+Space`/`Alt+H`/`Alt+D`/`Alt+N`/`Alt+Shift+F`/`Alt+.`/`Alt+\`）、`palette.lx` 7 个 LSP 命令（命令面板共 21 个）、`Editor.dispatch_action` LSP 分发、`PALETTE_RENAME` 重命名输入浮层（空名校验/Enter 提交/Esc 取消）、补全浮层 Up/Down/Enter/Tab/Escape/输入关闭与 hover 任意键关闭、`app.lx` 点击关闭、`view.lx` 重命名浮层渲染；`interaction_check` 改用真实快捷键与浮层链路并同步 30 action/21 命令断言；设计稿/README/PROGRESS 135 同步 | doubao-agent | `feat/winc-replica` | 2026-12-22 | 3970303 |
| Winc M4 第四批：LSP 诊断跳转/诊断面板、补全前缀过滤、多代码动作选择器、保存时格式化——`keys.lx` 3 个诊断 action（`Alt+]`/`Alt+[`/`Alt+E`，共 33 个），`palette.lx` 3 个命令与 `PALETTE_DIAGNOSTICS`/`PALETTE_CODE_ACTIONS`（共 24 个），`editor.lx` 诊断定位/回绕/面板过滤跳转、补全前缀过滤与退格、接受替换前缀、多动作选择器（单个直接应用）、`save_active` 保存后格式化并落盘 `didSave`，`config.lx` `format_on_save`，`view.lx`/`main.lx`/`fake_lsp_server.py` 配套，`interaction_check` 回归；设计稿/README/PROGRESS 136 同步 | doubao-agent | `feat/winc-replica` | 2026-12-22 | `3b52d53` |
| Winc M4 第五批（M4 收尾）：签名帮助、文档/工作区符号、inlay hints——`keys.lx` 4 个 action（`Alt+K`/`Cmd/Ctrl+Shift+O`/`Cmd/Ctrl+T`/`Alt+I`，共 37 个），`palette.lx` 4 个命令与 `PALETTE_SYMBOLS`（共 28 个），`lsp.lx` 能力协商/请求/解析（签名、`documentSymbol` 含 children、`workspace/symbol`、`inlayHint` 分段 label），`editor.lx` 签名浮层/符号面板过滤跨文件跳转/inlay hints 开关缓存，`view.lx`/`app.lx`/`main.lx`/`fake_lsp_server.py` 配套，`interaction_check` 回归；设计稿/README/PROGRESS 137 同步；M4 计划项全部完成 | doubao-agent | `feat/winc-replica` | 2026-12-22 | `a852d4a` |
| Winc M5 第一批（M5 收尾）：Git 集成——新增 `git.lx`（`lxpf::process` 同步 git CLI、porcelain 状态解析/摘要/差异行/暂存取消暂存/提交/最近 30 条历史/冲突标记），`keys.lx`/`palette.lx` 5 个 action/6 个命令（42 action/34 命令，`⇧⌘G`/`⌥G`/`⌥S`/`⌥M`/`⌥L`），`Editor` 仓库自动探测/保存刷新与 `PALETTE_GIT_STATUS`/`PALETTE_GIT_DIFF`/`PALETTE_COMMIT`/`PALETTE_GIT_HISTORY` 面板、整文件暂存与提交，`view.lx` 状态栏 Git 摘要/冲突标记高亮/差异配色，`main.lx --keys` Git 脚本与 `git=` 摘要，`interaction_check` 纯解析与真实临时仓库闭环回归；设计稿/README/PROGRESS 138 同步；M5 计划项全部完成 | doubao-agent | `feat/winc-replica` | 2026-12-22 | `e79c5ad` |
| Winc M6 第一批（M6 计划项收尾）：预览分栏与安全渲染——新增 `preview.lx`（Markdown/CSV/TSV/HTML/SVG/PNG/PDF/Office 识别与预览文档、HTML 危险标签/事件属性检测与纯文本转义、SVG 安全摘要、PNG IHDR 尺寸、PDF/Office 元数据）；`fileio.read_bytes`；`Document.binary_preview` 只读占位文档；`Editor` 预览状态/刷新/切换并在打开/切换/保存/外部重载自动刷新；`keys`/`palette` 增加 `preview_toggle`/`preview_refresh` 2 个 action/命令（44 action/36 命令，`⇧⌘V`/`⇧⌥V`）；`view` 右侧预览分栏/行样式/PNG Contain+Bilinear/命中排除；`app` 带窗口宽命中；`main --keys PreviewToggle/PreviewRefresh` 与 `preview=/preview_kind=` 摘要；`interaction_check`/`winc.rs` 回归；README/设计稿 §M6/§6/PROGRESS 139 同步；待认领登记 `ui` DSL image fit/sampling 与预览富渲染 | doubao-agent | `feat/winc-replica` | 2026-12-22 | `0276092` |
| Winc M6 第二批：PDF/Office 文本抽取 + `ui` DSL `<image>` fit/sampling——`lxui::png` 导出 `inflate_zlib_stream`/`inflate_raw_deflate`；`dsl.lx` 的 `image` 支持 fit/sampling 属性（示例与 lxui 回归同步）；`preview.lx` 增加 PDF 未压缩/FlateDecode 流 `Tj`/UTF-16BE 文本抽取与 Office docx/pptx/xlsx/odt/ods/odp ZIP stored/raw-deflate XML 文本抽取；`view.lx` 预览 PNG 改回 DSL `<image fit="contain" sampling="bilinear"/>`；`interaction_check` 增加 PDF 与 docx stored/deflate 断言；lxui/Winc 设计稿、README、PROGRESS 140 同步，待认领移除 DSL image 缺口并收窄预览剩余 | doubao-agent | `feat/winc-replica` | 2026-12-23 | `9e06f25` |
| Winc M6 第三批：BMP/GIF 图像解码接入预览——新增 `lxui::bmp`（未压缩 8/24/32 位、上下行序、调色板）与 `lxui::gif`（GIF87a/89a、全局/局部调色板、透明色、隔行、LZW、多帧合成最多 64 帧），`paint.lx` 按魔数分派 PNG/BMP/GIF；`preview.lx` 支持 PNG/BMP/GIF 尺寸与副标题，JPEG/WebP 输出告警与 `safe=false`；新增 `examples/bmp_gif_demo/` 与 `lxui.rs` 像素级回归，`interaction_check` 增加 BMP/GIF/WebP 预览断言；lxui 设计稿 §7.97、Winc 设计稿 §M6、README、PROGRESS 141 同步 | doubao-agent | `feat/winc-replica` | 2026-12-23 | `0b8e582` |
| Winc M6 第四批：Baseline JPEG 解码接入预览——新增 `lxui::jpeg`（SOF0 8 位灰度/YCbCr、4:4:4/4:2:2/4:2:0、DHT/DQT/DRI、可分离 IDCT），`paint.lx` 按 FF D8 FF 分派；`preview.lx` 支持 `.jpg/.jpeg` 尺寸与副标题，告警收窄为 WebP 等；新增 `examples/jpeg_demo/` 与 `lxui.rs` 回归，`interaction_check` 增加 JPEG 预览断言；lxui 设计稿 §7.98、Winc 设计稿 §M6、README、PROGRESS 142 同步；边界：Progressive/算术编码/12 位/CMYK 不支持，WebP 仍缺 | doubao-agent | `feat/winc-replica` | 2026-12-23 | `cb52c6a` |
| Winc 清理编译器修复后的绕行代码（M6 边界前置）：`view.lx` 编辑行恢复 `ui` DSL `<rich-spans>...${spans}</rich-spans>` 动态 spread，移除直调 `rich_spans` TODO；`syntax.lx` `TokenKind` 改用 `#[derive(Eq)]` + `==`/`!=` 并删除 `kind_code/same_kind`，`model_check` 同步；`lsp.lx` 旧 TODO 随编译器修复移除 | doubao-agent | `feat/winc-replica` | 2026-12-23 | `f3bd470` |
| 编译器闭包/函数指针/跨包 derive Eq/match 推断收口：块体闭包无期望返回类型按显式 return 推断；闭包 mangle 编码参数/返回签名修复 Option<fn(str)>/Option<fn(f32)> 混用签名错乱；依赖包裸内建 trait 名解析修复跨包 #[derive(Eq)] 报 LX0249；match 无期望类型推断前登记分支模式绑定、panic 分支哑值采用期望类型；补 closure_block_return/derive/match_short 回归，教程 08/14、PROGRESS 144 与 Winc lsp TODO 同步 | doubao-agent | fix/closure-value-codegen | 2026-12-23 | `a6ad850` |
| Winc M6 第五批（M6 富预览收尾）：SVG 安全子集栅格化、PDF 矢量栅格化与 ToUnicode CJK 抽取、Office 样式/表格/图片计数摘要、WebP VP8L 无损解码——新增 `lxui::svg`、`lxui::webp`、`lxui::pdf`，`paint.lx` 分派 WebP/SVG，`preview.lx`/`view.lx` 接入栅格预览图与富摘要，新增三个 demo 与 `lxui.rs` 回归、`interaction_check` 断言；lxui 设计稿 §7.99、Winc 设计稿 §M6、README、PROGRESS 143 同步；边界：PDF OCR/有损 WebP/PDF 嵌入图像/Office 像素级版式仍待认领 | doubao-agent | `feat/winc-replica` | 2026-12-23 | `95cc91b` |
| Winc M6 第六批（PDF/Office/有损 WebP 剩余边界）：`lxui::webp` 补 VP8 关键帧尺寸解析并修复 RIFF 块 32 位长度；`lxui::pdf` 增加嵌入图像 XObject（DCTDecode/FlateDecode 8 位 DeviceGray/RGB/CMYK）与 `W`/`W*` 裁剪路径（临时位图合成、`q/Q` 状态栈）；新增 `lxui::office`（纯 lx OOXML ZIP 读取 + docx/pptx/xlsx 首屏版式栅格化）；新增 `lxpf::image::decode_image_rgba` 与 `platform.c::lxpf_decode_image_rgba`（macOS ImageIO 预乘 RGBA8）；`preview.lx` 有损 WebP 平台解码与 Office 栅格化预览图、`view.lx` 预览条件加入 `PREVIEW_OFFICE`、`model_check` 补 FFI 配置；新增 `office_demo` 并扩展 `pdf_demo`/`webp_demo`/`interaction_check`/`lxui.rs` 回归；lxui 设计稿 §7.100、Winc 设计稿 §M6、三个 README、PROGRESS 146 同步；剩余边界收窄为 OCR/WebP 动画/PDF 嵌入字体轮廓与渐变/Office ODF 与嵌入图片/SVG 滤镜渐变 | doubao-agent | `feat/winc-replica` | 2026-12-23 | 0046e23 |
| Winc M6 第七批（SVG 渐变/滤镜、PDF Form/渐变、Office ODF/嵌入图片、WebP 动画首帧）：`lxui::svg` 解析 `<defs>` 线性/径向渐变（遮罩合成）与 `feGaussianBlur` 简单滤镜（独立图层+可分离盒式模糊）；`lxui::pdf` 增加 Form XObject 递归展开（`expand_forms`，`/Matrix`+`q/Q`，深度 8）、轴向/径向 Shading（`sh`+`C0/C1/N`，CTM/裁剪合成）并修复小型 PDF 流字典回看窗口错误；`lxui::office` 增加 ZIP 媒体前缀读取、PNG/JPEG/BMP 嵌入图片绘制与 odt/ods/odp 首屏版式；`lxui::webp` 增加 `WebpFrame`/`frames`/`frame_count`/`decode_first_frame`（动画首帧 VP8L）；`preview.lx` 动画 WebP 预览帧数元信息与首帧 PNG；扩展 `svg_demo`/`pdf_demo`/`office_demo`/`webp_demo`/`interaction_check`/`lxui.rs` 回归；lxui 设计稿 §7.101、Winc 设计稿 §M6、README、PROGRESS 148 同步 | doubao-agent | `feat/winc-replica` | 12-23 | 42c4bcb |
| GC 修复：函数返回临时量跨作用域保活（LayoutTree 构建后再分配位图悬垂根因）——`crates/lx/src/codegen.rs` 的 GC 运行时新增 `lx_gc_heap_lo/hi` 与 `lx_gc_keep_region`/`lx_gc_set_ret`/`lx_gc_clear_ret`：返回前登记返回值位型，`lx_gc_scope_pop` 恢复 keep/top 后把返回结构里的堆指针（含内部视图指针）重新追加到外层 keepbuf，使 helper 返回的 `str`/`Vec`/结构体在结构体字面量字段、函数实参、数组/元组等临时位置经过 GC 后仍存活；`gen_return` 的 payload/无 defers/有 defers/数组返回路径统一在 pop 前 set_ret、pop 后 clear_ret；`packages/winc/view.lx` 恢复先构建 Shell/布局树、再分配位图；新增 `crates/lx/tests/globals.rs::returned_temporaries_survive_gc_in_struct_literals_and_call_args`；PROGRESS 147 与 DESIGN §24.4 同步 | doubao-agent | `fix/layout-node-gc` | 12-23 | `d69d0eb` |
| lxui 文本输入剩余（`read_only`/`max_length`、粘贴空文本 changed 口径、单行水平滚动跟随光标、多行垂直移动首选列、拖拽自动滚动按时间速度、多节点无障碍选区导出）（§7.95） | wangmingfa | `feat/lxui-text-input-rest` | 2026-12-22 | `3791bf4` |
| lxui 主题同帧重建剩余（`ThemeRuntime.needs_repaint`、点击输入触发同帧重建、外观渐入逐帧/重复设置/落定断言）（§7.94） | wangmingfa | `feat/lxui-theme-rebuild-rest` | 2026-12-22 | `956059e` |
| lxui PNG 编码大图性能（`tokenize_optimal` 匹配预计算 + 分段单调队列 DP、调色板哈希、大图候选快速评估后只对胜出候选跑 optimal Huffman；960×600 约 65s → 2.6s，输出字节不变；`examples/stage8_png_perf` 回归）（§7.93） | wangmingfa | `feat/lxui-png-perf` | 2026-12-22 | `9c53c28` |
| lxui 阶段 8 测试移植第十九批：富文本样式剩余（`SpanKind` `Text`/`Code`/`Link`/`Tag`、`TextSpan` `italic`/`strike`/`kind`、斜体切变/删除线/行内代码/链接/标签绘制、`damage` 哈希、无障碍 `ROLE_LINK` 子节点、DSL `<span>` 新属性）（§7.92） | wangmingfa | `feat/lxui-richtext-style` | 2026-12-22 | `891ff06` |
| lxui 阶段 8 测试移植第十八批：截断省略号边界（RTL 末行省略号换侧、全角标点挤压 `squeezable`/`squeeze_between`/`graphemes_width`、`paragraph_rtl`/`line_x`/`line_offsets`、paint/selection 接入、`stage8_ellipsis_edge` 示例与回归）（§7.91） | wangmingfa | `feat/lxui-ellipsis-edge` | 2026-12-22 | `43da0b5` |
| lxui 阶段 8 测试移植第十七批：主题同帧重建（`theme_eq`、`ThemeRuntime.dirty`/`take_dirty`/`is_dirty`、目标未变不重建、`advance` 渐进置脏、`build_frame_themed` 构建期改主题同帧重建值树并按新主题重排、`run_stable_themed` 接入稳定帧）（§7.90） | wangmingfa | `feat/lxui-theme-rebuild` | 2026-12-22 | `c4216f8` |
| lxui 阶段 8 测试移植第十六批：文本选择剩余（Shift+点击扩展选区、拖拽边缘自动滚动、`handle_text_editing` 方向/Shift/Backspace/Delete/Enter/粘贴折叠换行/全选/剪切/选区替换、密码框双击全选且禁复制剪切、`Content::RichText` 选区高亮、无障碍导出选区、宿主剪贴板桥、`winc` WordLeft/WordRight）（§7.89） | wangmingfa | `feat/lxui-selection-remaining` | 2026-12-22 | `efec8e0` |
| lxui 阶段 8 测试移植第十五批：富文本多样式 span（`TextSpan` bold/underline/background、`paint_rich_text` 背景/粗体/下划线绘制、`damage` 哈希、DSL `<rich-spans>`/`<span>` 标签、跨 span 折行与纯文本同高）（§7.88） | wangmingfa | `feat/lxui-rich-text` | 2026-12-22 | `f657b3a` |
| Winc M2 第四批：lxpf 鼠标按下/抬起/拖动/移动细分与按键、滚轮事件与增量、内容区左上原点坐标、`window_width/height` 实时读取 contentView bounds、开启鼠标移动事件；Winc 壳固定几何常量 + `HitTarget`/`hit_test`/`editor_pos_at`/`viewport_lines_for`，`Editor.click_at`/`set_viewport_lines`，窗口循环接入侧栏/标签/编辑区点击、拖拽选区、滚轮滚动与每帧 resize 轮询；interaction_check 新增命中/点击拖拽/滚动/resize 断言；设计稿/PROGRESS 110 同步 | doubao-agent | `feat/winc-replica` | 2026-12-22 | `5568778` |
| Winc M2 第三批：`core::file` 目录/类型/严格 UTF-8 文本 API（`DirEntry`/`list_dir`/`is_dir`/`is_file`/`read_to_string`/`write_string`，内建 `file_kind`/`file_list_dir_names`）+ Winc 真实目录文件树（`workspace.tree`/`refresh_tree`、侧栏 `▸`/`●`、`--root`、摘要 `tree=N`）+ 修复块体闭包按期望 `fn(...): R` 推断返回类型（void 闭包丢 return/多弹 GC 根导致 Winc `status` 乱码）；教程 17.13.2/Winc 设计稿/`22.reference.md`/PROGRESS 109 同步 | doubao-agent | `feat/winc-replica` | 2026-12-22 | `6f17e18` |
| lxui 阶段 8 测试移植第十三批：主题运行时与控件高度接线（`Appearance`/`ThemeRuntime` 亮暗选择与 EaseOutCubic 渐入、系统 `text_scale` 替换、控件高度取自主题 `.small()`/`.large()`、`with_theme` 局部主题、`painter_hovered()` 与 `on_paint`、`Widget.hovered` 写回）（§7.86） | wangmingfa | `feat/lxui-theme-runtime` | 2026-12-22 | `a573e47` |
| lxui 阶段 8 测试移植第十四批：文本排版测量（`letter_spacing`/`line_height` 定制、`layout_lines_ex` 折行+`line_clamp` 末行省略号、折行/截断 intrinsic 高度自动测量、`text_offset_ex` 可见行选区、`paint_ellipsis`）（§7.87） | wangmingfa | `feat/lxui-text-metrics` | 2026-12-22 | `fecd928` |
| lxui 阶段 8 测试移植第十二批：文本选择与剪贴板（`selection.lx`、`selectable` 拖选/双击选词/三击全选/Escape 折叠/Cmd-Ctrl+C 复制、文本输入双击选词、选区高亮绘制）（§7.84） | wangmingfa | `feat/lxui-selection` | 2026-12-22 | `302dc99` |
| lxui 阶段 8 测试移植第十一批：表格排序（`TableColumn sortable`、点击表头循环升/降/关、键盘 Tab+Enter/Space、无障碍 ColumnHeader `sort_direction`、方向箭头绘制、`InputState.sorts` 跨帧状态）（§7.83） | wangmingfa | `feat/lxui-table-sort` | 2026-12-22 | `5f37bc9` |
| lxui 阶段 8 测试移植第十批：键盘消费与快捷键（聚焦控件吞编辑键、未聚焦按键上报、模态 Escape、focus replay、Shortcut/KeyHolder、`Widget::keys`）（§7.82） | wangmingfa | `feat/lxui-keys` | 2026-12-22 | `fdd897f` |
| lxui 阶段 8 测试移植第九批：无障碍运行时（`extract_accessibility_state` 动态焦点/zoom/模态子树过滤、`A11yAction`/`accessibility_action` Click/Focus/SetValue/Increment/Decrement、模态阻止背景输入与无障碍导出、Escape 关闭恢复焦点、`a11y_label`/`alt`/`heading` 角色）（§7.81） | wangmingfa | `feat/lxui-a11y` | 2026-12-22 | `d0c134d` |
| lxui 阶段 8 测试移植第八批：界面缩放 zoom（`zoom_within` 钳制 [0.5, 3.0]/NaN→1.0、`window_size`/`layout_widget_zoomed`、`render_widget_zoomed`、`InputState` zoom 与指针坐标换算、无障碍 `transform_scale`）（§7.80） | wangmingfa | `feat/lxui-zoom` | 2026-12-22 | `125aa07` |
| lxui 阶段 8 测试移植第七批：状态样式与过渡动画（`hover`/`active`/`focus_within` 状态样式与 `Look` 差异混合、主题 `MotionEffect` 分类开关、`apply_states` 按帧推进过渡并设置 `repaint`）（§7.79）；顺带修复 `gen_return` 快速路径在弹 GC 作用域根之后才求值返回表达式导致的存活对象误回收（`fix/gc-return-root`，`a3bc428`） | wangmingfa | `feat/lxui-state-styles` | 2026-12-22 | `65a0434` |
| lxui 阶段 8 测试移植第六批：damaged 帧 tracking（FrameState/render_frame 逐节点 ink+哈希比较、无墨阴影不计 ink 不改哈希、damaged==0 跳过重绘并返回 redrawn=false、首帧/主题/窗口/倍率全量重绘）（§7.78） | wangmingfa | `feat/lxui-damaged-tracking` | 2026-12-22 | `860034f` |
| lxui 阶段 8 测试移植第五批：布局构建期 API（网格 col_weights/row_weights 含 NaN/缺省回退 1.0、col_span 按权重求和、确定高度行权重拉伸、内容高度忽略行权重）+ available_width 构建期读容器内宽（同帧重建至多 8 轮）+ 表格高度上限 240（§7.77） | wangmingfa | `feat/lxui-layout-api` | 2026-12-22 | `622e52b` |
| lxui 阶段 8 测试移植第四批：password reveal（password().revealable() 明文/密文切换、eye/eye_off 按钮、掩码绘制、无障碍 PasswordInput/MultilineTextInput 角色与 value/Show-Hide password 按钮）+ textarea 默认 3 行（§7.76） | wangmingfa | `feat/lxui-password-reveal` | 2026-12-22 | `26d7949` |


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
