# 统一运行时滚轮事件未带鼠标坐标，导致所有区域无法滚动（2026-12-28）

## 现象
- 设置弹窗、侧栏、编辑区、Git 日志、终端等所有带滚动条的区域，滚轮都滚不动，只剩滚动条/悬停高亮在闪。
- 鼠标移动与点击正常，键盘滚动（PageUp/PageDown）正常，只有真实滚轮事件无效。

## 根因
- Linc 迁移统一运行时（`run_app_window_custom` → `run_window_loop`）后，`packages/lxui/app_runtime.lx` 在 `ev == EVENT_SCROLL` 分支只填了 `he.scroll_dx/scroll_dy/scroll_precise/modifiers`，漏填 `he.mouse_x` / `he.mouse_y`，二者保持默认 `0.0`。
- 应用层 `linc_on_event` 用 `ev.mouse_x/ev.mouse_y` 调 `wheel_region_at` 判定滚动落点；`(0,0)` 命中的是 `WHEEL_REGION_NONE`，于是滚动量算出来后没有分支消费，不再滚动任何内容；但每个滚轮事件仍触发 `render_needed=true`，滚动条 hover/闪现状态反复重绘，看起来就是“滚动条一直在闪”。
- 平台层 `lxpf_event_mouse_x/y` 明确支持 `NSScrollWheel`（`lxpf_is_mouse_or_scroll` 包含该类型），只是运行时事件组装时没读；热宿主路径 `lxui_hot_event_impl` 已正确填了 `he.mouse_x/y`，所以该缺陷只影响普通窗口循环。

## 修复与验证
- `run_window_loop` 的 `EVENT_SCROLL` 分支补上 `he.mouse_x = event_mouse_x(window) as f32`、`he.mouse_y = event_mouse_y(window) as f32`。
- 真实窗口 + `CGEvent` 滚轮验证：修复前在侧栏区域滚动仅高亮悬停行、列表不动；修复后侧栏列表正常滚动（`.agents` → `core/crates/PROGRESS`）并显示滚动条滑块。
- `lx fmt --check packages/lxui/app_runtime.lx` 通过，`check-quick.sh linc` 全绿，文档 `--verify-output` 通过。

## 经验
- 统一运行时桥接平台事件时，逐字段对照 `HostEvent` 与应用层消费字段（尤其坐标/修饰键/精度），不要只填新增字段；滚轮事件同样依赖鼠标坐标做区域路由。
- 看到“滚动条闪但不滚动”，优先怀疑事件落点区域为 `NONE` 或滚动分支未消费，而不是滚动条绘制或滚动距离换算。
