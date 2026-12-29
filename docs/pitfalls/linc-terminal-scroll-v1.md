# Linc 终端背景不统一与滚动失效 v1

## 背景与目标

用户截图反馈两点：① 终端岛顶部标签栏/内边距是编辑岛底色，正文画布是 One Dark 底色，看起来像两块背景；② 终端右侧/底部有滚动条但拖不动，滚轮也滚不动。目标：整个终端岛一个底色；滚动条可悬停/点击/拖动，滚轮可按方向浏览 scrollback。

## 复现口径

- 打开 Linc 终端，运行输出多行命令（如 `lx bench` 或循环 `echo`）让 scrollback 非空；
- 对着终端正文向上滚轮观察 `model.scroll_offset`/画面是否变化；拖右侧/底部滚动条；
- 采样终端岛顶部留白与正文画布像素颜色。

## 现象与根因

- **背景分裂**：`view.lx::build_shell` 的终端岛 `<boxed>` 仍使用主编辑岛底色 `island_color`，`terminal_paint.lx` 画布只覆盖 `cols*7.6 × rows*16` 并填 `#1e2127`；标签栏与画布外留白露出岛底色。
- **假滚动条**：`build_terminal_panel` 用 `<scroll>` 包 canvas；lxui `paint_scrollbars` 对 `Content::Scroll` 无条件画出滚动条（不检查内容是否溢出、也不接 Linc 自定义指针命中），看起来有滑块但不能拖，且与终端自有 `scroll_offset` 完全无关。
- **滚轮反号**：`app.lx` 旧式换算 `(-raw_dy) * WHEEL_LINES` / `(-raw_dy) / PRECISE_LINE_PX`。平台 `scroll_dy` 正数表示向上，而终端 `scroll_offset` 语义是 0=底部、增大=向历史滚；取负后向上滚得到负偏移（被 clamp 在 0），向下滚反而向上，用户体感就是“滚不动”。

## 改动

- `terminal_paint.lx` 导出 `terminal_paint_bg_color()`（One Dark `#1e2127`），`view.lx` 终端岛 `<boxed>` 改用同色，标签栏/内边距/画布统一一个背景。
- `build_terminal_panel` 去掉 `<scroll>`，换成普通溢出裁剪容器；新增 `view.lx::terminal_scrollbar_geom/hit/scroll_region_hit`，把 active 终端 scrollback 映射为 `SCROLL_HOVER_TERMINAL=7`，沿用编辑区滚动条外观/悬停加宽与 `scrollbar_offset_for_y` 拖动映射。
- `terminal.lx::terminal_set_scroll_offset` + `terminal_panel.lx::terminal_panel_set_scroll` 支持直接定位偏移；`app.lx` 鼠标按下命中终端轨道/滑块进入 `scroll_drag_mode=7`，拖动按几何映射设置 offset；鼠标移动经 `scroll_hover_region_at`/`scrollbar_thumb_hover_at` 显示与加宽滑块。
- `scroll.lx::terminal_wheel_lines(dy, precise)` 明确向上为正；`app.lx` 滚轮分支改用它，不再二次取负。
- 回归：`interaction_check::check_terminal_scroll` 覆盖无 scrollback 无滑块、正文悬停返回 `SCROLL_HOVER_TERMINAL`、轨道/滑块命中、滚轮符号与 offset 变化、渲染像素变化、拖到顶/底映射；`check_terminal_island`/`check_terminal_text_style` 断言标签栏与底部留白均为 `#1e2127`。

## 失败尝试与边界

- 不修 `<scroll>` 而继续让它滚动：它与终端 `scroll_offset` 各有一套状态，且 lxui 只负责画不接 Linc 事件循环，无法拖/滚一致，故直接移除。
- 只翻转滚轮符号不够：滚动条仍是静态假条；只加滚动条不修符号则拖只能单向/按错位置。

## 可复用清单

- 终端自绘面板不要套 lxui `<scroll>` 当滚动容器（除非确实接它的滚动状态）；
- 统一岛背景时检查所有层：岛 `<boxed>`、容器/内边距、canvas 填充色；
- 平台 `scroll_dy` 正方向与“0=底部”的终端偏移语义相反时，换算函数要单点暴露并写测试；
- 任何滚动条都要检查：几何、命中、拖动映射、边界 clamp、hover 显示/加宽、渲染像素回归。
