# Linc

`linc` 是在 `packages/linc/` 中用流星语言复刻 [DEEIX-AI/Winc](https://github.com/DEEIX-AI/Winc) 桌面代码编辑器的包。界面全部使用 `ui` DSL 编写（`view.lx` 不含 `Widget::*`/`Style::*` 直接构造），输入/窗口/呈现走 `lxpf`，渲染与布局走 `lxui`。上游基线为 `dev` 分支 `835384e`。

Linc 取自 lx + Winc（L + INC），是用 lx 实现的 Winc 复刻编辑器。

## 架构与数据流

```text
命令行入口 main.lx
   │ 解析文件/目录、--headless、--root、--query、--open、--keys、--out、--width/--height、--theme、--config、--lsp、--remote/--ssh-prog、--shell、--vim/--terminal
   ▼
Editor（editor.lx）───────────────┐
   │ 持有 Workspace / Vec<Document> / 视口 / 剪贴板 / 查找、命令面板与项目搜索/替换状态
   ├─ document.lx / text.lx / selection.lx / editing.lx
   ├─ search.lx / syntax.lx / workspace.lx / palette.lx / keys.lx / config.lx / theme.lx / fileio.lx / watcher.lx / lsp.lx / git.lx / preview.lx / terminal.lx / session.lx
   ├─ terminal_panel.lx（PTY 面板）/ vim_state.lx+vim.lx（Vim 模式）/ plugin_state.lx+plugin.lx（插件宿主）/ remote.lx（SFTP/SSH 工作区）
   │
   ├─ 默认 GUI 模式：app.lx 通过 lxpf 开窗口、等事件
   └─ --headless 无头模式：view.lx 用 ui DSL 描述壳布局并绘制到 Bitmap → PNG / 摘要
         │ 键盘：lxpf::input（键码/UTF-8 文本/修饰键/IME 预编辑与提交）→ keymap.lx / Editor
         │ 鼠标：hit_test_in / hit_test_in_height / editor_pos_at_in / editor_drag_pos_at_in 拖拽选区（按字形宽度定位、选区背景高亮、拖出上下边缘自动滚动）/ 滚动条点击与拖拽 / 滚轮（按指针区域分流侧栏与编辑区）/ resize 事件
         │ 绘制：view.render_frame → lxpf::present::present_frame_rgba
```

- `view.lx` 负责窗口壳（岛式浮起面板：窗口深色底上左边侧栏岛 + 右边主编辑岛，终端打开时其下方再浮出第三块独立的终端岛，圆角 6、外边距与岛间距各 6，状态栏在两岛外底部；`build_chrome` 顶栏叠在两岛顶部，侧栏文件树与标签/编辑内容从 y=36 起；终端岛与主编辑岛同宽同岛色但各自圆角、中间隔 6pt 窗口底色，主编辑岛随终端可见收缩让位；预览分栏与主编辑岛共用同一岛色、无缝融合；macOS 用原生菜单，窗口内不再自绘菜单条）、固定几何常量、命中测试、侧栏/编辑区滚动条几何与命中（6px 胶囊滑块、仅滑块无轨道、右缘距所在窗格边界/分割线 2px、默认隐藏且仅鼠标悬停对应滚动区域时显示；鼠标悬停在滑块上时再加宽 2px 并向左扩展、颜色由 `border_strong` 向 `muted_foreground` 混合 60%（比纯 `muted_foreground` 略收，避免暗色主题过白）；`Editor.scroll_hover` / `scrollbar_hover` 由 `app.lx` 鼠标事件通过 `scroll_hover_region_at` / `scrollbar_thumb_hover_at` 维护）、编辑区光标绘制与编辑行富文本片段；编辑行用 `<span>` 片段拼装并直接以 `ui` DSL `<rich-spans>...${spans}</rich-spans>` 模板构造；`TokenKind` 使用 `#[derive(Eq)]` 与 `==`/`!=` 比较；插入符横坐标改用 `text_advance_width` 量取正文前缀+IME 预编辑前缀：内部显式切到 mono 等宽度量并恢复（避免 GUI 启动后界面比例字体已登记 ASCII 宽度、把编辑区 ASCII 按 SF Pro 比例算短），按 `grapheme_advance`（ASCII 0.6em、中文/全角 1em）并叠加相邻字素 `squeeze_between` 挤压/字偶间距，与 `rich-spans mono` 绘制共用同一推进口径；`col_at_x_in_line` 同样按 mono+挤压换算鼠标列，修复中文与 ASCII 光标压在字上的问题。
- `keymap.lx` 是纯 lx 的键盘事件映射（macOS 虚拟键码 + 修饰键位 + 实际 UTF-8 文本 → 编辑命令 / 快捷键），不依赖平台 FFI，便于无头断言。
- `palette.lx` 提供快速打开的工作区文件遍历、模糊匹配排序与命令注册表；`search.lx` 提供文件内查找、工作区多文件搜索与替换；`keys.lx`/`config.lx`/`theme.lx` 提供键位表、工作区配置与主题；`watcher.lx` 基于 `lxpf::watch` 元数据轮询工作区根目录与已打开文档的外部改动；`lsp.lx` 通过 `lxpf::process` 与语言服务器通信并由 `Editor` 驱动同步/诊断/请求；`git.lx` 通过同一进程层同步执行 git CLI，解析 porcelain 状态、差异、暂存/提交与历史，编辑器状态栏/浮层展示分支、改动计数、差异视图、文件历史与冲突标记，当前行行尾以内联 blame 显示该行对应提交信息（作者、时间、说明，未提交改动显示「尚未提交的更改」），悬停显示提交摘要/作者/时间/短 hash、点击打开对应提交 Git 日志；Git 工作流面板（参照 Winc）：Source Control 侧栏显示分支、更改文件（点击打开）、工作树（主工作树/当前/目录已不存在）与储藏列表、最近提交入口，底部 Git 日志面板含本地分支列（全部分支/当前分支标记）、提交列表与说明/哈希筛选、提交详情（作者/邮箱/相对时间/父提交/所在分支/改动文件增删统计）；`view.lx` 以叠放浮层渲染查询框与候选/命中列表、LSP 补全/悬浮/签名帮助面板、诊断面板、代码动作选择器、符号面板、Git 状态/差异/提交/历史面板、Source Control 侧栏（分支/更改文件/工作树/储藏/最近提交，顶栏 `SOURCE CONTROL` 标题与可点击 `git_branch` 切换按钮）、底部 Git 日志面板（分支列/筛选框/提交列表/提交详情文件增删统计）、行尾 inlay hints 与内联 blame 悬停提示框，项目替换面板额外显示替换输入行，编辑区 gutter（行号左侧固定留白，不再绘制当前行 `>` 标记；可折叠行在行号右侧一列显示 `v`/`>`，点击折叠/展开，四位数行号自动减一列前导空白保持 gutter 等宽不溢出）、代码折叠（基于缩进配对折叠区间，隐藏行跳过渲染与命中，折叠 header 行尾显示 `...`）、缩进对齐线（按可见行缩进列每 4 列绘制 1px 半透明竖线并随滚动偏移）/状态栏显示诊断与 Git 摘要；新增 `viewport_lines_for_ed`/`git_log_panel_height`/`git_log_panel_top`/`git_log_panel_hit`/`inline_blame_hit_at`/`scm_rows` 等几何与命中 helper；M6 在编辑区右侧增加预览分栏（Markdown/CSV/HTML/SVG 文本化/安全栅格化预览、PNG/BMP/GIF/JPEG/WebP（VP8L 无损、有损 VP8 与纯 lx 动画逐帧合成）/SVG（含 `<use>/<text>/clipPath/mask` 与高级滤镜）/PDF（矢量页、嵌入图像/裁剪、Type3 嵌入字形轮廓、ExtGState 软蒙版、扫描件 macOS Vision OCR）/Office（docx/pptx/xlsx 多页分页/注册字形缓存；docx/pptx/xlsx 像素级版式）预览图用 `ui` DSL `<image fit="contain" sampling="bilinear"/>` 渲染、PDF 文本抽取（含 ToUnicode CMap）与 Office 文本抽取/富摘要与安全提示），状态栏显示预览类型，`hit_test_in`/`editor_pos_at_in` 会吞掉预览区点击。
- 遇到语言、`lxui` 或 `lxpf` 缺失能力时：在代码对应位置留 `TODO`，并把缺口登记到 `.agents/TASKS.md` 与设计稿 §6。

## 模块

| 文件 | 职责 |
| --- | --- |
| `main.lx` | 包入口与命令行：默认启动 GUI 窗口；`--headless` 切换无头摘要/快照，`--window` 兼容旧脚本；支持文件/目录、`--root`/`--query`/`--open`/`--keys`/`--out`/`--width`/`--height`/`--theme`/`--config`/`--lsp`/`--remote`/`--ssh-prog`/`--shell`/`--vim`/`--terminal`；无头摘要输出（含 `theme=`/`sidebar=`/`lsp=`/`diagnostics=`/`git=`/`preview=`/`vim=`/`vim_mode=`/`terminal=`/`terminal_alive=`/`terminal_summary=`/`plugins=`/`plugin_summary=`/`remote=`）与进度日志；`--keys` 支持 `NewFile`/`Preview*`/`Term*`/`Vim*`/`Plugin*`/`Remote*`/`GitLogToggle`/`GitSourceControl`/`GitLogFilter:`/`GitLogDown`/`GitLogUp`/`Settings`/`SettingsClose`/`SettingsPageUp`/`SettingsPageDown`/`SettingsEnd`/`InlineBlameHover`/`InlineBlameLeave`；摘要 `file=` 对未命名临时文档显示 `untitled`（`Document.display_name`） |
| `app.lx` | 真实窗口事件循环：等待事件、键盘映射、IME 预编辑/提交、鼠标点击/拖拽/悬停与滚轮、`EVENT_RESIZE` 重排与终端尺寸同步、每 500ms 轮询文件监视、每轮驱动 `lsp_tick`/`plugin_tick`/终端 pump 并只在有变化时 damage 重绘送帧；维护 `lxui::hud` 的 `HudState`，每轮主循环 `hud_tick` 按 500ms 窗口统计实时 FPS（12ms 最小帧间隔节流），显示文本变化才触发重绘，首帧显示 `-- FPS`；侧栏折叠/展开动画期间按 13ms 帧预算走 `view::render_sidebar_anim_frame` 快速路径（裁切缓存虚拟宽底图 + 局部叠加），空闲等待 15ms，重建底图首帧外每帧约 7–9ms，重复点击时 HUD 稳定 ≥60 FPS；终端聚焦优先键盘/IME/剪贴板/滚轮，Vim 模式路由键位，退出时关闭终端与插件；Git 工作流接入：`SidebarScmToggle`/`ScmFile`/`ScmBranch`/`ScmCommit`/`InlineBlame`/`GitLogClose`/`GitLogRefresh`/`GitLogFilter`/`GitLogBranch`/`GitLogCommit` 命中分派，Git 日志面板打开时隐藏终端、扣减编辑区可见行数（`viewport_lines_for_ed`）并接管指针滚轮与面板焦点（筛选框输入/退格/上下选择提交/Esc 关闭，普通字符不误落入编辑区），鼠标移动悬停内联 blame 更新提示、点击打开对应提交日志；沉浸式顶栏交互：`SidebarToggle` 切换侧栏、`TabClose` 关闭活动标签、`NewTab` 参照 Winc 直接新建未命名临时文档（`Editor.new_untitled`，不再打开快速选择）并聚焦编辑区、顶栏空白按下调用 `lxpf::window::window_begin_drag` 原生拖动窗口，并维护 `Editor.chrome_hover`/`tab_hover` 悬停反馈；`init_window_chrome()` 向 `lxui::window_chrome` 注入 `lxpf::window::window_set_traffic_lights_current`，窗口创建后以顶栏统一中心 `chrome_center_y()=TABS_TOP+TAB_BAR_HEIGHT*0.5=24` 调 `center_traffic_lights`，让交通灯、折叠按钮、EXPLORER 与右侧标签胶囊同高；每轮用 `lxpf::window::window_is_active` 同步 `Editor.window_active`，插入符焦点变化（失活/恢复、点击终端/侧栏/编辑区、非 Cmd 按键或 IME 回到编辑区）立即触发重绘并重置闪烁相位 |
| `fileicons.lx` | 侧栏文件树图标映射（对齐 Winc 文件树）：`classify` 单入口按整名/扩展名/文档名判定，映射到 `lxui::icons` 独立语义符号（`git_branch`/`hash`/`info_letter`/`award`/`prompt`/`lock`/`cube`/`gear`/`braces`/`image`/`zipper`/`table`/`database`/`containers`/`folders`/`angle_brackets` 等），字母缩写语言（LX/RS/PY/JS/TS/GO/C/C++/C#/KT/SW/RB/TEX）由 `file_icon_monogram` 返回文本，Java/Zig 用 `coffee`/`zap`；配色取 Winc 深/浅成对调色板（按主题背景明暗选择）；文件夹折叠 `folder`/展开 `folder_open`、配色 `muted_foreground`，未知回退 `file`，`has_file_icon` 供回归校验 |
| `settings.lx` | 设置弹窗数据与布局常量：卡片 `800×560`（窗口四周留 32 居中、过小等比收缩）、导航宽 200、标题栏 52、内边距 20、分组标题 26、行高 34、圆角 12/10/8/6、关闭按钮 28×28、键帽高 20、滚动条轨道 4/悬停 6；`ShortcutGroup`/`shortcut_groups()` 六组（常用/文件/编辑/查找/文件树/视图）共 57 行、`settings_row_count`/`settings_content_height`/`settings_max_scroll`/`settings_clamp_scroll`/`settings_card_rect`/`settings_list_rect`、`settings_action_title` 中文标题表、`settings_action_note` 搜索面板上下文提示、`settings_key_labels` 返回 action 当前全部绑定标签（重做等双键位全展示，首版只读） |
| `view.lx` | `ui` DSL 壳布局、主题/语法着色（跟随 `Editor.theme_name`；`token_color` 暗色对齐 Winc「暮紫」：紫色关键字 `#c678dd`、蓝色函数 `#61afef`、黄色类型/花括号/内建 `#e5c07b`、绿色字符串 `#98c379`、橙色数字 `#d19a66`、灰蓝注释 `#8993a5`、青色属性 `#56b6c2`、默认正文 `#abb2bf`，亮色对应「晨雾」色相）、沉浸式顶栏 `build_chrome`（`CHROME_H=36`，系统交通灯浮在左上；折叠按钮 `CHROME_TOGGLE_X=70` 用 `sidebar`/`sidebar_collapsed` 图标并随悬停加圆角浅底；侧栏显示时同排显示 `EXPLORER` 与延续的 1px 分割线；标签页放进顶栏，参照 Winc 用按文件名自适应的圆角胶囊 `tab_width_for`（96~220px）、文件类型图标、活动标签高亮胶囊 + 关闭 `×`、非活动标签降低对比且透明、悬停时轻微浅底、尾部 `+` 新建未命名临时文件（untitled）；标签几何/命中/悬停集中在 `tabs_left`/`tab_x_at`/`tab_index_at`/`tab_close_hit`/`new_tab_hit`/`chrome_hover_at`/`chrome_drag_at`；侧栏隐藏时标签左移到 `CHROME_TABS_LEFT_HIDDEN=104` 让开交通灯与折叠按钮；岛式布局常量 `ISLAND_MARGIN=6`/`ISLAND_GAP=6`/`ISLAND_RADIUS=6`/`ISLAND_TOP=6`/`CHROME_EVENT_H=38`/`TABS_TOP=10`，几何 helper `editor_origin_x`（显示侧栏 212、隐藏 6）/`main_island_width`/`workspace_height`/`main_content_height`/`in_sidebar_x`/`preview_pane_left`/`terminal_top`，岛背景 `theme.surface.mix(theme.foreground, 0.03)` 由 `build_shell` 在 workspace stack 底层绘制，滚动条叠在岛内容上层并贴岛右缘 2px）、设置弹窗 `build_settings_modal`（`ed.settings_open` 时叠在壳树最上层：全窗 scrim 遮罩 + 800×560 圆角卡片 + 左侧「快捷键」导航 + 标题「设置 › 快捷键」+ 关闭按钮 + 可滚动六组快捷键列表与滚动条；`HitTarget::SettingsClose/SettingsScrollbar/SettingsPanel/SettingsScrim`、`settings_close_hit`/`settings_card_contains`/`settings_scrollbar_geom`/`settings_scrollbar_hit_at`/`settings_scroll_grab_offset`/`settings_scroll_for_y`）、右上角实时 FPS HUD 浮层（`build_shell_hud`/`render_frame_hud`/`render_frame_cached_hud` 在壳树最上层用 `<hud text="${hud_label(hud)}" theme="${theme}" overlay right="${HUD_RIGHT}" top="${HUD_TOP}"/>` 叠加，`HUD_RIGHT=10`/`HUD_TOP=7` 绝对定位、忽略指针、不参与布局，不挤压顶栏标签/编辑区/状态栏也不拦截鼠标命中）、侧栏折叠/展开动画快速帧 `SidebarAnimCache`/`render_sidebar_anim_frame`（虚拟加宽底图横向裁切，每帧只重画左固定侧栏/右缘遮罩/透明顶栏含 HUD/状态栏，右缘与顶栏用干净像素条保存还原，避免整窗重绘与残影；Source Control 侧栏与 Git 日志/内联 blame 浮层存在时回退整帧）、侧栏文件树图标（行首 `chevron_down`/`chevron_right` + `folder`/`folder_open` 或常见文件彩色图标），文件图标与文件夹图标同列、文件名与文件夹名同列（岛布局下侧栏内容整体右移 6px：行首 chevron x=24、图标 x≈40、文件名 x≈60）；侧栏文件树 hover 浅底（非选中行叠加 6% 前景色、选中行蓝底优先）、Git 状态/差异/提交/历史面板、Source Control 侧栏（分支/更改文件/工作树/储藏/最近提交，顶栏 `SOURCE CONTROL` 标题与可点击 `git_branch` 切换按钮）、底部 Git 日志面板（分支列/筛选框/提交列表/提交详情文件增删统计）、内联 blame 悬停提示框、隐藏侧栏的几何/命中自适应、快速打开/命令面板/符号面板浮层、LSP 补全/悬浮/签名帮助浮层、命令面板内置 `LX: Run File`/`LX: Check File`（`lx_run`/`lx_check`）、诊断/代码动作浮层、行尾 inlay hints 与诊断 gutter/状态栏、`viewport_lines_for_ed`/`git_log_panel_height`/`git_log_panel_top`/`git_log_panel_hit`/`inline_blame_hit_at`/`scm_rows` 等几何与命中 helper、`render_frame` 与 damage 帧缓存 `render_frame_cached` |
| `editor.lx` | 交互控制器：设置弹窗状态 `settings_open`/`settings_scroll`/`settings_view_h`/`settings_close_hover`/`settings_scrollbar_hover` 与 `open_settings`/`close_settings`/`settings_set_scroll`/`settings_scroll_by`/`settings_scroll_page`/`settings_scroll_home`/`settings_scroll_end`（模态只读浮层，`caret_focused` 隐藏插入符，`dispatch_action("settings")` 打开、打开态仅 `close` 关闭设置、其余动作拒绝）；M7 新增终端/`vim`/插件宿主/远端工作区状态与动作（`terminal_toggle`/`terminal_new`/`terminal_close`/`terminal_clear`/`vim_toggle`/`remote_disconnect`/`remote_reconnect`、`lx_run`/`lx_check` 以 argv 启动 `lx run|check <活动 .lx 文件>` 并切到终端面板、不经 shell 避免注入、仅对 `.lx` 活动文件生效、失败回 `exit_note`、远端文件树/打开/保存/预览、插件命令合并命令面板）；多标签、视口滚动与光标跟随、选区/剪贴板、查找替换、编辑命令、快捷键 `shortcut_ex`（按 `keymap` 查表分发）、快速打开/命令面板状态与执行、主题与配置应用（`apply_config`/`set_theme`/`cycle_theme`）、命令提示 `action_hint`、文件监视基线 `init_watcher` 与轮询 `poll_watch`、LSP 会话管理 `lsp_start`/`lsp_stop`/`lsp_tick`、文档全文同步、异步请求/取消/超时与诊断/补全/悬浮/跳转/重命名/格式化/代码动作/签名帮助/文档符号/工作区符号/inlay hints 处理、补全/悬浮/签名帮助浮层键盘导航（上下/Enter/Tab/Escape、前缀过滤与退格重筛、接受时替换前缀）、重命名输入浮层 `PALETTE_RENAME`、诊断跳转/诊断面板 `PALETTE_DIAGNOSTICS`、多代码动作选择器 `PALETTE_CODE_ACTIONS`、文档/工作区符号面板 `PALETTE_SYMBOLS` 与 `format_on_save` 保存时格式化；M6 新增预览状态 `preview_visible`/`preview_doc`、`refresh_preview`/`preview_toggle_action`/`preview_refresh_action`（打开/切换/保存/外部重载时自动刷新），二进制图片/PDF/Office 以只读占位文档打开（`binary_preview`，禁止编辑与保存）；插入符焦点状态 `window_active`/`editor_focused` 与 `caret_focused()`（应用在前台且窗口 key、焦点在编辑区、终端未聚焦、命令/搜索浮层未打开）；未命名临时文档 `new_untitled`（插在当前活动标签右侧并激活，标题 `untitled`/`untitled-2`… 递增；关闭进 `ClosedTab.untitled_name` 可重开；首次 `save_active` 弹 `lxpf::dialog::file_dialog_save` 另存为并走 `save_active_as` 同步路径/语言/工作区文件表/监视/侧栏树/Git/LSP/预览，取消保持未命名；未命名文档不参与 `find_tab` 按路径去重、watcher 轮询与 LSP 同步，`lsp_require`/Git/LX run 操作先提示保存）；M5 内联 blame 缓存 `git_blame`/`git_blame_path`/`git_blame_base` 与 `ensure_git_blame`/`refresh_git_blame`/`inline_blame_text_for_line`/`current_inline_blame`（按活动路径懒加载，保存/提交/外部重载刷新；脏文档按已保存基线前后缀映射保留未改行提交、中间改动行「尚未提交的更改」；仅单光标无选区时显示当前行）；新增 Git 面板状态与动作 `sidebar_git`/`git_log_visible`/`git_log_filter_focus`/`git_log_query`/`git_log_branch`/`git_log_scroll`/`git_log_selected`/`git_commits`/`git_log_view`/`git_branches`/`git_worktrees`/`git_stashes`/`git_latest`/`git_log_body`/`git_log_files`，`refresh_git_panels`/`rebuild_git_log_view`/`git_log_select_commit`/`git_log_set_branch`/`git_log_filter_input`/`git_log_filter_backspace`/`git_log_select_delta`/`git_log_scroll_by_visible`/`git_log_toggle_action`/`git_source_control_action`/`open_git_log_for_hash`/`current_inline_blame_commit`/`current_inline_blame_hash`/`set_inline_blame_hover`（`git_log_toggle`/`git_source_control` 动作与 `Alt+Shift+L`/`Alt+Shift+G` 快捷键） |
| `keymap.lx` | 键码 + 修饰键 + 文本 → `shortcut_ex` 查表分发、剪贴板动作分类（`clipboard_action_for` 跟随键位改绑；含面板内 Alt+C/W/R 选项切换）与 Git 日志筛选框/面板焦点按键路由（筛选输入/退格/上下选择/Esc 关闭，普通字符不落入编辑区） |
| `scroll.lx` | 滚轮/触控板滚动换算（对齐 Winc）：`WHEEL_LINES=3` 每格 3 行、`FAST_WHEEL=5` Alt 加速、精确滚动 1:1 像素，`ScrollAccumulator::push_px` 小数像素累积与反向清余量、`WheelGlide` 鼠标滚轮 125ms 缓出平滑过渡（初速 3 倍） |
| `document.lx` | 文档状态：选区替换、撤销/重做、查找、脏标记与保存；M6 新增 `binary_preview` 只读占位文档（拒绝编辑/替换/保存，避免覆盖二进制预览文件）；未命名临时文档 `untitled_name`（非空即未命名、`path` 为空、默认 `Plain Text`、空文档不脏；`new_untitled`/`restore_untitled`/`is_untitled`/`display_name`/`save_as`，`save()` 对空路径报错、`save_as` 写盘成功后才切路径与语言） |
| `text.lx` | UTF-8 文本缓冲、CRLF 归一、码点列与字节偏移换算、插入/删除 |
| `selection.lx` | 锚点/光标 `Selection` 与 `Position` |
| `editing.lx` | `Change`/`Transaction`/`History`，连续同位置输入合并为一条撤销 |
| `search.lx` | 非重叠子串查找、计数与区间；项目搜索 `ProjectHit`/`search_text`/`search_files`/`search_workspace`（行/码点列/预览）；项目替换 `replace_all_text`/`replace_in_file`；带选项版本 `*_opts`（大小写、整词、正则子集） |
| `syntax.lx` | LX 完整语法高亮：跨行状态机（嵌套块注释 `/* */`、`"""` 三引号串、反引号模板串含 `${}` 插值、`#[...]`/`#![...]` 属性）、`///`/`//!` 文档注释、全量关键字、内建值（true/false/Some/None/Ok/Err/self/Self）、类型名（i8..usize/f32/f64/bool/char/str/Vec/Map/Set/Option/Result）、函数定义名/调用名（`Function`，`fn` 后的名字或后跟 `(` 的标识符）、花括号（`Brace`）、数字（含 0x/0b/0o 与后缀）；`tokenize_line_in` 按行推进 `SyntaxState` |
| `session.lx` | 会话恢复与热退出备份（参照 Winc Hot Exit）：`session_data_dir`（`LINC_DATA_DIR` 覆盖，默认 macOS `~/Library/Application Support/linc`、其它 `~/.config/linc`）、`workspace_abs_root`、`session_flush`（为每个脏文档写 `LINC_BACKUP_V1` 魔数 + JSON 头 + 原文备份，写 `sessions/<workspace_hash>.json` 标签/活动/选区，清理已保存/已关闭文档的旧备份）、`session_restore`（按工作区恢复标签顺序/活动标签/选区：干净文件磁盘打开、备份文档恢复为脏缓冲、未命名文档连内容恢复）、`session_signature`（脏内容/选区/标签签名供 GUI 每秒增量刷新）、`session_quit_request`/`session_quit_allows_exit`（退出不再拦截，先写会话备份再放行）；数据目录不可用/远端连接时安全返回 |
| `workspace.lx` | 工作区根、目录文件树 `tree`（扁平行含 `depth` 层级；`expanded` 记录展开目录，`flatten_dir` 递归展开已展开目录，目录在前按名排序）、`is_expanded`/`toggle_expanded`、活动文件列表 |
| `palette.lx` | 工作区文件遍历、模糊匹配排序、命令注册表（48 个命令：含 `settings` 设置入口、编辑器命令、三套主题切换、14 个 LSP 命令、8 个 Git 命令含 `git_log_toggle`/`git_source_control` 与 2 个预览命令 `preview_toggle`/`preview_refresh`）与标题/默认快捷键提示
| `keys.lx` | 键位表数据层：`KeyChord`/`KeyBinding`/`Keymap`、56 个已知 action（含 `settings`）、默认键位（含 `mod+,` 设置、`mod+shift+t` 重开、14 个 LSP 快捷键、7 个 Git 快捷键：`⇧⌘G`/`⌥G`/`⌥S`/`⌥M`/`⌥L`/`⌥⇧L`/`⌥⇧G` 与 2 个预览快捷键 `⇧⌘V`/`⌥⇧V`）、`parse_chord`/`chord_label`/`chord_text`、`find_action`/`action_hint`、`apply_keymap_overrides` 校验与覆盖
| `theme.lx` | 内置主题注册表：`dark`/`light`/`contrast`（高对比度）、名称归一化与别名、`theme_for`/`theme_label`/`next_theme_name` |
| `config.lx` | 工作区 `.linc/config.json` 加载：`Config { theme, show_sidebar, lsp, format_on_save, keymap, vim_enabled, terminal_shell, terminal_scrollback, remote_hosts }`、`ConfigRead`、JSON 解析与错误说明、`config_path` |
| `watcher.lx` | 文件监视：`WATCH_INTERVAL_MS`、`FileStamp`/`Watcher`、元数据快照、根目录树签名 `tree_signature` 与文档快照基线；M7 增加远端 SFTP 轮询 `remote_file_stamp`/`remote_tree_signature`/`remote_tree_changed`/`remember_remote_doc`/`reset_remote_watcher`（共用 `FileStamp`/`Watcher`） |
| `lsp.lx` | LSP 客户端：JSON-RPC over stdio framing（`FrameBuffer`/`encode_message`/`parse_frame`）、URI 百分号编解码、UTF-16 坐标换算、initialize/文档同步/补全/悬浮/签名帮助/文档与工作区符号/inlay hints/跳转/重命名/格式化/代码动作消息构造与响应解析、`lsp_byte_offset_of_position`/`lsp_apply_text_edits` 位置换算与编辑应用、`LspClient` 子进程传输/阻塞初始化/优雅关闭/取消请求、`publishDiagnostics` 缓存、`lsp_disabled` 占位客户端 |
| `git.lx` | Git CLI 数据层：POSIX `/bin/sh` 同步执行与退出码解析、`parse_git_status`（porcelain v1 分支/ahead/behind/暂存/未暂存/冲突/重命名）、`git_status_summary`、`git_diff_text`/`git_diff_lines`（含未跟踪文件回退）、`git_stage`/`git_unstage`/`git_commit`/`git_log`、`is_conflict_marker_line`/`count_conflict_markers`；Git 面板数据：`git_log_branch_full`/`git_log_full`（`--exclude=refs/stash` 排除储藏引用）、`git_commit_body`/`git_commit_files`（`--numstat` 二进制与增删统计）、`git_branches`（本地分支当前标记与 tip）、`git_worktrees`（porcelain 主工作树/当前/可清理）、`git_stashes`；内联 blame：`parse_git_blame`（`--line-porcelain`，组首行 4 段/同组续行 3 段）、`git_blame`、`git_blame_time_text`（刚刚/N 分钟前/今天 HH:MM/昨天 HH:MM/M月D日/Y年M月D日）、`git_blame_line_text`（作者, 时间 · 说明 / 尚未提交的更改）、`empty_git_blame`/`GitBlame`/`GitBlameCommit` |
| `fileio.lx` | 基于 `core::file` 的文本读写（严格 UTF-8）与二进制读取 `read_bytes`（M6 预览 PNG/BMP/GIF/JPEG/WebP/SVG/PDF/Office 使用） |
| `terminal_panel.lx` | M7-1c 终端面板：封装 `lxpf::pty` 会话与 shell 生命周期，`TerminalPanel` 状态、启动/关闭/pump/写入/粘贴/键盘转义（Enter/Tab/Backspace/Esc/方向/Home/End/PgUp/PgDn/Delete/Ctrl/Alt/IME/括号粘贴）/resize/滚动/选区复制/摘要，默认 `/bin/sh`、退出提示 `[process exited]`；远端终端经 `remote_terminal_argv` 跑 `ssh -tt`，`terminal_panel_spawn_remote` 直接启动远端会话；pump 自动把终端尺寸/DSR 应答写回 PTY；`terminal_panel_mouse_at` 把窗口鼠标坐标换算为单元格并上报 |
| `vim_state.lx` / `vim.lx` | M7-2 模态 Vim 引擎：Normal/Insert/Visual/VisualLine/VisualBlock/Command、计数/移动/操作符 `d/c/y/>/</=`/文本对象/寄存器/`p/P/x/X/r/u/Ctrl+R/.`/`f/F/t/T/;/,`/搜索与 `:w/:q/:e/:s/:set vim` 等命令行；Visual Block `Ctrl+V` 矩形选择/删除/复制/修改，宏 `q{reg}` 录制、`@{reg}`/`@@` 回放（支持计数与嵌套上限）；`vim_feed_key`/`vim_feed_text`/`vim_status_label` |
| `plugin_state.lx` / `plugin.lx` | M7-3 插件协议：`plugin.toml` manifest 与 `.linc/plugins` 发现、`proc_spawn_argv` 启动（macOS 经 `sandbox-exec` 施加禁网络/禁全局写盘/按 `fs.read`/`fs.write` 限制工作区读写的 OS 级沙箱）、`Content-Length` JSON-RPC 帧与 initialize/initialized 握手、命令注册、workspace/editor/UI/status 宿主 API、能力声明检查、命令面板合并、超时/崩溃/restart/shutdown |
| `remote.lx` | M7-4 SSH remote：SFTP v3 二进制客户端（REALPATH/STAT/LSTAT/OPENDIR/READDIR/OPEN/READ/WRITE/MKDIR/REMOVE/RENAME，标准 attrs 含 mtime 解析与分块读写）、`SftpClient` 连接/重连/断开、`remote_parse_target`/`remote_summary`、`remote_terminal_argv`/`remote_lsp_command`、`WorkspaceBackend` 本地/SSH 分派 |
| `terminal_paint.lx` | M7 终端自绘：把可见 `Terminal` 网格快照为模块级只读数据，经 `lxui::paint` painter API（`painter_fill_rect`/`painter_draw_text`/`painter_draw_line`）按 cell 背景/反显/前景色（256 色/真彩/默认色）分组绘制文本并画光标；`view.lx` 终端面板改用 `ui` DSL `<canvas w=... h=... on_paint="${terminal_paint_callback}"/>` |
| `terminal.lx` | M7 内置终端模型与增量 VT 解析器（纯 lx、无平台依赖）：`Terminal` 网格/宽字符占位（width 2 + 占位 0）/主备屏/回滚上限/选区/光标与 SGR 颜色（`TermColor` 默认/256 色/真彩色，`TermAttr` 粗体等属性）；`feed` 增量解析跨块 UTF-8、C0、ESC（保存/恢复光标、`D/M/E`、`c` 重置、字符集跳过）、CSI（光标定位与移动、擦除 `J/K/X`、插入删除 `@/P/L/M`、滚动 `S/T`、SGR、滚动区 `r`、DEC 私有模式 1/7/25/47/1047/1049/2004、鼠标模式 9/1000/1002/1003 与编码 1005/1006/1015、CSI 18/14/21/16 `t` 尺寸应答、CSI 5/6 `n` DSR）、OSC 标题 0/2 与 cwd 7（`file://` 去 host）；提供活动屏/完整缓冲/视口行快照、选区文本、resize、鼠标上报 `terminal_mouse_report`/`terminal_mouse_enabled`、应答取走 `terminal_take_replies` 与自由函数入口 `terminal_new`/`terminal_feed`/`terminal_resize`/`terminal_screen_lines`/`terminal_screen_cell`/`terminal_snapshot_lines`/`terminal_visible_lines`/`terminal_set_selection`/`terminal_clear_selection`/`terminal_selection_text`/`terminal_scroll_view`/`terminal_scroll_to_bottom` |
| `preview.lx` | M6 预览数据层：按扩展名识别 Markdown/Image/SVG/PDF/Office/Spreadsheet/HTML；Markdown 标题/列表/引用/代码/表格解析与行内标记清洗；CSV/TSV 引号转义与表格行；HTML 危险标签/事件属性识别与纯文本转义（`html_strip_to_lines`/`html_preview_lines` 永不注入原始标签）；SVG 安全判定与元素/尺寸摘要；PNG/BMP/GIF/JPEG/WebP 尺寸与解码（BMP 未压缩 8/24/32 位；GIF 调色板/透明/隔行/LZW/多帧静态合成；JPEG Baseline SOF0；WebP VP8L 无损、有损 VP8 经 `lxpf::image::decode_image_rgba` 调 macOS ImageIO 解码；动画 WebP 优先由纯 lx `webp.decode_animation` 按 ANMF 偏移/blend/dispose 逐帧合成，失败再回退平台逐帧解码）；SVG 安全栅格化落 PNG 预览图；PDF 版本/页数/标题元数据、未压缩/FlateDecode 流文本抽取与 ToUnicode CMap CJK 解码（`Tj`/`TJ` 括号与 UTF-16BE 十六进制字符串）、矢量页面栅格化（含嵌入图像 XObject、裁剪路径、Type3 嵌入字形轮廓与 ExtGState 软蒙版）落 PNG 预览图；扫描件经 macOS Vision `lxpf::ocr::ocr_rgba` 识别文字追加到预览；Office（docx/xlsx/pptx/odt/ods/odp）ZIP 中央目录解析、stored/raw-deflate 条目解压、XML 文本抽取与标题/表格行列/单元格/图片/幻灯片/工作表计数摘要，docx/pptx/xlsx 首屏版式栅格化（含多页分页与注册字形缓存）落 PNG 预览图；`build_preview` 统一产出 `PreviewDoc`（行样式/警告/安全标记） |
| `textfont.lx` | 启动时用 `lxpf::font`（CoreText）把系统字体按 em 口径（64px = 1em，附基线）光栅化并注册进 `lxui::paint`，替代内置 8×8 点阵字体，对齐 Winc 默认字体：界面文本（文件树、标签、状态栏）加载 macOS 系统界面字体 SF Pro Regular（`font_load_system_ui`），按码点真实前进宽度登记比例度量表；编辑区等宽文本加载 SF Mono `wght=400` Regular（`font_load_weighted`，回退 Menlo），保持 0.6em 等宽格；保留字体句柄并登记 `set_sized_glyph_provider`，在编辑区绘制时按目标像素字号（如 13px@2x≈26px）直接调用 CoreText 光栅化并注册 sized 字形缓存，避免 64px 大图降采样把 `d` 等细竖笔削细/裁半；ASCII em 位图预留 `GLYPH_PAD_RIGHT=4` 防止右侧悬垂被裁剪；向 `lxui::paint` 注册按需字形提供器，中文/全角标点用系统中文字体（Hiragino Sans GB，回退 STHeiti/Arial Unicode）光栅化为 64×64 em 共享字形，消除白色占位块；符号/emoji 区（U+2000–U+2BFF、U+1F000–U+1FAFF）先用 `font_rasterize_rgba` 光栅化，若含彩色像素则通过 `register_color_em_glyph` 注册为 RGBA 预乘彩色字形，修复 ✅ 等彩色 emoji 在灰度 alpha 位图下变成实心白块的问题；失败静默回退 |
| `examples/model_check/` | M1 模型回归（文本、选区、撤销、查找、词法、文件读写）与 M7-1b 终端模型回归（基础输出/自动换行/宽字符、SGR 颜色与属性、光标与擦除/插入删除、回滚与滚动区、主备屏与光标保存、DEC 模式、OSC 标题/cwd、跨块 CSI/UTF-8/OSC、选区、resize、reset、自由函数入口） |
| `examples/m7_mouse_check/` | M7 终端鼠标上报与尺寸应答回归（SGR 1006 按下/松开/修饰键、1002 拖拽、1003 移动、滚轮、X10、UTF-8 1005、urxvt 1015、CSI 18/14/16 尺寸应答、DSR、resize 后尺寸应答） |
| `examples/vim_check/` | M7-2 Vim 引擎回归（移动/操作符/文本对象/Visual/Visual Block/宏/替换/搜索/写盘） |
| `examples/plugin_check/` | M7-3 插件端到端示例（`.linc/plugins/demo` manifest + Python JSON-RPC 插件，握手/动态命令/applyEdits/装饰/消息） |
| `examples/m7_plugin_sandbox/` | M7 插件 OS 级沙箱回归（profile 规则、sandbox-exec argv 包装、真实进程内写放行/外写拒绝/未授权读拒绝） |
| `examples/remote_check/` | M7-4 SSH remote 示例（`fake_ssh` 桥接内存 SFTP v3 服务，覆盖 SFTP 文件操作、WorkspaceBackend、断线重连与远端文件监视轮询） |
| `examples/real_ssh_check/` | 真实 OpenSSH 端到端验证：`real_ssh_check.sh` 临时启动仅监听 localhost 的 sshd，包装系统 ssh 经真实 SFTP v3 完成连接/stat/list/read/write/mkdir/rename/remove/远端监视，输出 `real_ssh_check=ok` |
| `examples/interaction_check/` | M2/M3/M4/M5/M6 交互与协议回归（多标签、右上角 HUD 浮层 `check_hud_overlay`（FPS 文本统计、渲染仅 HUD 区域与无 HUD 帧有差异、其余像素逐像素一致）、剪贴板、查找、滚动、鼠标命中、键盘文本/修饰键/快捷键、精确滚动与剪贴板分类、键位表、文件监视、LSP framing/解析/stdio 握手与 `fake_lsp_server.py` 驱动的编辑器集成、Git 解析/差异/暂存/提交/历史/冲突渲染、内联 blame 纯解析/时间文案/真实仓库与脏行映射、`check_git_panels`（动作/键位/命令、真实临时仓库分支/提交详情/文件统计/工作树/储藏数据、面板筛选/分支切换/几何命中/滚轮区域、Source Control 行命中与顶栏切换、内联 blame 命中与悬停）、`check_settings_dialog`（⌘, 打开/再次按下保持/Esc/⌘W/点卡片外/关闭按钮退出、打开态吞键与只读、分组与双键位标签、键盘与滚动条滚动/钳制/拖拽映射、命中和遮罩/卡片/滚动后标题栏与导航固定像素）、预览纯解析/HTML 与 SVG 安全边界/PNG/BMP/GIF/JPEG/WebP 预览/SVG 与 PDF 栅格化/PDF 与 Office 文本抽取及元数据/SVG 与 PDF 图像裁剪栅格化/Office 版式栅格化/有损 WebP 端到端预览/`read_bytes`/Editor 预览分栏切换与刷新/命中排除/渲染） |

## 应用名与图标

- **窗口位置**：启动时由 `lxpf::window::window_create` 默认居中到屏幕可用区域（`visibleFrame`，避开菜单栏与 Dock）；可用 `--x <px> --y <px>` 指定窗口外框左上角屏幕坐标（原点为主屏左上角，y 向下，支持负数多屏坐标；只给一个时忽略并按默认居中）。运行时可通过 `lxpf::window::window_set_position` / `window_center` 动态移动或重新居中。
- **应用名**：`lx run packages/linc` 会把包入口的临时可执行文件放到 `$TMPDIR/lx-run-<pid>/Linc`（名字取自 `lx.toml` 的 `[[bin]] name`，首字母大写），macOS Dock 与顶栏因此显示 `Linc` 而不是 `lx-main-<pid>`；`window_create(title = "Linc", ...)` 还会在 `sharedApplication` 之前设置进程名。在交互式终端里运行 `lx run packages/linc` 时 stdin 是 TTY，`lx run` 不施加默认 300 秒墙钟超时（窗口可一直开到用户关闭；管道/CI 等非交互场景仍默认 300 秒，显式 `LX_RUN_TIMEOUT=<秒>` 始终生效）。
- **点 Dock 图标回到前台**：`lxpf` 事件循环把 AppKit 激活/系统事件（type 13/14）交回 `NSApp sendEvent:`，使应用立即成为 active 并更新 key/main window；`NSApplication` delegate 在 `applicationDidBecomeActive:` / `applicationShouldHandleReopen:hasVisibleWindows:` 中把主窗口 `makeKeyAndOrderFront:`（最小化时先 `deminiaturize:`），隐藏或最小化后点 Dock 图标即可恢复并置前。
- **图标**：`assets/linc.icns`（1024px，含 16–1024 全套尺寸）与 `assets/linc.png` 从矢量母版 `assets/linc.svg` 生成：近黑连续曲率底板 `#0D0F1A`（按 Apple 规范在 1024 画布内居中 820×820，四周约 10% 留白，与 Dock 其它图标大小统一）+ 单条无接缝行草笔触「L」（露锋尖起、顿笔后竖笔 S 形提按、底部圆转一气甩出），再向右上扬起化作青→蓝→紫流星尾并收于四角星芒（呼应流星语言主标志，与 Winc 的 W 图标区分）。改图只改 `linc.svg`，执行 `sh packages/linc/assets/gen_icon.sh` 一键重出 `linc.png` 与 `linc.icns`（需 Google Chrome、sips、iconutil）。启动时 `run_window` 调用 `lxpf::window::app_set_icon` 设置 Dock 图标；`lx run` 会注入 `LX_PACKAGE_ROOT`，图标路径为 `<包根>/assets/linc.icns`，直接运行编译产物时回退到仓库内相对路径 `packages/linc/assets/linc.icns`。

## 启动日志

Linc 启动时通过 `lxui::log` 输出带 `[lxui] ` 前缀的里程碑日志到 stderr（默认字体、参数解析、配置、编辑器、插件、文件树、文件打开、文件监视、LSP、窗口创建/首帧渲染/送帧/事件循环，以及 lxui 的首帧与慢帧/慢布局），`--headless` 也会输出，方便定位「启动很久没反应」卡在哪一步。

- 非 release 模式默认开启；`LXUI_LOG=0` 关闭，`LX_RELEASE=1` 或 `LX_PROFILE=release` 默认关闭（此时 `LXUI_LOG=1` 可强制开启）。
- 日志只写 stderr，不污染 `--headless` 的 stdout 摘要。

## 退出与拦截

Linc 的窗口退出统一走 `lxui::quit::QuitState`（`app.lx::handle_quit_request`）：

- **默认退出（Hot Exit，参照 Winc）**：macOS 下 `Cmd+Q`（无论是否安装原生菜单）、窗口关闭按钮、Dock/系统退出与菜单「Quit Linc」都转成退出请求；存在未保存文档也不再拦截，而是先由 `session.lx::session_quit_request` 把当前工作区会话与脏文档备份写入应用数据目录，再允许退出，执行 `on_quit` 自定义动作，随后停止插件/终端/LSP 并销毁窗口。
- **会话与备份**：数据目录优先取 `LINC_DATA_DIR`，macOS 默认 `~/Library/Application Support/linc`，其它平台 `~/.config/linc`；每个工作区按绝对根路径哈希独立保存 `<data>/sessions/<hash>.json`（标签顺序/活动标签/选区）与 `<data>/backups/<hash>/<key>`（脏文档全文：`LINC_BACKUP_V1` 首行 + JSON 头 + 原文；命名文件按路径哈希、未命名按名称）。GUI 事件循环约每秒按 `session_signature` 检查内容/选区/标签变化并增量刷新备份（等同 Winc 约 1s 的 Hot Exit 定时器）；退出前无条件刷新，保存后的旧备份在下一次刷新时清理。
- **下次启动恢复**：GUI 模式且未显式传文件参数时，`main.lx` 在打开默认演示文件前调用 `session_restore` 恢复该工作区上次的标签：干净文档从磁盘打开，带备份的文档恢复全文并保持未保存（dirty）状态，未命名临时文档连同名称与内容一起恢复，并恢复标签顺序、活动标签与光标选区；不会把脏缓冲写回磁盘原文件。`--headless` 不读会话，避免影响无头快照/测试；远端 SSH 工作区当前不持久化会话；会话文件缺失/损坏/工作区不匹配时回退默认演示文件。
- **Alt+F4**：`lxui::quit::is_quit_shortcut` 已识别 Windows/Linux 的 `Alt+F4`，宿主事件循环收到对应按键事件时同样走 `handle_quit_request`；当前 `lxpf` 的 Windows/Linux 窗口实现仍是 stub，待平台层落地后生效。

## 快速开始

在仓库根目录（先按需 `source env.sh`）。下面统一用 `./lx.sh`，与 `./target/debug/lx` 等价。

**默认启动 GUI 窗口**（macOS 通过 `lxpf` 开真实窗口；`--` 之后才是 Linc 的参数）：

```sh
# 启动 Linc（默认恢复当前工作区上次会话；首次启动打开内置演示文件）
./lx.sh run packages/linc

# 打开指定文件；文件所在目录自动作为工作区根
./lx.sh run packages/linc -- packages/linc/main.lx

# 指定工作区根 / 追加打开多个文件 / 初始窗口尺寸
./lx.sh run packages/linc -- packages/linc/main.lx --root packages/linc
./lx.sh run packages/linc -- packages/linc/main.lx --open packages/linc/editor.lx
./lx.sh run packages/linc -- packages/linc/main.lx --width 1200 --height 800
# 指定窗口位置（外框左上角屏幕坐标，原点为主屏左上角）
./lx.sh run packages/linc -- packages/linc/main.lx --x 100 --y 120

# 主题与配置：命令行覆盖 / 显式配置文件（也可写 <root>/.linc/config.json）
./lx.sh run packages/linc -- packages/linc/main.lx --theme light
./lx.sh run packages/linc -- packages/linc/main.lx --config /tmp/linc-config.json
# 键位覆盖示例配置
printf '{"keymap":{"save":"mod+alt+s","close":"none","theme_light":"mod+1"}}' > /tmp/linc-keymap.json
./lx.sh run packages/linc -- packages/linc/main.lx --config /tmp/linc-keymap.json

# LSP 接入（命令经 /bin/sh -c 启动；也可写入 .linc/config.json 的 "lsp" 字段）
./lx.sh run packages/linc -- packages/linc/main.lx \
  --lsp "python3 packages/linc/examples/interaction_check/fake_lsp_server.py /tmp/target.lx"

# M7：终端面板（Cmd+` 切换）、Vim 模式（Cmd+Alt+V）、SSH remote（--remote <user@host:/path>）
./lx.sh run packages/linc -- packages/linc/main.lx --vim
./lx.sh run packages/linc -- packages/linc/main.lx --terminal
./lx.sh run packages/linc -- packages/linc/main.lx --remote user@host:/remote/path
```

**无头模式**：加上 `--headless` 后不打开窗口，执行摘要/按键脚本/导出 PNG 后退出（回归测试与脚本都走这一模式）：

```sh
# 无头摘要（不渲染 PNG，很快）
./lx.sh run packages/linc -- --headless

# 打开指定文件并设置查找词
./lx.sh run packages/linc -- --headless packages/linc/main.lx --query fn

# 输出 320×200 快照 PNG（stderr 打印渲染/PNG 编码进度；大图 PNG 编码较慢）
./lx.sh run packages/linc -- --headless --width 320 --height 200 --out /tmp/linc.png

# 无头下只查看主题/配置解析结果
./lx.sh run packages/linc -- --headless --theme light
./lx.sh run packages/linc -- --headless packages/linc/main.lx --config /tmp/linc-config.json

# 无头按键脚本：多标签/编辑/保存/预览切换等
./lx.sh run packages/linc -- --headless packages/linc/main.lx --keys Right,Right,End

# 预览分栏：打开 Markdown 并切换预览（再按一次隐藏）
./lx.sh run packages/linc -- --headless README.md --keys PreviewToggle
./lx.sh run packages/linc -- --headless README.md --keys PreviewToggle,PreviewRefresh

# M7 无头示例
./lx.sh run packages/linc -- --headless --vim packages/linc/main.lx --keys "Vim:ggdG,Vim:iabc"
./lx.sh run packages/linc -- --headless --terminal --shell /bin/sh --keys "Term:echo hi,TermEnter,TermWait:800"
./lx.sh run packages/linc -- --headless --root packages/linc/examples/plugin_check --keys "PluginTick,PluginTick,PluginTick,Plugin:demo.hello"
./lx.sh run packages/linc -- --headless --remote u@host:/remote --ssh-prog packages/linc/examples/remote_check/fake_ssh --keys "RemoteDisconnect,RemoteReconnect"

# 回归测试
cargo test -p lx --test linc
./lx.sh run packages/linc/examples/model_check/main.lx
./lx.sh run packages/linc/examples/interaction_check/main.lx
./lx.sh run packages/linc/examples/vim_check/main.lx
./lx.sh run packages/linc/examples/plugin_check/main.lx
./lx.sh run packages/linc/examples/remote_check/main.lx
```

**Linc 命令行参数**（写在 `--` 之后）：

| 参数 | 说明 |
| --- | --- |
| `[文件\|目录]` | 位置参数：文件则打开并把所在目录作为根；目录则作为工作区根并打开内置演示文件；缺省打开 `packages/linc/main.lx` 演示文本 |
| `--headless` | 无头模式：不打开窗口，打印摘要/执行 `--keys`/按 `--out` 导出 PNG 后退出（`--out`/`--keys`/回归脚本都应带它） |
| `--window` | 兼容旧脚本：显式要求 GUI（默认已是 GUI） |
| `--root <目录>` | 指定工作区根目录（优先于位置参数推导） |
| `--query <文本>` | 初始查找词（默认 `fn`） |
| `--open <文件>` | 追加打开文件，可重复 |
| `--keys <脚本>` | 逗号分隔的无头按键脚本（方向/Home/End/Enter/Backspace/Delete/PageUp/PageDown、`TabNext`/`TabPrev`/`Close`/`Reopen`/`Undo`/`Redo`/`Copy`/`Paste`/`Find`、`QuickOpen`/`CommandPalette`/`ProjectSearch`/`ProjectReplace`、`Theme*`、`Lsp*`/`Git*`/`Preview*`、`Term*`（Toggle/New/Close/Clear/Paste/`Term:<文本>`/Enter/Pump/Wait:<ms>）、`Vim*`（Toggle/Esc/Enter/`Vim:<按键序列>`）、`Plugin:<id>`/`PluginTick`、`RemoteDisconnect`/`RemoteReconnect`、`Settings`/`SettingsClose`/`SettingsPageUp`/`SettingsPageDown`/`SettingsEnd`、`Char:<文本>` 等） |
| `--out <文件>` | 无头模式下渲染并写出 PNG 快照；同时打印 `snapshot=` 与 `png_bytes=` |
| `--width <像素>` / `--height <像素>` | 初始窗口尺寸或无头快照尺寸（默认 960×600） |
| `--theme <名称>` | 主题：`dark`（默认）/`light`/`contrast`（支持 `high-contrast`/`hc` 等别名） |
| `--config <文件>` | 显式配置文件路径（优先于工作区 `.linc/config.json`） |
| `--lsp <命令>` | 语言服务器启动命令（经 `/bin/sh -c` 执行；优先于配置里的 `lsp` 字段） |
| `--vim` | 启动时启用 Vim 模式（等效配置 `vim.enabled` / `vim_toggle` 命令） |
| `--terminal` | 启动时打开底部终端面板（默认 shell 或 `--shell` 指定） |
| `--shell <路径>` | 终端面板使用的 shell（默认 `/bin/sh`） |
| `--remote <user@host:path>` | 启动时经 SFTP 连接远端工作区（文件树/打开/save/预览走远端，状态栏显示 `SSH`） |
| `--ssh-prog <路径>` | 覆盖 SFTP/远端终端使用的 ssh 程序（默认 `ssh`；示例/测试用 fake ssh） |

真实窗口下已接通：可拖拽调整窗口尺寸并由 `EVENT_RESIZE` 事件驱动重排、每 500ms 文件监视（外部改动自动重载干净文档、脏文档提示 `External change`、根目录新增/删除文件刷新侧栏）、侧栏文件/标签/编辑区鼠标点击（侧栏点击命中 `sidebar_index_at_height` 计入 `sidebar_scroll` 偏移并排除视口下方；点击文件打开、点击文件夹或展开箭头切换 `expanded` 并递归展开/折叠，行首用 `lxui` 内置矢量图标 `chevron_down`/`chevron_right` 表示展开/折叠并按层级缩进，文件夹行带 `folder`/`folder_open` 图标、文件行按类型显示 Winc 风格独立语义图标或彩色语言缩写（LX/RS/PY/JS/TS 等，`fileicons.lx` + `file_monogram_widget`），活动文件行用 `theme.selection` 蓝色背景高亮、不再加 `* ` 前缀（标签页位于沉浸式顶栏内，`TAB_BAR_HEIGHT=28` 圆角胶囊按文件名自适应宽度，活动标签带文件图标 + 关闭 `×`、非活动标签降对比，未保存仍在名称后显示 ` *`；命中 `tab_index_at`/`tab_close_hit` 与布局共用 `tab_x_at`；顶栏空白拖动窗口、折叠按钮切换侧栏、`+` 直接新建未命名临时文件（untitled，参照 Winc 直接打开空临时标签，不再弹快速选择））、拖拽选区（按下拖动扩展选区，按字形宽度换算列——ASCII 0.6em、中文/全角 1em，选中片段叠加 `theme.selection` 背景并保留原语法高亮样式，支持跨行/空行选区；指针拖出编辑区上下边缘时逐事件滚动视口，落点钳制到可见行与行尾）、侧栏与编辑区滚动条的点击/拖拽（按轨道位置跳转、按住拇指拖动、`Editor::sidebar_scroll` 与 `viewport_top` 同步钳制）、离散滚轮与触摸板精确滚动（指针在侧栏区域时滚侧栏文件树，否则滚编辑区）、编辑区可见插入符（随光标列与行高绘制，暗色主题纯白 `#ffffff`、亮色主题前景深色，13px 字号居中、530ms 闪烁、输入/点击及实际发生滚动的滚轮重置为显示，无溢出内容里空滚滚轮不打断闪烁；仅当应用在前台且窗口为 key window、焦点在编辑区、终端未聚焦且命令/搜索浮层未打开时显示，IME 组合时保持常显；当前行以 accent 10% 淡色背景整行高亮）；Shift 扩展选区、Tab 缩进 / Shift+Tab 反缩进（参照 Winc：按上一非空行上下文补齐或退级、行内对齐到下一个 4 列停位、多行选区逐非空行缩进，编辑区 Tab 不再切标签）、Ctrl/Cmd+Tab 前后切换标签、Cmd/Ctrl 快捷键（保存/关闭/撤销/重做/复制/剪切/粘贴/全选/侧栏/查找/替换/快速打开 `Cmd/Ctrl+P`/命令面板 `Cmd/Ctrl+Shift+P`/项目搜索 `Cmd/Ctrl+Shift+F`/项目替换 `Cmd/Ctrl+Shift+H`/循环切换主题 `Cmd/Ctrl+Alt+T`；项目搜索/替换面板内 `Alt+C`/`Alt+W`/`Alt+R` 切换大小写/整词/正则；LSP 动作 `Alt+Space` 补全/`Alt+H` 悬浮/`Alt+D` 跳转定义/`Alt+N` 重命名/`Alt+Shift+F` 格式化/`Alt+.` 代码动作/`Alt+\\` 取消请求）、UTF-8 文本输入与完整 IME 候选/提交（编辑行内联显示下划线预编辑，候选提交落字、取消组合）、系统剪贴板 C/X/V 桥接，快速打开/命令面板/项目搜索/项目替换/重命名输入浮层（查询过滤、上下选择、Enter 打开或执行并选中项目搜索命中、替换面板 Tab 切换查询/替换框并在替换框回车写回磁盘、Alt+C/W/R 切换大小写/整词/正则、Escape/点击关闭；有未保存改动的打开标签在项目替换时跳过），LSP 补全/悬浮浮层支持上下选择、Enter/Tab 接受前缀替换、Escape/点击关闭与输入前缀过滤，以及基于 `lxui::damage` 的帧缓存（无变化不重绘、不送帧）。

## 当前状态与路线

- **M1 无头垂直切片**：已完成（文本/选区/编辑事务/撤销、查找、单行词法、文件树、无头 `ui` DSL 视图与 PNG 快照、模型测试）。
- **M2 交互编辑器壳**：已完成（八批）——`Editor` 控制器、真实目录文件树、真实窗口循环、鼠标命中/拖拽/滚轮、独立 resize 事件、`ui` DSL `<span>` 富文本片段、`lxpf` 键盘文本/修饰键/完整 IME 与 Linc 快捷键接线、damage 帧缓存。
- **M3 工作区与命令**：第一批已完成快速打开（fuzzy）与命令面板；第二批已完成项目搜索（多文件结果面板、回车跳转并选中命中）；第三批已完成项目替换（查询/替换双输入框、磁盘写回、干净标签重载、dirty 标签跳过）；第四批已完成搜索/替换选项（默认大小写无关、Alt+C 大小写敏感、Alt+W 整词、Alt+R 正则子集，选项行展示与替换共用规则）；第五批已完成主题与配置（`dark`/`light`/`contrast` 三套主题、命令面板主题命令与 `Cmd/Ctrl+Alt+T` 循环、`<root>/.linc/config.json` 的 `theme`/`show_sidebar`、CLI `--theme`/`--config`、隐藏侧栏几何/命中自适应与主题切换整帧重绘）；第六批已完成键位表（`keys.lx`、配置 `keymap` 逐项改绑/`none` 解绑、重复键位与未知 action 校验、命令面板动态提示、默认新增 `Cmd/Ctrl+Shift+T` 重开、剪贴板桥接跟随改绑）；第七批已完成文件监视（`lxpf::watch` 跨平台 mtime/size 元数据、`watcher.lx` 根目录树签名与打开文档快照、窗口循环每 500ms 轮询：树变化刷新侧栏、干净文档自动重载、脏文档保留缓冲并提示 `External change`、删除提示 `Deleted on disk`、自身保存只更新快照不重载，变化时触发 damage 重绘）；第八批已完成设置弹窗（参照 Winc）：`Cmd/Ctrl+,` 打开只读快捷键页（六组 57 行、行尾键帽显示当前绑定，重做同时显示 `⇧⌘Z` 与 `⌘Y`，未绑定显示空），Esc/`Cmd+W`/点击卡片外/关闭按钮关闭，上下/翻页/Home/End 与滚轮/拖拽滚动条浏览，首版不支持编辑快捷键；M3 计划项保持全部落地。**M4 LSP** 第一批已完成：新增 `lxpf::process` 双向管道子进程（POSIX `/bin/sh -c`）与 `lsp.lx` 协议层（`Content-Length` 增量帧缓存、JSON-RPC 请求/通知/响应/错误/取消、initialize 能力协商、`didOpen`/`didChange` 全文/`didSave`/`didClose`、诊断/补全/悬浮/跳转/重命名/格式化/代码动作解析、`LspClient` 阻塞握手与关闭），`interaction_check` 覆盖协议解析、URI/UTF-16 与 `cat` 回显/预写响应握手。**M4 LSP 第二批已完成编辑器接入**：`Editor` 持有 LSP 会话与文档同步表，启动时 `initialize` 后自动对打开文档发 `didOpen`，编辑/关闭/保存按全文同步发 `didChange`/`didClose`/`didSave` 并维护版本号；支持异步补全/悬浮/跳转/重命名/格式化/代码动作请求，响应按 id 匹配，超时自动 `$/cancelRequest` 并支持主动取消；结果应用包括补全插入、hover 文本、跳转自动打开目标文件并定位 UTF-16 位置、格式化与代码动作应用 `TextEdit`、重命名跨打开/磁盘文件应用 `WorkspaceEdit`；`view.lx` 用 `ui` DSL 叠放补全/悬浮浮层并在 gutter/状态栏显示诊断，`app.lx` 每轮驱动 `lsp_tick`，`main.lx` 新增 `--lsp`、LSP 按键脚本与摘要 `lsp=`/`diagnostics=`；`config.lx` 支持 `lsp` 命令字段；`fake_lsp_server.py` 驱动的 `interaction_check` 与 `linc.rs` CLI 回归覆盖上述路径。**M4 LSP 第三批已完成交互入口**：7 个 LSP action（补全/悬浮/跳转定义/重命名/格式化/代码动作/取消）接入 `keys.lx` 键位表与命令面板（命令面板扩到 21 个命令），`dispatch_action` 按动作分发，`Alt+Space`/`Alt+H`/`Alt+D`/`Alt+N`/`Alt+Shift+F`/`Alt+.`/`Alt+\\` 可直接触发并支持配置改绑；补全浮层接入键盘导航（Up/Down 选择、Enter/Tab 接受、Escape/其它输入/点击关闭，输入关闭后继续落字），hover 浮层任一键/Escape/点击关闭；重命名新增 `PALETTE_RENAME` 输入浮层（`Alt+N` 或命令面板打开，输入新名字 Enter 提交，Esc 取消，`view.lx` 显示标题/提示/输入前缀），`interaction_check` 改为通过快捷键与浮层走完整交互路径并覆盖命令面板计数/键位提示。**M4 LSP 第四批已完成诊断与补全收口**：诊断导航 `Alt+]`/`Alt+[`、诊断面板 `Alt+E`（汇总缓存、过滤、回车跳转）、补全完整候选缓存与前缀过滤/退格重筛/接受替换前缀、多代码动作选择器与 `format_on_save` 保存后格式化落盘。**M4 LSP 第五批已完成 LSP 能力收尾**：新增签名帮助（`Alt+K`，`PALETTE` 浮层风格展示签名/文档/活动参数，任意键关闭）、文档符号（`Cmd/Ctrl+Shift+O`）与工作区符号（`Cmd/Ctrl+T`）过滤跳转面板 `PALETTE_SYMBOLS`、inlay hints（`Alt+I` 开关，按行尾灰字展示）；`lsp.lx` 能力协商扩展 `signatureHelpProvider`/`documentSymbolProvider`/`workspaceSymbolProvider`/`inlayHintProvider`，请求构造与响应解析覆盖签名帮助、`documentSymbol`（`DocumentSymbol` 层级展平含 `children` 与 `SymbolInformation` location）、`workspace/symbol`（SymbolInformation/WorkspaceSymbol）与 `inlayHint`（字符串/分段 label）；`fake_lsp_server.py`、`view.lx`、`main.lx` 与 `interaction_check` 全链路覆盖并同步 37 action/28 命令计数。**M4 计划项全部落地。** **M5 Git 集成第一批已完成（M5 计划项全部落地）**：新增 `git.lx`（`lxpf::process` 同步执行 git CLI，porcelain 状态解析、摘要/差异行、暂存/取消暂存/提交、最近 30 条文件历史、冲突标记检测），`keys.lx`/`palette.lx` 增加 5 个 Git action 与 6 个命令（同步为 42 action/34 命令，默认 `⇧⌘G` 源码管理、`⌥G` 当前文件差异、`⌥S` 暂存/取消暂存、`⌥M` 提交、`⌥L` 文件历史）；`Editor` 持有 Git 状态，`new` 自动探测仓库并在保存后刷新，新增 `PALETTE_GIT_STATUS`/`PALETTE_GIT_DIFF`/`PALETTE_COMMIT`/`PALETTE_GIT_HISTORY` 面板（状态列表过滤/跳转、差异滚动与 +/-/@@ 着色、提交信息输入框、历史列表过滤），`dispatch_action` 接入 `git_status`/`git_diff`/`git_stage`/`git_commit`/`git_history`/`git_refresh`；`view.lx` 状态栏追加 `git <branch> +N ~N !N ↑N ↓N` 摘要、编辑行冲突标记高亮提示、Git 面板标题/页脚/差异行配色；`main.lx --keys` 增加 `GitStatus`/`GitDiff`/`GitStage`/`GitCommitPrompt`/`GitHistory`/`GitRefresh`/`GitCommit:<msg>` 与摘要 `git=`；`interaction_check` 覆盖解析/摘要/差异/冲突、真实临时仓库状态→差异→暂存→提交→历史闭环与冲突文档渲染。边界：Git 调用同步阻塞 UI、Windows `lxpf::process` 为 stub、仅整文件暂存与冲突标记提示（无逐 hunk 暂存/合并界面）。**M6 预览已落地**：新增 `preview.lx` 数据层与 `fileio.read_bytes`；`Editor` 新增 `preview_visible`/`preview_doc`/`refresh_preview`/`preview_toggle_action`/`preview_refresh_action`（打开、切换标签、保存与外部重载自动刷新；二进制图片/PDF/Office 以 `Document.binary_preview` 只读占位文档打开，禁止编辑和保存）；`keys.lx`/`palette.lx` 增加 2 个 action/命令（`⇧⌘V` 切换预览、`⌥⇧V` 刷新预览，同步为 44 action/36 命令）；`view.lx` 在编辑区右侧渲染预览分栏（宽度约 42% 钳制 180–360，Markdown/SVG/CSV/HTML 行样式着色，HTML 永不注入原始标签只显示转义纯文本，PNG 用 `ui` DSL `<image src=... fit="contain" sampling="bilinear"/>` 渲染（`lxui::dsl::image` 已支持 fit/sampling 属性）），`hit_test_in`/`editor_pos_at_in` 带窗口宽吞掉预览区点击；`app.lx` 鼠标命中改用带窗口宽版本；`main.lx --keys` 增加 `PreviewToggle`/`PreviewRefresh` 与摘要 `preview=`/`preview_kind=`；`interaction_check` 覆盖 Markdown/CSV/HTML 安全/SVG/PNG/PDF/Office 解析、`read_bytes`、二进制只读、预览切换/刷新/命中排除/渲染与不安全 HTML 降级。12-23 第二批：PDF 增加文本抽取（未压缩与 FlateDecode 流，`Tj`/`TJ` 括号与 UTF-16BE 十六进制字符串）；Office docx/xlsx/pptx/odt/ods/odp 增加 ZIP 文本抽取（stored 与 raw deflate；docx/pptx 段落、xlsx sharedStrings/单元格值、ODF 文本段落）；`lxui::png` 导出 `inflate_zlib_stream`/`inflate_raw_deflate` 供复用；`ui` DSL `<image>` 支持 `fit`/`sampling`，预览图改回 DSL 标签。12-23 第七批：SVG 增加线性/径向渐变与 `feGaussianBlur` 简单滤镜；PDF 增加 Form XObject 递归（`/Matrix` + `q/Q`）与轴向/径向 Shading（`sh`）；Office 增加 ODF（odt/ods/odp）首屏版式与嵌入 PNG/JPEG/BMP 图片绘制；WebP 增加 `frames`/`frame_count`/`decode_first_frame`（动画元数据与首帧 VP8L 解码），预览对动画 WebP 标注帧数并落首帧 PNG 预览图。12-23 第八批：SVG 支持 `<use>`/`<text>`/`clipPath`/`mask` 与 feOffset/feColorMatrix/feComponentTransfer 图层滤镜；PDF 支持 Type3 嵌入字形轮廓与 ExtGState 软蒙版，扫描件接入 macOS Vision OCR；Office docx/pptx/xlsx 多页分页与 CoreText 注册字形绘制；WebP 动画由纯 lx 逐帧合成（失败回退平台解码）。仍有限制：PDF 未实现 TrueType/CFF FontFile2 解析，软蒙版仅覆盖常用灰度路径子集，OCR 仅 macOS Vision（非 Apple 返回空），ODF 仍单页。**未命名临时文件边界**：点击 `+` 新建 `untitled` 临时文档默认 `Plain Text`；首次保存走 `lxpf::dialog::file_dialog_save` 原生另存为对话框，目前仅 macOS 实现（Linux/Windows 返回空、保存提示 `Save cancelled`），远端连接下未命名文档不可另存，待后续补平台另存为/远端另存。

## 配置

工作区根目录可放 `.linc/config.json`（未知键忽略；非法配置回退默认值并把 `Config error: …` 写到状态栏）：

```json
{
  "theme": "light",
  "show_sidebar": false,
  "lsp": "lx lsp --stdio",
  "format_on_save": false,
  "keymap": { "save": "mod+alt+s", "close": "none", "theme_light": "mod+1" },
  "vim": { "enabled": false },
  "terminal": { "shell": "", "scrollback": 5000 },
  "remote": { "hosts": [] }
}
```

- `theme`：`dark`（默认）、`light`、`contrast`（高对比度），也接受 `high-contrast`/`hc` 等别名与大小写。
- `show_sidebar`：布尔值，默认 `true`；隐藏后编辑区从窗口左侧展开，点击/坐标换算同步。
- `lsp`：语言服务器启动命令（经 `/bin/sh -c`），字符串或 `null`，默认空串（不启动）；CLI `--lsp <cmd>` 优先于配置。POSIX 管道，Windows 目前为 stub（启动失败写入 `status`/`lsp_error`）。
- `format_on_save`：布尔值，默认 `false`；开启且服务器支持 `formatting` 时，保存成功后自动请求格式化并应用，结果写回磁盘触发 `didSave`（无改动时保持已保存状态）。
- LSP 符号面板支持文档符号与工作区符号过滤跳转；inlay hints 需手动 `Alt+I` 开启/关闭（当前按行尾展示，非精确列内联）。
- `keymap`：对象，键为 action（如 `save`/`close`/`reopen`/`copy`/`cycle_theme`/`panel_case`/`lsp_completion`/`lsp_rename`/`lsp_next_diagnostic`/`lsp_diagnostics`），值为键位字符串或 `none`/空串解绑；`mod`/`cmd`/`ctrl` 统一表示 Cmd（macOS）或 Ctrl，可加 `alt`/`shift`，字符键支持单字符与 `space`/`minus`/`equal`/`slash` 等名称；未知 action、非法键位或与其他绑定重复（`duplicate shortcut`）会回退默认配置并显示 `Config error`；`panel_*` 仅在项目搜索/替换面板打开时生效。功能键/方向键/回车等非字符键仍固定路由，暂不支持改绑。
- 优先级：`--theme` > `--config <path>` > 工作区 `.linc/config.json` > 默认。
- 命令面板搜索 `Theme:` 可直接切三套主题；`Cmd/Ctrl+Alt+T` 循环切换。

- **Git 日志面板异步化与非阻塞标准（2026-12-28）**：`packages/lxui/async_job.lx` 定为 UI 非阻塞后台任务标准（UI 线程不做耗时操作）；新增 `async_proc.lx` 把 `lxpf::process` 注入为五个非阻塞钩子（`proc_read(timeout=0)`、`proc_is_alive`、新增 `proc_exit_code`）；`git.lx` 新增异步命令构造与解析 helper；`editor.lx` 的 `refresh_git_panels`/`git_log_select_commit`/`open_git_log_for_hash` 改提交后台任务立即返回，新增 `git_log_loading`/`git_log_branches_loading`/`git_log_detail_loading`/`git_log_load_error`/generation/pending 字段与 `poll_async_jobs`/`has_pending_async_jobs`/`cancel_async_jobs`；`app.lx` 主循环每轮 poll、有在途任务等待上限 8ms、退出取消任务；`view.lx` 显示加载/错误文案且不恢复 `overflow_hidden`；`interaction_check::check_git_panels` 增加异步轮询 helper 与立即返回/连续切分支覆盖/按 hash 打开断言。

- **Git 日志提交列表滚动宽度抖动修复（2026-12-28）**：红框所示中列滚动时宽度变化挤动右侧详情列的根因是 `w_fill` 主轴 grow 会保留内容自然宽度下限，叠加提交说明按 `5.8px/字符` 估算导致中文把中列撑宽；`view.lx` 将 `center_col` 改为显式固定宽 `w="${center_w}"`（`git_log_center_w` 精确保留两条 1px 分隔线扣 2px）、新增按真实字体宽度截断的 `ellipsize_px` 并用于提交说明/分支标签/作者/时间四列；`interaction_check::check_git_panels` 增加超长中文说明与短说明两种滚动位置下右侧详情列逐像素一致的回归断言。


- **Git 日志面板打开过渡动画（2026-12-28）**：`view.lx::build_git_log_panel` 外层使用 lxui 声明式 `<transition prop="opacity, translate_y" duration="170ms" enter="opacity=0 translate_y=14" enter_duration="170ms" easing="ease-out" key="901">`，面板打开时从下方 14pt 淡入上滑落稳；新增 `ViewMotionState`/`view_motion_state_new`/`view_motion_active` 与 `render_frame_motion_cached`/`render_frame_motion_cached_hud`（静态渲染函数保持不变）；`app.lx` 主循环持有过渡状态，在途期间每轮请求重绘、将等待缩短到 ~14ms 帧预算并禁用侧栏快速裁剪路径；`interaction_check::check_git_log_open_animation` 断言首帧透明、中点不同像素、170ms 落稳不重绘、关闭立即结束。


- **折叠按钮改为悬停显示的 chevron 图标（2026-12-28）**：gutter 文本不再拼接 `v`/`>`，末尾折叠列保留空格占位维持 7 列等宽；`Editor` 新增 `gutter_hover`/`set_gutter_hover`，`app.lx` 在鼠标移动/抬起时用 `editor_gutter_hit` 同步；`view.lx` 仅在悬停行号栏时为可折叠可见行叠加 14px `chevron_down`/`chevron_right` 图标（`FOLD_ICON_SIZE/LEFT/TOP_PAD`，与行号同 `scroll_y` 滚动，默认不生成图标节点），命中区沿用最右折叠列；`interaction_check::check_code_folding_and_indent_guides` 断言默认隐藏、悬停显示、折叠切换图标像素变化与移出隐藏。


- **折叠图标左右留白优化（2026-12-28）**：`LINE_TEXT_OFFSET` 54.6→62.4（8 列），末两列（15.6px）作为折叠图标槽，gutter 文本补齐 2 个空格占位保持等宽；`FOLD_ICON_LEFT=47.6` 让 14px chevron 视觉左右各留约 4.3px 空白，`fold_toggle_hit_at` 命中区扩到末两列；`interaction_check::check_code_folding_and_indent_guides` 增加图标左右空白 >=3px 像素断言，窄窗编辑器像素测试改为隐藏侧栏/浮点采样以适配加宽后的 gutter。


- **Git 日志面板底边锚定高度展开动画（2026-12-28）**：面板根容器改为 `overflow_hidden` 无圆角容器，圆角岛背景移到绝对定位子节点随当前高度 `h_fill` 伸缩（落稳走 `clip_direct` 快路径）；`<transition prop="height, top" duration="170ms" enter="height=0 top=${pb}" ...>` 让 `height 0→ph` 与 `top pb→pt` 同步插值、底边保持不动，面板高度逐步向上展开（替代旧版只改 opacity/translate_y 的方案）；`interaction_check::check_git_log_open_animation` 用顶/中/底三探针断言 0/30/85/170ms 高度增长与底边锚定、落稳不重绘、关闭立即收起。


- **折叠图标平滑滚动对齐修复（2026-12-28）**：删除独立 stack 叠层（`lxui` stack 分支不应用自身 `scroll_y` 给绝对定位子节点，导致有 `viewport_frac_px` 时图标比代码/行号低至多一行）；改为把绝对定位 `<icon>` 直接放入 `gutter_nodes` 行号列滚动容器，与行号文本共享同一 `scroll_y`；`interaction_check::check_code_folding_and_indent_guides` 增加 `viewport_frac_px=9.5` 断言：可折叠行行带内图标亮像素 >5、下一行行带为 0。


- **Git 日志面板开合上方同步压缩动画（2026-12-28）**：`view.lx` 给面板 `<transition key=901>` 补 `exit="height=0 top=pb"` 退场，并给主编辑岛背景、侧栏岛背景、内容行、右列编辑区分别挂 `prop="height" duration="170ms" easing="ease-out"` 过渡（key 902–905），开合时上方文件列表/编辑区高度与面板同进度压缩/回弹；新增 `viewport_lines_for_ed_expanded` 让 `app.lx` 在打开动画期间保留展开态行数、结束时回填最终行数，关闭时新行随高度回弹逐步露出；`check_git_log_open_animation` 改为开合各阶段间隙像素探针。

设计文档：`../../docs/design/流星语言Winc复刻设计-v1.md`；缺口看板：`../../.agents/TASKS.md`。

- **沉浸式顶栏 / 侧栏折叠 / 标签胶囊（2026-12-25，参照 Winc）**：macOS `lxpf` 窗口改为 `NSFullSizeContentViewWindowMask` + 透明标题栏 + 隐藏标题 + 去掉标题栏分隔线，内容一直铺到窗口顶部，系统交通灯（红黄绿）直接浮在 Linc 自绘的深色顶栏左侧；顶栏高 `CHROME_H=36`，交通灯右侧 70px 起是侧栏折叠按钮（`sidebar`/`sidebar_collapsed` 图标，悬停 8% 前景色圆角底；点击切换 `show_sidebar`，隐藏后按钮保留可重新展开、标签左移到 `x=104` 让开交通灯与按钮），侧栏显示时同排显示 `EXPLORER` 并延续侧栏右侧 1px 分割线。编辑区标签页移到顶栏：文件类型图标 + 文件名（活动标签高亮白字，非活动降为 `muted_foreground`），活动标签是 9% 前景色圆角胶囊（`rounded 6`）且右端显示 `×` 关闭按钮（非活动标签透明、无关闭按钮，悬停 4.5% 浅底），宽度按文件名自适应（96~220px，活动标签额外加 18px 关闭位；宽度用 `lxui::font::text_width` 按 13pt 真实比例字宽计算，`tab_text_width_13` 不再按 7.3pt/字符硬估算，文字与关闭按钮 × 紧邻不拉空），尾部 `+` 新建未命名临时文件（untitled）；空白顶栏按下通过 `lxpf::window::window_begin_drag`（`performWindowDragWithEvent:`）原生拖动窗口，双指/滚轮滚动与按键行为不变。`Editor` 新增 `chrome_hover`/`tab_hover` 与 `close_tab_at(idx)`（关闭非活动标签不跳走当前文档）。**交通灯对齐（2026-12-25，2026-12-28 修正）**：`app.lx::init_window_chrome` 注册 `lxui::window_chrome` applier，窗口创建后调用 `center_traffic_lights(chrome_center_y())`（统一中心 y=24 → 交通灯外框 y=16、x=7/spacing=20），交通灯与折叠按钮/EXPLORER/标签胶囊同为 y=24（早期曾按 `CHROME_H*0.5=18`，见下方 2026-12-28 修正条）；自定义位置/间距走 `lxui::window_chrome` API（`set_traffic_light_layout` / `center_traffic_lights_at`）。
- **岛式浮起面板（island，2026-12-25，参照 Winc）**：窗口底色 `theme.background`，其上两块圆角浮岛：左侧栏岛 `x=6, y=6, w=200`（仅显示侧栏时绘制），右编辑岛 `x=editor_origin_x(ed)`（显示侧栏 212 / 隐藏 6）、宽 `width-origin-6`，两岛 `y=6` 到 `height-24`、圆角 6、岛间距 6；岛背景 `theme.surface.mix(theme.foreground, 0.03)`（暗色 #1f1f23→约 #252529，比窗口底 #18181b 略亮）。内容行绝对定位 `top=36`，左右各留 6、间隙 6；右岛为一个整体，包含标签栏（胶囊顶 y=10）与编辑区（含预览分栏，背景同岛色）；终端改为独立岛（见下条「终端独立岛」）。状态栏高 24 位于两岛外底部、无上分隔线，文本左右各缩进 6。顶栏事件区高 38 叠在两岛顶部，交通灯/折叠按钮/`EXPLORER`（x=102）与标签水平位置不变（垂直中心统一为 `chrome_center_y()=24`，见下条）；侧栏折叠后右岛铺满 `x=6..width-6`、标签起点仍为 104。滚动条叠在岛内容上层，贴岛右缘留 2px，hover 加宽/变色、默认隐藏逻辑不变。
- **终端独立岛 + 状态栏终端图标入口（2026-12-28，参照 Winc）**：终端面板从主编辑岛底部拆出为第三块独立圆角岛，并在状态栏最右侧增加终端图标入口。① 几何：`view.lx` 新增 `terminal_reserve(ed)`（终端可见时 `TERMINAL_PANEL_H + ISLAND_GAP`，隐藏为 0），`main_content_height(ed, height)` 扣掉该占位，`viewport_lines_for(ed, height)`/`editor_scroll_height(ed, height)` 改带 `ed`（编辑区行数/滚动条/滚轮命中随终端开关收缩与恢复），`terminal_top(height)=workspace_height(height)-TERMINAL_PANEL_H`（去掉原 1px 分隔线）；侧栏岛保持整高不收缩。② 壳布局：主编辑岛背景高度改为 `island_h - terminal_reserve(ed)`，右列高度固定为 `main_content_height`；终端可见时在主编辑岛下方另画一块 `<boxed>` 岛背景 + 同矩形绝对定位容器（内含 `build_terminal_panel`，面板本身去掉 bg 改为 `h_fill`），宽同 `main_island_width`、圆角 `ISLAND_RADIUS`，与主编辑岛之间露出 6pt 窗口底色。③ 状态栏：右侧改为 row 分组，光标/格式文本后追加 22×22 圆角 6 的终端图标按钮（`lxui` 的 `terminal` 图标 14px；终端可见或悬停用 `foreground`，否则 `muted_foreground`，悬停底色 `theme.foreground.alpha(0.08)`）；新增 `STATUS_TERMINAL_SIZE=22`、`status_terminal_hit(x, y, width, height)`、`status_hover_at(...)`、`STATUS_HOVER_NONE/TERMINAL`，`HitTarget` 增加 `StatusTerminal`，`hit_test_in_height` 优先命中状态栏最右侧矩形。④ 交互：`Editor` 新增 `status_hover` 与 `set_status_hover`；`app.lx` 鼠标按下先判 `status_terminal_hit` → `dispatch_action("terminal_toggle")`，移动/松开同步 hover，终端聚焦、DEC 鼠标上报与滚轮上报加 `y < workspace_height` 上界（不再吞掉状态栏点击），主循环检测 `terminal.visible` 变化时重算 `set_viewport_lines(viewport_lines_for(&ed, cur_h))` 并重绘；`terminal_toggle_action` 显示时设 `editor_focused=false`、隐藏时把焦点还给编辑器。⑤ 回归：`interaction_check::check_terminal_island` 断言终端可见时 `editor_scroll_height` 减少 `TERMINAL_PANEL_H + ISLAND_GAP`、可见行数变少、`status_terminal_hit`/`HitTarget::StatusTerminal` 命中、状态栏图标在隐藏/可见/悬停三种状态下的像素变化、两岛缝隙为窗口底色且终端岛内为岛底色、`terminal_toggle` 收起后焦点与行数恢复；既有 `viewport_lines_for` 调用同步改签名。⑥ 尺寸与重绘（2026-12-28 卡顿修复）：终端 PTY 行列不再按整窗尺寸估算，改按终端岛内文本区——`view.lx::terminal_island_width(ed, width)`（= `main_island_width`）与 `terminal_island_body_height()`（`TERMINAL_PANEL_H - 16 - 20 - 4 = 160`，rows≈8、cols≈88），`editor.lx::terminal_sync_size` 返回是否变化，`app.lx::sync_terminal_island` 在启动、`EVENT_RESIZE` 与主循环每轮调用，打开终端/侧栏切换/窗口缩放都保持同步；`terminal_paint.lx` 每帧 `terminal_paint_sync` 计算快照 FNV 签名，变化时递增修订号并由 `terminal_paint_revision()` 传进 `<canvas revision>`，终端输出变化因此触发 damage 重绘（空闲帧 `damaged==0` 仍不重绘）；绘制文本 run 前裁剪行尾空格，减少不可见空白字形光栅化。

- **状态栏 Git 日志图标入口（2026-12-28，参照 Winc）**：状态栏右侧在终端图标左边新增 Git 日志面板触发图标（`lxui` `history` 图标 14px，22×22 圆角 6 按钮，按钮间距 6；参照 Winc 状态栏 `GitShowLog` 的 history 图标位置）。仅当前工作区为本地 Git 仓库时显示（`status_git_log_shown`，非仓库/远端不显示）；图标默认 `muted_foreground`，`git_log_visible` 或悬停时转 `foreground`，悬停铺 `theme.foreground.alpha(0.08)` 浅底。`view.lx` 新增 `STATUS_GIT_LOG_SIZE=22`/`STATUS_ICON_GAP=6`/`STATUS_HOVER_GIT_LOG=2`、`status_git_log_hit`、`status_hover_at_ed` 与 `HitTarget::StatusGitLog`，`hit_test_in_height` 在状态栏区域优先命中；`app.lx` 鼠标按下分派 `git_log_toggle`（终端已打开时由动作关闭终端岛并打开日志），移动/松开同步 hover；`editor.lx::set_status_hover` 钳制 0..2。`interaction_check::check_git_log_status_button` 断言仓库/非仓库显示与命中、与终端图标不重叠、hover 区域、打开关闭的图标像素变化与终端互斥。
- **Git 日志面板独立岛 + 分支列自适应 + 提交列表固定列左对齐（2026-12-28，参照 Winc）**：① 岛式布局：底部 Git 日志面板从原来贴底满宽的内部区域改为独立圆角岛卡片，左右各留 `ISLAND_MARGIN`、与上方主编辑岛/侧栏岛之间留 `ISLAND_GAP` 并露出窗口底色，背景用 `island_background(&theme)`、圆角 `ISLAND_RADIUS`（后由下表性能优化移除 `overflow_hidden` 裁剪层）；`view.lx` 新增 `git_log_reserve(ed,height)`（可见时 `git_log_panel_height + ISLAND_GAP`）与 `sidebar_scroll_height_ed(ed,height)`，`main_content_height` 统一扣减日志与终端占位（`viewport_lines_for_ed` 不再重复扣），`build_shell` 中侧栏岛/主编辑岛高度同步收缩让位；`git_log_panel_hit` 改为带 `width/height` 五参、只在岛卡片矩形内命中，侧栏滚动条命中同步带宽度并随侧栏岛收缩。② 分支列宽度按最长分支名动态计算 `git_log_branch_w(ed,width)`（`GIT_LOG_BRANCH_MIN_W=176`、`GIT_LOG_BRANCH_MAX_W=240`、`GIT_LOG_BRANCH_MAX_CHARS=34`，`max_chars*6+53` 并受筛选/详情列最小宽度约束），渲染时用 `git_log_branch_fit_chars` 预算做省略，长分支名不再在固定 14 字处截断留下大块空白；筛选列与提交列表左边界改随 `git_log_center_x0(ed,width)` 动态对齐。③ 提交列表改为固定列宽左对齐：圆点 `12`、短 hash `54`、提交说明 `w_fill`（按剩余宽度动态省略）、分支标签 `92`、作者 `74`、时间 `62`，每行 `gap=0`、左右 padding 5，不再用弹性 spacer，使所有行各列起点完全一致。`interaction_check::check_git_panels` 断言日志岛顶部与主编辑岛底边留 `ISLAND_GAP`、侧栏滚动高度同步收缩、岛卡片命中/边缘不命中、间距像素为窗口底色而岛内为岛底色、长分支名令分支列变宽；同步更新 `sidebar_scrollbar_hit` 五参调用与动态筛选列命中。
- **Git 日志面板打开卡顿优化（2026-12-28）**：① 打开面板不再走 `refresh_git()`（避免无谓的 `git status` 与整文件 `git blame`），改为只刷日志数据；`refresh_git_panels` 在仅日志面板可见时跳过 Source Control 专用的 `git_worktrees`/`git_stashes`/`git_log` 最近提交，`git_log_panel_data` 并发启动分支列表与提交日志两个 git 子进程。② 提交详情合并为单次 `git_commit_detail`（`git show --format=%B<分隔符> --numstat` 同时取正文与文件统计），并新增详情缓存：同一提交 hash 重复选中直接复用，不再重复起 `git show`。③ 渲染层去掉 Git 日志面板内外 8 个 `overflow_hidden` 裁剪层（每个都会创建整块离屏图层）：分支列表按可视高度截断、详情文件按保守行数预算截断、标题栏自身圆角，避免无裁剪时溢出；打开首帧约 121ms→49ms、面板滚动帧约 116ms→15ms，1440×900@2 无头探针实测。④ 回归：`interaction_check::check_git_panels` 补 `git_commit_detail` 正文/文件统计与独立解析一致、`git_log_panel_data` 并发数据结果、详情缓存命中（重复选中不覆盖已加载正文）断言；踩坑记录见 `docs/pitfalls/linc-git-log-open-lag-v1.md`。
- **Git 日志面板三列滚动条（2026-12-28）**：左侧分支列、中间提交列表、右侧提交详情三个区域各自维护滚动偏移（`git_log_branch_scroll`/`git_log_scroll`/`git_log_detail_scroll`）与滚动条几何（`git_log_branch_scrollbar_geom`/`git_log_commit_scrollbar_geom`/`git_log_detail_scrollbar_geom`），轨道分别贴各自列右缘；沿用默认隐藏、悬停该列显示、滑块悬停加宽变色并可拖拽的项目口径，滚轮经 `git_log_area_at` 按列分流。分支列含「全部分支」行、切换分支归零，详情列统一 19px 行高并在切换提交时归零；仍按可见行切片渲染，不重新引入 `overflow_hidden` 裁剪层。`interaction_check::check_git_panels` 覆盖三列溢出滚动、钳制、列命中与滑块/轨道悬停。
- **顶栏垂直对齐修正（2026-12-28，参照 Winc）**：`view.lx` 新增 `chrome_center_y()=tabs_top()+TAB_BAR_HEIGHT*0.5=24`，交通灯（`center_traffic_lights(chrome_center_y())` → 外框 y=16）、24×24 折叠按钮（y=12..36，命中区同步 `chrome_toggle_top()`）、`EXPLORER` 标题容器（top=6、h=36）与右侧标签胶囊（y=10..38，中心 24）统一垂直中心；修复 island 布局后左侧仍按窗口顶 `CHROME_H/2=18` 居中、而右侧标签以岛内中心 24 为基准造成的上下错位（侧栏折叠后交通灯与标签相邻时最明显）。`interaction_check::check_immersive_chrome` 断言统一中心与折叠按钮命中边界，真实 GUI 2x 截图测得红/黄/绿圆心与活动标签胶囊中心同在图内 y=105.5px（逻辑 y=24）。
- **侧栏行留白收紧 / 交通灯左对齐 / 折叠过渡动画（2026-12-28）**：① 文件树行左右留白收紧：侧栏岛内边距 `SIDEBAR_PAD` 8→4，行左内边距基础 `SIDEBAR_ROW_PAD_L=2`（原 10，深度每级仍 +12）、行右内边距 `SIDEBAR_ROW_PAD_R=4`（原 8），选中/悬停圆角行底距岛左右缘各 4pt；② 交通灯与文件树展开/折叠箭头列左对齐：`app.lx` 改调 `center_traffic_lights_at(TRAFFIC_LIGHT_X, chrome_center_y(), TRAFFIC_LIGHT_DEFAULT_SPACING)`，关闭按钮外框左缘 `TRAFFIC_LIGHT_X=12`（= `ISLAND_MARGIN` 6 + `SIDEBAR_PAD` 4 + `SIDEBAR_ROW_PAD_L` 2），与箭头列同一条竖直对齐线（原默认 x=7，偏左 5pt）；③ 侧栏折叠/展开过渡动画：`Editor` 新增 `sidebar_t`/`sidebar_anim_active`/`sidebar_anim_from`/`sidebar_anim_to`/`sidebar_anim_start_ms`，`toggle_sidebar` 启动 180ms 缓入缓出（easeInOutCubic）过渡并由事件循环每轮调用 `step_sidebar_anim(monotonic_ms())` 推进与重绘（无头/测试可手动步进）；`view.lx` 新增 `sidebar_progress(ed)`，`editor_origin_x`、`tabs_left`、左右岛宽度（侧栏占位含间隙插值并裁剪固定 200pt 内容）、`EXPLORER` 标题（进度 <0.86 淡出）与侧栏滚动条显示均随进度插值；`show_sidebar` 保持逻辑目标语义，`apply_config` 等直接赋值立即生效（不播动画）。`interaction_check::check_immersive_chrome` 覆盖起点/中间帧/终点进度、`tabs_left` 插值与左对齐常量，`check_immersive_chrome` 断言 `TRAFFIC_LIGHT_X == ISLAND_MARGIN + SIDEBAR_PAD + SIDEBAR_ROW_PAD_L`。
- **GUI 清晰度与原生菜单栏**：窗口按 macOS `backingScaleFactor` 渲染并设置 layer `contentsScale`（跨屏变化触发 `EVENT_RESIZE` 重绘），启动时注册 CoreText 系统等宽字形；macOS 顶栏通过 `lxpf` 的 `NSMenu` API 安装 Linc 自己的应用菜单与 File/Edit/Find/View/Help（菜单动作复用 `Editor::dispatch_action` 与剪贴板桥接）；窗口内容区不再绘制自绘菜单条（`MENU_HEIGHT = 0`），避免 macOS 上出现系统顶栏与窗口内菜单重复。

- **编辑区文字渲染修复（2026-12-28，参照 Winc）**：`textfont.lx` 保留 SF Mono / SF Pro 字体句柄并登记 `set_sized_glyph_provider`，按编辑区目标像素字号（13px×scale）直接走 CoreText hinting 光栅化，不再从 64px em 大图降采样；`lxui::paint` 新增 `SizedGlyph` 缓存（按码点/字体族/字重/斜体/目标字号建键，上限 8192）与 `register_sized_glyph_family`，`paint_glyph_bitmap` 优先使用 sized 字形并把绘制原点 `round` 到物理像素整数格后再双线性混合，消除 `d` 等细竖笔被缩放/最近邻采样劈掉一侧的问题；`rasterize_scaled_glyph` 改为按目标 `tw×th` 面积平均（盒式滤波），em 路径宽度按比例绘制不再拉伸。`interaction_check::check_mono_stem_pixels` 以 2x 下 `"        d  "` 断言竖笔中心满亮、左右抗锯齿列完整（旧路径左列增量 36，新路径 49/132/79）。

M7（终端、Vim、插件、SSH remote）设计稿见 [`docs/design/流星语言WincM7设计-v1.md`](../../docs/design/流星语言WincM7设计-v1.md)。M7-1a（`lxpf::pty` POSIX PTY + `proc_spawn_argv`）、M7-1b（`terminal.lx` 模型/增量 VT）、M7-1c（`terminal_panel.lx` 真实 PTY 面板、键位/IME/剪贴板/滚动/resize、命令与配置）、M7-2（`vim_state.lx`/`vim.lx` 核心模态 Vim 与 Editor/app 接线、`:w/:q/:s` 等命令行）、M7-3（`plugin_state.lx`/`plugin.lx` 外部进程 JSON-RPC 插件、能力声明、命令面板合并与示例插件）与 M7-4（`remote.lx` SFTP v3/SSH 工作区、远端终端/LSP argv、断线重连提示与 fake ssh 端到端示例）均已落地。12-23 M7 剩余边界收口：lxui 新增 painter 自绘 API（`PaintCmd`/`painter_fill_rect`/`painter_draw_text`/`painter_draw_line`，`Content::Drawing` 回调回放），Linc 终端改由 `terminal_paint.lx` 自绘；Vim 增加 Visual Block（`Ctrl+V` 矩形选择/删除/复制/修改）与宏（`q{reg}`/`@{reg}`/`@@`）；远端文件监视接入 SFTP 轮询并在 `Editor.poll_watch` 重载/提示；新增 `examples/real_ssh_check/` 以临时 sshd + 真实 OpenSSH 验证 SFTP 与监视；`platform.c` 为 Windows 补 ConPTY 实现（CreatePseudoConsole/ResizePseudoConsole/管道/进程生命周期，本机 macOS 无法编译验证，标记 Windows 待实测）。12-23 终端鼠标/尺寸收口：`terminal.lx` 支持 DEC 鼠标模式 9/1000/1002/1003 与 SGR 1006/UTF-8 1005/urxvt 1015 上报、CSI 18/14/21/16 尺寸应答与 DSR；`terminal_panel_pump` 把应答写回 PTY；`app.lx` 接通终端区域按下/松开/拖拽/移动/滚轮上报（鼠标模式开启时滚轮优先上报）；`--remote ... --terminal` 可启动 `ssh -tt` 远端终端并通过本地 PTY→ssh SIGWINCH 透传尺寸；新增 `examples/m7_mouse_check/` 与 `linc.rs` 回归。12-23 插件 OS 级沙箱：macOS 插件子进程经 `sandbox-exec -p` 包装，默认禁网络与全局写盘，`fs.write` 放开工作区写、未声明 `fs.read` 禁止读工作区（插件目录仍可读），工作区/插件目录先 realpath 规范化；新增 `examples/m7_plugin_sandbox/` 与 `linc.rs` 回归。仍保留：Windows ConPTY 实机验证、Linux/Windows 对应沙箱机制。

- **滚动性能与横向滚动（2026-12-28）**：`document.lx` 用 `dirty`/`content_rev`/`max_line_px` 缓存避免每帧全文 join，`session_signature` 改用修订号，`view.lx` 空查询跳过全文匹配；`app.lx` 事件循环以 8ms 节流合并连续滚轮/拖拽重绘；`lxui::raster::fill_rounded_rect` 按 clip 裁剪并对不透明大圆角矩形内部走 `fill_solid_rect` 快路径（单帧 86ms→14ms）。编辑区支持横向滚动：`Editor.h_scroll_x`/`scroll_horizontal_by`，`view.lx` 将 gutter 与文本行拆开、文本行 `scroll_both` + `scroll_x`，点击/拖拽列映射计入横向偏移；`app.lx` 支持 `Shift+滚轮`、横向滚轮/触控板横向滑动与横向钳制；编辑区底部新增横向滚动条（`editor_hscrollbar_geom`/`editor_hscrollbar_hit`/`hscrollbar_offset_for_x`，仅横向溢出时按悬停显示、悬停滑块加宽变色、支持轨道点击与拖拽，`SCROLL_HOVER_EDITOR_H=3`），暂无光标自动横向跟随。
- **状态栏精简（2026-12-28，参照 Winc）**：状态栏不再堆叠语言/行数/token/查找/dirty/主题/LSP/Git/预览/SSH/VIM/Terminal/内部状态等长串，仅保留两端信息——左侧当前文件路径面包屑（`workspace::breadcrumb(root, path)`：`目录名 > 相对路径各段`，未命名显示 `untitled`，工作区外/远端退化为路径分段）；右侧当前光标位置 `行:列`，有选区时追加 `(N 行, M 个字符)`（按选区最小/最大端点、视觉行数与 `selected_text().len_chars()` 统计，尾端列 0 时不计空尾行），再固定显示 `LF   UTF-8   空格: 4`。`view.lx` 新增 `status_path_text`/`status_cursor_text`/`status_file_format_text`/`status_right_text`；状态栏容器用 `Style::row().justify_between().items_center()` 左右两端对齐，文本改用 `status_span_widget`（覆盖 `rich-spans` 默认 `w_fill` 为按内容宽度，否则两端文本会被平分）。`Editor.status` 仍保留供无头 CLI 摘要与操作反馈测试使用，但不再拼进可见状态栏。状态栏最右侧追加终端图标入口（22×22，见「终端独立岛 + 状态栏终端图标入口」条），点击切换终端独立岛。

- **滚轮两侧同速（2026-12-28）**：编辑区新增 `Editor.viewport_frac_px` 亚行偏移与 `scroll_by_px(delta_px, line_h)`，`app.lx` 滚轮编辑区改按 `lines * SIDEBAR_ITEM_H(24px)` 像素滚动，与侧栏文件树物理速度一致；`view.lx` gutter/文本行容器改用 `scroll_y` 平移并多渲染底缘半行，当前行背景/插入符与点击拖拽命中均计入 `editor_view_offset_px`，纵向滚动条拇指随亚行偏移连续移动；`interaction_check::check_editor_smooth_wheel_scroll` 覆盖。

- **滚轮速度对齐 Winc（2026-12-28）**：`scroll.lx` 新增 `wheel_scroll_px`/`wheel_line_px` 与 `WHEEL_LINES=3`/`FAST_WHEEL=5`，非精确鼠标滚轮每格按 `3 * LINE_HEIGHT` 逻辑像素滚动（快速 20 格约 60 行）、Alt 5 倍加速，触控板精确滚动按 `scrollingDeltaY` 1:1 像素；`ScrollAccumulator` 改为 `push_px` 小数像素累积，修复慢速滚轮被取整吞掉无反应；`app.lx` 侧栏与编辑区消费同一逻辑像素步长，Shift+滚轮横向按每格 3 字符宽，横向触控/横向轮按主方向 1:1 滚动；`interaction_check` 覆盖换算/累积与亚行滚动回归。

- **滚轮平滑过渡（2026-12-28）**：`scroll.lx` 新增 `WheelGlide`（`WHEEL_GLIDE_MS=125ms`、`WHEEL_GLIDE_SPEED=3`），对齐 Winc 的起步稍快、停下缓出曲线；非精确鼠标滚轮在 `app.lx` 改为逐帧推进，同方向续接剩余距离，反向/换目标重新开始，触控板精确滚动保持即时 1:1；滚动期间按帧起点缩短等待，编辑区直接使用 f32 亚行增量；`interaction_check` 覆盖曲线、合并续接与反向清理。

- **选区交互修复（2026-12-28）**：点击末行以下空白编辑区命中钳制到末行并折叠选区；存在选区时隐藏当前行整行底色，只保留选中文字背景；编辑区 Cmd/Ctrl+C/X 将内部剪贴板写入系统剪贴板（`clipboard_write`），可粘贴到其他应用。

- **选区背景圆角（2026-12-28，参照 Winc）**：选区底色由 `TextSpan.background` 改为正文下方独立的圆角矩形底层（`view.lx` 新增 `SELECTION_RADIUS=4.0`、`selection_line_span`、`sel_span_covers` 与同滚动偏移的选区底层容器）；每行选区矩形按 Winc 规则决定四角半径——相邻行选区覆盖的角置 0（跨行选区整体只在首尾外露端圆角），其余角半径 4；行尾选中换行符延伸 `0.6 * cell` 宽。移除 `apply_selection_bg`/`select_frag`/`copy_bg`；`interaction_check::check_editor_mouse_drag_selection` 增加单行圆角与跨行覆盖直角像素断言。

- **编辑区选区底色对齐 Winc（2026-12-28）**：新增 `theme.lx::editor_selection_color(name, theme)`，暗色「暮紫」选区底色 `#3e4451`、亮色「晨雾」`#e5e5e6`（均不透明），高对比度沿用主题高对比黄色；`view.lx` 的选区圆角底层与 IME 预编辑选区改用该色，`Theme.selection` 仍保留给侧栏/面板选中行等 UI 强调态，避免选中行随选区变灰。`interaction_check` 增加主题色值与选区内部像素精确回归。

- **编辑区鼠标快速选择（2026-12-28，参照 Winc）**：`editor.lx` 新增 `next_click_count`（400ms 窗口、4px 容差，连击 1→2→3→1）、`select_word_at`/`extend_word_selection_to`、`select_line_at`/`extend_line_selection_to`，`document.lx` 新增对齐 Winc `word_at` 的 `word_bounds_at`（空白/标点/英文数字下划线/汉字/假名/谚文分类）；`view.lx` 新增 `editor_gutter_hit`；`app.lx` 在编辑区单击定位、双击选词、三击或点击行号栏选中整行（含行尾换行符），双击/三击/行号栏后继续拖动分别按词/整行扩展选区。
- **终端可见时编辑区整体下移修复（2026-12-28）**：用户反馈打开终端后编辑区顶部出现空白、代码越出主编辑岛。根因是 `lxui` 的 row 容器默认 cross 居中（`Style::row()`），`build_shell_with_chrome` 的内容行容器高 `ws_h - CHROME_H - git_res`，而右列高 `main_content_height`（已扣终端占位 206），右列被垂直居中下移 `(content_h - main_content_height)/2`。`lxui::dsl` 的 `style_attrs`/`container` 新增 `items_start` 属性，内容行容器加 `items_start="true"` 顶对齐；`interaction_check::check_terminal_island` 补首行文字带像素与两岛缝隙无文字像素断言（旧代码下失败）。

- **编辑区代码折叠与缩进对齐线（2026-12-28）**：`document.lx` 新增 `fold_ends`/`folded_starts` 与 `refresh_fold_ends`/`fold_end_for`/`is_folded`/`is_line_hidden`/`toggle_fold_line`/`line_indent_cols`：按行缩进栈配对折叠区间（同缩进的纯闭合行如 `}`/`};`/`},` 纳入上层折叠区间），折叠起始行集合在编辑重算时保留仍有效项。`view.lx` 新增可见行映射 `fold_visible_first_line`/`last_visible_line`/`fold_visible_row_offset`/`fold_line_at_visible_row`/`editor_visual_row`、`HitTarget::FoldToggle` 与 `fold_toggle_hit_at`：渲染跳过隐藏行但继续推进语法状态，gutter 行号右侧一列显示 `v`（未折叠）/`>`（已折叠），四位数行号前导空白从两列减为一列保证 `LINE_TEXT_OFFSET=54.6` 不溢出；`hit_test_in`/`editor_pos_at_in`/拖拽与内联 blame 命中按可见行映射，折叠行尾追加灰色 `  ...`。`editor.lx` 新增 `toggle_fold_line(line)`：切换折叠，光标落入隐藏区间时移回折叠起始行并清选区、保证可见。`app.lx` 鼠标按下命中 `FoldToggle(line)` 时聚焦编辑区并切换折叠。缩进对齐线在正文与选区底层之前按每个可见行（空行沿用上一非空行缩进）每 4 列绘制 1px 宽 `theme.foreground.alpha(0.14)` 竖线，随横纵滚动偏移。`interaction_check::check_code_folding_and_indent_guides` 覆盖折叠范围、隐藏/可见行映射、gutter 箭头命中、点击可见行映射到真实行、展开恢复、光标回退及对齐线像素；验证 `lx check packages/linc` 44 项通过、`interaction_check=ok`、`check-quick.sh linc` 全绿。
