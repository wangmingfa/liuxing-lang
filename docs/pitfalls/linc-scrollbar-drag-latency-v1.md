# Linc 滚动条拖拽滞后（运动事件积压）v1

## 背景与目标

滚动条滑块上下拖动时比指针慢约 100ms（「不跟手」）。目标是拖动期间画面始终跟到最新指针位置，不因前一帧慢而越拖越滞后。

## 测量 / 复现口径

- 提交：`7750791`（`fix/linc-scrollbar-hover` 合入后的 main），macOS，debug `lx run`（生成 C 默认 `LX_OPT_LEVEL=1`）。
- 临时无头 bench（`/tmp/sdbench`，不入库）：1000×650 逻辑窗口、scale=2、600 行合成文档、`viewport_lines=40`；循环 20 次 `ed.scroll_by(1)` 后调用 `view::render_frame_cached`，测 `monotonic_ns`。
- 结果：滚动一步整帧重绘平均 **≈82ms**（包含 `build_shell` + `layout_widget_themed` + `lxui::damage::render_frame`）。

## 现象与证据

- 单帧 82ms 本身已低于 60Hz 刷新（16.6ms）；若拖动事件按鼠标刷新率（60~120Hz）持续进队列，而事件循环每次只取一条并同步重绘一帧，则 1 秒拖动可积压几十条 `NSLeftMouseDragged`，指针与画面的距离约 = 积压条数 × 82ms，很快超过 100ms。
- `packages/lxpf/ffi/platform.c` 的 `lxpf_wait_event` / `lxpf_poll_event` 此前每次仅 `nextEventMatchingMask` 取一条事件；窗口边缘 resize 已在 `lxpf_resize_step` 里做过拖动事件合并（注释「慢帧时也不滞后」），但普通内容区拖拽（滚动条、选区、hover）没有。

## 根因

运动事件（`NSLeftMouseDragged` / `NSMouseMoved` 等）只关心最新指针位置，却按队列逐条处理；慢帧下队列积压产生延迟放大。

## 改动与效果

- `platform.c` 新增 `lxpf_coalesce_motion_event`：平台取到运动事件后，以 `distantPast` 非阻塞地把队列里连续的同类运动事件抽出，只保留最新一条；遇到非同类事件（如 `NSLeftMouseUp`、按键）用 `postEvent:atStart:` 放回队首，再释放本地引用。
- `lxpf_poll_event` 与 `lxpf_wait_event` 在分发前调用该合并；`lxpf_resize_step` 原有的缩放合并逻辑不变。
- 效果：拖动时每帧直接使用最新指针位置，不再逐条追赶积压事件；单帧成本不变（82ms/帧的重绘优化另属渲染性能工作）。

## 失败尝试与边界

- 未在 `app.lx` 侧做节流/跳过事件：Linc 无法在脚本层非阻塞窥视并丢弃 AppKit 队列事件，只能在平台事件源合并。
- 合并仅针对连续同类运动事件；若队列中夹有按键或 mouseUp，会中断合并并把该事件放回队首，保证顺序与点击语义。`mouseUp` 不会被最新 drag 覆盖，因此最后一次拖动位置仍会先被处理。
- 实机拖拽手感需在 GUI 上人工确认；本记录的无头 bench 只能证明单帧耗时与积压机制。

## 可复用清单

1. 拖拽类交互滞后先测单帧重绘耗时（`monotonic_ns` 包住 `render_frame_cached`）。
2. 若单帧 > 20ms，检查平台事件是否逐条处理运动事件；对只关心最新位置的 `Dragged`/`MouseMoved` 做队列合并。
3. 合并时务必保留 `mouseUp`/按键的顺序（放回队首），不要只取最后一条把 up 丢掉。
