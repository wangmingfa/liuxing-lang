# Linc 滚动卡顿：每帧大圆角矩形 SDF 全图填充与事件逐条重绘

- **现象**：打开 `packages/linc/main.lx`（609 行）后鼠标滚轮滚动或拖动垂直滚动条明显卡顿、不跟手；1049 个节点规模下滚一格会同步重绘整窗，单帧 `render_frame_cached` 约 78~99ms（960×600 @2x）。
- **定位**：无头 bench（`setup_default_font()`、1000×650、scale=2、滚动 10 次）分阶段测量：`build_shell` 0~2ms、`layout_widget_themed` 0~1ms、`damage::render_frame` 80~95ms，其中 `collect_paints` 仅 0~1ms。临时把 `paint.lx::fill_box` 置空后单帧降到 9ms，再逐项排查发现 `packages/lxui/raster.lx::fill_rounded_rect` 是主因（跳过它后 14ms）：窗口岛等大圆角矩形（如 2000×1300 物理像素）每一帧都对整块矩形逐像素计算圆角 SDF + `sqrt` 再调 `blend_pixel`，且完全没有按 `Bitmap.clip_x0..clip_y1` 裁剪，即使只脏一小条也把整块重算。
- **修复**：
  1. `fill_rounded_rect` 先把遍历范围与 `bmp.clip_*` 求交（也跳过与裁剪框不相交的调用）。
  2. 不透明（`alpha >= 1`）且 `radius >= 1` 时，圆角矩形中间主体横向整段、纵向避开上下各 `r` 的矩形区域覆盖度恒为 1：用 `fill_solid_rect` 一次整块写入，SDF 循环在该区域直接跳到 `sx1`，只对四角及左右 1px 抗锯齿边计算 SDF。
  3. 半透明背景保留逐像素 SDF（但已受裁剪框约束，面积通常很小）。
  4. 配套把 `paint_glyph_bitmap` 快速路径改为整数 source-over 与坐标增量推进；`app.lx` 事件循环以 8ms 合并渲染（`pending_ev` 预取下一事件），并修复滚动路径每帧全文 join（`document.lx` 脏标记/修订号/最长行宽缓存、`view.lx` 空查询短路、`session.lx` 用修订号做签名）。
- **效果**：同 bench 单帧 `avg_ms` 从 ~86ms 降到 ~14ms（scale=2，仍包含文本绘制）；8ms 事件合并下连续滚轮/拖拽只合并渲染，不再追赶逐条事件；`interaction_check`/`model_check` 全绿（含新增横向滚动回归）。
- **教训**：圆角矩形这类 O(面积) 的 SDF 绘制必须先做 clip 与「覆盖度恒为 1 的内部矩形」快路径；分析慢节点时注意盒节点耗时包含子树，需结合置空/逐项排除法确认真正热点。
