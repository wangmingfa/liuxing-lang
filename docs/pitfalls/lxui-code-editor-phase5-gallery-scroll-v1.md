# lxui 代码编辑器阶段 5：内建滚动条与 gallery 代码块接入踩坑

## 背景

`gallery_demo` 示例代码块原本是一段 `Widget::text(...).selectable()`，超长代码无滚动条、只能撑高页面。阶段 5 把 lxui 代码编辑器的可选内建滚动条接到 gallery：控件侧复用 `lxui::scrollbar` 几何/交互，业务侧不再手写滚动条绘制。

## 踩坑与处理

1. **受控控件每次重绘都会重建 Widget 树，但交互状态不能丢**：`gallery_view` 每帧调用 `build_gallery`，如果每帧都 `code_editor_interaction_new(...)` 会重置滚动和选区。处理：在 gallery 模块用全局 `gallery_code_ed` 持有唯一 `CodeEditorInteraction`，按当前 `GalleryItem.id` 判断是否切换文档；同一文档只同步主题/度量/尺寸，保留 `scroll_x/scroll_y` 与选区。状态需要被多个辅助函数读写时，`match Option` 取出后修改再写回，避免跨函数借用冲突。
2. **gallery 主内容滚动高度是手算估计值**：代码块改成最大高度 220 后，旧的 `520 + lines * 20` 预估会把内容撑得远高于实际布局，导致主滚动条范围虚长。处理：`main_max_scroll` 与代码块高度共用 `min(lines * 20 + 4, 220)` 封顶口径，再叠加卡片头部/内边距常量。
3. **滚轮事件归属**：鼠标在代码块内滚轮应优先滚动代码编辑器；若代码块没有纵向溢出（`scroll_by` 没产生偏移），不能吞掉事件，要继续回退到主内容滚动。鼠标拖动期间（选区或滚动条）在 `MOUSE_MOVE/MOUSE_DRAG` 分支最前面优先转发，否则会被主页面滚动条/按钮命中逻辑抢走。
4. **命中矩形来自布局后刷新**：gallery 统一通过 `refresh_button_rects` 收集带 key 的 widget 矩形；代码编辑器不是按钮，用独立 `CODE_EDITOR_KEY` 收集并设 `gallery_code_x/y/w/h` 供鼠标坐标换算，同时 `gallery_button_key_at` 必须跳过该 key，避免把点击误判成按钮。
5. **旧代码块选区测试耦合 `lxui::dispatch`**：改为代码编辑器后，原先 `find_selectable_rect` + `sync_selection_state` + `has_text_selection` 的断言不再适用；重写为 `CodeEditorInteraction` 的 `press/drag_to/release`、`selected_text()`、`scroll_by`/`scroll_y()` 行为断言，并保留基础控件的最小测试价值。

6. **`Color::hex` 不接受透明色**：`Color::hex(0x00000000)` 会按 `from_u8(0,0,0,255)` 生成不透明黑（`hex` 只取 RGB，固定 alpha=255）。gallery 曾用它表示代码编辑器透明边框与当前行背景，导致代码块内出现黑色方框（与卡片圆角外框错位像边框断裂）、当前行整条黑底吞掉文字。透明必须用 `Color::transparent()`，需要透明 alpha 时用 `color.alpha(0.0f32)` / `theme.foreground.alpha(0.045f32)`；`--verify` 增加浅/深主题边与当前行 alpha 断言。

7. **`CodeEditorProps.scroll_y` 是视口残余偏移，不是绝对滚动量**：`code_editor` 的 `rows` 是宿主给出的可见窗口，`visible_row` 必须是窗口内相对行序（0..rows.len-1），`scroll_y` 只是相对窗口首行的残余偏移（与 Linc 的 `viewport_frac_px` 口径一致）。`CodeEditorInteraction::build_props` 曾把 `visible_row` 写成绝对行号、`scroll_y` 写成绝对滚动量，再叠加 scroller 的 `scroll_y*scale` 平移，在 Retina（scale=2）下滚动到底只剩最后几行贴顶、下方大片空白。修复：`build_props` 输出窗口内相对 `visible_row` 和 `scroll_y = absolute - first*lh` 的残余偏移；绝对滚动量新增 `CodeEditorProps.scrollbar_scroll_y` 只供滚动条滑块定位（默认 0，Linc 不开启滚动条不受影响）；`code_editor_scrollbars` 改读 `scrollbar_scroll_y`。
8. **gallery 代码编辑器度量必须带真实窗口 scale，滚轮方向必须与主内容同号**：`CodeEditorMetrics.scale` 决定 `sy_px = scroll_y*scale` 的物理像素换算，gallery 固定传 1.0 会在 Retina scale=2 时只滚动一半，必须传 `ctx.scale`（`build_code_block_sized` 透传 `scale`）。另外 `EVENT_SCROLL` 的 `step` 在 gallery 主内容/侧栏用 `scroll - step`，代码块也必须 `scroll_by(0, 0 - step)`；直接 `scroll_by(0, step)` 会与系统滚动方向相反。`gallery_demo -- --verify` 补滚到底窗口/残余偏移/滚动条绝对偏移断言与滚轮符号断言。
