# Linc 顶栏交通灯垂直居中与自定义布局 v1

## 背景与目标

沉浸式顶栏（`CHROME_H=36`）里，右侧折叠按钮 24×24 居中在 y=6..30（中心 y=18），而 macOS 系统交通灯（红黄绿）沿用 AppKit 默认位置，截图显示圆心在 y≈14，比折叠按钮高 4pt，肉眼未垂直居中。目标：① 交通灯与顶栏/折叠按钮垂直对齐；② 在 `lxui` 暴露可自定义交通灯位置的 API；③ 窗口缩放、全屏进出、激活后位置不丢。

## 现象与证据

- 用户截图（红箭头）显示红黄绿比折叠按钮高约 4pt。
- 原生探测（`/tmp/probe_traffic*.m`）：`NSFullSizeContentViewWindowMask` 窗口里 `standardWindowButton:` 0/1/2 默认 frame 为 `{{7,6},{14,16}}`、`{{27,6},{14,16}}`、`{{47,6},{14,16}}`，superview 为高 28 的 `NSTitlebarView`，按钮受 superview 的 `NSAutoresizingMaskLayoutConstraint`（minX 7/27/47、minY 7、width/height 14）约束。
- 第一次实现对所有按钮 `setFrameOrigin:{x, y=10}` 后真实 GUI 截图，红/黄/绿圆心反而从 y≈14 上移到 y≈10（相对内容顶部约 9.75pt）；把 y 换算成 `28 - 10 - 16 = 2` 后圆心落在 y≈17.75（四舍五入 18），与折叠按钮中心一致。

## 根因

1. **NSView 坐标系未翻转**：`NSTitlebarView` 的原点在左下、y 向上。API 的 y 口径是内容区左上角向下，所以 `setFrameOrigin:y` 必须换算 `superviewHeight - desiredTopY - buttonHeight`。默认 y=6 时 `28-6-16=6` 恰好对称，看不出问题；y=10 不换算就会把按钮上移 4pt（14→10）。
2. **AppKit 会重置按钮位置**：窗口 resize（`setContentSize:`/`setFrame:display:`）会触发 AppKit 重新布局把按钮放回默认位置；在 `windowDidResize:` 回调里重新 `setFrameOrigin:` 可稳定保持（probe4 验证）。
3. **交通灯布局需要跨层 API**：lx 的 `Ptr<()>` 不是 Copy，纯 lx 的 `lxui` applier 若带窗口句柄参数会触发 `LX0201 值已有字段被移动`/`LX0217 不能从借用中移出 Ptr<()>`；因此 lxui API 不接收窗口，宿主注入 `window_set_traffic_lights_current`（作用于 lxpf 当前主窗口）。

## 改动与效果

- `packages/lxpf/ffi/platform.c`：新增全局 `g_traffic_window/g_traffic_custom/g_traffic_x/y/spacing` 与 `lxpf_traffic_light_apply(window)`：取每个 `standardWindowButton:` 的 superview，`isFlipped` 为假时按 `superview.frame.height - g_traffic_y - btn.frame.height` 换算 y，再 `setFrameOrigin:`；新增导出 `lxpf_window_set_traffic_lights(window,x,y,spacing)` 与 `lxpf_window_set_traffic_lights_current(x,y,spacing)`（无主窗口/非 macOS 返回 -1）；`lxpf_window_create` 重置状态，`lxpf_window_destroy` 清理；在 `windowDidResize`/`windowDidEnterFullScreen`/`windowDidExitFullScreen`/`windowDidBecomeKey`/`windowDidBecomeMain`/`windowDidDeminiaturize`、`lxpf_resize_apply`/`lxpf_set_window_position_raw`/`lxpf_center_window` 的 `setFrame:display:` 后重新应用。
- `packages/lxpf/window.lx`：新增 `window_set_traffic_lights` 与 `window_set_traffic_lights_current` 声明。
- `packages/lxui/window_chrome.lx`：纯 lx 布局/应用 API（默认 14×16、x=7/y=6/spacing=20；`center_traffic_lights(center_y)` 按顶栏中心反推 y=center_y-8；`set_traffic_light_applier(fn(f32,f32,f32): i32)` 注入宿主；未注入返回 -1 但记录布局）。
- `packages/linc/app.lx`：`init_window_chrome()` 注入 `window_set_traffic_lights_current`；`window_create` 成功后 `center_traffic_lights(CHROME_H * 0.5f32)`（18 → y=10）。
- 效果：GUI 截图测得红/黄/绿圆心均在内容 y=18、x=14/34/54，与折叠按钮中心齐平；`stage8_window_chrome` 输出 `window_chrome=ok`。

## 失败尝试与边界

- **只改 superview 的 `NSAutoresizingMaskLayoutConstraint` 常量**：设置后按钮 frame 不立即更新，resize 后仍被 AppKit 重置，不可靠；放弃，改用 `setFrameOrigin:` + 回调重应用。
- **不做坐标换算直接 setFrameOrigin y=10**：按钮上移 4pt（已由截图与像素采样确认）；必须按 superview 高度换算。
- **lxui API 带 `window: Ptr<()>`**：在 linc 编译期触发 45 处 move 错误，改为不带窗口句柄、以 `*_current` 单主窗口入口桥接；若未来 lxpf 支持多窗口，需要重新设计不持有 Ptr 的窗口标识（如整数句柄或宿主闭包）。
- **AppKit 默认 y=6 对称**：默认布局下换算前后都在原位，容易误判「不需要换算」；任何非对称 y（如居中 y=10）才会暴露。
- 另：本轮为给 `window_e2e` 增加函数调用曾在文件顶部加两行 `use`，在带前端缓存的 `lx` 上触发既有 lowered-span 命中异常（生成 C 漏默认实参）；改为全路径调用避开，未在本次改动编译器缓存逻辑（属独立问题）。

## 后续可复用清单

1. 移动 macOS 标准窗口按钮前先确认 superview 是否 flipped；默认 `NSTitlebarView` 未翻转，要按内容顶坐标换算 `H - y - h`。
2. 任何直接 `setFrameOrigin:` 都要在 `windowDidResize`、全屏进出、激活、恢复、自跟踪 resize 后重新应用。
3. 验证时用 `screencapture -x -R ...` 截图并按像素采样彩色圆点中心，别只看肉眼；2x 截图坐标 = 逻辑点 × 2。
4. lx 跨层传 `Ptr<()>` 前先想清 move/borrow 语义；纯 lx 模块优先用无句柄 API + 宿主注入 applier。
