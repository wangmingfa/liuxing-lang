# lxui 动画帧性能优化（底图缓存 + 局部送帧，v1）

## 背景与目标

gallery_demo 的按钮 loading 弧线与 Spinner 自动轮转接入后，用户反馈「界面特别卡」。根因不是动画本身，而是统一运行时此前在动画期间每帧走 `build_frame → 布局 → damage/全量绘制 → 整帧 present_frame_rgba`；Retina 2x 下 1240×860 窗口整帧 `CGImage` 拷贝/上传占掉主要 CPU，HUD 实测被压到约 16 FPS。目标：保持 30fps 按钮弧线与 8 步 Spinner 轮转流畅，空闲/动画时 CPU 降到个位数百分比，输入事件仍即时响应。

## 根因

1. `gallery_on_tick` 曾无条件 `redraw=true, wait_ms=16`，即使没有动画也强制 ~60fps 整帧绘制。
2. 动画期间每帧重建完整 Widget 树并走 `render_widget`；`render_slot_animation` 虽复用树，但若直接 `paint_widget_clipped` 重画按钮/Spinner 区域，会连带重画祖先圆角卡片边框（`stroke_box → raster::fill_path` 很贵）。
3. 每个动画相位变化都调用整帧 `present_frame_rgba`：一次 `CGBitmapContextCreateImage` 复制 2480×1720 的 17MB 位图并由 CoreAnimation 再次拷贝上传，约 5–7% CPU 单独耗在这里。
4. HUD 文本每 500ms 变化时会回退完整 `render_slot_full`，这是剩余周期性开销。

## 改动

- `packages/lxui/paint.lx`：新增绘制相位 token（`spinner_phase_token` 8 步/900ms、`button_loading_phase_token` 30fps/900ms）与 `set_paint_skip_anim/paint_skip_anim`；`collect_anim_glyphs(root, tree, theme, scale, out)` 收集动画字形（按钮 loading 弧线 / 自动 Spinner）的物理像素矩形与颜色；`paint_anim_glyph` 只叠加字形本身。**字形矩形必须用 `srect(&tree.nodes[idx].rect, scale, 0, 0)` 从逻辑坐标换算到物理像素**，否则 2x 下画到屏幕错误位置。
- `packages/lxui/damage.lx`：相位哈希纳入自动 Spinner 与 loading 按钮；`paint_skip_anim()` 为真时相位哈希置 0，让底图缓存模式下节点哈希稳定，不触发圆角卡片的重新绘制。
- `packages/lxui/app_runtime.lx`：全量渲染时先用 skip_anim 画干净底图并缓存每个字形区域物理像素（`AnimBase`，裁剪矩形使用字形物理矩形 + `2*scale` 留边，不能再乘一次 `scale`）；动画帧 `render_slot_animation` 只还原底图并叠加当前相位字形，不重建树/布局/哈希；`run_window_loop` 用 `state_dirty` 区分状态帧与纯动画帧；新增 `slot_anim_region` 计算所有动画字形区域的并集，区域小于窗口 1/4 时走局部送帧。
- `packages/lxpf/ffi/platform.c` + `packages/lxpf/present.lx`：新增 `lxpf_present_region_rgba` / `present_region_rgba`，只把 `[x,x+rw)×[y,y+rh)` 子区域生成 `CGImage` 并放到 contentView layer 的 `lxpf_region_overlay` 子层（按 bounds 比例映射 x/y，y 需从左上翻转成 CALayer 左下原点）；下一次全帧 present 时移除该覆盖子层，局部送帧失败自动回退整帧。
- `packages/lxui/examples/gallery_demo/main.lx`：`gallery_on_tick` 空闲时改为 `redraw=false, wait_ms=250`，仅复制提示状态变化时重绘；动画由统一运行时按动画帧驱动。

## 效果与验证

- gallery_demo 按钮页真实窗口（1240×860@2x，HUD 常显、30fps loading 弧线）稳定 CPU 时间增量约 0.25–0.40s/5s（约 5%–8%，原约 50%–70%）；Spinner 页约 6%–8%。
- 连续 `screencapture -l` 截帧验证按钮弧线持续旋转、Spinner 高亮点持续轮转，放大截图确认弧线/圆点位置与底图对齐、无残影；`gallery_demo -- --verify` 输出 `gallery_demo=ok|count=95|categories=7|rendered=95`。
- `lx check packages/lxui packages/lxpf` 244 passed；`cargo test -p lx --test lxui --test platform_ffi` 132+1 passed（`linc` 套件未在本任务改动）。

## 踩坑

- 布局树节点矩形是逻辑坐标，绘制层（`paint_node`）会乘 `scale`；动画字形收集若忘记 `srect` 会在 2x 下画到侧栏区域，且底图缓存裁剪矩形若再次乘 `scale` 会裁到窗口右缘，导致旧弧线永远不被还原、多帧叠加成完整圆环。
- 局部送帧覆盖层必须在每次整帧 present 时清除，否则后续状态变化整帧更新后会被旧子层压住。
