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
| Linc 打开 Git 日志面板特别卡优化：① `git_log_toggle_action` 改只调 `refresh_git_panels()` 跳过 `git status`/整文件 `git blame`，`refresh_git_panels` 仅在 `sidebar_git` 时拉 worktrees/stashes/git_latest；`git.lx` 新增 `GitLogPanelData`/`git_log_panel_data` 用 `proc_spawn` 并发启动分支列表与提交日志两个 git 子进程（失败回退串行），`open_git_log_for_hash` 先设选中 hash 再刷新避免重复选择；② 新增 `GitCommitDetail`/`git_commit_detail`（单次 `git show --format=%B<分隔符> --numstat` 取正文+文件统计）与详情缓存（同 hash 重复选中复用不再起 git show）；③ `view.lx` 移除 Git 日志面板内外 8 个 `overflow_hidden` 离屏裁剪层，标题栏自带圆角，分支行与详情文件行按高度/保守预算截断；无头探针 1440×900@2 实测首次打开 1353ms→176ms、再次打开 419ms→58ms、首帧 121ms→49ms、滚动帧 116ms→15ms；`interaction_check` 补详情合并解析、并发面板数据、详情缓存断言；新增踩坑记录 `docs/pitfalls/linc-git-log-open-lag-v1.md`，同步 README、Winc 复刻设计稿 §56；`check-quick linc` 全绿、文档 `--verify-output` 4 文件通过、快照 `/tmp/linc-gitlog-perf.png` 复核 | wangmingfa | `perf/linc-gitlog-open` | 12-28 | `5cf0302` |
| Linc Git 日志面板改造（参照 Winc）：① 面板改为独立圆角岛卡片（`view.lx` 新增 `git_log_reserve` 与 `sidebar_scroll_height_ed`，`main_content_height` 统一扣减日志+终端占位，主编辑岛/侧栏岛与侧栏滚动高度同步收缩让位，`git_log_panel_hit`/`sidebar_scrollbar_hit` 改带宽高仅岛内命中，面板外层改 `island_background`+`ISLAND_RADIUS`+`overflow_hidden`）；② 分支列删除固定 148px 改为 `git_log_branch_w` 按最长分支名自适应（176~240px、最多 34 字预算、受详情列约束），增 `git_log_branch_fit_chars`/`git_log_center_x0`/`git_log_center_w` 动态对齐筛选与提交命中；③ 提交列表改固定列宽左对齐（圆点 12、hash 54、说明 `w_fill`、分支标签 92、作者 74、时间 62，行 `gap=0` 去弹性 spacer）；`interaction_check::check_git_panels` 新增岛间距/像素/侧栏收缩/岛命中和长分支自适应断言；同步 README、Winc 复刻设计稿 §55；`check-quick linc` 全绿（24.2s）、文档 `--verify-output` 2 文件通过、无头快照 `/tmp/linc-gitlog-island-new.png` 复核 | wangmingfa | `feat/linc-git-log-island` | 12-28 | `09f54a8` |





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
| P0 | Windows 下 lx 可执行文件 argv 按 UTF-8 解码：`lx_args_capture` 直接保存 ANSI `argv`，中文参数（如 `--query 流星`）乱码导致 linc 搜索断言失败 | 中 | `crates/lx/src/codegen.rs` | 12-27 遗留待认领；验收：Windows CI 上 linc 中文查询/路径用例通过，argc/argv 接口不变，Linux/macOS 行为不变 |
| P1 | 补记本轮 CI 跨平台修复踩坑：C helper 返回缓冲未 keep 被 GCC 参数求值顺序触发 GC 回收、bench 硬编码 `/tmp`、Linc 路径分隔符（已修部分待 CI 确认） | 小 | `docs/pitfalls/lx-ci-cross-platform-v2.md` | 12-27 遗留待认领；验收：文档索引有记录，含复现命令与结论 |
| P2 | Windows `lxpf_window_e2e_presents_lxui_frame` 失败（platform ffi） | 中 | `packages/lxpf/ffi/platform.c` | 12-27 用户明确 platform ffi 先不用管；暂缓，待后续 Win32 平台层实机处理 |
| P2 | macOS-latest `linc_m7_terminal_cli_runs_pty_shell` 300s 超时观察：高负载下慢/等待，尚未复现根因 | 小 | `crates/lx/tests/linc.rs`、`packages/linc` | 12-27 记录；验收：本地/CI 无超时，若复现再定位是否是等待循环没有退出 |
| P3 | 网络剩余缺口（L2 async socket、取消联动与 `quiesce`、异步 DNS resolver、`AsyncTcpListener`、`core::http_async`、事件驱动 poller、TLS 客户端/服务端与 mTLS 阶段 1、HTTP/2 多路复用与连接池、HTTP/1.1 keep-alive 与连接池、socket 选项、UDP `UdpSocket`/`AsyncUdpSocket`、Unix domain socket `UnixStream`/`UnixListener`/`AsyncUnixStream`/`AsyncUnixListener`、Unix `SOCK_DGRAM` `UnixDatagram`/`AsyncUnixDatagram`、TLS over Unix socket、HTTP over Unix socket 与 HTTP/2 over Unix socket、Unix 抽象命名空间（Linux `@name`）、Unix socket 凭据（`peer_credentials` + Linux 同步/异步 `SCM_CREDENTIALS`）均已落地，见已完成）：Windows AF_UNIX | 中 | `core/net.lx`、`core/http_async.lx`、`crates/lx/src/codegen.rs`、`docs/design/流星语言系统接口分层设计-v2.md`、`docs/design/流星语言TLS服务端与mTLS设计-v1.md`、`docs/design/流星语言网络UDP与UnixSocket设计-v1.md`、`docs/design/流星语言UDP组播广播设计-v1.md` | 12-21 TLS 服务端/mTLS 阶段 1、阶段 2a（ALPN/对端信息）、HTTPS 服务端阶段 2b（`core::http_server`）、UDP 组播/广播与 Unix 抽象命名空间已归档；验收沿用设计 v2 §6.2/§6.3、TLS 设计 v1 与 UDP/Unix 设计 v1 剩余边界 |
| P3（最低） | 包管理：中心化 registry（crates.io 式远程仓库：包发布、版本解析与下载缓存） | 大 | `crates/lx/src/manifest.rs`、`semver.rs`、`lockfile.rs`、`newpkg.rs` | 12-18 拆分新增，优先级最低（远期，本期不做）；git 依赖已于 12-18 落地（前提已满足），仍维持远期 P3（最低）不主动排期；设计先行：仓库协议、发布流程、semver 版本求解、校验与离线缓存 |
| P3 | 属性测试（QuickCheck）：`check(prop, count, seed)` 自动生成输入、`report` 找反例，需 `Arbitrary`/`Shrink`/`Debug` 生成器体系 | 大 | `core/`（新 `quickcheck` 模块）、`sema.rs`/`codegen.rs` | 12-13 MoonBit 测试机制对比新增；设计先行，生成器 + 收缩 + 反例报告 |
| P3 | 标准库正则/压缩/哈希/CSV：以 `packages/` 独立包提供，不进 `core/` | 大 | `packages/`（新包）、`packages/linc/search.lx` | 12-24 标准库盘点新增；对照 Go `regexp`/`compress`/`crypto`/`encoding/csv`，`linc/search.lx` 已有正则实用子集可提炼；建议拆成多轮独立任务，设计先行 |
| P2 | Windows 子进程支持：`spawn_process` / `spawn_process_or_panic` / `proc_wait` / `proc_output` / `proc_kill` 在 Windows 实现 `CreateProcess` + 管道 stdout 捕获与退出码/kill/防僵尸回收 | 大 | `crates/lx/src/codegen.rs`、`crates/lx/tests/proc.rs` | 12-27 对账补登：`codegen.rs` 子进程运行库 Windows 分支目前直接返回错误码 9「`spawn_process: 此平台暂不支持子进程（v1 仅 POSIX）`」，PROGRESS 已知限制 31 记「Windows 的 `CreateProcess` 留待后续」。注意与 `lxpf` Win32 GUI（已有暂缓行）及 ConPTY 终端（PTY 伪终端）是不同层，互不覆盖；认领需有 Windows 实机或靠 GitHub CI Windows job 验证。验收：Windows 上 stdout 捕获、正常/非零退出码、`proc_kill`、未 wait 离开作用域回收均无僵尸/泄漏，POSIX 用例不回归 |
| P3 | 泛型 `async fn` 与泛型 impl 的 `async` 方法：解除 `LX0301` 对函数/方法自身泛型参数与泛型 impl 目标 async 方法的限制 | 大 | `crates/lx/src/sema.rs`、`crates/lx/src/codegen.rs`、`docs/tutorial/19.concurrency.md`、`docs/design/SPEC-CORE.md` | 12-27 对账补登：`sema.rs`（约 2948/5584 行）对泛型 `async fn` 报 `LX0301`「暂未实现（§16 v0）」，SPEC v0.92/错误码表与教程 19「LX0301 收窄」均有记载。async 状态机与泛型单态化均已落地，认领前先查 `gen_async_poll_key` 对泛型实例的 mangle/env 布局假设。顺手修正教程 19 已过时的「非泛型 trait impl async 报 LX0301」表述（教程 12 与实际实现均已支持非泛型 trait impl async）。验收：泛型 async 单态化、`.await` 真挂起、跨挂起点 GC 根与状态机缓存键正确 |
| P2 | 时间与数学延后标量方法补齐：浮点 `tan`/`asin`/`acos`/`atan`/`atan2`/`log2`/`log10`/`is_finite`/`is_infinite` 与整数 `trailing_zeros`/`rotate_left`/`rotate_right` | 小 | `crates/lx/src/sema.rs`、`crates/lx/src/codegen.rs`、`docs/tutorial/04.scalars.md`、`tests/core/math_methods.lx` | 12-27 对账补登：上一轮「标准库时间与数学」D2 拍板浮点 P1 只做 7 个、其余「后续按需补」，整数 `trailing_zeros`/`rotate_*` 列在设计稿 §2 延后项，主任务归档后未回写候选。实现沿用 P1 全内联 lowering（f32 走 `*f`、复用 `-lm`、`is_finite`/`is_infinite` 用 `isfinite`/`isinf`、rotate 用无符号移位或 OR 并注意掩码），不新增运行库 helper。验收：NaN/±inf/±0/位宽倍数移位等边界测试、SPEC-CORE 升版、`22.reference.md` 与教程 `--verify-output` 全过 |
| P3 | `DateTime` 与 `Duration` 线性时间轴运算：`DateTime + Duration` / `DateTime - Duration` 与两时刻差值（UTC 固定时长加减，不含日历月/时区规则） | 中 | `core/time.lx`、`tests/core/time_core.lx`、`docs/tutorial/18.runtime.md` | 12-27 对账补登：时间数学设计稿 §2/§5 写「`DateTime + Duration` 留后续」，而 D1 拍板本地时区/夏令时/tzdb 不做。认领时只按 UTC 线性时间轴（经 `to_unix_sec`/纳秒与 `checked_*`）做固定时长加减，禁止把「加一个月/本地日历日」混进来；结果越界沿用 `utc_iso` 时间域（秒 `-62167219200..=253402300799`）确定性 panic。验收：跨 epoch 0/负秒/纳秒进位与上下限测试、`Duration` 溢出文案一致、时间核心测试与文档 `--verify-output` 通过 |
| ~~P3~~ | ~~错误路径 v2 后续增量（二期透传）：急切/惰性 `Iter` 抛错回调、`for x in 可失败迭代器` 与组合子透传已补齐（`raise_iter_consumers.lx`/`raise_iter_lazy.lx`/`raise_for_iter.lx`，内部 `Iter<T,E>` 错误槽）；剩余二期项 `with_timeout`/`race` 内层抛错（D8，`TimeoutError<E>` 包装与 `race` 错误合并）、`raise?` 局部变量/结构体字段/类型别名位置已补齐（`async_timeout_inner.lx`/`raise_poly_tail.lx`）~~ | 大 | `crates/lx/src/sema.rs`、`crates/lx/src/lower.rs`、`crates/lx/src/codegen.rs`、`crates/lx/tests/`、`docs/design/流星语言错误路径设计-v2.md` | 12-28 已完成，提交 `80f0ee1`；trait/dyn/extern/枚举字段仍按 `LX0354` 限制 |
| P3 | GC 记忆集细化：从老对象粒度收窄到卡页/槽位，降低老对象内写大数组时 minor 扫描整个 payload 的成本（移动/并发 GC 仅作远期方向记录） | 大 | `crates/lx/src/codegen.rs`、`docs/design/流星语言GC演进设计-v1.md` | 12-27 对账补登：原 12-24 看板行「GC 分代后续」把 minor O(N) 与记忆集卡页/槽位细化写在一行，minor O(新生代) 阶段 4 归档时整行删除，把卡页细化这半条带丢；GC 演进设计阶段 4「边界与限制」明确「记忆集仍按老对象粒度登记，后续细化不在本阶段」。移动/压缩（PROGRESS 下一步 C11.6）与并发标记/清扫（DESIGN §22.3）同属未做的可选性能向，不捆绑进本行，要做另出设计稿。验收：卡页标记与写屏障正确性、`gc_generational`/`gc_liveness`/`gc_safepoint` 全绿、写入密集型 churn 基准改善且无误收 |
| P3 | socket 选项可配补齐：语言层暴露 `SO_REUSEADDR` / `SO_REUSEPORT` 配置（当前仅监听路径 C 侧硬编码 `setsockopt(SO_REUSEADDR, 1)`，用户无法配置） | 小 | `core/net.lx`、`crates/lx/src/codegen.rs`、`docs/design/流星语言系统接口分层设计-v2.md` | 12-27 对账补登：UDP/UnixSocket 设计 v1「明确不做（留待后续）」写 `SO_REUSEADDR`/`SO_REUSEPORT` 可配仍留后续，但「网络剩余缺口」行任务列只写了 Windows AF_UNIX 未体现本条。Windows 无 `SO_REUSEPORT` 需定不支持错误/降级口径。验收：bind 前设置生效（调用时机非法有明确行为）、跨平台测试不依赖特权端口、系统接口设计 v2 与教程同步 |
| P3 | `RawBuf<T>::split_at_mut` 补齐：无托管数据块按中点拆成两个不重叠 `&mut [T]` 借用（顺带核对切片是否需要同名方法） | 小 | `crates/lx/src/sema.rs`、`crates/lx/src/codegen.rs`、`tests/core/rawbuf.lx`、`docs/tutorial/17.resources.md` | 12-27 对账补登：PROGRESS RawBuf 条「已知边界」明确写 `split_at_mut` 未实现（当前 sema/codegen 无此方法，切片上亦未见同名方法；若顺带补切片可同边界一起做，否则只做 RawBuf）。借用期原 `RawBuf` 禁扩容/移动，两个可变切片借用区间互斥须过借用检查。验收：两半内容/地址不重叠、借用期扩容/移走报错、RawBuf 与 FFI 回归全绿 |
| P3 | 闭包捕获的逃逸分析确定性析构（消除 `W0111` 根因）：仅当捕获环境确认不逃逸出当前生命周期时在作用域退出执行 `drop`，而非一律提升托管堆只回收存储 | 大 | `crates/lx/src/sema.rs`、`crates/lx/src/codegen.rs`、`docs/tutorial/18.runtime.md`、`docs/design/SPEC-CORE.md` | 12-27 对账补登：PROGRESS 已知限制 26 写「按逃逸分析在捕获单元上析构排在后续」，现 `sema.rs` 对一切捕获提升托管堆单元并报 `W0111`。涉嵌套闭包捕获与 GC 根生命周期，认领前先出小设计稿钉死逃逸判据，宁可保守漏析构也不能提前析构。验收：不逃逸捕获在作用域退出精确析构一次、逃逸捕获仍安全由 GC 托管、既有 `W0111`/drop 测试按新口径更新 |
| P2 | Linc 其余同步 Git 操作迁到 `lxui::async_job`：`Editor::new`/`refresh_git` 的 `git status` 与整文件 `git blame`、Source Control 侧栏 `worktrees`/`stashes`/`git_latest`、提交动作与 diff 等仍在 UI 线程同步等待，违反「UI 线程不做耗时操作」标准 | 中 | `packages/linc/editor.lx`、`packages/linc/git.lx`、`packages/linc/app.lx`、`packages/linc/view.lx`、`packages/linc/examples/interaction_check/main.lx` | 12-28 本轮明确只迁移 Git 日志面板分支/提交列表与提交详情；后续沿用 `async_job.lx` 的 slot+generation/loading/poll 模式逐个迁移，status/blame/worktrees 需各自区分刷新触发点，保持 `interaction_check` 与快检全绿 |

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

## 已完成（保留最近 20 条，更早的删掉）

| 任务 | owner | 分支 | 完成 | 提交 |
| --- | --- | --- | --- | --- |
| Linc Git 日志面板底边锚定高度展开动画：`view.lx::build_git_log_panel` 根容器改 `overflow_hidden` 无圆角、圆角岛背景移到绝对定位子节点 `w_fill/h_fill` 随高度伸缩（落稳走 `clip_direct` 无离屏图层）；`<transition prop="height, top" duration="170ms" enter="height=0 top=${pb}" enter_duration="170ms" easing="ease-out" key="901">`（`pb=pt+ph`）同进度插值 height 0→ph 与 top pb→pt，底边固定、顶边上移逐步展开，替代旧版 opacity/translate_y；`interaction_check::check_git_log_open_animation` 改顶/中/底三像素探针断言 0/30/85/170ms 高度增长/底边锚定/落稳不重绘/关闭即时收起；同步 README、Winc 复刻设计稿 §66（§62 补历史注）、PROGRESS 362、踩坑 `docs/pitfalls/linc-git-log-height-expand-transition-v1.md`；`interaction_check=ok`、`check-quick.sh linc` 全绿（18.5s）、文档 `--verify-output` 4 文件通过 | wangmingfa | `main` | 12-28 | `5fc3429` |
| Linc 折叠图标左右留白优化：`view.lx` 将 `LINE_TEXT_OFFSET` 54.6→62.4（8 列），末两列 15.6px 为折叠图标槽，gutter 文本补 2 个空格占位保持等宽；`FOLD_ICON_LEFT=47.6` 使 14px chevron 视觉居中、到行号右缘/正文左缘各留约 4.3px，`fold_toggle_hit_at` 命中区扩为末两列；`interaction_check::check_code_folding_and_indent_guides` 改用两列槽扫描并新增左右留白 >=3px 断言；适配窄窗测试（对齐线/光标/IME 测试隐藏侧栏，`check_mono_stem_pixels` 用未截断 `x0f+118.5` 采样）；同步 README、Winc 复刻设计稿 §65、PROGRESS 361、踩坑 `docs/pitfalls/linc-fold-gutter-width-v1.md`；`interaction_check=ok`、`check-quick.sh linc` 全绿（18.5s）、文档 `--verify-output` 4 文件通过 | wangmingfa | `main` | 12-28 | `6532bb7` |
| 热重载设计修订（D4/D5）：热适配层移入 `packages/lxui` 内置热运行时，使用 lxui 统一运行时（`run_app`/App：持有根状态 S、框架持久状态与事件循环）的应用无需任何热重载代码即可自动热重载，Linc 不再有 `hot_adapter.lx`/快照代码，只需把 `app.lx::run_window` 迁入 lxui 运行时；快照编码统一为通用 `lx::hot`（TLV、编译器为热构建可达类型生成类型描述符与自动编解码、共享/循环引用、字段兼容/默认/回滚、`ResourceId` 资源表 hook，拒绝闭包/裸指针）；同步重写设计稿第 6 章与验收/里程碑 M2–M3/风险/待拍板，记录 PROGRESS 361，`lx check` 文档通过 | wangmingfa | `docs/lx-hotreload-design-v2` | 12-28 | `fdeae6f` |
| Linc 折叠按钮改为悬停显示的 chevron 图标：`editor.lx` 新增 `gutter_hover`/`set_gutter_hover`，`app.lx` 在 `MOUSE_MOVE`/`MOUSE_UP` 用 `editor_gutter_hit` 同步；`view.lx` gutter 文本移除 `v`/`>`（保留末列空格维持 7 列等宽与 `LINE_TEXT_OFFSET=54.6`），仅在悬停行号栏时为可折叠可见行叠加 14px `chevron_down`/`chevron_right` 图标（`FOLD_ICON_SIZE=14`/`FOLD_ICON_LEFT=43.7`/`FOLD_ICON_TOP_PAD=0.8`，与行号栏同 `scroll_y` 的 stack 容器，默认不新增节点），命中区沿用 `fold_toggle_hit_at`；`interaction_check::check_code_folding_and_indent_guides` 新增默认隐藏/悬停显示/折叠换图标/移出隐藏像素断言；同步 README、Winc 复刻设计稿 §64、PROGRESS 360；`check-quick.sh linc` 全绿（15.4s）、`interaction_check=ok`、文档 `--verify-output` 3 文件通过 | wangmingfa | `main` | 12-28 | `6cef9ce` |
| 开发环境热重载设计稿 v1（`lx dev`）：新增 `docs/design/流星语言开发环境热重载设计-v1.md`；按用户确认 D1–D3（入口只保留 `lx dev`、Linc 直接复用、Linc 保留全部编辑器内存状态）设计双路径：普通程序进程级热重启（依赖图监视/防抖/增量缓存/原子产物/失败保留旧进程/Ctrl-C 清理），Linc/lxui 以 `lx.toml [dev] mode="hot"` 走稳定宿主 `lx-dev-host` + 共享库热模块 + 版本化 HotApp ABI v1，宿主持有窗口/事件循环/资源表，模块私有运行时且只以 TLV 状态快照和资源 ID 跨边界，帧边界事务式恢复、失败回滚旧模块，覆盖 Linc 文档/撤销栈/选区折叠/面板/终端/LSP/插件等全量状态清单、`run_window` 拆分接入、测试矩阵、M1–M4 里程碑与风险；同步 PROGRESS 359；`lx check` 文档通过 | wangmingfa | `docs/lx-dev-hot-reload` | 12-28 | `fbe6f2e` |
| Linc Git 日志面板打开过渡动画：`view.lx::build_git_log_panel` 外层加 lxui 声明式 `<transition prop="opacity, translate_y" duration="170ms" enter="opacity=0 translate_y=14" enter_duration="170ms" easing="ease-out" key="901">`（固定 key 保持滚动条叠加层变化时节点身份稳定；仅入场，关闭立即收起不保留幽灵）；新增 `ViewMotionState`/`view_motion_state_new`/`view_motion_active` 与 `render_frame_motion_cached`/`render_frame_motion_cached_hud`（静态渲染函数保持不变）；`app.lx` 主循环持有过渡状态，在途期间每轮请求重绘、等待缩短到 ~14ms 预算、禁用侧栏快速裁剪路径；`interaction_check::check_git_log_open_animation` 断言首帧透明 active、85ms 中点像素变化、170ms 落稳后静止帧 `damaged==0` 不重绘、关闭立即 inactive；同步 README、Winc 复刻设计稿 §62；`check-quick.sh linc` 全绿（26.4s）、`interaction_check=ok`、文档 `--verify-output` 2 文件通过 | wangmingfa | `main` | 12-28 | `7fa5d68` |
| Linc 终端可见时编辑区整体下移修复：`lxui::dsl` 的 `style_attrs`/`container` 新增 `items_start`；`view.lx::build_shell_with_chrome` 内容行容器加 `items_start="true"`（row 容器默认 cross 居中，右列高已扣终端占位 206，被居中下移约 103px，顶部留白且底部越出主岛）；`interaction_check::check_terminal_island` 补首行文字带与两岛缝隙像素断言（旧代码下失败）；同步 linc/lxui README、Winc 复刻设计稿 §61、PROGRESS 356 | wangmingfa | `fix/linc-terminal-editor-layout` | 12-28 | `caec1aa` |
| Linc Git 日志提交列表滚动宽度抖动修复：中列 `center_col` 由 `w_fill` 改显式固定宽 `w="${center_w}"`（`git_log_center_w` 补扣两条 1px 分隔线为 -2），切断 `lxui::layout` grow 保留自然内容宽度下限导致滚动时列宽随可见行变化的链路；新增 `ellipsize_px` 用 `lxui::font::text_width` 真实字体宽度按像素省略提交说明/分支标签/作者/时间（旧 `5.8px/字符` 估算对中文严重低估）；`interaction_check::check_git_panels` 增加超长中文说明与短说明两种滚动位置下右侧详情列逐像素一致断言（`detail_diff==0`），同步 README、Winc 复刻设计稿 §60、踩坑 `docs/pitfalls/linc-git-log-center-width-jitter-v1.md`；`lx check`、`interaction_check=ok`、`check-quick.sh linc` 全绿（39.5s）、文档 `--verify-output` 通过 | wangmingfa | `main` | 12-28 | `8714a69` |
| 前端根项缓存 span 改相对项起点（修复根文件插行后命中旧缓存致命名实参错位）：`astcodec::Enc/Dec` 新增 `span_base`/`with_span_base`（根文件 chunk 的 local span 编码减项起点、解码在 `restore_span` 前加回）；`fcache` 新增 `root_item_base`/`Session::get_root`/`put_root`，根项键前缀 `lx-frontend-root-v7`→`v8`；`SourceMap::root_path()`；sema 根项分支走带基准入口；`frontend_cache` 新增插行/上移均全命中且产物与关闭缓存逐字一致、缓存重放诊断行号跟随插行两例；同步增量编译设计稿 §3 第二十四批、踩坑 `docs/pitfalls/lx-frontend-root-span-cache-v1.md`、PROGRESS 357。验证：`frontend_cache` 11 passed、`named_args` 9 passed、`incremental_build` 26 passed、`check_cache`、`check_parallel` 10 passed、`lx_prelude_reuse` 5 passed、文档 `--verify-output` 2 passed、`cargo fmt --all --check` | wangmingfa | `fix/frontend-cache-root-span` | 12-28 | `2faedc1` |
| Linc 编辑区代码折叠 + 缩进对齐线：`document.lx` 新增 `fold_ends`/`folded_starts`/`refresh_fold_ends`/`fold_end_for`/`is_folded`/`is_line_hidden`/`toggle_fold_line`/`line_indent_cols`（按缩进栈配对区间，纯闭合行归入上层）；`editor.lx` 新增 `toggle_fold_line`（光标落入隐藏区间回退到起始行并清选区）；`view.lx` 新增可见行映射 helper、`HitTarget::FoldToggle`/`fold_toggle_hit_at`，隐藏行跳过渲染但持续推进语法状态，gutter 行号右侧显示 `v`/`>`，四位数行号前导空白动态减一列保持 `LINE_TEXT_OFFSET=54.6`，折叠行尾显示 `...`，当前行/选区/插入符及命中都按可见行映射，缩进对齐线每 4 列绘制 1px `alpha(0.14)` 竖线；`app.lx` 鼠标按下分派 `FoldToggle`；`interaction_check::check_code_folding_and_indent_guides` 覆盖折叠区间/可见行映射/命中/恢复/光标回退/对齐线像素；同步 README、Winc 设计稿 §63、PROGRESS 358、踩坑 `docs/pitfalls/linc-fold-gutter-width-v1.md`；验证 `lx check packages/linc` 44 项、`interaction_check=ok`、`check-quick.sh linc` 全绿（29.8s）、文档 `--verify-output` 通过 | wangmingfa | `feat/linc-fold-indent-guides` | 12-28 | `6e48811` |
| Linc 移除当前行行号左侧 `>` 标记：`view.lx` gutter 前缀不再在 `li == cursor_line` 时拼接 `"> "`，所有行统一 `"  " + diag_mark + prefix + " "` 保留两列宽度不漂移；`interaction_check::check_ui_scrollbar_cursor_menu` 增加当前行 gutter 前两列无亮色字形像素断言；同步 README、Winc 设计稿 §58、PROGRESS 355；验证 `interaction_check=ok`、`lx check packages/linc` 43 通过、`check-quick linc` 全绿、文档 `--verify-output` 通过 | wangmingfa | `fix/linc-current-line-marker` | 12-28 | `0ae2ee0` |
| lxui 非阻塞后台任务标准 + Linc Git 日志面板异步化（方案 A）：新增 `packages/lxui/async_job.lx`（`AsyncJobs`/`AsyncJobDone`，宿主注入五个非阻塞进程钩子、slot+generation 覆盖/丢弃过期、每帧 `async_jobs_poll` 最多 16 次非阻塞读、8MB 输出上限、`async_job_text` 完成时统一 UTF-8 解码、取消不产生完成事件），`examples/async_job_demo` 假后端覆盖中文分块/多帧存活/同槽覆盖/显式取消/非零退出码/无后端/spawn 失败输出 `async_job_demo=ok`；`lxpf::process` 新增 `proc_exit_code`；新增 `packages/linc/async_proc.lx` 槽位表适配五个钩子（`proc_read(timeout=0)`/`proc_is_alive`/`proc_exit_code`/`proc_close`/`proc_terminate`）；`git.lx` 新增异步命令构造与解析 helper；`editor.lx` 新增 `async_jobs`/loading/error/generation/pending 字段与 `poll_async_jobs`/`has_pending_async_jobs`/`cancel_async_jobs`，`refresh_git_panels`/`git_log_select_commit`/`open_git_log_for_hash` 提交后台任务立即返回，提交列表/详情完成事件按代次应用；`app.lx` 主循环每轮 poll、在途任务等待上限 8ms、确认退出取消任务；`view.lx` 显示加载/错误提示且不恢复 `overflow_hidden`；`interaction_check::check_git_panels` 增加 `pump_editor_async` 与立即返回/连续切分支覆盖/按 hash 打开定位断言；同步 lxui/linc README、lxui 设计稿 §7.198、Winc 复刻设计稿 §59、踩坑 `docs/pitfalls/lx-global-ptr-move-out-and-drain-requeue-v1.md` 与 `crates/lx/tests/lxui.rs::async_job_demo_covers_nonblocking_standard`；`lx check packages/lxui` 213 项、`lx check packages/linc` 44 项、`interaction_check=ok`、`check-quick linc` 全绿（55.1s）、文档 `--verify-output` 4 文件通过 | wangmingfa | `feat/lxui-async-jobs` | 12-28 | `c529fa3` |
| Linc Git 日志面板三列滚动条与分列滚动：`view.lx` 新增三列几何/可见行 helper（`git_log_branch_visible_rows`/`git_log_branch_total_rows`/`git_log_commit_visible_rows`/`git_log_detail_visible_rows`/`git_log_detail_row_count`/`git_log_area_at`/三列 `*_scrollbar_geom`/`git_log_scrollbar_hit_at`），分支列按 `git_log_branch_scroll` 切片并含「全部分支」行命中映射，详情列统一 19px 行高（`git_log_detail_meta`）按 `git_log_detail_scroll` 切片，三列滑块沿用默认隐藏/hover 显示/悬停加宽变色/可拖拽口径；`editor.lx` 新增分支/详情滚动字段与 `git_log_scroll_branch_by_visible`/`git_log_scroll_detail_by_visible`/三列 set 方法，切换分支/提交归零，`scroll_hover`/`scrollbar_hover` 上限扩到 6（新区域 4/5/6）；`app.lx` 滚轮按 `git_log_area_at` 分列路由，鼠标按下/拖拽新增 `scroll_drag_mode=4/5/6`；仍按可见行切片不重新引入 `overflow_hidden`；`interaction_check::check_git_panels` 补无溢出/三列溢出滚动钳制/列命中/滑块与轨道 hover 断言；同步 README 与设计稿 §57；`check-quick linc` 全绿（48.7s）、文档 `--verify-output` 2 文件通过 | wangmingfa | `feat/linc-gitlog-scrollbars` | 12-28 | `4fb74d8` |
| lxui `<transition>` 入场/退场动画（方案甲 `prev` 交接 + 退场幽灵）：`transition.lx` `TransitionSpec` 扩为 enter/exit 覆盖样式+独立时长+appear（`dup()`、`KIND_PROP/ENTER/EXIT`、`edge_parse/edge_apply`、`parse` 8 参）；`motion.lx::apply_transitions(state, prev, root, now_ms, motion)` 从上一帧根树摘出消失节点子树插回当前树原位当幽灵、入场/退场/重入/打断/父子同退、`motion=false` 与零时长直落；`Widget.ghost`/`LayoutNode.ghost` + `dispatch.lx` 幽灵按禁用处理/命中跳过/焦点清除/模态跳过 + `accessibility.lx` 隐藏；`dsl.lx::transition` 新属性 enter/exit/enter_duration/exit_duration/appear；`transition_demo` 扩到 22 组断言；同步 README/设计稿 §7.197/PROGRESS 354；验证 `lx check packages/lxui`、md `--verify-output`、`lx fmt --check`、`cargo test -p lx --test lxui transition_demo_covers_dsl_implicit_animation`、`transition_demo=ok` | wangmingfa | `feat/lxui-transition-enter-exit` | 12-28 | `197b6b2` |
| Linc 打开终端后应用特别卡：修复终端独立岛开启后的渲染卡顿——PTY 行列改按终端岛内文本区尺寸同步（`view.lx` 新增 `terminal_island_width`/`terminal_island_body_height`，`editor.lx::terminal_sync_size` 返回是否变化，`app.lx::sync_terminal_island` 在启动/`EVENT_RESIZE`/主循环每轮调用），`lxui` 新增 `Widget::drawing_revision` 与 `<canvas revision>` 参数，`terminal_paint.lx` 每帧快照 FNV 签名变化递增修订号触发 damage 重绘并裁剪行尾空格；可见终端整帧 31.9ms→7.7ms，内容变化可刷新，空闲帧不重绘 | 编程专家 | `fix/linc-terminal-perf` | 12-28 | `d3795eb` |
| Linc 状态栏右下角新增 Git 日志历史图标入口（参照 Winc 状态栏 `GitShowLog` history 图标，位于终端图标左侧）：`view.lx` 新增 `STATUS_GIT_LOG_SIZE=22`/`STATUS_ICON_GAP=6`/`STATUS_HOVER_GIT_LOG=2`、`status_git_log_shown`（仅本地 Git 仓库且非远端显示）、`status_git_log_hit`、`status_hover_at_ed` 与 `HitTarget::StatusGitLog`，状态栏右侧 action 分组新增 22×22 `<icon src="history" size="14">` 按钮（默认 `muted_foreground`、`git_log_visible` 或悬停转 `foreground`、悬停 8% 浅底）；`app.lx` 鼠标按下命中时先求布尔量再分派 `git_log_toggle`（避免借用冲突），移动/松开用 `status_hover_at_ed` 同步 hover，`HitTarget::StatusGitLog` 同样分派；`editor.lx::set_status_hover` 钳制 0..2；`interaction_check` 新增 `check_git_log_status_button`（仓库/非仓库显示命中、与终端图标不重叠、hover 区域、开/关像素变化、终端打开时点图标关闭终端并开日志）；同步 README、Winc 复刻设计稿 §52；`check-quick linc` 全绿（29.5s）、`lx check packages/linc` 43 项通过、文档 `--verify-output` 2 文件通过、关闭/打开无头快照复核 | wangmingfa | `feat/linc-git-status-icon` | 12-28 | `b80dc27` |
| Linc 对齐 Winc Git 工作流（Source Control 侧栏 + 底部 Git 日志面板 + 内联 blame 悬停/点击）：`git.lx` 新增 `git_log_branch_full`（`--exclude=refs/stash`）/`git_log_full`/`git_commit_body`/`git_commit_files`（numstat 增删统计）/`git_branches`（for-each-ref `%09` 制表符与 `sh_quote`）/`git_worktrees`/`git_stashes` 及 `GitCommitInfo`/`GitCommitFileInfo`/`GitBranchInfo`/`GitWorktreeInfo`；`editor.lx` 新增 `sidebar_git`/`git_log_visible`/`git_log_filter_focus`/`git_log_query`/`git_log_branch`/`git_log_scroll`/`git_commits`/`git_log_view`/`git_branches`/`git_worktrees`/`git_stashes`/`git_log_body`/`git_log_files` 与 `refresh_git_panels`/`git_log_toggle_action`/`git_source_control_action`/`open_git_log_for_hash`/`current_inline_blame_hash`/`set_inline_blame_hover`；`view.lx` 绘制 `SOURCE CONTROL` 侧栏（分支/更改文件/工作树/储藏/最近提交）与底部分支-提交筛选列表-详情三列 Git 日志覆盖面板、顶栏 `git_branch` 切换按钮和行尾内联 blame 悬停卡，新增 `viewport_lines_for_ed`/`git_log_panel_hit`/`inline_blame_hit_at`/`scm_rows`；`app.lx`/`keymap.lx`/`main.lx` 接入鼠标命中/悬停/滚轮/筛选焦点/无头 `GitLog*` 与 `InlineBlameHover` key；`keys.lx`/`palette.lx` 新增 `git_log_toggle`（`⌥⇧L`）/`git_source_control`（`⌥⇧G`），命令 47；`interaction_check` 新增 `check_git_panels`；同步 README、Winc 复刻设计稿 §49（§47 边界更新）；`check-quick linc` 全绿、文档 `--verify-output` 2 文件通过、无头快照三张复核；边界：提交文件列表未接双击提交差异、未做复制 hash/右键菜单/分支搜索/工作树切换与 stash 操作 | wangmingfa | `feat/linc-git-panels` | 12-28 | `73a4d33` |
| lxui `<transition>` 声明式属性过渡：`transition.lx`（`TransitionSpec`/属性位图 17 项/解析/缓动/白名单样式比较与按字段插值/`TransitionState` 轨道）+ `motion.lx::apply_transitions(state, root, now_ms, motion)`（布局前按路径 Id 推进，首帧落终态、目标变化从显示值补间、中途打断、中间态改写值树、终态不写、同帧幂等、`motion=false`/duration 0 立即到位、帧末清理、返回在途标志）+ `Widget.transition` + `<transition prop duration easing key>` DSL 标签（87→88，不产生布局节点）+ `examples/transition_demo` 与 `lxui.rs::transition_demo_covers_dsl_implicit_animation`；v1 不做 enter/exit/delay；同步 README/设计稿 §7.195/PROGRESS 351；验证 `check-quick lxui` 全绿、`transition_demo=ok`、`check-quick linc` 18 通过/2 既有沙盒失败、md `--verify-output` 通过 | wangmingfa | `feat/lxui-dsl-transition` | 12-28 | `f68efd7` |
| lxui `<hud>` DSL 标签绑定 + linc 改用 `<hud>`：`dsl.lx` 新增 `pub fn hud(...)`（`text` 优先/纯文本子节点/缺省 `-- FPS`，`theme` 缺省暗色，`overlay` 默认内嵌、true 按 `right`/`top` 默认 8/7 绝对定位悬浮并忽略指针，通用样式属性与 `style` 生效），标签总数 86→87；`hud_demo` 增加 `<hud>` 内嵌占位与 overlay 不挤压/定位/`ignores_pointer` 断言；`linc/view.lx::build_shell_hud` 改用 `<hud text="${hud_label(hud)}" theme="${theme}" overlay right="${HUD_RIGHT}" top="${HUD_TOP}"/>`；默认值改字面量规避跨模块常量在 split C 单元未声明（新增踩坑 `docs/pitfalls/lx-imported-const-default-param-v1.md`）；同步 lxui/linc README、lxui 设计稿 §7.194、Winc 设计稿 §46、PROGRESS 349；验证 `hud_demo=ok`、`interaction_check=ok`、`check-quick lxui linc` 绿、文档 `--verify-output` 与 `lx fmt --check` 通过 | wangmingfa | `feat/lxui-hud-dsl` | 12-28 | `26e131c` |
| Linc 侧栏展开/折叠动画 60fps 优化：`view.lx` 新增 `SidebarAnimCache`/`render_sidebar_anim_frame`（虚拟加宽无 chrome 底图横向裁切 + 左侧固定侧栏/右缘遮罩/透明顶栏含 HUD/状态栏局部叠加，干净像素条保存还原避免残影与整图克隆，送帧衬垫按 off 逐帧补足）；`app.lx` 空闲等待 16→15ms、动画 13ms 帧预算、完成当轮走快速最终帧，缓存签名覆盖尺寸/主题/文档/选区/滚动/工作区树，浮层/终端/预览/滚动条 hover 回退整帧；1440×900@2 快速帧 7–9ms（首帧约 53ms），中间帧/展开终帧逐像素 0 差异（折叠终帧 6/5.18M 像素差异），模拟重复点击 HUD 64 FPS 起、稳态 68–72 FPS；同步 linc README、Winc 设计稿 §54、PROGRESS 353、新增踩坑 `docs/pitfalls/linc-sidebar-anim-60fps-v1.md` 与索引 | wangmingfa | `perf/linc-sidebar-fps` | 12-28 | `61c838d` |
| Linc 状态栏终端图标入口 + 终端独立岛（参照 Winc）：`view.lx` 新增 `terminal_reserve(ed)` 与带 `ed` 的 `main_content_height`/`viewport_lines_for`/`editor_scroll_height`，`terminal_top` 去掉 1px 分隔线；主编辑岛背景高度扣掉终端占位，终端改为下方独立圆角岛（同宽 `main_island_width`、`rounded=ISLAND_RADIUS`、与主岛隔 `ISLAND_GAP=6` 窗口底色），`build_terminal_panel` 去 bg 改 `h_fill`；状态栏最右侧新增 22×22 终端图标按钮（`terminal` 图标 14px，可见/悬停前景色、否则弱色，悬停 8% 前景底），新增 `STATUS_TERMINAL_SIZE`/`status_terminal_hit`/`status_hover_at`/`STATUS_HOVER_*` 与 `HitTarget::StatusTerminal`，`Editor` 新增 `status_hover`/`set_status_hover`，`app.lx` 按下先判状态栏图标并 `dispatch_action("terminal_toggle")`，终端聚焦/鼠标上报/滚轮上报加 `y < workspace_height` 上界，主循环检测终端可见性变化重算 `set_viewport_lines`，`terminal_toggle_action` 隐藏时把焦点还给编辑器；`interaction_check` 新增 `check_terminal_island` 并更新 `viewport_lines_for` 调用；设计稿 §49、PROGRESS 349 | wangmingfa | `feat/linc-terminal-island` | 12-28 | `9746bb7` |
| lxui HUD 实时 FPS 组件 + Linc 右上角悬浮显示：新增纯 lx `packages/lxui/hud.lx`（`HudState` 500ms 窗口/12ms 最小帧间隔统计实时 FPS，仅显示整数变化时返回 true 供宿主按需重绘，首窗口前 `-- FPS`；`hud_embed`/`hud_embed_state` 流式胶囊可内嵌任意容器参与排布；`hud_overlay`/`hud_overlay_state`/`hud_overlay_top_right` 绝对定位 + `ignores_pointer` 悬浮角落不挤压其他区域且点击穿透；`hud_style` 随主题适配半透明胶囊与等宽文字）；新增 `examples/hud_demo` 与 `crates/lx/tests/lxui.rs::hud_demo_covers_fps_embed_and_overlay`；Linc `view.lx` 新增 `HUD_RIGHT=10`/`HUD_TOP=7`、`build_shell_hud`/`render_frame_hud`/`render_frame_cached_hud` 在壳树最上层叠加 HUD（原函数无 HUD 行为不变），`app.lx` 主循环持有 `HudState` 每轮 `hud_tick` 仅文本变化重绘；`interaction_check` 新增 `check_hud_overlay`（50 FPS、渲染差异仅在右上角 HUD 区域且其余像素逐像素一致）；同步 lxui/linc README、lxui 设计稿 §7.193、Winc 复刻设计稿 §46、PROGRESS 347；验证 `hud_demo=ok`、`interaction_check=ok`、`check-quick lxui linc` 绿（136.9s）、GUI 8s 冒烟进入事件循环 | wangmingfa | `feat/lxui-hud` | 12-28 | `69f0861` |
| Linc 会话恢复首帧 `string index out of bounds` 崩溃修复 + 语言 panic 输出源码位置：修复 `packages/linc/syntax.lx::tokenize_line_in` 在行尾恰好为 `//` 时抢先读取 `line[i + 2]` 判断 `///`/`//!` 的越界（会话恢复打开 `packages/linc/main.lx` 第 2 行正是 `//`，首帧语法高亮触发），改为先判 `i + 2 < n`，`model_check` 增加 `tokenize_line("//")`/`"///"` 回归；`codegen.rs` 发射 `LX_LOC(span)` 占位符并经 `rewrite_splitout_panic_locs` 用 `loc(span)` 替换为 `"文件", 行号`，运行时新增 `lx_panic_die_at`/`lx_panic_die_lx_at`/`lx_panic_raise_at` 与 thread-local 位置，未捕获 panic 在消息后输出第二行 `  at 文件:行号`，线程/任务句柄保留位置重抛，覆盖字符串下标/切片、Vec/Slice/RawBuf 下标、Map 缺键、`match` 无匹配分支、整数除零/溢出、`panic(msg)`、`Option/Result::expect`、`div_ceil`/`rand_range`/`read_file_or_panic`，`catch(e)` 载荷与退出码不变；新增 `crates/lx/tests/panic_location.rs` 4 例；真实会话隔离副本启动 `lx run packages/linc` 完整进入事件循环，`model_check=ok`、`interaction_check=ok`、`lx check packages/linc` 43 项通过、定向 Rust 测试与格式检查全绿；同步设计稿 §34、错误路径设计稿 §12.1/§14、PROGRESS 341 | wangmingfa | `fix/panic-location` | 12-28 | `27ad839` |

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
