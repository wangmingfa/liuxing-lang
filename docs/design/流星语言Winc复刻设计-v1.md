# 流星语言 Winc 复刻设计-v1

> 项目名：Linc（取自 lx + Winc，L + INC），当前包路径为 `packages/linc/`；本稿文件名沿用复刻设计标题，文中的 Winc 指上游复刻目标。

> 状态：第一阶段（垂直切片）启动中，2026-12-22。
> 上游基线：<https://github.com/DEEIX-AI/Winc> `dev` 分支 `835384e`（2026-12-21
> `Merge pull request #2461 ... font-menu-preview`），此时 `crates/` 下 21 个 crate、
> 1584 个 `.rs` 文件、约 54.5 万行 Rust。
> 目标：在 `packages/linc/` 中用流星语言 + `lxui` 分阶段复刻 Winc 桌面编辑器的核心体验；
> **界面尽可能使用 `ui` DSL 编写**，只有 DSL 当前覆盖不到的能力才直接落到 `lxui` 的
> Widget/Style/布局 API，并在本文档与 `.agents/TASKS.md` 记录缺口、在对应代码位置留 `TODO`。

上游体量远大于单个里程碑，不可能一次照搬。本文档采用「先垂直切片打通数据流，再按
上游 crate 职责逐层补齐」的策略：每一阶段都必须有可运行示例、回归测试与明确的边界说明，
不把「能编译」当成「功能完成」。

## 1. 复刻范围与非目标

### 1.1 目标形态

- 一个用流星语言实现的桌面代码编辑器（包名 `linc`），具备多文件工作区、标签页、文件树、
  编辑区、状态栏、命令面板、主题与设置。
- 核心编辑能力优先对齐 Winc：文本缓冲、字符/选区模型、插入/删除、撤销/重做、查找替换、
  语法高亮、项目搜索、快速打开。
- 后续逐步补齐：LSP、外部格式化、Git 集成、预览（Markdown/图片/SVG/PDF/Office/表格）、
  内置终端、SSH remote、Vim 模式、插件系统。

### 1.2 非目标（第一阶段）

- 不直接搬运上游 Rust 代码或依赖 Rust 运行时；按职责在 lx 中重写，参考上游语义与交互。
- 不在第一阶段追求像素级像素复刻、完整键位表、插件兼容或全语言语法。
- 不阻塞在平台窗口宿主上：`lxpf`/`lxui` 目前缺少完整桌面事件循环与输入法能力，第一阶段
  提供无头渲染（headless snapshot）与模型/视图测试；交互窗口作为后续阶段接入。

## 2. 上游 crate 与流星模块映射

| 上游 crate | 职责 | 流星模块（`packages/linc/`） | 阶段 |
| --- | --- | --- | --- |
| `winc-core` | 文本缓冲、选区、编辑事务、撤销/重做、基础搜索 | `text.lx`、`selection.lx`、`editing.lx`、`document.lx`、`search.lx` | M1 |
| `winc-syntax` | 词法切分、语法高亮、语言配置 | `syntax.lx`（LX 完整支持：跨行状态机覆盖嵌套块注释/三引号串/模板串插值/属性/文档注释/全量关键字/类型/内建值） | M1 / M3 |
| `winc-search` | 文件内/项目内搜索替换、快速打开与命令面板 | `search.lx` + `workspace.lx` + `palette.lx` | M1 / M3 |
| `winc-config` / `winc-theme` / `winc-keymap` | 配置、主题、键位 | `config.lx`、`theme.lx`、`keymap.lx` | M3 |
| `winc-editor` | 文档状态、编辑器协调、命令与缓冲区管理 | `document.lx`、`workspace.lx`、`editor.lx` | M1 / M2 |
| `winc-app` | 桌面应用壳、菜单、面板、命令面板、状态栏 | `view.lx`（`ui` DSL）、`app.lx`、`main.lx` | M1 / M2 |
| `winc-layout` / `winc-typeset` | 分屏布局、文本排版 | 复用 `lxui` 布局与文本度量；缺口回写 lxui | M2 |
| `winc-lsp` | 语言服务器客户端 | `lsp.lx` | M4 |
| `winc-backend` / `winc-server` | 远程/SSH 后端 | `remote.lx` | M7 |
| `winc-preview` | Markdown/图片/SVG/PDF/Office/表格预览 | `preview.lx` | M6 |
| `winc-pty` | 内置终端 PTY | `terminal.lx` | M7 |
| `winc-vim` | Vim 模式 | `vim.lx` | M7 |
| `winc-emoji` / `winc-i18n` / `winc-watch` / `winc-version` | emoji、国际化、文件监视、版本信息 | emoji/i18n/version 按需拆小模块；`winc-watch` → `watcher.lx` + `lxpf::watch` | M3+（文件监视 M3 第七批已落地） |

模块命名以职责为准，不要求与上游 crate 一一同构；上游仅作语义与交互参照。

## 3. 分阶段计划

### M1：无头垂直切片（本批）

目标：用纯 lx 模块打通「打开文件 → 文本缓冲/选区/编辑事务/撤销重做/搜索/词法着色 →
`ui` DSL 视图 → 布局/渲染/PNG 快照 → 回归测试」的端到端链路。

- `packages/linc/` 包：`lx.toml`、`lib.lx`、`main.lx`。
- `text.lx`：`Position`（行/字符列）、`TextBuffer`（行数组、UTF-8 按码点列转换、插入/删除、
  位置前后移动、全文导出）。
- `selection.lx`：`Selection`（锚点/光标、归一化、比较、选区范围）。
- `editing.lx`：`Change`/`Transaction`/`History`，撤销/重做栈，新编辑清空 redo。
- `document.lx`：文档状态、插入/删除、选区替换、撤销/重做、保存/脏标记、查找替换入口。
- `search.lx`：非重叠子串查找、替换全部计数。
- `syntax.lx`：LX 完整词法——`tokenize_line_in` 带 `SyntaxState` 跨行状态机（嵌套块注释 `/* */`、`"""` 三引号串、反引号模板串含 `${}` 插值、`#[...]`/`#![...]` 属性、`///`/`//!` 文档注释），加全量关键字（fn/let/mut/.../spawn*/task_group/blocking 等）、内建值（true/false/Some/None/Ok/Err/self/Self）、类型名（i8..usize/f32/f64/bool/char/str/Vec/Map/Set/Option/Result）与数字（0x/0b/0o 与 i8..f64 后缀），为高亮着色提供
  稳定的 token 流与字节区间。
- `workspace.lx`：已打开文件集合、活动文件与根目录直接子项 `tree`（M2 起由 `core::file::list_dir` 扫描）。
- `view.lx`：用 `ui` DSL 声明应用壳（菜单栏、侧栏、标签、编辑行、状态栏），
  经 `lxui` 布局/绘制输出位图；PNG 快照可落盘。
- `main.lx`：CLI 演示入口：`[<file>] [--query <str>] [--out <png>] [--width <px>] [--height <px>]`；
  默认打开内置演示文本（或给定文件）并渲染一帧 960×600 快照，可调视口尺寸；
  打印文档状态摘要（版本、文件名、语言、行数、光标、dirty、搜索命中数与 PNG 字节数）。
- 测试：`crates/lx/tests/linc.rs` 运行模型与快照断言；核心纯函数也可在包内提供 `linc`
  可执行入口供测试驱动。

M1 明确不做：真实窗口事件循环、鼠标/键盘交互、目录树扫描、多标签、LSP、终端。

### M2：可交互编辑器壳

- 接入真实窗口与事件循环（依赖 lxpf/lxui 平台缺口补齐）。
- 文件目录枚举、打开/保存快捷键、多标签、活动标签切换、关闭/重开。
- 编辑区光标移动、选区、复制/粘贴、撤销/重做、滚动与视口裁剪。
- 编辑区按 token 着色（依赖 lxui 富文本/按 span 着色能力）。
- 侧栏文件树与活动文件高亮、状态栏行/列/语言/编码。

**M2 进展（12-22 第一批）**：

- 已落地 `packages/linc/editor.lx`：`Editor` 控制器（多标签打开/切换/关闭/重开栈、视口滚动与
  光标跟随、基础光标/Shift 选区/跨行文本提取/目标列垂直移动、剪贴板 copy/cut/paste、
  查找回绕与替换、`handle_key`/`handle_shortcut`）；`editing.lx` 合并连续同位置输入为一条
  撤销记录；`view.lx` 用 `Editor` 绘制多标签/侧栏/视口裁剪编辑行/状态栏（行号列号、选区、
  语言、UTF-8、dirty、查找命中、tokens 数、状态消息）。
- 已补 `lxui::widget::TextSpan` 与 `Content::RichText` + `Widget::rich_spans`，`paint.lx`
  按 span 着色，Winc 编辑行按 `syntax::tokenize_line_in`（跨行状态机）映射主题色：关键字/内建值 accent、类型 success、字符串/字符 success、数字 warning、注释/文档注释 muted、属性 warning。
- 已补 `lxpf` 的 `wait_event(window, timeout_ms)` 与 `present_frame_rgba`，`packages/linc/app.lx`
  默认通过 `app::run_window` 运行真实窗口循环（`--headless` 切回无头摘要/快照，`--window` 保留兼容；macOS 虚拟键码映射基础编辑与 Tab 切换；键位/IME/鼠标/
  resize 等仍受 lxpf 缺口限制，见 §6 与看板）。
- 已落地真实文件树（M2 第二批）：`core::file` 新增 `DirEntry`/`list_dir`/`is_dir`/`is_file`/
  `read_to_string`/`write_string`（底层内建 `file_kind`/`file_list_dir_names`）；`workspace.lx`
  扫描根目录生成 `tree`（目录在前、同类按名升序），`view.lx` 侧栏显示 `▸` 目录与 `●` 活动文件，
  `main.lx` 支持 `--root <dir>`（未指定时按文件父目录或位置目录参数解析）并在摘要输出 `tree=N`；
  `fileio.lx` 文本读写改用严格 UTF-8 便捷 API。
- 已落地鼠标/滚轮/resize（M2 第三批）：`lxpf::input` 补 `event_mouse_kind/button/x/y`、
  `event_scroll_delta` 与 `EVENT_SCROLL`；`platform.c` 补齐 NSEvent 左右中键按下/抬起/拖动/
  移动/滚轮事件、内容区坐标转左上原点、`window_width/height` 实时读取 contentView bounds、
  开启 `setAcceptsMouseMovedEvents`；`view.lx` 固定壳几何常量（侧栏 200 / 标签 120 / 行高 15.6）
  并提供 `hit_test`/`editor_pos_at`/`viewport_lines_for`；`editor.lx` 补 `click_at`/`set_viewport_lines`；
  `app.lx` 支持点击侧栏文件打开、点击标签切换、编辑区点击与拖拽选区、滚轮滚动、每帧轮询窗口
  resize 并重排视口。`interaction_check` 新增命中测试/点击拖拽/resize 断言。
- 已切回 `ui` DSL 富文本（同批后续）：主分支 lxui 阶段 8 第十五批已补
  `<rich-spans>/<span>` 标签，`view.lx` 用 `<span>` 标签构造 gutter/token 片段，再调
  `ui` DSL `<rich-spans>...${spans}</rich-spans>` 动态 spread（编译器修复后不再需要直调 `rich_spans` 自由函数绕行）。
  模板 `...${spans}` 动态 spread 目前会生成临时拷贝并在渲染时悬垂访问（已登记看板 P2 与
  `view.lx` TODO），待修复后切回 `<rich-spans>` 标签。
- 已落地键盘文本与修饰键（M2 第四批）：`lxpf::input` 新增 `event_text`（macOS NSEvent
  `characters` → 过滤功能键私用区 → UTF-8 拷贝缓冲，FFI 返回 `str` 深拷贝）、
  `event_modifiers`（`modifierFlags` 映射稳定 `MOD_SHIFT/CTRL/ALT/CMD/CAPS/FN` 位图）与
  `EVENT_MODIFIER`（`flagsChanged`）；Winc 新增纯 lx `keymap.lx`（键码+修饰键+文本 → 编辑命令/
  快捷键），`app.lx` 按键分支改为读取 `event_key/event_modifiers/event_text` 并调用
  `keymap.handle_key_event`，接通 Shift 扩展选区、Tab 缩进 / Shift+Tab 反缩进与 Ctrl/Cmd+Tab 切标签（2026-12-28 按 Winc 调整，初版曾用 Shift+Tab 切标签，见 §30）、Cmd/Ctrl 快捷键
  （保存/关闭/撤销/重做/复制/剪切/粘贴/全选/侧栏/查找/替换）与 UTF-8 文本输入；`editor.lx`
  新增完整修饰键入口 `shortcut_ex`；`interaction_check` 新增键盘文本/修饰键/快捷键断言。
- 已落地触摸板精确滚动与系统剪贴板桥接（M2 第五批）：`lxpf::input` 新增未取整
  `event_scroll_dy/dx` 与 `event_scroll_precise`（NSEvent `hasPreciseScrollingDeltas`）；
  `lxpf::clipboard` macOS 读取缓冲改为按需 `realloc`（上限 16 MiB）；Winc 新增纯 lx
  `scroll.lx`（`ScrollAccumulator` 按 12px/行累积触摸板像素增量、离散滚轮保持原灵敏度）与
  `keymap.clipboard_action`，`editor.lx` 新增 `set_clipboard`，`app.lx` 在 Cmd/Ctrl+C/X/V
  前后桥接 `lxpf::clipboard`（复制/剪切写系统剪贴板、粘贴优先读系统剪贴板并回退内部剪贴板）；
  `interaction_check` 新增精确滚动累积与剪贴板快捷键分类断言。
- 已落地 damage 帧缓存重绘（M2 第六批）：`view.lx` 新增 `frame_state_new` /
  `frame_bitmap_new` / `render_frame_cached`，复用 `lxui::damage::FrameState` + 上一帧
  `Bitmap`，首帧/尺寸变化全量重绘、无变化 `damaged=0` 跳过绘制；`app.lx` 用 `FrameOutput.redrawn`
  决定是否 `present_frame_rgba`（位图分配提前到构建 Shell/布局树之前，规避大分配触发 GC 时的
  悬垂 LayoutNode 访问）；`interaction_check` 新增首帧/静止零 damage/编辑局部 damage/尺寸变化
  全量重绘断言。
- 已落地独立窗口 resize 事件（M2 第七批）：`lxpf::input` 新增 `EVENT_RESIZE`；macOS
  `platform.c` 把窗口 styleMask 补上 `NSResizableWindowMask`（可拖拽调整大小），运行时动态
  创建 `LxpfWindowDelegate` 并实现 `windowDidResize:`，只置 `g_resize_pending` 标志，
  `poll_event`/`wait_event` 以 `EVENT_RESIZE` 返回（不再需要上层每帧轮询尺寸）；`app.lx`
  删除每帧宽高查询，改为收到 `EVENT_RESIZE` 后读取 `window_width`/`window_height`、更新视口
  行数并走 damage 帧缓存重排重绘。
- 已落地完整 IME 候选/提交（M2 第八批）：`lxpf::input` 新增 `EVENT_IME=8`、
  `event_ime_preedit`（marked 预编辑文本）、`event_ime_commit`（提交文本）、
  `event_ime_cursor`（预编辑内 UTF-8 字节光标）与 `ime_cancel`；macOS `platform.c`
  用动态 `LxpfContentView`（`NSTextInputClient`）替换默认 contentView，在 `keyDown`
  时调用 `interpretKeyEvents:`，实现 `setMarkedText`/`insertText`/`unmarkText`/
  `hasMarkedText`/`markedRange`/`firstRectForCharacterRange` 等回调，候选提交与
  异步回调转为 `EVENT_IME`；Cmd/Ctrl 快捷键与方向/回车/退格等命令仍走 `EVENT_KEY`
  由 `keymap` 处理。Winc `Editor` 新增 `ime_preedit`/`ime_cursor`/`apply_ime`/
  `clear_ime`，`view.lx` 在当前编辑行光标处内联渲染下划线预编辑（光标左侧带选区底色），
  `app.lx` 接 `EVENT_IME` 并提交落字/重绘，点击或原始按键时取消组合；`interaction_check`
  新增预编辑、UTF-8 光标钳制、局部 damage、候选提交与取消断言。
- M2 交互编辑器壳能力已全部落地；M3 第一批已落地快速打开与命令面板，下一步做项目搜索/替换。
- 性能：未传 `--out` 时不再渲染/编码 PNG（默认摘要命令约 0.1s）；`--out` 的位图快照仍受
  `lxui::png::encode` 大图慢的已知 P2 缺口影响，因此编码路径改为输出即时进度日志（stderr）：
  开始渲染、渲染完成、PNG 编码百分比/阶段（每 ≥5% 一条，最终 100%）与写入提示。进度来自
  `lxui::png::encode_with_progress`；stderr 写入走 `lxpf::log::log_stderr`（C 侧 `fwrite + fflush`），
  不污染 stdout 摘要，也避免长耗时期间看起来卡死。

### M3：工作区与命令

- 进展（12-22 第一批）：快速打开（`Cmd/Ctrl+P`，基于工作区文件遍历与 ASCII 大小写无关
  子序列模糊匹配）与命令面板（`Cmd/Ctrl+Shift+P`，9 个命令：保存/关闭/重开/撤销/重做/查找下一个/
  切换侧栏/快速打开/命令面板）已落地；`packages/linc/palette.lx` 提供工作区文件遍历
  （跳过隐藏目录与 `target`/`node_modules`/`dist`/`build`）、模糊打分排序与命令注册表；
  `Editor` 新增浮层状态（`palette_kind`/`palette_query`/`palette_all`/`palette_items`/
  `palette_selected`）与 `open_quick_open`/`open_command_palette`/`close_palette`/
  `palette_type_text`/`palette_backspace`/`palette_move`/`palette_accept`/`run_command`；
  `view.lx` 在窗口壳上以 `Style::stack` 叠放居中浮层面板（标题/结果计数、查询行、
  最多 8 条候选、选中高亮与命令快捷键提示），并接入 damage 帧缓存；键盘方向/Enter/Escape/
  Backspace/文本在浮层打开时路由到查询框，点击窗口关闭浮层；`main.lx --keys` 新增
  `QuickOpen`/`CommandPalette`；`interaction_check` 新增模糊匹配、排序、命令执行、面板取消、
  文本不进文档、快速打开真实文件与浮层 damage 断言。
- 进展（12-22 第二批）：项目搜索（`Cmd/Ctrl+Shift+F`）已落地。`search.lx` 新增
  `ProjectHit`、`search_text`（按行报告 0 起始码点列、命中码点长度与裁剪到 120 字符的行预览）、
  `search_files`（在缓存的工作区相对路径列表里逐个读文本文件，读失败跳过，`max_hits` 截断）与
  `search_workspace`；`palette.lx` 新增 `PALETTE_PROJECT_SEARCH` 与命令 `project_search`
  （命令注册表扩到 10 个）；`Editor` 打开面板时缓存 `collect_files(root, 1000)`，输入查询
  只重跑文件搜索（最多 200 条命中），浮层结果行显示 `路径:行:列  预览`，回车打开（或切换
  已有标签）并选中命中区间；`view.lx` 面板标题区分 `Project Search`，`main.lx --keys` 新增
  `ProjectSearch`；`interaction_check` 新增多行/UTF-8 列号、预览、面板打开/查询/跳转选中断言。
- 进展（12-22 第三批）：项目替换（`Cmd/Ctrl+Shift+H`）已落地。`search.lx` 新增
  `replace_all_text`（非重叠替换，返回新文本与次数）与 `replace_in_file`（无命中不写回）；
  `palette.lx` 新增 `PALETTE_PROJECT_REPLACE` 与第 11 个命令 `project_replace`；`Editor`
  新增 `replace_text`/`replace_field`，面板内 Tab 在查询框与替换框间切换，输入/退格按焦点
  路由，替换框回车执行 `replace_project_all`（逐文件写回磁盘、统计替换次数与文件数；
  有未保存改动的已打开标签跳过并在状态栏标注 `dirty skipped`，干净标签写回后从磁盘重载
  并清空撤销历史）；`view.lx` 为替换面板绘制第二行输入框并区分焦点前缀，面板标题为
  `Project Replace`；`main.lx --keys` 新增 `ProjectReplace`；`interaction_check` 新增替换
  计数/UTF-8、Tab 切换、磁盘写回、打开标签重载与 dirty 跳过断言。边界：当前始终以磁盘
  文本为准，暂不做逐条确认/单条替换、正则与大小写选项。
- 进展（12-22 第四批）：项目搜索/替换选项已落地。`search.lx` 新增 `SearchOptions`
  （`case_sensitive`/`whole_word`/`regex`）与 `search_text_opts`/`search_files_opts`/
  `search_workspace_opts`/`replace_all_text_opts`/`replace_in_file_opts`；默认大小写无关
  （ASCII 折叠，可通过 `Alt+C` 切为大小写敏感）；整词边界按 `[A-Za-z0-9_]` 与非 ASCII
  视为词字符；正则实现实用子集（字面量、`.`、`^`/`$`、字符类与范围/反向类、`\d`/`\w`/`\s`
  及其大写反向、`*`/`+`/`?` 贪婪量词、`|` 顶层选择、量词回溯；不支持分组/捕获组/反向
  引用/环视，惰性后缀按贪婪处理，替换文本始终按字面插入）。`Editor` 新增 `search_case_sensitive`/
  `search_whole_word`/`search_regex` 与 `toggle_*` 方法，面板内 `Alt+C`/`Alt+W`/`Alt+R`
  切换并立即刷新结果（关闭面板重置）；`keymap.lx` 将 Alt-only 组合送入 `shortcut_ex`
  并保留未命中时回落到普通文本输入；`view.lx` 搜索/替换面板显示选项行；`interaction_check`
  新增大小写/整词/正则匹配与回溯、选项替换、换行保留、面板快捷键切换与正则写回断言。
- 进展（12-22 第五批）：主题与配置已落地。新增 `theme.lx`：内置 `dark`/`light`/
  `contrast`（高对比度：纯黑底、纯白字、黄色强调）三套主题，`normalize_theme_name`
  支持去空白、小写与别名（`high-contrast`/`high_contrast`/`hc`/`default`），
  `theme_for`/`theme_label`/`next_theme_name`/`theme_names` 供视图与编辑器共用；
  `config.lx` 加载工作区 `<root>/.linc/config.json`，支持 `theme` 与 `show_sidebar`
  两个字段，未知键忽略，类型错误/未知主题/JSON 语法错误返回中文错误并回退默认配置
  （`Config`/`ConfigRead`/`parse_config`/`load_config_file`/`load_workspace_config`/
  `config_path`）；`Editor` 新增 `theme_name` 字段与 `apply_config`/`set_theme`/
  `cycle_theme`，命令面板扩到 14 个命令（`theme_dark`/`theme_light`/`theme_contrast`），
  `Cmd/Ctrl+Alt+T` 循环切换主题；`view.lx` 所有渲染/布局/damage 读取当前主题，状态栏
  显示主题名，并修复隐藏侧栏时编辑区仍占位的旧问题（原点、标签/编辑区命中与坐标换算
  跟随 `show_sidebar`）；`main.lx` 新增 `--theme`、`--config`（优先级 `--theme` >
  `--config` > 工作区配置 > 默认）、`--keys` 新增 `ThemeDark`/`ThemeLight`/
  `ThemeContrast`/`CycleTheme`，摘要输出新增 `theme=`/`sidebar=`；主题切换会因
  `damage` 的主题哈希变化触发整帧重绘；`interaction_check` 与 `crates/lx/tests/linc.rs`
  覆盖主题归一化/配色、配置解析与错误、CLI 覆盖与回退、隐藏侧栏坐标/命中、主题像素差异
  与整帧重绘。边界：配置目前只有 `theme`/`show_sidebar`/`keymap`，暂不支持自定义色表
  与运行时重载（改配置后重开生效）。
- 进展（12-22 第六批）：键位表已落地。新增 `keys.lx` 数据层：`KeyChord`（`mod`/
  `alt`/`shift`/`key`）与 `KeyBinding`（`action`/上下文 `context` 为空或 `panel`）/
  `Keymap`；`parse_chord` 支持 `mod`/`cmd`/`ctrl`（统一表示 Cmd（macOS）或 Ctrl）、
  `alt`/`option`/`opt`、`shift`，大小写与空白无关，字符键支持单字符与 `space`/`minus`/
  `equal`/`slash`/`backslash`/`semicolon`/`quote`/`comma`/`period`/`leftbracket`/
  `rightbracket`，报错含 `empty shortcut`、`shortcut needs a modifier`、
  `duplicate modifier`、`unknown modifier`、`missing key`、`unknown key`；
  `chord_label` 输出展示符号（`⌥⌘T`、`⇧⌘Z`、`⌥C`），`chord_text` 输出规范文本；
  23 个 action（`save`/`close`/`reopen`/`undo`/`redo`/`find_next`/`toggle_sidebar`/
  `quick_open`/`command_palette`/`project_search`/`project_replace`/`theme_dark`/
  `theme_light`/`theme_contrast`/`copy`/`cut`/`paste`/`select_all`/`cycle_theme`/
  `replace_all`/`panel_case`/`panel_word`/`panel_regex`），默认表新增 `reopen`
  （`mod+shift+t`，重开上次关闭的文档）与 `theme_*`（默认未绑定），`panel_*` 仅在
  项目搜索/替换面板打开时匹配（`find_action(..., panel_open)`）；`apply_keymap_overrides`
  支持逐项改绑、`none`/空串解绑、给未绑定 action 加键、释放冲突键后复用，校验未知
  action、非法 chord 与重复键位（`duplicate shortcut: <chord>`）；`config.lx` 新增
  `keymap` 对象字段（值必须字符串，解析后即做覆盖校验，`Config`/`ConfigRead` 因含
  `Vec` 改为普通 struct）；`Editor` 持有 `keymap`，`apply_config(&Config)` 校验失败时
  保留旧主题/侧栏/键位并写状态 `Keymap error: …`，`handle_shortcut` 经
  `find_action`+`dispatch_action` 按表分发，`action_hint` 提供动态提示；`view.lx`
  命令面板提示改为读取 `ed.action_hint`；`keymap.lx` 新增
  `clipboard_action_for` 让复制/剪切/粘贴的系统剪贴板桥接跟随改绑，`app.lx` 改用该
  函数，所有修饰键组合先送入 `shortcut_ex` 再按 Cmd/Ctrl 未命中不插入文本、Alt/Shift
  未命中回落文本输入；`interaction_check` 与 `crates/lx/tests/linc.rs` 覆盖解析/提示/
  默认表/上下文/覆盖与冲突/配置校验/关后重开/改绑生效与剪贴板桥接/非法配置保留旧值。
  边界：功能键/方向键/回车等非字符键仍由 `keymap.lx` 固定路由，暂不支持改绑；配置
  修改后重开生效；运行时按键文本仍依赖布局。
- 进展（12-22 第七批）：文件监视已落地。新增 `lxpf::watch`（`file_mtime_ns`/`file_size`；
  `platform.c` 用跨平台 `stat`：macOS/Linux 纳秒 mtime、Windows `_stat64`（秒级 + size
  兜底），路径按 lx `str` 的 data/len 复制补 NUL，缺失/无权限返回 -1）；新增 `watcher.lx`
  （`WATCH_INTERVAL_MS=500`、`FileStamp`、`Watcher`、`file_stamp`/`same_stamp`、
  `tree_signature`/`same_tree_signature`、`watcher_new`/`find_doc_stamp`/`remember_doc`/
  `reset_watcher`，树签名记录根目录直接子项 `d:`/`f:`/`o:` 名字）；`Editor` 持有
  `watcher`，`init_watcher` 在启动加载后建基线，`poll_watch` 检测根目录树变化刷新侧栏
  （状态 `Workspace updated`）、干净文档自动重载（`Reloaded <path>`）、脏文档保留缓冲并
  提示 `External change: <name>`、删除提示 `Deleted on disk: <name>`、内容一致（含自身
  保存）只更新快照不覆盖状态；`app.lx` 在 `EVENT_NONE` 按 500ms 节流轮询，有变化才走
  damage 缓存重绘并送帧；`main.lx` 加载文件/配置后调用 `init_watcher`；`interaction_check`
  覆盖元数据/树签名/干净文档自动重载与 damage/脏文档保留与去重/保存不覆盖状态/根新增文件
  刷新，`platform_demo` + `platform_ffi.rs` 覆盖 FFI 元数据读写。边界：只监视根目录直接
  子项与已打开文档，不递归子目录；配置运行时重载仍待后续任务。
- M3 计划项已全部落地（下一阶段 M4 LSP）。
- 语法高亮已支持多行字符串/注释（跨行状态机：嵌套块注释、三引号串、模板串 `${}` 插值、属性）；后续做括号配对、缩进与自动补全基础。
- 外部格式化调用与保存时格式化。

### M4：LSP

- JSON-RPC over stdio、初始化/能力协商、文档同步、诊断、补全、跳转、悬浮、重命名、
  格式化与代码动作；异步任务/取消/超时。
- 进展（12-22 第一批）：协议层与 stdio 传输基础已落地。`lxpf` 新增 `process.lx` +
  `platform.c` 双向管道子进程（`lxpf_proc_spawn` 经 `/bin/sh -c` 启动、stdin/stdout
  管道、stderr 继承；`write`/`read(timeout)`/`is_alive`/`terminate`/`close`；POSIX 实现，
  Windows stub；lx 导出名用 `proc_terminate` 避开内建 `proc_kill`）；新增 `packages/linc/lsp.lx`：
  `FrameBuffer` 按字节增量解析 `Content-Length` 帧（半包/粘包/UTF-8 多字节/非法头），
  `encode_message`；JSON-RPC 请求/通知/响应/错误/`$/cancelRequest` 构造与 `rpc_*` 读取；
  `uri_from_path`/`path_from_uri` 百分号编解码；`utf16_col_from_cp`/`cp_col_from_utf16`
  换算；`LspPosition`/`LspRange`/`LspDiagnostic`/`LspCompletionItem`/`LspLocation`/
  `LspTextEdit`/`LspFileEdit`/`LspCodeAction`/`ServerCapabilities`；initialize 参数与
  能力解析（bool 或对象 sync、provider false 视为禁用）；文档同步通知参数；诊断/补全
  （数组或 items/textEdit 回退）/悬浮（string/MarkedString/数组）/跳转（Location/
  LocationLink）/重命名（changes/documentChanges）/格式化/代码动作响应解析；`LspClient`
  子进程传输、自增 id、消息轮询、诊断缓存、阻塞等待与完整 `initialize_blocking` 握手、
  `shutdown_blocking`/`close`。`interaction_check` 新增协议与 stdio 传输/预写响应握手断言，
  `platform_demo`/`platform_ffi.rs` 覆盖 `lxpf::process`。
- 进展（12-22 第二批）：接入编辑器与主循环/UI。`Editor` 持有 `LspClient`、文档同步表
  （path/uri/version/text）、在途请求表（id/kind/uri/extra/deadline）与补全/悬浮/诊断视图状态；
  `lsp_start`/`lsp_stop` 管理会话与能力，`lsp_sync_documents` 对比文档快照自动发
  `didOpen`/`didChange` 全文/`didClose`，保存发 `didSave`；`lsp_tick` 非阻塞轮询消息与诊断，
  `lsp_wait_for_pending`/`lsp_pump` 用于无头脚本同步等待，`lsp_cancel_pending` 与截止时间
  驱动 `$/cancelRequest` 超时取消；补全/悬浮/跳转/重命名/格式化/代码动作通过异步 id 匹配，
  补全可上下选择并接受插入、hover 文本展示、跳转自动打开目标文件并按 UTF-16 位置定位、
  `TextEdit`/`WorkspaceEdit` 经 `lsp_apply_text_edits` 按原文逆序应用（打开文档走
  `Document.set_text`，未打开文件读写磁盘），缺失能力或服务端错误写入状态栏；
  `config.lx` 新增 `lsp` 命令字符串字段，`main.lx` 新增 `--lsp`、`Lsp*` 按键脚本与
  `lsp=`/`diagnostics=`/`lsp_error=` 摘要；`app.lx` 每轮驱动 `lsp_tick` 并以 damage 重绘，
  退出时优雅关闭；`view.lx` 用 `ui` DSL 叠放补全/悬浮浮层、gutter 诊断标记与状态栏诊断摘要；
  `interaction_check` 用 `fake_lsp_server.py` 覆盖文档同步版本与诊断/保存通知、补全接受、
  悬浮、格式化、代码动作、跨文件重命名、跳转、主动取消与超时；`linc.rs` 覆盖 `--lsp` CLI。
- 进展（12-22 第三批）：补齐用户侧交互入口。`keys.lx` 新增 7 个 LSP action
  （`lsp_completion`/`lsp_hover`/`lsp_definition`/`lsp_rename`/`lsp_format`/
  `lsp_code_action`/`lsp_cancel`，默认 `Alt+Space`、`Alt+H`、`Alt+D`、`Alt+N`、
  `Alt+Shift+F`、`Alt+.`、`Alt+\\`，可通过配置 `keymap` 改绑）；`palette.lx` 注册对应 7 个
  命令（命令面板共 21 个）；`Editor.dispatch_action` 按 action 触发请求或打开重命名输入
  浮层（新增 `PALETTE_RENAME` 与 `open_rename_prompt`，输入新名字 Enter 提交、Esc 取消，
  空名校验）；`Editor.handle_key` 在补全浮层打开时用 Up/Down 切换候选、Enter/Tab 接受、
  Escape/其它输入关闭（输入字符继续正常落字），hover 浮层任一键/Escape 关闭；`app.lx`
  点击也会关闭 LSP 浮层；`view.lx` 适配重命名浮层标题/提示/前缀/高度；`interaction_check`
  改为通过真实快捷键和浮层完成补全/悬浮/格式化/代码动作/重命名/取消/跳转并同步命令与
  action 计数断言。
- 进展（12-22 第四批）：诊断跳转/面板、补全前缀过滤、多代码动作选择器与保存时格式化。
  `keys.lx` 新增 `lsp_next_diagnostic`/`lsp_prev_diagnostic`/`lsp_diagnostics`（默认
  `Alt+]`/`Alt+[`/`Alt+E`，action 共 33 个）；`palette.lx` 新增对应 3 个命令与
  `PALETTE_DIAGNOSTICS`/`PALETTE_CODE_ACTIONS`（命令共 24 个）；`Editor` 新增
  `lsp_goto_diagnostic`/`lsp_next_diagnostic`/`lsp_prev_diagnostic`（按当前光标
  line+UTF-16 col 查找并回绕，状态栏 `Diagnostic i/N: msg`）与 `open_diagnostics_panel`
  （汇总所有缓存诊断、按文本过滤、回车跳转并显示原始序号）；补全请求保存完整候选
  `lsp_completion_all`，按光标前标识符前缀做大小写无关的 label/insertText 过滤
  （`lsp_completion_type_char`/`lsp_completion_backspace`，前缀为空或候选用尽关闭弹层，
  接受时选中并替换已输入前缀）；代码动作响应含多个带 edits 动作时保持顺序放入
  `lsp_code_actions` 并打开 `PALETTE_CODE_ACTIONS` 选择器（过滤/回车应用），仅 1 个直接
  应用，0 个保持列出标题；`config.lx` 新增 `format_on_save` 布尔字段（默认 `false`，
  类型错误说明），`save_active` 保存后对支持格式化的服务器发起 `lsp_request_formatting_mode(true)`，
  响应经 `lsp_apply_formatting(msg, save_after)` 应用并再次落盘/`didSave`（0 edits 提示
  `Saved (format on save: no changes)`，有改动提示 `Saved (formatted) <path>`）；
  `view.lx` 为诊断面板/代码动作选择器提供标题与高度；`main.lx` 新增
  `LspNextDiagnostic`/`LspPrevDiagnostic`/`LspDiagnostics` 按键脚本与 `format_on_save=`
  摘要；`fake_lsp_server.py` 的 `didChange` 推两条诊断、`codeAction` 返回两个动作；
  `interaction_check` 覆盖诊断翻页/回绕/面板过滤跳转、补全前缀过滤与退格、多动作
  选择器、`format_on_save` 落盘，并同步 33 action/24 命令/配置断言。

- 进展（12-22 第五批，M4 收尾）：签名帮助、文档/工作区符号与 inlay hints。
  `keys.lx` 新增 `lsp_signature`/`lsp_document_symbols`/`lsp_workspace_symbols`/
  `lsp_inlay_hints`（默认 `Alt+K`/`Cmd/Ctrl+Shift+O`/`Cmd/Ctrl+T`/`Alt+I`，action 共 37 个）；
  `palette.lx` 新增对应 4 个命令（共 28 个）与 `PALETTE_SYMBOLS`；`lsp.lx` 的
  `ServerCapabilities` 扩展 `signature_help`/`document_symbols`/`workspace_symbols`/
  `inlay_hints`，initialize 客户端能力补充 `signatureHelp`/`documentSymbol`/`inlayHint`，
  新增 `LspSignatureHelp`/`LspSignature`/`LspParameter`/`LspSymbol`/`LspInlayHint` 类型、
  `signature_help_params`/`document_symbol_params`/`workspace_symbol_params`/
  `inlay_hint_params` 以及 `parse_signature_help_response`（签名、文档、参数与活动索引）、
  `parse_document_symbols_response`（`DocumentSymbol.children` 递归展平并保留 depth，
  兼容 `SymbolInformation.location`）、`parse_workspace_symbols_response`（location 与
  containerName）和 `parse_inlay_hints_response`（字符串/分段 label 拼接）；`editor.lx`
  新增签名浮层 `lsp_signature`（请求-响应解析后格式化为 `label + 文档 + ▸ 活动参数`
  多行文本，`lsp_close_completion`/任意键关闭），文档符号响应打开 `PALETTE_SYMBOLS`
  过滤面板、工作区符号先打开面板再异步填充刷新，符号面板支持层级缩进/详情/路径位置
  展示、无匹配或子串过滤、回车跨文件跳转（`lsp_goto_symbol`，状态栏 `Symbol: <name>`），
  inlay hints `lsp_toggle_inlay_hints` 首次开启请求整文档范围并缓存、再次触发关闭清空；
  `view.lx` 新增签名帮助浮层分支、符号面板标题/高度与编辑行尾灰字 inlay hints 渲染；
  `app.lx` 点击关闭纳入 `lsp_signature`；`main.lx` 新增 `LspSignature`/
  `LspDocumentSymbols`/`LspWorkspaceSymbols`/`LspInlayHints` 按键脚本；
  `fake_lsp_server.py` 声明四项能力并返回签名、三层文档符号、工作区符号与分段 label
  inlay hints；`interaction_check` 覆盖签名浮层打开/关闭、文档符号过滤跳转、工作区符号
  跨文件跳转、inlay hints 开关与视图渲染，并同步 37 action/28 命令/键位提示断言。
  M4 计划项（协议层、编辑器接入、交互入口、诊断/补全/动作/保存格式化、签名/符号/inlay）
  全部完成。

### M5：Git 集成

- 状态栏分支/改动计数、差异视图、暂存与提交、冲突标记、文件历史入口。

进展（12-22 第一批，M5 计划项落地）：新增 `packages/linc/git.lx`，经 `lxpf::process` 同步执行 git CLI，解析 `git status --porcelain=v1 -b`（分支/ahead/behind/暂存/未暂存/冲突/重命名）、差异行、暂存/取消暂存/提交、最近 30 条文件历史与冲突标记检测；`keys.lx`/`palette.lx` 增加 5 个 Git action 与 6 个命令（42 action/34 命令，默认 `⇧⌘G`/`⌥G`/`⌥S`/`⌥M`/`⌥L`）；`Editor` 自动探测仓库、保存后刷新，提供源码管理（过滤/回车跳转）、差异视图（`+`/`-`/`@@` 配色）、提交输入（仅存在暂存改动时）、文件历史面板与整文件暂存/取消暂存；`view.lx` 状态栏追加 `git <branch> +N ~N !N ↑N ↓N`、冲突标记行高亮提示与 Git 面板 UI；`main.lx --keys` 增加 Git 脚本入口并输出 `git=` 摘要；`interaction_check` 覆盖纯解析与真实临时仓库的状态→差异→暂存→提交→历史闭环及冲突渲染。边界：Git CLI 同步调用可能阻塞 UI；Windows `lxpf::process` 目前为 stub；未做逐 hunk 暂存、三方合并 UI 与远程操作。

### M6：预览

- Markdown/图片/SVG/PDF/Office/表格预览；预览分栏与刷新；HTML 渲染安全边界。

进展（12-22 第一批，M6 计划项落地）：新增 `packages/linc/preview.lx` 数据层（`PreviewDoc`/`PreviewLine`、类型常量与 `preview_kind_for_path`；Markdown 标题/列表/引用/代码/表格解析与行内 `**`/反引号清洗；CSV/TSV 引号转义表格行；HTML 危险标签/事件属性检测与 `html_strip_to_lines` 去标签/跳过 script/style/实体解码并保留 UTF-8，`html_preview_lines` 不安全时先输出 `WARNING` 且永不注入原始 HTML；SVG `svg_is_safe` 与尺寸/元素计数安全摘要；PNG 签名与 IHDR 宽高解析；PDF 版本/页数近似/标题元数据；Office 容器/大小元数据与限制提示；`build_preview` 产出 `PreviewDoc`）；`fileio.lx` 新增 `read_bytes`（`File::open` + 64KiB 循环读取）；`Editor` 新增 `preview_visible`/`preview_doc`/`refresh_preview`/`preview_toggle_action`/`preview_refresh_action`，打开/切换标签/保存/外部重载自动刷新，图片/PDF/Office 以 `Document.binary_preview` 只读占位文档打开并拒绝编辑/替换/保存；`keys.lx`/`palette.lx` 增加 `preview_toggle`/`preview_refresh` 2 个 action/命令（默认 `⇧⌘V`/`⌥⇧V`，同步为 44 action/36 命令）；`view.lx` 在编辑区右侧增加预览分栏（`preview_pane_width` 约 42% 钳制 180–360 并保留编辑区至少 260px；Markdown 行样式按标题/代码/引用/列表/表头/警告/元信息着色；PNG 用 `Widget::image_scaled(..., ImageFit::Contain, ImageScale::Bilinear)` 渲染并注明 DSL `<image>` 仅 Fill/Nearest 的原因；状态栏追加 `Preview <kind>`；`hit_test_in`/`editor_pos_at_in` 带窗口宽排除预览区点击以兼容旧 `hit_test`/`editor_pos_at`）；`app.lx` 改用带窗口宽命中与拖拽定位；`main.lx --keys` 增加 `PreviewToggle`/`PreviewRefresh`，摘要新增 `preview=`/`preview_kind=`；`interaction_check` 覆盖预览纯解析、HTML/SVG 安全边界、PNG/PDF/Office 元数据、`read_bytes`、二进制只读与预览切换/刷新/命中/视图渲染，`crates/lx/tests/linc.rs` 新增 CLI 预览摘要回归。边界：PDF 仅元数据、SVG 仅安全摘要不栅格化、Office 仅容器/大小元数据、非 PNG 图片缺解码器；`ui` DSL `<image>` 缺 fit/sampling 属性，已分别登记 `.agents/TASKS.md` 待认领与 §6 缺口表。

进展（12-23 第二批）：PDF 预览新增文本抽取——扫描 `stream`/`endstream` 区间，按字典 `/FlateDecode` 调 `lxui::png::inflate_zlib_stream` 解压或直接读未压缩流，`pdf_strings` 解析 `(...)` 转义/嵌套括号/八进制与 `<FEFF...>` UTF-16BE 十六进制字符串，输出 `Extracted text` 行（找不到文本时回退“扫描件/不支持编码”提示）；Office 预览新增 ZIP 文本抽取——解析 EOCD 与中央目录，对 docx（`word/document.xml`）、pptx（`ppt/slides/slide*.xml`）、xlsx（`xl/sharedStrings.xml` 与 `xl/worksheets/sheet*.xml`）、odt/ods/odp（`content.xml`）按 stored 或 raw deflate（`lxui::png::inflate_raw_deflate`）解压，`xml_text_lines` 按 OOXML/ODF 模式抽取文本段落/单元格值并输出；`lxui::png` 导出两个 inflate 函数；`ui` DSL `<image>` 新增 `fit`/`sampling` 属性（见 lxui 设计稿 §7.96），Winc 预览 PNG 改用 `<image ... fit="contain" sampling="bilinear"/>`；`interaction_check` 追加 PDF `Tj` 文本抽取、docx stored 与 raw deflate 文本抽取断言。边界：SVG 不栅格化、PDF 矢量渲染/CJK 字体解码与 OCR 未做、非 PNG 图片缺解码器、Office 无版式/图片渲染；剩余边界已登记 `.agents/TASKS.md` 待认领。

进展（12-23 第三批）：BMP/GIF 图片解码接入——`packages/lxui/bmp.lx`（未压缩 BI_RGB 8/24/32 位、上下行序、调色板）与 `packages/lxui/gif.lx`（GIF87a/89a、全局/局部调色板、透明索引、隔行、LZW、多帧合成最多 64 帧），`paint.lx` 按魔数分派 PNG/BMP/GIF 解码；`preview.lx` 的图片分支按扩展名/魔数识别 PNG/BMP/GIF 并给出尺寸与 `PNG/BMP/GIF · W × H` 副标题，JPEG/WebP 等未支持格式输出 `needs a decoder` 告警且 `safe=false`，无效头报 `Invalid <FMT> header`；`view.lx` 预览分栏共用 `<image fit="contain" sampling="bilinear"/>` 渲染三类图片；`interaction_check` 增加 BMP/GIF 预览头解析与 WebP 告警断言，新增 `packages/lxui/examples/bmp_gif_demo/` 与 `crates/lx/tests/lxui.rs` 像素级回归；lxui 设计稿新增 §7.97。边界：JPEG/WebP 仍缺解码器（输出告警），GIF 不做动画时序；剩余边界已登记 `.agents/TASKS.md` 待认领。

进展（12-23 第四批）：JPEG 预览接入——新增 `packages/lxui/jpeg.lx`（Baseline SOF0 8 位灰度/YCbCr、4:4:4/4:2:2/4:2:0、DHT/DQT/DRI、可分离 IDCT），`paint.lx` 按 `FF D8 FF` 魔数分派，`preview.lx` 图片分支识别 `.jpg/.jpeg` 并读取 SOF 尺寸与 `JPEG · W × H` 副标题，未支持格式告警改为仅剩 WebP 等；`interaction_check` 增加 JPEG 预览头断言，新增 `packages/lxui/examples/jpeg_demo/` 与 `crates/lx/tests/lxui.rs` 回归；lxui 设计稿新增 §7.98。边界：Progressive JPEG、算术编码、12 位与 CMYK 不支持，WebP 仍缺解码器；剩余边界已登记 `.agents/TASKS.md` 待认领。

进展（12-23 第五批）：M6 富预览剩余收口——新增 `lxui::svg`（静态安全子集 SVG 栅格化，元素 512/路径命令 4096/边长 1024 上限）、`lxui::webp`（RIFF/WEBP 与 VP8L 无损解码，有损 VP8/动画返回 `None`）与 `lxui::pdf`（MediaBox、未压缩/FlateDecode 内容流、路径填充/描边、颜色/线宽/`q/Q/cm` 矢量栅格化）；`paint.lx` 按 RIFF/WEBP 魔数分派 WebP 并在解码失败时回退 SVG 文本栅格化；`preview.lx` 图片分支接入 WebP 尺寸/无损判定（有损给出 warning 且 `safe=false`），SVG 安全分支栅格化落 `/tmp/linc_svg_preview_<hash>.png` 并设置预览图字段，PDF 分支调用矢量栅格化落 `/tmp/linc_pdf_preview_<hash>.png`，PDF 文本抽取新增 ToUnicode CMap（`bfchar`/`bfrange`、UTF-16BE、多字节码）以覆盖 CJK 文本，Office 分支新增样式/标题/表格行列与单元格/图片引用/幻灯片/工作表计数摘要；`view.lx` 预览图条件扩为 IMAGE/SVG/PDF 共用 `<image fit="contain" sampling="bilinear"/>`；`interaction_check` 增加 SVG/PDF/WebP 栅格与安全断言；新增 `packages/lxui/examples/{svg_demo,webp_demo,pdf_demo}/` 与 `crates/lx/tests/lxui.rs` 三项回归；lxui 设计稿新增 §7.99。边界：PDF OCR 无离线可用引擎，扫描件仅文本层与矢量形状预览；有损 WebP/动画、PDF 嵌入图像/裁剪路径/嵌入字体轮廓渲染、Office 像素级版式渲染不在本批，PDF 文本抽取依赖流内 ToUnicode 或可解码字符串；剩余边界已登记 `.agents/TASKS.md` 待认领。

进展（12-23 第六批）：PDF/Office/有损 WebP 剩余边界收口——`lxui::pdf` 增加嵌入图像 XObject（DCTDecode 经 `lxui::jpeg`、FlateDecode 8 位 DeviceGray/RGB/CMYK）与 `W`/`W*` 裁剪路径（临时位图合成、`q/Q` 栈保存恢复）；新增 `lxui::office` 首屏 OOXML 版式栅格化（docx 段落/Heading/表格网格、pptx 标题正文与强调条、xlsx 单元格/表头/网格，内置点阵字形与折行）；`lxui::webp` 补 VP8 关键帧尺寸解析并修复 RIFF 块长度读取；`lxpf::image::decode_image_rgba`（macOS ImageIO 预乘 RGBA8）接入 `preview.lx` 有损 WebP 预览，落 PNG 预览图；Office 预览调用 `office_rasterize` 落 PNG 预览图，`view.lx` 预览图条件加入 `PREVIEW_OFFICE`；`model_check` 补 FFI 配置；`interaction_check` 增加有损 WebP 与 Office 预览图断言；新增 `office_demo` 并扩展 `pdf_demo`/`webp_demo`/`lxui.rs` 回归。边界：OCR 无离线引擎、WebP 动画、PDF 嵌入字体轮廓/渐变/Form XObject、Office ODF/嵌入图片/字体轮廓、SVG 滤镜/渐变仍未做，已收窄登记 `.agents/TASKS.md`。

进展（12-23 第七批）：M6 富预览剩余收口——`lxui::svg` 增加线性/径向渐变（`<defs>`/`<stop>`，遮罩合成）与 `feGaussianBlur` 简单滤镜（独立图层+可分离盒式模糊）；`lxui::pdf` 增加 Form XObject 递归展开（`/Matrix` + `q/Q` 包装、深度上限 8）与轴向/径向渐变 Shading（`sh`、`C0/C1/N`、裁剪区域合成），并修复小型 PDF 流字典回看窗口错误；`lxui::office` 增加 ODF（odt/ods/odp）首屏版式与嵌入图片（PNG/JPEG/BMP）绘制，`rasterize` 支持六种扩展名；`lxui::webp` 增加 `WebpFrame`/`frames`/`frame_count`/`decode_first_frame`（2 帧动画测试夹具解析帧元数据并解码 VP8L 首帧）；`preview.lx` 动画 WebP 预览输出帧数元信息并优先落首帧 PNG，`interaction_check` 增加动画预览断言；`svg_demo`/`pdf_demo`/`office_demo`/`webp_demo` 与 `lxui.rs` 回归扩展；lxui 设计稿 §7.101、README、PROGRESS 148 与看板同步。边界：PDF 嵌入字体轮廓/软蒙版与扫描件 OCR（无离线引擎）、Office 多页分页/字体轮廓、SVG `<use>/<text>/clipPath/mask` 与更复杂滤镜仍未实现。

进展（12-23 第八批）：M6 预览富渲染边界收口——`lxui::webp` 新增 `decode_animation`/`frame_container`（全 VP8L 动画逐帧合成），`preview.lx` 动画 WebP 优先纯 lx 合成失败回退平台解码；`lxui::svg` 支持 `<use>`/`<text>`/`clipPath`/`mask` 与 `feOffset`/`feColorMatrix`/`feComponentTransfer` 图层滤镜；`lxui::pdf` 支持 Type3 嵌入字形轮廓（迷你内容流解释器）与 ExtGState `/SMask` 软蒙版，`lxpf::ocr` 新增 macOS Vision OCR 并接入扫描件预览；`lxui::office` 支持 docx/pptx/xlsx 多页分页与 CoreText 注册字形缓存；`svg_demo`/`pdf_demo`/`office_demo`/`webp_demo` 与 `lxui.rs` 回归同步。限制：PDF TrueType/CFF FontFile2 未实现、软蒙版仅常用灰度路径子集、OCR 仅 macOS Vision、ODF 仍单页。进展（12-23 第九批）：ODF 多页分页落地——odt 段落溢出/`<text:soft-page-break/>` 分页、ods 多表与行分页（顺带修复多行解析偏移）、odp 全部 `draw:page` 逐页栅格化；`office_demo`/`lxui.rs` 回归扩展。剩余：PDF 嵌入字体轮廓、软蒙版非灰度/复杂 Form 子集。进展（12-23 第十批）：`lxui::pdf` 支持 TrueType `/FontFile2` 简单字形轮廓——解析 head/maxp/cmap format4/loca/glyf/hmtx，按二次贝塞尔填充，PDF `/Widths` 推进，裁剪与软蒙版分层兼容；`pdf_demo` 内嵌最小 TTF 增加 `pdf_truetype=ok` 回归。进展（12-23 第十一批）：TrueType 复合字形（组件链、XY 偏移、F2Dot14 矩阵）落地并补 `pdf_truetype_composite=ok`。进展（12-23 第十二批）：Type0/CIDFontType2（Identity-H 双字节码直映 gid）落地并补 `pdf_type0_cid=ok`。剩余：CFF FontFile3/CIDFontType0、CID `/W` 宽度与非 Identity 映射、软蒙版任意指数 /TR 与遮罩内图像 XObject（已支持 Alpha、加权 Luminosity、嵌套 Form、/BC 与 N=1/2/3 的 /TR）。

### M7：终端、远程、Vim 与插件

- PTY 终端、SSH remote 后端、Vim 模式、插件协议与扩展点。
- 该阶段需先补平台/网络/沙箱能力，单独立项设计，不在早期承诺时间表。
- 设计稿已出（12-23）：`docs/design/流星语言WincM7设计-v1.md`。推荐方案：`lxpf::pty` POSIX FFI + 纯 lx VT 终端模型；纯 lx 核心模态 Vim 引擎；系统 OpenSSH + SFTP/PTY/LSP 隧道的 SSH remote 后端；外部进程 stdio JSON-RPC 插件协议。实施顺序建议 M7-1 终端 → M7-2 Vim → M7-3 插件 → M7-4 SSH remote。
- 进展（12-23 M7 剩余边界收口）：lxui painter 自绘 API 接入 Winc 终端（`terminal_paint.lx`）；Vim 增加 Visual Block 与宏；远端文件监视改为 SFTP STAT/READDIR 轮询并接入 `Editor.poll_watch`；新增 `examples/real_ssh_check/` 以临时 sshd + 真实 OpenSSH 验证 SFTP 与监视；`platform.c` 补 Windows ConPTY 实现（Windows 实机待验证）。
- 进展（12-23 M7-1a）：新增 `packages/lxpf/pty.lx` 与 POSIX PTY C 实现（openpty/fork/setsid/控制终端、argv 直启、非阻塞读写、resize + SIGWINCH、终止/回收），`lxpf::process` 新增 `proc_spawn_argv` 直启；`platform_demo`/`platform_ffi.rs` 覆盖 argv 不经 shell、PTY tty/resize/stty size/写入/cwd+TERM/终止回归；Linux 链接补 `-lutil`；下一步 M7-1b `terminal.lx` 屏幕模型与 VT 解析器。

## 4. `ui` DSL 使用原则

1. **默认用 `ui` DSL 声明界面结构**：`view.lx` 中优先用 `ui` 模板描述菜单栏、侧栏、标签、
   编辑行与状态栏；动态列表用 `ui` 多根片段 + `...${items}` spread 组装。
2. **只有 DSL 暂不支持的能力才落到 lxui 直接 API**：例如需要精确控制 `Style` 扩展属性、
   自定义绘制回调、动态子节点容器或事件绑定而 DSL 无法表达时，可调用 `Widget`/`Style`
   关联函数；必须在代码处写明原因并回写本文档 §6 与看板。
3. **能力缺口补回 DSL**：若某类直接 API 用法反复出现，应把缺口拆成任务补进 `ui` DSL，
   而不是长期绕开。
4. **验证方式**：视图测试既断言 `ui` 生成的 Widget 树/文本内容，也至少有一个经
   `layout_widget` + `render_widget` 的位图快照，避免只测结构不测渲染。

## 5. 第一阶段实现约定

- **位置模型**：`Position { line, col }` 的 `col` 按 Unicode 码点计；`TextBuffer` 内部行文本
  为 `str`，读写时通过 `chars()`/字节宽度换算，避免直接按字节下标切开多字节 UTF-8。
- **换行**：入口统一把 `\r\n`/`\r` 归一为 `\n`；行数组至少保留一个空行。
- **编辑事务**：一次用户编辑（含替换选区）只产生一个 `Transaction`，内部按顺序记录
  `Change { at, removed, inserted }`；撤销逆序应用，重做正序应用，同时恢复选区。
- **撤销策略**：用变更记录而非全文快照；同一光标处的连续纯插入合并为一条撤销记录（M2 已落地），替换/删除等仍各自成事务。
- **搜索**：M1 文件内查找按单行非重叠子串；替换全部走全文替换并记一条事务。
- **词法高亮**：M1 只做逐行 token 分类，不跨行解析；token 字节区间仅在单行内有效。
- **状态栏/标题**：显示文件名、行列、行数、语言、dirty 标记与搜索命中数，便于测试断言。

## 6. 已发现的语言 / lxui / 平台缺口

按用户要求：遇到缺失能力时，登记到 `.agents/TASKS.md`，并在对应代码位置加 `TODO`。

| 缺口 | 影响 | 代码位置 TODO | 处理阶段 |
| --- | --- | --- | --- |
| `core::file` 没有目录枚举/文件类型判断/文本读取便捷 API | 无法列出项目文件树、无法直接读整文件 | `core/file.lx` | M2 第二批已补 `list_dir`/`DirEntry`/`is_dir`/`is_file`/`read_to_string`/`write_string`；Winc 文件树与文本读写已切换 |
| `lxui` 的 `rich_text` 没有多样式 span / token 着色，只有单色 `Text` | 编辑区无法按语法 token 着色 | `packages/lxui/widget.lx`、`packages/lxui/dsl.lx` | M2 第一批已补 `Content::RichText`/`TextSpan`/`rich_spans` 与绘制；lxui 阶段 8 第十五批补 `<rich-spans>/<span>` 标签，Winc 编辑行已改用 `ui` DSL |
| `lxui` 缺可编辑文本视图（选区/光标/键盘消费/IME/剪贴板/滚动视口） | 无法完成真实编辑区交互 | 见 `.agents/TASKS.md` 已有条目，M2 前补 TODO 到对应 Widget/事件处理点 | M2 |
| `lxpf` 窗口与事件层仅有 `window_create`/最小按键事件，缺文本输入、修饰键、鼠标按键/滚轮、重绘循环与 IME | 无法启动可用桌面窗口 | `packages/lxpf/input.lx`（以及后续窗口事件绑定） | M2 第一批已补 `wait_event`/`present_frame_rgba`；第三批补鼠标按下/抬起/拖动/移动、滚轮与窗口尺寸实时查询（resize 轮询兜底）；第四批补键盘 UTF-8 文本/修饰键位图/独立修饰键事件，Winc 已接入快捷键与文本输入；第五批补触摸板精确滚动增量与系统剪贴板桥接；第六批补 Winc damage 帧缓存与按 `redrawn` 送帧；第七批补独立窗口 resize 事件（可拖拽调整尺寸）；第八批补完整 IME 候选/提交（NSTextInputClient + 预编辑显示/提交/取消）；M2 剩余缺口清零 |
| 跨包消费 `#[derive(Eq)]` 公开枚举报 `LX0249 未定义 trait Eq` | M1 模型测试不能用 `==` 比较 `TokenKind` | `crates/lx/src/derive.rs`、`sema.rs::resolve_trait_path` | 已修复（a6ad850）；`TokenKind` 改回 `#[derive(Eq)]` 与 `==`/`!=`，删除 `kind_code/same_kind` |
| `let x = match ...` 无类型标注时 struct 分支推断为空；`panic()` 在非 void match 分支按 `fn_ret` 生成 `(void)0` 导致 C 编译失败 | M1 的 `Document::/File` 包装被迫写类型标注、避开 panic 分支表达式 | `crates/lx/src/codegen.rs`（`gen_let` 与 `"panic"` 分支） | 编译器修复后清理绕开写法 |
| `lxui::png::encode` 在 960×600 大图上耗时约 40s（320×200 约 2.4s，随像素数超线性增长） | Winc 默认快照演示与测试很慢 | `packages/lxui/png.lx`（`encode` 顶部） | 后续性能任务：分析 optimal LZ77/动态 Huffman 或滤波热点；M1 测试用小视口 320×200 规避 |

> 上述缺口在实现到对应步骤时逐项复核；已由别人/别的分支补上的条目要从看板删除，TODO
> 也要同步移除，避免陈旧指针。

## 7. M1 验收清单

- `packages/linc` 可被 `lx check` 检查、`lx run packages/linc` 默认启动 GUI（`--headless` 无头运行、`--window` 兼容旧脚本），README 列有完整使用命令与参数表。
- 模型测试覆盖：多行插入/删除/换行、UTF-8 多字节列位置、选区替换、连续编辑后的撤销重做、
  撤销后新编辑清空 redo、查找与替换全部、词法 token 分类。
- 视图测试覆盖：`ui` DSL 壳生成菜单/侧栏/标签/编辑行/状态栏；可布局并渲染为非空位图；
  `--out` 能输出合法 PNG 签名（测试用 `--width 320 --height 200` 控制耗时，默认 960×600）。
- `crates/lx/tests/linc.rs` 接入并通过；文档、示例与看板同笔提交。

## 8. 风险与明确限制

- 上游 21 crate / 54 万行 Rust，M1 只覆盖编辑器核心子集；不得在文档或提交说明中宣称
  「Winc 已复刻完成」。
- 平台窗口与输入法、富文本着色、项目文件树在缺口补齐前只做模型/无头快照，避免把不可用
  的交互壳伪装成成品。
- 编辑器性能（大文件、增量高亮、全文撤销内存）在 M1 不设性能门槛；后续阶段单独建立
  基准并记录瓶颈。

## 9. 2026-12-23 GUI 可用性修复

- **macOS 交通灯**：`packages/lxpf/ffi/platform.c` 的窗口 `styleMask` 补 `NSClosableWindowMask`/`NSMiniaturizableWindowMask`（关闭/最小化按钮不再置灰）；调整 `setActivationPolicy:Regular` → `activateIgnoringOtherApps:` → `makeKeyAndOrderFront:` 顺序并设置 `setReleasedWhenClosed:NO`；`LxpfWindowDelegate` 新增 `windowShouldClose:` 置关闭标志，`wait_event` 返回 `EVENT_QUIT` 走既有安全销毁路径。
- **文本可读性**：`packages/lxui/font.lx::glyph_pixel` 修正 bit0/bit7 位序错误（水平镜像），`packages/linc/view.lx` 中暗色主题下的 `text` 标签全部改为显式主题色的 `plain_span_widget`；侧栏树、编辑区、预览区滚动容器补 `w_fill/h_fill/overflow_hidden`，恢复侧栏文件树与底部状态栏；标记符号改 ASCII 避免点阵字体缺字占位块。
- **回归**：`font_demo` 断言同步；`./lx.sh run packages/linc -- --headless --width 960 --height 600 --out ...` 渲染出可读菜单/侧栏/编辑区/状态栏。

## 10. 2026-12-23 高 DPI 清晰度与 macOS 原生顶栏菜单

- **Retina / HiDPI 渲染**：`lxpf::window` 新增 `window_scale(window): f32`（读取 NSWindow `backingScaleFactor`，无窗口或非法值回退 1.0，钳制上限 8.0）；`platform.c::lxpf_present_frame` 把 CALayer 的 `contentsScale` 设为窗口缩放因子并设置 `contentsGravity="resize"`，避免 1× 位图在 Retina 屏被系统放大 2× 发虚；`LxpfWindowDelegate` 监听 `windowDidChangeBackingProperties:` 触发 `EVENT_RESIZE`，窗口跨屏时重新取 scale 重绘。`app.lx::run_window` 用 `cur_scale` 传给 `render_frame_cached`，resize 时同时更新尺寸与 scale。
- **原生等宽字形接入**：新增 `packages/linc/textfont.lx`，启动时用 `lxpf::font` 通过 CoreText 加载系统等宽字体（`SFNSMono.ttf` 优先，回退 `Menlo.ttc`），将 ASCII 0x20–0x7E 光栅化为 64px 高字形并注册到 `lxui::paint::glyph_cache`（`register_glyph`），替代内置 8×8 点阵放大后的糊边文字；加载失败静默回退点阵字体；同时向 `lxui::paint::set_glyph_provider` 注册 `register_missing_glyph`，绘制遇到未注册的非 ASCII 码点时按需用系统中文字体（Hiragino Sans GB → STHeiti Light → Arial Unicode）光栅化 64×64 全角字形并注册到扩容后的字形缓存（上限 4096），替代白色占位块。`main.lx` 在 GUI 与无头路径开头都调用 `setup_default_font()`。
- **macOS 原生菜单栏**：`lxpf::window` 新增 `menu_begin(app_name)` / `menu_add_submenu(title)` / `menu_add_item(title, key, modifiers, action_id)` / `menu_add_separator()` / `menu_end()` 与 `MENU_ACTION_*`、`MENU_MOD_*` 常量；`platform.c` 通过 Objective-C runtime 构建 `NSMenu` + 动态 `LxpfMenuDelegate`，设置 `NSProcessInfo.processName`，调用 `finishLaunching` 后 `setMainMenu:` 安装到 `NSApp.mainMenu` 并激活。应用菜单为 **Winc**（About Winc / Hide Winc / Hide Others / Show All / Quit Winc），顶级子菜单为 File / Edit / Find / View / Help；标准应用动作由负数 tag 在 shim 内处理（Quit 置关闭标志走 `EVENT_QUIT` 安全退出），宿主动作写入 `g_menu_action`。
- **菜单事件与动作派发**：`lxpf::input` 新增 `EVENT_MENU = 9` 与 `window::event_menu_action(window)`（读取并清空动作 id）；`app.lx::install_app_menu` 构建菜单，`EVENT_MENU` 分支把 id 映射为 `quick_open`/`save`/`close`/`undo`/`redo`/`cut`/`copy`/`paste`/`select_all`/`find_next`/`project_search`/`project_replace`/`command_palette`/`toggle_sidebar`/`cycle_theme`/`preview_toggle` 并复用到 `Editor::dispatch_action`；cut/copy/paste 与键盘路径一致桥接系统剪贴板，动作返回变更后按当前 scale 重绘送帧。快捷键与 `keys.lx::default_keymap` 对齐，原生菜单项触发时不会重复落字。
- **验证**：`lx check`、`lx fmt` 与无头快照通过；真实 Retina 窗口启动后文字清晰无发虚（窗口从终端/后台启动时由系统决定是否抢占前台焦点，菜单栏内容随应用激活切换为 Winc）。

## 11. 2026-12-23 标题栏交通灯与菜单应用名修复

- **根因**：`lxpf` 的事件循环用 `nextEventMatchingMask:` 直接取走所有事件，内容区鼠标事件交给 Winc 自己处理，但标题栏/边框上的鼠标事件也被一并吞掉，从未调用 `NSApp sendEvent:`；所以关闭/最小化/最大化按钮虽然已显示为可用颜色，点击却不会触发 `NSButton`/`NSWindow` 动作。
- **事件分流**：`platform.c` 新增 `lxpf_route_window_chrome_event(window, event, type)`：鼠标事件按事件 `windowNumber` 与 `g_content_view` 的 `frame` 判断是否在内容区内；内容区仍按原路径返回 `EVENT_MOUSE`，内容区外（标题栏、交通灯、边框、标题栏拖动/双击）交给 `[NSApp sendEvent:]` 由 AppKit 处理。内容区左键按下时若窗口不是 key window，会调用现代 `NSApplication.activate`（旧系统回退 `activateIgnoringOtherApps:`）并 `makeKeyAndOrderFront:`。
- **应用菜单名**：`NSApplication` 在 `finishLaunching` 时缓存应用名，之前只在 `menu_begin`（finishLaunching 之后）调用 `NSProcessInfo.setProcessName:`，所以顶栏粗体显示临时可执行文件名 `lx-main-*`。现在 `window_create` 在 `sharedApplication` 之前用窗口标题设置进程名，并在 `menu_begin` 再同步一次；顶栏正确显示 **Winc**。Dock 标签取可执行文件名，因此 `lx run` 把包入口临时可执行文件命名为 `lx-run-<pid>/<[[bin]] name 首字母大写>`（Linc 为 `Linc`）；Dock 图标由 `lxpf::window::app_set_icon` 加载包内 `assets/linc.icns`（Apple 标准留白底板 + 行草连笔 L + 青蓝紫流星尾与四角星芒，矢量母版见 `packages/linc/assets/linc.svg`）。
- **验证**：进程内构造真实 `NSEvent`（点击 `standardWindowButton` 中心）驱动 `lxpf_wait_event`：关闭按钮触发 `EVENT_QUIT` 且窗口隐藏，最小化按钮使 `isMiniaturized=1`，绿色按钮进入全屏（窗口 frame 变为屏幕尺寸）；真实 GUI 启动后顶栏显示 `Winc File Edit Find View Help`。

## 12. 2026-12-23 全屏切换卡顿修复（渲染快路径 + 过渡期延后重绘）

- **根因**：点击绿色按钮进入全屏时，AppKit 会先播放约 0.9 秒的全屏过渡动画；`lxpf` 的 `windowDidResize:` 在过渡期间就置 `g_resize_pending`，`app.lx` 收到 `EVENT_RESIZE` 后立即在主线程同步重绘 2× Retina 全屏位图（5120×2832，约 14.5M 像素）。原实现逐像素走 `fill_rect → blend_pixel → over/clamp01/unit_to_u8`，且每个裁剪图层用逐元素 `Vec::filled` 清零，单次 `render_frame(..., 2.0)` 约 5.9 秒，主线程阻塞导致 AppKit 过渡冻结，表现为黑色全屏画面卡住数秒。
- **lxui 绘制快路径**：
  - `Bitmap::new` 改用 `RawBuf<u8>::zeroed(n).to_vec()` 连续分配/清零，替代逐元素 push 的 `Vec::filled`，消除全屏裁剪层的上百毫秒分配开销。
  - 新增 `Bitmap::fill_solid_rect(x0, y0, x1, y1, color)`：不透明矩形（像素对齐或内部满覆盖区）直接按行写预乘 RGBA8，只对亚像素边界走原逐像素覆盖率混合；`clear` 与 `fill_solid_rect` 按 8/4 像素展开循环，摊薄循环回边 GC safepoint 开销。
  - `Bitmap::composite` 改为行内连续索引，取消每像素 `index()` 函数调用，并为「源 alpha=255、opacity=1」提供直接拷贝快路径；半透明/裁剪语义保持不变。
  - 实测 `render_frame(ed, 2560, 1416, 2.0)`（debug lx，5120×2832）从 5916ms 降至约 320ms（layout 1ms / filled 33ms / paint 285ms）；`lxui` 54 项与 `linc` 12 项回归全绿。
- **全屏过渡期延后重绘**：`platform.c` 的 `LxpfWindowDelegate` 注册 `windowWillEnterFullScreen:` / `windowDidEnterFullScreen:` / `windowWillExitFullScreen:` / `windowDidExitFullScreen:`；过渡期间 `windowDidResize:` 不再置 `g_resize_pending`，避免 `EVENT_RESIZE` 触发同步重绘打断 AppKit 动画；过渡结束回调再置 `g_resize_pending = 1`，由事件循环按最终尺寸与 `backingScaleFactor` 重绘一次。全屏/退出全屏动画本身可流畅完成，动画结束后约 0.3 秒完成高清帧刷新。
- **验证**：进程内 `NSEvent` 点击绿色按钮 + `lxpf_wait_event` 计时 harness 确认过渡期间（约 925ms）无 `EVENT_RESIZE`，过渡结束只收到一次最终尺寸（2560×1440）的 `EVENT_RESIZE`；无头 2× 渲染计时如上；六条门禁通过。

## 13. 2026-12-23 全屏下交通灯按钮点击修复（全屏覆盖窗口事件分流）

- **现象**：全屏后点击绿色按钮无法退出全屏，点击红色关闭按钮无响应。
- **根因**：macOS 原生全屏时，标准窗口按钮不再位于主窗口，而是被 AppKit 移到独立的 `NSToolbarFullScreenWindow` 覆盖窗口（内容视图 `NSToolbarFullScreenContentView`，`windowNumber` 与主窗口不同），悬停顶部时滑入显示。`lxpf_route_window_chrome_event` 原先第一行就判断 `ev_win != our_win` 并返回 0，导致全屏覆盖窗口上的鼠标按下/抬起事件落入宿主内容区事件分支（按覆盖窗口坐标命中内容），从未交给 AppKit，因此绿/红/黄按钮全部无响应。
- **修复**：`platform.c` 中 `lxpf_route_window_chrome_event` 对 `windowNumber` 不等于主窗口的鼠标按键/拖拽事件统一调用 `[NSApp sendEvent:]` 并返回已消费；主窗口内的事件仍按内容视图命中区分内容区与标题栏/边框，窗口化下的关闭/最小化/全屏行为不变。
- **验证**：进程内 harness 进入全屏后悬停显现覆盖标题栏，向 `NSToolbarFullScreenWindow` 投递真实 `NSEvent` 点击：绿色按钮触发退出全屏（过渡结束 `styleMask` 清除 FullScreen），红色按钮触发 `windowShouldClose` 并隐藏窗口（`g_window_closed=1`）；窗口化下最小化/进入全屏/关闭回归通过，六条门禁通过。

### M6 第十四～二十一批（PDF 字体与软蒙版收口，12-23）

- 第十四批：PDF CFF `/FontFile3` 简单字体轮廓（Type1C INDEX/DICT/charset、Differences 映射、Type2 基础曲线与子程序）。
- 第十五批：OpenType `OTTO` 包装提取 `CFF ` 表复用 CFF 解析。
- 第十六批：Type0 `/CIDFontType0` 与 CID-keyed CFF（ROS 判定、charset CID 映射、`/DW`）。
- 第十七批：Type2 `hh/vv/hv/vhcurveto` 与 `rcurveline/rlinecurve`。
- 第十八批：软蒙版 `/TR` 任意正指数（标量实数 `/N` 与 `exp(N·ln x)`）。
- 第十九批：软蒙版 Form 内图像 XObject（解析自身 `/Resources /XObject` 并在 `Do` 按 CTM 绘制）。
- 第二十批：Type2 茎提示与 `hintmask/cntrmask` 掩码字节跳过。
- 第二十一批：CFF DICT `30` 实数编码与 Type2 `255` 16.16 定点数。

对应 `pdf_demo`/`lxui.rs` 新增 `pdf_cff`、`pdf_cff_otto`、`pdf_cidfonttype0_cff`、`pdf_cff_curves`、`pdf_softmask_tr_n05`、`pdf_softmask_image`、`pdf_cff_hintmask`、`pdf_cff_fixed` 断言；M6 预览富渲染的 PDF 边界收口。仍排除非 macOS OCR。

## 14. 2026-12-25 Linc 界面三项修复（去自绘菜单条、滚动条、光标）

- **去掉 macOS 下的菜单栏**：macOS 已经有 `lxpf` 安装的原生顶栏菜单（`app.lx::install_app_menu`），窗口内 `view.lx` 又用 `ui` DSL 自绘了一条 File/Edit/Find/View/Help 菜单条，造成重复。移除 `build_shell` 中的 `<menu-bar>` 与 `menu_bar`/`menu_item` import，`MENU_HEIGHT` 由 32 改为 0，所有几何（标签栏、编辑区、侧栏、可见行数）自动上移；原生菜单与 `EVENT_MENU` 动作路径不变。
- **滚动条可拖动、滚轮可滚**：
  - 侧栏新增 `Editor::sidebar_scroll` 状态与 `set_sidebar_scroll`/`scroll_sidebar_by`（0..`sidebar_max_scroll` 钳制），`build_shell` 侧栏内容放进 `.scroll_both(true).scroll_to(0, offset)` 的滚动容器并 `.overflow_hidden()`，溢出时在右侧叠加 4px 轨道与按比例计算的拇指盒；编辑区同样用 `.scroll_both(true)` 容器并按 `viewport_top` 平移绘制行，溢出时叠加轨道/拇指。
  - 关键修复：滚动容器必须 `.scroll_both(true)`，否则 `both_axes=false` 时内容宽度撑大容器、`overflow_hidden` 在 X 轴不裁剪，导致行宽变化触发整列 damage 溢出（`interaction_check` 的 `check_damage_redraw` 曾因此失败）。
  - `view.lx` 导出 `ScrollbarGeom` 与 `sidebar_scrollbar_geom`/`editor_scrollbar_geom`/`sidebar_scrollbar_hit`/`editor_scrollbar_hit`/`scrollbar_grab_offset`/`scrollbar_offset_for_y`；轨道 x 与绝对定位 `right(SCROLLBAR_RIGHT)` 对齐（`rect_x + rect_w - SCROLLBAR_RIGHT - SCROLLBAR_W`），侧栏隐藏时命中恒为 false。
  - `app.lx` 事件循环：`MOUSE_DOWN` 先命中滚动条（侧栏优先）→ 记录 `scroll_drag_mode`（1 侧栏 / 2 编辑区）与抓取偏移，按轨道位置跳转；`MOUSE_DRAG` 按抓取偏移换算偏移并写回 `sidebar_scroll` / `viewport_top`（编辑区经 `scroll_by`）；`MOUSE_UP` 结束拖拽。`EVENT_SCROLL` 按指针是否在侧栏区域分流：侧栏按 `lines * SIDEBAR_ITEM_H` 滚 `sidebar_scroll`，否则 `ed.scroll_by(lines)`。`EVENT_RESIZE` 重新钳制 `sidebar_scroll`。
- **编辑区光标**：`build_shell` 在编辑区叠放层绘制插入符盒（宽 2、高 `LINE_HEIGHT - 2`，后改为宽 2、高 12 居中与 530ms 闪烁，见 §16；颜色改为暗色纯白 `#ffffff`/亮色主题前景深色，见 §28），位置由 `doc.selection.cursor`（行/字符列）与 `viewport_top` 计算，考虑 IME 预编辑偏移；光标行不在视口内、终端聚焦或应用失活/焦点不在编辑区/浮层打开时不绘制（§28）。
- **回归**：`packages/linc/examples/interaction_check/main.lx` 新增 `check_ui_scrollbar_cursor_menu`（`MENU_HEIGHT == 0`、侧栏 40 项滚动几何/命中/抓取/钳制/渲染像素变化、60 行长文档编辑区滚动几何/命中/`scroll_by`/拇指移动/像素变化、光标像素与终端聚焦隐藏、caret 移动后像素位置），`check_mouse_hit_test` 的可见行数期望随 `MENU_HEIGHT=0` 由 10 改为 12；`interaction_check=ok`，无头快照确认无自绘菜单条、有光标、有滚动条。

## 15. 2026-12-25 Linc 侧栏文件树展开与点击修复

- **现象**：侧栏点击文件/文件夹/展开箭头都无反应；侧栏滚动后点击命中错位。
- **根因**：`view.lx::sidebar_index_at` 用 `y - sidebar_items_top()` 直接除行高，没有加回 `Editor.sidebar_scroll` 的滚动偏移，也没排除视口下方区域，侧栏滚动后点到的是别的行或越界；`TreeEntry` 只有根目录直接子项，`Workspace` 没有展开态，`app.lx` 的文件夹分支只调用 `refresh_tree`，无法展开。
- **改动**：
  - `workspace.lx`：`TreeEntry` 新增 `depth`；`Workspace` 新增 `expanded: Vec<str>`、`is_expanded`/`toggle_expanded`；新增 `expanded_contains` 与 `flatten_dir(dir_path, depth, expanded)`（目录在前、同类按名升序，对已展开目录递归子项，深度上限 8）；`refresh_tree` 按 `expanded` 扁平化。
  - `editor.lx`：新增 `flatten_remote_dir`，远端工作区 `refresh_tree` 同样按 `expanded` 递归列出 SFTP 目录。
  - `view.lx`：新增 `sidebar_index_at_height(ed, x, y, height)`（`rel = y - sidebar_items_top() + sidebar_scroll`，`height > 0` 时排除视口下方），`sidebar_index_at` 委托之；新增 `hit_test_in_height`，`hit_test_in` 委托之；`build_shell` 侧栏行按 `depth` 缩进，目录行首用 `Widget::icon` 绘制 `lxui` 内置矢量图标 `chevron_down`（已展开）/`chevron_right`（折叠），文件行留等宽占位，行高保持 `SIDEBAR_ITEM_H`；活动行（侧栏与标签栏）不再用 `* ` 字符前缀，侧栏活动行改用 `theme.selection` 蓝色背景高亮，选中/未选中文件名字保持左对齐。标签栏虽复用 `Widget::tabs`（保留底边 1px 分隔线），但显式覆盖为 `Style::row().w_fill().h(TAB_BAR_HEIGHT).overflow_hidden()` 水平排布，与 `tab_index_at` 的水平命中一致，避免多标签竖排溢出覆盖正文首行。
  - `app.lx`：`MOUSE_DOWN` 改用 `hit_test_in_height`；`HitTarget::Sidebar` 目录分支调用 `toggle_expanded` + `refresh_tree`，钳制 `sidebar_scroll` 并更新状态栏 `Expanded/Collapsed <path>`。
- **回归**：`interaction_check` 新增 `check_sidebar_tree_expand`（临时目录 `alpha/sub`、`beta`、`root.lx`：初始 3 项、展开 `alpha` 5 项且 `sub` 在 `a.lx` 前、展开 `alpha/sub` 6 项、折叠/再展开、40 行滚动后 `sidebar_index_at_height`/`hit_test_in_height` 命中第 2 项且视口下方返回 -1）；`interaction_check=ok`，无头快照正常。

## 16. 2026-12-25 Linc 插入符闪烁、垂直居中与当前行高亮

- **现象**：编辑区插入符不闪烁；插入符比正文偏高/偏低、与 `}` 等字符没有垂直居中；当前行没有背景提示，很难一眼定位光标所在行。
- **垂直居中**：`view.lx` 新增 `EDITOR_FONT_SIZE = 13.0`、`CARET_WIDTH = 2.0`、`CARET_HEIGHT = 12.0`；点阵字形占 13px 行盒上部，因此插入符改为 `top = 行顶 + (EDITOR_FONT_SIZE - CARET_HEIGHT) * 0.5`（0.5px），中心落在 `行顶 + 6.5px`，与字形行盒中心一致（取代 §14 的 `top + 1`、`高 LINE_HEIGHT - 2` 方案）。`cursor_blink_on = false` 时插入符盒仍保留，但 `accent` alpha 置 0，保证缓存帧只重绘插入符区域且能擦除上一相位。
- **闪烁**：`Editor` 新增 `cursor_blink_on: bool`（默认 `true`）；`app.lx` 事件循环常量 `CURSOR_BLINK_MS = 530`，空闲 `EVENT_NONE` 节拍翻转相位并走 `render_frame_cached`（有 damage 才 `present_frame_rgba`）；键盘、IME、菜单、非移动类鼠标事件以及实际发生滚动的滚轮事件重置为显示并刷新时间戳（无溢出的文件/侧栏里空滚滚轮不重置、不打断闪烁，见 §27），终端聚焦或无文档/IME 组合时只更新时间戳不翻转；隐藏相位被输入唤醒时补一次重绘。缓存路径下开关相位均触发 damage，稳态帧不重绘。
- **当前行背景**：`build_shell` 在编辑区 stack 最底层（文字层之前）放绝对定位盒 `left(0).right(0).top(行顶).h(LINE_HEIGHT)`，颜色 `theme.accent.alpha(CURRENT_LINE_ALPHA = 0.10)`，覆盖整行含 gutter 与右侧空白；光标行滚出视口时不绘制，光标换行后高亮跟随。暗色主题下相对背景 RGB 增量约 `(4, 11, 22)`，克制但可辨认，三套主题均复用 accent。
- **回归**：`packages/linc/examples/interaction_check/main.lx` 的 `check_ui_scrollbar_cursor_menu` 新增像素断言：插入符扫描行中心与 13px 行盒中心偏差 ≤0.5px；当前行左侧 gutter 与右侧空白均出现淡色背景、与相邻行不同且单通道增量 ≤40；光标移到第 2 行后高亮交换；`cursor_blink_on=false` 时插入符像素消失但当前行高亮保留，`render_frame_cached` 开关相位均 `redrawn=true`、稳态 `redrawn=false`。`interaction_check=ok`；无头 960×600 快照确认当前行整行淡蓝背景与居中插入符。

## 17. 2026-12-25 Linc 字体对齐 Winc 默认字体

- **现象**：Linc 侧栏文件树用等宽字体、行高 32、字号 14，而 Winc 文件树是系统 UI 比例字体 SF Pro 13、行高 24，Linc 看起来文字间隔明显偏大；同时 Linc 的平台字形位图把 ascent+descent 整条行盒压进目标字号，13px 文本的实际 em 只有约 11px，字形偏小发虚。
- **上游口径**：Winc UI 默认 `UI_FONT=13`、`TREE_ROW=24`，字体取 `SFNS.ttf` 的 `wdth=100/opsz=28/wght=400`（等价 `.SFNS-Regular`）；编辑区默认 SF Mono `wght=400`（Regular）。直接按路径打开 `SFNS.ttf` 取到的是可变字体默认实例 `.SFNS-UltraCompressedUltralight`，`SFNSMono.ttf` 默认是 Light，必须显式取 Regular 实例。
- **改动**：
  - `packages/lxpf/ffi/platform.c` / `font.lx`：新增 `lxpf_font_load_system_ui()`（`CTFontCreateUIFontForLanguage(kCTFontUIFontSystem, 12.0, NULL)` 取 SF Pro Regular）、`lxpf_font_load_weighted(path, weight)`（`CTFontDescriptorCreateCopyWithVariation` 固定 `wght` 轴，SF Mono 400 → Regular）、`lxpf_font_text_ascent()`（26.6 定点像素 ascent）。
  - `packages/lxui/font.lx` / `paint.lx` / `widget.lx`：新增比例前进宽度表与全局等宽/比例口径切换、字形族（0 共享 / 1 界面比例 / 2 等宽）、em 口径字形（`em_px`/`baseline_px`，按目标字号缩放、基线落在 0.86em）、4×4 超采样双线性采样；未注册时保持原画法与像素行为（详见 lxui 设计稿 §7.187）。
  - `packages/linc/textfont.lx`：启动时分别加载 SF Mono Regular（回退 Menlo）与系统 UI 字体（回退 Helvetica），44×76 左右按 em=64px 光栅化 ASCII 并附基线；UI 字体按码点真实 advance 登记比例表；中文仍用 Hiragino Sans GB 等系统中文字体按需光栅化为 64px em 共享字形；符号/emoji 走 RGBA 彩色字形路径以还原 ✅ 等原生颜色。
  - `packages/linc/view.lx`：`SIDEBAR_ITEM_H` 32→24（对齐 Winc `TREE_ROW`），侧栏文件名 14→13（对齐 Winc `UI_FONT`），编辑区 `rich-spans`/空行标签加 `.mono()` 走 SF Mono 等宽族。
  - `packages/linc/examples/interaction_check/main.lx`：侧栏滚动命中期望按行高 24 改为 `2 * SIDEBAR_ITEM_H`。
- **验证**：`lx run packages/linc -- --headless packages/linc/main.lx --out /tmp/linc_font2.png` 960×600 快照确认侧栏 SF Pro 比例字距/行高 24、编辑区 SF Mono Regular 13px 清晰且基线对齐；中文测试文件快照（中文注释、标识符与字符串）无白块、与拉丁字符同基线；`interaction_check=ok`；`linc` 19 项、`lxui` 118 项回归全绿；六条门禁通过。

## 18. 2026-12-25 Linc 侧栏文件行 hover 背景

- **现象**：鼠标悬停侧栏文件/文件夹行时没有任何视觉反馈；Winc 文件树 hover 行会显示圆角浅灰底。
- **参考**：对比 Winc 截图采样，暗色主题下文件树背景约 `#282c33`、hover 行约 `#33373d`（约等于在背景上叠加 5% 白色），圆角 6px；选中行仍是蓝色底且优先于 hover。
- **改动**：
  - `packages/linc/editor.lx`：`Editor` 新增 `sidebar_hover: i32`（默认 -1）与 `set_sidebar_hover(idx)`（低于 -1 归一为 -1，返回是否变化，避免重复事件触发重绘）。
  - `packages/linc/view.lx`：文件树行样式在未选中且 `ed.sidebar_hover == fi` 时使用 `theme.foreground.alpha(0.06)`（暗色下约 `#252528`，比 Linc 背景 `#18181b` 略亮；亮色/高对比主题随主题前景色自适应），选中行继续使用 `theme.selection`；行本身 `rounded(6.0)`。
  - `packages/linc/app.lx`：新增 `sidebar_hover_index(ed, mx, my, height)`（隐藏侧栏、指针不在侧栏宽度或文件树视口内、越界均为 -1）；`MOUSE_MOVE`（非拖拽、非滚动条拖动）更新悬停并仅在变化时重绘；文件夹展开/折叠和侧栏滚轮滚动后用当前指针位置重算索引，避免行序变化后高亮错行。
  - `packages/linc/examples/interaction_check/main.lx`：新增 `check_sidebar_hover_style`——悬停行背景变亮、随索引移动、离开恢复、重复设置不产生变化、选中行 hover 保持蓝底不变。
- **验证**：`interaction_check=ok`；既有 `linc` 回归通过。

## 19. 2026-12-25 Linc 侧栏文件/文件夹图标

- **现象**：侧栏文件树里文件行没有图标，仅文件夹行有展开/折叠箭头；用户要求给常见文件类型加图标，文件夹同时支持展开与折叠两种图标（参考 Winc 文件树）。
- **图标映射**：新增 `packages/linc/fileicons.lx`，复用 `lxui::icons` 内置矢量图标，不新增位图资源：
  - 文件夹：`folder_icon_name(expanded)` —— 折叠 `folder`、展开 `folder_open`，与行首 `chevron_right`/`chevron_down` 一起构成「箭头 + 文件夹」双图标；
  - 常见文件名：`README*`→`file_info`、`LICENSE*`/`COPYING`→`file_license`、`.gitignore/.gitattributes/.gitmodules`→`file_git`、`.env*`→`file_key`、`Dockerfile*`/`docker-compose*`→`file_docker`、`Makefile/justfile/CMakeLists.txt`→`file_config`、`Cargo.toml/package.json/pyproject.toml/go.mod`→`file_package`、`*.lock`/`Cargo.lock`/`package-lock.json` 等→`file_lock`；
  - 扩展名：`.md/.markdown/.mdx`→`file_markdown`、`.json/.jsonc`→`file_json`、`.toml/.yaml/.yml/.ini/.cfg/.conf`→`file_config`、`.sh/.bash/.zsh/.fish/.ps1`→`file_shell`、`.txt/.log/.rst`→`file_text`、`.pdf`→`file_binary`、图片/压缩包/字体/音频/视频→`file_image`/`file_archive`/`file_font`/`file_audio`/`file_video`、`.csv/.tsv/.xml/.proto/.graphql`→`file_data`、`.diff/.patch`→`file_diff`、`.lx/.rs/.py/.js/.ts/.c/.h/.cpp/.go/.java/.swift/.html/.css` 等源码→`file_code`，其余回退 `file`；
  - 配色：`file_icon_color(name, theme)` 按类别映射主题语义色（Markdown/info `accent`、JSON/license/key `warning`、shell/data `success`、binary/git `danger`、package/config/archive 橙色、image/font 紫色、audio/video 粉色、docker 天蓝）；`file_code` 再按语言细分（`.lx` 天蓝、`.rs` 橙、`.py` 绿、`.js` 黄、`.ts` 蓝、`.vue/.svelte` 青绿、HTML 橙、CSS 蓝、C/C++/Go 用主题 accent），未识别回落 `theme.muted_foreground`。
- **布局**：`view.lx::build_shell` 的文件行仍保留 18px 箭头列占位，图标与文件夹图标同列（x≈28），文件名与文件夹名同列（x≈46）；文件夹行顺序为 `chevron_* → folder/folder_open → 名称`，文件行 `file_* → 名称`，行高 24、圆角 6px、hover/选中行背景规则沿用 §18。
- **能力检查**：`fileicons::has_file_icon(name)` 包装 `lxui::icons::has_icon`，供回归确认所有映射图标真实存在（未命中会空白）；后续新增文件类型只需扩展映射表。
- **回归**：`interaction_check` 新增 `check_file_icons`：断言文件夹折叠/展开图标名分别为 `folder`/`folder_open` 且均存在；覆盖 `.lx/.rs/.py/.ts`、`Cargo.toml`、`lx.toml`、JSON、README/AGENTS/LICENSE、shell/txt/lock/图片/压缩包/Dockerfile/.gitignore/.env 与未知扩展名的映射；所有映射图标 `has_file_icon` 为真且颜色 alpha > 0；渲染 4 行（文件夹 + `.lx`/MD/JSON）确认每行图标区域均有绘制像素，切换文件夹展开态后箭头+文件夹图标区域像素发生变化。
- **验证**：`lx run packages/linc/examples/interaction_check` 输出 `interaction_check=ok`；无头 960×600 快照确认侧栏「箭头+文件夹/文件彩色图标+名称」列对齐、`README.md`/`lx.toml`/`lx.lock`/`.lx` 文件与文件夹图标清晰可辨。

## 20. 2026-12-25 Linc 侧栏文件图标对齐 Winc（独立符号 + 语言缩写 + 成对配色）

- **现象**：§19 首版把全部文件映射到 `file_*` 图标，这些图标都带同一张「折角纸页」外框，只靠纸面上的小记号区分；一列文件看过去全是相似纸页，不如 Winc 文件树一眼可辨。
- **Winc 口径**：Winc 的文件图标并不套纸页外框，而是按 `winc-theme::file_kind` 选择 cpui-icons 的独立语义符号（`GitBranch` / `Hash` / `Prompt` / `Lock` / `Cube` / `Gear` / `Award` / `InfoLetter` / `Key` / `AngleBrackets` 等）；主流语言在 16px 图标位里画 2~3 字母缩写（TS/JS/PY/GO/RS/C/C++/C#/KT/RB/SW/TEX），其余语言画尖括号并按语种配色；深/浅主题各用一套成对调色板（如 GIT `#F0806A/#C4442E`、DOC `#8FB3D9/#44709E`、PACKAGE RUST `#E79A6C/#B4551E`、PYTHON `#6CA6E0/#2F6FB0`）。cpui-icons 与 lxui 内置图标同源（Apache-2.0），无需引入位图资源，也不复制 Winc 的 GPL 源码。
- **改动**：
  - `packages/linc/fileicons.lx` 重写为 `classify(name) -> token` 单入口：整名规则（Docker/Git/锁文件/各生态包清单/构建脚本/版本文件/.env/README/LICENSE）优先于扩展名，README/LICENSE 这类文档名只在扩展名未命中或本身是文档/Markdown 时覆盖（`README.rs` 仍显示 RS）；`file_icon_name` 输出 lxui 独立符号，`file_icon_monogram` 输出语言缩写文本，`file_icon_color` 按 `theme.background` 明暗选择 Winc 深/浅成对色。
  - 映射对齐 Winc 截图：`.gitignore/.gitattributes/.gitmodules`→`git_branch`（橙红）、`*.md`→`hash`（蓝，README 例外用 `info_letter` `i`）、`LICENSE*`→`award`（金）、`*.sh`/Makefile/构建脚本→`prompt` `>_`（绿）、`*.lock`→`lock`（灰）、`Cargo.toml`/`package.json`/`go.mod` 等包清单→`cube`（按生态 NPM 红/Rust 橙/Go 青/Python 蓝）、`*.toml/*.yaml/*.ini`→`gear`（TOML 橙、YAML 红、INI 灰）、JSON/XML→`braces`（黄）、CSV/XLSX→`table`（绿）、SQL→`database`（黄）、图片→`image`（紫，SVG/矢量黄）、压缩包→`zipper`（棕）、音视频→`music_note`/`play_square`（粉/红）、字体→`font`（红）、二进制→`file_binary`（灰）、证书/密钥→`lock`（金）、Docker→`containers`（蓝）、项目文件→`folders`（蓝）、PDF→`file_text`（红）、纯文本→`file_text`（灰）、未识别→`file`（纸页）。
  - 语言图标：`.lx`→`LX`（天蓝，本项目扩展）、`.rs`→`RS`（Rust 橙）、`.py`→`PY`（Python 蓝）、`.js/.jsx`→`JS`（黄/React 青）、`.ts/.tsx`→`TS`（蓝/React 青）、`.go`→`GO`（青）、`.c/.cpp`→`C`/`C++`（蓝）、`.cs`→`C#`（紫）、`.kt`→`KT`（紫）、`.swift`→`SW`（橙）、`.rb`→`RB`（红）、`.tex`→`TEX`（绿）、`.java`→`coffee`（橙）、`.zig`→`zap`（橙）；`view.lx::file_monogram_widget` 用 SF Pro Semibold 9.6px（3 字母 8.2px）在 16×16 图标位居中绘制彩色缩写，其余仍用 `Widget::icon` 16px 矢量图标。
  - 文件夹图标配色从 `theme.accent` 改回 `theme.muted_foreground`，与 Winc `palette.folder = text_muted` 一致；折叠 `folder`、展开 `folder_open` 双图标保持不变。
- **回归**：`interaction_check::check_file_icons` 更新为 Winc 口径——断言全部语言缩写（LX/RS/PY/JS/TS/GO/C/C++/C#/KT/SW/RB/TEX 与 Java/Zig 特殊图标）、独立符号映射、`README.rs` 不被文档名覆盖、所有映射图标真实存在、深/浅主题色不同；渲染像素回归覆盖文件夹行 + `main.lx` 字母图标 + `README.md` `i` + `settings.json` 花括号，并验证文件夹折叠/展开像素变化。
- **验证**：`interaction_check=ok`；临时目录 42 种文件的无头 420×960 快照与 Winc 截图逐项对照，git/README/Markdown/shell/lock/Cargo/配置/LICENSE/语言缩写/图片/压缩包等图标形状与色相均可一眼区分；六条门禁通过。

## 21. 2026-12-25 Linc 滚动条样式：加宽滑块 / 无轨道 / 悬停显示

- **需求**：用户反馈滚动条过细、离右侧分割线太远，且有灰色轨道、常驻可见干扰界面；要求：加宽 2px、贴着右边分割线留 2px 间距、不显示轨道只保留滑块、默认隐藏且鼠标移入滚动区域才显示。
- **改动**：
  - `view.lx`：`SCROLLBAR_W` 4→6px；`SCROLLBAR_RIGHT` 6→2px；`rounded` 改为宽度一半的胶囊圆角（3px）。滚动条从侧栏/编辑区内部容器移到 `main_row` 栈顶层，使用窗口/主区域坐标直接定位：侧栏滑块 `track_x = SIDEBAR_WIDTH - 2 - 6 = 192..198`（右缘距 x=200 的分割线 2px）；编辑区滑块 `track_x = editor_pane_right - 2 - 6`（无预览时右缘距窗口右边界 2px，打开预览时停靠编辑区/预览分隔线左侧 2px）。`sidebar_scrollbar_geom` / `editor_scrollbar_geom` 同步按窗格完整宽度计算，命中与拖拽映射不变。
  - 去掉轨道绘制（不再画 `theme.border` 的 4px 轨道矩形），只保留 `theme.border_strong` 滑块；`sb_geom`/`ed_geom` 仍有轨道高度用于滑块比例与拖拽映射，但不可见。
  - 新增 `Editor.scroll_hover`（0 无 / 1 侧栏文件树 / 2 编辑区）与 `view::scroll_hover_region_at(ed,x,y,width,height)`：侧栏区域 `x∈[0,200)` 且 `y∈[sidebar_items_top, +scroll_height)`、编辑区 `x∈[editor_origin+EDITOR_PAD, editor_pane_right)` 且 `y∈[lines_top, +scroll_height)`，且仅该区域确有滚动溢出时返回对应区域；默认 0（首帧/无鼠标事件时隐藏）。
  - `app.lx` 鼠标事件维护 `scroll_hover`：`MOUSE_MOVE` 按坐标更新（移出滚动区域恢复 0 隐藏），`MOUSE_DOWN`/滚轮事件同步更新，拖拽滚动条期间保持对应区域可见，`MOUSE_UP` 按指针位置重算；`set_scroll_hover` 返回变化驱动 damage 重绘。
- **回归**：`interaction_check::check_ui_scrollbar_cursor_menu` 新增断言：`SCROLLBAR_W == 6`、`SCROLLBAR_RIGHT == 2`、侧栏滑块右缘 `== SIDEBAR_WIDTH - 2`、编辑区滑块右缘 `== width - 2`、悬停区域判定（侧栏/编辑区/无溢出 none）；渲染像素断言默认隐藏、悬停后滑块位置出现像素、滑块底部轨道位置与悬停前像素一致（无轨道）、距边界 1px 处像素不变（2px 间距）、取消悬停后帧与初始隐藏帧完全一致。
- **验证**：`interaction_check=ok`；960×600 无头快照分别确认侧栏 hover 与编辑区 hover 时只出现 6px 胶囊滑块、紧贴右边界/分割线 2px、无轨道；六条门禁通过。

## 22. 2026-12-25 Linc 滚动条滑块 hover 反馈（加宽 2px + 变色）

- **需求**：鼠标 hover 滚动条时要给更明显的反馈：在 6px 基础上再加宽 2px，并改变滑块颜色。
- **改动**：
  - `view.lx`：新增 `SCROLLBAR_HOVER_W = 8.0f32`（相对常态 6px 加宽 2px）与 `scrollbar_thumb_hover_at(ed,x,y,width,height)`：仅当指针落在滑块纵向范围且横向位于「常态 6px + 左侧 2px 加宽区」时返回 1（侧栏）/2（编辑区），否则 0；轨道列上下空白处不算悬停。
  - `editor.lx`：新增 `Editor.scrollbar_hover`（0/1/2，默认 0）与 `set_scrollbar_hover`，与 `scroll_hover` 分离：前者控制滑块加宽/变色，后者控制滚动条显隐。
  - `view.lx::build_shell` 绘制：`scrollbar_hover == 当前区域` 时滑块宽度 6→8px、`left` 从 `track_x` 左移 2px（右缘保持距窗格边界 2px 不动），圆角随之从 3px 变 4px，颜色由 `theme.border_strong` 切换为 `theme.muted_foreground`（暗色 #46464e→#a1a1aa，浅色 #c4c4cc→#6d6d76，深浅主题均有明显对比）。
  - `app.lx` 鼠标事件：`MOUSE_MOVE`/`MOUSE_DOWN`/`MOUSE_UP` 与滚轮事件同时更新 `scroll_hover` 与 `scrollbar_hover`；拖动滑块期间保持对应区域为 hover（加宽变色）；移出滑块（即使仍在滚动区域内）恢复 6px 与 `border_strong`。
- **回归**：`interaction_check::check_ui_scrollbar_cursor_menu` 新增：常量 `SCROLLBAR_HOVER_W == 8`；`scrollbar_thumb_hover_at` 命中常态滑块、左侧 2px 加宽区、轨道空白处/非滑块处返回 0（侧栏与编辑区均覆盖）；像素断言 hover 后左侧扩出的 2px 出现滑块像素、原滑块处颜色相对常态发生变化、右缘 2px 间距与底部无轨道像素保持不变（侧栏与编辑区均覆盖）。
- **验证**：`interaction_check=ok`；960×600 无头快照确认侧栏/编辑区滑块在 hover 时明显加宽且变亮；六条门禁通过。

## 23. 2026-12-25 滚动条 hover 降亮与拖拽跟手（事件合并）

- **需求**：① 上一版 hover 直接用 `muted_foreground`（暗色 #a1a1aa）偏白，要求稍微降一点；② 上下拖动滚动条时感觉比指针滞后约百毫秒，要求更跟手。
- **变色**：`view.lx` 新增 `SCROLLBAR_HOVER_MIX = 0.6f32`，hover 色改为 `theme.border_strong.mix(&theme.muted_foreground, 0.6)`：暗色 `#46464e → #7d7d85`（原 `#a1a1aa`），浅色 `#c4c4cc → #909098`，仍明显亮于/暗于常态但不再发白；加宽 2px、右缘 2px 间距不变。
- **拖拽滞后根因**：Linc 主循环每个事件处理完立即 `render_frame_cached` + `present_frame_rgba`；在 1000×650 scale=2、600 行文档、O1 下实测滚动一步整帧重绘约 **82ms**（临时 bench：20 次 `scroll_by(1)` + `render_frame_cached` 平均）。高刷鼠标拖动时 `NSLeftMouseDragged`/`NSMouseMoved` 以更高频率进队列，而 `lxpf_wait_event`/`poll_event` 每次只取一条，逐条重绘导致队列越积越多，表现为滚动条和选区明显滞后于指针（与窗口边缘 resize 之前「慢帧时滞后」同类问题）。
- **修复**：`lxpf/ffi/platform.c` 新增 `lxpf_coalesce_motion_event`：macOS 侧在 `lxpf_poll_event` / `lxpf_wait_event` 取出运动事件（左/右/其他拖动、`NSMouseMoved`）后，用 `nextEventMatchingMask`（`distantPast` 非阻塞）把队列里连续的同类运动事件抽出，只保留最新位置；遇到其它事件（mouseUp、按键等）用 `postEvent:atStart:` 放回队首，保证事件顺序和 mouseUp 不丢。拖拽期间每帧直接反映最新指针位置，不再按旧队列逐帧追赶。
- **回归**：`interaction_check` 断言 `SCROLLBAR_HOVER_MIX == 0.6` 并保留 hover 加宽/变色/间距像素断言；`platform.c` 参与 `interaction_check`/`linc` 套件编译与运行；踩坑记录见 `docs/pitfalls/linc-scrollbar-drag-latency-v1.md`。
- **验证**：`interaction_check=ok`；无头快照确认 hover 中灰不再偏白；实机拖拽手感按用户验证为准。

## 24. 2026-12-25 沉浸式顶栏 / 侧栏折叠 / 标签胶囊（参照 Winc）

- **需求**（用户红框标注，对照 Winc 截图）：① 沉浸式交通灯——去掉白色系统标题栏与居中标题，红黄绿交通灯直接浮在深色界面左上；② 侧栏折叠——交通灯旁提供折叠按钮，隐藏侧栏后仍可展开；③ 标签页样式对齐 Winc——顶栏内标签按文件名自适应宽度、带文件图标、活动标签圆角胶囊高亮 + 关闭 ×、非活动标签降对比、尾部 `+`。

- **窗口层（`packages/lxpf`）**：
  - `platform.c::lxpf_window_create`：`styleMask` 加 `NSFullSizeContentViewWindowMask (1<<15)`；`setTitlebarAppearsTransparent:`=YES、`setTitleVisibility:`=1（hidden）、`respondsToSelector("setTitlebarSeparatorStyle:")` 时设 `NSTitlebarSeparatorStyleNone`，去掉标题栏白底与分隔线；内容视图（宿主自绘）铺满整个窗口。标题文字被隐藏，Dock/顶栏应用名仍为 Linc。
  - 交通灯：系统 `NSStandardWindowButton` 仍由 AppKit 绘制在内容左上角；`lxpf_route_window_chrome_event` 的 `NSThemeFrame hitTest:` 分流保持有效——命中交通灯/边缘缩放热区时交给 `NSApp sendEvent:`，命中自绘内容时才进宿主事件队列，因此红黄绿与最小化/全屏/缩放热区行为不变。
  - 新增 `lxpf_window_begin_drag(window)`（`window.lx::window_begin_drag`）：处理 `MOUSE_DOWN` 期间调用 `[window performWindowDragWithEvent:lastEvent]` 原生拖动窗口；非 macOS 或没有按下事件返回 -1。供自绘顶栏空白拖拽区使用。

- **布局层（`packages/linc/view.lx`）**：
  - 壳改为 `column`：顶部 `build_chrome` 高 `CHROME_H=36`，下面才是原 `main_row`（侧栏 + 编辑区）+ 终端 + 状态栏；所有几何函数同步减/加 `CHROME_H`：`lines_top()=CHROME_H+EDITOR_PAD`、`sidebar_items_top()=CHROME_H+SIDEBAR_PAD`、`editor_scroll_height`/`sidebar_scroll_height`/`viewport_lines_for` 减 `CHROME_H`；`main_row` 内的滚动条浮层 `top` 使用 `geom.thumb_y - CHROME_H`（`geom` 仍为窗口坐标，命中与像素回归继续用窗口坐标）。编辑区不再放标签栏，正文从 `CHROME_H+EDITOR_PAD=44` 开始。
  - 顶栏（stack + 绝对定位，几何与命中共享常量）：交通灯由系统占 x≈0..65；折叠按钮 `CHROME_TOGGLE_X=70`、24×24 居中、圆角 6、悬停 8% 前景色底，图标 `sidebar`（显示）/`sidebar_collapsed`（隐藏）；侧栏显示时 `left=102` 显示 `EXPLORER`（11px muted），并在 `x=SIDEBAR_WIDTH` 延续 1px 垂直分割线；侧栏隐藏时标签起始 `CHROME_TABS_LEFT_HIDDEN=104` 让开交通灯与按钮。
  - 标签胶囊：`TAB_BAR_HEIGHT=28` 在顶栏内垂直居中；宽度 `tab_width_for(name, active, dirty)` = `8 + 16(图标) + 5 + 13px 文本宽 + 6`，活动标签再加 `5 + 18(关闭)`，钳制 `[96, 220]`；活动标签底色 `theme.foreground.alpha(0.09)` + `rounded(6)` + 亮字 + 关闭 `×`（12px `close` 图标），非活动透明 + `muted_foreground` + 悬停在 `tab_hover` 时 `alpha(0.045)`；未保存保留 ` *` 文本；每个标签显示文件类型图标（`file_icon_monogram` 语言缩写或 `file_icon_name` 语义图标 + 配色）；尾部 `+` 按钮位于 `new_tab_x(ed)`，点击 `open_quick_open()`；`HitTarget` 增加 `SidebarToggle`、`TabClose(usize)`、`NewTab`；`tabs_left`/`tab_x_at`/`tab_width_at`/`new_tab_x`/`tab_index_at`/`tab_close_hit`/`new_tab_hit`/`chrome_toggle_hit`/`chrome_hover_at`/`tab_hover_at`/`chrome_drag_at` 导出供 app 与回归使用。
  - 顶栏空白拖拽：`chrome_drag_at(ed,x,y,width)` 在顶栏内且不在折叠按钮/标签/关闭 ×/+ 上时为 true；`MOUSE_DOWN` 命中 `HitTarget::None` 且满足时调用 `window_begin_drag(window)`。

- **控制器与事件（`packages/linc/editor.lx` / `app.lx`）**：
  - `Editor` 新增 `chrome_hover`（0 无 / 1 折叠按钮 / 2 `+`）与 `tab_hover`（-1 无）；`set_chrome_hover`/`set_tab_hover` 只在变化时返回 true；`app.lx` 在 `MOUSE_MOVE`/`MOUSE_UP`/点击后维护，驱动 damage 重绘。
  - `close_tab_at(idx)`：与 `close_active` 共用实现；关闭活动标签选右邻（末尾选左邻），关闭非活动标签时当前活动文档索引随之前移、不切换选中文档；关闭后仍走 `closed` 栈、LSP 同步、预览刷新与状态栏 `Closed <name>`。
  - `MOUSE_DOWN`：`SidebarToggle` → `dispatch_action("toggle_sidebar")`；`TabClose` → `close_tab_at`；`NewTab` → `open_quick_open()`；空白顶栏 → `window_begin_drag`。其余侧栏/标签/编辑区/滚动条/终端/浮层优先级不变。

- **回归（`packages/linc/examples/interaction_check/main.lx`）**：现有几何公式改用 `lines_top()`/`sidebar_items_top()`/`tab_x_at`；新增 `check_immersive_chrome`：自适应宽度与位置、标签命中、仅活动标签有 `TabClose` 命中、折叠按钮命中与 `SidebarToggle`、`+` 命中与 `NewTab`、顶栏空白拖拽区、关闭活动/非活动标签的活动索引语义、隐藏侧栏后 `tabs_left()==104`、分割线消失与折叠图标像素变化、活动标签胶囊底色 vs 非活动透明 vs 顶栏背景像素、活动标签关闭 × 图标像素、多标签不溢出正文。
- **验证**：`interaction_check=ok`；`cargo test -p lx --test linc -- --test-threads=1` 19 passed；真实 GUI 启动截图确认窗口无白色标题栏、交通灯嵌入深色顶栏左侧、折叠按钮与 `EXPLORER` 同排、标签胶囊/图标/关闭 ×/+ 符合 Winc 布局（`lx.toml` 打开正常）；六条门禁通过。平台层沉浸式标题栏细节记入 `docs/pitfalls/linc-immersive-titlebar-v1.md`。


## 25. 2026-12-25 交通灯垂直居中与 lxui 交通灯布局 API

- **需求**：Linc 沉浸式顶栏里系统交通灯（红黄绿）比右侧自绘折叠按钮高 4pt，未垂直居中；并要求在 `lxui` 暴露可自定义交通灯位置的 API（不只改 Linc 或写在 lxpf 私有实现）。
- **原生行为**：AppKit 标准窗口按钮（`standardWindowButton:` 0/1/2）默认 frame 为非翻转 `NSTitlebarView` 坐标 y=6、高 16（高 28 的标题栏中上下对称，中心 y=14）。`lxui::window_chrome` 的 y 口径是内容区左上角向下，因此 `lxpf_traffic_light_apply` 按 `superview.frame.height - y - btn.frame.height` 换算（标题栏 28、y=10 → 原生 y=2，按钮中心落在内容 y=18）；不换算时 y=10 反而把按钮上移 4pt。窗口尺寸变化/全屏进出/激活/恢复及 `setFrame` 后 AppKit 会按默认位置重排按钮，`lxpf` 在这些回调里重新应用已保存布局。
- **lxpf**：`window.lx` 新增 `window_set_traffic_lights(window, x, y, spacing)`（保存布局并立即应用，空窗口返回 -1）与 `window_set_traffic_lights_current(x, y, spacing)`（作用于当前主窗口，无主窗口或非 macOS 返回 -1）；`spacing <= 0` 回退 20。
- **lxui**：新增纯 lx 模块 `packages/lxui/window_chrome.lx`（不依赖 lxpf，沿用 `log.lx` 的宿主 applier 注入模式）：`TrafficLightLayout { x, y, spacing }`（默认 x=7、y=6、spacing=20，按钮外框 14×16，默认中心 y=14）、`new_traffic_light_layout`、`traffic_light_layout_centered_y(center_y)`（y=center_y-8）、`default_traffic_light_layout`、`traffic_light_layout`、`traffic_light_left`/`traffic_light_center_x`/`traffic_light_center_y`/`traffic_light_aligned`、`set_traffic_light_applier(fn(f32,f32,f32): i32)`/`clear_traffic_light_applier`/`has_traffic_light_applier`、`set_traffic_light_layout(x,y,spacing)`/`set_default_traffic_light_layout()`/`center_traffic_lights(center_y)`/`center_traffic_lights_at(x,center_y,spacing)`；未注入 applier 时仍记录布局并返回 -1。因 lx 的 `Ptr<()>` 非 Copy、纯 lx applier 无法跨层传窗口句柄，`window_chrome` API 不接收窗口参数，宿主把 `window_set_traffic_lights_current` 作为 applier 注入。
- **Linc**：`app.lx::init_window_chrome` 注册 applier；`run_window` 在 `window_create` 成功后调用 `center_traffic_lights(CHROME_H * 0.5f32)`（顶栏 `CHROME_H=36` → 中心 y=18 → 外框 y=10），与 24×24 折叠按钮中心 y=18 对齐。（2026-12-28 按 §35 修正：island 布局后改对齐标签胶囊中心 y=24。）
- **示例与回归**：新增 `packages/lxui/examples/stage8_window_chrome/`（布局坐标/居中/自定义/回退/未注入 -1/mock applier 记录参数/默认恢复/清空，输出 `window_chrome=ok`）；`lxpf/examples/window_e2e` 增加窗口与当前主窗口交通灯设置/销毁后返回 -1 断言；`crates/lx/tests/lxui.rs` 新增 `stage8_window_chrome_layout_and_applier` 并更新 window_e2e 期望。
- **验证**：`stage8_window_chrome` → `window_chrome=ok`；`window_e2e=ok`（macOS `traffic=0 current=0`）；真实 GUI 启动截图测得红/黄/绿圆心均在窗口内容 y=18（2x 截图像素 56），与折叠按钮中心齐平、x 中心 14/34/54；`cargo test -p lx --test lxui -- stage8_window_chrome lxpf_window_e2e` 2 passed；`cargo test -p lx --test linc -- --test-threads=1` 通过；踩坑记录见 `docs/pitfalls/linc-traffic-light-align-v1.md`。
## 26. 2026-12-25 岛式浮起面板（island 布局，参照 Winc）

- **需求**（用户两张截图红框标注，对照 Winc）：把 Linc 左侧栏整块与右侧「标签页 + 编辑区」整块改成 Winc 的 island 模式——窗口深色底上两块带外边距的圆角浮起面板，中间留岛间距，状态栏在两岛之外底部。
- **Winc 参考测量**（3372×2042 截图，2x）：窗口底 `#1e2127`、岛面 `#282c33`、外边距/岛间距/圆角约 12px=6pt；左岛宽约 291pt（含交通灯/项目树）；右岛为一个整体（标签栏 + 编辑区 + 终端，终端在岛内用分隔线隔开）；岛顶 y=12px 到底部状态栏上方；状态栏在岛外窗口底色上且无上分隔线；交通灯位于左岛顶部（圆心 y≈18pt）。
- **Linc 布局常量与几何（`packages/linc/view.lx`）**：
  - 新增 `ISLAND_MARGIN=6`、`ISLAND_GAP=6`、`ISLAND_RADIUS=6`、`ISLAND_TOP=6`、`CHROME_EVENT_H=38`、`TABS_TOP=10`；保留原侧栏宽 200、顶栏 `CHROME_H=36`、`TAB_BAR_HEIGHT=28`（标签胶囊顶 = 岛顶 6 + 上边距 4 = 10，胶囊底 38 与 `CHROME_EVENT_H` 齐平）、状态栏 24、终端高 200。
  - `editor_origin_x(ed)` 改为右岛左界：显示侧栏 `6+200+6=212`、隐藏 `6`；新增 `main_island_width(ed,width)`（`width-origin-6`）、`workspace_height(height)=height-24`、`main_content_height=workspace_height-36`、`in_sidebar_x`（`6..206`）、`island_background(theme)=theme.surface.mix(theme.foreground, 0.03)`（暗色 #1f1f23 上抬约 #252529，比窗口底 #18181b 略亮；亮色主题同样适用）、`preview_pane_left`、`terminal_top(height)=height-225`。
  - 侧栏滚动条 rect 左界改为 `ISLAND_MARGIN`（贴左岛右缘 2px）；编辑区窗格右界改为 `width-ISLAND_MARGIN`（贴右岛右缘 2px，预览打开时再扣预览宽与 1px 分隔线）；`viewport_lines_for`/`sidebar_scroll_height`/`editor_scroll_height` 去掉 `SEP_WIDTH` 并用 `main_content_height`；`new_tab_hit`/new tab 样式顶对齐 `tabs_top()`；`chrome_drag_at`/`hit_test_in_height` 用 `CHROME_EVENT_H` 判顶栏事件区。
- **壳结构（`build_shell`）**：
  - workspace 改为 stack：底层两块绝对定位圆角岛背景（`rounded 6`、`bg=island_color`）——左侧栏岛仅 `show_sidebar` 时绘制在 `x=6,y=6,w=200,h=workspace_height-6`，右岛在 `x=editor_origin_x`、`w=main_island_width`、同高；删除侧栏与主区之间的竖向 `vsep`。
  - 内容行绝对定位 `left=0, top=36, w=width, h=workspace_height-36, pl=6, pr=6, gap=6`，子项为 `[sidebar?, right_column]`；`right_column` 为 `column`：`main_row`（编辑区 + 可选预览分隔线/预览面板）+ 可选终端分隔线/终端面板，使标签栏、编辑区、终端落在同一右岛内；预览分栏与终端面板背景改为同一 `island_background` 以与右岛无缝融合。
  - 滚动条滑块作为 workspace stack 子项叠在岛内容上层，`top=thumb_y`（workspace 原点即窗口 0,0）；顶栏用绝对定位包裹容器 `left=0, top=0, w=width, h=CHROME_EVENT_H` 叠在最上层。
  - root 为 `column`：`workspace(h=height-24)` + 状态栏 `row(h=24, p=4, pl=6, pr=6)`，无上分隔线，背景 `theme.background`。
  - `build_chrome` 删除原 `x=SIDEBAR_WIDTH` 的竖向分隔线，容器高改 `CHROME_EVENT_H`；折叠按钮、标签胶囊、关闭 ×、`+` 按钮补 `items_center` 修正垂直居中；交通灯仍按 `CHROME_H*0.5=18` 居中（圆心与折叠按钮中心同高；2026-12-28 按 §35 统一改为 `chrome_center_y()=24`），折叠按钮 x=70..94、`EXPLORER` x=102、隐藏侧栏标签起点 104 均不变。
- **事件与命中适配（`packages/linc/app.lx`）**：侧栏 hover/滚轮改用 `in_sidebar_x`；终端顶两处 `cur_h-236` 改 `terminal_top(cur_h)`；终端面板鼠标坐标改为 `mx - editor_origin_x(&ed)`（右岛内局部坐标）。
- **回归（`packages/linc/examples/interaction_check/main.lx`）**：旧坐标统一改用 `editor_origin_x(&ed) + ...`（标签/编辑区命中、光标与行号 gutter、滚动条、emoji/text/mono 像素扫描、拖拽选区）；侧栏滚动条按岛边界断言（`track_x>=ISLAND_MARGIN`、右缘=`ISLAND_MARGIN+SIDEBAR_WIDTH-SCROLLBAR_RIGHT`、右侧 2px 留白）；编辑滚动条右缘断言 `320-ISLAND_MARGIN-SCROLLBAR_RIGHT`；`check_immersive_chrome` 的 `tabs_left` 期望改 `editor_origin_x+8`、关闭 × 采样中心 y 改 `TABS_TOP+TAB_BAR_HEIGHT*0.5=24` 并对岛背景比较、折叠像素差异改采样两岛缝隙中心（x=209）；`check_file_icons` 图标扫描窗口随侧栏右移 6px（文件图标 x=34..50、文件夹 16..50）；`check_theme_config` 隐藏侧栏编辑原点加 `ISLAND_MARGIN`。
- **验证**：`interaction_check=ok`；无头 1000×640 快照与真实 GUI（1040×640、`lx.toml` 工作区）截图确认：窗口底上两块圆角浮岛、外边距与岛间距一致，右岛含标签胶囊 + 编辑区，状态栏在岛外底部无分隔线，交通灯浮在左岛顶部与折叠按钮齐平，滚动条贴岛右缘；六条门禁在 worktree 与 main 各跑一遍通过。


## 27. 2026-12-25 无溢出内容空滚滚轮不打断插入符闪烁

- **现象**：在没有滚动条的文件内容里（内容不足一屏）持续滚动滚轮，插入符停止闪烁并保持常亮，停手后才恢复；侧栏无溢出时滚轮同理。
- **根因**：`app.lx` 事件循环把 `EVENT_SCROLL` 无条件计入 `blink_activity`，每条滚轮事件都会 `last_blink_ms = now` 并把 `cursor_blink_on` 置回 `true`；而 `Editor::scroll_by` 在 `max_top == 0`（无溢出）时直接返回 `false`，并未滚动，空滚事件却不断推迟相位翻转；触控板惯性滚动期间事件持续到达，表现为插入符长时间不闪烁。
- **修复**：`app.lx` 顶部 `blink_activity` 去掉 `EVENT_SCROLL`（只保留键盘/IME/菜单/非移动类鼠标事件）；在 `EVENT_SCROLL` 分支拿到 `scrolled` 结果后，仅 `scrolled == true` 时重置 `last_blink_ms` 并在插入符处于隐藏相位时置回显示（`blink_redraw_needed`）。无溢出编辑区（`scroll_by` 返回 `false`）与无溢出侧栏（`scroll_sidebar_by` 返回 `false`）不再重置计时，滚轮期间插入符照常 530ms 翻转闪烁。
- **回归**：`interaction_check::check_no_overflow_scroll_is_noop` 断言短文档（`viewport_lines_for(600)`）`scroll_by(±3)` 返回 `false` 且 `viewport_top == 0`，侧栏无溢出 `scroll_sidebar_by` 返回 `false` 且 `sidebar_scroll == 0`（事件循环据此跳过闪烁重置）。
- **验证**：`interaction_check=ok`；真实 GUI 打开 3 行短文件连续注入滚轮事件（约 22ms/条，3.8s），每 0.12~0.2s 截屏扫描插入符 accent 像素在 159（可见）↔88（仅关键字）之间按 530ms 周期交替，确认滚动期间照常闪烁；六条门禁通过（test-fast 仅基线 `net_udp_unix` 并行抖动 1 例，单独重跑 19 passed）。


## 28. 2026-12-25 插入符白色化与失焦/非编辑区隐藏

- **需求**：① 编辑区插入符由蓝色 accent 改成白色；② 应用不在前台，或用户键盘焦点不在编辑区时，不显示插入符。
- **颜色（`view.lx`）**：插入符色调由 `theme.accent` 改为 `caret_base = if theme.background.r < 0.5f32 { Color::white() } else { theme.foreground }`——暗色主题为纯白 `#ffffff`，亮色主题用深色前景 `#18181b` 保证对比度；闪烁关闭相位仍绘制同色 `alpha=0` 的盒以擦除缓存帧上一相位。
- **窗口激活查询（`packages/lxpf`）**：`platform.c` 新增 `lxpf_window_is_active(window)`（macOS 需 `NSApp isActive` 且 `[window isKeyWindow]` 同时成立返回 1，空窗口返回 0；非 macOS 非空窗口返回 1），`window.lx` 暴露 `window_is_active(window): i32`；`window_e2e` 增加返回值为 0/1 与空窗口返回 0 的断言（`active_ok`/`active_null`），`crates/lx/tests/lxui.rs` 同步标准输出期望行。
- **编辑区焦点（`packages/linc`）**：`Editor` 新增 `window_active: bool`、`editor_focused: bool`（默认均 `true`）与 `caret_focused()`；`caret_focused()` 仅在 `window_active && editor_focused && !terminal.focused && palette_kind == PALETTE_NONE` 时为真。`view.lx` 的 `cursor_visible = ed.caret_focused() && current_line_visible`。
- **事件循环（`app.lx::run_window`）**：启动时与每轮 `wait_event` 后用 `window_is_active(window)` 更新 `Editor.window_active`；`caret_focused()` 变化时置 `blink_redraw_needed` 立即重绘，恢复焦点时重置 `last_blink_ms` 并把 `cursor_blink_on` 置真。空闲 530ms 相位翻转与滚轮重置改为要求 `ed.caret_focused()`；点击终端、点击侧栏置 `editor_focused=false`，点击编辑区置 `editor_focused=true` 并清除 `terminal.focused`；非 Cmd 按键或编辑区 IME 输入在无浮层时把焦点带回编辑区；命令/搜索/符号等 palette 浮层打开时由 `caret_focused()` 自动隐藏。
- **回归（`interaction_check`）**：光标像素断言由 accent `(59,130,246)` 改为纯白 `(255,255,255)`，测试光标放到行尾空白列避免与白色正文像素混淆；除终端聚焦隐藏外，新增 `window_active=false`、`editor_focused=false`、`palette_kind=PALETTE_QUICK_OPEN` 三种隐藏与恢复后重新显示的像素断言；gutter 扫描跳过插入符抗锯齿边缘（起点 +4px）。
- **验证**：`interaction_check=ok`；`window_e2e=ok`（`active_ok=true active_null=0`）；真实 GUI 激活时窗口截图扫描到插入符区域 72 个纯白像素（其余文本前景为 `#f4f4f5` 不计入），连续帧 72↔0 交替确认 530ms 闪烁；将另一应用置前使 Linc 失活后同区域纯白像素为 0，插入符隐藏；六条门禁通过。


## 29. 2026-12-28 点击标签栏加号新建未命名临时文件（参照 Winc）

- **需求**：参照 Winc，点击顶栏标签尾部 `+` 不再打开快速选择面板（`open_quick_open()`），而是直接新建并激活一个空白的 `untitled` 临时文档标签。
- **模型（`document.lx`）**：新增 `pub untitled_name: str`（非空即未命名临时文档，`path` 为空、不落盘、默认 `Plain Text`、空文档不脏）；`new_untitled(name)`/`restore_untitled(name, text)`/`is_untitled()`/`display_name()`（未命名取 `untitled_name`，否则 `short_name(path)`）；`save()` 对空路径报错 `untitled document has no path`；`save_as(path)` 先写盘成功再更新路径/语言/清未命名标记/`saved_text`，失败不改状态。
- **控制器（`editor.lx`）**：新增 `new_untitled()`——标题按 `untitled`、`untitled-2`… 查重递增，插入当前活动标签右侧并激活（无活动标签时追加到末尾），重置 `viewport_top`/光标可见，状态栏 `New file: <name>`，按需刷新预览与 LSP；`find_tab("")` 恒返回 -1（未命名文档不参与按路径去重）；`add_loaded` 对空路径文档在 `workspace.files` 占空路径占位且不记 watcher；`ClosedTab` 增 `untitled_name`，关闭临时文档进关闭栈、`Cmd/Ctrl+Shift+T` 重开时 `restore_untitled` 恢复显示名与内容；`save_active` 对未命名文档弹 `lxpf::dialog::file_dialog_save`（取消保持未命名；远端连接下提示不可用），成功后走 `save_active_as` 同步 `workspace.files[idx]`、watcher、侧栏树、Git、LSP（`lsp_sync_documents` 对空路径跳过同步；`lsp_require` 对未命名文档提示 `LSP: save the file first`）、预览与 `format_on_save`；`init_watcher`/`poll_watch`/`refresh_preview` 跳过空路径文档；Git diff/stage/history 与 `lx_run_action` 对未命名文档提示 `Save the file first`。
- **视图与事件（`view.lx`/`app.lx`/`main.lx`）**：标签宽度、胶囊标题与模块注释改用 `display_name()`；`HitTarget::NewTab` 改调 `ed.new_untitled()` 并把 `editor_focused` 置真，聚焦编辑区可直接输入；`--keys` 新增 `NewFile`（无窗口回归），无头摘要 `file=` 改用 `display_name()`，未命名显示 `untitled`。
- **回归**：`interaction_check` 新增 `check_new_untitled_files`（插入位置、递增标题、空文档不脏、输入变脏、标签宽度、关闭/重开恢复、另存为 `.lx` 后路径/语言/文件表/去重索引更新、空路径另存失败不改状态）；`linc.rs` 新增 `linc_new_file_key_creates_untitled_scratch_tab`（`--keys NewFile,Char:hi` 断言 `tabs=2`/`file=untitled`/`language=Plain Text`/`dirty=true`/`status=New file: untitled`）。
- **验证**：`LX_CACHE_ROOT=/tmp/lx-cache-linc-newtab bash scripts/check-quick.sh linc` 全绿（20 项）；`interaction_check=ok`；`cargo fmt --all --check`、`lx fmt --check`、`lx check`、`check-quick` 文档块检查通过。边界：非 macOS 的 `lxpf_file_dialog_save` 返回 NULL，保存未命名文件显示 `Save cancelled`，需后续补平台另存为对话框。


## 30. 2026-12-28 编辑区 Tab 缩进 / Shift+Tab 反缩进（参照 Winc）

- **现象**：焦点在编辑区时按 Tab 不插入缩进，而是切换到另一个标签页（旧 `keymap.lx` 键码 `48` 无修饰调 `next_tab()`，Shift 调 `prev_tab()`；`editor.lx` 对 `Key::Tab | Key::Backtab` 直接返回 false）。
- **键位调整**：参照 Winc，`keymap.lx::handle_key_event` 在快捷键分发前先处理 macOS 键码 `48`：Ctrl/Cmd+Tab 切下一个标签、Ctrl/Cmd+Shift+Tab 切上一个；无修饰 Tab 转 `Editor.handle_key(&Key::Tab, false)`、Shift+Tab 转 `Editor.handle_key(&Key::Backtab, false)`（走 `handle_key` 以保留 palette 中 Tab 切换输入框、LSP 补全浮层 Tab 接受的行为）；删除末尾旧的 `code == 48` 切标签分支，并引入 `lxui::event::Key`。
- **编辑语义（`document.lx`）**：新增 `apply_text_edit`、`indent`、`outdent` 与缩进前缀辅助函数（`leading_ws_count`/`indent_cells`/`remove_indent_once`/`outdent_prefix_tail_len`/`outdent_prefix_len`/`shift_pos_add`/`shift_pos_sub`），默认缩进宽度 4 空格：
  - `indent` 无选区且光标位于行首缩进区：向上找最近非空行取缩进作上下文——上一行以 `{`/`[`/`(` 结尾则加一级；当前行以 `}`/`]`/`)` 开头且上一行不是开括号则退一级对齐；目标缩进列数大于当前缩进时整段补齐前导空白并把光标放到目标缩进末尾；否则在光标处补空格到下一个 4 列停位。
  - `indent` 有选区：覆盖的非空行各加一级缩进（空白行跳过），选区末行位于 col 0 且不是首行时不计入覆盖行；`outdent` 对覆盖行（同上行范围）各去至多一级缩进（行首 Tab 去 1 个，否则去至多 4 个前导空格），无行可退返回 false。
  - 两类缩进均以整段文本替换 + 单条撤销事务提交（`apply_text_edit`），并同步移动选区/光标；`document` 扩展点保持 `binary_preview` 只读守卫。
- **控制器（`editor.lx`）**：新增 `indent()`/`outdent()` 调活动文档并 `ensure_cursor_visible()`；`handle_key` 普通编辑分支 `Key::Tab => self.indent()`、`Key::Backtab => self.outdent()`。
- **回归**：`interaction_check` 新增 `check_tab_indent`（上下文补齐 4 空格、缩进区内补到下一个停位、单次整段撤销、行内对齐下一 4 列停位、Ctrl/Cmd+Tab 切标签、Shift+Tab 反缩进不切标签、多行选区缩进跳过空行且末行 col0 不含、闭括号/无缩进行反缩进到边界返回 false），并把 `check_keymap_text_modifiers` 的切换标签断言改为 Ctrl/Cmd+Tab；同步 `packages/linc/README.md`。
- **验证**：`LX_CACHE_ROOT=/tmp/lx-cache-tabindent lx run packages/linc/examples/interaction_check/main.lx` 输出 `interaction_check=ok`；`lx fmt --check`、`lx check packages/linc`、`check-quick linc` 全绿。


## 31. 2026-12-28 中文/全角字符插入符定位修复

- **现象**：在编辑区输入中文（如 `刚刚`）后，插入符仍停在第一个/第二个字内部，与字形重叠（状态栏列号正确）。
- **根因**：`view.lx` 绘制插入符用 `LINE_TEXT_OFFSET + cursor_col * CHAR_WIDTH`（固定 7.8px/字符），而编辑行文本与鼠标命中/拖拽（`col_at_x_in_line`）都按 `grapheme_advance`：ASCII 0.6em=7.8px、非 ASCII 全角 1em=13px；中文列按 7.8px 计算导致光标落点偏左。
- **修复**：新增 `x_at_col_in_line(line, col)` 与 `text_advance_width(text)`，按与 `col_at_x_in_line` 相同的字形前进宽度累加行内码点宽度；`render_frame` 用 `x_at_col_in_line(line, cursor.col)` 加 IME 预编辑前缀宽度 `text_advance_width(preedit[..ime_cursor])` 作为 `caret_prefix_width`，`caret_x = LINE_TEXT_OFFSET + caret_prefix_width`，保证 ASCII、中文/全角与 IME 组合态插入符都与文字排版一致。
- **回归**：`interaction_check::check_text_render_pixels` 增加中文用例：打开 `刚刚` 把光标放到第 2 列，断言插入符白色像素位于 `LINE_TEXT_OFFSET + 26px`（2×13px）处。

## 32. 2026-12-28 退出不拦截与 Hot Exit 会话恢复（参照 Winc）

- **需求**：有未保存内容时也能正常退出；下次启动自动恢复上次打开的标签，并把未保存内容恢复为脏缓冲。
- **Winc 实现参考**：上游 `DEEIX-AI/Winc` 的 Hot Exit 在 `winc-app/src/app/lifecycle/closing.rs` 中不因脏文档阻止退出，先 `persist_all_editors_to_disk` 再允许退出；`startup.rs` 启动时逐工作区恢复会话（干净文件重新读取、备份恢复为相冲突/脏文档）；`winc-app/src/app/lifecycle/backup.rs` 用约 1 秒的定时器把未保存编辑器的完整文本写入应用支持目录 `backups/<folder_hash>/`（魔数 + JSON 头 + 原文），`state.json` 的 `sessions` 记录每个工作区打开的 `files` 与 `active`，干净文档在关闭/保存时清理备份。Linc 沿用相同行为与按工作区隔离的数据布局，简化为每工作区独立会话文件。
- **新增 `packages/linc/session.lx`**：
  - 数据目录 `session_data_dir()`：`LINC_DATA_DIR` 优先；macOS 默认 `~/Library/Application Support/linc`，其它平台 `~/.config/linc`；空串表示禁用。`workspace_abs_root(root)` 将默认 `"."` 结合 `PWD` 规范化为绝对路径，会话/备份按该路径 FNV-1a 64 位哈希隔离：`sessions/<hash>.json` 与 `backups/<hash>/<key>`。
  - `session_flush(ed, data_dir)`：逐标签写入 `path`/`untitled`/`anchorLine`/`anchorCol`/`cursorLine`/`cursorCol` 到会话 JSON（含 `folder` 与 `active`）；对 dirty 且非二进制预览文档写备份文件（首行 `LINC_BACKUP_V1` + 一行 JSON 头 + 原始全文，命名文件 key 为 `f-<path hash>`、未命名文档为 `u-<untitled_name>`）；写完后清理该工作区中已不再是脏文档的旧备份（保存/关闭/清空的文档不留残留）；写备份失败时保留旧备份并返回 false。
  - `session_restore(ed, data_dir)`：读取当前工作区会话；未命名标签先用 `Document::new_untitled` 创建、若有备份用新 `Document::restore_backup_text` 恢复为脏；命名标签有备份时以磁盘文件为新基线（文件不存在则空基线）再恢复备份全文为脏、无备份时 `open_file` 从磁盘打开；逐标签应用选区并恢复活动标签、重置视口；无会话文件/解析失败/工作区不匹配返回 false。无会话文件时 `main.lx` 仍走原默认演示文件。
  - `session_signature(ed)`：混合工作区、活动标签、标签列表、脏标记、脏全文哈希与选区，供事件循环约每 1s 比较并只在变化时刷新备份（参照 Winc 的 1s Hot Exit 定时器）。
  - `session_quit_request(quit_state, ed, data_dir)`：先请求退出状态机；挂起时写入会话与备份后 `confirm()` 并始终允许退出（保存失败仅写 `status`，不再取消退出）；`session_quit_allows_exit` 供不依赖 lxui 的回归模拟拦截态。
- **接入**：`document.lx` 新增 `restore_backup_text`（保留 `saved_text` 磁盘基线，只替换缓冲/选区/历史，内容与基线不同即 dirty）；`app.lx::handle_quit_request` 改调 `session_quit_request`，删除原先 `未保存的修改：请先保存` 拦截逻辑；`run_window` 持有 `session_dir`/`last_session_sig` 并在 `EVENT_NONE` 中每秒刷新；`main.lx` 仅在 GUI、未显式传文件/`--open`、非远端连接时在打开默认演示前调用 `session_restore`，无会话才打开内置 demo，`--headless` 不读会话避免影响快照测试；会话恢复不把脏缓冲写回磁盘原文件。
- **回归**：`interaction_check` 新增 `check_session_hot_exit` 覆盖：脏命名文件 + 两个未命名文档热备份后恢复标签顺序/活动标签/选区/内容/dirty、磁盘原文件未被改写、`session_quit_allows_exit` 对脏文档允许退出、退出后恢复未命名未保存内容、未命名另存为后清理旧备份并在下次恢复为干净文件、不同工作区会话互不覆盖、缺失数据目录/会话返回 false、`session_signature` 随内容与选区变化。
- **验证**：`interaction_check=ok`；`lx check packages/linc`（43 文件）、`lx fmt --check`、`check-quick linc`、设计稿 `--verify-output` 全绿。边界：SSH 远端工作区暂不持久化会话；备份不保留未保存文件的撤销历史；备份按编辑缓冲规范化后的文本保存（与原编辑器既有 CRLF 归一保存一致）。


## 33. 2026-12-28 插入符等宽度量修复（比例字体度量污染）

- **现象**：`fn main` 等纯 ASCII 行上，插入符仍压在字符上（截图中 Ln 2, Col 9 的光标落在 `main` 的 `n` 上），中文修复后 ASCII 反而偏左。
- **根因**：`view.lx` 计算插入符宽度调用 `grapheme_advance`，但 `lxui::font::text_mono_metrics` 是全局开关，只在 `paint_rich_text(mono=true)` 绘制期间临时置真并还原；构建界面的 `render_frame` 阶段该开关为 false。真实 GUI 启动时 `textfont.setup_default_font` 会为界面字体 SF Pro 向 `proportional_advance_table` 登记 ASCII 真实比例宽度，于是插入符按 SF Pro 宽度（约 0.48em）累加，而 `rich-spans mono` 实际按 0.6em 网格绘制，8 列累计偏差约 12px，光标落到字母内部。`interaction_check` 的无头环境未加载到系统界面字体比例度量，所以上一版测试未暴露。另一处偏差是 `x_at_col_in_line`/`col_at_x_in_line` 只累加 `grapheme_advance`，没有计入 `lxui` 富文本在相邻字素间应用的 `squeeze_between`（成对 kerning、标点挤压、CJK 标点挤压）。
- **修复**：`view.lx` 的 `text_advance_width` 与 `col_at_x_in_line` 进入时保存 `get_text_mono_metrics()`、显式 `set_text_mono_metrics(true)` 并用 `defer` 还原；`text_advance_width` 对每个字素累加 `grapheme_advance` 并在相邻字素之间叠加 `squeeze_between`，`col_at_x_in_line` 同样按「挤压后的起点 + 字形前进宽度」命中，二者镜像 `paint_rich_text(mono=true)` 的 `line_offsets` 算法。`render_frame` 把正文前缀（按码点列切字节）与 IME 预编辑前缀拼成一个串交给 `text_advance_width`，连交界处的挤压/字偶间距一并计入；删除旧的 `x_at_col_in_line`。
- **回归**：`textfont.lx` 暴露 `register_proportional_advance_metric`/`clear_proportional_advance_metrics`（仅测试模拟真实 GUI 启动后的 SF Pro 比例表）；`interaction_check::check_text_render_pixels` 先为 ASCII 0x20..0x7E 登记 0.42em 比例宽度，再渲染 `fn main` 光标置于行尾 col 7，断言纯白插入符仍在 `LINE_TEXT_OFFSET + 7×CHAR_WIDTH` 处（修复前按 0.42em 会偏左约 16px），结束后清空并重建默认字体恢复度量环境。
- **验证**：`interaction_check=ok`；`lx check packages/linc` 43 文件通过；`lx fmt --check`、`check-quick linc` 全绿。


## 34. 2026-12-28 Linc 会话恢复首帧 `string index out of bounds` 修复

- **现象**：`lx run packages/linc` 日志走到 `会话恢复完成 tabs=2` → `首帧渲染开始` 后直接 `panic: string index out of bounds`，应用无法启动；关闭会话恢复/没有 `//` 行时不触发。
- **根因**：`packages/linc/syntax.lx::tokenize_line_in` 的行注释分支在确认 `line[i] == '/' && line[i + 1] == '/'` 后无条件读取 `line[i + 2]` 判断 `///` / `//!` 文档注释；当整行恰好是 `//`（`n == 2`）时 `i + 2 == n` 越界。会话恢复打开了 `packages/linc/main.lx`，其第 2 行正是单独 `//`，首帧语法高亮触发越界直接退出。借助同轮新增的 panic 位置输出一步定位到 `syntax.lx:314`。
- **修复**：`syntax.lx` 改为 `is_doc = i + 2 < n && (line[i + 2] == '/' || line[i + 2] == '!')`，先判界再读第三个字符；行注释/文档注释令牌种类与文本不变。
- **回归**：`packages/linc/examples/model_check/main.lx::check_syntax` 增加 `tokenize_line("//")`（Comment）与 `tokenize_line("///")`（DocComment）断言；`interaction_check` 与 `lx check packages/linc` 全绿。
- **验证**：用真实会话数据隔离副本（`LINC_DATA_DIR=/tmp/linc-repro`，`PWD` 指向原工作区根以命中同一会话哈希）启动 `lx run packages/linc`，日志完整经过 `会话恢复完成 tabs=2`、`首帧渲染开始`、`首帧送帧完成` 并进入事件循环，无 panic。
- **关联**：panic 源码位置输出见《流星语言错误路径设计-v1》§14。


## 35. 2026-12-28 顶栏左侧控件与标签胶囊垂直对齐（参照 Winc）

- **现象**：island 布局下，侧栏折叠后左侧交通灯/折叠按钮与右侧标签栏上下错位约 6pt（展开时也被用户红框标出左侧区域与标签区域未对齐）。
- **根因**：左侧交通灯、折叠按钮、`EXPLORER` 仍按窗口顶 `CHROME_H*0.5=18` 居中，而右侧标签胶囊位于右岛内（`TABS_TOP=10`、`TAB_BAR_HEIGHT=28`），中心为 24；两套垂直基准差 6pt。Winc 参考截图（2x）像素测量交通灯圆心与活动标签胶囊中心重合，应对齐标签胶囊中心。
- **修复（`packages/linc/view.lx` / `app.lx`）**：
  - 新增 `pub fn chrome_center_y()` = `tabs_top() + TAB_BAR_HEIGHT * 0.5f32` = 24 与私有 `chrome_toggle_top()` = `chrome_center_y() - CHROME_TOGGLE_SIZE * 0.5f32` = 12；`chrome_toggle_hit` 与 `build_chrome` 共用同一顶部公式。
  - `app.lx` 的 `center_traffic_lights` 入参由 `CHROME_H * 0.5f32` 改为 `chrome_center_y()`（交通灯外框 y=16、圆心 y=24）；`build_chrome` 折叠按钮 top=12..36、`EXPLORER` 容器 top=6/h=36（中心 24）；标签胶囊几何 `top=10,h=28` 不变。
- **回归（`packages/linc/examples/interaction_check/main.lx`）**：`check_tabs_layout`/`check_immersive_chrome` 顶栏命中与像素采样改用 `chrome_center_y()`；新增断言 `chrome_center_y() == TABS_TOP + TAB_BAR_HEIGHT * 0.5f32` 以及折叠按钮命中区上下边界（中心 ±12、±12.5）。
- **验证**：`lx check packages/linc` 43 通过；`interaction_check=ok`；`lx fmt --check` 通过；真实 GUI（960×600，2x）截图测得红/黄/绿圆心与活动标签胶囊中心同在图内 y=105.5px（逻辑 y=24），折叠按钮/EXPLORER 与标签同排；侧栏折叠不改这些垂直坐标，仍保持对齐。
## 36. 2026-12-28 Linc 滚动性能优化与编辑区横向滚动

- **问题**：鼠标滚轮（离散路径）与拖动垂直滚动条时一次状态变化就同步 `render_frame_cached` + `present_frame_rgba`，且单帧成本高（1000×650 @2x 约 78~99ms）；同时编辑区无横向滚动能力，长行内容无法查看。
- **根因**：`lxui::raster::fill_rounded_rect` 绘制窗口岛背景时忽略 `Bitmap.clip_*`，对整块约 2.4M 物理像素逐像素计算 SDF `sqrt` 并 `blend_pixel`，单此一项约 70ms/帧；其余每帧还有滚动脏文档全文 join（`Document.is_dirty` 与 `session_signature` 每次拼全文、`view.lx` 空查询调用全文 `count_matches`）。
- **性能改造**：
  - `packages/lxui/raster.lx::fill_rounded_rect`：遍历范围与 `bmp.clip_*` 求交；不透明（`alpha >= 1`）且 `radius >= 1` 时中间主体覆盖度为 1，用 `fill_solid_rect` 整块填充，SDF 只算四角与左右抗锯齿边（`sy0/sy1` 上下避开 `r`，`sx0/sx1` 内缩 1px 后跳过）。单帧从 ~86ms 降到 ~14ms。
  - `packages/lxui/paint.lx::paint_glyph_bitmap` 快速路径：内联整数 source-over 混合与坐标增量推进，替代每像素 `blend_pixel` 浮点运算。
  - `packages/linc/document.lx`：新增 `dirty`、`content_rev`、`max_line_px` 缓存；`is_dirty()` O(1) 读字段；内容变化调用 `refresh_metrics()` 重算脏标记与最长行宽并递增修订号；`content_revision()` 供会话签名使用。
  - `packages/linc/view.lx`：查询为空时跳过全文 `count_matches`；`editor_h_max_scroll`/`editor_visible_h_scroll` 计算横向滚动范围。
  - `packages/linc/session.lx`：`session_signature` 用 `doc.content_revision()` 替代脏文档全文哈希。
  - `packages/linc/app.lx`：事件循环改为设置 `render_needed` 后统一渲染，并以 `pending_ev` + 8ms 节流（距上次呈现不足 8ms 时把下一事件缓存到本轮结束后先处理）合并连续滚轮/拖拽事件，最多延迟约 8ms。
- **横向滚动**：
  - `Editor` 新增 `h_scroll_x`，在加载/新建/切换标签时归零；`scroll_horizontal_by(delta, max)` 与 `set_h_scroll(offset, max)` 负责钳制。
  - `view.lx` 将原 `line_nodes` 拆为固定的 `gutter_nodes` 与绝对定位 `left=LINE_TEXT_OFFSET right=0`、`scroll_both=true`、`scroll_x=h_px` 的文本行容器；选区背景不再加侧边栏前缀偏移；`editor_pos_at_in`/`editor_drag_pos_at_in` 计算列号时加横向偏移；光标超出横向可视范围时不绘制。
  - `app.lx` 的 `EVENT_SCROLL`：鼠标位于编辑区且非终端聚焦时，`Shift+滚轮`（dx==0）按 `lines * 48px` 横向滚动；横向滚轮/触控板 dx 用 `h_scroll_acc` 累计（≥1px 取整）后调用 `scroll_horizontal_by(-hstep, h_max)`（正 dx 视为向左露出左侧内容）；横向滚动计入闪烁重置与重绘触发。
- **回归**：`interaction_check` 新增 `check_horizontal_scroll`（长行 `editor_h_max_scroll > 0`、插入后 dirty/undo 后 clean 与修订号、`scroll_horizontal_by` 边界钳制、横滚状态下 `editor_pos_at_in` 列号 >10、`render_frame_cached` 横滚后 `redrawn && damaged > 0`）；`interaction_check=ok`、`model_check=ok`、`lx check packages/linc`、`lx fmt --check`、`check-quick linc` 全绿。
- **边界**：横向滚动入口为 Shift+滚轮、横向滚轮/触控板横向滑动与底部横向滚动条（见 §37），尚未实现自动横向跟随光标。

## 37. 2026-12-28 状态栏精简（参照 Winc）

- **需求**：Linc 底部状态栏内容过多过杂（语言、行数、tokens、查找词/命中、saved/dirty、主题、LSP 诊断、Git 摘要、预览、SSH、VIM、Terminal、内部状态等全部拼在一行）；对照 Winc 参考截图，改为左侧显示当前文件路径、右侧显示当前文件的光标/选区状态、换行符格式与缩进风格。
- **Winc 参考**（2672×1932 截图状态栏）：左侧面包屑 `liuxing-lang > packages > linc > app.lx`；右侧 `16:29 (4 行, 119 个字符)   LF   UTF-8   空格: 4`。
- **实现**：
  - `packages/linc/workspace.lx` 新增 `breadcrumb(root, path)`：将工作区根规范为绝对路径（相对根结合 `PWD`），优先把文档路径解析到根下并输出 `<根目录名> > <相对路径各段>`；相对路径若不在 `PWD` 根下再按工作区根拼接；工作区外/远端文件退化为去掉前导斜杠的完整路径分段；根路径 `/` 的目录名用 `/`。
  - `packages/linc/view.lx` 新增 `status_path_text`（未命名文档显示 `display_name()`，无活动文档为空）、`status_cursor_text`（1 基 `行:列`，非空选区追加 `(N 行, M 个字符)`：`end.line - start.line + 1`，`end.line > start.line && end.col == 0` 时不计空尾行，字符数取 `selected_text().len_chars()`）、`status_file_format_text`（`LF   UTF-8   空格: 4`；Linc 缓冲与保存统一 LF/UTF-8/4 空格）与 `status_right_text`。
  - `build_shell` 删除原拼接语言/行数/token/查找/dirty/主题/LSP/Git/预览/SSH/VIM/Terminal/`ed.status` 的旧状态串与无用统计变量；状态栏改为 `Style::row().justify_between().items_center().pl(ISLAND_MARGIN).pr(ISLAND_MARGIN)` 的左右两端容器，左右文本用 `status_span_widget` 覆盖 `rich-spans` 默认 `w_fill`（默认会平分整行导致右侧文本停在中间，无法贴右缘）。`Editor.status` 字段保留，`--headless` 摘要与既有操作反馈测试不受影响。
- **回归（`packages/linc/examples/interaction_check/main.lx`）**：新增 `check_status_bar`：空编辑器四函数为空；根 `/tmp/linc-status-root` 下 `/tmp/linc-status-root/packages/linc/app.lx` → `linc-status-root > packages > linc > app.lx`；无选区 `1:1`、跨行选区 `3:2 (3 行, 8 个字符)`、选区止于行首列 0 `3:1 (2 行, 8 个字符)`；未命名 `untitled`；工作区外 `tmp > linc-outside.lx`；相对路径 `src/main.lx` → `linc-status-root > src > main.lx`；渲染 640×320 断言底部 24px 内有像素范围 `min_x <= 10` 且 `max_x >= 620`（左右两端对齐）。
- **验证**：`lx check packages/linc` 43 通过；`interaction_check=ok`；无头 960×600 快照底部状态栏左侧 `liuxing-lang > packages > linc > main.lx`、右侧 `1:1   LF   UTF-8   空格: 4` 分别贴左右边缘；`lx fmt --check` 通过。


## 37. 2026-12-28 编辑区底部横向滚动条

- **需求**：编辑区已有横向滚动能力（§36）但缺少可见/可拖拽的横向滚动条。
- **几何（`packages/linc/view.lx`）**：新增 `HScrollbarGeom` 与 `editor_hscrollbar_geom(ed, width, height)`：轨道位于编辑区底部内边距内（x=`editor_origin_x+EDITOR_PAD+SCROLLBAR_INSET`，宽=`editor_scroll_width-2*SCROLLBAR_INSET`，y=`lines_top+editor_scroll_height-SCROLLBAR_INSET-SCROLLBAR_W`，高=`SCROLLBAR_W=6`）；拇指宽度按文本视口宽/（最长行宽+24）比例计算并钳制最小 `SCROLLBAR_MIN_THUMB=12`，位置按 `h_scroll_x/max_scroll` 线性映射；无横向溢出（`max_scroll<=0`）时返回 `max_scroll=0` 不绘制。
- **显隐与样式**：与纵向滚动条一致默认隐藏，鼠标悬停编辑区或横向滑块时显示（`scroll_hover == SCROLL_HOVER_EDITOR` 或 `scrollbar_hover == SCROLL_HOVER_EDITOR_H`）；纯滑块无轨道、底色 `border_strong`，悬停时上边缘扩 2px（高 6→8，底缘不变）并混入 60% `muted_foreground`。
- **命中与拖拽（`view.lx`/`app.lx`）**：`scroll_hover_region_at` 在仅有横向溢出时也返回 `SCROLL_HOVER_EDITOR`；新增 `SCROLL_HOVER_EDITOR_H=3`（`Editor.set_scrollbar_hover` 上限放宽到 3）、`editor_hscrollbar_hit`、`hscrollbar_grab_offset`、`hscrollbar_offset_for_x`。鼠标按下轨道/拇指进入 `scroll_drag_mode=3`，按 x 抓取偏移映射到 `Editor.set_h_scroll`；拖拽中保持 `SCROLL_HOVER_EDITOR` 与 `SCROLL_HOVER_EDITOR_H`，松开回到悬停态；`scrollbar_thumb_hover_at` 增加横向拇指命中（含上方 2px 加宽区）。
- **回归**：`interaction_check::check_horizontal_scroll` 增加横向滚动条几何/命中/仅有横向溢出显示区域/拇指移动映射，以及隐藏→悬停显示→滑块 hover 上扩与变色像素断言；`interaction_check=ok`、`lx check packages/linc`、`check-quick linc` 全绿。

## 38. 2026-12-28 滚轮滚动两侧同像素速度（编辑区亚行平滑滚动）

- **问题**：鼠标滚轮滚动时左侧文件树顺畅、右侧编辑区明显更慢且步进发跳。根因是两侧虽都按 `lines` 单位分流，但侧栏乘 `SIDEBAR_ITEM_H=24px` 像素级滚动，编辑区调 `Editor.scroll_by(lines)` 只改整型 `viewport_top`、每行只走 `LINE_HEIGHT=15.6px`，右侧物理速度约为左侧 65% 且无法停在两行之间。
- **实现**：
  - `packages/linc/editor.lx`：新增 `Editor.viewport_frac_px: f32`（视口顶行内向上滚出的亚行像素偏移，`0..LINE_HEIGHT`）与 `scroll_by_px(delta_px, line_h)`：把当前偏移换算成累计像素，加增量后钳制到 `0..max_top*line_h`，再拆成整行 `viewport_top` + 亚行 `viewport_frac_px`，到达首尾整行时余数清零；加载/切换/会话恢复/`ensure_cursor_visible`/整行 `scroll_by` 均清零亚行偏移。
  - `packages/linc/app.lx`：编辑区滚轮改用 `ed.scroll_by_px((lines as f32) * SIDEBAR_ITEM_H, LINE_HEIGHT)`，与侧栏每格 24px 一致；Shift+滚轮与滚动条拖拽仍走整行/绝对偏移路径。
  - `packages/linc/view.lx`：新增 `editor_view_offset_px`；行渲染多加载一行覆盖底缘露出的半行，gutter 与文本行容器同步设置物理 `scroll_y=v_px`，当前行背景与插入符纵坐标减 `view_off`；`editor_pos_at_in`/`editor_drag_pos_at_in` 行命中加亚行偏移并允许命中底缘半行；纵向滚动条几何按 `offset_frac` 连续移动。
  - `packages/linc/session.lx`：恢复会话重置 `viewport_frac_px`。
- **回归**：`interaction_check` 新增 `check_editor_smooth_wheel_scroll`（24px 滚动得到 `viewport_top=1`、`frac≈8.4`，点击命中按亚行偏移映射到正确行，滚动条拇指前移，`scroll_by` 清余数，上下越界回到首尾整行且无溢出返回 `false`）。

## 39. 2026-12-28 滚轮输入换算对齐 Winc（每格 3 行、触控板 1:1、慢速小数累积）

- **问题**：Linc 鼠标快速滚轮一次仅翻约 7~8 行，而 Winc 同一次可翻 50~70 行；缓慢滚轮在 Linc 中完全无反应。根因是 `app.lx` 非精确滚轮走 `event_scroll_delta`（把 `scrollingDeltaY` 取整）再经 `discrete_scroll_lines(delta/12+1)`，既丢掉 macOS 慢速滚轮的小数/小整数增量，又把系统已按速度放大的格数压成每 12 单位才 1 步；触控板精确滚动按 12px/行再乘 24px，也比 Winc 慢约 2 倍。
- **Winc 口径**（上游 `crates/winc-app/src/app/scroll/wheel.rs`）：macOS 传统鼠标滚轮 `scrollingDeltaY` 是 `LineDelta`（系统已按速度放大格数），`WHEEL_LINES=3`，每单位滚动 `3 * line_height` 逻辑像素，按住 Alt 再乘 `FAST_WHEEL=5`；触控板 `hasPreciseScrollingDeltas` 为 `PixelDelta`，按逻辑像素 1:1 滚动；横向 Shift+滚轮每单位为 3 个字符宽。
- **实现**：
  - `packages/linc/scroll.lx`：移除取整的 `discrete_scroll_lines`；新增 `WHEEL_LINES=3`、`FAST_WHEEL=5`、`wheel_scroll_px(dy, precise, line_h, fast)`（非精确 `-dy*3*line_h`，精确 `-dy` 1:1，均返回向下为正）、`wheel_line_px(units, step, fast)`（横向/通用格距）；`ScrollAccumulator` 改为 `push_px(delta_px)` 小数像素累积器，满 1 逻辑像素输出整数步、保留余量，反向时丢弃旧方向余量避免慢速反向迟滞。
  - `packages/linc/app.lx`：`EVENT_SCROLL` 改用 `event_scroll_dy`/`event_scroll_dx` 原始浮点增量与 `event_scroll_precise`；纵向统一先换算为逻辑像素再由 `ScrollAccumulator` 累积，侧栏 `scroll_sidebar_by(v_step)` 与编辑区 `scroll_by_px(v_step, LINE_HEIGHT)` 消费同一逻辑像素步长（与 Winc 全区域同一像素距离一致）；按住 Alt 鼠标滚轮 5 倍加速；Shift+鼠标滚轮横向按每格 3 个字符宽（`CHAR_WIDTH`），触控板横向/横向轮取主方向且 1:1 像素滚动，斜向时仅滚主方向；终端仍按行步进（鼠标每格 3 行、触控板按 12px/行并带小数累积）。
- **回归**：`interaction_check::check_scroll_and_clipboard_classification` 覆盖每格 46.8px（3 行）、20 格=60 行、Alt 5 倍、精确滚动 1:1、横向 3 字符宽与 `push_px` 小数累积/反向清余量；`check_editor_smooth_wheel_scroll` 继续覆盖编辑区亚行平滑滚动。

## 40. 2026-12-28 鼠标滚轮平滑过渡（对齐 Winc WheelGlide）

- **问题**：Winc 滚轮滚动开头稍快、停下时轻微缓出，Linc 每次滚轮事件直接跳到终点，观感生硬。
- **Winc 口径**（`crates/winc-app/src/app/scroll/wheel.rs`、`animation.rs`）：鼠标滚轮非精确输入创建 `WheelGlide`，时长为 `SCROLL_GLIDE=125ms`；位移曲线 `at(t)=start*t*(1-t)^2+t^2*(3-2t)`，初速度 `GLIDE_SPEED=3` 倍平均速度并缓出到 0；同方向后续滚轮合并剩余距离、时长延长经过时间并按当前瞬时速度重新归一化初速度；反向或切换目标重新开始，切换目标时旧目标剩余距离立即结清。触控板精确输入不叠加过渡，直接 1:1 像素滚动。
- **实现**：
  - `packages/linc/scroll.lx`：新增 `WHEEL_GLIDE_MS=125`、`WHEEL_GLIDE_SPEED=3`、目标常量与 `WheelGlide`（`start`/`extend`/`take_step`/`rest`/`clear`），逐帧按缓出曲线产出逻辑像素增量；同方向续接、反向不续接、目标切换结清余量。
  - `packages/linc/app.lx`：非精确鼠标滚轮（纵向、Shift+横向、横向轮）改为启动/续接 `WheelGlide`，捕获起点所在滚动目标（侧栏/编辑区纵向/编辑区横向），每帧推进并应用到目标区域；编辑区直接喂入 f32 小数像素增量，侧栏/横向经 `ScrollAccumulator` 累积整数像素；触控板精确滚动清除过渡并保持即时滚动；键盘/输入法/菜单/窗口尺寸变化/鼠标按下取消过渡；滚动期间事件循环按 16ms 帧起点动态缩短 `wait_event` 超时，避免渲染耗时叠加固定 16ms 等待导致帧率腰斩。
  - `packages/linc/examples/interaction_check/main.lx`：补充曲线中点约 87.5%、终点收尾、同方向合并距离/延长时长、反向拒绝续接等断言。
- **回归**：`interaction_check::check_scroll_and_clipboard_classification` 覆盖 `WheelGlide` 曲线、续接与清理；`interaction_check=ok`、`lx check packages/linc` 43 通过。

## 41. 2026-12-28 侧栏行留白收紧、交通灯左对齐与折叠过渡动画

- **需求**（用户截图标注）：① 文件树每一行距侧栏左右边缘的空白调小；② 交通灯与文件树展开/折叠按钮左对齐；③ 左侧面板折叠/展开时增加过渡动画。
- **实现**：
  - `packages/linc/view.lx`：`SIDEBAR_PAD` 8→4；新增 `SIDEBAR_ROW_PAD_L=2`（原基础行左内边距 10）与 `SIDEBAR_ROW_PAD_R=4`（原 `pr=8`），文件行仍额外 +18 与文件夹行图标列对齐；新增 `TRAFFIC_LIGHT_X=12`（常量初值不能引用其他常量，故写死为字面量并在注释标明 = `ISLAND_MARGIN`+`SIDEBAR_PAD`+`SIDEBAR_ROW_PAD_L`，测试断言三者相等）。
  - 侧栏折叠动画：新增 `sidebar_progress(ed)`（动画中取 `Editor.sidebar_t`，否则跟随 `show_sidebar`）；`editor_origin_x`、`tabs_left`（104→220 线性插值）、侧栏岛背景宽 `SIDEBAR_WIDTH * p`、内容列占位宽 `(SIDEBAR_WIDTH + ISLAND_GAP) * p`（外层 `overflow_hidden` 裁剪，内层固定 `SIDEBAR_WIDTH` 宽）、`EXPLORER` 标题（p<0.86 不画、0.86..1 淡入）与侧栏滚动条（仅 p=1 时绘制/命中）全部随进度变化；内容列 `gap` 改为 0（间隙已含在占位宽插值内，与 `editor_origin_x` 严格一致）。
  - `packages/linc/editor.lx`：`Editor` 新增 `sidebar_t`/`sidebar_anim_active`/`sidebar_anim_from`/`sidebar_anim_to`/`sidebar_anim_start_ms` 与 `SIDEBAR_ANIM_MS=180`；`toggle_sidebar` 从当前进度启动（连点可打断重来），新增 `sidebar_progress()` 与 `step_sidebar_anim(now_ms)`（easeInOutCubic，时间到达后置目标值并清 active 标志）；`apply_config` 同步重置动画状态。
  - `packages/linc/app.lx`：交通灯改用 `center_traffic_lights_at(TRAFFIC_LIGHT_X, chrome_center_y(), TRAFFIC_LIGHT_DEFAULT_SPACING)`；事件循环每轮调用 `ed.step_sidebar_anim(monotonic_ms())`，进度变化时触发重绘（`wait_event` 16ms 超时轮询，帧率约 60fps）。
- **注意**：在 `examples/interaction_check/main.lx` 顶部新增任何 `use` 都会触发该大文件（约 260 个导入）的 `error[LX0308]` 代码生成异常（`or` 的左侧类型实参推断失败），因此新增符号改用模块全路径 `linc::view::...` 引用，避免改动导入区。
- **回归**：`interaction_check::check_immersive_chrome` 覆盖左对齐常量、折叠动画起点（进度 1.0、`tabs_left` 仍为展开值）→ 半程（0<p<1 且中间帧可渲染）→ 终点（进度 0、`active=false`、`tabs_left == CHROME_TABS_LEFT_HIDDEN`）与再次展开完成；临时探针导出 5 帧确认侧栏裁剪与编辑器平滑让位。
- **验证**：`lx check packages/linc` 43 通过；`interaction_check=ok`、`model_check=ok`；`lx fmt --check` 通过；无头 1000×660 快照确认行留白与箭头列位置。

## 42. 2026-12-28 语法配色对齐 Winc「暮紫」（One Dark）色板

- **需求**：同一份 `main.lx` 在 Winc 中文字配色更柔和好看；用户指定带红框的 Winc 截图为参考。像素采样确认该配色对应上游 `DEEIX-AI/Winc` 深色主题「暮紫」（`crates/winc-theme/src/palettes.rs::DUSK_TOKEN`）：正文 `#abb2bf`、关键字 `#c678dd`、函数 `#61afef`、类型/内建/花括号 `#e5c07b`、字符串 `#98c379`、数字 `#d19a66`、注释 `#8993a5`、属性/装饰器 `#56b6c2`；亮色主题取同文件「晨雾」（`MIST_TOKEN`）对应色相。
- **词法分类（`packages/linc/syntax.lx`）**：新增 `TokenKind::Function` 与 `TokenKind::Brace`。参照 Winc 词法角色规则：`fn` 后的标识符、以及下一个非空白字符为 `(` 的标识符归为 `Function`（函数定义与调用均蓝色）；`{`/`}` 归为 `Brace`；关键字/内建/类型优先级不变；`kind_name` 返回 `function`/`brace`。
- **视图着色（`packages/linc/view.lx`）**：`token_color(kind, theme)` 改为按主题背景明暗选择语法色板（暗色含高对比度用「暮紫」，亮色用「晨雾」），不再复用 UI 的 accent/success/warning 语义色；新增 `syntax_color_dark`/`syntax_color_light` 两个穷举映射并导出 `token_color` 供回归校验。未改编辑区/侧栏背景与 UI 主题配置。
- **回归**：`model_check::check_syntax` 增加 `fn demo_text(...) { return log(x) }` 的 `Function`（定义/调用）与 `Brace` 分类及 `kind_name` 断言；`interaction_check::check_syntax_colors` 断言暗色关键字/函数/类型/内建/花括号/字符串/数字/注释/装饰器/标识符/标点与亮色关键字/函数/标识符及高对比度回退色值；同步 `packages/linc/README.md`。

## 41. 2026-12-28 选区交互修复（空白点击折叠、隐藏整行底色、Cmd+C/X 写系统剪贴板）

- **问题**：选中文本后点击最后一行以下的空白编辑区无法取消选区；选中文本时当前行整行淡底色仍然显示，看起来像整行选中；编辑区按 Cmd+C/Cmd+X 只更新内部 `ed.clipboard`，没有写入系统剪贴板，无法粘贴到其他应用。
- **修复**：
  - `packages/linc/view.lx::editor_pos_at_in`：编辑区内行号超过文档末行时钳制到末行（列按字符宽度换算为末行列），使下方空白区点击命中 `HitTarget::Editor`，经 `Editor.click_at` 移动光标并折叠选区；编辑区外（行号超过视口可见行）仍返回 `None`。
  - `packages/linc/view.lx::build_shell`：记录 `selection_active = !doc.selection.is_empty()`，存在选区时跳过当前行整行淡底色 `boxed`，仅保留 `apply_selection_bg` 给选中文字本身的选区背景色。
  - `packages/linc/app.lx` `EVENT_KEY`：编辑区非终端分支在 `handle_key_event` 成功处理 Cmd/Ctrl+C/X（`clipboard_action_for` 命中 copy/cut 且 `key_changed`、内部剪贴板非空）后调用 `clipboard_write(ed.clipboard)` 桥接系统剪贴板；终端分支保持原有直写逻辑。
- **回归**：`interaction_check::check_editor_mouse_drag_selection` 新增点击末行以下空白命中末行并折叠选区断言；像素断言更新为选区存在时当前行空白区域恢复普通编辑区底色（与空白行一致）且无选区时仍有当前行底色；`interaction_check=ok`、`lx check packages/linc` 43 通过。

## 43. 2026-12-28 选区背景圆角（参照 Winc）

- **需求**：参照 Winc 为选中文本的背景色加上适当圆角，替代原先逐字符直角矩形拼接的选区底色。
- **Winc 口径**（上游 `crates/winc-app/src/view/editor/caret.rs::draw_selection`、`crates/winc-theme/src/lib.rs`）：每行选区绘制一个高度等于行高的矩形，外露角半径 `RADIUS_SELECTION=4.0`；若相邻行选区覆盖该角（`other.x0 <= x+0.5 && other.x1 >= x-0.5`，取角点内缩 1px），则该角半径为 0，使跨行选区只在整体首尾外露端出现圆角；选区跨过行尾时额外延伸 `0.6 * cell` 宽表示换行符也被选中；选区色使用主题 `selection`。
- **实现**：
  - `packages/linc/view.lx`：新增 `SELECTION_RADIUS=4.0`、`SelLineSpan`、`selection_line_span(doc, li, start, end)` 与 `sel_span_covers`；`selection_line_span` 按行内码点列计算逻辑像素 `x0..x1`，跨行尾时追加 `text_advance_width(" ") * 0.6`。
  - `build_shell` 移除原先经 `apply_selection_bg` 给 `TextSpan.background` 上色的做法（同时删除 `apply_selection_bg`/`select_frag`/`copy_bg` 与已无用的 `span_kind_code` 导入）；改为在文本行容器下方增加与正文同几何/同滚动偏移的选区底层容器，逐可见选区行用 `boxed` 绝对定位绘制圆角矩形。四角半径分别按上下相邻行选区是否覆盖 `x0+1`/`x1-1` 判定：被覆盖角为 0，否则 4；当前行 IME 组合中仍不绘制此行选区底色。
  - 选区底层位于正文之下、当前行底色之上；存在选区时当前行淡底色仍按上一节逻辑隐藏。
- **回归**：`interaction_check::check_editor_mouse_drag_selection` 在既有选区颜色/整行底色断言之外，新增空白字符文档上的像素断言：单行选区外露左上角像素与背景一致（圆角生效）、内部像素为选区色；跨两行选区第一行左下角与第二行左上角（被相邻行覆盖）保持选区色（直角），第二行左下角（外露端）与背景一致（圆角）。
- **验证**：`lx check packages/linc` 43 通过；`interaction_check=ok`；`lx fmt --check` 通过。

## 44. 2026-12-28 编辑区选区底色对齐 Winc（暮紫 / 晨雾）

- **问题**：Linc 暗色主题编辑区选区使用 `Theme.selection`（`#3b82f6` 38% 透明，叠在深色底上偏亮蓝），与 Winc「暮紫」的选区底色观感差异明显，选中文字时背景过于抢眼。
- **Winc 口径**（`crates/winc-theme/src/palettes.rs`）：暗色「暮紫」`DUSK_TOKENS.selection = #3e4451`（不透明）；亮色「晨雾」`MIST_TOKENS.selection = #e5e5e6`（不透明）。Winc 的 `selection` 仅用于文本选区，文件树/面板选中行另用带强调色的 `selected`。
- **实现**：
  - `packages/linc/theme.lx` 新增 `editor_selection_color(name, theme)`：暗色（含未知主题回落）返回 `#3e4451`，亮色返回 `#e5e5e6`，高对比度沿用原 `theme.selection` 高对比黄色；不修改 `Theme.selection`，保留侧栏文件行、命令面板选中行等 UI 选中态原强调蓝。
  - `packages/linc/view.lx::build_shell` 取 `editor_sel = editor_selection_color(ed.theme_name, &theme)`，用于选区圆角底层与 IME 预编辑选区底色。
- **回归**：`interaction_check::check_syntax_colors` 断言暗色 `#3e4451`、亮色 `#e5e5e6`、高对比度等于主题选区色；`check_editor_mouse_drag_selection` 对选区内部像素精确断言为 `#3e4451`。
- **验证**：`lx check packages/linc` 43 通过；`interaction_check=ok`；`lx fmt --check` 通过。

## 45. 2026-12-28 编辑区鼠标双击选词、三击/行号栏选整行与按词/按行拖选

- **参考 Winc**（`crates/winc-app/src/app/input/mouse/click.rs`、`regions.rs::click_editor`、`drag.rs`、`crates/winc-core/src/editing/movement.rs::word_at`）：
  - 连击窗口 `DOUBLE_CLICK=400ms`、鼠标位置容差 `repeat_slop=4px`；连击次数按 1→2→3→1 循环，第 4 次重新从单击开始。
  - 双击：选中点击位置的“同类字符区间”。词类分空白、标点、英文/数字/下划线、汉字、平假名、片假名、谚文；`_` 归入英文词，连续汉字整体成词，组合附着字符跟随前一类；光标紧跟在词后且右侧字符非词时选中左侧词。
  - 三击或点击行号栏：选中整行，范围含行尾换行符（末行到行末）；行号栏点击不受连击次数限制。
  - 双击后按住拖动按词扩展/收缩选区：向右从原词首选到目标词尾，向左从原词尾选到目标词首；三击/行号栏后按住拖动按整段行选择（原锚点行到当前行，含末行换行符）。
- **实现**：
  - `packages/linc/document.lx`：新增 `WordBounds` 与 `Document::word_bounds_at(pos)`，以及对齐 Winc 的字符分类 `word_class_of`、附着字符合并 `word_char_attached`。
  - `packages/linc/editor.lx`：新增 `DOUBLE_CLICK_MS`/`CLICK_SLOP`、`next_click_count(...)`，以及 `word_bounds_at`、`select_word_at`、`extend_word_selection_to`、`select_lines`、`select_line_at`、`extend_line_selection_to`。行选择不做 `ensure_cursor_visible`，避免三击可见区末行时因选区终点落在下一行而把视口滚走。
  - `packages/linc/view.lx`：新增 `editor_gutter_hit(ed, x, y, window_width)`，判定行号栏区域（编辑内容左内边距至正文左缘，且纵向命中可见编辑行）。
  - `packages/linc/app.lx`：事件循环新增最近点击时间/位置/次数状态与拖选模式（0 字符、2 词、3 行）；`HitTarget::Editor` 按下时计算连击次数并分派单击定位、双击选词、三击或行号栏选整行，记录拖选锚点；`MOUSE_DRAG` 按模式调用按词/按行/按字符扩展选区，保留原有上下边缘自动滚动。
- **回归**：`interaction_check::check_editor_multi_click_selection` 覆盖连击计数（400ms/4px/3→1 循环）、英文/数字下划线选词、连续汉字选词、词尾边界选左词、按词左右拖选、整行选择（含换行/末行）、按行拖选、行号栏命中与正文区排除；`interaction_check=ok`。

## 46. 2026-12-28 右上角实时 FPS HUD 悬浮显示

在 `packages/lxui` 新增 `hud.lx`（见 lxui 设计稿 §7.193）后，Linc 把实时 FPS HUD 悬浮到窗口右上角，作为不挤压任何区域的浮层：

- **视图（`view.lx`）**：新增常量 `HUD_RIGHT=10`/`HUD_TOP=7`；`build_shell_hud(ed, width, height, scale, hud)` 在 `build_shell` 壳树最上层用 `<container direction="stack" w=width h=height>` 叠加 `<hud text="${hud_label(hud)}" theme="${theme}" overlay right="${HUD_RIGHT}" top="${HUD_TOP}"/>`（走 lxui 的 `<hud>` DSL 标签，绝对定位 + `ignores_pointer`，位于 palette/LSP 等浮层之上）；`render_frame_hud` 用于无头像素回归；`render_frame_cached` 抽出共享的 `render_root_cached`，新增 `render_frame_cached_hud` 走 HUD 壳树；原 `build_shell`/`render_frame`/`render_frame_cached` 保持无 HUD 行为不变（无头快照/旧测试不受影响）。HUD 不进入任何 `hit_test*`/`editor_pos_at*` 几何路径，命中/拖拽/悬停逻辑不变。
- **事件循环（`app.lx`）**：`run_window` 持有 `lxui::hud::hud_state_new()`；首帧与每次 damage 重绘改用 `render_frame_cached_hud(..., &hud)`；每轮主循环在渲染判定前调用 `hud_tick(&mut hud, monotonic_ms())`（每轮采样、12ms 最小帧间隔节流、500ms 窗口统计实际主循环帧率），仅在显示文本变化时置 `render_needed = true`（稳定 60fps 时不做额外全量重绘/送帧）；首帧显示 `-- FPS`，约 500ms 后显示实测 `NN FPS`。
- **样式**：22px 高半透明深色胶囊 + 1px 细边框 + 11px 等宽文字，随 linc 当前主题（暗/亮/高对比度）适配；贴窗口右上角（右 10、顶 7），覆盖在顶栏标签区域之上但不移动/不压缩标签、编辑区与状态栏。
- **回归**：`packages/linc/examples/interaction_check/main.lx` 新增 `check_hud_overlay`：以 20ms 节拍驱动 1s 窗口断言 `50 FPS`；对比 `render_frame` 与 `render_frame_hud`（640×400）统计差异像素，断言差异全部落在右上角 HUD 区域（`x >= w-100 && y < 40`，>200 像素）且其余区域逐像素一致（证明浮层不挤压其他区域），并校验 `HUD_RIGHT==10`/`HUD_TOP==7`；`examples/interaction_check/lx.toml` 通过 `linc::lxui::hud` 引用 HUD 状态。
- **文档**：同步 `packages/lxui/README.md`、`packages/linc/README.md`、lxui 设计稿 §7.193/§7.194 与本节；HUD 同时支持 `<hud>` DSL 标签写法（见 §7.194）。

## 47. 2026-12-28 当前行行尾内联 Git blame（参照 Winc）

- **需求**：点击/移动光标到代码某一行时，该行代码末尾显示对应的 Git 提交信息（上游 Winc 的 `git_inline_blame`）。
- **Winc 口径**（上游 `crates/winc-app/src/app/git/blame.rs`、`view/editor/area/line.rs`、`app/git/log/time.rs`）：
  - 仅活动文档、单光标且无选区时显示；行尾空 4 个小字符宽后以小号淡灰字（「暮紫」`text_dim=#737d8f`）绘制。
  - 已提交行格式 `作者, 时间 · 提交说明`；工作区未提交/新增行显示「尚未提交的更改」。
  - 时间：0..60 秒「刚刚」、60..3600 秒「N 分钟前」、同一作者时区本地日为「今天 HH:MM」、前一日为「昨天 HH:MM」、同年更早「M月D日」、跨年「Y年M月D日」。
  - 脏文档不重新执行 git：按保存基线逐行比较公共前缀/后缀，未改动行沿用原提交，中间改动/新增行显示「尚未提交的更改」。
- **实现**：
  - `packages/linc/git.lx`：新增 `GitBlameCommit`/`GitBlame`/`empty_git_blame`、`parse_git_blame`（解析 `git blame --line-porcelain`，兼容组首行 4 段与同组续行 3 段，相邻相同提交复用条目）、`git_blame`（`run_git` 同步读取工作区 blame，失败/未跟踪/无提交返回不可用）、`git_blame_time_text`（作者时区偏移 + `core::time::utc_from_sec` 格式化）、`git_blame_line_text`（作者缺省 `Unknown`，未提交行固定本地化文案）。
  - `packages/linc/document.lx`：新增 `saved_lines()` 暴露保存基线分行快照（与 `buffer.lines` 同口径，含末尾换行空行），供脏文档行位移映射。
  - `packages/linc/editor.lx`：`Editor` 新增 `git_blame`/`git_blame_path`/`git_blame_base`；`refresh_git_blame`/`ensure_git_blame` 按活动文档路径懒加载（未命名、二进制预览、远端工作区、非仓库、未跟踪文件安全跳过并记录尝试路径，避免每帧重复调用 git）；`inline_blame_text_for_line` 做脏文档前后缀映射，`current_inline_blame` 仅在单光标无选区时返回当前行文案；保存/提交/`git_refresh` 经 `refresh_git` 刷新缓存，外部重载（`poll_watch`）后令缓存过期。
  - `packages/linc/view.lx`：编辑行渲染在正文（含 LSP inlay hints/插件装饰）后追加 4 个空格 + blame 文本 span，使用 `inline_blame_color`（暗色 `#737d8f`、亮色沿用 `theme.muted_foreground`）；冲突标记行不叠加；有选区时由 `current_inline_blame` 返回空串隐藏。
  - `packages/linc/app.lx` / `main.lx`：窗口循环渲染前与无头快照渲染前调用 `ed.ensure_git_blame()`，切换标签无需每次手动触发。
- **边界**：仅对本地工作区内已跟踪文件生效；blame 随文件打开/切换/保存/提交同步调用一次（大文件首次切换可能有短暂阻塞）；行尾标注属于行富文本的一部分，会随编辑区横向滚动且不按 Winc 的视口右侧裁剪/省略号截断；悬停完整提交详情与点击跳转日志提交已由 §49 补齐；未增加配置开关。
- **回归**：`interaction_check::check_git_integration` 增加 `parse_git_blame` 组首/续行解析、已提交/未提交文案、刚刚/N 分钟前/今天/昨天/跨日日期时间断言，以及真实临时仓库中打开文件后当前行 blame、提交后刷新、脏文档插入行后改动行显示「尚未提交的更改」且后续未改行仍保留原提交的断言；无头快照确认暗色当前行末尾淡灰 blame 排版。
## 48. 2026-12-28 顶栏对齐复核与标签宽度改按真实字宽

- **检查结论**（用户截图红框：侧栏隐藏时的顶栏一行）：交通灯、折叠按钮、`main.lx` 标签、`untitled *` 胶囊、关闭 `×`、`+` 的垂直中心线全部落在 `chrome_center_y()=24pt`（2x 截图物理 y=48，误差 ≤0.5px）；胶囊内文件图标、文字 x-height、`×`、`+` 同中线。唯一不匀在水平方向：活动标签文字结束到 `×` 的空档实测 29pt（图标→文字仅 8.5pt）。
- **根因**：`tab_text_width_13` 按每字符固定 7.3pt 估算宽度（中文 13pt），`"untitled *"` 预留 73pt，而 13pt 比例字体实际渲染约 54pt，多出的 ~19pt 全堆在文字与右侧 `×` 之间，标签胶囊也偏宽（131pt）。
- **修复**：`packages/linc/view.lx` 的 `tab_text_width_13` 改为 `lxui::font::text_width(s, 13.0f32, 1.0f32)`（与 `rich-spans` 渲染共用同一前进宽度表；真实 GUI 启动由 `textfont::setup_default_font` 登记 SF Pro 比例度量，未登记环境回退 0.6em）。标签宽度 `untitled *` 131pt → 114pt，文字到 `×` 空档收窄到与左间距对称；`tab_width_at`/`tab_x_at`/`tab_close_hit`/`new_tab_x` 同源自动同步。
- **验证**：探针渲染两标签（`main.lx` + 脏 `untitled *`）前后对照（131→114pt）；`interaction_check=ok`、`model_check=ok`、`lx check packages/linc` 43 通过、`lx fmt --check` 通过。


## 49. 2026-12-28 Linc 对齐 Winc Git 工作流：Source Control 侧栏、底部 Git 日志面板与内联 blame 悬停/点击

- **需求**：承接 Winc Git 截图对齐，补齐 Linc 缺少的两个常驻面板——左侧 Source Control 视图与底部 Git 日志面板，并把已有当前行内联 blame 的悬停详情与点击跳转接入日志提交；术语仍严格区分上游 Winc 与本项目 Linc。
- **参考 Winc 截图**：Source Control 侧栏自上而下为分支行、`更改 N`（无改动时显示“暂无待提交的更改”）、文件改动列表、`工作树 N`（主工作树/当前/目录已不存在等状态）、`储藏 N`、底部最近提交摘要（subject + 日期，点击进入日志）；Git 日志面板在编辑区与状态栏之间横跨侧栏与编辑区全宽，分为三列：左列“分支”含“全部分支”与本地分支树（当前分支标记），中列“按说明或提交号筛选”与 `N 个提交` 列表（提交图圆点、短 hash、subject、分支胶囊、作者、相对时间），右列提交详情（`提交 <short>`、说明、正文摘要、作者/邮箱、相对时间、父提交、所在分支、`更改了 N 个文件 +A -D` 与逐文件增删统计）。
- **数据层（`packages/linc/git.lx`）**：
  - 新增 `GitCommitInfo { hash, short_hash, author, email, author_time, author_offset, parents, refs, subject }` 与 `git_log_branch_full(root, branch, limit)`：空分支使用 `git log --exclude=refs/stash --all --no-color --format=%H%x09... -n LIMIT`（排除 `refs/stash`，避免储藏提交混入日志列表），指定分支使用 `git log '<branch>' ...`；`git_log_full` 为全分支包装。
  - `git_commit_body`（`show -s --format=%B`）、`git_commit_files`（`show --numstat --format=`，解析 path/additions/deletions/binary）与 `GitCommitFileInfo`。
  - `git_branches`：`for-each-ref --sort=-committerdate --format='%(HEAD)%09%(refname:short)%09%(objectname:short)' refs/heads`（格式串经 `sh_quote` 引用，且 for-each-ref 的制表符占位为 `%09` 而非 `%x09`）返回当前标记与 tip。
  - `git_worktrees` 解析 `git worktree list --porcelain` 为 `GitWorktreeInfo { path, name, branch, is_main, is_current, prunable, detached }`；`git_stashes` 用 `git stash list --format=%gd%x09%gs` 返回储藏行。
- **Editor 状态与动作（`packages/linc/editor.lx`）**：新增 `sidebar_git`、`git_log_visible`、`git_log_filter_focus`、`git_log_query`、`git_log_branch`、`git_log_scroll`、`git_log_selected`、`git_commits`、`git_log_view`、`git_branches`、`git_worktrees`、`git_stashes`、`git_latest`、`git_log_body`、`git_log_files`、`git_log_detail_hash`、`git_log_file_selected` 与内联 blame 悬停字段 `inline_blame_hover_hash/text/x/y`；`refresh_git` 末尾调用 `refresh_git_panels`（仅仓库且面板可见时刷新），`rebuild_git_log_view` 按说明/hash/短 hash/作者做大小写无关子串过滤；`git_log_set_branch`/`git_log_filter_input`/`git_log_filter_backspace`/`git_log_select_delta`（上下选中并在越过 8 行窗口时滚动）/`git_log_scroll_by_visible`（按面板可见行数钳制）；`git_log_toggle_action` 打开时隐藏终端并把焦点移出编辑区，`git_source_control_action` 开启时自动展开侧栏，`open_git_log_for_hash` 清空分支/筛选并定位提交；`current_inline_blame_commit`/`current_inline_blame_hash`/`set_inline_blame_hover` 复用脏文档前后缀行映射，悬停文案为“summary\n作者 · 相对时间 · 7 位短 hash”。打开终端会关闭 Git 日志面板，避免底部重叠。
- **视图与命中（`packages/linc/view.lx`）**：
  - 新增常量 `SCM_TOGGLE_X=178`/`SCM_TOGGLE_SIZE=20`/`GIT_LOG_HEADER_H=30`/`GIT_LOG_FILTER_H=30`/`GIT_LOG_ROW_H=24`/`GIT_LOG_BRANCH_W=148`/`GIT_LOG_BRANCH_ROW_H=22`；`viewport_lines_for_ed` 在日志面板可见时从编辑区可用高度扣除面板高度（面板高度约为窗口 40% 并钳制在 200..320，保留上方编辑区）。
  - 顶栏：侧栏标题在 `EXPLORER` / `SOURCE CONTROL` 间切换，并在侧栏岛右侧绘制可点击 `git_branch` 图标按钮（悬停加浅底、激活为 accent），对应 `CHROME_HOVER_SCM` 与 `HitTarget::SidebarScmToggle`。
  - Source Control 侧栏：`scm_rows` 生成扁平行（`SCM_BRANCH`/`SCM_SECTION_CHANGES`/`SCM_FILE`/`SCM_SECTION_WORKTREES`/`SCM_WORKTREE`/`SCM_SECTION_STASH`/`SCM_STASH`/`SCM_COMMIT`/`SCM_EMPTY`），`build_scm_nodes` 渲染分支行（accent 分支图标 + 分支名 + chevron）、更改文件列表（状态字母与颜色、相对路径）、工作树（主工作树/分支名/当前/目录已不存在）、储藏（`history` 图标 + 储藏说明）、最近提交（`git_commit` 图标 + subject + 日期）及空状态“暂无待提交的更改”；侧栏内容高度与命中行索引同步改用 `scm_rows`。
  - Git 日志面板：`build_git_log_panel` 以 workspace 内绝对定位覆盖层绘制，头部为 `Git 日志` + 刷新/关闭按钮；左列“分支”+“全部分支”+本地分支（`当前` 标签）；中列筛选框（聚焦时显示 accent 光标）与 `N 个提交`，提交行含圆点、短 hash、subject、分支胶囊、作者、相对时间；右列显示选中提交的说明、正文首两行摘要、作者邮箱、相对时间、父提交、所在分支、`更改了 N 个文件 +A -D` 与可见文件行的增删统计；无匹配时显示“没有匹配的提交”。
  - 命中与滚动：`hit_test_in_height` 在面板区域优先返回 `GitLogClose`/`GitLogRefresh`/`GitLogFilter`/`GitLogBranch(i64)`（`-1` 为全部分支）/`GitLogCommit(usize)`/`GitLogPanel`；侧栏在 `sidebar_git` 下返回 `ScmFile`/`ScmBranch`/`ScmCommit`/`ScmWorktree`/`ScmStatic`；面板区域内禁用侧栏/编辑器滚动条与横向滚动条命中；`inline_blame_hit_at` 按当前行行尾 4 空格后的标注矩形判定并返回 `HitTarget::InlineBlame`。
  - 内联 blame 悬停提示框：仅在单光标、无选区、无 palette/LSP 浮层且日志面板隐藏时，在壳树最上层叠加绝对定位圆角双行卡片（截断 summary 与“作者 · 时间 · 短 hash”），位置随指针并钳制在窗口内。
- **app / keymap / main / palette / keys**：
  - `app.lx`：首帧、resize 与每次重绘前用 `viewport_lines_for_ed` 同步 `Editor.viewport_lines`；鼠标按下分派新增 Source Control/Git 日志/内联 blame 命中（文件行调用 `git_abs_path` + `open_file`，分支行打开日志，最近提交/内联 blame 调用 `open_git_log_for_hash`，筛选框进入过滤焦点，提交行/分支/关闭/刷新更新 Editor 状态）；鼠标移动悬停内联 blame 调用 `set_inline_blame_hover`，按任意键与点击清除悬停；滚轮在面板区域走 `git_log_scroll_by_visible` 并按面板可见行数钳制；面板焦点下非 Cmd 普通按键不把焦点抢回编辑区。
  - `keymap.lx`：筛选框聚焦时字符/退格/上下/Enter/Esc 全部路由到 `git_log_filter_input*`/`git_log_select_delta`/退焦点；日志面板聚焦但筛选未聚焦时上下键选择提交、Esc 关闭、普通字符不落入编辑区。
  - `keys.lx`/`palette.lx`：注册 `git_log_toggle`/`git_source_control` 动作与 `⌥⇧L`/`⌥⇧G` 默认快捷键；命令面板注册 `Git: Toggle Log Panel`/`Git: Toggle Source Control`（避免 `sidebar` 关键字与既有 `Toggle Sidebar` 筛选冲突）。
  - `main.lx`：无头模式渲染前同步 `viewport_lines_for_ed`；`--keys` 新增 `GitLogToggle`/`GitSourceControl`/`GitLogRefresh`/`GitLogFilter:<text>`/`GitLogDown`/`GitLogUp`/`InlineBlameHover`/`InlineBlameLeave` 供快照与回归驱动。
- **边界（本批未做，留待后续）**：Git 日志右列文件列表暂为只读统计，未接入双击打开提交差异；未做复制提交 hash、分支搜索/路径/作者/日期下拉筛选、右键菜单；Source Control 的工作树与储藏项仅展示状态，未做切换工作树/stash 应用或弹出；面板采用底部覆盖层停靠，不是可拖拽分栏。
- **回归**：`interaction_check::check_git_panels` 覆盖动作/键位/命令注册、临时仓库的分支/提交详情/文件统计/工作树/储藏数据、Editor 日志筛选/分支切换/按 hash 打开、面板几何与关闭/刷新/筛选/分支/提交行命中、滚轮区域排除、Source Control 文件行与顶栏切换按钮命中、编辑区可见行数扣减、内联 blame 命中/悬停内容/清除；既有 `check_palette` 命令数更新为 47；无头快照复核 Git 日志面板、Source Control 侧栏与内联 blame 悬停卡片的暗色排版。

## 50. 2026-12-28 状态栏终端图标入口 + 终端独立岛（参照 Winc）

- **需求**（用户截图红箭头指向状态栏最右侧终端图标）：底部状态栏增加终端图标入口，点击切换终端；终端打开后不再嵌在右编辑岛底部，而是独立的圆角浮岛（island）。
- **几何（`view.lx`）**：
  - 新增 `terminal_reserve(ed)`：终端可见时 `TERMINAL_PANEL_H + ISLAND_GAP`，隐藏为 0；`main_content_height(ed, height) = workspace_height(height) - CHROME_H - terminal_reserve(ed)`。
  - `viewport_lines_for(ed, height)`、`editor_scroll_height(ed, height)` 改带 `ed`（所有调用方同步：`app.lx` 启动/resize/滚轮、`view.lx` 滚动条几何与 hover 区域、`interaction_check`）；侧栏 `sidebar_scroll_height(height)` 改用 `workspace_height - CHROME_H`，保持整高不随终端收缩。
  - `terminal_top(height) = workspace_height(height) - TERMINAL_PANEL_H`（去掉原 1px `SEP_WIDTH` 分隔线）；终端岛底部与主编辑岛底部同为 `workspace_height`，两岛间正好隔 `ISLAND_GAP=6`。
- **壳布局（`build_shell`）**：主编辑岛背景高度 `island_h - terminal_reserve(ed)`；右列高度固定 `main_content_height(ed, height)`，不再包含终端与分隔线；终端可见时在工作区 stack 中、内容行之后追加一块 `<boxed absolute left=editor_origin_x top=terminal_top w=main_island_width h=TERMINAL_PANEL_H bg=island_color rounded=ISLAND_RADIUS/>` 与同矩形绝对定位内容容器（`build_terminal_panel` 改为无 bg、`h_fill`），即第三块独立岛，宽与主编辑岛一致、各自圆角、中间露出 6pt 窗口底色。
- **状态栏入口**：`STATUS_TERMINAL_SIZE=22`；`status_terminal_hit(x, y, width, height)` 命中状态栏最右侧 `width-ISLAND_MARGIN-22 .. width-ISLAND_MARGIN`、纵向居中 22pt 的矩形；`status_hover_at` / `STATUS_HOVER_NONE|TERMINAL`。状态栏右侧改为 row 分组：`status_right_text` 文本 + 22×22 `rounded=6` 按钮（`<icon src="terminal" size="14">`，终端可见或悬停为 `foreground`，否则 `muted_foreground`，悬停底 `theme.foreground.alpha(0.08)`）。`HitTarget` 增加 `StatusTerminal`，`hit_test_in_height` 在状态栏矩形内优先返回它。
- **交互（`editor.lx` / `app.lx`）**：`Editor` 新增 `status_hover` 与 `set_status_hover`；鼠标按下先判 `status_terminal_hit` → `dispatch_action("terminal_toggle")`，移动/松开同步 `set_status_hover`；终端聚焦、DEC 鼠标上报与滚轮上报加 `y < workspace_height` 上界，避免吞掉状态栏点击；主循环检测 `terminal.visible` 变化时 `set_viewport_lines(viewport_lines_for(&ed, cur_h))` 并重绘；`terminal_toggle_action` 显示时 `editor_focused=false`，隐藏时把焦点还给编辑器。
- **回归**：`interaction_check::check_terminal_island` 断言 `editor_scroll_height` 减少 `TERMINAL_PANEL_H + ISLAND_GAP`、`viewport_lines_for` 变少、`status_terminal_hit` 边界与 `HitTarget::StatusTerminal` 命中、`status_hover` 钳制、两岛缝隙为窗口底色而终端岛内为岛底色、状态栏图标在隐藏/可见/悬停三态像素变化、`terminal_toggle` 收起后焦点与行数恢复。
- **验证**：`lx check packages/linc` 43 通过、`interaction_check=ok`、`check-quick.sh linc` 全绿；无头快照 `--headless --terminal --width 1100 --height 700` 确认终端为独立圆角岛、两岛间露出窗口底色、状态栏最右侧终端图标可见。

## 51. 2026-12-28 编辑区文字渲染修复：按目标字号直接光栅化 + 物理像素对齐（参照 Winc）

- **问题**（用户截图 Winc 左 / Linc 右对比）：Linc 编辑区 13px 等宽字形的细竖笔（尤其 `d` 右侧竖笔）看起来像被劈掉一半。旧路径统一按 `EM_PX=64` 将 SF Mono 光栅化成大位图，再由 `lxui::paint.rasterize_scaled_glyph` 缩成目标尺寸；缩放缓存把任意宽高强行压成 `bucket×bucket` 方形桶，绘制时最近邻采样到格宽，窄竖笔在特定亚像素位置会退化成「一列满亮 + 一列半亮/偶发丢列」。Winc 在实际字号下由 CoreText 光栅化字形，`d` 的竖笔约为 2 列满亮 + 半亮抗锯齿边，笔画完整饱满。
- **修复**：
  - `packages/lxui/paint.lx`：新增 `SizedGlyph` 与按 `(码点, 字体族, 字重, 斜体, 目标像素字号 px)` 建键的 sized 字形缓存（上限 8192）；新增 `set_sized_glyph_provider` / `clear_sized_glyph_provider` / `register_sized_glyph_family`，`clear_glyph_cache` 同步清空 sized 缓存。`paint_glyph_bitmap` 优先查找目标字号 `px=(cell_h+0.5) as i32` 的 sized 字形；未命中时调用提供器光栅化；绘制时把 `gx=x.round()`、`gy=draw_y.round()` 对齐到物理像素整数格，再做一次双线性采样/混合，避免再次半像素模糊把细竖笔摊成两列半透明像素。斜体、粗体与镜像字形仍走原 em 路径。`rasterize_scaled_glyph` 的桶缩小改为按 `tw×th` 面积平均（盒式滤波），em 兜底也不再把宽形压成方形；em 快速路径的绘制宽度改为按 `gw` 与 em 比例缩放，保留右侧留白而不拉伸字形。
  - `packages/linc/textfont.lx`：`register_ascii_font` 不再销毁字体句柄，保留 SF Mono / SF Pro 字体指针与行高、基线、比例前进宽度；新增 `rasterize_sized_with_font` / `rasterize_sized_glyph`，按 `px*64`（26.6 定点）的实际字号调用 CoreText 光栅化，把位图注册到 sized 缓存；`setup_default_font` 末尾调用 `set_sized_glyph_provider(rasterize_sized_glyph)`。中文/共享字族 0 也走 CJK 字体 sized 路径；ASCII em 位图预留 `GLYPH_PAD_RIGHT=4` 防止右侧悬垂被裁剪。
- **像素结果**（2x，SF Mono，13px，渲染 `"        d  "` 的 `d` 上部竖笔）：旧路径左/中/右亮度增量约 `36 / 132 / 79`，左缘抗锯齿列明显偏弱；新路径约 `49 / 132 / 79`，形成中心满亮、两侧均有抗锯齿的连续 3 列，`d` 竖笔不再被劈掉一侧；不同前置空格数（0–12）下结果一致。
- **回归**：`packages/linc/examples/interaction_check/main.lx` 新增 `check_mono_stem_pixels`，在 400×120、scale=2 下渲染 8 空格 + `d`，扫描竖笔高度带断言中心列满亮、左右抗锯齿列均 ≥45 且左右比例不低于 1:2；旧实现因左列 36 无法通过。`interaction_check=ok`。
- **文档**：同步 `packages/linc/README.md`、`packages/lxui/README.md` 字形缓存说明。

## 52. 2026-12-28 Linc 状态栏 Git 日志图标入口（参照 Winc）

- **需求**：参照 Winc 底部状态栏右侧的 Git 日志历史图标，在 Linc 状态栏右下角增加 Git 日志面板触发图标，点击开关底部 Git 日志面板。
- **Winc 口径**（`crates/winc-app/src/app/bar_buttons.rs::STATUS`、`crates/winc-app/src/view/bar_buttons.rs::draw_builtin`、`crates/winc-app/src/app/git/panel.rs::git_panel_button/click_git_panel_button`）：状态栏 `GitShowLog` 按钮位于 `ToggleTerminalPanel` 左侧，使用 `icons::history` 图标；仅当 Git 可用、存在仓库根且面板 docked 时显示；按钮尺寸与其它状态栏图标一致，普通状态 `text_muted`、面板打开时 `text` 高亮、悬停时 `text` + 按钮浅底；点击时面板已开则隐藏，否则切到面板焦点并打开日志。
- **Linc 实现**：
  - `packages/linc/view.lx`：导入 `git_repo_detect`；新增 `STATUS_GIT_LOG_SIZE=22.0`（与 `STATUS_TERMINAL_SIZE` 同尺寸）、`STATUS_ICON_GAP=6.0`、`STATUS_HOVER_GIT_LOG=2`；新增 `status_git_log_shown(ed)`（本地工作区 `.git` 存在且非远端连接）、`status_git_log_hit(ed, x, y, width, height)`（由状态栏右缘反推：终端按钮左缘 = `width - ISLAND_MARGIN - STATUS_TERMINAL_SIZE`，Git 按钮右缘 = 终端左缘 - `STATUS_ICON_GAP`，宽 `STATUS_GIT_LOG_SIZE`，纵向在 24pt 状态栏内居中）、`status_hover_at_ed`（Git 图标优先于终端图标）；`HitTarget` 增加 `StatusGitLog`，`hit_test_in_height` 在状态栏优先判定 Git 图标矩形。
  - 状态栏右侧 row 分组在原有文本与终端图标之间插入 Git 图标按钮：`history` 图标 14px、圆角 6 的 22×22 容器；`git_log_visible` 或悬停时 `foreground`，否则 `muted_foreground`；悬停底色 `theme.foreground.alpha(0.08)`；两个图标按钮间距使用 `STATUS_ICON_GAP`（状态栏右侧 row `gap`）。
  - `packages/linc/app.lx`：鼠标按下在进入常规命中前先算 `status_git_log_hit`/`status_terminal_hit` 两个布尔量（先计算再分支，避免 `&ed` 借用跨条件体触发 LX0217），Git 图标命中时 `dispatch_action("git_log_toggle")`；鼠标移动/松开改用 `status_hover_at_ed` 同步 `Editor.status_hover`；`HitTarget::StatusGitLog` 分支同样分派 `git_log_toggle`。`git_log_toggle_action` 复用既有逻辑：非仓库时返回 `Not a git repository`，打开日志时自动关闭终端岛，再次点击关闭日志。
  - `packages/linc/editor.lx`：`set_status_hover` 上界从 1 放宽到 2（0 无 / 1 终端 / 2 Git 日志）。
- **回归**：`interaction_check::check_git_log_status_button` 断言仓库内图标显示与矩形命中、矩形左/上/零尺寸不命中、与终端图标互不重叠、`status_hover_at_ed` 在 Git/终端/空白处分别返回 `STATUS_HOVER_GIT_LOG`/`STATUS_HOVER_TERMINAL`/`STATUS_HOVER_NONE`、`HitTarget::StatusGitLog` 命中；非 Git 临时工作区不显示也不命中；渲染像素验证打开日志前后图标区域由弱色变前景色、悬停出现浅底；终端已打开时点日志入口会关闭终端岛并打开日志，再次点击关闭。快照 `/tmp/linc-status-git-closed.png` 与 `/tmp/linc-status-git-open.png` 复核图标位于终端图标左侧、未挤压右侧文本。
- **边界**：Linc 状态栏尚无全局 tooltip 机制，本批未加“显示/隐藏 Git 日志”悬停文字；远端工作区不显示该图标（Linc Git 集成当前仅本地工作区）。

## 53. 2026-12-28 终端打开后卡顿修复：PTY 按终端岛尺寸 + 画布修订号触发重绘

- **问题**（用户反馈「打开终端之后，应用特别卡」）：打开终端后整帧渲染从约 4.65ms 涨到约 31.9ms（600×400 窗口、scale 1），且终端输出变化实际不会刷新界面。
- **根因 ① 尺寸按整窗估算**：`editor.lx::terminal_sync_size(width, height)` 由 `app.lx` 传入整窗宽高（启动、`EVENT_RESIZE`），`terminal_cols_for_width/terminal_rows_for_height` 按整窗算出 cols≈118、rows=36，`<canvas>` 高 576pt 远超 200pt 终端岛（被裁剪不可见）。`lxui::paint::painter_replay` 不按可见区裁剪，`terminal_paint_callback` 每帧把 36 行全部逐码点光栅化，且 shell 认为有 36 行、提示符落到可见区之外。
- **根因 ② 画布缺少修订号**：`<canvas on_paint>` 生成的 `Content::Drawing { revision }` 恒为 0，`damage.lx` 按 `hash_content` 只比较宽高与 `revision`，终端快照变化不产生 damage，帧缓存判定无变化直接跳过绘制与送帧（探针实测喂入输出后 cached 帧 `damaged==0`）。
- **修复**：
  - `packages/lxui/widget.lx` 新增 `Widget::drawing_revision(r: u64)`（改写 `Content::Drawing.revision`）；`packages/lxui/dsl.lx` 的 `canvas` 增加可选参数 `revision?: u64`（缺省 0，`Widget::canvas(w, h).drawing_revision(rev)`）。
  - `packages/linc/terminal_paint.lx` 新增模块级 `snap_revision`/`snap_sig`、`color_tag`（`TermColor` 转 u64）与 `pub fn terminal_paint_revision()`；`terminal_paint_sync` 末尾对 cols/rows/光标与每个 cell 的字符、宽度、前景/背景色、属性位做 FNV-1a 签名，签名变化时递增修订号；新增 `chars_to_str_n`，换色 flush 与行尾 flush 两处文本 run 绘制前裁剪行尾空格（全空格 run 不绘制）。
  - `packages/linc/view.lx`：`build_terminal_panel` 的 canvas 加 `revision="${terminal_paint_revision()}"`；新增 `terminal_island_width(ed, width) = main_island_width(ed, width)` 与 `terminal_island_body_height() = TERMINAL_PANEL_H - 16 - 20 - 4`（=160，扣岛上下 8pt 内边距、标题行 20pt 与 gap 4pt）。
  - `packages/linc/editor.lx`：`terminal_sync_size(width, height)` 改按终端岛内文本区估算行列并返回是否发生变化（`return terminal_panel_resize(...)`）。
  - `packages/linc/app.lx`：新增 `sync_terminal_island(ed, width, height)`（终端可见、岛宽 ≥80 时按岛宽/文本区高同步），启动处与 `EVENT_RESIZE` 改调它，主循环每轮调用并置 `render_needed`，覆盖打开终端、侧栏切换与窗口缩放。
- **实测（探针，600×400 scale 1，改前 → 改后）**：隐藏终端整帧 4.65ms → 4.65ms；可见终端整帧 31.9ms → 7.7ms（cols 118/rows 36 → cols 88/rows 8，canvas 128pt 不超岛内文本区）；`terminal_paint_sync` 100 次 3ms 不变；终端喂入数据后的 cached 帧 `damaged` 0 → >0（单次约 5.3ms），空闲帧 `damaged==0`。
- **回归**：`interaction_check::check_terminal_island` 增加断言：岛宽等于 `main_island_width`、body 高在 (0, TERMINAL_PANEL_H) 内、按岛算出的 cols/rows 严格小于按整窗算出的值、`rows*16 <= body_h`、可见终端首帧 `damaged>0`、空闲帧 `damaged==0`、`terminal_feed("hi")` 后 `damaged>0`。
- **验证**：`lx check packages/linc` 44 通过、`interaction_check=ok`、`model_check=ok`、`m7_mouse_check` 通过（`replies_drained=true`、`resize_reply=true`）、`lx fmt --check`、`check-quick.sh linc` 全绿。

## 54. 2026-12-28 侧栏折叠动画 60fps 快速路径

- **背景**：反复点击顶栏侧栏展开/折叠按钮时 HUD 仅显示约 30 FPS。根因是事件循环固定等待 16ms，动画期间侧栏进度驱动 `editor_origin_x`/主岛宽度/布局矩形几乎全部变化而走整窗 damage，1440×900@2 单帧约 35–38ms（背景清屏与圆角岛约 17–20ms、文本约 10–15ms）。
- **虚拟宽底图 + 横向裁切（`view.lx`）**：`SidebarAnimCache` 一次渲染宽 `width+SIDEBAR_WIDTH+ISLAND_GAP`、侧栏展开且不含 chrome 的底图；动画帧按 `off_px = round((1-sp)*(pw-win_pw))` 从 `backing.pixels[off*4..]` 送帧，窗口宽高不变。每帧依次：还原上一帧右缘/顶栏干净像素条；绘制左侧屏幕固定侧栏叠加（不透明根背景 + 岛宽/content 宽随 `sp` 收缩并裁剪到 x=212）；保存顶栏与右缘覆盖前的干净像素条；重画右缘遮罩（主题底色 + 主岛右缘圆角与右内边距）；透明顶栏叠加（`build_chrome_at` 加 `oq` 偏移，HUD `right=HUD_RIGHT+206-oq` 保持屏幕固定）；绘制不透明底部状态栏。不再复制整张虚拟底图，常驻像素减半。
- **送帧与节拍（`app.lx`）**：`present_frame_rgba` 切片长度校验所需的衬垫按 `off*4` 逐帧补足（首帧 off=0 不补）；空闲等待 16→15ms，动画期间按 13ms 帧预算等待；动画完成当轮也走快速最终帧，后续普通渲染同步 damage 状态。缓存签名覆盖尺寸/缩放/主题、标签数与活动标签、活动文档路径与修订号、光标/选区、视口与侧栏滚动、工作区根/树长/展开集合、inlay/decorations/IME；palette、LSP 补全/悬浮/签名帮助、终端可见、预览分栏、滚动条 hover 存在时回退原整帧渲染。
- **实测**（1440×900@2）：快速帧 7–9ms，首帧含重建底图约 53ms；中间帧/展开终帧与正常整帧逐像素一致，折叠终帧 6/5.18M 像素差异；模拟重复点击 HUD 首个 500ms 窗口 64 FPS、稳态 68–72 FPS。
- **边界与文档**：折叠终帧 6 个非结构像素差异待后续排查；异步 diagnostics/blame/inlay 内容变化不在缓存签名内，动画后下一次普通渲染修正。同步 `packages/linc/README.md`，踩坑见 `docs/pitfalls/linc-sidebar-anim-60fps-v1.md`。

## 55. 2026-12-28 Git 日志面板独立岛 + 分支列自适应 + 提交列表左对齐（参照 Winc）

- **需求**（用户截图红框）：底部 Git 日志面板要改成与 Winc 一致的 island 独立圆角岛；左侧分支列不能在还有大片空白时就给分支名打省略号；中间提交列表要按固定列左对齐，解决各行内容宽度不同导致列漂移的问题。
- **Winc 口径**：`crates/winc-app/src/app/git/panel.rs::place_git_panel` 中日志面板占窗口底部整宽、左右 `ISLAND_MARGIN`，与上方收缩后的编辑区/侧栏之间留 `ISLAND_GAP`，用 `frame.surface(card, p.editor_bg)` 画成圆角岛卡片；`crates/winc-app/src/app/git/log/parts.rs` 分支面板宽度可配置（默认 200、最小 140）；`crates/winc-app/src/view/git/log.rs::draw_list` 各列按固定左/右边界计算（graph/text/author/date/hash），不随行内容宽度漂移。
- **Linc 实现**：
  - **岛式几何**：`view.lx` 新增 `git_log_reserve(ed,height)`（日志可见时 `git_log_panel_height + ISLAND_GAP`）；`main_content_height = base_content_height - git_log_reserve - terminal_reserve`，`viewport_lines_for_ed` 去掉重复扣减；`git_log_panel_height` 的 `max_h` 额外扣除 `ISLAND_GAP`；`build_shell` 侧栏岛/主编辑岛高度与侧栏内容高同步减 `git_res`（主编辑岛按 `main_content_height`）；`sidebar_scroll_height_ed(ed,height)` 供日志打开时侧栏滚动几何/命中收缩，旧 `sidebar_scroll_height(height)` 保留。`git_log_panel_hit(ed,x,y,width,height)` 与 `sidebar_scrollbar_hit(ed,x,y,width,height)` 均改为只在坐标范围内命中，所有 view/app 调用点同步。
  - **岛卡片样式**：`build_git_log_panel` 外层由内嵌 `h=ph-4, bg=surface, rounded=6` 改为 `h=ph, bg=island_background(&theme), rounded=ISLAND_RADIUS, absolute left=ISLAND_MARGIN top=pt, overflow_hidden`（外层 `overflow_hidden` 后由 §56 因性能移除）；标题栏底色 `theme.foreground.alpha(0.03)`，刷新/关闭按钮共用 6% 前景浅底；关闭/刷新头图命中区收紧到右缘 `right-30..right-8` / `right-58..right-36`。
  - **分支列自适应**：删除固定 `GIT_LOG_BRANCH_W=148`，改用 `GIT_LOG_BRANCH_MIN_W=176` / `GIT_LOG_BRANCH_MAX_W=240` / `GIT_LOG_BRANCH_MAX_CHARS=34`；`git_log_branch_w(ed,width)` 取最长分支名 `len_chars()`（下限 8、上限 34），宽 `max_chars*6+53`（预留圆点/内边距/「当前」标签），clamp 到 176..240，且不超过 `width - detail_w - ISLAND_MARGIN*2 - 2 - 360`，兜底不低于 148；`git_log_branch_fit_chars` 按 `(branch_w-53)/6` 做省略预算；`git_log_center_x0(ed,width) = ISLAND_MARGIN + git_log_branch_w`，`git_log_center_w` 与筛选/分支/提交命中都跟随动态左边界。
  - **提交列表固定列**：新增 `GIT_LOG_HASH_W=54`、`GIT_LOG_REFS_W=92`、`GIT_LOG_AUTHOR_W=74`、`GIT_LOG_TIME_W=62`、内部圆点列 12；每行容器 `gap=0, pl=5, pr=5`，按固定宽容器依次排 圆点 → hash → 说明（`w_fill overflow_hidden`，按 `subject_room/5.8` 动态省略）→ 分支标签（最多 12 字符）→ 作者 → 时间，所有行各列起点一致；`git_log_rows_y0` 去掉额外 `+4`，改为 `top + GIT_LOG_HEADER_H + GIT_LOG_FILTER_H`。
- **回归**：`interaction_check::check_git_panels` 断言 `ptop + panel_h == workspace_height`、主编辑区底边 = `ptop - ISLAND_GAP`、`sidebar_scroll_height_ed == sidebar_scroll_height - panel_h - ISLAND_GAP`、`git_log_panel_hit` 只命中岛内而边缘/间隙不命中、渲染像素验证间隙为窗口底色而卡片内为岛底色、长分支名使 `git_log_branch_w` 增大并符合上限；同步更新旧 4 参 `sidebar_scrollbar_hit` 调用与动态筛选列命中。`lx check packages/linc`、`interaction_check=ok`、`check-quick.sh linc` 全绿，无头快照 `/tmp/linc-gitlog-island-new.png` 确认底部为独立圆角岛且提交列对齐。

## 56. 2026-12-28 Git 日志面板打开卡顿优化

- **问题**（用户反馈「打开 git 日志面板特别卡」）：无头探针（1440×900、scale=2）测得打开面板动作同步阻塞 1353ms，打开后首帧 121ms、面板滚动帧 116ms；日常 1100×660 窗口也会明显卡顿。
- **根因 ① 打开面板执行了过多同步 git 子进程**：`git_log_toggle_action` 调 `refresh_git()`，串行执行 `git status`、活动文件整文件 `git blame`、分支、工作树（`git_toplevel`+`git worktree list`）、储藏、最近提交 30 条、200 条全分支提交、提交正文、提交文件统计，共约 11 个进程；即使只开底部日志面板，`Sidebar` 专用的工作树/储藏/最近提交与无关的 status/blame 也全部重跑。`open_git_log_for_hash` 还会在 `refresh_git_panels` 里先选首个提交、再选目标提交，重复执行两次 `git show`。
- **根因 ② `overflow_hidden` 裁剪层**：`view.lx` 的 Git 日志面板外层、左右列、提交列表、提交行 4 个单元格都带 `overflow_hidden`；`lxui::paint` 对每个 `overflow_hidden` 节点都创建离屏图层再合成，1440×900@2 下仅面板外层整岛图层就让每帧多花约 65ms，面板打开首帧 121ms、滚动 116ms。
- **修复**：
  - **数据刷新**（`editor.lx` / `git.lx`）：`git_log_toggle_action` 改调 `refresh_git_panels()`，跳过 `git status` 与 `git blame`；`refresh_git_panels` 仅在 `sidebar_git` 可见时读取 worktrees/stashes/git_latest；新增 `GitLogPanelData` 与 `git_log_panel_data(root, branch, limit)`，用 `proc_spawn` 并发启动分支列表与提交日志两个 git 子进程后收集结果（失败时回退原串行实现）；`open_git_log_for_hash` 先设 `git_log_selected=hash` 再刷新，只选择一次目标提交。
  - **提交详情合并与缓存**（`git.lx` / `editor.lx`）：新增 `GitCommitDetail` 与 `git_commit_detail(root, hash)`，单次 `git show --format=%B__LINC_DETAIL_SPLIT__ --numstat` 同时返回正文与 `Vec<GitCommitFileInfo>`（复用抽出的 `parse_git_numstat_lines`）；`git_log_select_commit` 在 `hash == git_log_detail_hash` 时直接复用已加载详情（提交对象不可变），避免重复选中/刷新时重新起进程。
  - **去掉裁剪图层**（`view.lx`）：移除 Git 日志面板外层及内部单元格/列表/列的 `overflow_hidden`；标题栏自身 `rounded=ISLAND_RADIUS` 保持岛顶部圆角；左侧分支列表按 `ph` 计算可视行数上限（`branch_budget`），详情文件行数改保守预算（`body_avail-150` / 20px 行高）；面板外其余壳布局不变。
- **实测（无头探针，1440×900 scale=2，同一仓库）**：

| 指标 | 优化前 | 优化后 |
| --- | --- | --- |
| 打开日志面板（首次同步刷新） | 1353ms | 176ms |
| 再次打开（详情已缓存） | 419ms | 58ms |
| 打开后首帧渲染 | 121ms | 49ms |
| 面板滚动重绘 | 116ms | 15ms |
| 常规编辑整帧（对照） | 28ms | 28ms |

- **回归**：`interaction_check::check_git_panels` 补 `git_commit_detail` 正文/文件统计与独立 `git_commit_body`/`git_commit_files` 一致、`git_log_panel_data` 返回分支/提交条数、详情缓存命中（重复选中不覆盖已加载正文）断言；`lx check packages/linc` 44 项通过、`interaction_check=ok`、`check-quick.sh linc` 全绿；无头快照 `/tmp/linc-gitlog-perf.png` 确认圆角与列对齐未回归；踩坑记录见 `docs/pitfalls/linc-git-log-open-lag-v1.md`。

## 57. 2026-12-28 Git 日志面板三列滚动条与分列滚动

- **需求**：Git 日志面板中所有支持滚动的区域（左侧分支列、中间提交列表、右侧提交详情）都要有滚动条，并真正支持滚轮/拖拽滚动。
- **不改性能前提**：延续 §56 结论，不在日志面板内重新引入 `overflow_hidden` 离屏裁剪层；分支列与详情列改为按各自滚动偏移切片渲染，只构建当前可见行；仍用固定行高显式计算可见行数。
- **几何与状态（`view.lx` / `editor.lx`）**：
  - 分支列：`git_log_branch_visible_rows(ed, height)` 与 `git_log_branch_total_rows(ed)`（含「全部分支」行），`Editor.git_log_branch_scroll`；`git_log_branch_scrollbar_geom` 轨道贴分支列右缘。分支行命中按 `row = rel/22 + branch_scroll` 映射到「全部分支」或 `GitBranchInfo` 索引，切换分支时滚动归零。
  - 提交列：抽出 `git_log_commit_visible_rows(ed, height)` 供几何、滚轮与测试共用；`git_log_commit_scrollbar_geom` 轨道贴提交列右缘，沿用 `Editor.git_log_scroll`。
  - 详情列：统一 19px 行高（`GIT_LOG_DETAIL_ROW_H`）、内边距 10/gap 0，`git_log_detail_meta` 组装作者/时间/父提交/分支/摘要/文件行，`git_log_detail_visible_rows` 与 `git_log_detail_row_count` 计算溢出，`Editor.git_log_detail_scroll`；`git_log_detail_scrollbar_geom` 轨道贴详情列（面板）右缘；选中不同提交时详情滚动归零。
  - 滚动条样式复用侧栏/编辑区口径：默认隐藏，鼠标悬停对应滚动列时显示 6px 胶囊滑块，悬停滑块加宽到 8px 并变色，可按住拖拽；`scroll_hover`/`scrollbar_hover` 区域上限扩展到 6，新增 `SCROLL_HOVER_GIT_BRANCH=4`、`SCROLL_HOVER_GIT_COMMITS=5`、`SCROLL_HOVER_GIT_DETAIL=6`。
- **交互（`app.lx`）**：滚轮先经 `git_log_area_at` 按列分流——分支列滚分支、详情列滚详情、中间提交列滚提交；鼠标按下新增 `git_log_scrollbar_hit_at` 分支，按对应轨道设置 `scroll_drag_mode=4/5/6` 与 `scrollbar_grab_offset`，拖拽按 `scrollbar_offset_for_y` 更新偏移并保持滑块悬停；列区域判定排除面板标题与筛选框。
- **回归**：`interaction_check::check_git_panels` 断言无溢出时三列 `max_scroll==0`；构造分支/提交/文件溢出后分别验证三列按可见行滚动与偏移钳制、列区域命中、滑块悬停命中（含滚动偏移变化后的几何）、轨道/滑块命中返回对应 `SCROLL_HOVER_GIT_*`；`lx check packages/linc`、`interaction_check=ok`、`check-quick.sh linc` 通过。

## 58. 2026-12-28 移除当前行行号左侧 `>` 标记

- **需求**：用户反馈编辑区当前行行号左侧有一个 `>` 标记，希望去掉。
- **实现**：`packages/linc/view.lx` 的 gutter 前缀生成不再按 `li == cursor_line` 切换 `"> "`，改为所有行统一使用两列空白 `"  " + diag_mark + prefix + " "`；保留两列宽度不收缩，确保当前行切换时行号与正文列位置不漂移，诊断标记（`✕`/`!`/`·`）与行号仍按原位置绘制。
- **回归**：`packages/linc/examples/interaction_check/main.lx::check_ui_scrollbar_cursor_menu` 新增当前行 gutter 前两列像素扫描断言，确保其中不出现亮色 `>` 字形像素，同时保留既有的 gutter 等宽与光标右侧无正文像素断言。
- **验证**：`interaction_check=ok`、`lx check packages/linc` 43 通过、`check-quick.sh linc` 全绿、改过文档 `--verify-output` 通过。
## 59. 2026-12-28 lxui 非阻塞后台任务标准落地与 Git 日志面板异步化

用户追问「是不是应该把耗时操作用异步或者新线程去执行，防止卡死 UI」，并在比较方案 A（非阻塞子进程轮询）/B（后台线程+队列）/C（同步缓存）后确认方案 A，要求把「不要在 UI 里做耗时操作」定为 `lxui` 标准、落到 `packages/lxui`。

- **lxui 标准**：新增纯 lx、平台解耦模块 `packages/lxui/async_job.lx`（详见 lxui 设计稿 §7.198）：宿主注入五个必须立即返回的进程钩子；`AsyncJobs` 按 slot+generation 管理任务，`async_jobs_submit` 提交、`async_jobs_poll` 每帧非阻塞推进、`async_jobs_cancel_slot`/`cancel_all` 取消、`async_job_text` 完成时统一 UTF-8 解码；约定 UI 线程不做阻塞等待/遍历/同步网络/休眠，过期 generation 事件丢弃，退出取消全部任务。`lxpf::process` 新增 `proc_exit_code`（POSIX 回收后取退出码，未回收/Windows 为 -1）。
- **Linc 进程适配**：新增 `packages/linc/async_proc.lx`：用槽位表把 `Ptr<()>` 映射为正整数 ID 注入 `set_process_backend`：`spawn` 调 `proc_spawn`，`read` 用 `proc_read(timeout=0)`，`alive` 用 `proc_is_alive`，`close` 先 `proc_exit_code` 再 `proc_close`，`terminate` 调 `proc_terminate`；`Editor::new` 调 `ensure_async_process_backend()`。
- **Git 日志面板与详情异步化**：
  - `git.lx` 保留同步函数兼容数据层测试，新增异步用公开构造/解析：`git_log_branches_command`、`git_log_commits_command`、`git_log_commit_detail_command`、`parse_git_log_branches_shell`、`parse_git_log_commits_shell`、`parse_git_commit_detail_shell`；`git_log_panel_data` 与 `git_commit_detail` 复用解析逻辑。
  - `editor.lx`：`Editor` 新增 `async_jobs`、`git_log_loading`/`git_log_branches_loading`/`git_log_detail_loading`、`git_log_load_error`、`git_log_generation`/`git_log_detail_generation`、`git_log_detail_pending_hash`/`git_log_pending_open_hash`；`refresh_git_panels` 立即提交分支与提交两个后台任务并置 loading 返回（sidebar_git 的 worktrees/stashes/latest 仍同步，作为后续迁移项登记看板）；`git_log_select_commit` 同 hash 缓存命中直接复用、否则提交详情任务并清空旧详情；`open_git_log_for_hash` 记录 pending hash，提交列表返回后定位并设置状态；`poll_async_jobs` 按 generation 应用 branches/commits/detail 完成事件，提交列表落地后保留选中或选第一条并请求详情；`has_pending_async_jobs`/`cancel_async_jobs` 管理在途任务与退出撤销。
  - `app.lx`：主循环每轮 `sync_terminal_island` 后调用 `ed.poll_async_jobs()`，有变化置 `render_needed`；有在途任务时 `wait_event` 上限缩到 8ms；确认退出时 `ed.cancel_async_jobs()`。
  - `view.lx`：提交列表为空时按 loading/error 显示「正在加载提交…」或错误文案；详情加载中摘要行显示「正在加载提交详情…」；不重新引入 `overflow_hidden`。
- **回归**：`interaction_check::check_git_panels` 新增 `pump_editor_async` 自旋轮询 helper（无内置 sleep），断言打开面板立即返回且 `git_log_loading`/`git_log_branches_loading` 为真、列表暂空、有在途任务，轮询后 branches/commits/detail 落地；连续切换分支验证同槽覆盖只落地最后一次结果；`open_git_log_for_hash` 先返回 true/有在途任务，轮询后选中目标提交；同步调整分支切换断言等待、状态栏图标测试打开面板后轮询。`lxui::examples/async_job_demo` 输出 `async_job_demo=ok`。`lx check packages/lxui`、`lx check packages/linc`、`interaction_check=ok`、`check-quick.sh linc` 与文档 `--verify-output` 全绿。
- **后续**：其余仍在 UI 线程同步执行的 git 操作（`Editor::new`/`refresh_git` 的 status/blame、Source Control 的 worktrees/stashes/latest、diff/commit 动作等）登记到 `.agents/TASKS.md` 待认领，后续按同一 `async_job` 标准迁移。

## 60. 2026-12-28 Git 日志提交列表滚动宽度抖动修复

- **现象**：滚动 Git 日志中间提交列表时，红框区域（中列）宽度会变化，右侧详情列随之左右抖动。
- **根因**：中列容器此前用 `w_fill`（`Sizing::Grow`）。`lxui::layout` 的主轴 grow 分配会用 `bounded_size` 取「`target` 与当前/自然内容宽度下限的最大值」，而中列纵列的自然宽度来自可见提交行的内容宽度；提交说明只按字符数 `5.8px/字符` 估算省略，对中文等宽字符严重低估，长说明把中列自然宽度撑大并保留为下限，滚动切到短说明行时下限回落，中列宽度就在两种值之间跳动并挤动右侧详情列。另 `git_log_center_w` 只减了 1px，实际中列左右有两条 1px 分隔线，宽度多算 1px。
- **修复（`packages/linc/view.lx`）**：
  - `git_log_center_w` 改为减去两条分隔线 `2.0f32`，使 `git_log_branch_w + 1 + center_w + 1 + detail_w` 精确等于面板可用宽。
  - `build_git_log_panel` 的中列 `center_col` 从 `w_fill` 改为显式 `w="${center_w}"`，彻底切断内容自然宽度对列宽的影响。
  - 新增 `ellipsize_px(s, max_w, size)`：用 `lxui::font::text_width` 的真实字体前进宽度（与渲染同口径）按像素截断并加 `…`；提交说明（`subject_room`）、分支标签（`GIT_LOG_REFS_W-12`）、作者（`GIT_LOG_AUTHOR_W-2`）、时间（`GIT_LOG_TIME_W-2`）均改为按列宽像素省略，中文长文本不再撑破固定列或在列内重叠。
- **回归**：`interaction_check::check_git_panels` 新增宽度稳定性像素断言：临时插入首行超长中文说明 + 长中文作者/分支标签，构造「首行超长」与「滚动后全短行」两帧，逐像素比对右侧详情列区域必须完全一致（旧实现因中列被撑宽导致详情列平移，会产生大量差异像素），断言后恢复 `git_log_view`/`git_commits`/`git_log_scroll`。
- **验证**：`lx check packages/linc/view.lx packages/linc/examples/interaction_check/main.lx`、`interaction_check=ok`、`check-quick.sh linc` 全绿、文档 `--verify-output` 通过；踩坑记录见 `docs/pitfalls/linc-git-log-center-width-jitter-v1.md`。
## 61. 2026-12-28 终端可见时编辑区整体下移修复（内容行容器顶对齐）

- **现象**：用户反馈「打开终端之后：1、编辑区出现空白不显示代码的区域 2、编辑区的代码跑到外面来了」。终端岛打开后编辑区文字整体下移约 103px（`(content_h 561 - main_content_height 355) / 2`），顶部留出一片空白，底部文字越出主编辑岛压到终端岛标题栏；主编辑岛与终端岛几何本身正确，无终端时正常。
- **根因**：`lxui` 的 row 容器默认 cross 轴居中（`Style::row()` 设 `cross = Align::Center`）。`view.lx::build_shell_with_chrome` 的内容行容器高度为 `ws_h - CHROME_H - git_res`（未扣终端占位），而右列高度已是 `main_content_height(ed, height)`（扣了终端占位 206）；右列在更高的行容器里被垂直居中，于是整体下移半个差值。侧栏子项是 `h_fill` 所以看不出问题。
- **修复**：`packages/lxui/dsl.lx` 的 `style_attrs` 与 `container` 新增 `items_start?: bool`（映射 `Style::items_start()`，与已有 `items_center` 对称）；`packages/linc/view.lx` 的内容行容器加 `items_start="true"`，右列与侧栏均从内容行顶部起排。
- **回归**：`interaction_check::check_terminal_island` 在 `render_frame` 后采样终端岛留白处的岛底色，断言终端可见时 `lines_top` 文字带内仍有非底色文字像素（>10），且主编辑岛底边下方缝隙整行均为窗口底色；该断言在移除 `items_start="true"` 的旧代码下 `assert failed`，修复后 `interaction_check=ok`。
- **验证**：worktree `fix/linc-terminal-editor-layout`，`lx check packages/linc packages/lxui` 254 通过、`check-quick.sh linc` / `lxui` 全绿、无头快照 1024×621 首行文字 y=45（`lines_top=44`）、末行 y≤369 在主编辑岛底 391 内。

## 62. 2026-12-28 Git 日志面板打开过渡动画（lxui `<transition>`）

> 注：本节最初的「opacity 0→1 + translate_y 14→0」只改变画面上透明度/平移，根容器布局高度仍是 `ph`、主编辑岛也立即让位，打开观感不是高度展开；已由 §66 改为底边锚定的 `height/top` 展开动画，以下保留历史记录。

- **需求**：用户要求「git 日志面板打开增加动画，可以使用 transition 标签」。
- **实现（`packages/linc/view.lx`）**：
  - `build_git_log_panel` 返回的独立岛面板容器外层包一层声明式 `<transition prop="opacity, translate_y" duration="170ms" enter="opacity=0 translate_y=14" enter_duration="170ms" easing="ease-out" key="901">`，面板首次出现时从下方 14pt、全透明淡入并上滑落稳；`transition` 本身不产生布局节点，面板岛几何（左右 `ISLAND_MARGIN`、`island_background`、圆角、三列与滚动条）不变。
  - 固定 `key="901"`：`ws_kids` 中滚动条等叠加层插入/移除时保持过渡节点身份稳定；仅声明入场动画，关闭后面板直接收起，不保留退场幽灵遮挡已回收布局的编辑器区域。
  - 新增壳过渡状态 `ViewMotionState { prev: Widget?, trans: TransitionState, active: bool }` 及 `view_motion_state_new` / `view_motion_active`；`render_root_motion_cached` 按 `build → apply_transitions(now_ms, motion=true) → render_root_cached → 保存 prev` 推进并记录本帧是否仍有在途动画；新增 `render_frame_motion_cached`（无头/回归，显式 `now_ms`）与 `render_frame_motion_cached_hud`（真实窗口）。
  - 原有静态 `render_frame` / `render_frame_hud` / `render_frame_cached*` 保持不动，既有确定性渲染测试不引入动画时间变量。
- **主循环（`packages/linc/app.lx`）**：`run_window` 持有 `view_motion`，初始帧与正常渲染都改调 `render_frame_motion_cached_hud(..., monotonic_ms(), ...)`；`view_motion_active` 为真时每轮主动置 `render_needed`，`wait_event` 按 `last_frame_ms` 缩短到 ~14ms 帧预算持续请求下一帧；在途过渡期间禁用侧栏快速裁剪路径（`use_fast_anim` 增加 `&& !view_motion_active`），避免底图缓存绕过过渡值。
- **回归**：`interaction_check::check_git_log_open_animation` 断言关闭态首帧 `!view_motion_active`；打开首帧 `redrawn && active`，85ms 中点仍 active 且面板内采样像素既不同于透明首帧也不同于终态；200ms 后 inactive，16ms 后静止帧 `!redrawn && damaged==0`；关闭后下一帧立即 inactive。`lx check`、`interaction_check=ok`、`check-quick.sh linc` 全绿（26.4s）、文档 `--verify-output` 通过。

## 63. 2026-12-28 编辑区代码折叠与缩进对齐线

- **需求**：用户希望在 Linc 编辑区加入代码折叠功能以及缩进对齐线。
- **数据层（`packages/linc/document.lx`）**：新增 `fold_ends: Vec<i64>` 与 `folded_starts: Vec<usize>`；`refresh_fold_ends()` 用缩进栈为每个可折叠起始行计算折叠结束行（同缩进纯闭合行 `}`/`};`/`},`/`})`/`]` 归入上层折叠区间），`Document::new`/`refresh_metrics` 自动重算，已有折叠集合仅保留仍有效的起始行；新增 `line_indent_cols`、`fold_end_for`、`is_folded`、`is_line_hidden`、`toggle_fold_line`。折叠状态按起始行记录，与内容编辑重算解耦。
- **交互与渲染（`packages/linc/editor.lx` / `view.lx` / `app.lx`）**：`Editor::toggle_fold_line(line)` 切换折叠并在光标落入隐藏区间时把光标移回折叠起始行、清空选区并保证可见。`view.lx` 新增可见行映射 helper（`fold_visible_first_line`/`last_visible_line`/`fold_visible_row_offset`/`fold_line_at_visible_row`/`editor_visual_row`）与 `HitTarget::FoldToggle`/`fold_toggle_hit_at`；渲染循环跳过隐藏行但仍对隐藏行调用 `tokenize_line_in` 维持语法状态，gutter 行号右侧一列显示 `v`（未折叠）/`>`（已折叠）且不可折叠行留空，四位数行号将前导空白从两列减为一列，保持 `LINE_TEXT_OFFSET=54.6` 等宽不溢出；折叠 header 行尾追加灰色 `  ...`，当前行背景/选区/插入符改用可见行偏移 `cursor_row`；点击/拖拽列映射与内联 blame 命中都按可见行映射，隐藏行不可命中。`app.lx` 在鼠标按下命中 `FoldToggle(line)` 时关闭终端/Git 筛选焦点、聚焦编辑区并切换折叠。
- **缩进对齐线（`view.lx`）**：每个可见行按 `line_indent_cols`（空行沿用上一非空行缩进）计算缩进，从第 4 列起每 4 列在正文与选区底层之前绘制一条 1px 宽、行高、`theme.foreground.alpha(0.14)` 的绝对定位竖线，并放入与正文同几何的滚动容器随横纵滚动偏移。
- **回归与验证**：`packages/linc/examples/interaction_check/main.lx::check_code_folding_and_indent_guides` 断言 `fold_end_for` 范围、折叠隐藏行与可见行映射、gutter 折叠命中、点击第二可见行映射到真实行、展开恢复、光标在隐藏区间折叠后回退到折叠起始行，以及缩进 8 空格行第 4 列对齐线像素亮度高于邻近背景。`lx check packages/linc` 44 项通过、`interaction_check=ok`、`check-quick.sh linc` 全绿。
- **边界**：折叠区间基于缩进启发式（混合闭合/开启行如 `} else {` 不整体并入上层折叠）；暂只支持点击 gutter 折叠标记，不提供键盘折叠快捷键；折叠状态按行号存续，复杂增删行后失效起始行会被清理。

## 64. 2026-12-28 折叠按钮改为悬停显示的 chevron 图标

- **需求**：用户反馈行号栏折叠按钮 `v`/`>` 文本观感不够好，要求改成图标、默认不显示，鼠标悬停行号栏区域时才显示。
- **状态与事件（`packages/linc/editor.lx` / `app.lx`）**：`Editor` 新增 `gutter_hover: bool` 与 `set_gutter_hover(hovered)`（仅状态变化时返回 true）；`app.lx` 在 `MOUSE_MOVE` 与 `MOUSE_UP` 中用既有 `editor_gutter_hit`（行号栏左侧内边距到正文左缘）同步该状态，进入/离开行号栏即触发重绘。
- **渲染（`packages/linc/view.lx`）**：
  - gutter 文本不再拼 `v`/`>`，末尾折叠列改为空格占位，保持 7 列等宽与 `LINE_TEXT_OFFSET=54.6` 不变，正文与插入符不随按钮显隐漂移。
  - 新增 `FOLD_ICON_SIZE=14`、`FOLD_ICON_LEFT=43.7`、`FOLD_ICON_TOP_PAD=0.8`：仅在 `ed.gutter_hover && doc.fold_end_for(li) > li` 时为可折叠可见行生成 `<icon src="chevron_down|chevron_right">`，绝对定位到同一 `scroll_y` 的 gutter 叠层容器中；图标视觉 chevron 中心对齐原折叠列中心（24 视口 x/y 6..18 换算后落在最右 7.8px 列内，14px 盒子右缘超出部分被 gutter 裁剪但不裁到笔画）。未悬停时 `fold_icon_nodes` 为空，不新增节点。
  - 命中区沿用 `fold_toggle_hit_at` 的最右折叠列（覆盖图标实际视觉范围），点击逻辑不变；折叠状态切换时图标在 `chevron_down` 与 `chevron_right` 间变化。
- **回归**：`interaction_check::check_code_folding_and_indent_guides` 新增折叠列像素断言——默认状态亮色像素数为 0；`set_gutter_hover(true)` 后出现图标像素（>5）且重复设置返回 false；折叠第 0 行后同一区域像素差异 >5（`chevron_down`→`chevron_right`）；`set_gutter_hover(false)` 后恢复 0 亮色像素。`lx check`、`interaction_check=ok`、`check-quick.sh linc` 全绿（15.4s）、文档 `--verify-output` 通过。

## 65. 2026-12-28 折叠图标左右留白优化（gutter 加宽至 8 列）

- **现象**：§64 图标放在原 7 列 gutter 的最右 1 列（7.8px）里，14px 盒子的 chevron 视觉宽度约 7px，左右到行号右缘/正文左缘几乎贴边，观感拥挤。
- **修改（`packages/linc/view.lx`）**：
  - `LINE_TEXT_OFFSET` `54.6→62.4`（7 列→8 列，`62.4 = 8 * CHAR_WIDTH`）；行号/诊断区仍占前 6 列，最后 2 列（15.6px）作为折叠图标槽。
  - gutter 文本末尾固定追加 2 个空格占位（`lead + diag_mark + prefix + "  "`），三位以内行号前留 2 列、四位数前留 1 列，总宽恒为 8 列，正文左缘不随图标显隐/折叠状态漂移。
  - `FOLD_ICON_LEFT` `43.7→47.6`（槽中心 `LINE_TEXT_OFFSET - CHAR_WIDTH = 54.6`，再减 `FOLD_ICON_SIZE/2 = 7`）；14px 图标视觉（24 视口 x 6..18）落在 `51.1..58.1`，到槽左/槽右即行号右缘/正文左缘各留约 4.3px 空白；`FOLD_ICON_TOP_PAD=0.8` 保持行内垂直居中。
  - `fold_toggle_hit_at` 命中区从最右 1 列扩到最右 2 列（`LINE_TEXT_OFFSET - CHAR_WIDTH * 2`..`LINE_TEXT_OFFSET`），覆盖整个图标槽与左右留白；行号区点击仍归整行选择。
- **回归**：`interaction_check::check_code_folding_and_indent_guides` 的折叠槽像素扫描改为最后两列，并新增左右留白断言 `icon_left - slot_left >= 3`、`slot_right - icon_right >= 3`（默认隐藏、悬停显示、折叠换 `chevron_right`、移出隐藏断言保留）。因 gutter 加宽 7.8px，320px 窄窗下若干编辑器像素测试改为隐藏侧栏避免正文采样被裁切（对齐线、光标/中文光标/gutter、IME），`check_mono_stem_pixels` 采样列改用未截断 `x0f + 118.5` 消除 1px 截断偏差。`check-quick.sh linc` 全绿（18.5s）、`interaction_check=ok`、文档 `--verify-output` 通过；旧踩坑记录 `docs/pitfalls/linc-fold-gutter-width-v1.md` 已补后续说明。

## 66. 2026-12-28 Git 日志面板改为底边锚定的高度逐步展开动画

- **问题**：§62 的 `<transition prop="opacity, translate_y" enter="opacity=0 translate_y=14">` 只影响透明度/画面平移，面板根容器及其占位一开始就是完整高度 `ph`，用户反馈「依然没有过渡动画，要高度逐步变大的展开动画」。
- **实现（`packages/linc/view.lx::build_git_log_panel`）**：
  - 根容器保持最终几何目标 `absolute left=ISLAND_MARGIN top=pt w=pw h=ph`，加 `overflow_hidden="true"`，移除根上的 `bg`/`rounded`；圆角岛背景改为第一个绝对定位子节点 `<boxed absolute left="0" top="0" w_fill="true" h_fill="true" bg=island_background rounded=ISLAND_RADIUS>`，随根容器当前高度同步伸缩。根容器无圆角后，默认 opacity=1 的落稳帧绘制走 `clip_direct` 快路径，不会为整块面板每帧创建圆角裁剪离屏图层。
  - `<transition prop="height, top" duration="170ms" enter="height=0 top=${pb}" enter_duration="170ms" easing="ease-out" key="901">`，其中 `pb = pt + ph` 为最终底边。`height`（0→ph）与 `top`（pb→pt）用同一缓动进度同步插值，任意时刻 `top + height = pb` 恒定，所以底边锚定不动、顶边持续上移、面板高度逐步变大；不再使用 `opacity`/`translate_y`。
  - 过渡在 layout 前改写根容器固定高度/top（`apply_transitions`），根容器 `overflow_hidden` 裁掉尚未展开的内容；固定 `key="901"` 保持滚动条叠加层变化时节点身份稳定；关闭仍然立即收起。
- **回归（`interaction_check::check_git_log_open_animation`）**：在面板右侧详情列 padding 内取顶部/中部/底部三个竖向像素探针（避免文字干扰）：打开首帧 0 高度三处都在面板外；30ms（ease-out 约 44%，顶边在 56% 处）中部仍在面板外而底部已被面板背景覆盖；85ms（约 87.5%，顶边在 12.5% 处）中部已覆盖但顶部仍在面板外；170ms 后顶部被覆盖、中部与 85ms 探针颜色一致、底部与 30ms 探针颜色一致（底边锚定），静止帧不重绘；关闭下一帧立即 inactive。`interaction_check=ok`、`check-quick.sh linc` 全绿（18.5s）、文档 `--verify-output` 通过。

## 67. 2026-12-28 修复平滑滚动时折叠图标与代码错位一行

- **现象**：截图显示滚动后折叠图标整体偏到下一行（如可折叠行 51 的 `⌄` 出现在第 50 行；54/56/58/60/62/63/66 行图标与可折叠行错开一行）。展开/折叠逻辑本身正确，是图标绘制坐标错了。
- **根因**：§65 把图标放在独立叠层 `<container direction="stack" ... scroll_y="${v_px}">` 里，但 `lxui::layout::place()` 的 `main < 0`（stack）分支不对绝对定位子节点应用容器自身的 `scroll_y`（只带父级继承的 `shift_y`）；而行号文本所在的 `gutter_nodes` 列容器走 column 分支，子节点（含绝对定位）都会叠加上 `scroll_y` 偏移。编辑器存在亚行滚动偏移 `viewport_frac_px` 时，行号/代码上移、图标不动，视觉上就整体落到下一行（偏移最大接近一个行高）。
- **修复（`packages/linc/view.lx`）**：删除独立的 `fold_icon_nodes` 与 stack 叠层容器；折叠图标在可折叠行处直接 `gutter_nodes.push(<icon absolute left=FOLD_ICON_LEFT top=...>)`，与行号 `rich-spans` 处于同一个带 `scroll_y` 的 column 滚动容器，绝对定位不占列流（行号仍等宽对齐）但会与行号文本叠加完全相同的滚动偏移；未悬停行号栏时不生成图标节点。
- **回归（`interaction_check::check_code_folding_and_indent_guides`）**：令 `hed.viewport_top=0`、`viewport_frac_px=9.5f32`，渲染后检查真实行 1（可折叠、屏幕行带起点 `lines_top()+LINE_HEIGHT-9.5`）的折叠槽有图标亮像素（>5），而下一行（不可折叠）行带无图标亮像素（0），直接锁定亚行滚动下图标与行号行带对齐。`interaction_check=ok`、`check-quick.sh linc` 全绿、文档 `--verify-output` 通过；踩坑记录见 `docs/pitfalls/lxui-stack-scroll-absolute-child-v1.md`。

## 68. 2026-12-28 Git 日志面板开合时上方编辑区/侧栏同步高度压缩动画

- **需求**：面板打开/关闭时，上方文件列表（侧栏岛）与编辑区（主编辑岛）也要随面板同曲线压缩/回弹高度，不能再瞬间被挤上去；关闭面板也保留退场动画而非瞬间消失。
- **实现（`packages/linc/view.lx`）**：
  - 面板 `<transition key="901">` 增加 `exit="height=0 top=${pb}" exit_duration="170ms"`，关闭时保留退场幽灵，底边锚定向下收拢（与打开高度展开互为反向）。
  - 主编辑岛背景 `<transition prop="height" key="903">`、侧栏岛背景 `<transition prop="height" key="902">`、内容行容器 `h="${content_h}" <transition prop="height" key="905">`、右列编辑区 `h="${main_content_height}" <transition prop="height" key="904">` 统一 `duration="170ms" easing="ease-out"`：目标高度随 `git_log_visible` 瞬时切换，但由 lxui 声明式过渡逐帧插值，面板顶边与上方岛底边保持同一进度与间距；侧栏 file_nodes 全量渲染并由外层 `overflow_hidden` 裁剪，编辑区行由文本滚动容器 `overflow_hidden` 裁剪，形成真实高度压缩而非内容跳变。
  - 新增 `viewport_lines_for_ed_expanded(ed, height)`（按未扣 Git 日志占位的编辑区高度算行数）：`app.lx` 在面板打开动画期间保持展开态行数（避免首帧底部行瞬间消失留白），动画结束后再 `set_viewport_lines` 回最终行数并补一帧；关闭动画期间按最终展开行数渲染、随高度回弹逐步露出。
- **回归（`interaction_check::check_git_log_open_animation`）**：改为间隙探针：打开 85ms（ease-out 0.875）时上方底边与面板顶边中点应等于窗口底色（说明上方同步压缩，若上方瞬间收缩则探针落在面板/岛内）；170ms 间隙回到最终位置且标题栏覆盖中途探针；关闭首帧仍 active，关闭 30ms 的间隙探针回到窗口底色（说明上方同步回弹且面板退场幽灵仍在下移），170ms 后 inactive 且恢复岛底色；稳态下一帧无重绘。`interaction_check=ok`、`check-quick.sh linc` 全绿、文档 `--verify-output` 通过。


## 69. 2026-12-28 设置弹窗首版：⌘, 只读快捷键页（参照 Winc）

- **需求**：参考 Winc 设置弹窗实现 Linc 设置弹窗，`Cmd+,` 打开；首版只做快捷键功能，只读展示目前内置快捷键，不能编辑。
- **参考**：Winc `crates/winc-layout/src/settings.rs`（卡片 800×560、margin 32 居中、nav 200、header 52、pad 20、inset 14、group gap 16、title 26、row 34、圆角 12/10、nav 行 28、圆角 8、关闭按钮 28×28 距右/上 12、键帽高 20 左右 pad 7 圆角 6、六组快捷键）与 `winc-i18n` 中文文案。
- **数据层（`packages/linc/settings.lx` 新建）**：布局常量；`ShortcutGroup` 与 `shortcut_groups()` 六组（常用 7 / 文件 7 / 编辑 8 / 查找 6 / 文件树 15 / 视图 14，共 57 行）；`settings_action_title` 中文标题全表、`settings_action_note`（搜索面板上下文提示）、`settings_key_labels(&km, action)` 按当前键位表返回全部绑定标签（重做同时显示 `⇧⌘Z` 与 `⌘Y`）；`settings_card_width/height/rect/list_rect`、`settings_nav_width`、`settings_row_count`、`settings_content_height`、`settings_max_scroll`、`settings_clamp_scroll`。
- **键位与命令**：`keys.lx` 新增 `settings` action（`action_ids` 53→54、`is_known_action` 55→56、默认绑定 `mod+,` → `⌘,`，默认绑定 47→48）；`palette.lx` 新增 `CMD_SETTINGS` 命令（命令 47→48，标题 `Settings…`、提示 `⌘,`）；`app.lx` 原生应用菜单新增 `Settings...`（`⌘,`，`MENU_ID_SETTINGS=21`）。
- **状态与模态（`packages/linc/editor.lx` / `keymap.lx` / `app.lx`）**：`Editor` 新增 `settings_open`/`settings_scroll`/`settings_view_h`/`settings_close_hover`/`settings_scrollbar_hover`；`open_settings` 关闭命令面板、清除 Git 筛选焦点与补全、取走终端/编辑区焦点，`close_settings` 恢复编辑区焦点；`caret_focused` 在设置打开时不显示插入符；`dispatch_action` 打开态只接受 `close`→关闭设置，其余动作返回 false（只读不可编辑）；`handle_key_event` 顶部先走 `handle_settings_key`：Esc 与 `Cmd+W` 关闭，上下滚一行 34、PageUp/PageDown 翻页、Home/End 顶/底，其它键吞掉不落到编辑/终端/Vim；`app.lx` 同步 `settings_view_h`（初始与 `EVENT_RESIZE` 并 clamp 滚动），IME 与按键焦点守卫跳过设置态，鼠标分支处理关闭按钮/滚动条轨道与拖拽/卡片外遮罩关闭/卡片内消费，滚轮分支用 `wheel_scroll_px` + `ScrollAccumulator` 滚列表。
- **渲染与命中（`packages/linc/view.lx`）**：新增 `HitTarget::{SettingsClose,SettingsScrollbar,SettingsPanel,SettingsScrim}`、`SettingsScrollGeom`、`settings_close_hit`/`settings_card_contains`/`settings_scrollbar_geom`/`settings_scrollbar_hit_at`/`settings_scroll_grab_offset`/`settings_scroll_for_y`、`settings_key_chip_widget`/`settings_group_widget`/`build_settings_modal`；`hit_test_in_height` 设置打开时优先返回上述四种命中；`build_shell_with_chrome` 在壳树最上层叠设置模态（全窗 scrim 遮罩 + 1px 描边 + 800×560 圆角卡片：左侧 200 宽导航底圆角左 12 + `keyboard` 图标「快捷键」选中行，标题栏「设置 › 快捷键」+ 右上角关闭按钮 hover，右侧裁剪滚动容器内上下 pad 12/24、分组标题 26、组底圆角 10、行高 34 + 行内标题/灰字 note/右侧键帽，行间 1px 分隔线；滚动条默认 4px 半透明、悬停加宽 6px 变色）。颜色映射 Linc 主题：卡片 `theme.surface`、导航/分组底 `foreground.alpha(0.035)`、选中/键帽 `foreground.alpha(0.12/0.07)`、分隔线 `alpha(0.06)`、遮罩黑 `alpha(0.5/0.3)`、滚动条 `alpha(0.16/0.32)`。
- **无头与回归**：`main.lx --keys` 新增 `Settings`/`SettingsClose`/`SettingsPageUp`/`SettingsPageDown`/`SettingsEnd`；`interaction_check::check_settings_dialog` 覆盖 ⌘, 打开与模态吞键、Esc/⌘W 关闭、命令面板 48/键位 54/分组 57 计数、双键位标签、几何居中与收缩、键盘与滚动条滚动/钳制/拖拽、命中、只读、遮罩/卡片渲染及滚动后标题栏与导航固定像素；同步更新交互回归中的命令面板 48 计数与 action 54 计数。
- **边界与后续**：首版仅快捷键页且只读，不做其它设置页与快捷键编辑/改绑保存（已在 `.agents/TASKS.md` 登记）；导航其它分类、主题/编辑器/终端设置等后续迭代补齐。
- **2026-12-28 修正（Retina 2x 滚动到底）**：lxui 的 `scroll_y` 为物理像素（同编辑区 `v_px`/侧栏 `sb_offset_px`），`build_settings_modal` 首版直接传逻辑偏移导致 2x 下只滚半程、滑块贴底仍停在「查找/文件树」；现 `build_settings_modal(ed,width,height,theme,scale)` 透传窗口 `scale`，`scroll_px = (settings_clamp_scroll(...) * scale + 0.5) as i32`，滚动状态/上限/滑块仍用逻辑 pt，并增加 2x 渲染底部留白像素回归；踩坑见 `docs/pitfalls/linc-settings-scroll-y-physical-scale-v1.md`。

## 70. 2026-12-28 折叠体验收口（视口不抖动、省略号灰底胶囊可点击）与 Git 日志动画性能

- **折叠后代码位置抖动修复（`packages/linc/editor.lx`）**：`toggle_fold_line` 原先无条件调用 `ensure_cursor_visible()`；当用户平滑滚动停在半行（`viewport_frac_px>0`）且光标正好在视口顶行时，`ensure_cursor_visible` 的重置分支会把 `viewport_frac_px` 清零，整页上跳最多一个行高。现仅当光标被折叠区间隐藏并移回折叠起始行时才调用 `ensure_cursor_visible()`，光标未受影响时保持原视口与亚行滚动偏移。
- **折叠行省略号灰色胶囊与点击展开（`packages/linc/view.lx`）**：折叠行尾的 `  ...` 移到 LSP inlay hints/插件装饰之前，改为前导两空格 + `<span text="..." color=muted_foreground background=theme.foreground.alpha(0.12) kind="code"/>`（lxui code span 提供灰色圆角背景与左右 3pt 内边距）；新增 `fold_ellipsis_hit_at(ed,x,y,window_width)`，按可见行映射与正文右缘（含横向滚动）命中胶囊范围，`hit_test_in` 在正文定位前返回 `HitTarget::FoldToggle(line)`，复用既有 `app.lx` 折叠切换逻辑点击展开。
- **Git 日志面板开合动画性能（`packages/lxui/damage.lx` / `bitmap.lx` / `raster.lx`）**：① `damage.lx` 的 `PaintRecord` 增加 `kind/look/geom` 分类，`node_look` 不再混入祖先 `clip_sig`，纯色实心盒与透明裁剪容器在 look 不变仅几何变化时通过 `damage_add`/`damage_symdiff` 只累加新旧矩形对称差条带（外扩 8px），透明非裁剪容器自身不产生脏区；② `Bitmap::fill_over_rect` 提供任意 alpha 整块整数 source-over 混合；③ `raster::fill_rect` 内部块填充覆盖半透明色，`fill_rounded_rect` 对除四角 r×r 外的三条互不重叠整数矩形整块填充/混合，SDF 只算四角和亚像素边缘。1440×900@2x、200 段文档下，Git 日志动画帧由约 45–53ms 降至约 16–21ms（开合中段；首开/收尾各有一次记录错位导致约 32–36ms 的单帧），脏区从接近整窗缩为约 100–180px 高横带。
- **回归**：`interaction_check::check_code_folding_and_indent_guides` 新增折叠后 `viewport_top`/`viewport_frac_px` 保持不变、省略号命中与胶囊灰底像素断言；`check_git_log_open_animation` 等既有像素回归继续通过。踩坑与优化记录见 `docs/pitfalls/linc-fold-jitter-ellipsis-v1.md`、`docs/pitfalls/lxui-damage-anim-raster-v1.md`。

## 71. 2026-12-28 Git 日志面板滚轮按行高折算修复

- **现象**：Git 日志面板这类较小的滚动区域快速滚轮会直接滚到底（目测跳了几百行），编辑区/侧栏/设置页正常。
- **根因**：Git 日志三列（分支/提交/详情）的滚动状态按行索引，`git_log_scroll_*_by_visible(delta_rows, vis)` 的 `delta` 是行数；但 `app.lx` 旧代码把通用像素步长 `v_step`（`wheel_scroll_px` 得到，鼠标一格约 `3*LINE_HEIGHT≈63px`）直接当行数传入，一格 63 行、快滚 `dy=5` 达 315 行。另 `scroll_acc` 共享像素累积器在 Git 日志滚动时仍被喂入，切到编辑区/侧栏可能残留余量。
- **修复**：`packages/linc/scroll.lx` 新增 `wheel_scroll_rows(dy, precise, row_h, fast)`（`wheel_scroll_px` / `row_h`：非精确每格 `WHEEL_LINES=3` 行、Alt 乘 `FAST_WHEEL=5`；触控板按逻辑像素/行高折算为小数行）；`app.lx` 在 `wheel_over_git_log` 分支按 `git_log_area_at` 选行高（分支 `22`、提交 `24`、详情 `19`），用独立 `git_log_scroll_acc` + `git_log_scroll_area` 累积小数行（换列清余量），把整数行传给 `git_log_scroll_branch_by_visible`/`git_log_scroll_by_visible`/`git_log_scroll_detail_by_visible`；`v_step = scroll_acc.push_px(v_delta_px)` 仅在非 Git 日志且非终端聚焦时执行，避免跨目标残留像素余量。
- **回归**：`interaction_check::check_scroll_and_clipboard_classification` 覆盖 `wheel_scroll_rows` 的 1 格=3 行、20 格=60 行、Alt 行高 19=15 行、触控板 -12px=0.5 行、行高非法返回 0 与小数行累积进位；踩坑见 `docs/pitfalls/linc-git-log-wheel-rows-v1.md`。

## 72. 2026-12-28 Git 日志滚轮速度对齐编辑区 + 提交说明内联分支标签

- **滚轮仍偏快**：§71 换算后鼠标滚轮固定每格 3 行（提交行 24pt 即 72pt），而编辑区/侧栏每格是 `WHEEL_LINES * LINE_HEIGHT = 3 * 15.6 = 46.8pt`，等于快约 54%。`scroll.lx::wheel_scroll_rows(dy, precise, wheel_line_h, row_h, fast)` 改为非精确滚轮用 `wheel_scroll_px(dy,false,wheel_line_h,fast)/row_h`（提交 24 行高≈1.95 行/格、分支 22≈2.13、详情 19≈2.46），触控板仍用逻辑像素/行高 1:1 折算；`app.lx` Git 日志分支调用传 `LINE_HEIGHT` 与各列行高，保证与编辑区/侧栏物理滚动速度一致。
- **提交信息右侧空白却省略**：提交列表原固定列含 `GIT_LOG_REFS_W=92` 分支标签列，但多数提交无 ref 标签，导致提交说明被白扣 92pt 提前 `…` 且说明右侧留大片空白。现移除固定标签列，行布局改为 `圆点 | hash | 说明+内联标签(w_fill) | 作者 | 时间`：无标签时说明可用宽度为全部弹性空间；有标签时标签紧随说明，按实际标签宽 `text_width(tag)+8` + 6pt 间距从弹性空间扣除；新增 `view.lx::git_log_subject_room(center_w, tag_w)` 统一计算，作者/时间固定列仍逐行对齐。
- **回归**：`interaction_check::check_scroll_and_clipboard_classification` 断言提交/分支/详情行高下每格行数（1.95/2.13/2.46、Alt 5 倍、触控板 0.5 行）与 `git_log_subject_room` 无标签比有标签多出标签宽+6pt、极窄钳制 8pt。

## 73. 2026-12-28 滚轮改为按鼠标悬停窗格路由（不依赖键盘聚焦）

- **现象**：终端打开后必须先点击终端聚焦才能滚动终端；终端聚焦时滚轮在编辑区/侧栏上也仍只滚终端，必须在目标区域聚焦才能滚鼠标下方区域。
- **根因**：`packages/linc/app.lx` 的 `EVENT_SCROLL` 用 `terminal.visible && terminal.focused` 决定终端是否接管滚轮，焦点状态压过指针位置：未聚焦时悬停终端落到默认编辑区分支（滚的是编辑区），聚焦时 `term_lines != 0 && terminal_takes_wheel` 又在任意指针位置调用 `terminal_panel_scroll`；预览分栏/状态栏等未命中区域也会落到默认编辑区分支。
- **修复**：
  - `view.lx` 新增 `WHEEL_REGION_NONE/SIDEBAR/EDITOR/TERMINAL/GIT_LOG` 与 `wheel_region_at(ed, x, y, width, height)`：按视觉叠放优先级（Git 日志独立岛 → 终端独立岛 → 侧栏文件树视口 → 主编辑岛，不含预览分栏）返回指针所在滚动区域；顶栏/状态栏/预览分栏返回 `NONE`。
  - `app.lx` `EVENT_SCROLL` 改按 `wheel_region` 分流：`TERMINAL` 按行调用 `terminal_panel_scroll`（不再看 `terminal.focused`；仅终端聚焦且应用开启 DEC 鼠标模式时仍优先把滚轮上报 PTY）；`GIT_LOG` 按列滚三列；`SIDEBAR` 滚文件树；`EDITOR` 走平滑/横向滚动；`NONE` 不滚动。
  - 指针跨区域时重置 `scroll_acc`/`h_scroll_acc`/`term_scroll_acc`；`WheelGlide` 遇目标切换（含转终端/Git 日志/非滚动区或精确滚动）先结算旧目标剩余位移再清空并重置 `glide_acc`。
- **回归**：`interaction_check::check_wheel_hover_regions` 断言默认编辑区/侧栏/状态栏分流；终端可见时悬停终端归 `TERMINAL`（与 `terminal.focused` 无关），聚焦终端时悬停编辑区/侧栏仍归各自区域；预览分栏返回 `NONE` 且不遮住左侧编辑区；Git 日志底部全宽面板优先归 `GIT_LOG`。
- **验证**：`lx check packages/linc` 44 passed、`interaction_check=ok`、改动 `.lx` 的 `lx fmt --check`、`cargo fmt --all --check`。

## 74. 2026-12-28 提交详情「所在分支」链接蓝优化

- 现象：Git 日志详情列「所在分支  main, feat/…」原用 `theme.accent`（暗色 `#3b82f6`）显示，在深色面板背景上偏暗发闷，对比与观感略差。
- 方案：`theme.lx` 新增语义色 `link_color(name, theme)`：暗色 `#7aa2f7`（更亮、更柔和的蓝，与编辑区函数蓝 `#61afef` 协调）、亮色 `#2563eb`、高对比度沿用主题黄色 `accent`（不削弱其高对比）；`view.lx::git_log_detail_meta` 的「所在分支」行改用 `link_color(ed.theme_name, theme)`。
- 回归：`interaction_check::check_syntax_colors` 断言三套主题的 `link_color` 返回值与 alpha。

## 75. 2026-12-28 标签页右键菜单（横线分组 + 键帽提示 + 键盘导航）

- **需求**：给编辑区上方的标签页加上常用右键菜单，并进行适当分组。
- **数据与几何（12-28 已公共化并入 `tab_bar.lx`，见 §78）**：新增 `packages/linc/tab_menu.lx`（纯 lx、不依赖 `Editor`）：`TabMenuItem { kind, action, label, hint, enabled }` 与 `TabMenuRect`；常量 `TAB_MENU_W=212`、`TAB_MENU_PAD=6`、`TAB_MENU_ROW_H=28`、`TAB_MENU_SEP_H=9`、`TAB_MENU_RADIUS=8`、`TAB_MENU_EDGE=4`（按反馈去掉分类标题行，组间仅留横线）；`tab_menu_height`/`tab_menu_rect`（锚点右下方展开，贴右/底边自动左移/上翻并钳制在窗口内）、`tab_menu_contains`/`tab_menu_row_at`、`tab_menu_relative_path`。
- **菜单分组与动作**（`Editor::tab_menu_items`）：共 10 项动作 + 2 条横线，分三组但不显示分类标题，横线不响应。① 第一组（标签）：关闭（`TAB_MENU_ACT_CLOSE`，键帽取当前关闭快捷键）、关闭其他标签（`CLOSE_OTHERS`，仅当标签数 >1）、关闭右侧标签（`CLOSE_RIGHT`，仅当前标签右侧还有标签）、关闭全部标签（`CLOSE_ALL`）；② 第二组（文件）：保存（`SAVE`，切到目标标签后保存，二进制预览禁用）、复制路径（`COPY_PATH`）、复制相对路径（`COPY_REL_PATH`，相对工作区根，未命名/空路径禁用）；③ 第三组（已关闭）：重新打开关闭的标签（`REOPEN`，需有 `closed` 历史）。键帽提示由 `settings_key_labels` 读取当前键位表，键位改绑后自动跟随。
- **交互**：标签上右键（`MOUSE_DOWN` + 右键）打开对应标签的菜单，已在另一标签上右键直接切换；菜单打开后鼠标移动更新悬停高亮（仅启用项）、左键点击启用项执行、点击面板内空白吞掉保持打开、点击外部或 `EVENT_MENU`/Esc 关闭。键盘由 `keymap.lx::handle_tab_menu_key` 接管：↑/↓ 循环跳过分隔线/禁用项，Enter/小键盘 Enter 执行悬停项，Esc 关闭，其它按键吞掉并关闭菜单。菜单为模态浮层：打开时 `app.lx` 吞掉滚轮/IME，键盘事件不进入编辑区/终端/vim，按键路径的剪贴板桥接被 `tab_menu_was_open` 抑制，避免复制路径后又被选区覆盖；打开设置弹窗时自动关闭菜单。
- **绘制**：`view.lx::build_tab_menu` 在 `build_shell_with_chrome` 最上层叠加：1px 描边（前景 16% 透明）+ 内层圆角 8 面板（`surface` 混合前景 8%），分隔线 1px 前景 12%，项行圆角 6、悬停前景 9% 透明底、禁用文字 `muted` 55% 透明，标签 12.5pt + 右侧键帽 11pt，行两端对齐。
- **回归**：`interaction_check::check_tab_context_menu` 覆盖 10 项顺序/标签/键帽/启用态与 2 条横线、面板高度 254pt、靠右/下边缘翻转与极小窗口钳制、行命中（分隔线 4/关闭 0/重开 9/面板外 -1）、相对路径、键盘导航与吞键、复制路径/相对路径到 `Editor.clipboard` 与状态栏、未命名路径提示、非活动标签保存落盘、关闭其他/右侧/全部的数量与状态、渲染 960×620 菜单内外像素差异与悬停高亮、打开设置弹窗关闭菜单。
- **验证**：`lx check packages/linc` 46 passed、`interaction_check=ok`、改动 `.lx` 的 `lx fmt --check`、`cargo fmt --all --check`。

## 76. 2026-12-28 标签关闭 × 常显与悬停底色反馈

- **现象与需求**：此前仅活动标签显示关闭 ×，用户要求所有标签页都常显关闭按钮，且鼠标悬停关闭按钮时有背景色反馈。
- **几何与命中（`packages/linc/view.lx`）**：`tab_width_for(name, dirty)` 去掉 `active` 形参，统一计入 `TAB_INNER_GAP + TAB_CLOSE_W`；`tab_close_hit` 不再限定活动标签，遍历全部标签计算右端 18×18 方块并返回命中索引；`build_chrome` 对每个标签都绘制关闭按钮，悬停时按钮圆角 4 叠加 `theme.foreground.alpha(0.12)` 底色、× 图标由 `muted_foreground` 提亮为 `theme.foreground`。
- **状态与事件（`packages/linc/editor.lx` / `app.lx`）**：`Editor` 新增 `tab_close_hover: i32`（-1=无）与 `set_tab_close_hover`；`app.lx` 在鼠标移动/抬起时以 `tab_close_hit` 同步（变化才触发重绘），点击 `HitTarget::TabClose(idx)` 关闭后按指针新位置重算悬停，避免残留高亮。
- **回归**：`interaction_check::check_immersive_chrome` 断言非活动标签右端也命中各自 `TabClose`、两个标签右端均存在 × 图标像素、悬停 tab 0 的关闭按钮区域变化 >120 像素且 tab 1 关闭按钮逐像素不变、移出后恢复原帧。
- **验证**：`lx check packages/linc` 46 passed、`interaction_check=ok`、改动 `.lx` 的 `lx fmt --check`、`cargo fmt --all --check`。

## 77. 2026-12-28 侧栏顶部改为文件/Git 双图标切换（参照 Winc）

- **需求**：用户截图圈出 Linc 侧栏顶部的 `EXPLORER` 文本与右侧单个 Git 切换按钮，要求参照 Winc 活动栏改成两个图标在文件与 Git 视图间切换。
- **实现（`packages/linc/view.lx` / `packages/linc/app.lx`）**：
  - 删除 `build_chrome_at` 中的 `EXPLORER`/`SOURCE CONTROL` 文本标题与单个 `git_branch` 按钮；在折叠按钮右侧（`SIDEBAR_VIEW_X=98`，垂直中心 `chrome_center_y()=24`）绘制外层圆角 8 的胶囊底（`foreground.alpha(0.05)`，内边距 2pt）和两个并排 24×24 圆角 6 按钮（间隔 2pt）：`files` 图标表示文件（Explorer），`git_branch` 图标表示 Git（Source Control）。
  - 当前视图按钮底 `foreground.alpha(0.12)`、图标前景亮色；非当前视图图标 `muted_foreground`、悬停时提亮为 `foreground` 并叠加 `foreground.alpha(0.08)` 底。侧栏展开进度 `<0.86` 时不绘制，避免动画中途挤入标签区。
  - 常量 `SIDEBAR_VIEW_X=98`/`SIDEBAR_VIEW_SIZE=24`/`SIDEBAR_VIEW_GAP=2`/`SIDEBAR_VIEW_PAD=2`/`SCM_TOGGLE_X=124`/`SCM_TOGGLE_SIZE=24`；新增 `CHROME_HOVER_FILES`、`sidebar_files_toggle_hit`、`HitTarget::SidebarFilesToggle`，`chrome_hover_at`/`chrome_drag_at`/`hit_test_in_height` 均纳入双按钮。`app.lx` 点击文件按钮仅在当前为 Git 时切回 Explorer（复用 `git_source_control` toggle 动作），点击 Git 按钮仅在当前为 Explorer 时切入 Source Control，点击当前视图按钮不再反向切换。
- **回归**：`interaction_check::check_git_panels` 断言文件按钮 hover=`CHROME_HOVER_FILES`/命中 `SidebarFilesToggle`、Git 按钮 hover=`CHROME_HOVER_SCM`/命中 `SidebarScmToggle`，并渲染 900×600 帧断言两个图标槽位均有可见图标像素；无头 960×600 快照确认双图标胶囊位置与视觉。

## 78. 2026-12-28 标签页右键菜单能力公共化

- **目标**：把标签页右键菜单的通用能力放进公共标签栏控件 `packages/linc/tab_bar.lx`，但不在公共层内置具体菜单项或业务动作码；菜单项由各业务自行定义。
- **公共层 `tab_bar.lx`**：新增 `TabMenuItem`/`TabMenuRect`/`TabMenuState` 与 `tab_menu_state_new`；几何函数 `tab_menu_row_height`/`tab_menu_height`/`tab_menu_rect`/`tab_menu_contains`/`tab_menu_row_at`；`TabMenuState` 状态机方法 `is_open`/`open_at`/`close_menu`/`update_hover`/`contains_pt`/`action_at`/`move_hover`/`hover_action`；通用浮层渲染 `tab_menu_overlay`（描边、圆角面板、分组横线、悬停底色、禁用降透明与键帽）。`action` 为不透明整数，`TAB_MENU_ACTION_NONE=0` 保留为无动作，业务自定义动作码从 1 开始。
- **业务层 `editor.lx`**：编辑器文件标签的三组菜单项、`tab_menu_items`/`tab_menu_hint`、`TAB_MENU_ACT_*` 动作常量、`tab_menu_relative_path` 与 `tab_menu_execute` 留在编辑器业务；`Editor.tab_menu: TabMenuState` 持有通用状态，`open_tab_menu`/`close_tab_menu`/`tab_menu_*` 薄包装委托公共状态机，不再重复几何与导航逻辑；删除 `tab_menu.lx`。
- **接线**：`view.lx::build_tab_menu` 直接调用 `@tab_bar::tab_menu_overlay(&items, &ed.tab_menu, ...)`；`app.lx`/`keymap.lx` 改用 `ed.tab_menu.open` 字段与公开方法，右键打开/切换、鼠标悬停与点击执行、外部/Esc 关闭、滚轮/IME/按键模态守卫及设置弹窗互斥均保持不变。
- **回归**：`interaction_check::check_tab_context_menu` 原有覆盖全部保持，并新增自定义动作码 101/103 的独立业务菜单回归（状态机/行命中/跳过禁用与分隔/悬停动作透出/关闭复位），验证公共能力不依赖 `Editor` 业务。
- **验证**：`lx check packages/linc` 46 passed、`interaction_check=ok`、改动 `.lx` 的 `lx fmt --check`、`cargo fmt --all --check`。

## 79. 2026-12-28 Git 命令输出 O(n²) 拼接导致高内存修复

- **现象**：Linc 单进程 Activity Monitor 占用 888MB～1.27GB，启动 blame 时峰值可达约 3GB，空闲仍缓慢上涨。
- **根因**：① `git.lx::parse_shell_output` 对 `split("\n")` 后的行逐行 `out = out + "\n" + lines[oi]`，676 行的 `main.lx` blame 输出 8747 行/300KB，累计产生约 2.7GB 中间字符串；`read_and_close_proc` 按 4KB chunk 累加同类。② lx GC 的 keepbuf 把同一函数作用域内的临时缓冲兜到函数返回才弹出，循环中所有中间字符串在 GC 看来都存活，自适应阈值被抬到 3.7GB，之后常驻高水位且空闲帧分配迟迟不触发回收。
- **修复**：`parse_shell_output` 先收集 `body: Vec<str>` 再 `body.join("\n")` 一次分配（尾部换行用切片去掉）；`read_and_close_proc` 改 `chunks: Vec<str>` + `chunks.join("")`。
- **验证**：`check_git_integration` 补 3000 行 `seq` 输出与尾换行裁剪断言，`interaction_check=ok`、`check-quick.sh linc` 全绿；无头启动 `LX_GC_STATS`：`committed 3.08GB→118MB`、`peak 3.08GB→118.6MB`、`threshold 3.68GB→123MB`；真实窗口空闲 footprint 约 99MB（峰值 116MB），无持续增长。踩坑记录见 `docs/pitfalls/linc-git-blame-output-quadratic-memory-v1.md`。

## 80. 2026-12-28 关闭标签卡顿修复：内联 blame 改为后台窗口加载

- **现象**：点击标签页关闭 × 后要卡一会儿标签才消失。
- **根因**：关闭活动标签会切换当前文件，`app.lx` 送帧前无条件调用 `st.ed.ensure_git_blame()`，触发同步 `git blame --line-porcelain` 整文件输出（大文件整文件输出会明显阻塞送帧；输出拼接导致的内存问题另见 §79），送帧被阻塞，因此视觉上标签页迟迟不关闭。
- **修复**：
  - `git.lx`：`GitBlame` 新增 `base_line`（`lines[0]` 对应的 0 基文件行号），`git_blame_line_text` 按 `line - base_line` 索引；新增 `git_blame_range_command`/`git_blame_range`（`git blame -L start,end --line-porcelain`）、`parse_git_blame_shell`。
  - `editor.lx`：新增 `schedule_git_blame`（GUI 非阻塞入口），按光标行取 240 行窗口（前 80 行余量），通过 `async_jobs_submit` 提交到 `GIT_ASYNC_SLOT_BLAME=4` 并带 `git_blame_generation`；`poll_async_jobs` 仅在 generation 匹配且目标路径仍为当前活动文档时应用结果，设置窗口边界；光标移出窗口或切换文档时重新调度；`cancel_async_jobs` 与无活动文档时清理。`refresh_git_blame`（同步路径）同样限定 240 行窗口。
  - `app.lx`：把送帧前的 `st.ed.ensure_git_blame()` 换为 `st.ed.schedule_git_blame()`，关闭/切换标签的提交帧立即送出，blame 就绪后再按需重绘内联标注。
- **回归**：`interaction_check::check_async_blame_on_tab_close` 断言关闭活动标签切到 320 行文件后 `schedule_git_blame` 立即返回且 `!git_blame.available && has_pending_async_jobs()`，轮询完成后加载 241 行窗口并产出内联 blame；光标移至 300 行后重载窗口（`base_line=220`、100 行），关闭全部标签后不残留 blame。
- **验证**：`lx check packages/linc` 48 passed、`interaction_check=ok`、改动 `.lx` 的 `lx fmt --check`、`cargo fmt --all --check`。

## 81. 2026-12-28 终端文本样式对齐 Winc（等宽粗体 + One Dark 调色板）

- **现象**：用户对照 Winc 终端截图红框标出同一 starship 提示符——Linc 终端显示为比例字体、无粗体、字距错位且颜色偏 xterm 默认（`#11a8cd/#d353d3/#cd3131`、底 `#18181c`），与 Winc 的等宽粗体提示符和 One Dark 配色差距明显。
- **lxui painter 样式文本**：`packages/lxui/paint.lx` 的 `PaintCmd` 增加 `weight/italic/mono/spacing`，新增 `painter_draw_text_styled`；回放默认仍走 `draw_text_at`，带样式/等宽/字距时走 `draw_text_styled_at`（单行逐字素、等宽族 `family=2`、粗体 `weight=700` + 合成粗体回退、不叠加 `paint_text_styled` 的 mono +1 字距），`spacing` 逻辑像素按节点 scale 换算。
- **终端自绘 `terminal_paint.lx`**：文本按前景色 + 粗体 + 斜体分 run，`painter_draw_text_styled(... mono=true, spacing=0.4)` 让 12pt 等宽字形 0.6em=7.2pt 补到 7.6pt cell 格线；宽字符单独按首格列定位，隐藏单元断开 run；SGR 下划线/删除线按 cell 逐格 1px 线；调色板改为 Winc/One Dark（底 `#1e2127`、正文 `#abb2bf`，ANSI 0-15 为 `#282c34/#e06c75/#98c379/#e5c07b/#61afef/#c678dd/#56b6c2/#abb2bf` 与亮色档），反显/暗淡/隐藏/256 色/真彩色保持原口径；光标/背景/滚动/选择逻辑不变。
- **回归**：`interaction_check::check_terminal_text_style` 用 `\u{1b}[1;36mliu...` 真实 SGR 提示符断言 One Dark 背景、粗体 cyan/magenta/green、cell 10 下划线与 cell 12 删除线像素；`MMMM` 等宽宽度 ≤33px（4×7.6 cell，排除比例字体宽度）且粗体墨迹像素多于常规。
- **验证**：`lx check packages/lxui packages/linc` 261 passed；`interaction_check=ok`；无头 900×600 真实 zsh+starship 截图确认提示符等宽粗体与 One Dark 配色；`lx fmt --check`、`cargo fmt --all --check` 通过。

## 82. 2026-12-28 统一运行时滚轮事件补回鼠标坐标

- **现象**：所有带滚动条区域（设置弹窗/侧栏/编辑区/Git 日志/终端）滚轮都无法滚动，仅滚动条与悬停高亮闪烁。
- **根因**：`lxui::app_runtime::run_window_loop` 处理 `EVENT_SCROLL` 时只填 `scroll_dx/scroll_dy/scroll_precise/modifiers`，漏填 `mouse_x/mouse_y`（默认 0）；应用层 `linc_on_event` 以 `(0,0)` 调用 `wheel_region_at` 得到 `WHEEL_REGION_NONE`，滚动量无分支消费，但事件仍触发整帧重绘，表现为滚动条闪烁。平台层 `event_mouse_x/y` 已支持 `NSScrollWheel`，热宿主路径也已带坐标，仅普通窗口循环缺失。
- **修复**：`EVENT_SCROLL` 分支补 `he.mouse_x = event_mouse_x(window) as f32`、`he.mouse_y = event_mouse_y(window) as f32`。
- **验证**：真实窗口 + `CGEvent` 复现：修复前侧栏仅悬停高亮不滚动，修复后侧栏列表正常滚动并显示滑块；`lx fmt --check`、`check-quick.sh linc`、文档 `--verify-output` 通过；踩坑见 `docs/pitfalls/lxui-scroll-event-mouse-pos-v1.md`。

## 83. 2026-12-28 侧栏双图标贴右 + 文件切 Git 异步非阻塞

- **图标贴右**：`SIDEBAR_VIEW_X` 98→150、`SCM_TOGGLE_X` 124→176（`SIDEBAR_VIEW_SIZE=24`、间隔 2、外层内边距 2，胶囊 x=148..202，距侧栏岛右缘 x=206 留 4pt）；`check_immersive_chrome` 顶栏空白拖拽采样改到 x=120（旧命中区已变成按钮）。
- **卡顿根因（确认 UI 线程阻塞）**：`editor.lx::git_source_control_action` 原调用 `refresh_git()`，在 UI 线程串行同步 `git_status`、`refresh_git_blame()` 的 `git blame`、`refresh_git_panels()` 内 `git_worktrees`（含 `rev-parse --show-toplevel`）/`git_stashes`/`git_log` 等 6+ 个子进程。
- **异步改造**：
  - `git.lx` 新增 `git_status_command`/`parse_git_status_shell`、`git_worktrees_command`/`parse_git_worktrees_shell`（`__LINC_WT__` 哨兵拼接 toplevel 与 porcelain 列表）、`git_stashes_command`/`parse_git_stashes_shell`、`git_latest_commit_command`/`parse_git_latest_commit_shell`，同步 `git_worktrees` 复用拆出的 `parse_git_worktrees_output`。
  - `editor.lx` 新增 `GIT_ASYNC_SLOT_STATUS=5/WORKTREES=6/STASHES=7/LATEST=8`、`git_scm_loading`/`git_scm_generation`/`git_scm_pending`、`schedule_git_scm_refresh()`（`.git` stat 后并行提交四后台任务并立即返回）、`finish_git_scm_job()`；`poll_async_jobs()` 按 generation 分别落地；`refresh_git_panels()` 去掉 sidebar_git 下的同步 worktrees/stashes/latest，改为调用 `schedule_git_scm_refresh()`；`git_panels_clear()`/`cancel_async_jobs()` 取消新 slot 并复位状态。
  - `git_source_control_action()` 不再调用 `refresh_git()` 或同步 blame，仅设状态 + `schedule_git_scm_refresh()`；`view.lx::build_scm_nodes` 在 `git_scm_loading` 且更改列表为空时显示“加载中…”。
- **回归**：`interaction_check::check_git_panels` 断言切换立即 `git_scm_loading && has_pending_async_jobs()`（不再同步阻塞）；`pump_editor_async` 后断言 `git_worktrees[0].is_current`、储藏 1 条、最近提交 `feat: add b`、分支 `feat/panel`；无头快照确认双图标贴右视觉。踩坑见 `docs/pitfalls/linc-scm-toggle-async-v1.md`。

## 84. 2026-12-28 拖选文本低 FPS 修复：选区节点结构稳定化 + 多脏矩形重绘

- **现象**：拖动选择 `packages/linc/main.lx` 多行文本时右上角 HUD 仅约 17 FPS。
- **根因**：① `view.lx::build_shell_with_chrome` 的 `sel_bg_nodes` 仅按选中行 push、选区容器按需出现、当前行淡底色在选区激活时移除，拖选跨行导致 paint 列表节点增删、后续行全部下标错位被 damage 判脏；② `lxui::damage::render_frame` 把所有变化合并为单一 `dirty` 包围盒，选区行背景与底部状态栏文本分处上下两端时，包围盒几乎覆盖整窗。实测事件帧 37–44ms 尖刺（常规 8ms）。
- **修复**：`view.lx` 每个可见行固定占一个选区背景节点（未选中用零尺寸透明 `boxed`），选区容器始终存在，当前行淡底色在选区激活时改为透明占位；`damage.lx` 将脏区改为 `Vec<Rect>` 合并相交/相邻块并逐块裁剪清底重绘，不再对整窗包围盒重绘。
- **回归与验证**：`stage8_window_e2e` 校验两处远离控件同时改色时两处像素都更新且中间保持背景；`interaction_check::check_damage_redraw` 校验跨 10 行拖选增量帧 `damaged` 有界且缓存位图与全新渲染逐字节一致。真实窗口 CGEvent 拖选复测：常规帧 8ms、跨行 14–23ms，拖动中 HUD 约 48 FPS。踩坑见 `docs/pitfalls/linc-selection-fps-damage-v1.md`。

## 85. 2026-12-28 终端统一背景与滚动修复

- **现象**：终端岛标签栏/内边距沿用主编辑岛底色，正文画布是 One Dark `#1e2127`，整块终端看起来两截；右侧/底部出现滚动条但拖不动，滚轮也滚不动。
- **根因**：① `build_shell` 终端岛 `<boxed>` 用 `island_color`，而 `terminal_paint_callback` 只填充画布区域 `#1e2127`；② `build_terminal_panel` 用 lxui `<scroll>` 包 canvas，`paint_scrollbars` 无条件画假滑块、不接 Linc 指针事件，也不绑 `Terminal.scroll_offset`；③ `app.lx` 滚轮把 `raw_dy` 再取负（`-raw_dy`），而平台 `scroll_dy` 正数向上、终端 `scroll_offset` 增大=向历史滚，导致向上滚得到负偏移被 clamp 到 0。
- **改动**：`terminal_paint_bg_color()` 作为唯一终端底色供岛 `<boxed>` 与画布共用；移除 `<scroll>` 改普通裁剪容器，新增 `terminal_scrollbar_geom`（`content = scrollback+rows`、`viewport = rows`、`offset = max_scroll - scroll_offset`，复用 `make_scrollbar_geom`）、`terminal_scrollbar_hit`、`terminal_scroll_region_hit` 与 `SCROLL_HOVER_TERMINAL=7`；`app.lx` 鼠标按下命中轨道/滑块进入 `scroll_drag_mode=7`，拖动经 `scrollbar_offset_for_y` 映射到 `terminal_panel_set_scroll`；`scroll.lx::terminal_wheel_lines` 修正方向。外观沿用编辑区滚动条（`SCROLLBAR_W`/`SCROLLBAR_HOVER_W`/`border_strong` 提亮，hover 才显示，无 scrollback 不画）。
- **回归**：`interaction_check::check_terminal_scroll`（无历史无滑块、正文悬停返回 7、轨道/滑块命中、滚轮符号与 offset 变化、渲染像素差异、拖顶/底映射与 offset），以及 `check_terminal_island`/`check_terminal_text_style` 断言标签栏与底部留白均为 `#1e2127`；踩坑记录 `docs/pitfalls/linc-terminal-scroll-v1.md`。
- **验证**：`lx check packages/linc` 46 passed；`interaction_check=ok`；`model_check=ok`；无头 900×600 真实 zsh+starship 截图确认整岛统一底色且无假滚动条。

## 86. 2026-12-28 终端公共底色、滚动条显示与提示符延迟修复

- **背景统一**：`theme.lx::panel_background(theme)`（`theme.surface.mix(&theme.foreground, 0.03)`）作为所有面板统一底色；`view.lx` 删除私有 `island_background`，编辑器岛/侧栏/Git 日志岛/终端岛/Quick Open/LSP/设置卡片共用；`terminal_paint.lx::terminal_paint_sync(term, bg)` 接收该色并用于默认格背景、反显前景与画布填充，终端与编辑区空白处以同一底色渲染。
- **滚动条不显示根因**：`editor.lx::set_scroll_hover` clamp 仍为 6，而 `SCROLL_HOVER_TERMINAL=7`；终端 hover/滚轮设置区域被夹成 6，`build_shell` 的滚动条条件不成立。修复 clamp 到 7，悬停/滚轮即可显示滑块，点击轨道/拖动仍走 `scroll_drag_mode=7`。
- **提示符延迟根因**：终端 `terminal_panel_pump` 放在 `tick_services`，只在 `WATCH_INTERVAL_MS=500` 文件监视分支调用；命令输出结束后到达的 starship 提示符要等下一次 500ms tick。拆出 `tick_terminal_pumps` 在 `linc_on_tick` 每帧（15ms 节拍）非阻塞排空所有终端，后台标签同样持续排空；文件/插件服务仍保持 500ms。
- **回归**：`interaction_check::check_terminal_scroll` 断言 `set_scroll_hover(7)` 生效且悬停前后滑块像素变化；`check_terminal_text_style`/`check_terminal_island` 断言终端正文/标签栏/底部留白与编辑区空白均为 `panel_background(theme)`；踩坑记录 `docs/pitfalls/linc-terminal-prompt-bg-v1.md`。无头 900x600 截图采样编辑区与终端标签栏/正文均为 `(37,37,41)`。

## 87. 2026-12-29 Linc 状态栏设置按钮与设置弹窗外貌页（字体可交互）

- **状态栏入口**：参照 Winc 状态栏最右顺序，在终端图标右侧新增 `gear` 设置按钮（22×22、gap 6、悬停前景 8% 圆角底）；`view/chrome/status.lx` 新增 `STATUS_SETTINGS_SIZE`、`STATUS_HOVER_SETTINGS=3`、`status_settings_hit`，终端/Git 图标命中与渲染整体左移；`hit_test.lx` 新增 `HitTarget::StatusSettings`，点击调 `dispatch_action("settings")` 打开设置。
- **设置导航**：`settings.lx` 新增页面常量与几何 `SETTINGS_PAGE_APPEARANCE(默认)/SETTINGS_PAGE_KEYS`、`settings_nav_item_rect/at`、`settings_page_title/icon`、分页内容高度/最大滚动/钳制；`view/panels/settings.lx` 导航改为「外观（sliders）/快捷键（keyboard）」两页，标题栏显示当前页，切页重置滚动与浮层状态；快捷键页编辑/方案/搜索/还原见 §88。
- **外观页布局（照搬 Winc Appearance）**：六组固定几何总高 1450：主题（颜色模式分段占位 + 导入 VS Code 配色主题…）、浅色主题（4×2 主题网格占位 + 新建主题）、深色主题（4×2 网格占位 + 新建主题）、字体（字体族/字号/字重三行，可交互）、界面（缩放/状态栏/动态效果/平滑滚动/鼠标滚轮速度，占位）、背景（图片/显示方式/不透明度，占位）；卡片 800×560、导航 200、标题栏 52、内容无顶 padding、字体字段宽 168 高 28、步进器 28+36+28、Choice 150×28、Switch 32×18、分段 168×28、网格 4 列 gap14 缩略图 0.625 比例 + 24 名称条。
- **字体修改**：字体族下拉 5 项（系统默认 SF Pro、Helvetica Neue、Menlo、冬青黑体/黑体）、字号 10..16（默认 13，按 `size/13` 缩放 UI 文本）、字重 100..900 步进 100（默认 400）；`textfont.lx::apply_ui_font_settings` 动态加载并校验候选字体后原地重注册 `FAMILY_UI` ASCII 字形；Linc 视图 UI 文本经 `ui_text_size` 缩放（widgets/tab_bar/palette/preview/settings），编辑区正文/行号保持固定字号；字体菜单浮层绘制在卡片最上层并支持鼠标/键盘选择。其余项占位不可交互。
- **回归**：`interaction_check::check_settings_dialog` 覆盖导航/字体控件命中、字号/字重/字体族修改与恢复、字体菜单命中与像素差异、切页渲染差异；状态栏几何/悬停/图标像素断言同步更新；`lx check packages/linc` 73 passed、`interaction_check=ok`、`model_check=ok`。


## 88. 2026-12-29 设置弹窗快捷键页完善：键位方案、搜索、行内编辑与还原（参照 Winc）

- **需求**：在首版只读快捷键页基础上参照 Winc 截图补齐：顶部键位方案下拉（内置多套方案）、右上按功能名称或快捷键搜索、每行编辑快捷键（录制/改绑/解绑）与还原按钮。
- **键位方案**：`keys.lx` 新增 `scheme_ids()`（`linc`/`vscode`/`intellij`）、`normalize_scheme_id`（大小写不敏感别名）、`scheme_title`（Linc 默认 / VS Code / IntelliJ IDEA）、`scheme_keymap`（linc 默认；vscode/intellij 在默认表上用 `apply_keymap_overrides` 应用内置覆盖表；未知方案报错）。`config.lx::Config` 新增 `keymap_scheme`（默认 `linc`），`apply_config` 以方案默认键位 + 配置 `keymap` 覆盖构建 `Keymap` 并记录 `keymap_scheme`/`keymap_overrides`；`save_keymap_config` 保留工作区配置其它字段，删旧 `keymap`/`keymap_scheme` 后写回两个字段。
- **页内整合**：沿用 §87 的两页导航与外观页，默认打开外观页；切到快捷键页后标题栏右侧显示固定搜索框，方案卡占列表顶部流式高度 `SETTINGS_SCHEME_H=62`（内容高度/滚动上限由 `settings_keys_content_height`/`settings_keys_max_scroll_for`/`settings_keys_clamp_scroll_for` 按过滤结果计算），外观页的 `settings_content_height_for`/`settings_max_scroll_for`/`settings_clamp_scroll_for` 保持原语义。
- **搜索**：`settings_action_matches` 按中文标题、action id、当前键位标签、`cmd` 别名与符号键帽匹配，`filtered_shortcut_groups` 返回过滤后的分组；空结果显示「没有匹配的快捷键」；`Cmd+F` 聚焦搜索、Esc 逐层清空/失焦，搜索词变更后滚动钳制到新上限。
- **编辑/还原**：每行右侧「编辑」按钮进入录制态（整行高亮、显示「按下快捷键…」）：Esc 取消，Backspace/Delete 解绑（键位 `none`），带修饰键的字符键经 `chord_from_shortcut`→`chord_text` 提交改绑；无修饰键按键保持录制并提示需带修饰键；提交走 `apply_keymap_overrides` 校验重复与未知 action，冲突/无效键位保留原键位并在弹窗内提示（`settings_notice`）。行级还原（`rotate_ccw` 图标）调用 `settings_reset_action` 仅把该 action 恢复当前方案默认，并从覆盖表删除该 action；切换方案清空手动覆盖并按目标方案重建键位。改绑/解绑/还原/切方案成功即经 `settings_persist_keymap` 写回 `config_file`（`Editor::new`/`main.lx` 的 `--config` 指定该路径）。
- **布局与命中**：`view/panels/settings.lx` 新增方案卡、方案下拉浮层（仅完整落在列表视口内时绘制，当前项高亮并标「当前」）、搜索框、行右侧控件组（编辑 34 / 还原 24 / 键帽，间距 6）；`view/hit_target.lx` 新增 `SettingsSearch`/`SettingsScheme`/`SettingsSchemeOption(str)`/`SettingsEdit(str)`/`SettingsReset(str)`，`hit_test.lx` 命中优先级为 close > search > 下拉选项 > 方案卡 > scrollbar > 行控件 > panel > scrim（search/scheme/行控件仅在快捷键页生效）；`settings_row_probe` 与渲染共用同一套键位标签宽度与控件几何，保证命中与绘制一致。
- **回归**：`interaction_check::check_settings_dialog`（在 §87 外观页回归之后追加）覆盖方案列表/切换持久化、搜索过滤/空态/滚动钳制、搜索框几何命中、编辑/还原行探测命中、录制态提示/冲突拒绝/解绑/Esc/还原/切方案清空覆盖、配置文件写回、下拉菜单/搜索/空态渲染像素回归；`linc.rs::linc_keymap_config_and_validation` 新增 `vscode` 方案成功配置与未知方案报错用例。

## 89. 2026-12-29 WebStorm 风格全局顶栏：项目名与分支名常驻切换

- **双层顶栏几何**：新增 `GLOBAL_BAR_H=36`、`GLOBAL_BAR_CENTER_Y=18`；第二层沉浸式顶栏与两座岛整体下移 36pt（`CHROME_H=72`、`ISLAND_TOP=42`、`CHROME_EVENT_H=74`、`TABS_TOP=46`、`chrome_center_y()=60`），原控件相对关系不变。系统交通灯由 `center_traffic_lights_at(TRAFFIC_LIGHT_X, global_bar_traffic_light_y())` 定位到全局栏中心 y=18；侧栏折叠动画 `build_anim_top_root` 叠加 `build_global_bar` 避免擦除全局栏。
- **项目/分支胶囊**：新建 `@view::chrome::global_bar`，在 x=72 起依次绘制项目胶囊（folder 图标 + 项目短名 + chevron）与分支胶囊（git_branch 图标 + 当前分支名/「无 Git」+ chevron），宽度按文本自适应并截断（项目上限 220pt、分支上限 320pt，最小 56pt）；`global_bar_chip_rects`/`global_bar_chip_hit` 统一渲染、命中与拖拽排除，`HitTarget::GlobalProject`/`GlobalBranch` 接入事件循环。
- **下拉菜单与交互**：复用 `@tab_bar::TabMenuState` 与 `tab_menu_overlay`；项目菜单为最近工作区 + 分隔线 + 「打开文件夹…」，分支菜单为本地分支列表（当前分支打勾选禁用）+ 分隔线 + 「新建分支…」/「Git 日志」/「刷新分支」。菜单锚点对齐胶囊左缘与全局栏底边 y=36；`app.lx` 与 `keymap.lx` 接入模态滚轮/IME/按键/剪贴板拦截及 Esc/↑↓/Enter 导航。
- **异步与项目切换**：`lxpf` 新增 `folder_dialog_open`（macOS `NSOpenPanel` 仅选目录）与 `proc_current_exe`（`_NSGetExecutablePath` / `/proc/self/exe`）；`@recent` 在 `<data_dir>/recent_workspaces.json` 维护最近 8 个工作区，启动时 touch 当前根；`git.lx` 新增 `git_checkout_command`/`git_checkout_new_command`/`parse_git_checkout_shell`，`editor.lx` 用 `GIT_TASK_GLOBAL_BRANCHES`/`GIT_TASK_GLOBAL_CHECKOUT` 的 `lxui::task` 异步刷新/切换，新建分支复用 `PALETTE_NEW_BRANCH` 输入浮层；项目切换以 `proc_spawn_argv` 启动新窗口，避免重建当前进程 watcher/LSP/终端状态。
- **回归**：`interaction_check::check_global_bar` 覆盖双层几何、胶囊命中/像素、菜单项与键盘导航、真实 Git 仓库异步分支刷新/checkout、新建分支浮层；旧用例中依赖单顶栏坐标/窗口底色采样/可见行数的断言同步更新。验证：`interaction_check=ok`、`lx fmt --check` 干净、1200×760 无头快照 `/tmp/linc-global-bar.png` 复核。

## 90. 2026-12-29 编辑区行号两档配色与行高对齐 Winc

- **需求**：参考 Winc 编辑器截图：① 行号默认是灰色的；② 仅当前行行号显示为白色；③ 编辑区行高与行间距对齐 Winc，解决当前内容过于紧凑的问题。
- **Winc 口径**：`winc-theme` 的 `CODE_FONT=12`、`LINE_HEIGHT_RATIO=20/13`、`line_height=round(size*ratio).max(8)`，默认 12px 代码字对应 18px 行高；`gutter_text` 为普通行暗灰、`gutter_text_current` 为当前光标行更亮一档（Winc 夜航 `0x4E5562` / `0xA9B0BC`），`gutter.rs::draw_number` 仅在 `line == caret_line`（及多光标行）使用亮色。
- **行高与行距**：`view/layout.lx::LINE_HEIGHT` 15.6→20.0（Linc 代码字号为 13，按 Winc 比例 `20/13` 取 20px；保留现有 13px 字体与 7.8px 字格，不改水平布局）；`view/editor.lx` 的正文行、行号行 `<rich-spans>` 统一 `.line_height(LINE_HEIGHT)`，保证行节点高度与 `LINE_HEIGHT` 一致；`view/editor/fold.lx::FOLD_ICON_TOP_PAD` 0.8→3.0；插入符垂直位置改为 `(LINE_HEIGHT - CARET_HEIGHT)*0.5`，在 20px 行盒内居中。
- **字形垂直居中**：`packages/lxui/paint.lx::paint_rich_text` 在定制行高 `lh > fs*1.2` 时计算 `glyph_dy=(lh - fs*1.2)*0.5`，字形/删除线/下划线/省略号按 `gy = y + glyph_dy` 绘制，背景胶囊仍占满行盒；默认行高下 `glyph_dy=0`，其他文本不受影响。这样 20px 行高下文字上下留白均匀，而不是顶在行盒上缘。
- **行号两档配色**：`theme.lx` 新增 `gutter_text_color(name)` 与 `gutter_text_current_color(name)`——暗色普通行 `#5c6070`（Winc 夜航蓝灰基调）、当前行 `#ffffff`；亮色普通行 `#a6a9b3`、当前行 `#18181b`；高对比度普通行 `#9ca3af`、当前行 `#ffffff`。`view/editor.lx` 行号 span 按 `li == cursor_line` 选择亮/暗两档，避免整列行号与正文抢亮度。
- **回归**：`interaction_check` 新增 `check_gutter_line_number_colors` 像素回归（暗色首行当前行号亮度 >200、第二行普通行号 <140、差值 >80），`check_theme_config` 断言三主题两档色值与明暗关系；随行高调整同步更新测试口径：插入符居中按 `LINE_HEIGHT*0.5`、亚行滚动测试步长改为 `LINE_HEIGHT + 8.4`、可见行数 270 高 10→7 / 200 高 5→4、滚动条测试 max_scroll 改为按 `line_count - viewport_lines` 动态计算、`check_mono_stem_pixels` 2x 采样窗口下移到居中字形行带；`check_global_bar` 重建 `recent_workspaces` 为空后只保留当前根，避免本机持久化历史影响项目菜单项数（新编译器下暴露的既有测试隔离问题）。验证：`lx check --no-cache packages/linc` 75 passed、`lx check --no-cache packages/lxui`、`interaction_check=ok`、`lx fmt --check`；无头 960×600 截图 `/tmp/linc_gutter_new.png` 人工复核。

## 91. 2026-12-29 全局顶栏项目名相对根显示修复

- **问题**：真实入口 `main.lx` 默认 `root="."`（未传路径/仅打开文件时），全局顶栏项目胶囊用 `short_name(ed.workspace.root)` 得到 `"."`；状态栏 `breadcrumb` 因先解析绝对根而显示正常。
- **修复**：`workspace.lx` 新增 `workspace_root_abs(root)`（非绝对路径按 `PWD` 拼成绝对后 `clean`）与 `workspace_root_name(root)`（取末级目录名，空名回退 `/`），`breadcrumb` 复用 `workspace_root_abs`；`view/chrome/global_bar.lx::global_bar_project_text` 改用 `workspace_root_name`，远程工作区仍优先远端根。相对根 `"."`、尾部斜杠与 `/` 都得到正确项目名。
- **回归**：`interaction_check::check_global_bar` 断言 `Editor::new(".")` 的项目名长度 >1 且不为 `"."`、`workspace_root_name("/") == "/"`；项目菜单测试先清空从真实数据目录加载的最近工作区列表，避免条数影响键盘定位断言。

## 92. 2026-12-29 内联 blame 点击/拖动分离

- **问题**：内联 blame 文本位于当前行行尾虚拟空白处；原 `app.lx` 在鼠标按下命中 `HitTarget::InlineBlame` 时立即调用 `open_git_log_for_hash`，用户从该区域拖动想选代码时会误打开 Git 日志面板。
- **手势判定**：`view/editor/input.lx` 新增 `INLINE_BLAME_CLICK_SLOP=3.0f32` 与 `inline_blame_gesture_is_click(down_x, down_y, x, y)`（横纵位移均不超过阈值才判定为点击）。
- **鼠标按下**：`HitTarget::InlineBlame` 按下时不再立即打开日志：记录 `LincState.inline_blame_press`、按下坐标与 `inline_blame_press_hash = current_inline_blame_hash()`，并调用 `editor_pos_at_in` 得到行尾位置（内联 blame 落在行尾虚拟空白映射到行尾列）后 `click_at` 落光标、`dragging=true`，使后续拖动沿用正常选区扩展。
- **拖动**：`MOUSE_DRAG` 命中待点击态时，若 `!inline_blame_gesture_is_click` 或 `extend_selection_to` 返回选区变化，则清除待点击态并继续按普通拖拽选区绘制，不打开日志。
- **抬起**：`MOUSE_UP` 仅在待点击态仍存在、抬起位移仍在阈值内且按下时记录到非空提交 hash 时，调用 `open_git_log_for_hash(hash)`（清空待点击态并设 `editor_focused=false`），由既有异步列表加载流程把 `git_log_pending_open_hash` / `git_log_selected` 定位到对应提交；未提交行的内联 blame 点击不打开面板，拖动仍可正常选代码。
- **回归**：`interaction_check::check_git_panels` 追加阈值边界断言（3.0 内为点击、3.5 外为拖动）、`editor_pos_at_in` 行尾锚点列位置、从内联 blame 向左扩展选区得到预期文本、`open_git_log_for_hash` 后的待打开/选中 hash 与列表加载，以及恢复光标后原有悬停提示回归；同步 README 对应描述。验证：`interaction_check=ok`、`lx check --no-cache packages/linc` 75 passed、`lx fmt --check` 干净。

## 93. 2026-12-29 下拉菜单限高与滚动

- **问题**：全局顶栏分支菜单等长列表直接按内容总高展开，窗口较矮时面板超出窗口底边、后面的项不可见（截图中 53 个分支被截断）。
- **几何限高**：`tab_bar.lx::tab_menu_rect` 保留“下方够用则向下、下方不足且上方够用则上翻”的旧行为；当上下空间都小于菜单总高时，选空间较大一侧并将 `h` 限制为可用高度（`window_h - anchor_y - 4` 或 `anchor_y - 4`），并保证贴边不超出窗口。
- **滚动状态与命中**：`TabMenuState` 新增 `scroll: f32`（打开/关闭重置为 0）；`tab_menu_max_scroll(items, panel_h)` 给出最大滚动距离；`tab_menu_clamped_scroll`/`tab_menu_effective_scroll` 按窗口与锚点限制偏移；`TabMenuState.scroll_by` 处理滚轮像素增量并钳制；`move_hover` 增加窗口宽高参数，选中新行后 `ensure_hover_visible` 自动滚动到可视区；`tab_menu_row_at_scrolled` 将面板内 y 坐标加上滚动偏移再按行高反查（`action_at`/`update_hover` 共用），原 `tab_menu_row_at` 保持 scroll=0 兼容测试。
- **渲染**：`tab_menu_overlay` 将面板改为固定尺寸圆角裁剪容器，内部 `left/top=PAD` 的裁剪区承载 `top=-scroll` 的滚动内容列，保持原左右 6pt 内边距；超出时在右侧内边距区域绘制 3px 细滚动条（thumb 高度按可视/内容比例，位置按 scroll/max_scroll）。原行布局、圆角、悬停底色、禁用降透明与键帽保持不变。
- **输入接线**：`app.lx` 的 `EVENT_SCROLL` 菜单模态分支中，指针在菜单面板内时用 `wheel_scroll_px(raw_dy, precise, TAB_MENU_ROW_H, alt)` 滚动对应菜单并刷新 hover（`tab_menu_scroll_by`/`global_menu_scroll_by` 包装）；指针在面板外仍吞掉滚轮不穿透下方编辑区。`keymap.lx` 的 ↑↓ 复用 `tab_menu_move`/`global_menu_move`，自动滚动由菜单状态机负责。`Editor` 新增 `window_w`/`window_h`（默认 1200×800），在 `app.lx` 每次渲染、resize 事件与 `main.lx` 无头脚本/快照初始化时同步，供键盘自动滚动计算限高。
- **回归**：`check_tab_context_menu` 新增 40 项菜单在 900×300 下的 `tab_menu_rect` 限高、`tab_menu_max_scroll`、`scroll_by` 钳制、滚动后 `action_at`/`update_hover` 按偏移命中、键盘 20 次下移自动滚动到第 19 项且命中动作正确、关闭重置滚动；`check_global_bar` 在真实 Git 仓库临时追加 30 个分支、窗口设为 900×320，验证分支菜单限高在 `GLOBAL_BAR_H` 起的面板内、滚轮到底后「刷新分支」可命中、键盘从顶部到「刷新分支」自动滚动且可命中。

## 94. 2026-12-29 右上角运行/设置按钮与 FPS HUD 悬停透明（参照 WebStorm）

- **需求**：参考 WebStorm 把设置按钮提到窗口右上角；FPS 悬浮 HUD 支持鼠标穿透且 hover 时自动透明；设置按钮左侧增加运行按钮，仅当前选中的文件支持运行时显示（暂定 `.sh`、`.js`）。
- **布局常量与几何**（`view/layout.lx`）：新增 `TOP_ACTION_SIZE=24`/`TOP_ACTION_MARGIN=10`/`TOP_ACTION_GAP=6`/`TOP_ACTION_TOP=6`/`HUD_HOVER_OPACITY=0.18`，以及 `top_settings_left`/`top_run_left`/`top_settings_hit`/`top_run_hit`/`top_run_visible`/`top_hud_right`/`hud_hover_opacity`/`hud_pill_w`/`hud_hover_hit`；右上角按钮在全局顶栏 y=6..30，设置按钮左缘 `width-34`，运行按钮左缘 `width-64`；HUD 右偏移让开按钮组，基础 40（仅设置），有运行按钮时 70。
- **全局顶栏渲染与命中**：`view/chrome/global_bar.lx` 新增 `build_global_bar_window(ed, theme, width, x_shift, win_w)`（原 `build_global_bar` 作为 `win_w=width` 包装），渲染设置 `gear` 与运行 `play` 按钮（悬停底色/前景色变化，运行按钮 `theme.success`）；`view/chrome/controls.lx` 新增 `CHROME_HOVER_RUN=7`/`CHROME_HOVER_SETTINGS=8` 与 `chrome_hover_at_window`，`chrome_drag_at` 排除右上角按钮；`view/chrome/status.lx` 移除设置按钮及其常量/命中/悬停；`view/hit_target.lx` 用 `TopRun`/`TopSettings` 替换 `StatusSettings`，`hit_test_in_height` 顶栏分支优先命中右上角按钮；`app.lx` 按下分派 `TopSettings` → `dispatch_action("settings")`、`TopRun` → `dispatch_action("run_file")`。
- **运行文件**：`editor.lx` 新增 `run_kind_for_path`（仅 `.sh`/`.js`，大小写不敏感）、`Editor.active_run_kind` 与 `run_file_action`：未保存脏文件先 `save_active`，按类型构造 `["/bin/sh", path]` 或 `["node", path]`，复用 `terminal_fresh_slot` + `terminal_panel_spawn_argv` 在终端岛新槽启动，标签标题设为文件 basename，隐藏 Git 日志并激活终端；`dispatch_action` 新增 `run_file`。其它文件不显示运行按钮、命中返回 false。
- **HUD 透明与穿透**：`Editor` 新增 `hud_hover`/`hud_text` 与 `set_hud_hover`，`app.lx` 渲染前同步 `hud_text = hud_label(hud)`，鼠标移动调用 `hud_hover_hit` 更新悬停态；`view.lx::build_shell_hud` 与 `view/sidebar/anim.lx::build_anim_top_root` 用 `hud_style(theme).absolute().right(top_hud_right(ed)).top(HUD_TOP).opacity(hud_hover_opacity(ed))` 传入 `<hud style=...>`，悬停时透明度 0.18；HUD 仍然 `ignores_pointer` 且不进入任何 `hit_test*` 路径，鼠标可穿透并点击下方内容，也不遮挡右上角按钮。侧栏动画快速帧同步用 `build_global_bar_window` + `top_hud_right` 在 backing 坐标系定位并重绘状态栏（已无设置按钮）。
- **回归**：`interaction_check` 更新 `check_terminal_island`/`check_git_log_status_button` 的状态栏命中与像素断言（终端为最右、清空设置入口），新增 `check_top_actions_and_hud_hover`（`.sh`/`.js` 运行类型判定、按钮几何/命中/悬停、运行按钮显隐、HUD 悬停命中与透明度切换渲染像素、HUD 与设置按钮互不覆盖、`run_file` 终端标签标题）；`check_hud_overlay` 改为 HUD 让开设置按钮后的采样窗口。验证：`lx check packages/linc` 75 passed、`interaction_check=ok`、`lx fmt --check`。

## 95. 2026-12-29 FPS HUD 全局悬浮与拖动（取代 hover 透明）

- **需求变化**：上一版 HUD 鼠标 hover 变透明且点击穿透；用户希望改为全局悬浮、可拖到应用内任意位置，挡到内容时手动移开即可，不再做 hover 透明。
- **位置与命中原语**（`view/layout.lx`）：移除 `HUD_HOVER_OPACITY`/`hud_hover_opacity`/`hud_hover_hit`；新增 `hud_clamp_x`/`hud_clamp_y`（把完整胶囊夹在窗口内）、`hud_screen_x`（未拖动默认 `width - top_hud_right - hud_pill_w`，拖动后取 `ed.hud_x` 夹取）、`hud_screen_y`（默认 `HUD_TOP`，拖动后取 `ed.hud_y` 夹取）、`hud_hit_at(ed, x, y, width, height)`（胶囊矩形命中，胶囊外不命中）。
- **状态与渲染**：`Editor` 去掉 `hud_hover`/`set_hud_hover`，新增 `hud_custom_pos`/`hud_x`/`hud_y` 与 `set_hud_position(x, y)`（首次设置后永久脱离默认右上位置，重复同值幂等）；`view.lx::build_shell_hud` 用 `hud_style(theme).absolute().left(hud_screen_x).top(hud_screen_y)`，不透明度不再变化；`view/sidebar/anim.lx::build_anim_top_root` 按 `left = oq + hud_screen_x(ed, win_w)`、`top = hud_screen_y(ed, win_h)` 在 backing 坐标重绘；`sidebar_anim_fast_eligible` 当自定义 HUD 超出顶栏快速重绘区（`hud_y + HUD_HEIGHT > CHROME_EVENT_H`）时返回 false，走完整帧保证任意位置都正确显示。
- **拖动事件**（`app.lx`）：`LincState` 新增 `hud_dragging`/`hud_drag_dx`/`hud_drag_dy`；事件入口预计算 `hud_pointer_capture = st.hud_dragging || (MOUSE_DOWN && hud_hit_at(...))`，并在 global_menu/settings/tab_menu 等模态分支之前处理——左键 MOUSE_DOWN 记录抓取偏移，MOUSE_DRAG 计算 `clamp(mx - grab_dx)`/`clamp(my - grab_dy)` 调 `ed.set_hud_position` 并重绘，MOUSE_UP 或窗口失焦结束拖动；模态弹窗/菜单打开时 HUD 仍可拖动（全局最上层）；胶囊外区域不进入捕获分支，照常穿透；鼠标移动不再更新 HUD hover 状态。
- **回归与验证**：`interaction_check::check_top_actions_and_hud_hover` 改为验证默认右上避让运行/设置、`hud_hit_at` 胶囊命中与外部不命中、`set_hud_position` 拖到中部/越界夹取/负坐标夹取、中部渲染仅在 HUD 新矩形内产生像素差异且原右上按钮区域与无 HUD 帧一致；`lx check packages/linc` 75 passed、`interaction_check=ok`、`lx fmt --check`、文档校验通过。
- **修复（2026-12-29）顶部拖动误拖窗口**：沉浸式标题栏（`NSFullSizeContentView`）下 macOS 仍把内容区顶部当原生标题栏热区，在默认右上 HUD 上拖动时系统同时拖走整个窗口（应用自身收到的 HUD 拖动事件坐标也因窗口跟随而原地不动，表现为 HUD 不跟手）。`lxpf` 新增 `window_set_movable(window, movable)` / `window_set_movable_current(movable)`（切换 `NSWindow.setMovable:`，始终关闭 `movableByWindowBackground`）；Linc 启动时调用 `window_set_movable_current(0)` 关闭原生标题栏拖动，顶部交互统一由 Linc 分派——HUD 拖动只移动 HUD，空白顶栏仍通过 `window_begin_drag`（`performWindowDragWithEvent:`）拖动窗口；其他未关闭该开关的 lxpf 应用（如 gallery_demo）保持原生标题栏拖动行为不变。

## 96. 2026-12-29 岛间隙支持拖动调整面板尺寸

- **目标**：Linc 三块独立岛（左侧栏、主编辑区、底部终端/Git 日志）之间的 `ISLAND_GAP=6pt` 间隙全部可拖拽调整尺寸，参照 Winc 的分栏拖拽手感。
- **尺寸状态**：`Editor` 新增 `sidebar_width`（默认 200）、`terminal_panel_h`（默认 200）、`git_log_panel_h`（默认 0=沿用 40% 窗口自动高度）与瞬态 `island_resize_active`；`view/layout.lx` 改为动态几何访问器 `sidebar_width(ed)`/`terminal_panel_height(ed)`/`terminal_top_for(ed,height)`/`terminal_island_body_height_for(ed)`，原固定常量保留作默认值与旧测试兼容。
- **命中与拖拽**：`view/layout.lx::island_gap_kind(ed,x,y,width,height)` 只在间隙矩形内返回类型：1=侧栏/主编辑区竖直间隙（水平拖动改侧栏宽）、2=主编辑区/终端水平间隙（竖直拖动改终端高）、3=主编辑区/Git 日志水平间隙（竖直拖动改日志高）；侧栏折叠/过渡期间不命中，顶栏事件区不侵入。`HitTarget` 新增 `IslandResize(i32)`，`hit_test_in_height` 在侧栏/编辑区命中前返回；`app.lx` 左键在间隙按下时（设置/命令面板/菜单未打开）记录起点与起始尺寸并进入拖拽态，`MOUSE_DRAG` 调用 `resize_island_from_drag` 更新尺寸并同步 `set_viewport_lines`、侧栏滚动上限与 `sync_terminal_island`（PTY 行列与终端画布尺寸跟随），`MOUSE_UP` 清除拖拽态。
- **尺寸约束**：`clamp_sidebar_width` 钳制侧栏 140..480 且给主编辑区至少保留 260；`clamp_terminal_panel_height` 与 `clamp_git_log_panel_height` 下限 120、给上方主编辑区至少保留 180；`EVENT_RESIZE` 重新钳制三处尺寸。
- **渲染联动**：`shell.lx` 的侧栏占位/岛宽、主编辑岛高度、终端岛高度与位置改读动态尺寸；`scroll.lx` 侧栏/终端滚动条几何、`chrome/tabs.lx` 标签栏起点与终端标签栏 y、`sidebar/anim.lx` 动画缓存底图宽度与签名、`sidebar/rows.lx` 侧栏行命中均同步动态宽度/高度。拖拽期间壳布局的 170ms 高度过渡换为 `0ms`，避免拖动延迟；打开/关闭 Git 日志时的原有过渡不变。
- **回归**：`interaction_check::check_island_gap_resize` 断言三类间隙命中与边界（岛内/顶栏/隐藏侧栏/终端岛内不命中）、侧栏 200→260 与 140/480 双向钳制、终端 200→260 与上下限钳制、Git 日志 40 增量与下限钳制、主编辑区高度/终端文本区高度联动，以及拖拽态壳布局渲染；验证 `interaction_check=ok`、`lx check packages/linc` 75 passed、`lx fmt --check` 干净。

## 97. 2026-12-29 全局顶栏分支菜单：搜索框、操作项与分组（参照 WebStorm）

- **需求与布局**：分支下拉菜单参考 WebStorm/JetBrains Branches 重构：顶部搜索框（右侧按钮暂不做，打开菜单即自动聚焦、实时过滤分支）；非搜索态下方依次为「更新项目」「提交…」「推送…」「新建分支…」四个操作项，横线分隔后为「最近」「本地」「远程」「标签」四个分组（最近/本地默认展开、远程/标签默认折叠）；搜索态隐藏操作区，仅保留有匹配项的分组并自动展开。
- **菜单滚动复用 `<scroll>`**：`tab_menu_overlay` 删除上一版手写 `top=-scroll` 偏移、裁剪层与自绘滚动条，溢出时改用 lxui `<scroll absolute ... overflow_hidden scroll_both="false" scroll_x="0" scroll_y="${scroll * scale}"/>` 承载行列表（物理像素偏移），滚动条由 lxui 统一绘制；同时修正 `lxui::widget::Widget::scroll_both` 同步更新 `Content::Scroll { both }`，使 `scroll_both="false"` 真正关闭横向滚动条（此前 `Content::Scroll` 固定 `both:true`，`paint_scroll_overlay` 的 `both || w.both_axes` 恒真）。
- **公共菜单能力**：`tab_bar.lx` 新增 `TAB_MENU_SEARCH_H=34`/`TAB_MENU_SEARCH_BOX_H=28` 与行类型 `TAB_MENU_KIND_SEARCH=4`/`TAB_MENU_KIND_GROUP=3`/`TAB_MENU_KIND_GROUP_OPEN=5`；`TabMenuState` 新增 `search` 与 `menu_w`；新增 `tab_menu_has_search`/`tab_menu_first_row`/`tab_menu_rows_top`/`tab_menu_rows_viewport_h`/`tab_menu_content_h`/`tab_menu_rect_w`；`tab_menu_row_at`/`tab_menu_row_at_scrolled` 跳过搜索行并按内容区高度反查；分组标题可点击折叠/展开（`tab_menu_kind_clickable`），键盘 ↑↓ 只停留在真正可执行项（`tab_menu_kind_keyboard`）；搜索行绘制放大镜、占位「搜索分支」/查询文本与 accent 光条，分组行绘制 chevron 与 11.5pt muted 标题。
- **菜单数据与动作**：`editor.lx` 新增 `GLOBAL_MENU_W=360`、`GLOBAL_MENU_ACT_UPDATE_PROJECT/COMMIT/PUSH`、`GROUP_BASE=300`/`REMOTE_BASE=1000`/`TAG_BASE=2000`/`RECENT_BRANCH_BASE=3000`；`Editor` 新增 `global_menu_remotes`/`tags`/`recent: Vec<GitBranchInfo>` 与 `recent_open`/`local_open`/`remote_open`/`tags_open`；`global_menu_push_branch_group` 统一渲染分组标题、空态文案与匹配过滤；`global_menu_type_text`/`global_menu_backspace`/`global_menu_ime_commit` 处理搜索输入（大小写不敏感），`keymap.lx::handle_global_menu_key` 在搜索激活时消费字符/退格/IME，Esc 关闭并清空搜索；`app.lx` 的 `EVENT_IME` 分支接入 `global_menu_ime_commit`。
- **Git 数据与异步运行**：`git.lx` 新增 `git_pull_command`/`git_push_command`/`git_branch_menu_refs_command`/`parse_git_branch_menu_refs_shell`（一次 `for-each-ref refs/heads refs/remotes refs/tags` 加 `git reflog --format=%gs -n 80` 解析 `checkout: moving from A to B` 得到最近分支，远程过滤 `HEAD`/`*/HEAD` 且必须含 `/`）；`editor.lx` 新增 `GIT_TASK_GLOBAL_UPDATE`/`GIT_TASK_GLOBAL_PUSH` 异步任务与 `schedule_global_project_update`/`schedule_global_project_push`，`schedule_global_branches_refresh` 改用新命令；`global_menu_execute` 中分组标题切换折叠并保持菜单打开，分支项按本地/远程/标签/最近分别 checkout，提交项复用 `open_commit_prompt`。
- **回归**：`interaction_check::check_global_bar` 断言引用解析四类结果、搜索行首项与宽 360 限高、操作项与分组结构、自动聚焦过滤/退格/空态/Esc、点击分组展开远程/标签、滚轮与键盘滚动命中、本地 checkout、暂存后提交打开 `PALETTE_COMMIT`、更新项目/推送异步状态、新建分支；无头 560×460 与 700×300 快照复核默认/搜索/滚动态布局及无横向滚动条。

## 98. 2026-12-29 设置面板新增「调试」页与 FPS HUD 显示开关

- **需求**：在设置面板中增加「调试」菜单，里面暂时只有 HUD 功能项，支持打开和关闭 HUD 的显示。
- **导航与页面**：`@settings` 新增 `SETTINGS_PAGE_DEBUG=2`、`SETTINGS_PAGE_COUNT=3`、`SETTINGS_DEBUG_ROW_H=54`、`SETTINGS_DEBUG_GROUP_Y=38`、`SETTINGS_DEBUG_CONTENT_H=116`；`settings_page_title(DEBUG)="调试"`、`settings_page_icon(DEBUG)="bug"`（lxui 既有图标）；`settings_content_height_for(DEBUG)` 返回 116pt，无滚动条；`settings_nav_item_rect/at` 自动多出第 3 项，`Editor.settings_set_page` 改按 `SETTINGS_PAGE_COUNT` 校验。`view/panels/settings.lx::build_settings_debug_content` 在列表顶部绘制「HUD」分组标题与一行「显示 FPS HUD」+ 说明，右侧用 lxui 原生 `Widget::switch(Style::default().w(32).h(18), ed.hud_visible)` 渲染开关；整行悬停浅底（`settings_hover_control=1`）、整行可点击切换。
- **状态与事件**：`Editor` 新增 `hud_visible: bool`（默认 true）与 `set_hud_visible`/`toggle_hud_visible`；`settings.lx::settings_debug_row_rect`/`settings_debug_row_at` 提供 HUD 行矩形与纯几何命中，`view/panels/settings.lx::settings_debug_toggle_at` 为带 Editor 包装；`app.lx` 设置弹窗 MOUSE_MOVE 更新整行 hover，MOUSE_DOWN 在 `SettingsPanel` 分支命中 HUD 行时调用 `toggle_hud_visible()` 并清除 `hud_dragging`、触发重绘（保留原有外观/快捷键分支不变，调试页逻辑追加在分支之后）。
- **隐藏语义**：`view.lx::build_shell_hud` 在 `!ed.hud_visible` 时直接返回 `build_shell` 无 HUD 壳树；`view/sidebar/anim.lx::build_anim_top_root` 跳过 HUD 节点，`sidebar_anim_fast_eligible` 仅在 HUD 显示且自定义位置越出快速顶栏区域时回退完整帧；`view/layout.lx::hud_hit_at` 在隐藏时返回 false，`app.lx` HUD 指针捕获同时要求 `st.ed.hud_visible`；`linc_on_tick` 将 `set_hud_enabled(st.ed.hud_visible)` 同步给 lxui 运行时；隐藏期间 FPS 统计继续随运行时 `hud_tick` 更新，重新打开立即显示当前帧率。
- **回归**：`interaction_check::check_settings_dialog` 断言调试页标题/图标/内容高度/无滚动、第 3 导航项命中、HUD 行整行点击命中、`toggle_hud_visible` 前后开关像素差异；`check_hud_overlay` 断言关闭 HUD 后不再命中、带 HUD 渲染函数输出与无 HUD 帧逐像素一致、重新打开恢复显示。验证：`lx check packages/linc packages/lxpf` 92 passed、`interaction_check=ok`、`lx fmt --check`、文档校验通过。

## 99. 2026-12-29 岛间隙拖拽热区指针样式

- **平台接口**：`packages/lxpf/window.lx` 新增 `CURSOR_DEFAULT=0`/`CURSOR_POINTER=1`/`CURSOR_TEXT=2`/`CURSOR_RESIZE_HORIZONTAL=3`/`CURSOR_RESIZE_VERTICAL=4` 及 FFI `window_set_cursor(window, cursor)`/`window_set_cursor_current(cursor)`；`platform.c` 的 macOS 分支通过 `NSCursor` 的 `arrowCursor`/`pointingHandCursor`/`IBeamCursor`/`resizeLeftRightCursor`/`resizeUpDownCursor` 调用 `set` 切换系统指针，空窗口/失败或非 macOS 返回 -1（宿主忽略错误优雅降级）。
- **Linc 映射与同步**：`view/layout.lx::island_gap_cursor(gap_kind)` 将间隙类型映射为指针样式（1=侧栏/主编辑区竖直间隙→左右双向箭头；2=主编辑区/终端、3=主编辑区/Git 日志水平间隙→上下双向箭头；0→默认箭头），拖拽态复用同一 1/2/3 编码。`app.lx` 的 `LincState` 新增 `cursor_style` 缓存，`linc_sync_cursor` 在每次 `EVENT_MOUSE` 末尾计算目标样式（拖动中优先取 `island_resize_mode`，否则取非模态态的 `island_gap_kind`），变化时调用 `window_set_cursor_current`；鼠标移出热区、释放拖动或窗口失焦时恢复默认箭头。
- **回归**：`interaction_check::check_island_gap_resize` 增加 `island_gap_cursor` 对 0/1/2/3 与三类间隙命中的映射断言；验证 `lx check packages/linc` 75 passed、`interaction_check=ok`、`lx fmt --check` 干净。

## 100. 2026-12-29 行号栏/编辑区左右分栏、动态行号栏宽度与横向滚动条不入行号栏

- **问题**：编辑区底部横向滚动条轨道按整块编辑区滚动矩形（含行号栏）计算，轨道/拇指从 `editor_origin_x + EDITOR_PAD` 起步，压在行号下方横穿行号；同时行号栏宽度固定为 `LINE_TEXT_OFFSET=62.4`（8 列），三位数文档也占着四位数 + 折叠槽的宽度，行数超过四位数又顶到折叠槽。
- **左右两列结构**（`view/editor.lx::build_editor_pane`）：外层 stack 底层只留跨两列的当前行背景（含行号栏）；其下改为 `direction="row"` 的 `[行号栏列 | 编辑列]`。左列行号栏宽 `editor_gutter_width(ed)`、`h_fill`、`overflow_hidden`、`scroll_y=v_px`、`scroll_x=0`（与右列共用同一纵向偏移，上下滚动行号与折叠图标一起动，横向不随文本移动）；右列 `direction="stack"` 内放缩进对齐线/选区底层/文本行（各 `absolute left=0 top=0 right=0 h_fill` + `scroll_x=h_px scroll_y=v_px`）和插入符（列内相对 x = `caret_prefix_width - h_off`），横纵裁剪都以编辑列矩形为界。
- **动态行号栏宽度**（`view/layout.lx`）：`GUTTER_MIN_DIGITS=3`、`GUTTER_FIXED_COLS=4`（1 列左留白 + 1 列诊断标记 + 2 列折叠图标槽）；`gutter_digits_for_lines(line_count)=max(3, 行数位数)`、`gutter_width_for_digits(d)` 默认位直接返回 `LINE_TEXT_OFFSET=54.6`（7 列 = 三位数默认宽），其余为 `(d + 4) * CHAR_WIDTH`（4 位=62.4、5 位=70.2）；`editor_gutter_digits(ed)`/`editor_gutter_width(ed)` 取活动文档总行数，无文档返回默认三位宽；`line_text_x(ed)` 改用动态宽度。`view/widgets.lx` 新增 `line_label_width(line_no, digits)` 按位数左补空格，`line_label` 保留为三位包装；`view/editor.lx` 行号文本统一 `" " + diag_mark + line_label_width(li+1, digits) + "  "`。
- **统一正文视口与横向滚动条**（`view/scroll.lx`）：新增 `editor_text_viewport_x(ed)=editor_scroll_x+editor_gutter_width(ed)`、`editor_text_viewport_width(ed,width)=editor_scroll_width-editor_gutter_width(ed)`；`editor_h_max_scroll` 与 `editor_hscrollbar_geom` 共用，轨道 `track_x=editor_text_viewport_x+SCROLLBAR_INSET`、`track_w=viewport-2*SCROLLBAR_INSET`，拇指比例与拖拽映射同源，滚动条不再进入行号栏。
- **折叠图标与命中**（`view/editor/fold.lx`）：常量 `FOLD_ICON_LEFT` 改为函数 `fold_icon_left(gutter_w)=gutter_w - CHAR_WIDTH - FOLD_ICON_SIZE*0.5`，图标始终居中在动态行号栏最后两列槽内；`fold_toggle_hit_at` 沿用动态宽度，右边界改为半开 `[x0,x1)` 不侵占正文首列。`view/shell.lx` 移除未使用的 `FOLD_ICON_LEFT` 导入。
- **回归**：`interaction_check::check_horizontal_scroll` 断言轨道起点在正文视口内/宽度不超过视口/拇指起点不低于轨道起点、行号栏内 x 不命中横向滚动条，且悬停显示滚动条前后行号栏像素不变；新增 `check_dynamic_gutter_and_hscrollbar` 覆盖位数边界（9/999/1000/9999/10000）、99 行默认宽、1000 行加宽到 8 列后正文左缘/横向视口/折叠槽跟随、折叠右边界半开、切回短文档宽度回缩；无头 1100×760（1002 行）与 800×500（32 行）快照确认动态宽度与对齐。踩坑见 `docs/pitfalls/linc-gutter-dynamic-width-hscrollbar-v1.md`。
## 101. 2026-12-29 分支菜单搜索框光标白色闪烁与占位符垂直居中

- **问题**：全局顶栏分支菜单顶部搜索框的占位符偏上、光标为强调蓝且静态常亮不闪烁。
- **修复**：
  - `tab_bar.lx::TabMenuState` 新增 `search_caret_on: bool`（默认/`open_at`/`close_menu` 重置 true）；`tab_menu_overlay` 光标 `<boxed>` 背景改用 `theme.foreground`（暗色主题 `#f4f4f5` 白色系），熄灭时用 `theme.foreground.alpha(0)` 但保留 1pt 槽位避免文本横移。
  - `app.lx::linc_on_tick` 的 530ms 光标闪烁节拍在 `global_menu_search_active()` 时翻转 `global_menu.search_caret_on` 并请求重绘；`blink_activity`（按键/IME/菜单/鼠标按下）同步重置为亮显；`editor.lx::global_menu_type_text`/`global_menu_backspace` 重置为亮显。
  - 搜索框占位符/输入文本 `<rich-spans>` 增加 `h="${fs}"`，把 1.2 倍行高盒改为字号高的紧凑盒，抵消基线在 1.2 行高下造成的可见墨迹上偏约 1.2pt，使文字与 `search` 图标、光标垂直居中；`lxui::form_control::input_box` 文本同样使用 `Style::default().h(config.font_size)`。
- **回归**：`interaction_check::check_global_bar` 增加搜索光标像素颜色/显隐切换无文本抖动/输入退格重置光标断言；验证 `lx check packages/linc packages/lxui` 297 passed、`interaction_check=ok`、`lx fmt --check`、`cargo fmt --all --check` 与文档校验通过。
## 102. 2026-12-29 分支菜单搜索框光标定位与方向键/鼠标点击编辑

- **问题**：全局顶栏分支菜单搜索框此前光标固定画在搜索图标右侧，输入文字后光标不跟随，也无法用左右方向键或鼠标点击调整光标位置。
- **实现**：
  - `tab_bar.lx`：`TabMenuState` 新增 `search_caret: usize`（UTF-8 字节索引，`open_at`/`close_menu` 重置 0）；新增 UTF-8 边界辅助 `utf8_next_index`/`utf8_prev_index`、`tab_menu_search_caret_clamped`（夹到合法字符边界）、`tab_menu_search_text_width`/`tab_menu_search_caret_x`（复用 `lxui::font::text_width` 与 rich-spans 同口径字宽）、`tab_menu_search_box_contains`、`tab_menu_search_caret_at`（按相邻字符中点吸附最近边界）。搜索框渲染改为 `<icon search>` + `direction="stack"` 文本槽（整段 `<rich-spans>` + 绝对定位 1×14 光标盒 `left=caret_x`），光标不再作为布局子项挤动文本。
  - `editor.lx`：新增 `global_menu_caret_left`/`global_menu_caret_right`（按 UTF-8 字符边界移动）、`global_menu_search_click`（命中搜索框后按横坐标设置光标）；`global_menu_type_text`/`global_menu_backspace` 改为在 `search_caret` 处拆分/拼接字符串并更新光标，输入、移动、点击均重置 `search_caret_on=true`。
  - `keymap.lx`：`handle_global_menu_key` 在分支菜单搜索激活时把左右方向键（code 123/124）路由到 `global_menu_caret_left/right` 并消费事件。
  - `app.lx`：全局菜单左键按下先执行菜单项动作，未命中时调用 `global_menu_search_click`；命中搜索框则保持菜单打开，否则维持原「菜单内吞掉/外部关闭」逻辑。
- **回归**：`interaction_check::check_global_bar` 覆盖方向键跨多字节字符移动、按光标处插入/退格、中文/ASCII 混合点击定位、搜索框外点击不吞，以及输入「发」后光标像素落在文本末尾；验证 `lx check packages/linc packages/lxui`、`interaction_check=ok`、`lx fmt --check`、文档校验通过。

## 103. 2026-12-29 Git 日志面板/底部面板开合时保持代码滚动位置不动

- **问题**：展开 Git 日志面板会压缩上方编辑区、减少可见行数；`Editor.set_viewport_lines` 在更新行数后调用 `ensure_cursor_visible()`，光标在视口下方时会把 `viewport_top` 上移（截图中顶部行 81 跳到 88，代码整体位移 7 行），收起/展开反复切换体验很差。
- **保持滚动的视口更新**（`editor.lx`）：新增 `set_viewport_lines_keep_scroll(lines)`——只改 `viewport_lines`，保留 `viewport_top` 与 `viewport_frac_px`（亚行像素偏移），不跟随光标；仅当 `viewport_top > 新 max_top`（收起面板视口变高导致可滚动上限变小）时钳制到新 `max_top` 并清零亚行偏移，避免底部露出空白；无活动文档时归零。原 `set_viewport_lines` 保留原语义（窗口 resize 时仍把光标拉回视口），既有行为与测试不变。
- **调用路径**（`app.lx`）：① `linc_render_custom_into` 在 Git 日志展开动画期间（`git_log_opening`）用 `viewport_lines_for_ed_expanded`、动画结束回填与收起后（`git_log_visible || last_git_log_visible`）用 `viewport_lines_for_ed`，均走 `set_viewport_lines_keep_scroll`；动画结束触发 `force_render_next` 的逻辑同步改为检查返回 bool。② `linc_on_tick` 终端岛显隐导致 `viewport_lines_for_ed` 变化时改走 `set_viewport_lines_keep_scroll`。③ `linc_on_event` 拖动岛间隙（`island_resize_mode`）改面板高度同步可见行数时改走 `set_viewport_lines_keep_scroll`。为规避 `st.ed` 可变借用在实参/条件中与不可变读取重叠，先缓存 `git_visible_now`/`git_visible_prev` 并把 `viewport_lines_for_ed*` 结果存局部变量。
- **回归**：`interaction_check::check_viewport_resize_keeps_code_position` 构造 120+ 行文档、`viewport_lines=30`、`viewport_top=81`、光标在 99 行：缩到 13 行后 `viewport_top=81`/`viewport_frac_px=0` 不变；前后渲染顶部 6 行正文区域逐像素一致（代码 y 坐标未动）；展开回 30 行仍保持 81；带 `viewport_frac_px=7.5` 时同样原样保留；滚动位置超出新 `max_top` 时钳制到底部并清零亚行偏移；普通 `set_viewport_lines` 仍把光标拉回视口（`viewport_top == doc_lines - 10`）。注：验证时主分支上 `check_top_actions_and_hud_hover` 在合并前 HEAD 已失败（与本次改动无关的并行分支菜单光标改动），因此用独立 `viewport_probe` 程序运行同一组断言输出 `viewport_probe=ok`，并跑 `lx check packages/linc` 75 passed、`lx fmt --check` 干净。踩坑见 `docs/pitfalls/linc-viewport-anchor-on-panel-resize-v1.md`。
## 104. 2026-12-29 侧栏头部按钮换位贴边

- **布局**：侧栏头部改为「文件/Git 切换胶囊贴左缘、折叠按钮贴右缘」。`view/chrome/controls.lx` 调整 `SIDEBAR_VIEW_X=12`、`SCM_TOGGLE_X=38`（胶囊左缘 = `ISLAND_MARGIN` 6 + `SIDEBAR_PAD` 4 + 胶囊内边距 2，与侧栏内容左内边距对齐）；新增 `chrome_toggle_x(ed)`：侧栏展开时 `expanded_x = ISLAND_MARGIN + sidebar_width(ed) - SIDEBAR_PAD - CHROME_TOGGLE_SIZE`（默认 178，按钮右缘距侧栏岛右缘 4pt，随拖拽宽度动态贴边），收起后回到 `CHROME_TOGGLE_X=70` 让开交通灯与标签栏，过渡期间按 `sidebar_progress` 在两者间插值。
- **渲染与命中同步**：`view/chrome.lx::build_chrome_at` 用 `chrome_toggle_x(ed) + x_shift` 绘制折叠按钮（侧栏动画快速帧同样生效）；`chrome_toggle_hit(ed, x, y)` 改为接收 `&Editor` 并按同一动态 x 命中，`chrome_hover_at`、`chrome_drag_at` 与 `view/hit_test.lx`（`HitTarget::SidebarToggle`）同步传递 `ed`。
- **回归**：`interaction_check::check_immersive_chrome` 断言 `SIDEBAR_VIEW_X`/`SCM_TOGGLE_X` 左缘贴齐、默认与拖宽后 `chrome_toggle_x` 贴右缘、展开/隐藏两态命中与图标像素；验证 `lx check packages/linc` 75 passed、`interaction_check=ok`、`lx fmt --check` 干净。

## 105. 2026-12-29 Linc 个人配置迁移到用户主目录 `~/.linc/config.json`

- **问题**：设置弹窗保存的主题/键位方案等个人配置原本写入当前项目根的 `.linc/config.json`，会污染项目工作区（在仓库里显示为未跟踪文件），且同一用户的配置无法跨项目共享。
- **实现**：
  - `config.lx`：`config_path()` 改为无参，读取 `env("HOME")` 并返回 `clean(join_path(home, ".linc/config.json"))`，HOME 缺失/为空时返回空串；`load_workspace_config(root)` 改名 `load_user_config()`，无参且只读 `config_path()`，HOME 不可用或文件不存在返回默认配置与 `found=false`；`save_keymap_config(path, ...)` 不变，路径由调用方传入用户配置路径。
  - `main.lx`/`editor.lx`：默认配置加载改调 `load_user_config()`，`Editor.config_file` 与 `ed.config_file` 改为 `config_path()`；显式 `--config <path>` 仍优先于用户配置，`--theme` 优先级不变。
  - `.gitignore` 保留 `/.linc/` 忽略（覆盖旧版项目配置与本地 `.linc/plugins`），注释更新为本地插件/旧版配置目录。
- **回归**：`crates/lx/tests/linc.rs::linc_home_config_and_cli_overrides` 用临时 `HOME`（并设 `LINC_DATA_DIR` 隔离会话）验证 `$HOME/.linc/config.json` 的主题/侧栏生效、`--theme`/`--config` 覆盖优先级；`interaction_check::check_theme_config` 断言 `config_path()` 等于 `$HOME/.linc/config.json` 且不再跟随项目根、`load_user_config()` 路径与 `config_path()` 一致。

## 106. 2026-12-29 修复点击侧栏折叠按钮闪退（位图裁剪 FFI ABI 不匹配）

- **问题**：点击沉浸式顶栏侧栏折叠按钮触发侧栏开合动画快速帧路径，`render_sidebar_anim_frame` 调 `bitmap_crop_rgba` 裁出窗口帧时进程 SIGSEGV（崩溃栈 `lxui_crop_rgba` → `memmove`）。
- **根因**：`packages/lxui/bitmap.lx` 的 `crop_rgba(dst: &mut [u8], ..., src: &[u8], ...)` 按 lx FFI `borrow` 切片 ABI 传递 `(data, len)` 对，参数顺序为 `dst,dst_len,dw,dh,src,src_len,src_stride,sx,sy`；而 `packages/lxui/ffi/hot_abi.c::lxui_crop_rgba` 仍是 7 参数旧签名 `dst,dw,dh,src,src_stride,sx,sy`，缺少两个 `int64_t` 长度参数，导致实参整体错位：`dw` 收到 `dst_len`（如 9216000），`dh` 收到 `dw`，`src` 指针收到 `dh` 等，随后 `memcpy` 按错误长度越界读取崩溃。
- **修复**：`lxui_crop_rgba` 改为 9 参数匹配切片 ABI（`dst,dst_len,dw,dh,src,src_len,src_stride,sx,sy`），并补边界校验（宽高/偏移/stride 正值、`dw*dh*4 <= dst_len`、`src_stride >= dw*4`、`(sx+dw)*4 <= src_stride`、末行末字节 `<= src_len`），非法输入安全返回全透明位图；越界/截断不再有内存越界风险。
- **回归**：`packages/lxui/examples/stage8_render_baseline/main.lx` 新增 4×3 位图按 stride 裁剪 `(1,1)` 2×2 的像素/行列对齐断言，以及越界裁剪与截断源切片返回空白位图的断言；`lx run` 输出 `render_baseline=ok`。踩坑见 `docs/pitfalls/lxui-ffi-slice-abi-crop-crash-v1.md`。

## 107. 2026-12-29 侧栏折叠按钮固定在第二层顶栏最左侧（方案 1，已被 §108 修正）

- **需求**：用户反馈折叠按钮位置不合理（展开时贴侧栏右缘、收起后停在标签前），在 4 个方案中选择方案 1——固定在第二行最左侧，位置始终不动。
- **布局**：
  - `CHROME_TOGGLE_X` 从 70 改为 12，与交通灯左缘、文件树箭头列左对齐（`ISLAND_MARGIN` 6 + `SIDEBAR_PAD` 4 + 胶囊内边距 2 = 12 = `TRAFFIC_LIGHT_X`）；按钮 12..36，垂直中心仍为 `chrome_center_y()` 24。
  - `chrome_toggle_x(ed)` 不再按 `sidebar_progress` 在收起/展开位置插值，恒返回 `CHROME_TOGGLE_X`；侧栏展开、拖宽侧栏、收起三种状态按钮位置均不变，命中区域 `chrome_toggle_hit` 与渲染共用同一固定几何。
  - 侧栏头部顺序改为 `[折叠按钮][文件/Git 切换胶囊]`：`SIDEBAR_VIEW_X=42`（按钮右缘 36 + 间隔 6），`SCM_TOGGLE_X=68`（胶囊外层左缘 40，与折叠按钮留 4pt 间隙）；侧栏视图切换仍随 `sidebar_progress >= 0.86` 淡入显示。
  - 侧栏隐藏时标签栏起点 `CHROME_TABS_LEFT_HIDDEN` 从 104 改为 48（按钮右缘 36 + 12pt 间隔），`tabs_left(ed)` 在 48 与右岛起点之间随 `sidebar_progress` 插值。
- **回归**：`interaction_check::check_immersive_chrome` 更新断言：`CHROME_TOGGLE_X==12` 且等于 `ISLAND_MARGIN+SIDEBAR_PAD+2` 与 `TRAFFIC_LIGHT_X`；`SIDEBAR_VIEW_X==42`、`SCM_TOGGLE_X==68`、折叠按钮与切换胶囊/标签不重叠；侧栏拖宽 `sidebar_width=260` 后 `chrome_toggle_x` 不变；收起后 `hidden_toggle_x == toggle_x` 与 `CHROME_TABS_LEFT_HIDDEN==48`，按钮命中仍存在；展开/收起两态图标像素均在固定左侧位置可见。
- **验证**：`lx check packages/linc` 75 passed；`interaction_check=ok`；`lx fmt --check` 干净。

## 108. 2026-12-29 修正折叠按钮定位：展开贴文件面板右上角，收起放标签栏最左端

- **需求**：用户指出 §107 方案 1 改错：未折叠（侧栏展开）时折叠按钮仍应位于文件面板右上角，折叠后才像当前截图的折叠态那样放到标签栏最左边。
- **最终布局**：
  - 侧栏展开时：折叠按钮贴侧栏岛右上角，`chrome_toggle_x(ed) = ISLAND_MARGIN + sidebar_width(ed) - SIDEBAR_PAD - CHROME_TOGGLE_SIZE`（默认 178，随侧栏拖宽保持贴右缘）；文件/Git 切换胶囊贴侧栏左缘，`SIDEBAR_VIEW_X=12`、`SCM_TOGGLE_X=38`。
  - 侧栏收起时：折叠按钮位于第二层顶栏最左侧 `CHROME_TOGGLE_X=12`（与交通灯/文件树箭头列左对齐），标签栏起点 `CHROME_TABS_LEFT_HIDDEN=48`（按钮右缘 36 + 12pt 间隔），视觉上按钮位于标签栏最左端；动画期间按钮 x 与标签栏起点随 `sidebar_progress` 在展开/收起位置间插值。
  - 命中区域 `chrome_toggle_hit` 与渲染 `build_chrome_at` 共用 `chrome_toggle_x(ed)`。
- **回归**：`interaction_check::check_immersive_chrome` 断言展开时 `chrome_toggle_x==178`（拖宽 260 后为 238）、文件/Git 切 12/38 且不与按钮重叠；收起后 `chrome_toggle_x==12`、`CHROME_TABS_LEFT_HIDDEN==48`、旧展开位置不再命中、新左侧位置命中，两态图标像素均可见。
- **验证**：`lx check packages/linc` 75 passed；`interaction_check=ok`；`lx fmt --check` 干净。

## 109. 2026-12-29 终端宽度变化时按逻辑行重排历史内容（resize reflow）

- **问题**：`packages/linc/terminal.lx` 在打印超宽时由 `print_cp` 自动换行，把内容拆成多个固定列数的物理行；原 `resize` 仅对每行补空格或截断（`resize_rows`），导致终端面板拉宽后历史日志仍保持旧宽度断行并留大片空白，缩窄时物理行尾内容被直接丢弃。
- **实现**：
  - `Terminal` 新增 `line_wrap: Vec<u8>`（活动屏每行软换行标记，1 表示该物理行由自动换行连接到下一行）、`scrollback_wrap: Vec<u8>`（与 `scrollback` 等长）和私有 `saved_main_wrap`（进出备用屏时随主屏保存/恢复）；`print_cp` 在真正触发自动换行（`wrap_pending` 与宽字符提前折行）前置位当前行标记，`scroll_up_region`/`scroll_down_region`/`enter_alt`/`leave_alt`/`erase_display`/`erase_line`/`insert_lines`/`delete_lines`/`push_scrollback_line`/`reset` 同步维护标记。
  - `resize` 分支：主屏且列数变化时调用 `resize_main_reflow(old_c, new_c, new_r)`；备用屏（全屏程序自行重绘）或仅高度变化保留原补/裁路径（`resize_rows` 同步裁剪/补白 `line_wrap` 与推入回滚区的标记，不触发横向重排）。
  - `resize_main_reflow`：线性搬出 `scrollback + lines` 及标记，按 `line_wrap == 1` 合并连续物理段为逻辑行（每段裁掉尾部默认空白格，保留普通空白/样式/背景格；组合可跨回滚区与活动屏边界），再按新列数重新折行（宽字符 `width==2` 连同后续 `width==0` 占位分配合适列，放不下时先换行并给当前行置 `wrap=1`，每个逻辑行至少产出一行且末行 `wrap=0`）。光标位于光标行之后的尾部整行空白视为活动屏填充，不固化为逻辑行，重排后由底部补白；重排后从尾部切出 `new_r` 行为活动屏，其余进回滚区并遵守 `scrollback_limit`（保留最新 limit 行）；映射光标到新行列（处理恰在 `wrap_pending`/满行末尾的情况，保留续打状态），清除选区并钳制滚动偏移。
- **回归**：`packages/linc/examples/interaction_check/main.lx::check_terminal_resize_reflow` 覆盖：① 窄宽度长行拉宽后合并为整行且 SGR 颜色随单元保留；② 缩窄再拉宽文本不丢失且续打落在原光标位置；③ CRLF 硬换行不被误合并；④ 中文宽字符跨软换行拉宽/缩窄边界正确且尾部填充不挤掉首行；⑤ 满行 `wrap_pending` 拉宽后继续打印不覆盖末字符；⑥ 缩窄溢出进入回滚区并遵守 `scrollback_limit`、满行末尾续打连续；⑦ 仅高度变化保留既有行不触发横向重排。验证：`lx check packages/linc` 75 passed、`interaction_check=ok`、`lx fmt --check` 干净。

## 110. 2026-12-29 终端历史视口在新输出到达时保持锚定

- **问题**：终端 `scroll_offset` 是相对活动屏底部的距离。用户向上滚动查看历史（`scroll_offset > 0`）后，如果进程持续输出、`scroll_up_region` 不断把新行推入 `scrollback`，回滚区变长而偏移不变，视口就会随新行不断下移，看起来像是被自动输出拉回底部。
- **修复**：`packages/linc/terminal.lx::push_scrollback_line` 在压入新回滚行后，若 `scroll_offset > 0` 则同步 `scroll_offset += 1`，保持当前查看的历史顶部行位置不变（回滚区达到 `scrollback_limit` 时仍按上限钳制，仅当所看旧行被淘汰时才移到新的最旧行）；位于底部（`scroll_offset == 0`）时保持自动跟随最新输出。
- **回归**：`packages/linc/examples/model_check/main.lx::check_terminal_scroll_and_region` 覆盖向上滚动后继续输出视口锚定、回到底部后新输出保持 `scroll_offset == 0` 自动跟随、回滚区已满时锚定与偏移钳制；并同步 §109 改动后的 `check_terminal_selection_resize_reset` 宽度重排断言（缩窄后 `hello`/`world` 折行并进入回滚区，拉宽后恢复完整逻辑行）。验证：`model_check=ok`、`interaction_check=ok`、`lx check packages/linc` 75 passed、`lx fmt --check` 干净。

## 111. 2026-12-29 插件通用扩展点与内置 `package-scripts` 插件（WebStorm 风格 scripts 运行按钮）

- **需求**：参照 WebStorm 在 `package.json` 的 scripts 行旁显示运行按钮，点击按项目自动识别 npm/pnpm/yarn 并执行对应 run 命令；用户要求先设计通用插件能力，再由插件实现，不把业务逻辑写进 Linc 核心。
- **插件协议扩展**（`packages/linc/plugin_state.lx`、`plugin.lx`）：
  - `editor/setGutterActions`（capability `editor`）：插件按文档发布 `{path, actions:[{id,line,icon,tooltip,command,arguments}]}`，宿主以 `plugin_id + path` 隔离并整体覆盖该插件在该文档上的 actions；空数组/关闭/崩溃/重启/shutdown 清理；每次更新清空 action 悬停态。字段缺省：`path` 取外层 path、`icon` 默认 `play`、`id` 默认 command、`arguments` 默认 `{}`，无效项（缺 command 或 line<0）跳过。
  - `tasks/run`（capability `tasks.run`）：参数 `{cwd, argv:[...], title, reveal}`；宿主把 `cwd` 解析到工作区根，经显式 argv（不走 shell）调用 `Editor.run_task_argv` 复用终端 slot 启动任务，`reveal=true` 切到终端并隐藏 Git 日志；返回 `{id}`。缺少 argv/空 argv/启动失败返回 JSON-RPC error。
  - `commands/execute` 透传 `args` 与 `context`：`plugin_execute_command_with(ed, id, args_json, context_json)`，`PluginHost` 保存 `pending_command_args/pending_command_context`；点击 gutter action 时 app/main 以 `context={"path":...,"line":...}` 派发到注册命令。
  - 文档事件同步改为每插件独立记录 `doc_path/doc_text/doc_dirty`：修复此前全局 `last_path` 在插件尚未完成 initialize 时被提前更新、导致首个文档 `didOpen` 永久丢失的问题；插件晚初始化/重启后也能收到当前文档 `didOpen`。
  - 内置插件发现：`plugin_discover_paths` 追加 `$LX_PACKAGE_ROOT/plugins`（缺省回退 `packages/linc/plugins`），目录含 `plugin.toml` 即识别；入口路径为本地文件但不存在时跳过加载，避免未构建插件产生 `spawn-failed` 噪声。
- **Gutter 渲染与交互**（`view/editor/actions.lx`、`view/editor.lx`、`view/editor/fold.lx`、`view/hit_test.lx`、`view/layout.lx`、`view/shell.lx`、`app.lx`）：当前文档存在该插件 actions 时 gutter 右侧追加 2 个字符宽操作槽，`editor_gutter_width` 同步增加、折叠槽左移且折叠命中排除操作槽；图标 14pt、顶部偏移 3pt，绿色 `play` 图标，悬停显示淡绿圆角背景与 tooltip 浮层；`HitTarget::PluginGutterAction(idx)` 优先于折叠/普通 gutter，点击记录待执行命令/参数/上下文并由 tick 服务派发，鼠标移动更新悬停、按下时清理悬停；普通文件无 actions 时行号栏宽度不变。
- **内置 `package-scripts` 插件**（`packages/linc/plugins/package-scripts/`，纯 lx + 轻量 `io.c` stdin/stdout JSON-RPC 帧 FFI）：`initialize` 注册 `packageScripts.run`；监听 `workspace/didOpen/didChange/didSave/didClose`，仅处理 `package.json`；解析 scripts 键所在行号并发布常驻 action（tooltip `Run "<name>": <pm> run <name>`，arguments 含 script/packageManager/cwd）；包管理器识别优先级：`package.json` 的 `packageManager` 字段（`pnpm@x` 等）> 从当前目录最多向上 32 层查找 lock 文件，同目录按 `pnpm-lock.yaml` > `yarn.lock` > `package-lock.json`/`npm-shrinkwrap.json` > 默认 `npm`；非法 JSON、缺失/非对象 scripts 清空该文档 actions；点击后 `tasks/run` 执行 `[pm, "run", script]`、`title="<pm> run <script>"`、`cwd` 为 package.json 所在目录（相对工作区）、`reveal=true`。
- **构建与测试**：构建命令 `./target/debug/lx build packages/linc/plugins/package-scripts`，产物 `package_scripts` 已写入 `.gitignore`；新增 `examples/package_scripts_check/check.py` 模拟宿主协议回归，`crates/lx/tests/linc.rs` 新增 `linc_package_scripts_plugin_protocol` 并调整插件发现测试不再依赖精确插件总数（兼容未构建内置插件的干净 checkout）；`examples/plugin_check` 扩展 gutter 发布/栏宽/命中/tooltip/带参点击/`tasks/run`/关闭清理回归，demo 插件 manifest 增加 `tasks.run` 能力。
- **验证**：`plugin_check=ok`、`package_scripts_check=ok`、`lx check packages/linc`、`lx run packages/linc/examples/interaction_check/main.lx`、`lx run packages/linc/examples/model_check/main.lx` 通过；真实 `lx run packages/linc/main.lx --headless --root <含 package.json 目录>` 加载内置插件并渲染两条绿色播放按钮。

## 112. 2026-12-29 编辑器正文右键上下文菜单

- **目标**：为编辑器正文区增加首版扁平分组右键菜单（无二级子菜单），复用公共 `TabMenuState`/`tab_menu_overlay` 状态机与渲染，按当前上下文决定分组显隐、禁用项与快捷键提示。
- **菜单分组与动作码**（`editor.lx`）：
  - 编辑：撤销/重做（按历史栈可撤销/重做启用）、剪切/复制（需非空选区）、粘贴（需内部剪贴板非空）、全选；二进制预览整组隐藏。
  - 代码（LSP）：LSP 已启用且服务端至少声明 `definition`/`rename`/`formatting`/`code_action` 之一时显示「转到定义/重命名符号/格式化文档/代码操作」，逐项按对应能力禁用。
  - 折叠：右键命中行可折叠时显示「折叠当前区域」，已折叠时文案切换为「展开当前区域」，动作按右键命中行调用 `toggle_fold_line`。
  - 查找：有非空选区时显示「搜索所选内容」，执行打开项目搜索并预填选区文本（`trim`）。
  - Git：已保存文件位于 Git 仓库（`git.available`）时显示「查看与 HEAD 的差异/查看文件历史」。
  - 文件与运行：已保存文件显示「复制路径/复制相对路径」（沿用 `tab_menu_relative_path`）；可运行文件显示「运行当前文件」（`.lx` 走 `lx_run`，`.sh`/`.js` 走 `run_file`）；`.lx` 文件显示「检查当前 LX 文件」。
  - 预览：已保存文件的 `preview_kind_for_path` 非 `PREVIEW_NONE` 时显示「切换预览」。
- **状态与模态**（`editor.lx`/`keymap.lx`/`app.lx`/`view`）：
  - `Editor` 新增 `editor_menu: TabMenuState`（`tab_index` 存右键命中的 0 基行号）、`editor_menu_copy_pending: bool`、`EDITOR_MENU_ACT_*` 动作码与 `EDITOR_MENU_W=248`。
  - `open_editor_menu(line,col,x,y)`：右键落点在现有选区内保留选区，否则先 `click_at` 把光标移到点击位置；打开前关闭标签/全局菜单、让终端失焦并聚焦编辑区。
  - `app.lx` 普通右键分支优先命中标签页打开标签菜单，否则用 `editor_pos_at_in` 判断是否在编辑正文区并打开编辑器菜单；`editor_menu.open` 期间鼠标（悬停/左键执行或外部关闭/右键切换目标）、滚轮滚动菜单、IME 与按键均被模态拦截，`keymap.lx::handle_editor_menu_key` 支持 Esc 关闭、上下选择、Enter 执行；复制/剪切/复制路径动作通过 `editor_menu_copy_pending` 通知窗口层写入系统剪贴板。
  - 视图 `view/chrome/tabs.lx::build_editor_menu` 复用 `tab_menu_overlay` 渲染，`view/shell.lx` 在标签菜单之后叠加 editor_menu 浮层。
- **回归**：`interaction_check::check_editor_context_menu` 覆盖各分组显隐与禁用条件、Git 条件、选区内保留/选区外定位光标、搜索所选内容预填项目搜索、折叠/展开文案与动作、复制路径/相对路径与剪贴板同步标记、键盘 Down/Enter/Esc/字符关闭模态、Markdown/JS/未命名文档的菜单差异；验证 `lx check packages/linc` 75 passed、`interaction_check=ok`、`model_check=ok`、`lx fmt --check` 干净。

## 113. 2026-12-29 折叠省略号胶囊背景连续化与配色修正

- **问题**：Linc 折叠行尾部 `...` 使用 `<span kind="code">` 背景，但 `lxui/paint.lx::paint_rich_text` 对每个字素单独调用 `fill_rounded_rect`；三字符 span 看到的是三个圆角背景拼在一起，中间字缝上下露底，且半透明 `foreground.alpha(0.12)` 叠在当前行蓝色高亮上偏蓝灰，背景颜色不对。
- **通用渲染修复（`packages/lxui/paint.lx`）**：富文本布局时新增 `span_owners` 记录每个字素所属 span；每行先按视觉顺序预计算字形坐标与背景左右边界，再把同一 span 的连续背景字符合并成一个完整圆角矩形（`fill_rounded_rect` / `fill_rect` 仅画一次，端点内边距由 span 首尾字形保留）。字形、删除线、下划线、焦点环随后按预计算几何绘制，保持既有版式与 RTL/换行行为。
- **折叠徽标样式（`packages/linc/view/editor.lx`）**：折叠省略号颜色改用 `theme.muted_foreground`，背景改用实心 `theme.secondary`（不再用半透明前景色叠在选中行上），配合 `kind="code"` 的 `radius_sm` 与左右 3pt 内边距，形成单个连续中性灰胶囊，中间无圆角。
- **回归**：`interaction_check::check_code_folding_and_indent_guides` 在保留灰底/点击命中/展开断言之外，新增中间两个字缝在胶囊上下边缘均不露底色的像素断言。

## 114. 2026-12-29 命令面板/文件历史浮层层次感修复（阴影、描边与抬升底色）

- **问题**：右键菜单「查看文件历史」以及其它复用 `build_palette_panel` 的浮层直接使用与编辑岛相同的 `panel_background` 底色，且无描边/阴影，浮在编辑器上方时与背景融为一体、缺少层次。
- **修复**：`packages/linc/view/panels/palette.lx::build_palette_panel` 面板改用 `Style::column().bg(...).rounded(8).border(1, ...).shadow(24, 8, ...)`：暗色主题面板底色改为 `theme.surface.mix(&theme.foreground, 0.075f32)`（比编辑岛底色亮一档），1px 描边为 `theme.foreground.alpha(0.14f32)`，外阴影 `rgba(0,0,0,0.45)` 模糊 24、下移 8；亮色主题保持 `theme.surface` 白底、`alpha(0.18)` 描边与 `rgba(0,0,0,0.20)` 柔和阴影。修复覆盖命令面板、快速打开、项目搜索/替换、Git 差异/历史/状态等所有 palette 浮层。
- **回归**：`interaction_check::check_palette` 新增像素断言：暗色主题下历史面板内部底色比编辑岛亮、右缘 1px 描边比面板底色亮、紧邻外侧投影比原底色暗且向外衰减、底部投影同样可见。验证：`lx check packages/linc` 77 passed、`interaction_check=ok`、`model_check=ok`、`lx fmt --check` 干净。

## 115. 2026-12-29 命令面板/文件历史长文本按面板宽度省略防溢出

- **问题**：`view/widgets.lx::palette_row_widget` / `git_diff_row_widget` 内 `<rich-spans wrap="false">` 不换行也不截断，面板容器也未裁剪；Git 文件历史/差异等长提交标题、长 diff 行会直接画出面板右边界覆盖到编辑器区域。
- **修复**：`palette_row_widget` 与 `git_diff_row_widget` 新增 `max_w` 参数，使用 `ellipsize_px(prefix + label, 可用宽度, 对应字号)` 按真实字体宽度截断并追加 `…`；命令面板带快捷键提示时先预留提示宽度（过窄时丢弃提示），再省略主文案。`view/panels/palette.lx` 传入 `pw - 32`（面板左右 12pt 内边距 + 行左右 3pt 内边距 + 2pt 余量），长标题 `header` 同样按 `pw - 24` 省略，并在面板 `Style` 上追加 `overflow_hidden()` 作为兜底裁剪；LSP 补全面板调用同步传入 `pw - 32`。覆盖文件历史、Git 差异、Git 状态、快速打开、项目搜索/替换、命令面板及 LSP 补全列表。
- **回归**：`interaction_check::check_palette` 追加长历史标题 + 长路径渲染断言：历史面板右缘外侧区域（x=711..820, y=70..360）不得出现高亮前景文字像素。验证：`lx check packages/linc` 77 passed、`interaction_check=ok`、`model_check=ok`、`lx fmt --check` 干净。

## 116. 2026-12-29 终端光标竖向块样式与实心/空心闪烁

- **问题**：`packages/linc/terminal_paint.lx` 一直把终端光标画成 cell 底部 2pt 高的横线，且只有聚焦时的编辑区光标参与 530ms 闪烁定时，终端失焦也没有空心块状态。
- **绘制（`terminal_paint.lx`）**：光标改为竖向长方形块，位于当前 cell 内 `y+1..y+15`（`TERM_CURSOR_H=14`），宽度覆盖 cell（宽字符取 `width * CELL_W`），颜色 `#ebebf0`；实心态填充整块并将块内非空格字符用所在格背景色重画（反显，避免遮挡），空心态分别绘制上/下/左/右 1pt 边框；`terminal_paint_sync(term, bg, cursor_focused, cursor_blink_on)` 计算 `snap_cursor_solid = cursor_focused && cursor_blink_on` 并写入 FNV 签名，内容或实心/空心变化时递增 `terminal_paint_revision`，失焦时相位变化不改签名避免无谓重绘。
- **焦点与闪烁（`editor.lx`/`app.lx`/`view/panels/terminal.lx`）**：`Editor` 新增 `terminal_caret_focused()`（窗口前台且 key、当前终端可见且 `focused`、`model.cursor_visible`、无设置/palette 浮层）；`app.lx` 的闪烁焦点跟踪与 530ms 相位翻转从仅编辑区扩展为 `caret_focused() || terminal_caret_focused()`，焦点切换与键鼠输入仍重置 `cursor_blink_on=true`；`build_terminal_panel` 构造 canvas 前传入终端焦点与全局闪烁相位。失焦或窗口失活时固定画空心长方形。
- **回归**：`interaction_check::check_terminal_cursor_style` 断言聚焦实心块像素量 >70 且覆盖中上部、熄灭相位中心回到面板底色且仅保留边框（高亮像素显著减少）、终端失焦与窗口失活常显空心且不同闪烁相位下光标区域像素完全一致、实心块覆盖字符时出现背景色字形反显像素、DEC 关闭 `cursor_visible` 后光标区域恢复纯背景；验证 `interaction_check=ok` 与 `lx fmt --check`。


## 117. 2026-12-29 文件历史过滤输入框去前缀与面板内点击不再关闭

- **问题**：文件历史面板的过滤输入框沿用命令面板前缀显示孤立的 `> `，容易误解为无意义符号；同时 `app.lx` 的鼠标左键分支在 `is_palette_open()` 时无条件 `close_palette()`，导致点击过滤输入框（或面板内任意位置）直接把整个面板关掉。
- **修复**：`view/panels/palette.lx` 新增 `palette_query_prefix(ed)`，`PALETTE_GIT_HISTORY` 返回空串（不再显示 `> `），其他面板保持原前缀；抽取 `palette_panel_width`/`palette_panel_height` 与 `PALETTE_PANEL_OFFSET_Y=64` 供渲染和命中复用，新增 `palette_panel_contains(ed,width,height,x,y)` 按面板实际矩形（水平居中、`offset_y=64`）判断点击位置；`app.lx` 在 palette 打开时仅点击面板外侧才关闭，点击面板内部（过滤输入框、列表、空白）保持打开。
- **回归**：`interaction_check::check_palette` 断言文件历史 `palette_query_prefix` 为空、命令面板仍为 `> `，并覆盖面板内（含过滤输入框位置 y=72）/左缘外/底缘外命中几何；验证：`lx check packages/linc` 77 passed、`interaction_check=ok`、`model_check=ok`、`lx fmt --check` 干净。


## 118. 2026-12-29 Linc 状态栏左右留白避开窗口缩放热区

- **问题**：状态栏沿用岛式外边距 `ISLAND_MARGIN=6` 作为左右内边距，左侧路径文本与右侧终端/Git 图标贴近窗口底角，正好落在 macOS 窗口四角缩放热区（约 16–19pt）内，用户点击/拖动状态栏边缘时容易误触窗口缩放。
- **修复**：`view/chrome/status.lx` 新增 `STATUS_SIDE_PAD=20.0f32`，状态栏容器左右内边距由 `ISLAND_MARGIN` 改为 `STATUS_SIDE_PAD`；`status_terminal_hit` 与 `status_git_log_hit` 的右缘基准同步改为 `width - STATUS_SIDE_PAD`，侧栏动画快速帧 `view/sidebar/anim.lx::build_anim_status_root` 的左右 padding 也同步使用该常量，保证普通帧/动画帧/命中区域一致；20pt 大于 macOS 约 16–19pt 的底角缩放热区，状态栏文字与图标不再落在热区内。
- **回归**：`interaction_check::check_terminal_island` 断言 `STATUS_SIDE_PAD >= 20` 且右下角缩放热区内（`w-19, h-8`）不再命中终端图标；验证：`lx check packages/linc`、`interaction_check=ok`、`lx fmt --check`。

## 119. 2026-12-29 Palette 过滤输入框聚焦描边/光标与输入卡顿修复

- **问题**：文件历史等 palette 过滤框是手绘 `<rich-spans>` 套普通 `<container bg="${theme.muted}">`，并非 lxui `text-input` 表单控件，因此没有聚焦边框色也没有插入光标；并且每次按键输入明显卡顿。
- **输入框皮肤与光标（`view/panels/palette.lx`/`editor.lx`/`app.lx`）**：Palette 过滤框改用 `lxui::form_control::input_box` 配置化输入框皮肤，聚焦态 1px `theme.accent` 描边、圆角 4、高 30、左右内边距 8、文本 14pt，文件历史空输入显示占位符 `Filter commits`；输入框叠放绝对定位 1pt 光标于文本末尾（命令前缀与查询文本同宽测量 `text_width`，不占布局宽度），`Editor` 新增 `palette_caret_on`，`palette_refresh` 重置为显示，`app.lx` 530ms 相位切换与键鼠输入重置同步驱动闪烁；项目替换的两个输入框按 `replace_field` 切换焦点描边与光标显隐。不改用可编辑 `text-input` 通用控件：Linc 的事件路由由宿主 `Editor` 驱动，palette 保持追加/退格语义，复用 `input_box` 视觉皮肤可与设置面板保持同一聚焦样式。
- **输入卡顿根因与优化（`lxui/paint.lx::paint_shadow`）**：按键仅令输入框局部脏区变化（实测 damage≈12201px²），但 damage 局部重绘会遍历整棵树并对祖先节点 `paint_shadow`，原实现只按整张位图范围扫描阴影 bounds 内约 20 万像素（每像素 4 层 SDF 覆盖率）再由 `blend_pixel` 裁剪掉，导致每次按键都白算整块阴影。现将阴影循环与 `Bitmap.clip_x0..clip_y1` 求交，只计算实际可见脏区像素。headless 1200x800@1x 历史 palette 连打 5 字符实测单次渲染 114ms→14ms（首键）、38ms→4ms（稳态约 9.5 倍提速），像素结果不变。
- **回归**：`interaction_check::check_palette` 新增聚焦描边强调色像素范围断言、光标显示/隐藏相位像素差异断言以及输入后光标重置断言；`docs/pitfalls/linc-palette-shadow-clip-v1.md` 记录测量数据与根因。验证：`lx check packages/linc`、`interaction_check=ok`、`model_check=ok`、`lx fmt --check`。


## 119. 2026-12-29 全局分支菜单搜索框光标垂直居中修复

- **问题**：全局分支菜单顶部搜索框的闪烁光标明显偏下。`tab_bar.lx::tab_menu_overlay` 中文本行盒高度取字号 `fs`（12pt），但光标高 14pt、`top=(14-fs)/2`，该公式实际按 14pt 行盒居中，导致光标在 12pt 行盒中整体向下偏 `(14-fs)/2 = 1pt`（中心偏 2pt）。
- **修复**：`caret_top` 改为以行盒高度 `fs` 为基准：`(fs - 14.0f32) * 0.5f32`，使 14pt 光标在字号行盒内上下对称、与搜索框垂直中心及文本居中一致。
- **回归**：`interaction_check` 分支菜单搜索框用例增加像素扫描断言：光标亮/灭两帧在光标列的变化像素高度 12–14px，且像素中心与搜索框垂直中心（`TAB_MENU_PAD + TAB_MENU_SEARCH_BOX_H / 2`）误差不超过 0.5pt；验证：`lx check packages/linc` 77 passed、`interaction_check=ok`。


## 120. 2026-12-29 分支菜单分组展开/折叠后保留悬停高亮

- **问题**：全局分支菜单中悬停在「本地/远程/标签/最近」分组标题上点击展开或折叠后，该行悬停背景立即消失，需移动鼠标才恢复。原因是 `editor.lx::global_menu_execute` 处理分组动作时显式重置 `global_menu.hover = -1` 且 `global_menu.scroll = 0`，而鼠标未移动不会触发新的 `update_hover`。
- **修复**：分组动作仅切换对应 `*_open` 状态，不再清空 hover 与 scroll；点击行在展开/折叠后仍留在原索引位置，鼠标不动也能继续显示悬停背景，滚动位置也不再跳回顶部（内容高度变化后由 `tab_menu_clamped_scroll` 自动夹取）。
- **回归**：`interaction_check` 分支菜单用例在点击「本地」分组前后设置/断言 `global_menu.hover == local_group_idx`，覆盖展开→折叠→再展开全程 hover 保持；验证：`lx check packages/linc` 77 passed、`interaction_check=ok`。

## 121. 2026-12-29 Palette 输入框选区/快捷操作与选中行圆角内边距

- **问题**：① 过滤输入框只能末尾追加/退格，不支持 Cmd+A 全选、Cmd+Backspace 全部删除、鼠标单击定位、双击选词；② 列表选中行背景铺在文字 span 上，形状是直角紧贴文字的色块，缺少圆角与内边距。
- **输入框选区模型（`editor.lx`/`view/panels/palette.lx`/`keymap.lx`/`app.lx`）**：`Editor` 新增 `palette_caret`/`palette_sel_anchor`（`palette_query` 的 UTF-8 字节偏移，相等即无选区）；`palette_type_text`/`palette_backspace` 支持在光标处插入与按选区替换/删除，新增 `palette_delete_forward`、`palette_select_all`、`palette_delete_all`、`palette_move_caret`、`palette_caret_to`、`palette_mouse_down`、`palette_drag_to`。`keymap.lx` 在 palette 模态打开时优先拦截 Cmd/Ctrl+A（全选查询）、Cmd/Ctrl+Backspace（清空查询，不落到编辑区）；`handle_key` 支持左右方向键、Home/End（Shift 扩展选区）与 Delete。鼠标：`palette_input_kind_at` 与渲染共用面板/输入框几何，单击定位光标、Shift+单击扩展、双击按连续词段选词（字母数字下划线/非 ASCII 为词，标点/空白各自成段）、三击全选、按下拖拽扩选；点击第二个输入框切换项目替换焦点。
- **选区渲染（`view/panels/palette.lx`/`lxui/form_control.lx`）**：`input_box` 底层新增 `input_box_selected(config, text, placeholder, icon, hovered, focused, sel_start, sel_end)`，将选中 UTF-8 片段用 `config.selection_bg`（主题 `theme.selection`）画成富文本 span 背景，其余皮肤不变；光标按 `palette_input_caret_x`（与渲染同一文本宽度口径、相对输入框左缘）定位，点击反算 `palette_query_caret_at_x` 使用同一度量。
- **选中行样式（`view/widgets.lx`/`view/panels/palette.lx`/`view/panels/lsp.lx`）**：`palette_row_widget`/`git_diff_row_widget` 将选中背景从文字 span 移到整行容器：`p=3 pl=8 pr=8`，选中时 `rounded=5` + `bg=theme.selection`，未选中透明但保留相同水平内边距保证文字对齐；行内可用宽度同步按 `pw - 42` 省略，避免内边距增加后长文本溢出。
- **lxui text-input 对拍与补齐**：核查 `lxui/dispatch.lx`/`selection.lx`：`text-input` 原本已支持 Cmd/Ctrl+A 全选、单击定位、Shift+单击/拖拽选区、双击选词（`state.clicks==2` 调 `word_range`）、三击全选；缺少 Cmd/Ctrl+Backspace。现 `Shortcut` 新增 `backspace` 字段与 `Shortcut::command_backspace()`，`dispatch.lx::handle_text_editing` 在非预编辑/非只读时按选区删除，单行无选区删到 0（多行删到行首或上一词），`actions.lx::text_input_handles` 将 Cmd/Ctrl+Backspace 归为文本输入消费。
- **回归**：`interaction_check::check_palette` 新增选区背景像素断言、选中行圆角角落退回面板底色/左边中段与内边距为选中底色的像素断言、全选替换/清空、双击选词/拖拽退格、快捷键路由与点击反算坐标断言；`packages/lxui/examples/stage8_text_input_more` 新增 `cmd_backspace=true` 并同步 `crates/lx/tests/lxui.rs` 预期。验证：`lx check packages/linc packages/lxui`、`interaction_check=ok`、`model_check=ok`、`stage8_selection_remaining` 全行通过。

## 122. 2026-12-30 下拉菜单滚动条贴右缘 2px 且不压内容

- **问题**：全局分支菜单/标签右键菜单等 `tab_menu_overlay` 复用的 `<scroll>` 视口左右各缩进 `TAB_MENU_PAD=6`，滑块再按 lxui 默认距视口右缘 2px，导致滑块实际距菜单右缘 8px，视觉上悬在列表内容右侧、像压着分支 hash。
- **修复**：`packages/linc/tab_bar.lx` 的 `tab_menu_overlay` 将滚动视口从 `left=TAB_MENU_PAD` 延伸到菜单右缘（`w=rect.w - TAB_MENU_PAD`），同时在 `<scroll>` 上加 `pr=TAB_MENU_PAD` 作为滑块槽位，使行内容宽度与改前完全一致、滑块右缘贴菜单右缘仅留 2px；`tab_menu_scrollbar_geom_for` 的视口宽度/起点同步改成同一矩形，保证悬停/点击/拖拽命中与绘制一致。行文本与右侧 hash 保持原位置，滑块槽位位于内容右侧留白中不压字。
- **回归**：`interaction_check::check_global_bar` 的滚动菜单用例断言 `sbg.track_x + sbg.track_w == rect.x + rect.w - 2`；验证：`lx check packages/linc` 77 passed、`interaction_check=ok`、`lx fmt --check` 干净。

## 123. 2026-12-30 分支菜单分词搜索与命中文字高亮

- **公共分词搜索模块**：新增 `packages/linc/token_search.lx`（纯字符串、无界面依赖）：`split_tokens(query)` 按空格/Tab/换行/CR/全角空格切词并保留词内 `.`、`-`、`/` 等标点；`tokens_all_match(tokens, text)` / `query_matches(query, text)` 实现大小写无关（ASCII 折叠）、顺序无关的多词 AND 连续子串匹配；`token_match_spans(tokens, text)` / `query_match_spans(query, text)` 返回按起点排序、合并重叠/相邻区间的 `MatchSpan { start, end }`（UTF-8 字节偏移）供高亮渲染复用。
- **分支菜单接入（`editor.lx`/`tab_bar.lx`）**：`global_menu_push_branch_group` 改为接收 `tokens: &Vec<str>` 并用 `tokens_all_match` 过滤分支/远程/标签，支持如 `sec feat` 命中 `feat/second`；`tab_menu_overlay` 按 `menu.search` 切词后，对普通/分组子项标签调用 `tab_menu_label_widget`，把 `token_match_spans` 命中片段以 `theme.warning` 加粗绘制（禁用项降低透明度），其余文字保持原色，分组标题与右侧 hash 不参与高亮。
- **回归**：`interaction_check::check_token_search` 覆盖切词（连续空白/全角空格/保留 `5.3`）、多词 AND 顺序无关、大小写无关、字节区间排序合并（含中文/重叠词）、多命中；`check_global_bar` 增加 `SEC feat` 过滤断言与搜索态菜单内容区 warning 暖色像素计数 >10 的高亮断言。验证：`lx check packages/linc` 78 passed、`interaction_check=ok`、`lx fmt --check` 干净。

## 124. 2026-12-30 公共分词搜索支持词首缩写与子序列模糊匹配

- **问题**：`token_search.lx` 初版只做连续子串匹配，`flt` 无法命中 `fix-last-time`。
- **匹配优先级**：`tokens_all_match` 对每个非空搜索词依次尝试：① 大小写无关连续子串；② 词段首字母缩写——按文本开头、分隔符（`-`/`_`/`/`/`.`/空格/`:`/`@`/`+`）之后、camelCase 小写转大写边界取词首，例 `flt` 命中 `fix-last-time`、`fb` 命中 `fixBug`；③ 一般子序列逐字符匹配，例 `fx` 命中 `fix-last-time`。多词之间仍是顺序无关的 AND。
- **高亮区间**：连续子串命中整段；缩写命中返回实际匹配到的词首字符区间（`fix-last-time` 的 `f`/`l`/`t` 三处）；一般子序列返回匹配到的逐字符区间；所有区间仍按起点排序并合并重叠/相邻区间。`token_match_spans` 优先检测子串，避免同时出现缩写高亮。
- **回归**：`interaction_check::check_token_search` 增加 `flt`/`FLT`/`fx`/`fb`/`fltx`/`time flt` 及精确字节区间断言；`check_global_bar` 临时注入 `fix-last-time` 分支，断言 `flt` 搜索能列出该分支且菜单内容区出现 warning 暖色高亮像素。验证：`lx check packages/linc` 78 passed、`interaction_check=ok`、`lx fmt --check` 干净。

## 125. 2026-12-30 终端独立岛首次打开过渡动画

- **问题**：用户反馈 Linc 中首次打开终端没有过渡动画；终端独立岛在 `shell.lx` 里直接以最终 `top/height` 瞬时出现，与 Git 日志面板的底边锚定展开不一致，且主编辑岛背景/右列编辑区在终端打开时已经带 `height` 过渡，二者不同步。
- **修复**：`view/shell.lx` 终端可见分支改为与 Git 日志同款声明式 `<transition prop="height, top" duration="${island_dur}" enter="height=0 top=${pb}" enter_duration="170ms" exit="height=0 top=${pb}" exit_duration="170ms" easing="ease-out" key="906">`，其中 `pb = tt + term_h = workspace_height(height)` 为底边；圆角岛背景移到内层 `overflow_hidden` 容器里的绝对定位 `<boxed w_fill h_fill rounded="${ISLAND_RADIUS}"/>` 子节点随高度伸缩（根无圆角，落稳仍走 `clip_direct` 快路径）；终端滚轮滚动条仍在壳层叠加。`island_dur` 在拖拽岛间隙时为 `0ms`，调整终端高度继续跟手。
- **编辑区联动**：`view/layout.lx` 新增 `viewport_lines_for_ed_terminal_expanded(ed, height)`（按未扣终端占位计算行数，保留 Git 日志占位扣减）；`app.lx` 在 `linc_render_custom_into` 中终端展开期间按该函数多渲染底部行并保持滚动位置，动画落稳后（`motion_before && !linc_motion_active()`）与 Git 日志统一回填最终 `viewport_lines_for_ed` 行数并补一帧。
- **回归**：`interaction_check::check_terminal_open_animation` 以 `render_frame_motion_cached` 断言首次打开第一帧 `view_motion_active` 为真；85ms 时上方底边与终端顶边间隙探针为窗口底色、底边已覆盖面板底色；170ms 落稳后间隙闭合、中途探针被面板覆盖、静止帧 `damaged==0`；关闭首帧 active、30ms 间隙探针为窗口底色、170ms 收拢且静止不重绘。
- **验证**：`lx check packages/linc` 78 passed、`interaction_check=ok`、`lx fmt --check` 干净。

## 126. 2026-12-30 终端文本垂直基线与块光标中心对齐

- **问题**：用户反馈终端提示符 `>` 与块光标没有对齐，不确定谁偏。实测真实窗口截图中 16pt cell 顶起算：`>` 绿色墨迹边界中心约 7.0pt，而 1pt 内缩的 14pt 空心/实心光标块中心在 8.0pt——**是文本整体偏高约 1pt**，光标本身处于 cell 中心。根因是 `painter_draw_text_styled` 按 12pt 行盒（基线 `0.86em=10.32pt`）从 cell 顶部顶对齐绘制，而终端 cell 高 16pt，字形墨迹视觉中心自然低于行盒中心。
- **修复**：`packages/linc/terminal_paint.lx` 新增 `TERM_PAINT_TEXT_OFFSET_Y = 1.25f32`（注释说明 12pt 行盒在 16pt cell 的基线补偿），`paint_term_run` 绘制 y 坐标统一加该偏移；光标块几何保持 `TERM_CURSOR_INSET_Y=1` / `TERM_CURSOR_H=14` 不变（中心 8pt），文本墨迹中心由约 7.0pt 移到约 8.25pt，与光标中心误差 <0.5pt。SGR 下划线（cell 底 -3）与删除线（cell 中线 8）仍按 cell 几何绘制，删除线正好穿过居中后的字形中部。
- **回归**：`interaction_check::check_terminal_cursor_style` 末尾新增对齐断言：2x 渲染空白终端输入 `"> "`（`>` 在 cell 0、块光标在 cell 2），扫描 cell 0 前景墨迹 y 边界求中心与 `oy + (TERM_CURSOR_INSET_Y + TERM_CURSOR_H/2)*2` 比较，断言偏差 ≤4px（无头回退位图字形比平台字体略高，补偿后 3px、未补偿 5.5px；平台字体下 <0.5pt）且 `TERM_PAINT_TEXT_OFFSET_Y > 0`；随后恢复空白模型保持原失焦/反显/隐藏断言不变。
- **验证**：`lx check packages/linc` 78 passed、`interaction_check=ok`、`lx fmt --check` 干净；真实 960×600 无头截图终端岛正常。

## 127. 2026-12-30 悬停内联 blame 提示导致终端岛抖动修复（稳定根节点形状）

- **问题**：鼠标悬停代码行行尾 git 内联 blame 时，终端岛会周期性上下抖动。视频逐帧分析显示终端岛顶边在 677px（正常高 180pt）与 790px+ 之间反复移动，即终端 `height/top` 入场动画被不断重播。
- **根因**：`view/shell.lx::build_shell_with_chrome` 在每种覆盖层激活时（设置/全局菜单/标签菜单/编辑右键/内联 blame 提示/插件提示/palette/LSP）都会新建 `<container direction="stack">` 包住 `root` 再返回，无覆盖层时直接返回 `root`。lxui `motion.lx` 的 `<transition>` 轨道身份按节点路径（父 Id + 子 key/序号）派生，覆盖层出现/消失使整棵树的根路径多/少一层，终端岛 `<transition key="906">` 被当成新节点，重新播放入场 `height 0→th`。鼠标扫过多个 blame 区域时覆盖层频繁出现/消失，于是终端反复展开抖动。
- **修复**：`build_shell_with_chrome` 改为**始终返回固定形状的根 stack 容器**：第 0 个子节点固定是基础壳（workspace + 状态栏的带背景 container），覆盖层按原优先级 `if / else if` 追加为后续兄弟节点（仍互斥最多一个）；移除所有提前 `return single(ui\`<container direction="stack">...\`)` 包装。这样基础壳及内部所有 `<transition>` 的节点路径在覆盖层开关和鼠标移动时保持不变，过渡轨道不被重建。
- **回归**：`interaction_check::check_terminal_open_animation` 在终端落稳后依次设置 `inline_blame_hover_hash/text/x/y`（提示出现）、移动 x/y、清空（提示消失），每步调用 `render_frame_motion_cached` 断言 `!view_motion_active(&ms)` 且终端顶部探针 `(tt+8)` 保持面板底色；随后恢复静止帧 `damaged == 0` 并照常执行关闭退场断言。
- **验证**：`lx check packages/linc` 78 passed、`interaction_check=ok`、`lx fmt --check` 干净。

## 128. 2026-12-30 输入框清空按钮（clearable）

- **lxui 配置**：`packages/lxui/form_control.lx::InputConfig` 新增 `clearable: bool`（默认 `true`）；`input_box_selected` 在文本非空且 `clearable` 为真时，在文本后追加 `w_fill` 弹性占位与右侧 `close` 图标，组件只负责视觉，点击由宿主接入。`packages/lxui/examples/form_control_demo` 增加默认值、非空子节点数与 `clearable=false` 断言。
- **Linc 三个输入框接入**：① 分支菜单搜索框 `tab_bar.lx::tab_menu_overlay` 在 `menu.search.len()>0` 时于文本 stack 后显示 16×16 圆角 close 按钮，新增 `tab_menu_search_clear_hit` 按同一右侧内边距算热区；`editor.lx::global_menu_search_click` 优先判定清空热区并调用 `global_menu_delete_all`。② 命令面板/项目替换在 `palette.lx::palette_input_clear_kind_at` 中按主/第二输入框右侧 24pt 热区返回 1/2，`palette_input_widget` 依据实际查询/替换文本非空设置 `cfg.clearable`，`app.lx` 命中热区清空主查询（退出替换字段聚焦）或第二输入框。③ 设置页搜索框复用 `input_box`，`settings.lx::settings_search_clear_hit` 按 `pad_right=9`、`icon_size=13` 推导热区，`app.lx` 命中时调用 `settings_search_set("")` 并保持聚焦。
- **回归**：`interaction_check::check_global_bar` 增加分支清空按钮热区、点击后 search/caret/选区复位与图标像素断言；`check_palette` 增加主输入框清空热区（有内容命中、空内容不命中、中间/左侧不命中）；`check_settings_dialog` 增加设置搜索清空热区断言。验证：`lx check packages/lxui packages/linc` 302 passed、`form_control_demo=ok`、`interaction_check=ok`。

## 129. 2026-12-30 输入框清空按钮悬停反馈

- **lxui 基础**：`InputConfig` 增加 `clear_hover_bg`（默认 `theme.foreground.alpha(0.18f32)`），0.18 不透明度保证深色背景上悬停圆形底色清晰可辨（原 0.10 太淡）与 `clear_hover_color`（默认 `theme.foreground`）；`input_box_selected` 新增 `clear_hovered: bool` 末尾参数，把 `close` 图标包进 `icon_size+4` 的圆形圆角容器，悬停时显示底色并提亮图标色；DSL `input_box(...clear_hovered~: bool=false)` 保持兼容。
- **Linc 三处输入框**：① 分支菜单 `TabMenuState.search_clear_hover` 由 `update_hover` 用 `tab_menu_search_clear_hit` 计算（悬停清空按钮时行 hover 保持 `-1`），`tab_menu_overlay` 按状态切换 16×16 容器背景 `alpha(0.18)` 与图标色 `muted_foreground→foreground`，打开/关闭/编辑查询时复位；② 命令面板/项目替换新增 `Editor.palette_clear_hover`（0/1/2），`app.lx` 普通 `MOUSE_MOVE` 在 palette 打开时按 `palette_input_clear_kind_at` 更新，主/第二输入框清空及 `close_palette` 时复位；③ 设置页新增 `Editor.settings_search_clear_hover`，设置弹窗 `MOUSE_MOVE` 在搜索非空时按 `settings_search_clear_hit` 更新，点击清空或关闭设置时复位。
- **回归**：`form_control_demo` 校验清空 hover 默认配置与三态渲染样式；`interaction_check::check_global_bar` 断言 `global_menu_update_hover` 命中清空按钮时置位且行 hover 为 `-1`、悬停帧在清空区像素变化、移回文本区清除；`check_palette`/`check_settings_dialog` 对比 `clear_hover` 开关前后的清空按钮区域帧像素差异。验证：`lx check packages/lxui packages/linc` 302 passed、`form_control_demo=ok`、`interaction_check=ok`、`lx fmt --check` 干净。

## 130. 2026-12-30 命令面板/文件历史行首选中指示符预留固定槽位

- **问题**：文件历史/命令面板等 palette 列表行原先通过拼接文本前缀 `"> "`（选中）与 `"  "`（未选中）绘制选中指示符；比例字体中 `>` 与空格/字符宽度不同，↑↓ 切换选中时整行文字会左右轻微移动。
- **修复**：`view/widgets.lx::palette_row_widget` 与 `git_diff_row_widget` 将前缀拆成固定宽度槽位容器（宽度按 `text_width("> ", fs, 1.0f32)` 计算，选中画 `>`、未选中留空），标签与右侧提示作为独立 `rich-spans` 放在槽位之后；省略宽度同步扣除槽位宽度。覆盖文件历史、命令面板、快速打开、项目搜索、Git Diff 与 LSP 符号列表，切换选中时标签横坐标保持不变。
- **回归**：`interaction_check::check_palette` 用两行相同提交文本（一行选中、一行未选中）渲染，按列统计前景亮度增量断言两行标签首字起始 x 完全一致；原有省略、选中胶囊与溢出裁剪断言保持通过。验证：`lx check packages/linc --verify-output` 78 passed、`interaction_check=ok`、`lx fmt --check` 干净。

## 131. 2026-12-30 文件历史 Enter 打开 Git 日志面板并定位提交

- **行为**：文件历史 palette（`PALETTE_GIT_HISTORY`）按 Enter 不再只写状态栏；`editor.lx::palette_accept` 按当前过滤后选中行的标签反查 `git_history` 中对应提交的短 hash，关闭 palette 后调用 `open_git_log_for_hash(hash)`，展开底部 Git 日志面板并定位/选中该提交；提示文案同步改为 `Enter: open in Git Log · Esc: close`。
- **短 hash 定位**：文件历史 `git_log` 输出 `%h` 短 hash（7 位），而 Git 日志面板使用完整 hash；`apply_git_log_commits` 的 pending hash 匹配新增前缀命中（`h.starts_with(want)`），命中后以完整 hash 作为 `git_log_selected` 并滚动到对应行、异步加载提交详情。
- **回归**：`interaction_check::check_git_integration` 在真实临时仓库中验证：文件历史筛选 `init` 后按 Enter 立即展开 `git_log_visible`、pending hash 等于选中提交短 hash，异步落地后选中完整 hash、列表滚动到索引 1 且状态栏显示 `Git 日志: <短 hash>`；再次打开未筛选历史移动选中到第二行按 Enter 同样定位到旧提交。验证：`lx check packages/linc --verify-output` 78 passed、`interaction_check=ok`、`lx fmt --check` 干净。

## 132. 2026-12-30 Git 日志定位旧提交与筛选框 IME 输入修复

- **问题 1（定位失败）**：文件历史按 Enter 打开 Git 日志后仍选中最新提交 `cc5be1ea` 而非目标旧提交。根因是日志面板初始只加载 `git log --exclude=refs/stash --all ... -n 200`，真实仓库中 12-28 的旧提交（如 `ac76ed60`、`6d6f21fc`）不在最近 200 条内；`apply_git_log_commits` 的前缀匹配未命中后落入回退分支选中最新的第一条。小仓库回归因总提交数 ≤200 未暴露该边界。
- **修复 1**：`git.lx` 抽出 `git_log_branch_full_format()` 并新增 `git_log_commits_with_target_command(root, branch, limit, target)`：`target` 非空时在最近 `limit` 条日志后追加 `git show -s` 该提交（`|| true` 保证无效/已删除 hash 不破坏正常列表），解析器按完整 hash 去重，目标已在窗口内时不重复；`editor.lx::refresh_git_panels` 读取 `git_log_pending_open_hash` 作为目标传入。旧提交追加进列表后由原有前缀匹配定位、滚动并加载详情。
- **问题 2（筛选框无法输入）**：点击筛选框后 `git_log_filter_focus=true`，但 macOS 中文输入法下键入先走 `EVENT_IME`；`app.lx` 的 IME 分支未区分 Git 日志筛选框，直接 `apply_ime` 给编辑区并把 `editor_focused` 置真，筛选框既不显示 preedit 也收不到 commit。另 `EVENT_KEY` 的 Vim/终端分支也未排除 `git_log_filter_focus`，可能抢走按键。
- **修复 2**：`Editor` 新增 `git_log_filter_preedit` 与 `git_log_filter_ime(preedit, commit)`（提交文本追加进 `git_log_query`，未提交 preedit 暂存显示）；`app.lx` IME 分支在 Git 日志筛选框聚焦时优先路由到 `git_log_filter_ime`，并排除 `editor_focused` 置真、终端/Vim 抢占；`view/git_log.lx` 将查询与 preedit 合并渲染；点击筛选框/打开定位时清空残留 preedit；普通按键输入/退格也清空 preedit。
- **回归**：`interaction_check::check_git_integration` 在临时仓库新增：以 `limit=1` 模拟窗口外旧提交时 target 命令输出 2 条且第二条为目标旧提交、窗口内目标不重复；筛选框聚焦后普通按键 `handle_key_event` 与 IME `preedit/commit` 均写入查询；验证 `lx check packages/linc --verify-output` 78 passed、`interaction_check=ok`、`lx fmt --check` 干净。

## 133. 2026-12-30 Git 日志筛选框迁移到 lxui 输入控件

- **问题**：Git 日志面板筛选框仍为手写 `<container>` + 搜索图标 + 文本 + `▏` 字符光标，未复用 `lxui::form_control::input_box_selected`，因此缺少统一的聚焦 1px 强调色描边、占位符/图标排布及闪烁光标，与 palette/设置搜索框观感不一致。
- **修复**：`view/git_log.lx` 筛选框改调 `input_box_selected`（含 `search` 图标、占位符 `按说明或提交号筛选`、聚焦 `theme.accent` 描边、未聚焦柔和边框/底色），文本合并 `git_log_query + git_log_filter_preedit`；聚焦时在输入控件栈内叠加 1pt 闪烁光标（`Editor.git_log_caret_on` 由 `app.lx::linc_on_tick` 按 `CURSOR_BLINK_MS` 翻转，点击筛选框与输入/退格/IME 变更重置为亮显），光标 x 计入前置图标与间距；`clearable=false` 暂不显示未接入点击热区的清空按钮。
- **回归**：`interaction_check::check_git_panels` 渲染对比未聚焦/聚焦帧确认存在描边与光标像素差异，关闭 `git_log_caret_on` 后光标相位渲染不同，并断言 `git_log_filter_input` 重置光标亮显；验证 `lx check packages/linc --verify-output` 78 passed、`interaction_check=ok`、`lx fmt --check` 干净。


## 134. 2026-12-30 Source Control 侧栏参照 WebStorm 并移除重复分支行

- **布局**：左侧 Source Control 侧栏不再显示顶部分支行（应用顶栏已显示当前分支），`scm_rows` 首行直接是 `SCM_SECTION_CHANGES`；更改分组标题改为 WebStorm 风格「更改 N 个文件」，其后依次为文件行、工作树、储藏与最近提交入口。`HitTarget::ScmBranch` 与 `app.lx` 分支行点击分发同步移除；移除后行索引整体上移，`hit_test` 文件行命中与回归断言同步更新。
- **行内排布**：SCM 行文本从默认 `w_fill` 的 `plain_span_widget` 改为自适应宽度 `status_span_widget`，修复文件状态字母与路径等相邻文本被均分拉伸的问题，状态字母与路径紧凑相邻，更接近 WebStorm 的提交列表观感。
- **回归**：`interaction_check::check_git_panels` 断言 `scm_rows` 首行为 `SCM_SECTION_CHANGES`、第二行为 `SCM_FILE`，第 0 行命中 `ScmStatic`（不再命中分支行），第 1 行命中 `ScmFile(0)`；验证 `lx check packages/linc --verify-output`、`interaction_check=ok`、`lx fmt --check` 干净。

## 135. 2026-12-30 Source Control 侧栏底部提交区（WebStorm 风格）

- **布局**：`view/layout.lx` 新增 `SCM_COMMIT_PANEL_H=110` 等提交区几何常量与 `scm_commit_panel_top`/`scm_commit_input_rect`/`scm_commit_button_rects`；`view/scroll.lx::sidebar_scroll_height_ed` 改取 `sidebar_list_height`，使 SCM 列表滚动视口和滚动条扣除底部提交区高度、不覆盖输入框与按钮。`view/sidebar/children.lx` 在 `sidebar_git` 时以纵向 column 固定上方滚动列表 + 下方提交面板（顶部分隔线 + 8px 内边距）。
- **输入框**：提交信息框多行输入，视觉复用 lxui `Widget::textarea_value`（主题输入框底色/边框、自动换行、选区、IME 预编辑），叠加聚焦/悬停强调色描边与 1px 闪烁光标（因 Linc 尚未接入 lxui dispatch，选区/光标几何由宿主按同一文本宽度口径 overlay）；`Editor` 新增 `scm_commit_msg/scm_commit_caret/anchor/preedit/hover` 等状态与输入、IME、选区、鼠标定位、双击选词、三击全选、拖拽选区和光标逐行移动方法。`keymap.lx::handle_scm_commit_key` 在聚焦提交框时优先处理 Cmd/Ctrl+A 全选、Cmd/Ctrl+Backspace 清空、Cmd/Ctrl+Enter 提交、Esc 失焦、Enter 换行及编辑按键；`app.lx` 同步接入 IME、鼠标悬停、点击/拖拽选区与光标闪烁 tick，并阻止编辑区/终端/Vim 抢占。
- **按钮与提交**：输入框下方同宽平铺「提交」「提交并推送」按钮（复用 lxui `Widget::button` 加悬停蒙层），`HitTarget` 新增 `ScmCommitInput/ScmCommitButton/ScmCommitPushButton`，`view/hit_test.lx` 优先命中提交区。`Editor.scm_commit_submit(push)` 校验空消息/非仓库/无暂存区后调用 `git_commit`，成功后清空输入、刷新 SCM 并写状态 `Committed: <消息>`，`push=true` 时继续调度异步全局推送（状态 `正在推送…` → `已推送到远程`）。
- **回归**：`interaction_check::check_scm_commit_panel` 在临时仓库 + bare remote 上验证 SCM 列表高度扣除提交区、输入框/两按钮 hover 与命中、普通输入、IME、Cmd+A/选区替换/Cmd+Backspace 清空、双击选词与 Esc 失焦，并实际执行一次提交与一次提交并推送（核对本地提交主题、远端提交及状态栏）。验证：`lx check packages/linc --verify-output` 81 passed、`interaction_check=ok`、`lx fmt --check` 干净。

## 136. 2026-12-30 Source Control 提交区迁移到 lxui 文本控件与内建按钮状态

- **控件归属**：提交信息输入框不再在 Linc 维护 `scm_commit_msg/caret/anchor/preedit/caret_on` 及对应编辑方法，`Editor.scm_commit` 直接持有 lxui `TextAreaControl`；文本输入、IME、选区/双击选词/三击全选/拖拽、UTF-8 退格/前删、跨行移动、`Cmd/Ctrl+A`/`Cmd/Ctrl+Backspace` 等全部调用 lxui 控件方法，光标/点击命中几何改由 `text_area::text_area_caret_xy`/`text_area_byte_at` 提供，Linc 只保留 macOS 键码映射与面板布局换算。
- **控件绘制**：`view/sidebar/scm.lx::scm_commit_input_widget` 直接返回 lxui `text_area_control_widget`（复用 `textarea_value` + lxui 内建 focus/hover 描边 + 控件光标）；提交/提交并推送按钮继续使用 lxui `Widget::button`，只写 `hovered` 状态，悬停提亮由 lxui `paint_button` 内建绘制，删除 Linc 侧手工蒙层容器。
- **边界**：Linc 仍未接入 lxui 整树 `dispatch`，平台键码→控件方法的事件适配留在 Linc；控件状态机、几何和视觉已全部收敛到 lxui，后续接入整树 dispatch 时可直接复用同一控件语义。
- **回归**：`interaction_check::check_scm_commit_panel` 按新控件字段更新并保持提交/推送真实仓库断言；新增 lxui `text_area_control_demo` 控件回归（含 focus 描边与按钮 hover 像素断言）。验证：`lx check packages/lxui --verify-output` 226 passed、`lx check packages/linc --verify-output` 81 passed、`text_area_control_demo=ok`、`interaction_check=ok`、`lx fmt --check` 干净。

## 137. 2026-12-30 Linc 其余同步 Git 操作迁到 lxui::task

- **目标**：UI 线程不再同步等待 Git 子进程；启动、保存/外部重载、提交、暂存/取消暂存、diff、文件历史与刷新全部走 `lxui::task` 后台任务，结果在 `poll_async_jobs` 落地。
- **`git.lx` 异步辅助**：新增 `shell_script_command(root, body)`（任意 shell body 末尾附加 `__LINC_EXIT__$?`）、`git_diff_command(root, rel, staged)`（staged 走 `git diff --cached`；非 staged 先跑工作区 diff，为空且未跟踪时回退 `git diff --no-index -- /dev/null rel`）、`git_stage_command`/`git_unstage_command`（无 HEAD 时 `reset` 失败回退 `rm --cached`）、`git_commit_command`、`git_log_command` 及 `parse_git_diff_shell`/`parse_git_stage_shell`/`parse_git_commit_shell`/`parse_git_log_shell`；复用 `git_log_args`/`parse_git_log_output` 保持同步 `git_log` 与异步历史同口径。
- **`editor.lx` 异步状态机**：新增任务键 `GIT_TASK_REFRESH_STATUS/STAGE/COMMIT/DIFF/HISTORY` 与 `git_status_loading`/`git_refresh_notify`/`git_pending_commit_prompt`/`git_pending_scm_commit`/`git_pending_scm_push`/`git_commit_pending*`/`git_stage_pending_*`/`git_diff_pending`/`git_history_pending` 字段；`on_git_refresh_status` 解析 status 后调用 `apply_git_status_pending_actions` 处理「打开提交框」「SCM 提交」等依赖最新暂存区的意图；`on_git_stage`/`on_git_commit`/`on_git_diff`/`on_git_history` 分别回写状态/刷新/关闭或重建浮层；`open_git_status`/`open_git_diff_for`/`open_commit_prompt`/`git_commit_prompt_apply`/`git_stage_selected`/`open_git_history`/`git_refresh_action`/`scm_commit_submit` 改为立即打开 loading 态并提交后台任务，由 `show_commit_palette`/`show_git_history_palette` 在结果落地后完成 UI 切换；`Editor::new`/`refresh_git` 不再同步跑 `git_status`/blame，`refresh_git` 通过 `invalidate_git_blame_cache` 强制后台重载 blame；`cancel_async_jobs` 与 `git_panels_clear` 清理新增 pending 与任务键；新增无头/测试用 `wait_async_jobs(timeout_ms)`。
- **无头 CLI 与回归**：`main.lx --keys` 的 `GitStatus`/`GitDiff`/`GitStage`/`GitCommitPrompt`/`GitHistory`/`GitRefresh`/`GitCommit:<msg>` 在动作/接受后调用 `wait_async_jobs`；`interaction_check` 的 `check_git_integration`/`check_scm_commit_panel`/`check_git_panels`/`check_global_bar` 等补 `pump_editor_async`，覆盖异步落地后的状态、暂存、提交、diff、历史与 SCM 提交/推送行为。
- **验证**：`lx check packages/linc` 81 passed、`interaction_check=ok`、`lx fmt --check` 干净、无头 `--keys GitStatus` 摘要 `git=git feat/linc-git-async-all ~4`。


## 138. 2026-12-30 Linc Go to File（WebStorm Cmd+Shift+O）与双键位方案

- **键位方案精简**：`keys.lx::scheme_ids()` 只保留 `jetbrains` 与 `vscode`，默认方案改为 `jetbrains`（`default_keymap()` 返回 `scheme_keymap("jetbrains")`，原默认表更名 `base_keymap()` 供 VS Code 覆盖）；`normalize_scheme_id` 将 `linc`/`default`/`jetbrains`/`jb`/`intellij`/`idea`/`intellij-idea` 统一为 `jetbrains`，`vscode` 系列归一到 `vscode`；`scheme_title` 为 `JetBrains`/`VS Code`。`jetbrains_overrides()` 设置 Go to File=`mod+shift+o`（并追加同动作兼容别名 `mod+p`）、文档符号=`alt+mod+o`、命令面板=`mod+shift+a`、项目替换=`mod+shift+r`、全部替换=`alt+mod+r`、跳转定义=`mod+b`、切换侧栏=`alt+b`、重命名=`alt+shift+m`、格式化=`alt+mod+l`、悬浮=`alt+mod+h`、诊断=`alt+mod+e`、提交=`alt+mod+m`；VS Code 方案继续基于 `base_keymap()` 应用原 `vscode_overrides()`。
- **Go to File 数据层**：`palette.lx` 新增 `FileQuery`/`parse_file_query(query)` 解析末尾 `:line[:col]`（非法后缀保留为普通查询）、`file_basename`/`file_dir`/`file_match_flags`；评分 `file_token_score`/`file_query_score` 改为文件名优先（全名/前缀/子串 > 文件名 fuzzy > 路径 fuzzy），支持空格分词全部命中，`rank_paths` 排序同步；`command_title("quick_open")` 改为 `Go to File...`，命令提示默认值对齐 JetBrains。
- **空查询最近文件**：`Editor` 新增会话级 MRU `recent_files: Vec<str>` 与 `touch_recent_file`（去重，最多 50 条），`add_loaded`/`switch_to` 更新；`recent_file_items` 过滤已删除及工作区外绝对路径并转相对路径；`palette_refresh` 在 `PALETTE_QUICK_OPEN` 且查询为空（含仅 `:line`）时显示最近文件，无最近回退工作区文件前 200 项。
- **定位与视图**：`palette_accept` 支持 `path:line[:col]`（含绝对路径）打开/切换标签后 `click_at(line-1,col-1)` 定位；`view/widgets.lx::file_palette_row_widget` 提供文件类型图标 + 文件名命中字符 accent 高亮 + 灰色相对目录（按可用宽度省略），不再绘制 `>` 选中指示槽；`view/panels/palette.lx::palette_query_prefix` 对 `PALETTE_QUICK_OPEN` 返回空串（输入框无 `> ` 前缀），面板标题为 `Go to File`，空查询 header 显示 `Go to File · Recent files (N)`；macOS 菜单项改名 `Go to File...`，`Cmd+Shift+O`。
- **列表鼠标交互**：`view/panels/palette.lx::palette_quick_open_row_at(_fields)` 按面板宽高、标题行高、输入框高度、gap 与 22pt 行高命中可见文件下标（考虑列表按选中项滚动后的 start，行间 gap 与非行区域返回 -1）；`Editor` 新增 `palette_hover` 与 `palette_click_quick_open(row)`，`app.lx` 的 `MOUSE_MOVE` 更新 hover 并通过 scalars 版本避免借用冲突，左键点击文件行设置选中并走 `palette_accept` 打开/定位（与 Enter 同口径），`palette_refresh`/`close_palette`/`open_quick_open` 清理 hover；`view/widgets.lx::file_palette_row_widget` 新增 `hovered` 参数，非选中悬停行绘制前景 6% 圆角底色，选中行仍用 `theme.selection`。
- **高亮配色与搜索性能**：用户反馈 Go to File 命中字符颜色不佳且输入偶发卡顿。`view/widgets.lx::file_palette_row_widget` 参考 WebStorm 改为背景块高亮：有查询时未命中文件名用 `foreground.alpha(0.72)`，命中字符在选中/未选中行一律用 `theme.foreground` 文字 + `theme.warning.alpha(0.36)` 暖色背景（`push_span_highlight` 生成带 `background` 的 TextSpan），不再仅靠文字变色区分，也不再按行状态切色。搜索侧 `palette.lx` 新增 `file_query_tokens`/`file_query_score_tokens`/`rank_paths_indexed`，查询解析与分词每键只做一次，排序直接使用预计算的小写路径与 basename 列表；`Editor` 新增 `palette_all_low`/`palette_all_base_low` 并在 `open_quick_open`/缓存长度失配时通过 `palette_rebuild_file_index` 重建，避免每次按键对全部候选重复 `to_lower`/拆分文件名/构造分词向量；`rank_paths` 保留为无索引包装。
- **高度与滚动条**：Go to File 面板高度按结果数在 8~14 行之间伸缩（上限受 `height - 96` 与最小 140 约束）；结果超过可视行时列表改用 `lxui::dsl::scroll` 承载，`scroll_y` 传独立滚动偏移并显式 `scroll_extent` 指定完整内容高度，滚动条贴面板右缘 2pt、常态宽 6pt；`Editor` 新增 `palette_scroll_row` 与 `palette_scroll_hot`/`palette_scroll_dragging`/`palette_scroll_grab`，`view/panels/palette.lx` 新增 `palette_quick_scrollbar_geom/hover/press/drag/release` 复用 lxui `scrollbar_geom_vertical` 与 `ScrollbarInteraction` 状态机；`app.lx` palette 分支接入滚动条 hover、轨道按下/拖拽（`scroll_drag_mode=8`）与松开，滚动后选中项夹到可视范围，键盘 ↑↓ 仍自动调整滚动行；`palette_quick_open_row_at(_fields)` 与动态面板高度/行命中共用独立滚动几何。
- **回归**：`interaction_check` 更新为 JetBrains 默认键位与双方案（命令面板 `⇧⌘A`、侧栏 `⌥B`、项目替换 `⇧⌘R`、快捷键 51 项），新增 `parse_file_query`/`file_basename`/`file_dir`/`file_match_flags`/文件名优先排序/多词过滤/空查询 MRU 顺序/`palette.lx:2:1` 打开已有标签并定位到 `cursor(line=1,col=0)`/Go to File 可见行命中（含 gap、越界、输入区）与 hover 渲染像素差异/点击第 2 行打开文件/`rank_paths_indexed` 大小写无关索引排序与缓存一致性断言；验证 `lx check packages/linc` 84 passed、`interaction_check=ok`、`lx fmt --check` 干净。同步 `packages/linc/README.md`、`.agents/TASKS.md`、`PROGRESS.md` 421。

## 139. 2026-12-30 Source Control 提交区按钮缩小一档并改为固定宽度默认按钮

- **按钮档位与类型**：`view/sidebar/scm.lx::scm_commit_button_widget` 的「提交」「提交并推送」按钮改用 lxui `.small()` 小号 **default** 按钮（不再是 primary 主按钮；高度取主题 `control_height_sm=24`、12pt 字号、4px 圆角），与侧栏紧凑布局一致。
- **固定尺寸与几何同步**：`view/layout.lx` 新增 `SCM_COMMIT_BTN_W = 84`（侧栏过窄时等比收缩避免溢出），`scm_commit_button_rects` 改为固定宽度左对齐排布，不再按输入框宽度平分拉伸；同步 `SCM_COMMIT_BUTTON_H` 26→24、`SCM_COMMIT_PANEL_H` 110→108，使按钮绘制尺寸、行容器、命中矩形与提交区占位一致。
- **回归**：`interaction_check::check_scm_commit_panel` 增加 `SCM_COMMIT_BUTTON_H == 24`、`SCM_COMMIT_BTN_W == 84`、固定宽度与左对齐起始位置断言；`lx check packages/linc` 86 passed、`interaction_check=ok`、`lx fmt --check` 干净。


## 140. 2026-12-30 暗色主题主色改为亮蓝

- **调整**：`packages/linc/theme.lx` 新增 `dark_theme()`，在 `Theme::dark()` 基础上把暗色主色从 `#3b82f6`（深灰面板上偏暗发闷）改为亮蓝 `#2684FF`，同步 `accent_hover=#4a97ff`、`accent_active=#1c6fe0`、`ring=#2684FF@40%`、`selection=#2684FF@32%`；亮色主题与高对比度主题保持不变。
- **回归**：`interaction_check::check_theme_config` 增加暗色主色/hover/active/ring/selection 颜色断言；验证 `lx check packages/linc --verify-output` 86 passed、`interaction_check=ok`。

## 141. 2026-12-30 暗色默认按钮与多行文本框边框提亮

- **调整**：`packages/linc/theme.lx::dark_theme()` 把暗色 `border` 从 `#2e2e33` 提亮为 `#3f3f46`、`border_strong` 从 `#46464e` 提亮为 `#52525b`。lxui 默认按钮与多行文本框（`paint.lx::button_look` / `paint_input_box_state`）基础边框使用 `theme.border`，提亮后轮廓更清晰，hover/active 强边框同步提亮一档；亮色与高对比度主题保持不变。
- **回归**：`interaction_check::check_theme_config` 增加暗色 `border`/`border_strong` 颜色断言。

## 142. 2026-12-30 侧栏最小宽度提高到 200

- **问题**：侧栏最小宽度原为 140，Source Control 提交区两个固定宽度按钮按可用宽度等比收缩后仅约 56pt，「提交并推送」文字放不下被裁切。
- **调整**：`packages/linc/view/layout.lx::SIDEBAR_MIN_W` 从 140 提高到 200（与默认宽度一致），可容纳 `2*84 + 4 + 2*8 + 2*4 = 196` 的提交按钮行与内边距；按钮固定宽度 84pt 不再在最小宽度下被压缩，亮色/暗色主题共用。同步更新侧栏尺寸注释。
- **回归**：`interaction_check::check_scm_commit_panel` 在 `SIDEBAR_MIN_W` 下断言两个按钮仍保持 `SCM_COMMIT_BTN_W = 84pt`；验证 `lx check packages/linc --verify-output`、`interaction_check=ok`、`lx fmt --check`。

## 143. 2026-12-30 侧栏折叠按钮图标尺寸与左侧图标统一

- **调整**：`packages/linc/view/chrome/controls.lx` 新增 `CHROME_TOGGLE_ICON_SIZE = 15.0f32`，`packages/linc/view/chrome.lx` 折叠按钮图标 `size` 从 16 改为 `CHROME_TOGGLE_ICON_SIZE`，与左侧「文件 / Git」分段滑块图标（`SEGMENTED_SLIDER_ICON_SIZE = 15`）保持同一视觉尺寸；按钮容器仍为 `CHROME_TOGGLE_SIZE = 24`，命中与定位不变。
- **回归**：`interaction_check::check_immersive_chrome` 断言 `CHROME_TOGGLE_ICON_SIZE == 15`。

## 144. 2026-12-30 侧栏折叠按钮图标按视觉配平放大到 18pt

- **调整**：`packages/linc/view/chrome/controls.lx::CHROME_TOGGLE_ICON_SIZE` 从 15.0f32 调整为 18.0f32。虽然与左侧「文件 / Git」分段滑块图标物理尺寸同为 15pt，但 `sidebar` 折线图标内部留白更多，视觉上仍偏小；放大到 18pt 后与左侧图标视觉体量接近。按钮容器仍为 `CHROME_TOGGLE_SIZE = 24`，命中与定位不变。
- **回归**：`interaction_check::check_immersive_chrome` 断言 `CHROME_TOGGLE_ICON_SIZE == 18`。

## 145. 2026-12-30 Go to File 缩放关闭、空行图标与阴影修复

- **缩放关闭**：`app.lx::linc_on_event` 在 `EVENT_RESIZE` 且尺寸确实变化时，除关闭 Find in Files 外，若 `palette_kind == PALETTE_QUICK_OPEN` 则调用 `close_palette()` 立即关闭 Go to File 浮窗，降低拖动缩放绘制负担。
- **空槽位图标**：`view/widgets.lx::file_icon_slot_widget` 对空槽位（`mono/name` 均为空）输出不可见占位子节点，不再渲染默认文件图标，消除「只有图标没有文件名」的空行。
- **去阴影**：`view/panels/palette.lx` 仅 Go to File 面板去掉 `.shadow(24, 8, ...)`，保留描边/圆角/背景；其他命令面板保持原样。
- **回归**：`interaction_check` 增加空槽位背景色断言；无头 `--keys QuickOpen` 截图核对；`lx check packages/linc`、`lx fmt --check` 通过。


## 146. 2026-12-30 分支 ahead/behind 徽标（参考 WebStorm）

- **目标**：当本地分支有未推送提交（ahead）或 upstream 有新提交（behind）时，参考 WebStorm 在全局顶栏当前分支胶囊与分支下拉菜单项上显示绿色上箭头 + 数字 / 蓝色下箭头 + 数字。
- **数据**：`packages/linc/git.lx::GitBranchInfo` 新增 `ahead`/`behind`。`git_branch_menu_refs_command` 在原有一次子进程内追加 `__LINC_REFS_AHEAD_BEHIND__` 段，对每个本地分支用 `git rev-list --left-right --count <branch>...<upstream>` 计算数量（无 upstream 为 0）；解析时回填本地分支，最近分支复用对应本地/远程条目的计数。`editor.lx` 分支菜单项把 `b.ahead/b.behind` 传入 `TabMenuItem`；`on_global_project_push` 成功后同时刷新分支引用。
- **渲染**：`packages/linc/tab_bar.lx::tab_menu_margin_badge` 在分支标签右侧绘制 11pt `arrow_up`/`arrow_down` + 11pt 数字（ahead 用 `theme.success` 绿色，behind 用 `theme.accent` 蓝色）；`TabMenuItem` 新增 `ahead`/`behind` 字段（默认 0，其余菜单项不显示徽标）。`packages/linc/view/chrome/global_bar.lx` 当前分支胶囊同样渲染两枚徽标，按数字宽度动态加宽胶囊并计入标签截断可用宽度，避免顶栏溢出。
- **回归**：`interaction_check::check_global_bar` 增加 `parse_git_branch_menu_refs_shell` ahead/behind 解析用例、顶栏分支胶囊加宽与绿/蓝像素断言、分支菜单项字段与行内绿/蓝像素断言。

## 147. 2026-12-30 FPS HUD 左右内边距对齐

- **根因**：等宽普通文本绘制（`paint_text_styled`）额外加 1px 字素间距，但固有宽度测量未计入，导致 HUD 胶囊宽度少算 `(字符数-1)px`，右侧内边距被文字挤掉。
- **修复**：`packages/lxui/widget.lx::text_intrinsic` 对 `mono` 采用 `spacing + 1` 同口径；`hud.lx::hud_pill_size` 与 `packages/linc/view/layout.lx::hud_pill_w` 用 `text_width_spaced(..., 1.0)` 计算宽度。`hud_demo` 增加左右内边距对称回归断言。


## 148. 2026-12-30 最近项目菜单支持删除历史记录

- **交互**：顶栏项目菜单的最近工作区行悬停时，行尾右侧显示 20pt × 删除按钮；指针移到 × 上时按钮呈危险色底色与图标反馈。点击 × 只从最近项目历史中移除对应项并写回 `<data_dir>/recent_workspaces.json`，不打开该项目，菜单保持打开便于连续删除；点击行主体仍按原逻辑打开项目/仅关闭当前项目。
- **通用菜单能力**：`packages/linc/tab_bar.lx::TabMenuItem` 新增 `delete_action: i32`（默认 0），`TabMenuState` 新增 `remove_hover` 状态；`tab_menu_delete_zone` 统一绘制热区（行右缘 pr10 内的 20pt 区域）与命中逻辑，`update_hover` 更新 `remove_hover` 反馈，`action_at` 命中删除热区时返回 `delete_action` 而非整行 `action`。
- **数据与动作**：`packages/linc/recent.lx` 新增纯函数 `recent_workspaces_without(list, root)`；`packages/linc/editor.lx` 新增 `GLOBAL_MENU_ACT_RECENT_DELETE_BASE = 20000`，项目菜单最近项携带该动作码，`global_menu_execute` 移除内存项并调用 `recent_workspaces_save` 持久化，同时更新状态栏提示并保持菜单打开。
- **回归**：`interaction_check::check_global_bar` 增加 `recent_workspaces_without` 纯函数断言、最近项 `delete_action` 断言、行尾 × 热区 hover/动作码断言（左侧仍返回打开动作）及危险色像素断言；`lx check packages/linc --verify-output` 86 passed、`interaction_check=ok`、`lx fmt --check` 通过。


## 149. 2026-12-30 打开项目确认框（参考 WebStorm，去掉「附加」）

- **交互**：点击非当前最近项目或菜单「打开文件夹」选择目录后，默认弹出居中模态确认框「打开项目」，文案为「可以在新窗口中打开项目，或替换当前窗口中的项目。您想如何打开项目？」。底部按钮为「取消 / 新窗口(W) / 此窗口(T)」，「此窗口(T)」为蓝色主按钮，「新窗口(W)」带默认焦点环；不提供「附加」按钮。左侧「不再询问(D)」勾选后记住本次选的模式到配置 `open_project_mode`（`ask` / `new_window` / `this_window`，默认 `ask`）；之后直接按记住的模式打开。支持鼠标悬停反馈，快捷键 `Esc` 取消、`W`/`Enter` 新窗口、`T` 此窗口、`D` 切换不再询问；模态期间屏蔽底层鼠标、滚轮与 IME 输入。
- **实现**：新增 `packages/linc/open_project.lx`（模式常量、确认框几何、`open_project_dialog_hit_at` 命中、按钮/复选框/卡片/遮罩动作码）；`packages/linc/view/panels/open_project_dialog.lx` 用 lxui `Widget::button` / `Widget::checkbox` 渲染确认框，遮罩压暗背景；`config.lx` 增加 `open_project_mode` 解析与 `save_open_project_mode_config`；`editor.lx` 增加确认框状态、`request_open_project` 统一入口、`open_project_dialog_click` 与已记住模式下的直接打开；`app.lx` 增加模态事件路由与 `linc_switch_project_window` 同窗口原地替换（先 `session_flush` 保存旧项目会话，再 `linc_shutdown` 清理旧插件/终端/LSP，重新 `Editor::new(root)`、加载配置与会话、重启 watcher/插件/LSP）。`view/shell.lx`、`view/hit_test.lx` 新增 `HitTarget::OpenProject(i32)` 模态保护。
- **回归**：`interaction_check::check_open_project_dialog` 断言配置解析/持久化、卡片与按钮几何/命中、最近项目/打开文件夹进入确认框、hover 像素变化、取消/勾选/此窗口动作与不弹框直接替换、当前项目行保持只关菜单；`lx check packages/linc --verify-output` 88 passed、`interaction_check=ok`、`lx fmt --check` 通过。

## 148. 2026-12-30 LX 作为 Linc 内置语言能力（免配置 LSP）

- **自动启用**：GUI 打开未显式配置 `lsp` 的 LX 项目（`uses_lx_language()`：工作区根 `lx.toml`、根树 `.lx` 文件或已打开 `.lx` 文档；远端项目不自动启用）时，`main.lx` 用 `config::resolve_lsp_command` 解析出内置 `lx lsp --stdio`，经 `run_window` 的 `boot_lsp` 启动；切换项目窗口时 `linc_switch_project_window` 重新解析并重启 LSP。
- **优先级与关闭**：`Config` 新增 `lsp_set` 标记配置文件是否显式写过 `lsp`；非空自定义 `lsp`/CLI `--lsp` 优先，显式 `null`/`""` 关闭自动启用，未配置且 LX 才用内置；非 LX 项目保持不启动。
- **可执行文件发现**：`crates/lx/src/main.rs::run_exe` 为被运行的 LX 程序注入 `LX_BIN=current_exe()`；`builtin_lx_lsp_command()` 依次使用 `$LX_BIN`、`$LX_REPO/target/debug/lx`、`$LX_REPO/target/release/lx`，最后回退 PATH 中 `lx lsp --stdio`，并对路径做 shell 单引号转义。
- **验证**：`interaction_check` 覆盖默认配置/LX 启用、显式 null/空串关闭、自定义覆盖、`uses_lx_language` 的 `lx.toml`/已打开 `.lx`/非 `.lx` 判定；真实 GUI 启动临时 LX 项目观察到 `target/debug/lx lsp --stdio` 子进程；`lx check packages/linc` 89 passed、`interaction_check=ok`、`cargo test -p lx --test linc lsp` 通过。无头模式仍仅使用显式 `--lsp`，保持既有 CLI 摘要与测试语义。


## 150. 2026-12-31 Linc 内存诊断模式与重启能力

- **配置与开关**：设置 → 调试新增「内存诊断模式」开关，持久化到用户配置 `~/.linc/config.json` 的 `memory_inspect`（默认 `false`，非法值报 `memory_inspect must be a boolean`）；`save_memory_inspect_config` 补丁式写回保留其它字段。开关切换后若与当前进程实际状态不同，弹出「立即重启 / 稍后」提示框。
- **启动与实际态分离**：`main.lx` 在 `Editor::new` 前读取配置并调用 LX 运行时内建 `inspect_enable()`，返回值写入 `ed.memory_inspect_active`；`ed.memory_inspect` 保存配置期望值。仅 `memory_inspect_active` 为真时右上角设置按钮左侧显示警告图标，保证“刚改配置未重启”不显示、运行中关闭未重启仍保留提示；切换项目窗口时保留 `memory_inspect_active`。
- **警告图标与弹窗**：`view/layout.lx` 新增 `top_debug_warn_visible` / `top_debug_warn_left(ed, width)` / `top_debug_warn_hit`，按当前界面模式按钮宽度定位并在设置按钮左侧占一格；运行按钮 `top_run_left_ed` 与 HUD 避让 `top_hud_right` 同步计入警告位。hover 显示性能影响 tooltip（`CHROME_HOVER_DEBUG_WARN = 9`）；点击弹出 440×176 说明框，可关闭诊断模式并转入重启提示，模态期间吞掉底层鼠标/键盘/IME/滚轮事件。
- **运行时诊断计数**：LX 运行时新增内建 `inspect_enable(): bool` / `inspect_active(): bool`（默认关闭）；开启后对 `malloc/calloc/realloc` 与 GC 分配路径做原子累计（次数与字节数），进程退出时向 stderr 输出一行 `lx inspect: allocs=... bytes=... gc_live=... gc_committed=... gc_peak=... gc_runs=...`。当前仅提供分配计数与 GC 汇总，按对象类型枚举堆与线程栈扫描为后续扩展。
- **Linc 重启**：`lxpf::process::proc_restart_self(argv)` 通过 `fork` 子进程 `setsid` + `execv` 当前可执行文件和原用户参数启动新进程，返回新 pid（失败 -1 并写 `proc_last_error`）；Linc 正常退出路径写会话/备份并清理终端/插件/LSP 后置 sentinel `__LINC_RESTART__`，主入口据此调用 `proc_restart_self` 并结束旧窗口。
- **回归**：`interaction_check::check_memory_inspect_mode` 覆盖配置解析与补丁式写回、调试页几何与命中、重启提示、警告弹窗动作、HUD 让位、开关/关闭状态机与弹窗渲染；同步 `docs/tutorial/22.reference.md`、`packages/linc/README.md`、`PROGRESS.md`、`.agents/TASKS.md`。


## 151. 2026-12-31 Source Control 工作树/储藏折叠与提交信息 placeholder 字号

- **折叠与贴底**：`Editor` 新增 `scm_worktrees_collapsed` / `scm_stash_collapsed`（默认均 `true`）；`view/sidebar/scm.lx::scm_rows` 仅在展开时生成子行；分组头增加 `chevron_right` / `chevron_down` 折叠箭头。`hit_test.lx` 新增 `HitTarget::ScmSection(kind)`，`app.lx` 点击分组头调用 `Editor::scm_toggle_section` 切换展开状态。`scm_list_top_pad(ed,height)` 在 SCM 内容不足一屏时返回 `sidebar_list_height - 内容高度`，`view/sidebar/children.lx` 在列表顶部插入同高占位，`view/sidebar/rows.lx` 命中同步扣除占位，使折叠后的分组紧贴提交信息输入框上方；内容超高时占位为 0，保持正常滚动。
- **placeholder 字号**：`packages/lxui/widget.lx` 新增 `Widget.placeholder_size`（默认 0 = 14pt），`paint.lx::paint_input_text` 仅在为空时用定制字号绘制 placeholder；`text_area_control.lx` 新增 `text_area_control_widget_with_placeholder_size`，`dsl.lx::textarea` 同步支持 `placeholder_size`。Linc `SCM_COMMIT_PLACEHOLDER_SIZE = 12.0f32`，提交信息输入框 placeholder 改用 12pt，与侧栏 11~12pt 文本协调，输入后的正文仍为 14pt。
- **回归**：`interaction_check::check_scm_commit_panel` 断言默认折叠、分组头 `ScmSection` 命中、展开/收起与行数变化、内容底部贴合提交区、展开后工作树行 `ScmWorktree` 命中、placeholder 常量；`text_area_control_demo` 断言 placeholder 字段透传与 DSL 写法；`lx check packages/linc --verify-output` 95 passed、`interaction_check=ok`、`text_area_control_demo=ok`。


## 152. 2026-12-31 Source Control 图标列左对齐

- 展开后的工作树/储藏子项图标去掉额外 14pt 左缩进，统一使用 `SCM_ICON_COLUMN_PAD = 6.0f32`，与分组头折叠箭头及最近提交图标落在同一条左对齐线上；文件状态行保留 14pt 缩进。`interaction_check::check_scm_commit_panel` 增加常量断言。


## 153. 2026-12-31 Source Control 树形缩进与整行宽度利用

- 工作树/储藏子项使用 `SCM_CHILD_ROW_PAD = 24.0f32`，相对顶层分组头（`SCM_ICON_COLUMN_PAD = 6.0f32`）明显缩进，子项图标与分组头文字起始列对齐，突出树形层级。
- `scm_row_content_w` 根据 `sidebar_width(ed)` 扣除侧栏与行内边距计算可用宽度；文件路径、工作树分支、储藏标签、最近提交标题改用 `ellipsize_px` 按真实字宽省略，并为右侧标签/日期预留宽度，避免固定字符数导致内容在宽侧栏下过早截断、宽度未占满。顶层分组箭头与最近提交保持左对齐，子项缩进后与父级文字对齐。


## 154. 2026-12-31 Source Control 更改头置顶与空状态居中

- 调整 Source Control 列表为三段布局：首行「更改 N 个文件」固定在列表顶部；中部为可伸缩区域，无更改时「暂无待提交的更改」/「加载中…」横向纵向居中占满空白，存在文件时容纳文件列表（不足一屏时插入底部留白）；工作树/储藏/最近提交继续贴底紧邻提交信息输入框。
- 几何辅助更新：`scm_middle_avail_height` 计算中部可伸缩高度，`scm_bottom_sections_top` 计算底部分组顶部位置，`scm_row_index_at_rel` 统一视口行命中换算（空状态任意点命中静态行，留白 spacer 返回 -1），移除旧的 `scm_list_top_pad` 整体顶推。`interaction_check::check_scm_commit_panel` 增加空列表场景的置顶/居中/贴底断言。


## 155. 2026-12-31 Git 徽标不遮图标与中文路径显示

- `lxui::segmented_slider` 的 `badge_color` 圆点从“叠在图标右上角”改为内容行内独立槽位：圆点 5pt，排在图标/文字之后并留 2pt 间距，保证不遮挡原图标；图文项宽度仍可容纳（17+4+文字+4+5）。Linc Git 改动绿点随控件自动生效。
- `git.lx::git_status` 与异步 `git_status_command` 调用 `git status` 时统一加 `-c core.quotepath=false`，中文文件名按 UTF-8 原样输出，Source Control 列表与后续 diff/暂存不再出现八进制转义名。


## 156. 2026-12-31 暗色主题主色调暗一档

- 用户反馈 `#2684FF` 偏亮，`theme.lx::dark_theme()` 将暗色主色改为 `#1F73E0`（同色相略压暗），并同步 `accent_hover=#3585E8`、`accent_active=#185CB8`、`ring=#1F73E0@40%`、`selection=#1F73E0@32%`；活动栏 Git 徽标、文件树改动标记、标签页修改状态与控件聚焦描边随 `theme.accent` 一起变化，亮色/高对比度主题不变。`interaction_check::check_theme_config` 更新颜色断言。


## 157. 2026-12-31 暗色主色对齐上游 Winc

- 核对上游仓库 `DEEIX-AI/Winc` 的 `crates/winc-theme/src/palettes.rs`：暗色主题「墨蓝」`accent=#548AF7`（给细线、图标和链接字用），填充强调色 `accent_fill=#3574F0`；亮色「晴空」`accent=#3574F0`。
- Linc 当前只有单一 `theme.accent`，暗色主题改为采用 Winc 的 `accent=#548AF7`，并派生 `accent_hover=#6B9AFA`、`accent_active=#3F72D8`、`ring=#548AF7@40%`、`selection=#548AF7@32%`；活动栏 Git 徽标、文件树改动标记/蓝点、标签页修改状态、聚焦描边随之统一变化，亮色/高对比度主题不变。`interaction_check::check_theme_config` 同步断言。


## 158. 2026-12-31 文件树含改动文件夹名称变色

- `view/sidebar/children.lx` 在文件树行渲染中，文件夹若 `git_dir_has_changes` 为真，名称文字使用 `theme.accent`（修改蓝），与右侧蓝点及子文件 Git 状态色保持一致；无改动文件夹维持普通前景色，文件夹图标颜色不变。`interaction_check::check_git_change_indicators` 增加文件夹名称区域蓝色像素断言。


## 159. 2026-12-31 文件树被 .gitignore 忽略项变灰

- 参考上游 Winc（`git status --ignored=matching` 收集忽略路径，文件树用 `text_dim` 绘制忽略项）：`packages/linc/git.lx` 的 `git_status` 与 `git_status_command` 增加 `--ignored=matching`；`GitStatus` 新增 `ignored: Vec<str>`，解析 `!! path` 行并去掉目录结尾 `/`，不计入 `files`；新增 `git_path_ignored(st, rel_path)` 判断路径自身或任意层父目录被忽略。
- `packages/linc/view/sidebar/children.lx` 文件树名称着色优先级：Git 改动色（含含改动文件夹的 `theme.accent`）> 被忽略（`theme.muted_foreground` 灰）> 普通前景色；忽略目录内展开出的后代文件同样变灰。`interaction_check::check_git_change_indicators` 增加忽略文件夹/子文件渲染断言，并补充 `!!` 解析与祖先匹配断言。


## 160. 2026-12-31 Git porcelain 引号路径还原

- 问题：`git status --porcelain=v1` 即使带 `core.quotepath=false`，对含空格/特殊字符的路径仍会包裹双引号（例如 `!! "更换 LINQ logo 为相关图标.miora"`），导致 `git_path_ignored` 与 `rel_to_root` 路径不匹配、这类被忽略文件不变灰。
- 修复：`packages/linc/git.lx` 新增 `unquote_git_path`，对 `!!` 忽略路径和普通状态路径（含重命名 `->` 右侧）先剥离双引号并还原常见 C 转义（`\"`、`\\`、`\t`、`\n`、`\r`），再去除忽略目录尾斜杠；`interaction_check` 增加中文+空格文件名、含空格忽略目录及子文件、带空格修改文件路径的解析与匹配断言。


## 161. 2026-12-31 诊断展示改为 WebStorm 风格：代码内精确着色 + 悬停详情

- 问题：语法/语义错误原先只在行号栏画 `✕`/`!`/`·`，代码本身没有定位提示，且悬停只请求 LSP hover，无法直接查看诊断详情。
- 行号栏取消诊断符号：`view/editor.lx::build_editor_pane` 将每行 `CodeGutterRow.diagnostic` 置 0；`lxui::code_editor` 的行级诊断槽能力保留给通用控件。
- 代码内按诊断精确区间着色：`view/editor.lx` 对当前活动文档 `active_diagnostics()` 逐条处理，跨行范围按行截取，UTF-16 列经 `cp_col_from_utf16` 转码点、`Document.buffer.byte_col` 转字节；`recolor_span_range` 拆分语法 `TextSpan`，error=`theme.danger`（红）、warning=`theme.warning`（黄）、info=`theme.accent`（蓝）、hint=`theme.muted_foreground`，并加实线下划线；零宽诊断至少给当前字符着色；IME 预编辑行不重着色。
- 悬停显示诊断详情：`Editor.diagnostic_hover_text_at(line,col)` 按缓存诊断查找覆盖位置，合并为 `[错误]/[警告]/[信息]/[提示] message (code)` 多行文本；`set_mouse_hover` 在诊断区间内（即使落在标点/空白）也接受悬停，`lsp_tick_mouse_hover` 命中诊断时直接填入 `lsp_hover`/`lsp_hover_from_mouse` 并触发重绘（`lsp_tick` 传播返回值），不请求语言服务器 hover；非诊断位置仍走原 LSP hover。
- 悬停卡 `view/panels/lsp.lx::build_mouse_hover_tip` 改用 `lxui::linebreak::wrap_text` 按 64 字素换行、最多 10 行、宽度 480，避免较长错误信息被 52 字 `ellipsize` 截断。
- 回归：`interaction_check::check_lsp_editor_integration` 断言 `diagnostic_hover_text_at(0,0)` 含 `[错误] changed`、模拟鼠标悬停后 `lsp_tick_mouse_hover` 返回 true 且 `lsp_hover` 含消息/code、悬停卡渲染不崩溃、`clear_mouse_hover` 清理，以及诊断区间外返回空；真实 Linc 打开语法错误文件确认 `;` 处红色下划线、行号栏无红叉。
