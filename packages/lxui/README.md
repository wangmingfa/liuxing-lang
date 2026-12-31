# lxui

`lxui` 是用流星语言实现的 **UI 框架**（对齐上游 cpui 的交互模型）：提供值树组件模型、布局求解、跨帧输入与事件派发、绘制/位图/PNG、文本栈、主题、图标、无障碍语义层，以及 `ui` DSL 的标签绑定层。布局/绘制/组件核心保持纯 lx；统一应用运行时 `app_runtime.lx` 依赖 `lxpf` 为使用 `run_app` 的应用直接驱动窗口、事件循环与高 DPI 送帧。

## 控件 DSL 规则（强制）

**任何新增或对外暴露的 lxui UI 控件（凡构造/返回 `Widget`、或可作为组件放进界面树的）都必须同时支持 `ui` DSL 用法**，并与控件本体同一笔提交完成：

1. 在 `dsl.lx` 提供标签绑定的 snake_case 自由函数（`kebab-case` 标签自动映射），参数用 `~` 默认值，覆盖控件的常用配置，并提供 `style` 逃生舱；
2. 带子项的控件同时提供对应 kebab-case 子标签（如 `<segmented-slider-item>`），动态列表支持 `${vec}` 属性或子节点 spread；
3. 示例与回归必须覆盖 DSL 写法（如 `segmented_slider_demo`），同步更新 README 与设计稿的标签数量/说明；
4. 仅纯状态机/纯逻辑模块可例外；一旦模块附带 `Widget` 构造或返回 `Widget`，就必须补齐 DSL 标签。

## 架构分层

```text
ui`<column>...` —— packages/lxui/dsl.lx（标签 → 自由函数 → Widget）
        │
        ▼
Widget 值树（widget.lx / style.lx / theme.lx / id.lx）
        │
        ├─ transition.lx  `<transition>` 声明式属性/入场/退场过渡（解析 / 缓动 / 样式字段插值）
        ├─ motion.lx      布局前推进属性过渡与退场幽灵（按节点 id 维护 from/to/progress，接收上一帧 prev 根树）
        ├─ layout.lx      布局求解（flex / stack / grid / 浮层 / 滚动 / 缩放）
        ├─ dispatch.lx    命中测试、事件派发、焦点、快捷键、选区（配合 event.lx / response.lx）
        ├─ paint.lx       把布局树和样式画到 Bitmap（含文本、图标、图片、阴影、透明/裁剪）
        └─ damage.lx      逐帧变化面积统计与增量重绘判定
        │
        ▼
Bitmaps / PNG / 无障碍树 / 重绘结果 —— 由上层（如 lxpf 窗口、Linc）取走
```

平台事件循环与窗口呈现统一走 `app_runtime.lx`：使用 `run_app`/`run_app_window` 的应用由 lxui 直接经 `lxpf` 驱动窗口与事件循环；需要自定义 damage 帧缓存/渲染管线的应用（如 Linc）用 `run_app_window_custom(..., render_custom)`，由 `render_custom` 返回完整 `Bitmap` 跳过默认 `build_view` 管线；仍自建循环的旧应用可继续通过 `lxpf` 读事件并调用 `lxui` 的布局/绘制，但 `lx dev` 下无法保留内存状态。

## 模块一览

| 分组 | 模块 | 说明 |
| --- | --- | --- |
| 渲染核心 | `geom.lx`、`color.lx`、`bitmap.lx`、`path.lx`、`raster.lx`、`png.lx`、`bmp.lx`、`gif.lx`、`jpeg.lx`、`webp.lx`、`svg.lx`、`pdf.lx`、`office.lx` | 点/矩形、直线 alpha 颜色、预乘 RGBA8 位图、路径、抗锯齿光栅、PNG 编解码（含滤波/压缩/调色板/低位深/16 位等）、BMP/GIF/JPEG/WebP 图片解码（未压缩 BMP 8/24/32 位；GIF87a/89a 调色板/透明/隔行/LZW/多帧静态合成；JPEG Baseline SOF0 灰度/YCbCr 与常见采样；WebP VP8L 无损、VP8/VP8X 尺寸解析与全 VP8L 动画逐帧合成，有损 VP8 像素由预览层经平台 ImageIO 解码）、安全 SVG 子集栅格化（含 `<use>/<text>/clipPath/mask` 与图层滤镜）、PDF 矢量页栅格化（含嵌入图像 XObject、`W`/`W*` 裁剪路径、Type3 与 TrueType（FontFile2 简单/复合字形、Type0/CIDFontType2，含 /W 宽度与 /CIDToGIDMap 流）嵌入字形轮廓、ExtGState 软蒙版）、Office OOXML（docx/pptx/xlsx）与 ODF（odt/ods/odp）多页分页、注册字形与嵌入图片版式栅格化 |
| 框架骨架 | `style.lx`、`theme.lx`、`id.lx`、`widget.lx`、`layout.lx` | `Style` 链式配置、亮/暗主题与运行时主题、稳定 `Id`、`Widget`/`Content`/`TextSpan` 值树、flex/stack/grid/浮层/滚动布局 |
| 交互 | `event.lx`、`response.lx`、`dispatch.lx`、`selection.lx`、`sort.lx` | 事件与跨帧 `InputState`、`Response` 结果、命中测试/派发/键盘与快捷键/焦点/选区/表格排序 |
| 默认滚动条 | `scrollbar.lx` | Linc 同款细胶囊滚动条（默认绘制配置，与 `scrollbars.lx` 显隐状态机分工）：`SCROLLBAR_WIDTH=6`/`SCROLLBAR_HOVER_WIDTH=8`/`SCROLLBAR_RIGHT=2`/`SCROLLBAR_INSET=4`/`SCROLLBAR_MIN_THUMB=12`/`SCROLLBAR_HOVER_MIX=0.6`；`ScrollbarGeometry` 与 `scrollbar_geom_vertical/horizontal` 按内容/视口/偏移算滑块长度与位置且始终夹在轨道内；`scrollbar_hit_vertical/horizontal`、`scrollbar_thumb_hover_vertical/horizontal`、`scrollbar_grab_vertical/horizontal`、`scrollbar_offset_vertical/horizontal` 提供轨道/滑块命中、抓取与拖拽反算；`scrollbar_thumb_color(theme, hot)` 常态 `border_strong`、悬停/拖拽按 0.6 混合 `muted_foreground` 提亮；`paint.lx::paint_scroll_overlay` 默认按此绘制（只画圆角胶囊、不画轨道；`Widget.scroll_extent` 显式内容尺寸，`Widget.scrollbar_hot` 控制加宽提亮）；内置交互状态机 `ScrollbarInteraction`/`ScrollbarStep`（`scrollbar_interaction_new/hover/press/drag/release/track_hit/active`，`#[derive(Hot)]` 可随业务状态快照），`dispatch.lx` 对 `Content::Scroll` 默认接入：滚动条轨道命中优先于下方子项、悬停/按下/拖拽/松开更新偏移并回写 `Widget.scroll_x/scroll_y` 与 `scrollbar_hot`，按节点 id 在 `InputState.scrollbar_memos` 持久化（兼容每帧重建值树、树持续复用及应用主动改偏移），滚动条点击不触发下方行/容器 `on_click`（回归示例 `scrollbar_interaction`） |
| 绘制与资源 | `paint.lx`、`damage.lx`、`icons.lx`、`font.lx`、`raster.lx` | 控件绘制与文本/图片/图标/阴影/选区、变化面积、图标几何表、文本测量与字形缓存；`Widget::on_paint` 自绘回调队列（`PaintCmd`/`painter_fill_rect`/`painter_draw_text`/`painter_draw_text_styled`/`painter_draw_line`，按节点 rect/scale 回放；样式文本支持 `weight`/`italic`/`mono` 与额外 `spacing`） |
| 文本栈 | `text.lx`、`bidi.lx`、`linebreak.lx`、`shaping.lx`、`textlayout.lx` | 字素簇、UAX #9 双向重排、UAX #14 断行、HarfBuzz 可选 shaping、折行/对齐排版 |
| 无障碍与国际化 | `accessibility.lx`、`i18n.lx` | 无障碍语义树导出、CLDR 复数子集与消息表插值 |
| 控件状态机 | `submenu.lx`、`popups.lx`、`combobox.lx`、`calendar.lx`、`tree.lx`、`pagination.lx`、`accordion.lx`、`choice_group.lx`、`resizable.lx`、`steps.lx`、`breadcrumb.lx`、`skeleton.lx`、`drawer.lx`、`file_dialog.lx`、`floating_panel.lx`、`avatar.lx`、`description_list.lx`、`sheet.lx`、`dropdown_menu.lx`、`select.lx`、`stick_to_end.lx`、`modal_focus.lx`、`number_input.lx`、`color_picker.lx`、`table_selection.lx`、`focus_return.lx`、`scrollbars.lx`、`caret.lx`、`local_state.lx`、`requests.lx`、`nesting.lx`、`values.lx`、`design.lx`、`locale.lx`、`variants.lx`、`actions.lx`、`custom_widgets.lx`、`controls.lx`、`widgets.lx`、`frame_flow.lx`、`window_flow.lx`、`interaction.lx`、`api.lx`、`partial_parallel.lx`、`control_route.lx` | 语义状态层（子菜单/提示/组合框/日历/树/分页/手风琴/选择组/可调整分栏/步骤条/面包屑/骨架屏/抽屉/文件对话框）与控件级路由：`route_controls` 把跨帧状态接入 `dispatch` 并回写 `Widget` 视图字段，`paint_widget` 末尾绘制候选/子菜单/提示覆盖层（对照 cpui 集成测试） |
| 代码编辑器 | `code_editor.lx`、`code_editor_interaction.lx` | 受控代码编辑器控件（阶段 1+2+3，已接入 Linc 编辑区绘制层）：`CodeEditorMetrics`（字号/行高/缩放/额外字距/等宽口径/tab 宽）、`CodeSelection`/`CodeLineSpan`/`CodeSelectionCorners`、`CodeEditorHitKind`/`CodeEditorHit` 公共度量和几何函数；`code_editor(props)` 组合式构建可见行视图（gutter 行号/诊断/折叠/action 槽与 hover 胶囊、当前行、引导线、整段选区与跨行圆角、高亮、rich-spans 文本、IME preedit、可配置 `caret_w`/`caret_h`/`caret_x_override` 固定节点），配套 `CodeEditorProps`/`CodeLineView`/`CodeGutterRow`/`CodeEditorColors`/`CodeEditorHighlight`/`CodeEditorGuide`、`code_editor_hit_test`/`code_editor_gutter_hit`/`code_editor_caret_rect`/`code_editor_gutter_width`/`code_editor_gutter_slots`/`code_editor_gutter_slots_for`/`code_editor_colors_theme`。Linc `view/editor.lx` 只负责 token/折叠/插件/查找 props 适配，gutter/fold/action 命中与绘制共用 `code_editor_gutter_slots`/`code_editor_gutter_slots_for`；阶段 4 新增 `<code-editor>` DSL 标签（`props` 直传或空白默认实例，`w`/`h` 覆盖逻辑尺寸，`style` 逃生舱）；阶段 5 为 `code_editor` 增加可选内建纵/横向滚动条（`content_width`/`show_scrollbar_v`/`show_scrollbar_h`/`scrollbar_v_hot`/`scrollbar_h_hot`、`code_editor_scrollbars`/`code_editor_scrollbar_at`，复用 `lxui::scrollbar` 几何，默认关闭），并让 `CodeEditorInteraction` 接入滚动条悬停/拖拽/轨道跳转（`hover`/`press`/`drag_to`/`release`）；以及轻量有状态封装 `CodeEditorInteraction`（文本行/选区光标/焦点拖拽/滚动偏移、`press`/`drag_to`/`release`/`drag_autoscroll`/`drag_autoscroll_active`/`insert_text`/`enter`/`backspace`/`delete_forward`/方向键/`scroll_by`/`ensure_caret_visible`/`build_props`/`code_editor_interaction_widget`，命中复用 `code_editor_hit_test`，仅面向简单宿主，不接管 Linc 的 Vim/keymap/折叠/LSP/IME）；Linc 仍由宿主持有滚动状态与滚动条（内建滚动条默认关闭）；gallery 示例代码块已接入内建滚动条（最大高度 420，超出滚动），并在宿主 tick 中驱动 `drag_autoscroll`：拖选指针拖出/靠近代码块上下边缘时按 960 px/s 比例速度自动滚动并同步扩展选区，松开即停。`CodeEditorProps.scroll_y` 与 `rows[].visible_row` 遵循可见窗口相对口径，绝对纵向滚动量用 `scrollbar_scroll_y` 供滚动条滑块定位；`CodeEditorInteraction.build_props` 自动维护该口径。示例 `examples/code_editor_metrics_demo/`、`examples/code_editor_demo/`、`examples/code_editor_interaction_demo/`（选区均匀/圆角/行高居中、命中、滚动、IME、节点稳定、caret 覆盖、action hover、scale 1/1.25/1.5/2、交互状态机、内建滚动条拖拽/悬停与 DSL 像素一致回归） |
| 表单控件 | `form_control.lx` | 配置化输入框与选择器视觉控件（保留原有可编辑 `text-input`/`select` 的 dispatch 行为）：`InputConfig`（宽高/圆角/边框宽度/内边距/间距/字号/图标尺寸与常规/悬停/聚焦底色、边框、文字、占位符、图标颜色）与 `input_config_theme(theme)`、`input_box(config, text, placeholder, icon, hovered, focused)`；`SelectConfig`（字段与下拉菜单的尺寸/对齐/状态底色/边框/文字/箭头/禁用态配色及菜单内边距/选项行高/悬停/选中/尾注颜色字号）与 `select_config_theme(theme)`、`select_field(config, label, placeholder, hovered, open, focused, dimmed)`、`select_menu_width/select_menu_height`、`select_menu(config, labels, selected, hover, trailing)`；`input_box` 的占位符/输入值文本行盒高度取字号，使可见字形与前置图标垂直居中；纯函数视觉控件，状态与几何由调用方传入；同时提供 `<input-box>`/`<select-field>`/`<select-menu>` DSL 标签（`config` 缺省走暗色主题默认配置，支持 `style` 逃生舱）；Linc 设置面板搜索框、字体/方案选择框与下拉菜单直接引用（示例：`packages/lxui/examples/form_control_demo/`） |
| DSL | `dsl.lx` | `ui` 模板标签到 lxui 构造函数的绑定（96 个标签，含 `<rich-spans>/<span>`、`<boxed>`、`<hud>`、`<transition>`、`<segmented-slider>/<segmented-slider-item>`、`<input-box>/<select-field>/<select-menu>` 与 `<code-editor>`；通用样式/控件属性 + 全部标签支持 `style` 逃生舱 + `single` 解包；`<image>` 支持 `fit`/`sampling`；`<canvas on_paint=...>` 自绘） |
| 工具 | `log.lx` | 默认运行日志：非 release 默认开启、`LXUI_LOG` 开关、宿主注入 sink（`set_log_sink`）、`log`/`log_slow` |
| 退出 | `quit.lx` | 退出状态机：`is_quit_shortcut`（macOS Cmd+Q、Windows/Linux Alt+F4）、`QuitState`（默认允许退出、`set_handler` 回调拦截、`set_intercept` 挂起 + `confirm`/`cancel`、`set_on_quit` 退出前自定义动作、请求/取消计数） |
| 窗口装饰 | `window_chrome.lx` | 纯 lx 的窗口标题栏交通灯布局 API：`TrafficLightLayout`（默认 `x=7`/`y=6`/`spacing=20`，14×16 外框，中心 y=14）、`center_traffic_lights(center_y)`（按顶栏中心垂直居中，如 36 高顶栏 `center_y=18` → `y=10`）/`center_traffic_lights_at(x, center_y, spacing)`、`set_traffic_light_layout`（记录布局并调宿主 applier，未注入返回 -1）/`set_default_traffic_light_layout`、`set_traffic_light_applier(fn(f32,f32,f32):i32)`/`clear_traffic_light_applier`/`has_traffic_light_applier`、几何查询 `traffic_light_left`/`traffic_light_center_x`/`traffic_light_center_y`/`traffic_light_aligned`；与 `log.lx` 同款宿主注入模式，不依赖 lxpf |
| 资源句柄 | `resource.lx` | `ResourceHandle`（内含派生 `Hot` 的 `ResourceId`、`resource_none/is_none/handle_id/register/lookup/release`）把 PTY/LSP/插件/SFTP 等外部资源登记到宿主资源表（热模式下由 `lx-dev-host` 全局表跨模块持有，普通模式回退 C 静态局部表）；`request_window_drag`/`request_ime_cancel` 普通模式排队由 `run_window_loop` 消费、热模式直调宿主 `window_begin_drag`/`ime_cancel` 回调 |
| 应用运行时 | `app_runtime.lx`、`ffi/hot_abi.c` | 统一应用运行时与 HotApp ABI v1：`pub trait App` / `run_app<S: HotState>(state, build)` 注册根状态与每帧视图构建（`#[derive(Hot)]` 自动快照/恢复），普通运行由 lxui 经 lxpf 创建窗口并驱动事件循环；需要原生输入/动画/服务回调的应用用 `run_app_window(state, build, on_event, on_tick, WindowConfig)`（`HostEvent`/`EventOutcome`/`TickResult`，tick 可主动 `quit`）；`app_runtime_frame*` 跑构建→派发→稳定重建→绘制管线并支持逻辑尺寸/高 DPI `scale`。内置导出 `lx_hot_abi_version/init/event/frame/save_state/free_snapshot/restore_state/retire`，供 `lx-dev-host` 加载热模块；根快照包含应用根状态 `S` 与框架持久状态（`ThemeRuntime`、逻辑尺寸/缩放、`InputState` 稳定子集、`HudState` 与 HUD 开关、`TransitionState` 过渡轨道）；运行时每帧自动 `apply_transitions` 推进声明式过渡（上一帧值树不持久化），坏快照拒绝且保留旧状态；`set_hud_enabled(true)` 可在右上角自动叠加不挤压布局的 FPS HUD 浮层；`lxui` 依赖自动携带 `ffi/hot_abi.c` 与 lxpf 平台层；使用 `run_app`/`run_app_window` 的应用直接 `lx dev` 自动进入热模块模式（macOS 下由 `lx-dev-host` 真实窗口宿主托管并保留窗口状态）；热 ABI 的 `lx_hot_event` 覆盖指针/滚轮/键盘文本/焦点/菜单/IME 并调用应用 `on_host_event`，`lx_hot_frame` 每帧驱动 `on_tick`；`run_app_window(WindowConfig)` 的标题/尺寸/位置经 `lx_hot_window_*` 可选导出供 `lx dev` 窗口宿主建窗；`run_app_window_custom(state, build, on_event, on_tick, render_custom, cfg)` 为自定义渲染管线应用提供 `App::render_custom(width, height, scale, now_ms, theme, hud, hud_enabled): Bitmap?` 钩子（返回 `Some` 时跳过默认 `build_view`，普通模式循环退出返回 `true`、热 boot 只注册返回 `false`），`run_window_loop` 改为先渲染本轮 tick 所需帧再 `wait_event`；热模式拖拽/滚轮事件带指针坐标与 `MOUSE_DRAG`（action 4）；`bitmap.lx` 新增 `bitmap_crop_rgba` 并把 `bitmap_clone` 改走 C `lxui_copy_bytes` 快速复制；`hot_abi.c` 新增宿主 ops 绑定/资源表桥接/drag-ime 回调 |
| HUD | `hud.lx` | 实时 FPS 统计与悬浮显示：`HudState`（`hud_state_new`/`hud_state_with(window_ms, min_frame_ms)`/`hud_reset`/`hud_tick(now_ms)`/`hud_tick_now`/`hud_fps`/`hud_frame_count`/`hud_label`/`hud_measured`，固定窗口默认 500ms、最小帧间隔默认 12ms，窗口满时刷新整数 FPS 文本并返回是否变化供宿主按需重绘）；`hud_embed`/`hud_embed_state` 生成流式胶囊可内嵌任意容器作为普通子节点排布；`hud_overlay`/`hud_overlay_state`/`hud_overlay_top_right` 生成绝对定位 + `ignores_pointer` 胶囊（`HUD_HEIGHT=22`/`HUD_PAD_X=8`/`HUD_RADIUS=6`/`HUD_FONT_SIZE=11`/`HUD_DEFAULT_RIGHT=8`/`HUD_DEFAULT_TOP=7`），放进 stack/overlay 容器即悬浮在角落、不挤压其他区域且点击穿透；`hud_style` 随主题适配（半透明底色 + 细边框 + 等宽文本）；纯 lx 不依赖平台层；同时提供 `<hud>` DSL 标签（`text` 属性或纯文本子节点给出显示文本，`overlay` 布尔属性切换悬浮，`right`/`top` 默认 8/7，`theme` 缺省暗色，其余通用样式属性与 `style` 逃生舱生效） |
| 滑块控件 | `segmented_slider.lx` | 分段滑块切换控件：一组等宽图标/文字项共用一个胶囊轨道，选中项滑块（thumb）通过声明式 `left` 过渡左右滑动（默认 200ms ease-out，支持中途反向打断），悬停未选中项只高亮不移动滑块；纯函数构建 Widget（选中项/悬停项/项列表/几何/配色/稳定 key 均由调用方传入），提供 `SegmentedSliderItem`/`SegmentedSliderGeom`/`SegmentedSliderColors`、`segmented_slider_geom_new`/`segmented_slider_colors_theme`、几何与命中辅助 `segmented_slider_item_left`/`segmented_slider_width`/`segmented_slider_height`/`segmented_slider_hit` 以及 `segmented_slider(...)` 构造函数；同时提供 `<segmented-slider>` 与 `<segmented-slider-item>` DSL 标签（支持子标签/`items="${vec}"` 动态项、几何/配色/定位属性与 `style` 逃生舱，纯文本子项兜底 `label`）；Linc 左上“文件 / Git”切换即使用 `<segmented-slider>` 编写（示例：`packages/lxui/examples/segmented_slider_demo/`） |
| 过渡 | `transition.lx`、`motion.lx` | 声明式属性与入场/退场过渡：`TransitionState`（`transition_state_new`/`transition_is_active`/`transition_track_count`）、`apply_transitions(state, prev, root, now_ms, motion) -> bool` 在**布局前**推进 `<transition>` 节点的属性/入场/退场补间并改写值树样式（`prev` 为上一帧根值树，帧末宿主把当前 `root` 移交给下一帧 `prev`；返回是否在途供宿主续帧）；`transition_parse(prop, duration, easing, enter, exit, enter_duration, exit_duration, appear)`/`transition_edge_parse(attr=value)`/`transition_edge_apply`/`transition_duration_parse`/`transition_easing_parse`/`transition_easing_apply` 解析与缓动（linear / ease-in / ease-out / ease-in-out，默认 ease-out、默认 180ms）；可动画属性 `width`/`height`（仅固定像素间插值）/`p`/`pl`/`pr`/`gap`/`left`/`top`/`right`/`offset_x`/`offset_y`/`rounded`/`opacity`/`bg`（颜色插值）/`scale`/`translate_x`/`translate_y` 或 `all`/`none`；终态驱动、首帧直落终态（`appear=true` 首帧也播入场）、目标变化从当前显示值补间（支持中途反向打断）、未列入白名单的属性即时生效、节点移除自动清理轨道、`key` 固定稳定 Id；`enter`/`exit` 覆盖值（`属性=值`，如 `opacity=0 translate_y=8 bg=#00000000`，`bg` 接受 `#RGB`/`#RRGGBB`/`#RRGGBBAA`）与 `enter_duration`/`exit_duration`（缺省回落 `duration`）、`appear`（首帧入场）；退场节点由 `prev` 整棵子树摘出插回当前树原位成为 `Widget.ghost` 幽灵（参与布局/绘制，交互按禁用、命中测试跳过、焦点清除、无障碍隐藏），退场结束移除；退场中途重入从幽灵当前显示值继续补间，入场中途消失从当前显示值转退场，父子同带退场只外层出幽灵；`motion=false` 或时长为 0 入场/属性立即到位、退场直接移除不留幽灵；未声明过渡的节点零开销；`run_stable`/`run_stable_themed` 未内置推进，宿主按 build → `apply_transitions` → layout → dispatch → 绘制顺序调用并交接 `prev`；`<transition>` DSL 标签（`prop`/`duration`/`easing`/`enter`/`exit`/`enter_duration`/`exit_duration`/`appear`/`key`）不产生额外布局节点（多子节点包默认竖排容器） |
| 测试工具 | `frame/`、`tools/` | 帧断言/快照辅助与对拍脚本 |
| 示例 | `examples/` | `hello`、`dsl`、`gallery`、`catalog`、`paint_demo`、`png_demo`、`svg_demo`、`webp_demo`、`pdf_demo`、`office_demo`、`stage8_*`（含 `stage8_window_chrome`）、`hud_demo`、`transition_demo`、`icon_text_demo`、`segmented_slider_demo`、`form_control_demo`、`task_demo`、`scrollbar_interaction`、`button_states_demo`（Naive UI 风格按钮语义/强调/外观/尺寸/状态回归）、`code_editor_metrics_demo`（代码编辑器度量与选区几何回归）、`code_editor_demo`（代码编辑器控件选区/命中/IME/缩放回归）、`code_editor_interaction_demo`（代码编辑器交互状态机与 `<code-editor>` DSL 回归）、`gallery_demo`（Naive 风格组件画廊；`BuildCtx.scale` 换算滚动偏移、Linc 同款细胶囊默认滚动条（悬停加宽提亮、可拖拽、滑块始终留在轨道内）、macOS 交通灯安全区、示例代码块显示语言 `LX` 并带 LX 语法高亮（本地 `lx_syntax.lx` 词法着色；`ui`/`xml` 前缀模板串按 DSL 着色：标签青、属性黄、属性值/正文绿、`${}` 插值边界紫，插值表达式按 LX 代码着色并支持嵌套花括号）与一键复制按钮）等 40 余个可运行示例 |

说明：`shaping.lx` 只做 FFI 声明与纯 lx 便利层，HarfBuzz 的 `[[ffi]]` 链接由调用方提供；lxui 自身保持纯 lx。平台字体光栅结果可以通过 `paint.lx` 的字形注册接口接入。

## 快速开始

在仓库根目录（先按需 `source env.sh`）：

```sh
# 最小布局示例
./target/debug/lx run packages/lxui/examples/hello/main.lx

# ui DSL 声明式界面示例
./target/debug/lx run packages/lxui/examples/dsl/main.lx

# 绘制 / PNG / 主题 / 图标 / 阶段 8 测试移植等示例
./target/debug/lx run packages/lxui/examples/paint_demo/main.lx
./target/debug/lx run packages/lxui/examples/gallery/main.lx

# HUD 实时 FPS 组件（内嵌容器 / 右上角悬浮）示例
./target/debug/lx run packages/lxui/examples/hud_demo/main.lx

# 声明式属性过渡（<transition> 标签 + apply_transitions）示例
./target/debug/lx run packages/lxui/examples/transition_demo/main.lx

# 分段滑块控件（左右切换滑动动画）示例
./target/debug/lx run packages/lxui/examples/segmented_slider_demo/main.lx

# 配置化表单控件（input-box / select-field / select-menu）示例
./target/debug/lx run packages/lxui/examples/form_control_demo/main.lx

# 组件画廊（Naive 风格：左侧分类菜单 + 右侧预览与示例代码，覆盖全部 95 个 DSL 控件；示例代码支持一键复制）
./target/debug/lx run packages/lxui/examples/gallery_demo/main.lx

# lxui 回归
cargo test -p lx --test lxui
```

### 声明式属性过渡（`<transition>`）

`<transition>` 包裹标签给唯一子节点声明属性与入场/退场过渡：终态仍写在内层标签属性上，目标值变化时按 `duration`（毫秒，缺省 180，可写 `180ms`/`0.18s`）与 `easing`（`linear`/`ease-in`/`ease-out`/`ease-in-out`，缺省 `ease-out`）从当前显示值补间到新目标。`prop` 为逗号/空白分隔的白名单（`all` 全部，`none`/缺省无过渡），`key` 可固定子节点稳定 Id。`enter` / `exit` 声明节点出现/消失时的覆盖样式（`属性=值`，空白或逗号分隔，如 `opacity=0 translate_y=8 bg=#00000000`；属性名同 `prop` 白名单，`bg`/`background` 接受 `#RGB`/`#RRGGBB`/`#RRGGBBAA`），`enter_duration` / `exit_duration` 单独指定入场/退场时长（缺省回落 `duration`），`appear` 为 true 时状态首帧也播放入场（缺省 false：首帧直落终态）。该标签不产生额外布局节点（多子节点包默认竖排容器，推荐只包一个）。

```lx
use lxui::dsl::column
use lxui::dsl::container
use lxui::dsl::single
use lxui::dsl::transition
use lxui::widget::Widget

fn collapsing_panel(show_sidebar: bool): Widget {
    let w = if show_sidebar { 200.0f32 } else { 0.0f32 }
    return single(ui`<column w="400" h="100">
  <transition prop="width" duration="180ms" easing="ease-in-out" enter="opacity=0" exit="opacity=0 height=0">
    <container w="${w}" h="40"/>
  </transition>
</column>`)
}
```

宿主每帧按 **build → `apply_transitions(state, prev, root, now_ms, motion)` → layout → dispatch → 绘制** 顺序调用，并在帧末把当前根树交接给下一帧的 `prev`（`prev = root`）。`prev` 是上一帧根值树：退场时从这里把消失节点的整棵子树零拷贝移入当前树的原父节点原下标处成为幽灵（`Widget.ghost`），继续参与布局与绘制（高度/间距平滑收缩、兄弟随布局重排），交互按禁用处理（命中测试跳过、焦点清除、无障碍隐藏），退场结束移除。`apply_transitions` 返回 `true` 表示仍有在途动画（含退场幽灵），宿主据此继续请求下一帧（如置 `InputState.repaint = true` 或自己的 `render_needed`）；同一逻辑帧只应调用一次（会从 `prev` 摘除退场子树）。`motion=false`（主题关闭动效）或时长为 0 时，入场/属性变化立即到位、退场直接移除不留幽灵；状态首帧直接落终态不播入场（`appear=true` 除外）；目标值变化从中途当前显示值补间，支持中途反向打断；退场中途重入从幽灵当前显示值继续补间，入场中途消失从当前显示值转退场；父子同时带退场时只最外层出幽灵。未列入 `prop` 的属性变化立即生效且不触发过渡；未挂 `transition` 的节点零开销。

- **v1 边界**：不做 `delay` 与同一节点按属性分别配置时长/缓动（不同时长可嵌套多个 `<transition>`）；退场幽灵依赖宿主按约定交接 `prev`（不交接时退场退化为直接移除）；只有「父节点仍在当前树」的消失节点才出幽灵（整棵父节点消失则子树一并移除）；幽灵参与布局/绘制但交互按禁用、命中测试跳过、无障碍隐藏；`width`/`height` 只在两端都是固定像素（`w="..."`/`h="..."`）时插值，遇到 `w_fill`/`h_fill`/百分比直接到位；`left`/`top`/`right` 仅两端都显式设置时插值；`opacity`/`scale`/`translate_x`/`translate_y` 作为 `prop` 属性或 `enter`/`exit` 覆盖时，目标值仍需经 `style` 逃生舱设置（DSL 通用属性暂未暴露）；本版不自动接入 `dispatch` 的帧循环，使用 `run_stable*` 的宿主需自行在布局前调用并交接 `prev`。
- **参考**：`packages/lxui/examples/transition_demo/main.lx`（解析与默认值、宽/高/背景色/opacity/scale/translate/gap/offset/rounded/padding/inset 插值、中途打断、白名单过滤、像素渲染、motion 关闭、时长 0、轨道清理与 key 稳定身份、`enter`/`exit`/`appear`、退场幽灵参与布局与兄弟重排、中途重入、入场中消失、父子同退、幽灵不接收交互）；回归 `crates/lx/tests/lxui.rs::transition_demo_covers_dsl_implicit_animation`。

### 非阻塞后台任务标准（`async_job.lx`）

**标准：UI 线程不做耗时操作。** `lxui` 应用事件循环里禁止阻塞等待子进程、遍历大目录、同步网络请求或休眠；耗时工作一律提交给 `AsyncJobs`，由事件循环每帧非阻塞推进，完成后在 UI 线程应用结果（方案 A：非阻塞子进程轮询，不需要线程共享状态）。

- **平台解耦后端**：宿主启动时将五个**必须立即返回**的钩子注入 `set_process_backend(spawn_fn, read_fn, alive_fn, close_fn, terminate_fn)`（Linc 由 `packages/linc/async_proc.lx` 基于 `lxpf::process` 注入；`read` 用 `proc_read(timeout=0)`，`alive` 用 `proc_is_alive`，`close` 取 `proc_exit_code` 后 `proc_close`，取消走 `proc_terminate`）；`has_process_backend`/`clear_process_backend` 供宿主查询与清理。未注入后端时 `submit` 立即返回 `false`。
- **任务模型与约定**：每类后台工作分配稳定 `slot`（同槽位同时只保留最新任务，新提交自动取消旧任务）；每次逻辑请求递增 `generation`，完成事件 `AsyncJobDone { slot, generation, state, output, error, exit_code }` 带回提交代次，UI 只在 `generation` 等于当前期望值时应用结果、丢弃过期结果；同槽位被覆盖或显式取消的任务不产生完成事件；`output` 按字节累积，`async_job_text(&done)` 在完成时统一 UTF-8 解码，避免分块切断多字节字符。
- **API**：`new_async_jobs()`、`async_jobs_submit(jobs, slot, generation, command): bool`、`async_jobs_poll(jobs): Vec<AsyncJobDone>`（每帧调用；单任务每次最多 `ASYNC_JOB_READS_PER_POLL=16` 次非阻塞读，累计输出上限 `ASYNC_JOB_OUTPUT_LIMIT=8MB`，超限终止并标记失败；每个任务只完成一次）、`async_jobs_cancel_slot`、`async_jobs_cancel_all`、`async_jobs_running_count`、`async_jobs_slot_running`；状态常量 `ASYNC_JOB_RUNNING=0`/`ASYNC_JOB_DONE=1`/`ASYNC_JOB_FAILED=2`。取消/清理遵循 `cancel_slot`/`cancel_all` 不产生完成事件。
- **宿主接入范式**：启动注册后端；交互动作只提交任务并置 loading（立即返回）；事件循环每轮调用 `poll_async_jobs` 并按当前 generation 应用结果、有变化则置 `render_needed`；有在途任务时缩短等待间隔（Linc 上限 8ms）；退出时取消全部任务。禁止在动作/绘制回调里同步等待结果。
- **示例与回归**：`packages/lxui/examples/async_job_demo/` 用假后端覆盖分块中文 UTF-8、多帧存活、同槽覆盖取消、显式取消、非零退出码、`cancel_all`、无后端/spawn 失败，输出 `async_job_demo=ok`；由 `crates/lx/tests/lxui.rs::async_job_demo_covers_nonblocking_standard` 回归。Linc Git 日志面板与提交详情接入见 Winc 复刻设计稿 §58。

### 通用耗时任务 API（`task.lx`）

在 `async_job.lx` 的非阻塞子进程标准之上，`lxui::task` 提供**后台执行 + UI 线程回调**的统一入口，业务侧不需要自己维护 slot/generation/轮询状态机。

- **调用方式**：在业务动作里 `let h = spawn_blocking { ... }` 提交后台工作（返回 `TaskHandle<T>`），再 `watch(&mut tasks, h, Some("key"), timeout_ms, on_done)` 登记；每帧在 UI 线程 `tasks.poll(&mut state, now_ms)`，返回本帧处理的回调数，`>0` 时可请求重绘。回调签名固定为 `fn mut(&mut C, TaskOutcome<T>)`（`Ok(v)`/`Failed(msg)`/`Cancelled`/`TimedOut`），只由 `poll` 在 UI 线程调用一次。队列可用 `new_ui_tasks()` 局部创建，也可用 `new_ui_tasks_empty<C>()` 初始化全局/静态持有：`let mut g_tasks: UiTasks<App> = new_ui_tasks_empty()`（无参泛型需通过左侧类型标注或返回值期望类型推断 `C`；不要用 `Option<UiTasks<C>>` 全局再 `match` 出来用，`match` 会复制载荷导致 `poll` 改不到队列本身）。
- **覆盖 / 取消 / 超时 / 状态查询**：同一 `key` 重复 `watch` 会标记旧任务取消且不再回调（最新覆盖语义）；`tasks.cancel(id)` 取消指定任务，`tasks.cancel_key(key)` 按 key 取消一组任务，`tasks.cancel_all()` 在窗口关闭时清空；`timeout_ms > 0` 从首次 `poll` 起计时，到点回调 `TimedOut`；`tasks.is_pending(id)` / `tasks.slot_pending(key)` 可用于界面 loading，`active_count()` 用于判断是否仍有未取消的在途任务，`entry_count()` 用于诊断。`TASK_POLL_BUDGET=32` 限制单帧最多派发事件数。
- **子进程任务**：`spawn_process_task(&mut tasks, command, key, timeout_ms, on_done)` 复用同一套 watch/取消/超时/loading 语义，内部走 `AsyncJobs` 平台非阻塞后端；回调结果 `TaskOutcome<ProcessOutput>`，`ProcessOutput { code, stdout, stderr }`（当前 `stdout` 含合并输出，`stderr` 预留给后续分流）。由于 lx 内置 `spawn_process` 名称占用，API 命名为 `spawn_process_task`。
- **运行时约定**：`watch` 在登记时对句柄做 `retain_watch` + `detach` 并通过闭包观察引用保活，完成/取消/超时后 `release_watch`；底层 `TaskHandle` 新增非阻塞方法 `is_finished`/`has_failed`/`was_cancelled`/`failure_message`/`try_take`，只有 `done && owner_released && watch_refs == 0` 时才释放句柄，避免 UI 线程等待后台线程。禁止在 UI 回调里 `.await` 任务句柄或直接丢弃未完成句柄。
- **持有方式与边界**：`UiTasks<C>` 可作为入口局部值，也可通过 `new_ui_tasks_empty<C>()` 放进全局变量（编译器支持全局与局部持有跨包泛型结构体，并支持按期望返回类型反推无参泛型）；仍不支持作为普通结构体字段或普通顶层函数参数。全局队列是单所有者的：若有多个 `C` 实例/测试会在同一进程共享进程全局，创建新实例时应 `cancel_all()` 隔离旧任务——Linc 的 `Editor::new` 即按此约定清理全局 `g_linc_tasks`。回调必须通过 `&mut C` 改状态，不要在闭包里捕获 UI 对象；`spawn_blocking` 需在业务调用点直接写出，不能包进接受 `fn():T` 的包装函数（会绕过闭包 share 检查）。
- **示例与回归**：`packages/lxui/examples/task_demo/` 覆盖基础后台计算、同 key 最新覆盖、显式取消、协作超时、后台 panic 失败、假后端子进程成功与缺后端失败，以及全局 `UiTasks<Demo>` + `new_ui_tasks_empty` 的 watch/poll/`cancel_key`/`active_count`；`crates/lx/src/codegen.rs::tests::task_handle_nonblocking_helpers_generated` 校验运行时协议。

### 默认日志

`lxui` 自带轻量运行日志（`log.lx`），默认在**非 release 模式**下开启，便于观察启动/首帧卡在哪一步：

- **开关**：`LXUI_LOG=0|off|false|no` 关闭，`LXUI_LOG=1|on|true|yes` 强制开启；未设置时默认开启，但 `LX_RELEASE=1` 或 `LX_PROFILE=release` 时默认关闭（release 下需要 `LXUI_LOG=1` 才输出）。
- **输出**：每行带 `[lxui] ` 前缀，由宿主通过 `lxui::log::set_log_sink(sink)` 注入（例如 linc 注入 `lxpf::log::log_stderr` 写 stderr）；未注入 sink 时为空操作，不影响只做布局/渲染的库调用方。
- **打点**：`damage.lx::render_frame` 首帧开始/绘制完成/首帧完成，以及耗时 ≥ 100ms 的慢帧；`layout.lx::layout_widget_themed` 耗时 ≥ 100ms 的慢布局。业务侧可用 `lxui::log::log(msg)` 追加自己的里程碑，`log_slow(tag, start_ms, threshold_ms, detail)` 只在超阈值时输出。
- **慢绘制明细**：`paint.lx::paint_widget` 在单帧耗时 ≥ 100ms 时输出 `慢绘制明细`（按需字形提供器调用次数/耗时、离屏图层次数/耗时/总像素、圆角裁剪耗时），并对 ≥ 20ms 的图层输出 `慢图层`（节点下标、Content 类别、分配/内容/合成三段耗时）、对 ≥ 20ms 的节点输出 `慢节点`（节点下标、Content 类别、尺寸、耗时，最多 16 条）；慢绘制明细另输出跳过的图层数。正常帧仅做整数自增，无日志输出。
- **局部重绘与裁剪**：`damage.lx::render_frame` 在非全量帧只重绘变化节点新旧 ink 并集（外扩 2px）对应的脏矩形：先按 `theme.background` 清脏区，再走 `paint_widget_clipped` 裁剪绘制；`paint_node` 对裁剪矩形外的子树整棵跳过，`style.clip` 且不透明无圆角时走 `clip_direct` 直接收紧位图裁剪、不分配离屏图层。`Bitmap` 所有写像素原语遵守裁剪矩形。背景半透明时回退全量重绘。
- **动画脏区与半透明填充快路径**：`damage.lx` 的 `PaintRecord` 增加 `kind/look/geom`；`node_look` 不混入祖先 `clip_sig`，纯色实心盒（`kind=1`）与透明裁剪容器（`kind=2`）在 look 相同仅几何变化时通过新旧矩形对称差条带（外扩 8px）计脏，透明非裁剪容器（`kind=3`）自身不计脏；`Bitmap::fill_over_rect` 预乘一次做任意 alpha 整块 source-over，`raster::fill_rect` 内部与 `fill_rounded_rect` 三条整数矩形块填充（仅四角/亚像素边缘走 SDF/blend）。详见 `docs/pitfalls/lxui-damage-anim-raster-v1.md`。
- **图标与字形降采样缓存**：`icons.lx::paint_icon` 按（名字、字号桶 12~64px）缓存目标尺寸 alpha 蒙版（桶内直接描边，几何与整像素对齐同直接绘制），命中后 1:1 着色 blit，消除侧栏等场景每帧数十次矢量重栅格化；`paint.lx` 新增按目标像素字号直接光栅化的 `SizedGlyph` 缓存与 `set_sized_glyph_provider`/`register_sized_glyph_family` 接口（键含码点、字体族、字重、斜体与 px，上限 8192），小字号绘制优先使用 sized 字形并按物理像素整数对齐，避免 64px em 大图降采样把细竖笔削细；其余降采样（目标 < 源 90%、非斜体）仍走 `glyph_scaled_cache`，键为（码点、字体族、字重、斜体、目标字号桶）并按目标字号桶用面积平均（盒式滤波）预缩放，每帧 1:1 中心采样拷贝；`clear_glyph_cache` 与字形覆盖注册/缓存淘汰同步丢弃对应预缩放与 sized 条目，避免界面比例字形（SF Pro）与等宽字形（SF Mono）的缓存串用。中文/emoji 密集文档单帧 300ms → 约 50ms。

### 退出与拦截

`quit.lx` 提供与平台无关的退出状态机，宿主（如 Linc）把平台退出请求（macOS Cmd+Q、Windows Alt+F4、关闭窗口、Dock/系统退出、原生菜单 Quit）统一交给 `QuitState` 处理：

- **默认退出**：`new_quit_state()` 默认不拦截，`request()` 返回 `true` 并执行已安装的 `on_quit` 动作；`is_quit_shortcut(key_code, modifiers)` 识别 macOS `Cmd+Q`（`QUIT_KEY_Q_MAC`）与 Windows/Linux `Alt+F4`（`QUIT_KEY_F4_WIN`/`QUIT_KEY_F4_X11`），带额外 Shift/Ctrl 的组合不命中。
- **回调拦截**：`set_handler(fn(): bool)` 返回 `true` 允许退出、`false` 取消退出（`cancels` 计数递增），回调内可做保存、提示等自定义操作。
- **挂起式拦截**：`set_intercept(true)` 后 `request()` 只挂起请求（`pending() == true`）并返回 `false`，宿主检查完条件后调用 `confirm()`（允许退出并执行 `on_quit`）或 `cancel()`（取消退出）。
- **退出前自定义操作**：`set_on_quit(fn())` 安装的动作只在确认退出时执行一次（默认退出、回调放行或 `confirm()`）。

```lx
use lxui::quit::new_quit_state
use lxui::quit::is_quit_shortcut
use lxui::quit::QUIT_KEY_Q_MAC
use lxui::quit::QUIT_MOD_CMD

let mut quit = new_quit_state()
quit.set_intercept(true)
// 事件循环里收到 EVENT_QUIT 或 Cmd+Q 时：
// if quit.request() { ... } else if quit.pending() {
//     if 有未保存修改 { quit.cancel() } else { quit.confirm() }
// }
```

完整示例见 `examples/quit_demo/main.lx`。

### `ui` DSL 用法

lx 没有 glob import，需要逐个 `use` 用到的标签函数：

```lx
use lxui::dsl::column
use lxui::dsl::heading
use lxui::dsl::text
use lxui::layout::layout_widget

let page = ui`<column gap="12">
  <heading size="20">Hello</heading>
  <text>Welcome to lxui.</text>
</column>`
let tree = layout_widget(&page[0], 320.0f32, 200.0f32)
```

属性名全小写映射同名自由函数，`kebab-case` 映射 `snake_case`；动态子节点可用 `...${vec}` spread（`<rich-spans>...${spans}</rich-spans>` 动态 spread 已由 GC 返回临时量保活修复支持）。

**全量 DSL 覆盖（无需手写 `Widget::*` / `Style::*`）**：

- **通用样式属性**：`container`、`boxed`、`row`、`column`、`stack`、`scroll`、`rich-spans`、`text`、`icon`、`canvas`、`painter` 等标签共享同一组属性——`w`/`h`/`w_fill`/`h_fill`/`bg`/`absolute`/`rounded`/`p`/`pl`/`pr`/`gap`/`left`/`top`/`right`/`offset_x`/`offset_y`/`justify_center`/`justify_self_center`/`items_center`/`items_start`/`overflow_hidden`/`mono`/`font_semibold`，以及控件级 `text_color`/`scroll_both`/`scroll_x`/`scroll_y`/`on_paint`。布尔属性可写无值裸形式（如 `<container w_fill h_fill overflow_hidden>`），值属性写字符串或 `${expr}`。
- **方向与 style 逃生舱**：`<container direction="row|stack">` 选择排布方向（缺省竖排）；`style="${custom_style}"` 对全部 96 个标签生效——对通用样式标签（`container`/`boxed`/`row`/`column`/`stack`/`scroll`/`rich-spans`/`text`/`icon`/`canvas`/`painter`）作为基底再被其余标签属性逐项叠加（`row`/`column`/`stack` 额外透传 `p`/`gap`）；对其余构造器标签（`button`/`text-input`/`list`/`dialog` 等）直接覆盖构造器的默认样式，未传时保持默认。
- **空盒与单根解包**：`<boxed .../>` 对应 `Widget::boxed(style)`（绝对定位背景片、插入符等）；`lxui::dsl::single(frag)` 把单根 `ui` 片段 `Vec<Widget>` 解包为 `Widget`，便于函数直接返回。
- **自绘**：`<canvas w="..." h="..." on_paint="${fn}"/>` 与 `<painter .../>` 直接挂 `on_paint` 回调；画布内容由回调自行维护时，用可选属性 `revision`（或 `Widget::drawing_revision(r)`）传内容修订号——`Content::Drawing` 的 damage 哈希只看宽高与修订号，回调内数据变化而不改 `revision` 时帧缓存会判定无变化跳过重绘。
- **图文组合**：`<icon-text icon="gear" label="设置" icon_size="18" font_size="13" spacing="4" color="${fg}" w="72" h="28" justify_center rounded="6" bg="${bg}"/>`（对应 `lxui::icon_text`）统一处理图标与文字的排列、间距和中文基线视觉居中；`icon` 为空退化纯文字标签，`label`/子节点为空退化纯图标；`icon_color` 缺省同 `color`，`font_semibold` 可选半粗；`icon_offset_x`/`icon_offset_y` 可手动微调图标相对默认自动视觉居中的左右/上下增量（默认 0 即自动居中，只移动图标不影响文字；区别于移动整个控件的通用样式 `offset_x`/`offset_y`）；图标自身的视觉居中在 `icons.lx` 路径源头修正（如 `lock` 路径已整体按视觉重心上移），控件不再按图标名做特例偏移；其余 `w`/`h`/`w_fill`/`h_fill`/`bg`/`rounded`/`p`/`pl`/`pr`/`justify_center`/`items_center`/`absolute`/`left`/`top`/`right`/`offset_x`/`offset_y`/`overflow_hidden`/`style` 与其它扩展控件同口径生效。
- **分段滑块**：`<segmented-slider selected="1" hover="0" key="906" theme="${theme}">` 内写 `<segmented-slider-item icon="files"/>`、`<segmented-slider-item icon="git_branch" label="Git"/>` 或纯文本子项 `<segmented-slider-item>Git</segmented-slider-item>`；动态项可写 `items="${items}"`（与子标签同时出现按 `items` 在前、子标签在后拼接），几何属性 `item_w`/`item_h`/`gap`/`pad`/`icon_size`/`font_size`/`radius`/`thumb_radius`/`duration_ms` 或 `geom="${...}"`/`colors="${...}"`，定位属性 `absolute`/`left`/`top`/`right`/`offset_x`/`offset_y` 与 `style` 逃生舱均生效。
- **已知边界**：`custom` 标签是 `Widget::custom(style, ...)` 的占位逃生舱，可传 `style`（未传时 `Style::default()`）。

## 当前状态与边界

 - 已覆盖：值树/布局/事件派发/绘制/位图与 PNG/BMP/GIF/JPEG/SVG/PDF/Office/WebP 解码与栅格化/文本栈/主题/无障碍/图标/选区和阶段 8 多项 cpui 断言移植；详情见 `../../docs/design/流星语言lxui设计-v1.md`（§7.96–§7.101 为富预览批次；§7.104 为 painter 自绘与富预览边界收口；§7.105 收口文本输入 IME/撤销重做/自动高度/滚动、富文本独立粗体字重与内边距/交互态、截断墨迹挤压/窄省略号/kerning/RTL 字形镜像；§7.131 补齐富文本逐片段链接/标签交互；§7.132 补齐自绘控件 `.ime()` 组合/提交/候选锚点；§7.133 收口富文本斜体真实字形、光标形状、hover 渐入与禁用态链接；§7.134 把子菜单/提示/组合框/日历/树状态接入控件级 `paint`/`dispatch` 路由；§7.135 收口三点窄省略号与全角标点墨迹空白判定；§7.136 收口非 ASCII 斜体占位字形与统一 `disabled` 绘制/交互/无障碍语义；§7.137 补齐顶栏多菜单条（标题点击开合/悬停切换/左右键循环跳过禁用/Escape 与外部点击关闭/Tab+Down 键盘选择/面板覆盖层与无障碍语义）；§7.138 补齐树虚拟化长列表裁剪（`TreeWindow`/`virtual_tree` 只构建视口附近行、Home/End 滚动跟随、Shift/Ctrl 多选与全选）；§7.139 接入平台文本度量注册接口（kerning 表/标点墨迹表/字形样式查询）并明确未注册回退口径；§7.140 补齐 IME 组合过滤（组合期间编辑键/导航键/粘贴/剪切/全选/复制/字符输入全部抑制）；§7.141 把树键盘导航（Up/Down/Home/End 选中 + 滚动跟随）接入控件级 `route_tree`；§7.142 补齐分页状态机（页码窗口/端点禁用/焦点交接/简单模式）；§7.143 补齐手风琴状态机（单开/多开、绑定值、方向键标题导航、切换动画高度守恒）；§7.144 补齐单选/切换/多选组状态机（单选保持/切换释放/多选有序、方向键循环跳过禁用与隐藏、单 Tab 停靠）；§7.145 补齐可调整分栏状态机（拖拽把手不跳指针、min/max 与其余面板留白、方向键 16px 与 Home/End、第二面板定尺寸、焦点环仅键盘聚焦显示）；§7.146 补齐步骤条状态机（三态与失败优先、标记字形与配色、无障碍 done/failed 命名与 aria-current、水平/垂直排布）；§7.147 补齐面包屑状态机（链接与当前页、Tab/Enter 激活去重、图标前缀宽度、导航地标与 aria-current）；§7.148 补齐骨架屏状态机（仅动态效果时脉冲并请求重绘、默认一行文本高、圆角/全圆角）；§7.149 补齐抽屉状态机（底部滑出、拖拽把手跟随指针、阈值关闭、取消与 Escape、遮罩变淡）；§7.150 补齐文件对话框请求/结果状态机（四种请求、过滤器与标题、按 key 回传且只回一次、取消与不可用区分）；§7.151 补齐浮动面板状态机（标题栏拖动夹在窗口内、八把手缩放与最小尺寸、方向键移动与 Shift 缩放、贴边随窗口收缩）；§7.152 补齐头像与头像组状态机（命名/尺寸/首字母规则/圆形裁切/组内重叠与 "+N" 计数）；§7.153 补齐描述列表状态机（Term/Definition 成对无障碍/标签列与值列对齐/窄面板堆叠/键控焦点保持/裁剪命中）；§7.154 补齐侧边面板状态机（四边停靠/8px 边距与 48px 留白/滑入偏移/遮罩与 Escape 与自身按钮关闭/阻止下层点击/焦点归还/底部留白）；§7.155 补齐下拉菜单状态机（触发器开合/按住松开选中/选项与 Escape 关闭归还焦点/方向键跳过禁用/勾选项保持打开/高亮滑动动画与变高行）；§7.156 补齐选择器状态机（长列表虚拟化/焦点项越界保留/按下松开选中/宽度随标签/禁用项跳过保留/列表无障碍计数）；§7.157 补齐粘性滚动状态机（粘性起始在末尾/跟随新增内容/滚离停止跟随/滚回或 scroll_to_end 恢复/不足一像素逐帧滚离/内容不足一屏视为在末尾/横向同轴/请求幂等不重绘）；§7.158 补齐模态焦点状态机（打开提名一次/默认按钮与 Tab 循环/遮罩与内边距点击保持焦点/Enter 确认与取消区分/嵌套对话框逐层归还/关闭后显式 focus 生效/背景 autofocus 等待模态关闭/无障碍树保留）；§7.159 补齐数字输入状态机（步进按钮三种位置/按住重复 400ms 后每 80ms/移开不补步/松开停止/触摸取消不步进抬起步进一次/两端禁用/方向键止于边界/内容宽度估算/无按钮仍可键盘步进）；§7.160 补齐颜色选择器状态机（hex 3/6/8 位解析与大写格式化/HSV 往返/面板开合与 Escape 不改色/区域点击与方向键 1% 与 Shift 10%/Hue 0..360/可选 Opacity 0..100/预设按钮与 Tab 顺序/changed 仅变色时置真）；§7.161 补齐表格选择与列宽状态机（点击单选/Command 切换/Shift 从锚点扩展/键盘移动与扩展/SelectAll 幂等/行消失清理/次要点击保留/拖出源/列宽拖拽与最小 40/双击恢复/键盘 16px 与 Enter/绑定宽度 -1/Splitter 无障碍）；§7.162 补齐焦点归还与展开动画状态机（弹出层归还触发器/触发器移除清空/Escape 只关最上层/遮罩关闭/Reveal 淡出惰性/淡出中重开续进度/隐藏后不构建/无动效立即关闭/内部归还外部保留）；§7.163 补齐滚动条显隐与吸附状态机（Hover 悬停显示并保留 1s/Scroll 滚动后保留 0.9s 与贴边显示/Auto 溢出常显/Never 不显示但滚轮仍滚/gutter 预留 14px/贴边报告变化与按下抓取/吸附延迟 0.3s 对齐行/代码设置偏移不吸附/触摸甩动单调前进并落到行上/换行区域偏移与视口裁剪及隐藏后 None）；§7.164 补齐文本光标闪烁与失焦按键状态机（聚焦即显示/0.53s 亮暗交替且不逐帧重绘/输入与移动重启半周期/IME 组合持续显示/窗口失焦隐藏/焦点恢复立即显示/失焦清空按键并结束拖动/恢复后移动不再拖动）；§7.165 补齐控件局部状态存储状态机（按 key 跨帧保留/同帧读取同值/帧内声明/未声明帧末丢弃并计守卫/不重复丢弃/多实例互不干扰）；§7.166 补齐应用请求状态机（焦点请求同帧先于文本生效/禁用目标丢弃/Tab 下一可用/复制文本与图片只写一次且后者覆盖/同帧读回/定时重绘取最早截止/聚焦滚动入视口/inset 收缩重新入视口/指针按下不滚动）；§7.167 补齐嵌套弹层与焦点隔离状态机（弹出框内选择只关列表/外部点击关闭弹出框/Escape 只关最上层/菜单切换焦点不落同位置/无障碍聚焦表格而非行/长选择列表留在窗口并滚动揭示）；§7.168 补齐数值控件奇范围与大整数状态机（SetValue 夹范围与 NaN 拒绝/反向范围归一/大整数未改前不动与整数步进/滑块两端可达与步进吸附/越界值保留/按住不重复报告变化/更高滑块扩大命中区不改墨迹）；§7.169 补齐行高统一与线宽缩放状态机（侧栏/树/折叠/手风琴/表格/选择选项行高统一取主题 row_height/同宽线在各缩放 1.0/1.25/1.5/1.75 为 1px、2.0 为 2px 厚度一致）；§7.170 补齐内置文本与语言标签状态机（默认英文/按语言标签选内置 locale/对话框按钮与提示关闭按钮随 locale/单条文本可替换/内置模式保留占位符）；§7.171 补齐控件变体状态机（不确定态复选框 Mixed 与全选/单项切换/线式标签页同高同切换/双滑块范围滑块更近拇指与顺序约束与键盘/侧栏项 current 与徽标描述与禁用/无框输入零内边距）；§7.172 补齐动作与键位映射状态机（按键/按钮触发一次、禁用忽略、聚焦文本输入保留字符与全选、模态隔离、同帧报告、快捷键解析与显示、keymap 文本往返与问题报告、后绑定覆盖、减号键往返、未知键保留旧键、BOM 忽略）；§7.173 补齐自定义控件与绘制区状态机（画布 Tab 停靠与按键、画布无障碍自描述、自定义区域聚焦与禁用、提示延迟与跟随指针、布局与绘制文本度量一致、跟踪指针请求重绘）；§7.174 补齐控件集成状态机（开关扩大命中区不拉伸轨道、单选、折叠仅展开构建与高度动画、数字输入步进解析夹取、表格可见行与点击与方向键与翻页与滚动可见、禁用作用域、填充宽度、双击与 Enter 激活、次要点击菜单、行悬停提示、列表悬停与菜单）；§7.175 补齐基础控件集成状态机（滑块跟随指针并吸附步长、标签页点击与同帧导航键顺序、进度条分数与未知长度移动、位图尺寸校验与未变不重绘、位图缩小平均像素与滚动保持平均、位图图标等比缩放、可关闭标签页滚动到选中与关闭、标签变化保持选中可见）；§7.176 补齐帧流程与交互状态机（同帧标题、连续点击与双击、辅助点击计一次、悬停文本光标、次要点击菜单、中键松开、方向键菜单、置顶与焦点注意请求、标题徽标变化送达、拖放与全屏、滚动条拖拽、唤醒退出、横向滚轮两轴）；§7.177 补齐窗口与标题栏状态机（窗口打开关闭请求、位置尺寸与点击穿透请求、标题栏内边距与控件避让、拖动空白标题栏、双击与右键菜单、仅移动窗口保留点击、禁用标题栏、最小化最大化与焦点、装饰请求末次生效）；§7.178 补齐交互与滚动状态机（点击计数与松开目标、输入聚焦与按字素编辑、点击他处失焦、虚拟列表可见行与滚动夹取、滚动到行、变高行与键控列表保持位置、列表重开位置、滚动入视口、甩动与接住、滚轮滑行与按下停止、关闭滑行、边缘停止、手势区域与斜向、触控板窗格与手势丢弃、捏合、覆盖层指针优先、同帧点击计数、重复聚焦空闲、消失滚动区忘偏移、锚定覆盖层跟随与边缘）；§7.179 补齐 API 与文本布局状态机（条件标签不抢输入焦点、键控项重排保持焦点、画布记录绘制与未变跳过、半透明画布混合、长标签换行、列表行单行省略、行高设置、行数限制、换行对齐、按需帧计时、焦点检查器历史与原因、检查器绘制与关闭覆盖）；§7.180 补齐增量重绘与并行光栅状态机（复用像素重建位图重绘、部分帧与全量帧一致、透明部分帧保持 alpha、挤压文本溢出全清、紧排文字变色全清、移动阴影无残留、自定义绘制仅重画脏区、滚动/虚拟列表/对角/半像素复制、串行与多线程条带像素一致）；§7.181 补齐真实渲染接入阶段 0 基线（`0xAARRGGBB`/`0xRRGGBB` ↔ 预乘 RGBA8 转换与往返、像素 diff 计数/包围矩形、Canvas 与 Bitmap 互转、模拟像素模块盘点）；§7.182 补齐真实渲染接入阶段 1 增量重绘真实化（`ReusedBitmapState`/`PartialSceneState`/`SqueezedTextState`/`TightTextState`/`ShadowMoveState`/`CustomPaintState` 改走真实 `Bitmap`+`raster`+`damage`，真实像素/alpha/脏区矩形断言）；§7.183 补齐真实渲染接入阶段 2 位图缩放真实化（`BitmapData`/`BitmapState` 改走真实 `Bitmap`+`paint_bitmap_scaled` 最近邻/面积平均采样，保持既有像素语义）；§7.184 补齐真实渲染接入阶段 3 画布记录真实化（`CanvasRecordState` 改走 `Widget::canvas`+`on_paint`+`render_widget` 真实位图与未变跳过重绘，`faded_canvas_pixel` 改走真实 `Bitmap::blend_pixel` 半透明合成）；§7.185 补齐真实渲染接入阶段 4 并行条带真实化（`StripParallelState` 改走真实 `Bitmap` 分条带 `spawn_thread` 光栅 + 主线程 `composite` 拼接，串行/并行逐像素一致）；§7.186 补齐真实渲染接入阶段 5 窗口端到端冒烟（`damage::render_frame_cached` 离屏帧缓存 + `lxpf::present::present_frame_rgba` 送帧，`stage8_window_e2e`/`lxpf window_e2e` 示例与回归）；§7.187 补齐平台字体族/比例前进宽度表/em 口径字形与基线对齐（界面比例字体与等宽字体分族、4×4 双线性采样，未注入时保持原行为，Linc 对齐 Winc 默认字体）；§7.189 补齐窗口标题栏交通灯布局 API（`window_chrome.lx`：默认 14×16 外框、x=7/y=6/spacing=20，按顶栏中心 `center_traffic_lights(center_y)` 垂直居中、自定义 x/center_y/spacing、宿主 applier 注入与未注入返回 -1，`stage8_window_chrome` 示例回归）；§7.190 修复字形预缩放缓存按字体/字重/斜体建键与失效；§7.191 补全 DSL 绑定层并把 Linc `view.lx` 全量迁移为 `ui` DSL；§7.192 `style` 逃生舱覆盖全部 86 个标签并修复 `<canvas>`/`<painter>` 忽略样式属性的问题；§7.193 新增 HUD 实时 FPS 组件 `hud.lx`（`HudState` 窗口统计 + `hud_embed` 容器内嵌 + `hud_overlay` 右上角悬浮不挤压/点击穿透，`hud_demo` 示例回归）；§7.194 补齐 `<hud>` DSL 标签绑定（支持内嵌/悬浮两种用法与 `overlay`/`right`/`top`/`text`/`theme` 及通用样式属性，Linc 右上角 HUD 改用 `<hud>` 编写，`hud_demo` 增加 DSL 布局断言）；§7.195 新增 `<transition>` 声明式属性过渡（`transition.lx`/`motion.lx` + `<transition>` DSL 标签，`transition_demo` 示例回归）；§7.197 补齐 `<transition>` 入场/退场动画（方案甲 `prev` 交接 + 退场幽灵，`enter`/`exit`/`enter_duration`/`exit_duration`/`appear`，`transition_demo` 扩充断言）；§7.203 把 Linc 同款细胶囊滚动条设为 lxui 默认（`scrollbar.lx` 几何/命中/拖拽/配色，`paint_scroll_overlay` 重写，`gallery_demo` 接入悬停加宽与拖拽并修复滑块越界）；§7.208 内建按钮/输入框状态视觉与多行文本控件；§7.209 Button 对齐 Naive UI 语义类型/强调级别/外观修饰/尺寸/图标/禁用与加载态，并内建 hover/pressed/focus 反馈，gallery 全按钮交互与回归示例）。
- 已知缺口：控件级路由已接入（组合框候选/日历/树/自包含子菜单/工具提示覆盖层）；平台字体度量需上层注入（lxui 不自行加载系统字体）等更细边界未做；完整列表在 `.agents/TASKS.md`。
- 平台窗口、输入法、系统剪贴板等由 `../lxpf/README.md` 负责；桌面编辑器落地见 `../linc/README.md`。

- PDF 字体：Type3、TrueType（含复合字形）、Type0/CIDFontType2（Identity-H、CIDToGIDMap、/W、/DW）、CFF Type1C 简单字体轮廓（`/FontFile3`，含 OTTO 包装与 CID-keyed / CIDFontType0）。

- **`input_box_selected` 选区高亮与 text-input Cmd+Backspace（2026-12-29）**：`form_control.lx::InputConfig` 增加 `selection_bg`，新增 `input_box_selected(...)` 用 rich text span 背景绘制选区（`input_box` 保持原签名与行为）；`event.lx::Shortcut` 增加 `backspace` 字段与 `command_backspace()`，`dispatch.lx::handle_text_editing`/`actions.lx::text_input_handles` 补齐 Cmd/Ctrl+Backspace（有选区删选区，单行无选区删全部，多行删到行首/上一词）；`stage8_text_input_more` 增加 `cmd_backspace=true` 回归，设计稿见 §7.204。

- **输入框 `clearable` 清空按钮（2026-12-30）**：`form_control.lx::InputConfig` 新增 `clearable: bool`（默认 `true`），`input_box_selected` 在文本非空且开启时在右侧追加弹性占位与 `close` 图标（尺寸 `icon_size`、颜色 `icon_color`）；`form_control_demo` 增加默认值 / 非空子节点数 / `clearable=false` 断言，设计稿见 §7.205。

- **输入框清空按钮悬停反馈（2026-12-30）**：`InputConfig` 增加 `clear_hover_bg`（默认 `theme.foreground.alpha(0.18f32)`）与 `clear_hover_color`（默认 `theme.foreground`），`input_box_selected` 末尾新增 `clear_hovered` 参数，将 `close` 图标包进 `icon_size+4` 的圆形圆角容器，悬停时显示圆形底色并提亮图标；DSL `input_box(clear_hovered~: bool = false)` 兼容旧调用，设计稿见 §7.206。

- **输入框清空槽稳定与绘制缓存优化（2026-12-30）**：`InputConfig` 新增 `clear_visible: bool`（默认 `true`），`input_box_selected` 在 `clearable=true` 时始终保留 spacer + clear 节点（空内容或 `clear_visible=false` 时图标透明），避免输入首字符新增节点导致按节点序 diff 的 damage 索引整体错位；`paint.lx` 新增阴影覆盖率几何缓存（`ShadowMaskEntry`/`SHADOW_MASK_MAX=8`/`clear_shadow_mask_cache`/`shadow_mask_cache_hits`，按位置/尺寸/圆角/blur 精确匹配，clip 交集内混合），并把圆角离屏裁剪 mask 改为 `layer_round_mask`（只扫描上下圆角带与左右 1px 列，内部像素覆盖率恒为 1），保持像素结果不变的同时显著降低命令面板等大尺寸圆角浮层重绘开销；`form_control_demo` 更新清空槽固定节点与 `clear_visible` 断言。

- **Button 控件对齐 Naive UI（2026-12-30）**：`widget.lx` 增加 `loading`/`button_secondary`/`button_tertiary`/`button_quaternary`/`button_ghost`/`button_text`/`button_dashed`/`button_strong`/`button_round`/`button_circle` 字段与链式方法，`Widget::button` 默认 `focusable=true`；`paint.lx::paint_button` 支持 default/primary/success/warning/danger/info 语义色、三档浅色强调、ghost/text/dashed 外观、small/medium/large 尺寸、图标/加粗/圆角/胶囊/加载（270° 旋转弧线，统一运行时自动持续刷新）；`Spinner` 默认 `frame=0` 自动按绘制时钟 8 点轮转（`spinner_frame` 显式帧保持静态逐帧控制）/禁用与 hover/pressed/focus 视觉；`layout.lx` 保持 icon-only/circle 随高度方形；`dsl.lx` 的 `button` 默认 variant 改 `default` 并暴露全部新参数；`gallery_demo` 改为布局树收集所有按钮命中并统一驱动状态反馈，按钮示例扩到 20 个；示例代码块改为行号列 + 单个可选中多行代码文本（支持拖选跨行、双击选词、三击全选），统一运行时在应用事件后若 `slot.events` 非空即安排重绘；`gallery_on_tick` 常开 HUD 并以约 60fps 持续刷新 FPS 统计；统一运行时 HUD 默认位于左上角交通灯右侧（`HUD_DEFAULT_LEFT=96`），支持鼠标按住拖动、窗口内夹紧、失焦结束及跨热重载保留位置；新增 `examples/button_states_demo` 与 `lxui.rs` 回归，设计稿见 §7.209。
- **多行文本控件与内建状态视觉（2026-12-30）**：新增 `text_area_control.lx`（`TextAreaControl` 状态机 + 光标/点击几何 + `text_area_control_widget` 封装，覆盖键入/选区/双击三击/拖拽/IME/UTF-8 删除/跨行移动）；`paint.lx` 输入框按 `hovered/focused` 绘制悬停/聚焦描边，按钮按 `hovered/pressed/focused` 内建提亮/压暗/聚焦描边；回归示例 `examples/text_area_control_demo`，设计稿见 §7.208。
- **动画帧低开销渲染（2026-12-30）**：统一运行时默认路径改为 damage 增量绘制；纯动画帧复用上一帧 Widget/布局树，只从动画字形底图缓存还原区域并叠加当前相位字形（30fps 按钮弧线/8 步 Spinner），不重建树/布局/哈希；macOS 下动画脏区小于窗口 1/4 时通过 `lxpf::present::present_region_rgba` 只上传字形覆盖区域，其余情况整帧提交并清理覆盖层。`gallery_on_tick` 空闲不再强制 60fps 重绘；真实窗口 1240×860@2x 稳定 CPU 约 5%–8%（原 50%–70%）。详见 `docs/pitfalls/lxui-animation-frame-perf-v1.md`。
- **切换按钮（toggle）视觉区分（2026-12-30）**：选中态改为浅色强调填充 + 强调色边框/文字/`check` 标记，未选中态为透明底 + border + `muted_foreground` 文字 + `circle` 标记，并内建 hover/pressed/focus 状态；`Widget::toggle` 设 `focusable = true`，`toggle_group` 子项同步生效。详见设计稿 §7.211。

- **圆角裁剪直绘与单行富文本快路径（2026-12-30）**：`paint.lx` 新增 `clip_inside_rounded`（脏区完全位于圆角内部时走矩形裁剪直绘）与 `descendants_painted_inside_safe`/`rect_touches_rounded_corners`（整块脏区覆盖圆角面板且所有落墨后代与滚动条带均避开四角衰减区时免离屏图层）；内部脏区跳过阴影/描边/外环并使用 `paint_box_fill`；新增 `try_paint_rich_ascii_line` 单行简单 ASCII `rich-spans` 快路径（支持粗体字重）；`raster.lx::fill_path` 覆盖率缓冲只按裁剪区与路径包围盒交集分配。`layers` 统计可从多帧 1 次（约 28ms）降为 0，Go to File 输入/滚动卡顿明显缓解。

- **gallery 表单示例控件可交互（2026-12-30）**：`examples/gallery_demo/main.lx` 为复选框、单选框、开关示例接入 `GalleryState` 状态与显式 key 命中（整行可点击，含标签），由 `gallery_on_event` 鼠标按下/抬起切换状态并重绘，不再只是静态快照；`--verify` 增加复选框点击切换断言。
- **修复运行时鼠标事件时间恒为 0（2026-12-30）**：`app_runtime.lx` 新增 `event_time_seconds()`，把宿主 Move/Press/Release 注入为 lxui `Event` 时使用真实单调时钟秒数，修复因 `Event.time` 恒为 0 导致同一文本节点重复单击被误判为双击/三击而选中多字符的问题；补充 `gallery_demo -- --verify` 独立单击折叠选区断言。
- **gallery 全量控件交互化（2026-12-30）**：`examples/gallery_demo/main.lx` 的表单/选择/日期/导航/折叠/列表/表格/树/分页/弹层/菜单/自绘/进度等预览全部接入 `GalleryState` 状态驱动与显式 key 命中（滑块拖动、日历网格点击、弹窗关闭/重开、文本输入键盘编辑等），预览卡展示交互反馈；`item_at` 通过 `interactive_lx_code` 为各交互控件追加 LX 状态与事件片段，代码展示与复制内容同步包含。
- **按钮组选中态样式修复（2026-12-30）**：`toggle_group` 子项清零自身圆角并由 `paint_toggle` 的组内分支绘制为外框内整段平铺浅色高亮（inset 2px、圆角 4px），不再叠加独立胶囊描边与外扩焦点环；独立 toggle 样式不变。
- **等宽文本选区修复（2026-12-30）**：`paint_text_selection` 与 `dispatch::update_selection` 对 `.mono()` 普通文本统一采用“等宽字形度量 + `letter_spacing + 1px`”口径，修复代码块等多行等宽文本拖选时尾部文字高亮不全、鼠标落点偏移的问题；`gallery_demo -- --verify` 增加对应回归断言。
- **等宽文本选区竖缝修复（2026-12-30）**：`paint_text_selection` 在相邻选中字素之间把字距并入高亮矩形，消除等宽/自定义字距文本拖选时的逐字竖向空隙；`gallery_demo -- --verify` 补充字素间隙覆盖断言。
- **选区重叠变深与垂直居中修复（2026-12-30）**：连续选区改为整段单矩形填充，避免半透明选区在 `::` 等标点挤压/分数像素边界处叠加变深；`Content::Text` 显式定制行高时文字在行盒内垂直居中。

- **FPS HUD 左右内边距修复（2026-12-30）**：`widget.lx::text_intrinsic` 对 mono 文本补齐绘制期 `spacing + 1` 的 1px 字素间距，修复 HUD 胶囊宽度少算导致的文字偏右/右侧内边距不足；`hud.lx::hud_pill_size` 用 `text_width_spaced(..., 1.0)` 与布局同口径，`hud_demo` 增加左右 padding 对称断言。


- **输入框/文本域 placeholder 字号可定制（2026-12-31）**：`Widget` 新增 `placeholder_size: f32`（`<= 0` 沿用默认 14pt），`paint.lx::paint_input_text` 仅在无内容时按该字号绘制 placeholder；`text_area_control_widget_with_placeholder_size` 提供文本域封装，`ui` DSL `<textarea placeholder_size="…">` 同步支持；`examples/text_area_control_demo` 增加字段断言。Linc Source Control 提交信息框据此使用 12pt placeholder，与侧栏文本协调。


- **分段滑块徽标圆点独立槽位（2026-12-31）**：`segmented_slider.lx` 的 `badge_color` 圆点不再叠加在图标右上角，而是作为内容行内最后一个 5pt 圆点槽位排在图标/文字之后，并与前项保留 2pt 间距，避免遮挡原图标；`examples/segmented_slider_demo` 增加图文项徽标渲染像素断言。

## 独立悬浮窗口（多 Surface）

- `app_runtime.lx` 提供窗口外独立面板：`floating_panel_options(title~, width~, height~, x~, y~)`、`open_floating_panel`、`open_floating_panel_ex`（自定义事件/tick）、`open_floating_panel_offscreen`（无原生窗口，供 headless 测试）、`floating_panel_render_at`、`close_floating_panel`、`set_floating_panel_visible/focus/move/resize/set_always_on_top/set_ignores_mouse`。
- `FloatingPanelOptions` 支持无边框/置顶/非激活/透明/点击穿透/附着主窗/失活隐藏/标题栏/独立 `Theme` 与最小尺寸；每个面板有独立 `RuntimeSlot`（布局、位图、输入、动画、tick），由统一 `run_window_loop` 与主窗口一起驱动，按 `event_window()` 路由原生事件，关闭面板不影响主窗口。
- 关闭当前有焦点的独立面板时，`close_floating_panel` 会恢复主窗口焦点；Linc 的 Go to File 与「在文件中查找 / 替换」均已使用该能力（独立面板关闭后可立即继续操作主窗口）。
- 示例：`./target/debug/lx run packages/lxui/examples/stage8_floating_window/main.lx`（离屏渲染断言 + 真实主窗与独立无边框置顶面板并存、自动关闭冒烟）。设计见 `docs/design/流星语言lxui独立悬浮窗口设计-v1.md`。
