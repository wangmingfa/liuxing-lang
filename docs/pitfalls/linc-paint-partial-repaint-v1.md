# Linc 每帧重绘整棵树导致慢帧（局部重绘 + 裁剪快路径）

## 背景与目标

用户日志里 Linc 每帧都出现 `绘制完成 耗时 125~164ms paints=131 redrawn=true`、`慢帧渲染 耗时 125~273ms redrawn=true`，侧栏 `node#6(Box) 368x1086` 每帧分配/内容/合成离屏图层（30~37ms），`慢绘制明细` 里 `layer=1次/30~37ms/399648px`、`node#0(Box) 1920x1200 111~132ms`。目标是让「只有插入符闪烁」这类局部变化不再重绘整窗。

## 复现 / 测量口径

- 开发构建：`LX_RUN_TIMEOUT=0 ./target/debug/lx run packages/linc`（960×600，scale=2，112 节点），观察 `[lxui] 绘制完成` / `慢帧渲染` / `慢绘制明细` / `慢图层`。
- 临时把 `damage.lx::render_frame` 的日志阈值降到 0 以逐帧采样；测完恢复 `>= 100`。
- 像素回归：`lx run packages/lxui/examples/stage8_window_e2e`（输出 `window_e2e=ok`）、`lx run packages/lxui/examples/stage8_demo`（`damaged first=true settled=0 repaint=false ...`）、`lx run packages/linc/examples/interaction_check`（`interaction_check=ok`）、`cargo test -p lx --test lxui`（118 项）。

## 现象与证据

- `damage` 逐节点比对发现每帧只有 `node#108(Box)` 变化：rect `263,44,2,12`（插入符），`hash_style` 因 `background` alpha 在 0/1 之间闪烁而变；其余 111 个节点哈希稳定。
- 但 `render_frame` 只要 `damaged > 0` 就调用 `paint_widget` 重绘整棵树，于是每帧都重算 1920×1200 全窗像素；`node#6` 的滚动容器每帧走离屏图层（分配 + 清零 + 内容 + 合成）。
- 优化前开发构建：`绘制完成 12~29ms`、`慢图层 node#6 ... 分配1~8ms 内容2~5ms 合成3~6ms`、`layer=1次/30~37ms/399648px`。

## 根因

1. `damage.lx` 只统计变化面积用于「是否重绘」，没有把变化节点 ink 的并集当作脏矩形做局部重绘。
2. `paint.lx` 的裁剪容器（`style.clip`）无条件走离屏图层分配/合成，即使容器不透明、无圆角、子树不溢出。
3. `Bitmap` 没有裁剪矩形，所有原语直接写整张位图，无法只画脏区。
4. `damage.lx` 的 look 哈希覆盖不全（大量 Widget 动态字段、`Content::Menu` 标签、字体字重/斜体/字族/变换），覆盖层（组合框候选/子菜单/菜单栏下拉/悬停提示）的落墨范围也没计入节点 ink，局部重绘前必须补齐，否则会漏刷。

## 改动与效果

- `bitmap.lx`：`Bitmap` 增加半开裁剪矩形 `clip_x0..clip_y1`，`set_raw`/`blend_pixel`/`fill_solid_rect`/`composite` 全部遵守裁剪；新增 `in_clip`/`clip_empty`/`intersect_clip`/`reset_clip`；`linc/preview.lx` 两处 `Bitmap` 字面量补字段。
- `paint.lx`：
  - `paint_node` 新增子树裁剪：按当前裁剪矩形与 `subtree_paint_bounds`（含阴影/文本溢出/祖先缩放平移，Overlay 重置变换）不相交时整棵跳过，并把 `cursor` 推进 `subtree_count(w)`（漏推进会让后续兄弟错位）。
  - 裁剪快路径 `clip_direct`：`style.clip && opacity>=1 && 无圆角` 时直接把位图裁剪收紧到节点矩形就地绘制，省掉离屏图层；圆角/半透明裁剪仍走图层，图层范围与当前裁剪求交。
  - 新增 `paint_widget_clipped(bmp, root, tree, theme, scale, cx0, cy0, cx1, cy1)`：只绘制物理裁剪矩形内的像素（节点树 + 覆盖层）。
- `damage.lx`：
  - `node_ink` 并入覆盖层逻辑包围盒（组合框候选、子菜单/菜单栏下拉面板栈、悬停提示）并裁剪到窗口；`node_look`/`hash_style`/`hash_content` 补齐绘制相关字段（hover/pressed/focused/disabled、选区、span 态、输入/组合框/日历/树/菜单/提示、preedit、字距行高、排序、主题覆盖、字体字重/斜体/字族/缩放平移、`Content::Menu` 等）。
  - `render_frame`：非全量帧收集变化节点新旧 ink 并集为脏矩形，外扩 2px 转设备像素，先以 `theme.background` 清脏区再 `paint_widget_clipped`；背景半透明时退回全量。
- 效果（开发构建，960×600 scale=2）：每帧 `绘制完成 0~1ms`、`慢帧渲染 1~4ms`，`慢图层`/`慢绘制明细` 不再出现；首帧 `8~9ms`。`stage8_window_e2e=ok`、`stage8_demo` 输出不变、`interaction_check=ok`、`lxui` 118 项全绿。

## 失败尝试与边界

- 只做 `clip_direct` + 子树裁剪时，每帧仍重绘整棵树（约 7~17ms），因为 `render_frame` 没有局部重绘；必须同时实现脏矩形裁剪绘制。
- 局部重绘前清脏区用 `fill_solid_rect` 会把 alpha 写成 255，只适用于不透明背景；`theme.background.a < 0.999` 时回退全量重绘。
- 覆盖层 ink 用「总节点数 × 行高、最大层级宽度」的保守包围盒（比逐层精确面板略大），宁可多刷不漏刷；子菜单/菜单栏下拉的几何与 `paint_menu_panel_stack` 保持一致（行高 24、宽 144、层步进 148、锚点 `rect.bottom()+2`）。
- `on_paint` 自绘回调的内部状态无法从 Widget 字段哈希，沿用原有边界；需要局部重绘正确性的自绘控件应通过 `Content::Drawing.revision` 或 `Custom.revision` 表达变化。
- 子树裁剪依赖布局树与值树先序节点数一致；跳过子树时必须按 `subtree_count(w)` 推进游标。

## 可复用清单

1. 先确认「每帧重绘」是 damage 误报还是局部变化触发全量重绘：打印变化节点下标/ink/哈希，区分两者。
2. 局部重绘 = 变化节点新旧 ink 并集（外扩抗锯齿余量）+ 裁剪绘制；先补齐哈希与 ink 覆盖，再打开局部重绘。
3. 裁剪原语要覆盖所有写像素路径（含 `composite`/`fill_solid_rect`/`blend_pixel`/`set_raw`），否则局部重绘会污染脏区外像素。
4. 裁剪快路径只在「不透明 + 无圆角 + 仅 clip」时启用；圆角/半透明仍需离屏图层。
5. 回归至少覆盖：未变帧 `redrawn=false`、变化帧像素更新、首帧/缩放全量、透明背景回退、覆盖层展开/收起。
