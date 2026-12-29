# Linc 拖选文本只有十几 FPS：选区节点增减打乱 damage 列表 + 多处脏区并成整窗重绘（v1）

## 现象

在 Linc 中拖动选择 `packages/linc/main.lx` 多行文本时，右上角 FPS HUD 只有约 17 FPS；停手后恢复。性能探针单独测 `render_frame_motion_cached` 只有约 14ms/帧，与真实窗口约 58ms/帧差距明显。

## 定位过程

1. 临时给 `lxui::app_runtime::run_window_loop` 两个渲染分支加毫秒日志（事件后分支才是真实拖选路径）：拖动事件每隔几帧出现一次 37–44ms 尖刺，其余帧 7–8ms。
2. 给 `lxui::damage::render_frame` 临时记录慢帧 `damaged` 面积、脏矩形包围盒、差错 paint 下标及 ink 纵坐标：
   - 错配节点从 y≈40–150（选区发生变化的那一行）一直延伸到 y=578（底部状态栏），共 5 个节点；
   - `damaged` 只有 1.4 万～3.6 万逻辑像素，但 `dirty` 是单一包围盒 `dirty_w=627, dirty_h=446..562`，实际把从选区行到状态栏之间的大块区域全部重绘。
3. 两个根因叠加：
   - **选区背景节点数量随选区行数变化**：`view.lx::build_shell_with_chrome` 只给选中行 push `sel_bg_nodes`，选区非空才 push 选区容器；当前行淡底色节点在 `selection_active` 时直接不 push。拖动跨行时节点增删导致 paint 列表下标整体错位，damage 逐项对照把后续文字行/行号/gutter 全部判脏。
   - **damage 只保留一个脏矩形并集**：即使修掉节点错位，拖选时选区行背景变化与底部状态栏 `10:1 (8 行, 275 个字符)` 文本更新分处上下两端，原实现取二者包围盒，重绘区域高度接近整窗；选区越靠下越慢（22–30ms/帧）。

## 修复

- `packages/linc/view.lx`：
  - 每个可见行固定 push 一个选区背景节点；未选中时用 `left=0, top=row*LINE_HEIGHT, w=0, h=0, bg=editor_sel.alpha(0)` 的透明占位节点，选中时才改为实际圆角矩形样式，保持节点数量与下标稳定。
  - 选区底层容器始终 push，不再按 `sel_bg_nodes.len()>0` 条件出现/消失。
  - 当前行淡底色节点在可见时始终 push；有选区时用 `top=0、bg=alpha(0)` 透明占位，避免选区开始/结束瞬间删除节点造成下标错位。
- `packages/lxui/damage.lx`：
  - `dirty` 从单个 `Rect` 改为 `Vec<Rect>`；`damage_add` 合并相交/相邻矩形（并集面积不大于两块面积和 +1 时合并），分离区域保持独立。
  - 重绘阶段逐个脏矩形 `fill_solid_rect(theme.background)` + `paint_widget_clipped`，不再对整窗包围盒重绘。
  - 新增回归：`stage8_window_e2e` 检查上下两处远离的控件同时改色时两处像素都更新、中间背景不变且 `damaged` 只占小面积；`interaction_check::check_damage_redraw` 检查拖选跨 10 行时增量帧 `damaged` 有界，最终缓存位图与全新 `render_frame` 逐字节一致。

## 效果

960×600@2x 真实窗口 + CGEvent 模拟拖选 `packages/linc/main.lx` 第 3–14 行：

- 事件后渲染帧由 37–44ms 尖刺变为常规 8ms、跨行约 14–23ms；拖动中截图 HUD 从 17 FPS 提升到约 48 FPS（受 16ms 模拟事件发送间隔限制）。
- 仍保留的边界：拖选跨行时状态栏文本与选区背景同时变化，会分别重绘两块小区域；事件循环对每个鼠标事件渲染一帧，超长选区/超大窗口如再遇尖峰优先检查 paint 列表结构是否随状态增删节点。
