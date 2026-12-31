# lxpf

`lxpf` 是流星语言的**平台原语薄层（L0）**：把操作系统的窗口、输入事件、送帧、字体、剪贴板、文件对话框和无障碍能力封装成 lx 可调用的 FFI 接口。它不提供控件、布局或编辑器逻辑，只负责“和系统打交道”。

## 在架构中的位置

```text
应用 / 编辑器（packages/linc）
        │  用 lxui 描述界面、用 lxpf 开窗口收事件
        ▼
packages/lxui（纯 lx UI 框架：Widget / 布局 / 事件分发 / 绘制 / ui DSL）
        │
        ▼
packages/lxpf（平台薄层：FFI 声明 + C shim）
        │  macOS: Cocoa / CoreText / FileManager
        ▼
操作系统
```

- `core/` 是语言标准库（与 GUI 无关），不放窗口和驱动代码。
- `lxui` 的核心布局/绘制保持纯 lx；统一应用运行时 `app_runtime.lx` 直接依赖 `lxpf` 驱动窗口、事件循环和送帧，自建循环的上层（如当前 `linc`）也继续直接使用 `lxpf`。
- `linc` 同时依赖 `lxui` 和 `lxpf`；`lxui` 与 `lxpf` 的 `[[ffi]]`（含 macOS 链接 flags）会被入口包自动递归收集，无需应用重复声明。

## 模块

| 文件 | 职责 |
| --- | --- |
| `window.lx` | 创建/销毁窗口（`window_create` 命名参数带默认值：title/width/height/x/y，x/y 成对可选，不传默认居中；`window_set_position`/`window_x`/`window_y`/`window_center` 动态设置与查询位置；`window_begin_drag` 用最近一次鼠标按下事件启动 macOS 原生窗口拖动（`performWindowDragWithEvent:`，供宿主自绘沉浸式顶栏空白处使用，非 macOS 返回 -1）；`window_resize_dragging(window)` 查询是否处于平台自跟踪边缘缩放拖动（默认为 0/1 状态查询，宿主可自行决定节流；默认统一运行时仍逐帧按新尺寸重绘，不拉伸旧帧）；`window_set_cursor(window, cursor)` / `window_set_cursor_current(cursor)` 设置系统鼠标指针样式（`CURSOR_DEFAULT`/`CURSOR_POINTER`/`CURSOR_TEXT`/`CURSOR_RESIZE_HORIZONTAL`/`CURSOR_RESIZE_VERTICAL`，macOS 通过 `NSCursor` 切换，非 macOS 返回 -1）；`window_set_traffic_lights(window, x, y, spacing)` / `window_set_traffic_lights_current(x, y, spacing)` 设置 macOS 交通灯位置（x/y 为关闭按钮外框左上角、内容区坐标 y 向下，默认 7/6、spacing 20；布局会被记住并在窗口缩放/退出全屏/激活/移动后自动重应用；current 作用于当前主窗口，无主窗口或非 macOS 返回 -1）），查询内容区宽高与 `window_scale`（Retina backingScaleFactor）、窗口激活查询 `window_is_active(window)`（NSApp `isActive` 且窗口 `isKeyWindow` 返回 1，失活/失焦/空窗口返回 0；非 macOS 非空返回 1）、原生全屏查询 `window_is_fullscreen(window)` / `window_is_fullscreen_current()`（macOS 检查 `styleMask & NSWindowStyleMaskFullScreen`，全屏隐藏交通灯时宿主可回收顶栏左侧留白；非 macOS/空窗口返回 0）；`app_set_icon(path)` 设置 macOS Dock 图标（`.icns`/`.png`）；构建 macOS 原生顶栏菜单（`menu_begin`/`menu_add_submenu`/`menu_add_item`/`menu_add_separator`/`menu_end`、`event_menu_action`、`MENU_ACTION_*`/`MENU_MOD_*`） |
| `input.lx` | 事件轮询与等待；键盘键码、UTF-8 文本、修饰键位图、鼠标按下/抬起/拖动/移动、滚轮、窗口 resize、IME 预编辑/提交、原生菜单触发（`EVENT_MENU`）、退出请求（`EVENT_QUIT`：Cmd+Q、关闭按钮、系统退出）；`EVENT_*`、`MOD_*`、`MOUSE_*` 常量 |
| `present.lx` | 把 RGBA8 帧送到窗口（`present_frame` / `present_frame_rgba`），支持只上传动画脏区的 `present_region_rgba`（macOS 覆盖子层，下一次全帧提交自动移除），清屏 |
| `font.lx` | 加载字体、文本宽高、字形数量与字形信息、字形光栅化成 alpha 位图或 RGBA 预乘彩色位图（`font_rasterize_rgba`，用于彩色 emoji） |
| `clipboard.lx` | 剪贴板读写（macOS 为 `public.utf8-plain-text`） |
| `dialog.lx` | 文件打开/保存对话框 |
| `a11y.lx` | 无障碍节点注册与焦点校验 |
| `log.lx` | 即时写 stderr 的日志（`fwrite + fflush`），用于耗时操作进度提示 |
| `image.lx` | 系统图像解码 `decode_image_rgba(data, width, height)`：macOS ImageIO/CoreGraphics 将常见格式（含 VP8 有损 WebP）解成预乘 RGBA8 返回 `Vec<u8>`；其它平台为空（stub） |
| `watch.lx` | 文件监视元数据（`file_mtime_ns`/`file_size`，缺失返回 -1），走 `platform.c` 跨平台 `stat` |
| `ocr.lx` | 系统 OCR `ocr_rgba(data, width, height)`：macOS Vision 对预乘 RGBA8 位图做文字识别，按行返回 UTF-8；其它平台返回空串（运行时 dlopen Vision，无硬链接依赖） |
| `process.lx` | 双向管道子进程（`proc_spawn`/`proc_spawn_argv`/`proc_last_error`/`proc_write`/`proc_read`/`proc_is_alive`/`proc_terminate`/`proc_close`/`proc_sandbox_kind`/`proc_abs_path`），面向 LSP over stdio 与插件/远端通道；`proc_spawn` 走 `/bin/sh -c`，`proc_spawn_argv` 用 `execvp` 直启不经 shell（避免参数注入）；`proc_sandbox_kind` 暴露 macOS sandbox-exec 可用性，`proc_abs_path` 做 realpath；POSIX 实现，Windows 为 stub |
| `pty.lx` | 伪终端（`pty_spawn`/`pty_last_error`/`pty_write`/`pty_read`/`pty_resize`/`pty_is_alive`/`pty_terminate`/`pty_close`），面向 Linc 内置终端；POSIX 用 `openpty` + `fork` + `setsid`/`TIOCSCTTY`，子进程 `execvp` 直启、`TERM=xterm-256color`，非阻塞读写、`TIOCSWINSZ` + `SIGWINCH` 同步窗口尺寸；Windows 分支为 ConPTY（`CreatePseudoConsole`/`ResizePseudoConsole`、管道读写、PeekNamedPipe 超时、TerminateProcess/ClosePseudoConsole 生命周期；Windows 实机尚未验证） |
| `ffi/platform.c` | 所有平台原语的 C shim；macOS 走 Objective-C runtime，非 Apple 平台目前是 stub（`log`/`watch` 元数据等无平台依赖的小工具跨平台可用） |
| `examples/platform_demo/` | 平台原语冒烟示例 |

FFI 约定：字符串和 `Vec<T>` 返回值由 C 侧给出视图或 C 字符串，lx 侧按 FFI 阶段 10/22 口径立即深拷贝；窗口、字体等资源句柄用 `Ptr<()>` 表示，生命周期由平台管理。

## 快速开始

在仓库根目录（先按需 `source env.sh`）：

```sh
# 运行平台原语冒烟示例（macOS 会短暂创建窗口）
./target/debug/lx run packages/lxpf/examples/platform_demo/main.lx

# 相关回归测试
cargo test -p lx --test platform_ffi --test linc
```

在业务包中使用：

```lx
use lxpf::window::app_set_icon
use lxpf::window::window_create
use lxpf::window::window_destroy
use lxpf::window::window_set_position
use lxpf::window::window_center
use lxpf::input::wait_event
use lxpf::input::EVENT_QUIT
use lxpf::present::present_frame_rgba

let window = window_create(title = "Demo", width = 320, height = 200)
// 指定位置（x/y 必须成对；坐标原点为主屏左上角，y 向下）：
// let window = window_create(title = "Demo", width = 320, height = 200, x = Option::Some(100), y = Option::Some(120))
// 运行时动态移动 / 重新居中：
// let _ = window_set_position(window, 200, 180)
// let _ = window_center(window)
let _ = app_set_icon("assets/demo.icns") // 可选：设置 Dock 图标
let ev = wait_event(window, 16)
// ... 渲染得到 RGBA 位图后：
// present_frame_rgba(window, &pixels[..], width, height, width * 4)
let _ = window_destroy(window)
```

## 当前状态与边界

- **macOS**：窗口（`window_create` 默认使用 `NSFullSizeContentViewWindowMask` 沉浸式标题栏：`setTitlebarAppearsTransparent:YES`、`setTitleVisibility:NSWindowTitleHidden`、`setTitlebarSeparatorStyle:NSTitlebarSeparatorStyleNone`，内容视图铺满整个窗口并延伸到标题栏下方，系统交通灯浮在宿主内容左上角；标题文字不显示、无系统标题栏分隔线，窗口拖动由宿主在自绘顶栏空白处调用 `window_begin_drag` 触发原生拖动（沉浸式标题栏下系统仍把内容顶部当原生拖动热区，若顶部有自绘浮层/按钮需接管拖拽，宿主可调用 `window_set_movable_current(0)` 关闭原生标题栏拖动；Linc 即如此，HUD 与顶栏控件拖动不再误拖整个窗口），交通灯/边缘热区仍由 `NSThemeFrame hitTest:` 分流给 AppKit；`window_create` 默认 800×600、按屏幕可用区域 `visibleFrame` 居中，避开菜单栏与 Dock；可传 `x`/`y`（`Option::Some` 成对）指定外框左上角屏幕坐标，运行时用 `window_set_position`/`window_x`/`window_y`/`window_center` 动态设置、查询与重新居中；可拖拽调整尺寸（缩放热区直接取 `NSWindow _getEdgeResizingRects:` 的 8 个矩形（与光标变成缩放箭头的区域一致：边为内侧 3pt + 外侧 4pt，角为 16×16、右下 19×19；回退几何为 4pt 边 / 16pt 角 + 8pt 外扩）由平台自跟踪鼠标拖动：每步 `setFrame:display:` 后投递 `EVENT_RESIZE`；改 frame 前把 layer `contentsGravity` 切到 `topLeft` 保持旧帧原像素尺寸、不拉伸变形，每步 `setFrame:display:` 后投递 `EVENT_RESIZE` 供宿主按新尺寸实时重排重绘（present 新帧时恢复 `resize` 匹配新 bounds）；连续拖动事件合并到最新位置，最小外框 120×100）、HiDPI `contentsScale` 与缩放查询 `window_scale`；窗口激活查询 `window_is_active`（`NSApp isActive` 且 `[window isKeyWindow]`；空窗口为 0，其他平台非空返回 1）、原生全屏查询 `window_is_fullscreen` / `window_is_fullscreen_current`（`styleMask & NSWindowStyleMaskFullScreen`，供宿主判断交通灯是否隐藏）、全局鼠标左键状态 `mouse_left_pressed`（`lxpf_mouse_left_pressed`，macOS 读 `NSEvent.pressedMouseButtons` 左键位，供宿主在窗口外松手丢失 `mouseUp` 时补发释放；其它平台暂恒返回 1）；左键在内容区内按下后进入拖拽捕获态，直到 `mouseUp` 为止即使指针移出内容区/窗口也继续把 `NSLeftMouseDragged`/`NSLeftMouseUp` 投递给宿主（不按 `NSThemeFrame hitTest:` 判 inside 丢掉），拖滚动条、滑块、选区或窗口外松手不再中断；标题栏/交通灯/边框鼠标事件按 `NSThemeFrame hitTest:` 分流给 `NSApp sendEvent:`（含全屏时位于独立 `NSToolbarFullScreenWindow` 覆盖窗口的交通灯事件；缩放热区（含窗口外 4pt 与 16~19pt 角区）命中 `NSThemeFrame`，按下时由 lxpf 自跟踪缩放会话处理，缩放光标与拖拽行为一致），关闭/最小化/全屏/拖动可用；`windowWill/DidEnterFullScreen:` 与 `windowWill/DidExitFullScreen:` 期间合并窗口 resize，过渡结束再投递一次 `EVENT_RESIZE` 供宿主按最终尺寸重绘；交通灯自定义布局在 `windowDidResize`/全屏进出/激活/恢复窗口及 `setFrame` 后重新应用（`NSView` 默认未翻转，API 的 y 从内容顶部向下，平台层按标题栏高度换算，避免 `y=10` 反而上移 4pt））、事件（键盘/文本/修饰键/鼠标/离散滚轮与触摸板精确滚动增量/独立窗口 resize `EVENT_RESIZE`/IME `EVENT_IME` 与 `NSTextInputClient`/原生菜单 `EVENT_MENU`/退出请求 `EVENT_QUIT`）、退出拦截与默认退出（事件循环直接识别 `Cmd+Q` 并转 `EVENT_QUIT`，有/无原生菜单都能退出；`windowShouldClose:` 返回 0 且 `applicationShouldTerminate:` 返回 `NSTerminateCancel`，关闭按钮、Dock/系统退出都只置关闭标志交给 `EVENT_QUIT`，宿主可取消退出保持窗口打开，或确认后清理并 `window_destroy`）、原生 `NSMenu` 顶栏菜单（`NSApp.mainMenu`；`window_create` 在 `sharedApplication` 之前设置进程名以正确显示应用名）、Dock 图标（`app_set_icon` → `NSApp setApplicationIconImage:`）、点 Dock 图标回到前台（事件循环把 `NSEventTypeAppKitDefined`/`NSEventTypeSystemDefined` 交回 `NSApp sendEvent:` 以更新激活态，`NSApplication` delegate 实现 `applicationDidBecomeActive:` 与 `applicationShouldHandleReopen:hasVisibleWindows:`，隐藏/最小化后恢复并置前主窗口）、送帧、字体度量与字形光栅、剪贴板（动态缓冲，上限 16 MiB）、文件对话框、无障碍注册、文件监视元数据（mtime 纳秒 + size）、系统图像解码（macOS ImageIO，供 Linc 有损 WebP 预览）与 OCR（macOS Vision，供 Linc PDF 扫描件预览）均已实现。
- **Linux / Windows**：`platform.c` 的非 `__APPLE__` 分支仍是 stub，按约定在本机暂不做；`lxpf::process` 与 `lxpf::pty` 在 POSIX（macOS/Linux）可用（Linux 链接 `-lutil`），Windows 上 `proc_spawn` 仍为 stub 返回 null，`pty_spawn` 已实现 ConPTY 分支但未在 Windows 实机验证。
- `a11y` 目前只做注册表与索引校验，未绑定 NSACCESSIBILITY/AT-SPI/UIA；其余 macOS 平台事件/窗口/IME 能力已齐备。
- 已知缺口统一记录在仓库 `.agents/TASKS.md`，代码内对应位置保留 `TODO` 注释。

相关文档：`../../docs/design/流星语言lxui设计-v1.md`（§7.23、§7.29、§7.30 等平台层设计）、`../../docs/design/流星语言Winc复刻设计-v1.md`（§6 缺口表）。

`proc_terminate` 对应 C 符号 `lxpf_proc_kill`；lx 内建子进程 API 已占用 `proc_kill` 这个名字，lx 侧导出名因此改用 `proc_terminate`。
- `lxpf::font`：新增 `font_load_weighted(path, weight)`、`font_load_system_ui()` 与 `font_text_ascent(font, text)`，供 Linc 加载 SF Pro Regular / SF Mono Regular 并按基线对齐渲染。


## 事件循环补充

- macOS `lxpf_poll_event` / `lxpf_wait_event` 会把队列里连续到达的同类拖动/移动事件合并，只保留最新位置（`lxpf_coalesce_motion_event`），避免慢帧时滚动条/选区拖拽因事件积压而滞后；非运动事件（如 mouseUp、按键）放回队首保持顺序。

## 独立窗口 / 悬浮面板

- 多窗口扩展（macOS 已实现，其它平台 stub）：`window_create_panel(...)` 或 `window_create_ex_native_wrap(flags = ...)` 创建独立面板，样式位见 `WIN_FLAG_*`（无边框、可缩放/移动、置顶、非激活、透明、点击穿透、附着父窗、失活隐藏、打开聚焦、带系统标题栏、副窗）。
- 窗口控制：`window_show/window_hide/window_focus/window_is_visible/window_set_size/window_set_always_on_top/window_set_ignores_mouse/window_level/window_is_main/window_is_borderless/window_is_transparent/window_has_focus/window_attach_parent/window_main`。
- 多窗口事件：`wait_event_any(timeout_ms)` / `poll_event_any()` 返回任意窗口事件，`event_window()` / `event_owner` 给出事件源窗口；旧 `wait_event(window, timeout)` 仍可用。`EVENT_WINDOW_CLOSE` 表示副窗被原生关闭，宿主负责 `window_destroy`；关闭副窗不会清除主窗口状态。
- 验证：`./target/debug/lx run packages/lxpf/examples/window_e2e/main.lx`（含主窗 + 独立面板属性/附着/显隐/销毁断言）。
