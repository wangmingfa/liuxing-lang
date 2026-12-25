# Linc 沉浸式标题栏（NSFullSizeContentView）与自绘顶栏 v1

## 背景与目标

参照 Winc 把 macOS 白色系统标题栏换成「交通灯直接浮在深色顶栏上」的沉浸式外观，同时在顶栏放自绘的侧栏折叠按钮、标签胶囊与 `+`，并保持交通灯、窗口拖动、边缘缩放、全屏切换可用。

## 实现口径

- `platform.c::lxpf_window_create`：`styleMask` 增加 `NSFullSizeContentViewWindowMask (1UL << 15)`；`setTitlebarAppearsTransparent:` YES、`setTitleVisibility:` 1（hidden）；`respondsToSelector("setTitlebarSeparatorStyle:")` 时设 0（none）去掉标题栏分隔线。
- 内容视图（`LxpfContentView`）铺满整个窗口，宿主从 y=0 开始自绘；系统交通灯由 AppKit 画在内容左上，默认位置约 x=8..60。
- 事件分流依赖已有 `lxpf_route_window_chrome_event`：`[themeFrame hitTest:]` 命中主题框架子视图（交通灯按钮、边缘缩放区）时不在内容视图祖先链上 → 交回 `[NSApp sendEvent:]` 由 AppKit 处理；只有命中内容视图才从队列取事件交宿主。因此加完整内容视图后交通灯/关闭/最小化/全屏/边缘缩放不需要改路由。
- 窗口拖动：`isMovableByWindowBackground` 保持 NO（否则自绘控件区域会被 AppKit 抢走拖动）；新增 `lxpf_window_begin_drag(window)` 在宿主处理 `MOUSE_DOWN` 时调用 `[window performWindowDragWithEvent:g_last_event]`，由 AppKit 接管拖动直到松开。
- 宿主布局（`packages/linc/view.lx`）：顶栏 `CHROME_H=36` 在窗口坐标系 y=0..36；侧栏/编辑区/滚动条/命中全部以 `CHROME_H` 为偏移（`lines_top()=CHROME_H+EDITOR_PAD` 等），`main_row` 里的滚动条浮层 top 要减 `CHROME_H`（几何函数仍是窗口坐标，回归断言也按窗口坐标采样）。
- 交通灯左侧留白：折叠按钮固定在 `CHROME_TOGGLE_X=70`；侧栏隐藏时标签从 `x=104` 开始，避免压到交通灯与折叠按钮。
- 不要启用 `movableByWindowBackground`：自绘顶栏上的按钮与标签依赖鼠标事件进宿主队列，背景可拖动会让 AppKit 在内容区按下时直接进入窗口拖动，按钮点击失效；改用显式 `window_begin_drag`。

## 踩坑点

1. **滚动条浮层错位**：滚动条从侧栏/编辑区内部移到 `main_row` 栈顶层后使用窗口坐标 `thumb_y`；加上顶栏后 `main_row` 整体下移 36，若不移除 `CHROME_H`，滑块会画到 y+36 处而命中/断言仍在窗口坐标。无头像素回归（hover 后滑块处出现像素）立刻抓到该偏差，`top = thumb_y - CHROME_H` 修复。
2. **与本次改动无关的既有 panic**：用真实 `packages/linc/main.lx` 做 GUI 启动测试时首帧渲染报 `panic: string index out of bounds`；在未改动的 main 上同样复现（`/tmp/panicshot`），是编辑器渲染该文件某条超长行时的既有问题，因此本次 GUI 验证改用 `packages/linc/lx.toml`；不要误把该 panic 归因于沉浸式顶栏。
3. **标题栏透明后分隔线**：只设 `setTitlebarAppearsTransparent:` 仍可能保留系统标题栏底部分隔线；需要 macOS 11+ 的 `setTitlebarSeparatorStyle:0`（加 `respondsToSelector:` 保护）。
4. **交通灯在窗口未激活时显示为灰色**：属 AppKit 行为；激活窗口后恢复红黄绿。截图验证时窗口处于非激活态会看到灰色圆点。

## 验证

- 无头：`interaction_check=ok`（含新增 `check_immersive_chrome`，覆盖折叠按钮/标签/关闭 ×/+/拖拽区/侧栏隐藏像素与几何）；`cargo test -p lx --test linc -- --test-threads=1` 19 passed。
- 真实 GUI（`lx run packages/linc -- packages/linc/lx.toml --root packages/linc --width 1040 --height 640 --x 80 --y 110`）：窗口无白色标题栏与居中标题，交通灯浮在深色顶栏左侧，折叠按钮与 `EXPLORER` 同排，活动标签 `lx.toml` 为亮胶囊 + 齿轮图标 + 关闭 ×，尾部 `+` 可见；截图存档 `/tmp/linc_gui_shot2.png`。
- 待实机确认：直接点击交通灯（关闭/最小化/全屏）、在顶栏空白拖拽窗口、点击折叠按钮与关闭 ×（本轮用合成点击因系统辅助功能权限未生效，逻辑由命中测试与 AppKit hitTest 分流覆盖）。
