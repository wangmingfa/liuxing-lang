# Linc 窗口边缘有缩放光标却拖不动（v1：窗口 chrome 事件按内容视图 frame 分流）

## 背景与验收目标

Linc（以及所有经 `lxpf` 打开的 macOS 窗口）在窗口左右/下边缘悬停时，光标会变成水平/垂直缩放箭头，但按住拖动无法改变窗口尺寸。用户反馈「拖动热区比实际可拖动区域更大，鼠标先变成拖动样式，实际拖不动」。目标是让鼠标在缩放热区内按下并拖动时窗口正常缩放，且内容区点击行为不变。

## 测量/复现口径

- 机器：本机 macOS（Apple Silicon），`lx run packages/linc` 启动，窗口 960×600 内容区、居中于 2560×1440 主屏（外框 `x=800,y=375,w=960,h=628`）。
- 复现：鼠标移到窗口右边缘内侧约 1–3pt 处，光标变为 `↔`；按住向右/左拖动，窗口宽度不变。
- 验证：用桌面自动化从窗口右边缘（窗口截图 x≈1364）向左拖 100px，对比 `list_windows` 前后 `bounds.width`；修复前 960 不变，修复后 960 → 890。
- 辅助探针（独立 ObjC 小程序）：对 `NSWindow` 的 `contentView.superview`（`NSThemeFrame`）调用 `hitTest:`，右边缘 `dx=0..3` 返回 `NSThemeFrame`，`dx>=4` 返回内容视图；底边同理。即缩放热区是内容视图 frame 内约 4pt 的一圈。

## 现象与证据

修复前 `lxpf_route_window_chrome_event` 用内容视图 frame 判断事件是否属于内容区：

```c
CGRect f = [g_content_view frame];
BOOL inside = p.x >= f.origin.x && p.y >= f.origin.y &&
              p.x < f.origin.x + f.size.width && p.y < f.origin.y + f.size.height;
if (inside) return 0;   /* 交给宿主，不交 NSApp sendEvent: */
```

窗口左右/下边缘的缩放热区虽然坐标落在内容视图 frame 内，但 AppKit 的命中测试把它归给 `NSThemeFrame`（光标也由它设置成缩放箭头）。按 frame 判定会把缩放按下事件当作内容区事件返回给宿主，宿主命中测试得到 `HitTarget::None` 直接忽略，`NSThemeFrame` 永远收不到 `mouseDown:`，缩放拖拽无法开始。

## 根因

`lxpf` 自建事件循环，内容区事件不经过 `[NSApp sendEvent:]`，只把「窗口 chrome」事件交回 AppKit。chrome 判定用内容视图 frame 而不是 AppKit 的视图命中测试，导致缩放热区被误判为内容区。

## 改动与效果

`packages/lxpf/ffi/platform.c::lxpf_route_window_chrome_event` 改为对 `g_content_view.superview`（`NSThemeFrame`）调用 `hitTest:`：命中内容视图或其子视图才交给宿主，命中 `NSThemeFrame`（标题栏、交通灯、边缘缩放热区）交回 `[NSApp sendEvent:]`；`superview` 为空时回退原 frame 判定。

修复后从右边缘内侧拖动，窗口宽度 960 → 890；内容区点击、标题栏拖动、交通灯与全屏覆盖窗口路径不变。

## 失败尝试与边界

- 不能靠把内容视图 frame 缩小几像素来避让：内容视图由 `autoresizingMask` 铺满窗口，缩小会露边且影响渲染坐标。
- 不能用固定「距边缘 N px」常量判定：N 取大了会把内容区边缘点击误送 AppKit（内容视图不处理 `mouseDown:`，点击被吞）；取小了仍留死区。`NSThemeFrame hitTest:` 与系统缩放光标使用同一套命中规则，天然对齐。
- 仅 macOS 有效；Linux/Windows 平台层仍为 stub。

## 后续可复用清单

1. 自建 `NSApplication` 事件循环做「chrome / 内容区」分流时，用 `NSThemeFrame hitTest:`（内容视图的 `superview`）判定，不要用内容视图 frame。
2. 现象是「光标形状对但拖动无效」时，先确认事件是否真的送到了设置该光标的视图（这里是 `NSThemeFrame`）。
3. 验证窗口缩放用真实拖拽后对比 `list_windows` 的 `bounds`，不要只看光标形状。
