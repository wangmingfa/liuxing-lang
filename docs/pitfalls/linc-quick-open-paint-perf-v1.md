# Linc Go to File 输入/滚动卡顿优化（v1）

## 背景与目标

用户反馈 Linc 的 Go to File（`Cmd+Shift+O`）① 输入框打字仍然很卡；② 按上下键切换选中项很卡，尤其是下一项不在可视区域、列表需要滚动时更卡。目标：保持 WebStorm 风格背景块高亮、无 `>` 前缀、空查询 MRU、固定 14 行面板与滚动条交互不变，把 2x 缩放下输入/滚动单帧从 30ms 级压到接近 60fps。

## 测量/复现口径

仓库内临时加入 `packages/linc/examples/perf_probe`（测完删除，不提交）：`setup_default_font()` + `scale=2.0`、900×600 窗口、`render_frame_cached` 缓存帧，模拟输入字符 / 退格 / Down 键，打印 `key_ms`、`frame_ms` 与 `damaged`。原始实现在结果数跨越 14→10 时会切换非滚动分支导致面板几何变化，单帧可达约 200ms；稳态输入约 35–45ms；滚动下键约 35–38ms；可视区内下键约 6–8ms。

## 根因

1. Go to File 面板高度随结果数在 8~14 行伸缩，且 `vis < n` 才创建 `<scroll>`、`start>0` 才插入 spacer；输入/滚动时节点树结构和面板几何变化，damage 按节点索引失配，触发整面板重绘。
2. 行控件节点结构随图标类型（monogram/icon）、有无目录、高亮 span 数变化，且每行拆成多个 `rich-spans`。
3. 面板根 `overflow_hidden + rounded` 在脏区覆盖整块圆角面板时走离屏图层：每次分配/清零/合成约 800k 物理像素（`LAYER Box 1024x789`，约 28ms/帧）。这是剩余 30ms 级帧耗时的主要来源，不是富文本排版。
4. `raster.lx::fill_path` 每条路径按整张位图分配覆盖率缓冲；`paint_node` 对面板内部脏区仍重画阴影/描边/外环；单行富文本每次走完整排版/分配流程。

## 改动

- `packages/linc/view/panels/palette.lx`：`palette_quick_panel_height_for` 固定 14 行（仍受窗口高度约束）；`palette_quick_visible_rows_for` 固定窗口允许的 `vis` 行槽；spacer 常驻（高度随 `start` 变化，不增删）；未命中槽使用同结构占位行（0 结果首槽显示 `No matches`）。
- `packages/linc/view/widgets.lx`：新增 `file_icon_slot_widget` 固定 16×16 图标槽（monogram 或 icon 单子节点）；`file_palette_row_widget` 固定为「图标槽 + 单个 rich-spans」；目录文本并入同一富文本 span 序列。
- `packages/lxui/paint.lx`：`paint_box_fill` 只画背景/渐变；`clip_inside_rounded` 判断脏区完全位于圆角内部；内部脏区跳过阴影/描边/外环并走 `clip_direct`。新增 `rect_touches_rounded_corners` / `descendants_painted_inside_safe`：整块脏区覆盖圆角面板时，若所有实际落墨后代（含按滚动条带估算的滚动条、文本 `node_paint_bounds_logical`）均避开四角圆角衰减区，则矩形裁剪直绘与圆角裁剪像素等价，跳过离屏图层。`try_paint_rich_ascii_line` 为可打印 ASCII、单行、无换行/交互态/斜体/下划线/删除线的 `rich-spans` 提供快路径（支持粗体字重），背景按 span 矩形直接填充、字形按码点直接绘制。
- `packages/lxui/raster.lx`：`fill_path` 覆盖率缓冲只按 `Bitmap` 裁剪区与路径包围盒交集分配，`add_span` 使用局部坐标，消除圆角描边每次分配整张位图缓冲的开销。

## 效果与验证

- 修复后探针实测：稳态输入约 5–7ms（原 35–45ms），输入导致结果重排/减少约 17–20ms（原 35–45ms 且曾出现 200ms 整面板重绘）；可视区内下键约 2–4ms；需要滚动的下键约 16–17ms（原 35–38ms）。圆角面板整块脏区重绘时离屏图层次数降为 0，`fill_path` 圆角描边不再按整图分配。
- `lx check packages/linc --verify-output`（85/84 passed 随文件数变化）、`lx run packages/linc/examples/interaction_check` 输出 `interaction_check=ok`，改动 `.lx` 的 `lx fmt --check` 干净。

## 失败尝试与边界

- 直接把 Go to File 面板的 `overflow_hidden` 去掉、改为独立背景盒：滚动帧降到约 21ms，但输入时多脏区直绘导致单帧 200ms 级回退，已放弃。
- 无真实字体 provider 的探针测量显著偏慢（文字回退 8×8 点阵），不能作为性能结论；必须调用 `setup_default_font()`。
- 高亮 span 中带 `hovered/pressed/focused`、非 ASCII、或总宽超出节点宽度触发省略号的单行仍走通用富文本路径；圆角安全直绘只对「落墨完全避开四角」的节点生效，滚动条若贴近圆角会被保守判定回退离屏图层，确保像素正确。

## 后续可复用清单

1. 列表/浮层性能先看 `paint_widget_run` 的 `layer=...次/...ms` 与 `慢节点` 日志，不要只盯富文本排版。
2. 固定浮层高度与子节点结构，避免几何/节点索引变化合并成整面板脏区。
3. 圆角裁剪容器在整块脏区重绘时，检查能否证明内容避开四角衰减区后直绘；不能证明就保留离屏图层。
4. 单行简单 ASCII 富文本可用直接码点绘制快路径；新增交互态/特殊样式时记得同步门控。

## 修正（2026-12-30 晚）

- 用户反馈 Go to File 下方多出只有图标没有文件名的行：`file_icon_slot_widget("", "", theme)` 原逻辑走 `else` 分支调用 `file_icon_name("")` 画出默认文件图标。现空槽位返回 `16×16` 容器包裹单个不可见 `boxed 1×1`（保持节点结构稳定且不落墨）；`interaction_check` 加空槽位像素断言。
- 仅 Go to File 面板去掉 `.shadow(24, 8, ...)`：模糊阴影降低绘制负担且用户更偏好扁平描边；其他 palette 保留阴影。
- 窗口尺寸变化（`EVENT_RESIZE` 且宽高/scale 确实变化）时若 Go to File 打开则 `close_palette()`，拖动缩放期间不再绘制浮窗；重新按快捷键打开。

