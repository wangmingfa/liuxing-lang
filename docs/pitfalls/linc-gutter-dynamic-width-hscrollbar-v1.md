# Linc 横向滚动条压到行号栏 / 行号栏固定 8 列不随行数伸缩（2026-12-29）

## 现象

- 编辑区底部横向滚动条从岛屿内容最左缘开始铺轨道，拇指／轨道直接压在行号栏（gutter）下方，截图中 `168` 被滚动条横穿。
- 行号栏宽度写死为 `LINE_TEXT_OFFSET = 62.4`（8 列），三位数文件也占着四位数 + 折叠槽的宽度；超过四位数行号时又反过来顶到折叠槽。
- 行号栏、文本各层各自用 `absolute left=LINE_TEXT_OFFSET` 错开，横向滚动条几何另算一套坐标，容易再次漂移。

## 根因

- 编辑区把行号栏和文本层都当同一个绝对定位 stack 的兄弟节点，`editor_hscrollbar_geom` 直接拿「整个编辑区滚动矩形」（含行号栏）当轨道；而文本视口宽度在 `editor_h_max_scroll` 里又扣了 `LINE_TEXT_OFFSET`，轨道宽与视口宽口径不一致。
- 行号栏宽度是 `const`，行号文本又写死 `line_label` 补到 3 位 + `lead` 1~2 列，总共恒定 8 列；没有按文档总行数位数伸缩。

## 正确做法

- `view/editor.lx::build_editor_pane` 改为真正的左右两列：外层 stack 只放当前行背景（铺满两列），其下 `direction="row"` 的 `[行号栏列 | 编辑列]`：
  - 左列行号栏定宽 `editor_gutter_width(ed)`、`h_fill`、`overflow_hidden`、`scroll_y=v_px`、`scroll_x=0`，与右列文本共享同一个纵向偏移；
  - 右列 `direction="stack"` 内放缩进对齐线／选区底层／文本行（`absolute left=0 right=0` + `scroll_x=h_px, scroll_y=v_px`）与插入符；横纵裁剪都以编辑列矩形为界。
- `view/layout.lx` 新增 `gutter_digits_for_lines` / `gutter_width_for_digits` / `editor_gutter_digits` / `editor_gutter_width`：行号栏列数 = `max(3, 文档总行数位数) + 4`（1 列左留白 + 1 列诊断标记 + 行号列 + 2 列折叠图标槽），默认 3 位 = 7 列 = `54.6px`（`LINE_TEXT_OFFSET` 重新定义为默认值），1000 行起 4 位 = 8 列 = `62.4px`，10000 行起 5 位 = 9 列，行数减少时回缩。
- `view/scroll.lx` 新增 `editor_text_viewport_x` / `editor_text_viewport_width`（= `editor_scroll_x + editor_gutter_width(ed)` / `editor_scroll_width - editor_gutter_width(ed)`），`editor_h_max_scroll` 与 `editor_hscrollbar_geom` 共用：轨道 `track_x = editor_text_viewport_x + SCROLLBAR_INSET`、`track_w = viewport - 2*SCROLLBAR_INSET`，拇指比例与拖拽映射同源，滚动条物理上无法再跨到行号栏下面。
- `view/editor/fold.lx::fold_icon_left(gutter_w)` 取代常量 `FOLD_ICON_LEFT`，折叠图标左缘 = `gutter_w - CHAR_WIDTH - FOLD_ICON_SIZE*0.5`，随行号栏动态宽度右移；`fold_toggle_hit_at` 的右边界改为半开 `[x0, x1)`，不侵占正文首列。
- `view/widgets.lx` 新增 `line_label_width(line_no, digits)` 按实际位数左补空格，`line_label` 保留为 3 位包装；行号文本统一 `" " + diag_mark + line_label_width(li+1, digits) + "  "`。
- 折叠图标悬停时仍挂在行号栏滚动容器内，纵向与行号同 `scroll_y`；横向不参与 `scroll_x`。

## 踩坑

- **f32 ulp 坑**：`7 * CHAR_WIDTH`（`CHAR_WIDTH = 7.8f32`）与字面量 `54.6f32` 差 1 ulp（54.600002 vs 54.599998），`gutter_width_for_digits(3)` 必须直接返回 `LINE_TEXT_OFFSET`，否则 `LINE_TEXT_OFFSET == gutter_width_for_digits(3)` 之类精确比较会失败。
- **折叠测试夹具**：`fold_end_for` 基于缩进配对（不是括号配对），测试里构造千行文档时首行 `fn a() {` 之后的行必须缩进（如两空格），否则首行折叠区间为空、`fold_toggle_hit_at` 返回 -1；长行也要保持缩进才能同时测到横向溢出和折叠命中。
- lx 测试的 `assert` 失败只打印 `assert failed` 不带行号，定位时可在新函数里逐条 assert 前插入 `println("DBG ...")` 二分。

## 回归

- `interaction_check::check_horizontal_scroll` 新增断言：轨道 `track_x >= editor_text_viewport_x`、`track_w <= 视口宽`、拇指起点不低于轨道起点、行号栏内 x 不命中横向滚动条；悬停显示横向滚动条前后，行号栏中间像素保持完全一致。
- `interaction_check::check_dynamic_gutter_and_hscrollbar`：位数边界（9/999/1000/9999/10000 行）、无文档默认宽、99 行仍默认宽、1000 行加宽到 8 列、正文左缘/横向视口/折叠槽边界随动态宽移动、折叠命中右边界半开、切回短文档后宽度回缩。
- 无头 1100×760 快照（1002 行文档）与 800×500 快照（32 行文档）目视确认：三位宽行号栏更紧凑，千行文档行号自动加宽，文本/插入符与行号对齐。