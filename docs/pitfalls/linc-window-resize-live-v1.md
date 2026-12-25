# Linc 拖动窗口尺寸时内容被拉伸/压缩-v1

## 背景与验收目标

Linc 窗口拖动边缘改变尺寸时，窗口内容（侧栏、编辑区文字、状态栏）被整体拉伸或压扁，松开鼠标后才恢复正确比例，体验很差。目标：拖动窗口四边/四角时内容始终按新尺寸正常布局重绘，不出现缩放变形；标题栏拖动、交通灯、全屏、内容区交互不受影响。

## 复现/测量口径

- 机器：macOS（M4 Max，Retina 2×），仓库 `main` 基线 `cc97629`。
- 启动：`./target/debug/lx run packages/linc`（工作区根目录）。
- 复现：`mcp__cua-computer-use__drag` 从窗口右边缘内侧（窗口截图 x≈1362 / 960pt 宽）向左拖 100px，或拖底边/左边/角；`mcp__cua-computer-use__list_windows` 看窗口 bounds，`get_window_state` 看截图；`/tmp/linc-resize.log` 的 `慢图层` 行数可看出拖动过程中是否多次重绘。

## 现象与证据

- 修复前：拖动过程中窗口内文字明显横向压扁（或拉长），松手后一帧恢复；日志只有松手后的一次重绘。
- 根因有两层：
  1. 窗口 chrome 的缩放按下事件交回 `[NSApp sendEvent:]` 后，AppKit 在 `NSThemeFrame` 内部进入 live-resize 跟踪循环（`nextEventMatchingMask` 直到 mouseUp），**宿主事件循环被阻塞**，整个拖动过程拿不到 `EVENT_RESIZE`，无法按新尺寸重绘；
  2. `lxpf_present_frame` 给内容视图 layer 设了 `contentsGravity = "resize"`，窗口 frame 变化时 Core Animation 会把上一帧位图直接拉伸铺满新 bounds，所以看到的就是旧帧变形。

## 改动与效果

均在 `packages/lxpf/ffi/platform.c`：

- **自跟踪缩放会话**：`lxpf_route_window_chrome_event` 对 `NSLeftMouseDown` 先用 `lxpf_resize_edge_at` 判断是否落在四边/四角 4pt 热区（要求点在窗口 frame 内、窗口带 `NSResizableWindowMask`），命中则记录 `g_resize_edge` / 起始 frame / 起始屏幕坐标并吞掉事件，不再交 AppKit；
  `lxpf_wait_event` / `lxpf_poll_event` 在会话期间用 `lxpf_resize_step` 消费 `NSLeftMouseDragged` / `NSLeftMouseUp`：按 `[event locationInWindow]` 换算屏幕坐标（不依赖 `[NSEvent mouseLocation]`，合成事件也能工作），`setFrame:display:YES` 后置 `g_resize_pending` 并返回 `PLATFORM_EVENT_RESIZE`，宿主（linc `app.lx` 的 `EVENT_RESIZE` 分支）随即按新尺寸重绘并 `present_frame_rgba`，实现拖动中逐帧实时布局。
- **事件合并**：`lxpf_resize_step` 处理拖动时用 `nextEventMatchingMask:untilDate:distantPast` 把队列里连续的 dragged 事件合并到最新位置，只重绘一帧，避免慢帧时越拖越滞后；遇到其它事件用 `postEvent:atStart:` 放回队首。
- **不拉伸旧帧**：`lxpf_resize_apply` 在 `setFrame:display:` 前把 layer `contentsGravity` 切到 `"topLeft"`（`lxpf_present_frame` 送新帧时仍设回 `"resize"`，不影响缩放动画等其它路径）；这样改 frame 瞬间旧位图保持原尺寸、不缩放，随后被新帧替换。
- **最小尺寸**：`lxpf_resize_apply` 取 `[window minSize]` 与 120×100 的较大值钳制，左/下边缩放时保持对边固定。
- **外缘热区（第二轮修复）**：AppKit 的缩放光标热区会向窗口外延伸几个点，点在窗口外时 `hitTest:` 返回 nil/`NSThemeFrame`、`locationInWindow` 的 x/y 略超出 frame；原先 `lxpf_resize_edge_at` 的 `0 <= p <= frame` 校验把这类按下判为 edge=0 交回 `sendEvent:`，又落进 AppKit live-resize 跟踪循环导致拉伸。现允许 `LXPF_RESIZE_OUTER=8pt` 的外扩容差（仍排除远在窗口外的异常合成事件），窗口外 1~3pt 的按下同样进入自跟踪缩放会话。
- **热区与光标一致（第三轮修复）**：AppKit 的缩放光标热区并不只是 4pt 边：`NSWindow _getEdgeResizingRects:` 返回 8 个窗口坐标矩形——四边是内侧 3pt + 外侧 4pt 的窄带，四角是 16×16（右下 19×19，含外侧 4pt）。此前 `lxpf_resize_edge_at` 按 4pt 边判定，在角区里离两边 4~16pt 的位置（光标已是斜向双箭头）只判到单边或 edge=0：按在 (w-8, 8) 判 0 被当内容点击，按在 (w-2, 8) 只判 RIGHT 只能改宽，按在 (w-8, 2) 只判 BOTTOM 只能改高，必须精确到 4×4 才能同时改宽高。现 `lxpf_resize_edge_at` 优先调用 `_getEdgeResizingRects:` 逐矩形命中并把触边方向映射成 `LEFT/RIGHT/TOP/BOTTOM` 位（角矩形自然得到双边），与光标显示区域完全一致；方法不可用时回退几何判定（4pt 边、16pt 角、8pt 外扩）。
- 清理：`lxpf_window_destroy` 重置会话状态。

验证（`lx run packages/linc` + cua drag）：

- 右边缘：960 → 890，拖动过程日志出现 20 次逐帧重绘，截图文字比例正常、编辑区按新宽度重排；
- 底边：628 → 563；左边：x 800→850、宽 890→840（右边固定）；顶边：563 → 528（底边固定）；右下角：840×528 → 802×494；
- 拖到极窄时宽度钳制在 120；标题栏拖动仍走 AppKit，不触发缩放。

## 失败尝试与边界

- **只改 `contentsGravity` 为 `topLeft`**：能消除拖动中的拉伸，但 AppKit 跟踪循环期间宿主不重绘，内容在拖动全程停在旧尺寸（缩小被裁剪、放大露底色），松手才更新，体验仍差；必须同时让宿主在拖动中重绘。
- **用 `[NSEvent mouseLocation]` 取当前鼠标**：真实鼠标拖动可用，但 cua 后台合成事件不移动系统指针，`mouseLocation` 不动导致缩放量错误（实测 960→963）；改用事件自身的 `locationInWindow` 换算屏幕坐标后正常。
- **不校验点在窗口 frame 内**：合成/异常事件可能带着窗口号但坐标在窗口外（日志见过 `p=(-801,1004)`），会被误判成左/上边缘缩放；`lxpf_resize_edge_at` 增加容差校验——但容差不能写成 0：AppKit 缩放热区本身外扩几个点，真实鼠标在窗口外 1~3pt 按下时 `p` 就略超 frame，写成严格 `0..frame` 会漏回 AppKit 跟踪循环（第二轮实测 `p=(962.1,346.9)`、`win=960x628` 即此情况）。最终用 `LXPF_RESIZE_OUTER=8pt` 外扩，既覆盖真实外缘热区又排除 `p=(-801,1004)` 这类远距离异常事件。
- 边界：只拦截左键拖动；全屏时内容视图铺满窗口，`inside` 判定先命中内容区，不会进入缩放会话；缩放会话期间其它事件（键盘/滚轮）被忽略（拖动中属可接受取舍），新的鼠标按下会结束会话并按普通事件处理。

## 可复用清单

1. 自绘窗口（layer `contents` 送帧）在 macOS 上出现「拖动时内容变形」：先查 `contentsGravity` 是否 `resize`，再查宿主事件循环是否被 AppKit 的 live-resize 跟踪循环阻塞。
2. 要实时重绘就必须自己跟踪边缘拖动（吞 mouseDown + 在宿主事件循环里处理 dragged/up），每步 `setFrame` 后投递 resize 事件让宿主重绘。
3. 合成事件环境（自动化测试）里不要用 `[NSEvent mouseLocation]`，用事件自带的 `locationInWindow`。
4. 边缘判定要允许窗口外几 pt 的外扩容差（AppKit 缩放光标热区在窗口外也生效），同时用足够大的外扩上限排除远距离异常事件；只校验 `0..frame` 会漏掉窗口外缘的按下。
5. 缩放热区要按 AppKit 的矩形来（`_getEdgeResizingRects:`），不要自己按 4pt 边猜：角热区是 16×16（右下 19×19），远大于边热区；用 4pt 判定会出现「光标是斜向双箭头，但只能拖宽或只能拖高，必须精确到 4×4 才能同时拖宽高」。
