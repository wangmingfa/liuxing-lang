# Linc Palette 输入卡顿：局部重绘仍扫整块阴影导致每次按键 38ms

## 背景与验收目标
Linc 文件历史/命令面板（palette）过滤框每次键入都非常卡顿，且输入框没有聚焦边框色和光标。目标：按键渲染降到可交互水平，同时补齐聚焦描边与光标。

## 测量/复现口径
- 仓库提交基线：`aeb5bcce`，在独立 worktree 修改后用 `.lx` headless 探针：`Editor::new(".")` + 打开 1200×800@1x 帧 + `palette_kind=PALETTE_GIT_HISTORY` 放两条 commit 标题 + 连续 `palette_type_text("x")` 5 次，`render_frame_cached` 使用同一 `FrameState`。
- 打印每次 `palette_type_text`、`render_frame_cached` 耗时与 `FrameOutput.damaged`。

## 现象与证据
改动前每次按键 `damage≈12201`（约 496×25 的输入框局部区域）却耗时：
- 第 1 键 114ms，随后稳态每键 38ms（1200×800@1x；真实窗口 @2x 像素更多会更慢）。
- 改动后同一探针：第 1 键 14ms，稳态每键 4ms（约 9.5 倍提速），`damage` 不变。

## 根因
Palette 面板在 §114 加了 `shadow(24, 8)`；damage 局部重绘 `paint_widget_clipped` 会遍历整棵树，遇到脏区所在的祖先面板节点仍会调用 `paint_shadow`。`paint_shadow` 只把循环范围限制在整张位图与阴影 bounds 的交集，没有考虑 `Bitmap` 当前裁剪框，于是即使只重绘输入框内部，也会对整块面板阴影（约 20 万像素）每个像素计算 4 层圆角 SDF 覆盖率，最后再由 `blend_pixel` 的 `in_clip` 把绝大多数像素丢掉。

## 改动与效果
`packages/lxui/paint.lx::paint_shadow`：在计算出的 `x0/y0/x1/y1` 上与 `bmp.clip_x0/clip_y0/clip_x1/clip_y1` 求交并提前返回空交集。阴影覆盖计算逐像素不变，全量重绘像素结果不变；局部重绘只算可见脏区。配合 Palette 输入框改用 `input_box` 聚焦皮肤 + 530ms 闪烁光标，见设计稿 §119。

## 失败尝试与边界
- 只优化阴影条数/模糊参数会改变视觉层次，未采用。
- 把输入框拆成独立图层不能解决祖先阴影在局部重绘时被重算的问题，仍需裁剪循环。
- 同类风险：任何在局部重绘路径里按自身 bounds 全量循环、最终靠 `blend_pixel` 裁剪的绘制函数都可能放大按键延迟；新的自绘节点应主动与 `Bitmap` 裁剪框求交。

## 后续可复用清单
1. 打字卡顿先对比 `FrameOutput.damaged` 面积与渲染耗时：脏区很小但仍慢，优先查祖先节点的阴影、圆角/背景 SDF、文字整段重排是否无视 clip。
2. 给 `paint_*` 循环入口统一加 clip 交集；写仅依赖 `in_clip` 的兜底不算优化。
3. 保留可重复的 headless `render_frame_cached` 计时探针口径（同尺寸、同帧状态）验证前后数据。
