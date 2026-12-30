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
| `.lxpkg` 预编译包 MVP：`lx pack` 打包纯 Lx 单文件库为接口 stub（`#[lxpkg]` 无体声明，支持 `T raise E` 返回）+ host 预编译对象归档（`LXPACK1` + FNV 校验、ABI 指纹/目标平台校验），`lx.toml` 支持 `alias = { lxpkg = "path" }` 抽取缓存（别名须等于包名），split/非 split 链接路径接入预编译对象与内容哈希链接键，`--locked` 锁文件记录 `lxpkg`/`hash`；新增 `crates/lx/tests/lxpkg.rs` 4 例与设计稿 `docs/design/流星语言lxpkg预编译包设计-v1.md`；限制：单文件纯库、无 deps/ffi/泛型/trait/全局/跨平台/远程下载 | wangmingfa | main | 12-29 | 本提交 |
| lx 构建提速第三轮 + 汇总记录：split 单元缓存 `content_hash` 改 128 位 SipHash（`content_hash_bytes`）、`encode_index_hashes` 避免重复哈希并移除 `sha2` 依赖；`put_split` 后台线程与写 C/编译重叠；`build_split_files` 按 C 文本大小 LPT 派发并回填原下标；`icon_paths_cpui*` 生成 noopt；sema OrElse `accesses` 回滚改截断；同步 `docs/pitfalls/lx-build-linc-speed-v1.md` 与索引；全量 `cargo test -p lx --bin lx` 793 passed、`or_else`/`try_move`/`incremental_build`/`hot` 全过；冷构建 23.68s→21.37s | wangmingfa | main | 12-29 | 本提交 |
| Linc 全局顶栏分支菜单搜索与分组（参照 WebStorm）：菜单滚动复用 lxui `<scroll>`（`scroll_both="false"` 同步关闭横向滚动条）、分支菜单加顶部自动聚焦搜索框/操作项（更新项目、提交、推送、新建分支）/最近·本地·远程·标签可折叠分组、`git_branch_menu_refs_command` 与异步更新/推送任务；`interaction_check::check_global_bar` 回归；同步 README、设计稿 §97、PROGRESS 405 | wangmingfa | `feat/linc-global-menu-search` | 12-29 | 本提交 |
| Linc 下拉菜单限高与滚动：`tab_menu_rect` 上下不足时按空间较大侧限高；`TabMenuState` 增加 `scroll` 偏移、`scroll_by`/`ensure_hover_visible` 与按偏移的行命中；`tab_menu_overlay` 裁剪滚动内容并绘制细滚动条；`app.lx` 面板内滚轮滚动菜单（面板外吞掉不穿透）、键盘 ↑↓ 自动滚动；`Editor.window_w/window_h` 同步；`interaction_check` 增补通用 40 项与全局顶栏 30+ 分支的限高/滚轮/命中/键盘自动滚动断言；同步 README、设计稿 §93、PROGRESS 404 | wangmingfa | `fix/linc-global-menu-scroll` | 12-29 | 本提交 |
| Linc 岛间隙拖拽调整面板尺寸：`Editor` 新增侧栏/终端/Git 日志尺寸与拖拽态；`view::layout` 新增动态尺寸、`island_gap_kind`、`resize_island_from_drag` 与钳制；`HitTarget::IslandResize` + `app.lx` 鼠标拖拽同步视口/PTY；壳/滚动条/侧栏动画/标签栏/行命中全部切动态几何；`interaction_check::check_island_gap_resize` 回归；同步 README、设计稿 §96 | wangmingfa | `feat/linc-island-resize` | 12-29 | 本提交 |
| Linc 岛间隙拖拽热区指针样式：`lxpf::window` 新增 `CURSOR_*` 与 `window_set_cursor(_current)`（macOS `NSCursor`）；`view::layout::island_gap_cursor` 映射左右/上下箭头；`app.lx` `LincState.cursor_style` + `linc_sync_cursor` 在鼠标事件/拖动/失焦时同步系统指针；`interaction_check::check_island_gap_resize` 补映射断言；同步 README、设计稿 §99 | wangmingfa | `fix/linc-island-resize-cursor` | 12-29 | 本提交 |
| Linc 侧栏头部按钮换位贴边：文件/Git 切换胶囊移到左侧贴边（`SIDEBAR_VIEW_X=12`、`SCM_TOGGLE_X=38`），折叠按钮移到侧栏右缘贴边（`chrome_toggle_x(ed)` 随侧栏宽度动态定位，收起回 `CHROME_TOGGLE_X=70`，过渡随进度插值）；渲染与 `chrome_toggle_hit(ed,x,y)`/hover/drag/hit_test 同步；`interaction_check::check_immersive_chrome` 回归；同步 README、设计稿 §104 | wangmingfa | `fix/linc-sidebar-header-swap` | 12-29 | 本提交 |
| Linc WebStorm 风格全局顶栏（项目名/分支名常驻与切换）：新增 `GLOBAL_BAR_H=36` 独立最上层全局栏与交通灯 y=18，第二层顶栏与两座岛整体下移 36pt；新建 `@view::chrome::global_bar` 自适应项目/分支胶囊、命中与菜单浮层，复用 `TabMenuState`；`@recent` 最近工作区持久化、`lxpf` 目录选择/当前可执行文件、`@git` checkout 命令与 `editor.lx` 以 `GIT_TASK_GLOBAL_BRANCHES`/`GIT_TASK_GLOBAL_CHECKOUT`（`lxui::task`）异步分支刷新/checkout、`PALETTE_NEW_BRANCH` 输入浮层、新窗口切换项目；`interaction_check::check_global_bar` 回归并修正旧几何断言；同步 README、设计稿 §89、PROGRESS 402 | wangmingfa | `feat/linc-global-bar` | 12-29 | 本提交 |
| Linc 拖选文本低 FPS 修复：选区背景每行固定透明占位 + 选区容器/当前行淡底色始终占位，避免跨行拖选打乱 paint 列表；`lxui::damage` 脏区改多矩形合并 + 逐个裁剪重绘，避免选区行与底部状态栏两处脏区并成整窗包围盒；真实窗口拖选 HUD 17→48 FPS；同步 README、设计稿 §84、PROGRESS 395、踩坑 `docs/pitfalls/linc-selection-fps-damage-v1.md` | wangmingfa | `perf/linc-select-fps` | 12-28 | 本提交 |
| 修复统一运行时滚轮事件漏填鼠标坐标导致所有面板无法滚动：`lxui/app_runtime.lx::run_window_loop` 的 `EVENT_SCROLL` 分支补 `mouse_x/mouse_y = event_mouse_x/y(window)`（原为 0 命中 `WHEEL_REGION_NONE`，只剩滚动条闪烁）；真实窗口 CGEvent 复测侧栏滚动恢复；同步 README、设计稿 §82、PROGRESS 393、踩坑 | wangmingfa | `fix/lxui-scroll-mouse-pos` | 12-28 | 本提交 |
| Linc 高内存问题排查与修复：定位启动 blame 输出逐行 O(n²) 拼接产生约 2.7GB 中间字符串，且被 lx GC 函数级 keepbuf 兜到返回导致阈值抬到 3.68GB；`git.lx::parse_shell_output` 改 `Vec<str>.join`、`read_and_close_proc` 改 `chunks.join`，无头 committed/peak 3.08GB→118MB，真实窗口空闲 footprint 约 99MB 稳定；`check_git_integration` 补 3000 行输出回归；同步 README、设计稿 §79、PROGRESS 390、踩坑文档 | wangmingfa | `fix/linc-git-output-memory` | 12-28 | 本提交 |
| Linc 提交详情「所在分支」链接蓝优化：新增 `theme.lx::link_color(name, theme)`（暗色 `#7aa2f7` / 亮色 `#2563eb` / 高对比度沿用主题黄色 `accent`），`git_log_detail_meta` 改用该语义色，替换深色背景下偏暗的 `#3b82f6`；`check_syntax_colors` 补三主题断言；同步 README、设计稿 §73、PROGRESS 378；`interaction_check=ok`、`check-quick.sh linc` 全绿 | wangmingfa | `fix/linc-gitlog-link-color` | 12-28 | 本提交 |
| Linc Git 日志滚轮速度对齐编辑区 + 提交说明内联分支标签：`wheel_scroll_rows` 改按编辑区 `LINE_HEIGHT` 像素步长折算各列行高（提交 1.95/分支 2.13/详情 2.46 行每格，修复固定 3 行/格偏快），`app.lx` 传 `LINE_HEIGHT`；提交行移除固定 92pt 分支标签列，改为说明+内联标签 w_fill（无标签占满、有标签按实际宽+6pt 扣减，`git_log_subject_room` 统一计算），作者/时间列保持对齐；`check_scroll_and_clipboard_classification` 更新换算与列宽回归；同步 README、设计稿 §72、PROGRESS 373、踩坑二次修正；`interaction_check=ok`、`check-quick.sh linc` 全绿 | wangmingfa | `fix/linc-gitlog-wheel-subject` | 12-28 | 本提交 |
| Linc Git 日志面板快速滚轮直接到底修复：根因是 Git 日志三列按行索引滚动却把像素步长 `v_step`（一格约 63px）当行数传入；`scroll.lx` 新增 `wheel_scroll_rows`（每格 3 行/Alt 5 倍、触控板像素/行高折算），`app.lx` 按分支 22/提交 24/详情 19 行高用独立 `git_log_scroll_acc` 累积小数行，且 Git 日志/终端不再喂共享 `scroll_acc`；`check_scroll_and_clipboard_classification` 补换算与累积回归；同步 README、设计稿 §71、PROGRESS 371、踩坑 `docs/pitfalls/linc-git-log-wheel-rows-v1.md`；`interaction_check=ok`、`check-quick.sh linc` 全绿 | wangmingfa | `fix/linc-git-log-wheel-rows` | 12-28 | 本提交 |
| Linc 设置弹窗 Retina 2x 滚不到底修复：`view.lx::build_settings_modal` 透传窗口 `scale`，`scroll_y` 改为逻辑偏移×scale 的物理像素（对齐编辑区 `v_px`/侧栏 `sb_offset_px`），滚动状态/上限/滑块/键盘/滚轮/拖拽仍用逻辑 pt；`check_settings_dialog` 新增 2x 渲染底部 24pt 留白像素与 1x 卡底一致的回归（旧实现失败）；同步 README、设计稿 §69 修正条、PROGRESS 369、踩坑 `docs/pitfalls/linc-settings-scroll-y-physical-scale-v1.md`；`interaction_check=ok`、`check-quick.sh linc` 全绿 | wangmingfa | `fix/linc-settings-scale-scroll` | 12-28 | 本提交 |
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
| P2 | Linc 设置弹窗剩余设置页：外观页（导航/字体）与快捷键页（键位方案选择/搜索/行内编辑/解绑/还原/冲突校验/写回 `~/.linc/config.json`）已分别于 12-29 落地；剩余 Winc 设置其它分类页（编辑器/终端等，按需） | 中 | `packages/linc/settings.lx`、`packages/linc/view/panels/settings.lx`、`packages/linc/app.lx`、`packages/linc/editor.lx`、`packages/linc/keys.lx` | 12-28 登记；12-29 快捷键编辑与外观页完成；验收：其余设置分类可切换，现有外观/快捷键行为与回归保持 |
| P2 | Linc 其余同步 Git 操作迁到 `lxui::task`：`Editor::new`/`refresh_git` 的 `git status` 与整文件 `git blame` 同步路径、保存/外部重载触发的同步 blame、提交动作与 diff 等仍在 UI 线程同步等待，违反「UI 线程不做耗时操作」标准 | 中 | `packages/linc/editor.lx`、`packages/linc/git.lx`、`packages/linc/app.lx`、`packages/linc/view.lx`、`packages/linc/examples/interaction_check/main.lx` | 12-29 更新：Git 日志/详情/blame 异步调度与 Source Control 侧栏 status/worktrees/stashes/latest 已迁 `lxui::task`；剩余同步路径沿用 `spawn_process_task`/全局 `UiTasks<Editor>` 逐个迁移，保持 `interaction_check` 与快检全绿 |
| P1 | `Box<T>` 补全字段访问与 `*b` 解引用：支持具体 `Box<T>` 的解引用读/移出、`b.field` 自动解引用与部分移动记账、`&*b`/`&mut *b` 借用、`b.method()` 自动解引用，并保证移空/部分移动后析构不重复；`Box<dyn Trait>` 仍只走 trait object 方法分派。当前 `*b` 报 `LX0228`、`b.field` 报 `LX0208`、`b.method()` 报 `LX0220`，递归结构 `Node { next: Box<Node>? }` 构造后无法访问载荷 | 中 | `crates/lx/src/sema.rs`、`crates/lx/src/codegen.rs`、`tests/core/`、`docs/tutorial/12.traits.md`、`docs/tutorial/17.resources.md`、`docs/design/SPEC-CORE.md` | 12-30 讨论登记：`Box<T>` 作为拥有式堆指针目前只完成装箱/装箱成 `dyn`/析构，具体类型不可用且卡住递归数据结构；补齐前先钉死移动与析构语义（Copy 读出、非 Copy 移出后 Box 置空、部分移动、`*b =` 整体赋值可后置），不放开 `Box<dyn Trait>` 字段/普通解引用。验收：递归 `Box<Node>` 构造/遍历/修改/默认析构用户 `drop` 恰一次、移动后不二次析构、字段/方法/借用路径测试、文档与 `22.reference.md`/SPEC 同步 |
| P2 | 循环标签 `break 'outer` / `continue 'outer`：给 `loop`/`while`/`for` 增加标签，`break`/`continue` 默认仍指向最内层循环，带标签时只解析到对应的具名循环；未定义/重复活跃标签报错，`match` 臂内同样生效；重点保证跨层退出时逐层执行中间块 `defer`、局部量 `drop`、GC 根与临时清理，`continue 'outer` 正确清理内层后进入外层下一次迭代；带值 `break` 仅允许在目标 `loop` 作表达式且沿用现有规则。属纯增量控制流表达力，优先级排在 `Box<T>` 之后、`while let` 之前 | 中 | `crates/lx/src/lexer.rs`、`crates/lx/src/parser.rs`、`crates/lx/src/ast.rs`、`crates/lx/src/sema.rs`、`crates/lx/src/lower.rs`、`crates/lx/src/codegen.rs`、`tests/core/`、`docs/tutorial/07.control-flow.md`、`docs/design/SPEC-CORE.md` | 12-30 讨论登记：嵌套循环提前退出目前只能加标志位、多层 `if` 或抽函数 `return`；语法可用 `'outer:` 与 `'outer`，注意与 `'x'` 字符字面量消歧。验收：两层/三层循环 `break`/`continue` 带标签与普通跳转互不干扰、中间层有 `defer`/用户 `drop` 时按由内到外执行恰一次、未定义/重复标签负向诊断、文档与 `22.reference.md`/SPEC 同步 |
| P2 | `pub use` 模块重导出：支持 `pub use path;` / `pub use path as Name;` 把具名项以稳定公共路径重导出，作为 `lib.lx`/上层模块的公共 facade，解耦外部 `use` 路径与内部文件布局（`lxui`/`linc` 等大包尤其需要）。第一版只做单项重导出（函数/struct/enum/trait/常量/类型别名），不做 glob、不批量导入模块；被重导出项必须 `pub`（否则 `LX0277`），重导出只是别名、不复制类型身份或符号，并处理循环重导出/重名冲突及 modnames/LSP/docgen/前端缓存识别；短期不实现前至少不能把 `pub use` 静默当成无导出效果 | 中 | `crates/lx/src/parser.rs`、`crates/lx/src/ast.rs`、`crates/lx/src/sema.rs`、`crates/lx/src/modnames.rs`、`crates/lx/src/lsp.rs`、`crates/lx/src/docgen.rs`、`crates/lx/src/fcache.rs`、`tests/core/`、`docs/tutorial/02.syntax.md`、`docs/design/SPEC-CORE.md` | 12-30 讨论登记：当前 `use` 只是模块私有绑定，`pub use` 尚无真正导出语义；随着 `lxui`/`linc` 拆文件，消费者被迫依赖叶子模块物理路径，重构文件就会破坏外部导入。验收：跨模块与跨包依赖方可经重导出路径导入并使用项、原始定义路径仍可用且类型/符号身份一致、私有项/循环重导出/重名冲突诊断清晰、`pub use ... as ...` 别名不泄漏原名、文档与 `22.reference.md`/SPEC 同步 |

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
| 折叠省略号胶囊背景连续化与配色修正：`lxui/paint.lx::paint_rich_text` 按 span 合并同一背景的连续字形为单个圆角矩形（修复 `...` 三个圆角块拼接露底，兼容 RTL/换行/焦点环），`linc/view/editor.lx` 背景由半透明前景改实心 `theme.secondary`；`interaction_check` 增加接缝上下边缘像素断言；同步 README、设计稿 §113 | wangmingfa | `fix/linc-fold-ellipsis-bg` | 12-29 | 本提交 |
| Linc 插件通用扩展点 + 内置 `package-scripts` 插件（参照 WebStorm scripts 运行按钮）：新增 `editor/setGutterActions`（按插件+路径发布 gutter action、空/关闭/崩溃清理、动态 2 列操作槽、绿色 play 图标、悬停 tooltip、点击经 `commands/execute` 透传 args/context）、`tasks/run`（显式 argv 启动终端任务）、修复文档事件按插件独立追踪（晚初始化插件也收到 didOpen）、内置插件发现 `$LX_PACKAGE_ROOT/plugins`（入口缺失静默跳过）；lx 编写 `packages/linc/plugins/package-scripts`（packageManager > lock 优先级 pnpm>yarn>npm > 默认 npm，常驻按钮点击执行 `pm run <script>`），产物 gitignore；新增 `examples/package_scripts_check` 协议回归与 `linc_package_scripts_plugin_protocol`，扩展 `plugin_check`；同步 README、设计稿 §111 | wangmingfa | `feat/linc-plugin-gutter-actions` | 12-29 | 本提交 |
| lx 构建提速第四轮：开发构建 clang 参数分级——`lx.toml` 支持 `[dev] opt_o0` 冷模块列表；声明该配置的包在 `lx run`/`lx dev` 默认 `-O1` 上追加 `-fno-inline-functions`，命中冷模块单元逐单元降 `-O0` 且 unit flags 进对象键，运行库固定 `-O1`、FFI 与生产构建不变；linc 配置保守冷模块集合并排除 png/terminal/git/settings 等交互模块；冷构建 21.37s→17.90s、无头截图哈希一致；新增 manifest/buildcfg 单测，`cargo test -p lx --bin lx` 795 passed，`unwind_volatile`/`incremental_build`/`hot`/`bench_cli` 全过；同步 `docs/pitfalls/lx-build-linc-speed-v2.md` | wangmingfa | main | 12-29 | 本提交 |
| Linc 接入 `lxui::task` 通用耗时任务 API + 支持 `UiTasks<C>` 全局持有：`task.lx` 新增 `new_ui_tasks_empty<C>()`/`cancel_key`/`active_count`；`crates/lx/src/codegen.rs` 支持跨包泛型结构体全局类型解析与无参泛型返回值期望推断；`editor.lx` 以全局 `g_linc_tasks: UiTasks<Editor>` + 8 个进程任务回调替换 `AsyncJobs`/`GIT_ASYNC_SLOT_*`/generation 状态机（分支/提交/详情/blame/status/worktrees/stashes/latest），`Editor::new` cancel_all 隔离旧任务；`interaction_check=ok`、`task_demo=ok` | wangmingfa | `feat/lxui-task-global` | 12-29 | 本提交 |
| Linc 状态栏设置按钮 + 设置弹窗外貌页（参照 Winc，字体可修改）：终端图标右侧新增 gear 设置按钮与 `HitTarget::StatusSettings`；设置导航新增外观页（默认）与快捷键页，外观页六组 Winc Appearance 布局（主题/浅色主题/深色主题/字体/界面/背景，其余占位）；字体族下拉/字号 10..16/字重 100..900 可交互，`textfont.lx::apply_ui_font_settings` 原地重注册界面字体、`ui_text_size` 缩放 UI 文本；同步 README、Winc 复刻设计稿 §87、PROGRESS 401；`lx check packages/linc`、`interaction_check=ok`、`model_check=ok` | trae-agent | `feat/linc-settings-appearance` | 12-29 | 本提交 |
| Linc 终端公共底色 + 滚动条显示 + 命令后提示符延迟修复：`theme.lx::panel_background` 统一编辑区/侧栏/Git/终端/浮层底色并由 `terminal_paint_sync(term, bg)` 传入；`set_scroll_hover` clamp 7 修滚动条不显示；`app.lx::tick_terminal_pumps` 每帧排空 PTY 修 500ms 提示符延迟；回归 + 文档/踩坑同步 | trae-agent | `fix/linc-terminal-panel-bg` | 12-28 | 本提交 |
| Linc 终端统一背景与滚动修复：终端岛统一 One Dark `#1e2127` 底色；移除 `<scroll>` 假滚动条，新增终端自定义纵向滚动条（hover 显示、轨道点击/拖动、`SCROLL_HOVER_TERMINAL=7`、`terminal_panel_set_scroll`）；修复滚轮方向（`terminal_wheel_lines` 向上为正）；`interaction_check::check_terminal_scroll` 回归；踩坑记录 + 文档同步 | trae-agent | `feat/linc-terminal-bg-scroll` | 12-28 | 本提交 |
| Linc 终端文本样式对齐 Winc：`lxui::paint` 新增 `PaintCmd` 样式字段与 `painter_draw_text_styled`/`draw_text_styled_at`；`terminal_paint.lx` 改等宽粗体（0.4pt 补差对齐 7.6pt cell）+ SGR 粗/斜/下划线/删除线 + Winc/One Dark 调色板与 `#1e2127/#abb2bf` 背景前景；`interaction_check::check_terminal_text_style` 像素回归；同步文档 | trae-agent | `feat/linc-terminal-style` | 12-28 | 本提交 |
| Linc 关闭标签卡顿修复：内联 blame 改为后台窗口加载：`app.lx` 送帧前改调 `Editor.schedule_git_blame`，以光标为中心 240 行 `git blame -L` 经 `async_jobs` slot 4/generation 后台加载并在 `poll_async_jobs` 应用；`git.lx` 新增范围命令/解析与 `GitBlame.base_line`、`check_async_blame_on_tab_close` 回归；同步 README、设计稿 §80、PROGRESS 391 | wangmingfa | `fix/linc-tab-close-lag` | 2026-12-28 | 本提交 |
| Linc 标签页右键菜单能力公共化：把通用菜单数据模型/状态机/几何命中/键盘导航/浮层渲染集中在公共 `tab_bar.lx`，不含具体菜单项与动作码；编辑器文件标签菜单项/动作常量/相对路径/执行逻辑留在 `editor.lx` 业务，`Editor.tab_menu: TabMenuState`；`view.lx::build_tab_menu` 委托 `tab_menu_overlay`，删除 `tab_menu.lx`；`interaction_check::check_tab_context_menu` 新增自定义动作码 101/103 解耦回归；同步 README、设计稿 §79、PROGRESS 390 | trae-agent | `feat/linc-tab-menu-common` | 12-28 | 本提交 |
| Linc 终端优化（参照 Winc）：默认 shell 改为 terminal.shell > $SHELL > /bin/sh 且未显式覆盖时以登录 shell -l 加载 starship；抽离公共标签栏 tab_bar.lx 供编辑器顶栏与终端多标签复用；终端多标签新建/切换/关闭（独立 PTY、后台持续 pump、活动索引修正、OSC/shell/ssh 标题、鼠标/键盘/IME/滚轮路由）；lxpf 修复 PTY terminate 竞态（pid+进程组信号与有界 WNOHANG 回收）；同步 linc README、Winc M7 设计稿、踩坑 pty-terminate-race-v1；linc.rs 两例 + interaction_check::check_terminal_tabs 回归 | trae-agent | `feat/linc-terminal-tabs` | 12-28 | `ddd0c2aa` + `3e9dd72d` |
| Linc 标签关闭 × 常显与悬停底色反馈：所有标签常显 18×18 关闭按钮，`tab_width_for` 统一计入关闭按钮宽度、`tab_close_hit` 遍历全标签；悬停时关闭按钮加前景 12% 透明圆角底并提亮 × 图标（`Editor.tab_close_hover` + `app.lx` 事件同步）；`check_immersive_chrome` 补命中与像素回归；同步 README、设计稿 §76、PROGRESS 384 | wangmingfa | `feat/linc-tab-close-always` | 2026-12-28 | 本提交 |
| Linc 标签页右键菜单（横线分组 + 键帽提示 + 键盘导航）：新建 `tab_menu.lx` 承载数据/几何/命中/相对路径；`editor.lx` 三组 10 项 + 2 条横线（无分类标题行）（标签：关闭/关闭其他/关闭右侧/关闭全部；文件：保存/复制路径/复制相对路径；已关闭：重新打开）动态启用态与键帽；`view.lx::build_tab_menu` 浮层；`app.lx` 右键打开/切换、悬停/点击、外部/Esc 关闭、滚轮/IME/按键模态守卫；`keymap.lx::handle_tab_menu_key`；`interaction_check::check_tab_context_menu` 回归；同步 README、设计稿 §75、PROGRESS 383 | wangmingfa | `feat/linc-tab-context-menu` | 2026-12-28 | 本提交 |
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
| Linc 设置弹窗首版（⌘, 只读快捷键页，参照 Winc）：新建 `settings.lx`（800×560 卡片/六组 57 行/中文标题/全绑定标签/几何钳制），`keys.lx` 新增 `settings` 动作 `⌘,`（action 54/已知 56/默认绑定 48），`palette.lx` 命令 48，`app.lx` 原生菜单 `Settings...` 与设置态 IME/鼠标（关闭/滚动条拖拽/遮罩）/滚轮路由，`editor.lx` 设置状态与只读模态守卫，`keymap.lx` Esc/⌘W/方向/翻页/Home/End，`view.lx` 设置模态渲染与命中（scrim、卡片、导航、标题、关闭、滚动列表、分组/键帽/分隔线、滚动条），`main.lx --keys` 新增 Settings*，`interaction_check::check_settings_dialog` 回归；同步 README、Winc 设计稿 §69、PROGRESS 366；`lx check packages/linc`、`interaction_check=ok`、`check-quick.sh linc` 全绿，文档 `--verify-output` 通过 | wangmingfa | `feat/linc-settings-shortcuts` | 12-28 | 本提交 |
| 开发环境热重载 M2 基础：`lx::hot` 快照编码层：新增 `core/hot.lx` 仅以 `lx::hot` 注入（新增保留根 `lx`/`HOT_SOURCE`，`module.rs` 两条展开路径与 prelude/LSP 同步，不暴露 `core::hot`）；小端 TLV `Encoder`/`Decoder`（bool/i64/u64/f32/f64/str/bytes/object/seq/set/map/enum/option/ref、按字段名读取/未知跳过/缺失 None）、`HotError`、`encode_snapshot`/`decode_snapshot`（`LXHOT001`+version）、`ResourceId`/`ResourceRegistry`；`codegen.rs` 运行时新增 `static inline` f32/f64 位模式 helper；新增 `tests/core/hot_core.lx` 与 `crates/lx/tests/hot.rs` 2 例覆盖复用/整段 core 路径；同步 SPEC v1.35 §6.23、README、`22.reference.md`（重生成）与 `CORE_HOT` 分层；`check-quick hot doc_core_subset lx_prelude_reuse` 全绿（17.6s）；边界：编译器类型描述符/自动编解码、`lx-dev-host`、共享库热模块/lxui 热运行时与 Linc `run_window` 迁移未开始 | wangmingfa | `feat/lx-hot-core` | 12-28 | `89f8aeb` |
| 开发环境热重载 M1：通用 `lx dev` supervisor：新增 `crates/lx/src/dev.rs`（`lx dev` 监视入口包与本地 path 依赖的源码/清单，防抖增量构建临时产物，构建失败保留旧进程，成功回收旧子进程组并重启，快速退出不循环重启，SIGINT/SIGTERM 清理并解除继承屏蔽掩码，日志含构建耗时/重启次数/PID）；`main.rs` 接入 `dev` 子命令与 USAGE；新增 `crates/lx/tests/dev_cli.rs` 4 例覆盖用法错误/重载与失败保留/快速退出/path 依赖与信号回收；同步 README、PROGRESS 363；`bash scripts/check-quick.sh dev_cli` 全绿（4 passed） | wangmingfa | `feat/lx-dev-hot-reload` | 12-28 | `9d8d504` |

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
