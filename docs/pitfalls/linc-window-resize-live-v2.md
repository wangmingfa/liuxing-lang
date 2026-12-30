# Linc 查找浮窗打开时拖动窗口缩放只有 <20fps-v2

## 背景与验收目标

Linc 打开「在文件中查找（Find in Files）」悬浮窗后，拖动窗口边缘调整尺寸只有不到 20fps。目标：拖动过程至少 60fps、窗口边框跟手，松手后恢复清晰正确的布局；普通绘制与查找浮窗视觉不变。

## 复现/测量口径

- macOS Retina 2×，窗口逻辑约 1400×900（物理 2800×1800）。
- 用临时基准脚本调用 `build_shell` + `layout_widget_themed` + `damage::render_frame` 拆阶段计时（已删除，不入库）；无头截图用 `/tmp/ff_root` 验证浮窗视觉。
- 关键日志：`lxui` 慢节点/慢绘制明细；面板节点 `node#53(Box) 1431×1314 26ms`。

## 现象与证据

修复前打开查找浮窗时单帧端到端约 111ms（更早带 `.shadow()` + `.overflow_hidden()` 约 239ms）：

1. `shadow(32,12)` 覆盖率蒙版按精确几何缓存，resize 每帧尺寸变化 100% miss，逐像素多次 SDF 重算 → 已在 `b35c5b5e` 移除面板阴影。
2. 面板 `rounded(12)+border(1)` 的 `stroke_box` 走通用 `fill_path` 圆角环形路径：按整个面板包围盒分配覆盖率缓冲并逐行扫描，1.9M 物理像素即使 1px 描边也耗约 100ms；面板 `.overflow_hidden()` 还会为大圆角裁剪建整块离屏图层。
3. 去掉上述后整帧仍约 44ms：面板绘制 26ms（面板 18 行查找结果 + 预览区的富文本逐行重排/字形混合），编辑器与 chrome 约 6ms，`Bitmap::filled` 重建 20MB 位图约 7ms，build/layout 约 5ms。即使再优化到 22ms 也仍高于 16.6ms，无法稳定 60fps，因此拖动期间不逐帧全量重排/重绘，改为平台层拉伸上一帧、松手补一帧清晰帧。

## 改动与效果

- `packages/linc/view/panels/find_files.lx`：面板样式去掉 `.overflow_hidden()`（子区域均有 `pad` 内缩，不覆盖四角；保留 `.rounded(12).border(1)`）。
- `packages/lxui/raster.lx`：新增 `rounded_rect_cov` 与 `pub fn stroke_rounded_rect`，四条直边整块 `fill_rect`，仅四个 r×r 角块做 SDF（正常 24×24 物理像素）；`r=0` 走直角四边带，`width>r` 保留整框双重 SDF 回退保证独立 API 正确。
- `packages/lxui/paint.lx::stroke_box`：等圆角且 `width <= radius` 时走 `stroke_rounded_rect`，其余保留原 `fill_path`。
- `packages/lxpf/ffi/platform.c` / `window.lx`：新增 `window_resize_dragging(window)` 暴露 `g_resize_edge != 0`；缩放拖动改 frame 前把 layer `contentsGravity` 设为 `"resize"`，让 CoreAnimation 把上一帧按新 bounds 拉伸铺满，不露空白。
- `packages/lxui/app_runtime.lx`：主循环两处重绘条件加 `window_resize_dragging(window) == 0`，拖动期间仅更新尺寸/事件状态，`state_dirty` 保持为真；松手后下一次循环立即渲染并 `present_frame_rgba` 清晰帧。

测量结果（scale 2，打开查找浮窗）：单帧绘制 239ms→22ms（1x 69ms→11ms）；70ms 降到 22ms 后若仍逐帧渲染约 44ms/帧，因此拖动路径改拉伸旧帧，事件循环每步只剩平台 setFrame 与 resize 状态同步，窗口更新可稳定跟随 60Hz 鼠标事件，松手补一帧。

## 失败尝试与边界

- 只去掉阴影：仍受 `stroke_box` 整块 `fill_path` 拖累，约 111ms/帧。
- 只去掉 `.overflow_hidden()`：圆角裁剪图层消失，但边框 `fill_path` 仍约 100ms/帧。
- 只优化到 22ms 仍不满足 60fps（加上 build/layout/位图分配约 44ms），继续逐帧渲染无法达标；直接吞掉拖动事件会回到 v1 的旧帧不动/露底问题。
- 拖动期间画面是上一帧按新窗口比例拉伸的过渡态（松手立即补清晰帧），不更新 HUD 数字；这是保证复杂界面拖动跟手的取舍。
- 平台层自跟踪缩放只作用于 macOS；其他平台 `window_resize_dragging` 恒返回 0，行为保持逐帧渲染。

## 可复用清单

1. 大圆角面板描边慢先看 `stroke_box` 是否走 `fill_path`：环形路径会按整块包围盒逐行扫描，1px 描边也能耗上百毫秒；等圆角直边可用矩形填充 + 四角 SDF。
2. 模糊阴影（`paint_shadow`）按精确几何缓存，动画/缩放场景每帧改尺寸就是每帧全量重算，浮层尽量不用 shadow。
3. 任意复杂界面 resize 想稳 60fps：优先让平台层在拖动期间拉伸上一帧、松手补最终帧；逐帧全量重绘只适合单帧 <16ms 的界面。
4. `linc-window-resize-live-v1.md` 的 `topLeft` 不再使用：它解决旧帧变形但会导致缩放期间内容停在旧尺寸/露底，v2 改用 `resize` 拉伸 + 延迟补帧。

## 2026-12-30 回归修正：不再拉伸旧帧

- **现象**：调整 Linc 窗口大小时整个界面（文字、图标、HUD）按新窗口比例被拉伸变形；根因是 `lxpf_resize_apply` 改用 `contentsGravity="resize"` 且 `app_runtime.lx` 在 `window_resize_dragging(window) != 0` 期间跳过全部重绘，拖动全程只呈现拉伸后的旧帧，直到松手才补清晰帧。该取舍虽然让窗口边框跟手 60fps，但任何窗口缩放都出现明显拉伸观感，属于视觉回归。
- **修正**：`packages/lxpf/ffi/platform.c::lxpf_resize_apply` 改 frame 前恢复 `lxpf_layer_set_gravity(window, "topLeft")`（旧帧保持原像素尺寸，不缩放；`present_frame` 送新帧时再恢复 `resize`）；`packages/lxui/app_runtime.lx` 两处重绘条件去掉 `window_resize_dragging(window) == 0` 门控，拖动期间每个 `EVENT_RESIZE` 都按新尺寸重新 build/layout/paint 并送帧。保留本 v2 的 `stroke_rounded_rect` 圆角描边快路径与去阴影等真实性能优化。
- **验证**：合成鼠标拖拽 gallery 窗口右缘并在按住未松手时截窗，界面文字/控件已按新宽度重新排列、比例正常无拉伸；`lx check packages/lxui` 229 passed、`gallery_demo -- --verify`、`lx fmt --check` 通过。
- **教训**：窗口拖动期“拉伸旧帧换 60fps 边框”会让整个 UI 变形，不能作为默认行为；优先保证内容真实重排，性能不足时接受较低但清晰的重绘帧率，不要用变形过渡掩盖慢帧。
- **进一步减负**：Linc 在 `EVENT_RESIZE` 且尺寸发生变化时自动调用 `Editor::close_find_files()` 关闭 Find in Files 悬浮窗（并取消后台搜索任务），拖动缩放时只绘制常规主界面，避免 18 行结果 + 预览富文本的昂贵重排；查找窗需要时重新按快捷键打开。
