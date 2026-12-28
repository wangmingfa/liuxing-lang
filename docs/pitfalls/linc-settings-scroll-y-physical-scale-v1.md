# Linc 设置弹窗 Retina 2x 下滚不到底踩坑（2026-12-28）

## 现象

设置弹窗打开后滚轮/拖动滚动条到底，滚动条滑块已贴底，但列表内容只滚到中途（1x 无头渲染正常，真实 Retina 2x 窗口里停在「查找/文件树」附近，始终看不到最后的「视图」分组与底部留白）。

## 根因与改法

- `lxui` 的容器 `scroll_y`/`scroll_x` 传的是**物理像素**（与编辑区 `v_px = view_off * scale`、侧栏 `sb_offset_px = offset * scale` 同口径），而设置页维护的 `ed.settings_scroll`、`settings_max_scroll(height)`、`SettingsScrollGeom` 都是逻辑 pt。
- `view.lx::build_settings_modal` 原先把逻辑偏移直接 `(scroll_px_f + 0.5) as i32` 传进 `scroll_y`，scale=2 时视觉只移动一半；滚动状态和滑块按逻辑偏移算已到 max，所以滑块贴底但内容仍停在中段。
- 改法：`build_settings_modal(..., scale)` 透传 `build_shell_with_chrome` 的窗口 `scale`（<=0 回退 1），`scroll_px = (scroll_px_f * scale + 0.5f32) as i32` 后再写入 `scroll_y`；滚动状态、上限、滑块几何保持逻辑 pt 不变，拖拽/键盘/滚轮无需改口径。

## 回归

`interaction_check::check_settings_dialog` 在滚动到底后增加 2x 渲染断言：`render_frame(&ed, 960, 640, 2.0)` 输出 `1920×1280`，逻辑 `(500,590)`（卡片底部 24pt 留白内）的像素必须与 1x 渲染的卡片底色一致；旧实现 2x 下该点落在「文件树」分组行底（`foreground.alpha(0.035)`），会立即断言失败。同时验证 2x 回到顶部再渲染画布尺寸正确。
