# 流星语言 lxui 独立悬浮窗口设计-v1

> 状态：设计稿（待作者确认后拆批实现），2026-12-31。
> 关联：`docs/design/流星语言lxui设计-v1.md`、`docs/design/流星语言Winc复刻设计-v1.md`、`packages/lxpf/window.lx`、`packages/lxpf/input.lx`、`packages/lxui/app_runtime.lx`、`packages/lxui/floating_panel.lx`。
> 范围：让 lxpf 能在主窗口之外创建并驱动独立的原生悬浮窗口，让 lxui 能把任意 `ui` DSL / `Widget` 树渲染到这些独立窗口中，并支持单独定位、置顶、显示/隐藏、关闭、焦点/输入与各自的动画/重绘。
> 原则：`floating_panel` 继续表示**窗口内浮层**；新增能力命名为**独立窗口 / 独立悬浮窗口**，不改变现有控件的语义。

## 0. 结论摘要

1. **当前不能，且不是 widget 问题，是 lxpf + lxui 两层都按单窗口写的。**
   - `lxui::floating_panel` / `<floating-panel>` 是窗口内覆盖层，位置被 `floating_gap` 夹在当前窗口内，无法越出窗口边界。
   - `lxpf::window_create` 只创建带标题栏/可缩放的普通 `NSWindow`，且写死全局 `g_main_window`；再次调用会覆盖主窗口记录并重新做应用激活/启动检查。
   - `lxpf` 的 resize、关闭、IME、`g_last_event`、`g_deferred_event` 等状态是全局的；`poll_event(window)` 实际忽略 `window` 参数。
   - `lxui::app_runtime::run_window_loop` 只维护一个 `window` 和一个活动 `RuntimeSlot`（`g_slots[0]`），没有多窗口调度。

2. **目标能力分两层落地**：
   - **lxpf 原生层**：支持创建多个窗口/面板（含无边框、悬浮层级、始终置顶、透明背景、非激活面板、整窗点击穿透），每个窗口有独立的事件、尺寸、关闭、IME、呈现状态。
   - **lxui 运行时层**：引入 `Surface`（窗口绑定的一棵 UI 树）与统一多窗口循环；主窗口和独立悬浮面板可以同时存在、各自构建/布局/绘制/动画，事件按原生窗口句柄路由。

3. **首版不做**：
   - 跨窗口的 widget 拖拽/弹出层（popover/tooltip 跨出所属窗口）不纳入 v1；每个窗口的浮层仍限制在自己的位图/窗口内。
   - 不做每像素点击穿透（只做整窗 `ignoresMouseEvents`）；不做全屏空间独立辅助窗高级行为矩阵（仅提供常用 `collectionBehavior` 预设）。
   - 不把多窗口热重载纳入第一批；热模式先保持主窗口行为，独立窗口在热重载时由应用重建。

4. **macOS 先行**：原生实现先用 `NSWindow` / `NSPanel` + Objective-C runtime；Linux/Windows 保留 API 与 stub，不阻塞上层接口。

## 1. 目标与非目标

### 1.1 目标（v1）

- 主窗口存在时，可在屏幕任意位置（包括主窗口外、其他显示器）创建独立悬浮面板。
- 面板内容可直接使用 lxui `ui` DSL / `Widget` 树，复用主题、布局、绘制、命中和输入逻辑。
- 支持面板基本窗口语义：定位/移动、尺寸、显示/隐藏、置顶、可缩放/固定尺寸、可关闭、最小尺寸、透明背景、整窗点击穿透、非激活显示。
- 支持可选“附着到主窗口”：随父窗口移动/隐藏的附属面板（类似工具窗），默认不附着。
- 主窗口与多个独立悬浮面板能并存，互不阻塞；关闭面板只销毁该面板，不退出应用。
- 提供可查询句柄与生命周期回调，应用可随时更新面板内容、尺寸和位置。

### 1.2 非目标（v1）

- 不做独立的多进程/多窗口应用框架；所有窗口仍在同一 UI 线程、同一 lx 进程。
- 不做跨窗口浮层管理器（例如主窗口的菜单在独立窗口上弹出）；每个窗口的 popup/dropdown 只能在本窗口内绘制。
- 不做窗口分屏、系统标签页（macOS window tabbing）、Mission Control 专属分组、画中画视频等平台高级特性。
- 不做窗口内容拖放跨窗口；不做每个像素 alpha 命中测试（整窗点击穿透足够覆盖 HUD 场景）。
- 不改变现有 `lxui::floating_panel` 的行为与 API。

## 2. 现状与缺口（实测）

| 层 | 现状 | 缺口 |
| --- | --- | --- |
| `packages/lxpf/window.lx` | `window_create(title,width,height,x?,y?)` 返回不透明 `Ptr<()>`；`window_set_position`、`window_show` 无、`window_destroy` 等 | 没有窗口样式/层级/焦点策略/父窗口配置；`window_create` 固定 titled+resizable，创建时强制激活应用并成为 key；单主窗口假设 |
| `packages/lxpf/ffi/platform.c` | 全局 `g_main_window`、`g_window_delegate`、`g_window_w/h`、`g_window_closed`、`g_resize_pending`、`g_ime_*`、`g_last_event` | 多窗口时 resize 通知、关闭、尺寸缓存、IME 预编辑/提交会串窗；`poll_event` 忽略 `window` 参数 |
| `packages/lxpf/input.lx` / `present.lx` | 已有键盘、文本、鼠标、滚轮、resize、IME、整帧/局部帧呈现 | 事件需按窗口归属分发；每窗口独立 IME 会话与呈现清层状态 |
| `packages/lxui/app_runtime.lx` | `g_slots: Vec<RuntimeSlot>` 已存在但所有入口固定用 `g_slots[0]`；`run_window_loop` 只创建一个 `window` | 没有窗口句柄→Surface 映射、多窗口等待/分发/绘制/动画合并 |
| `packages/lxui/floating_panel.lx` | 窗口内浮动面板状态机（拖动/缩放/夹在窗口内） | 不能创建原生窗口，不能越出主窗口 |
| 坐标/多屏 | `lxpf_set_window_position_raw` 按主屏高度换算 | 多显示器时副屏/负坐标需要按 Cocoa 全局屏幕坐标系换算，并处理屏幕切换 |

## 3. 总体分层与职责

```mermaid
flowchart TD
  A["应用 / Linc"] --> B["lxui Surface API：open_floating_panel / update / close"]
  B --> C["lxui MultiWindowController：Surface 表 + 统一事件/帧循环"]
  C --> D["lxui 现有渲染栈：Widget 树 / layout / paint / damage / 主题 / 输入状态"]
  C --> E["lxpf 多窗口 API：window_create_ex / event_poll_any / present"]
  E --> F["platform.c 原生窗口注册表 + NSPanel/NSWindow"]
  D --> G["每 Surface 独立 Bitmap / RuntimeSlot"]
```

**层边界**：

- `lxui` 不直接调用 AppKit/Objective-C；只通过 `lxpf` 公开的窗口、事件、呈现原语接触平台。
- `lxpf` 只负责“窗口存在与平台事件/呈现”，不持有 Widget 树，不理解主题/布局。
- 窗口内浮层（`floating_panel`、popup、tooltip、modal、hud）继续属于 `lxui` 的 Surface 内坐标空间；独立悬浮窗口是另一个 Surface。

## 4. lxpf 原生层设计

### 4.1 新增窗口选项与 API 草案

在 `packages/lxpf/window.lx` 增加扩展 API，保留现有 `window_create` 作为兼容包装（等价于 `kind = MAIN` 的默认配置）：

```text
pub enum WindowKind {
    MAIN
    SECONDARY
    FLOATING_PANEL
    BORDERLESS_HUD
}

pub enum WindowDecoration {
    HIDDEN_TITLEBAR   // 沉浸式：透明隐藏标题栏，内容铺满，仍可系统边缘缩放
    TITLED            // 普通可见标题栏
    BORDERLESS        // 无边框（HUD/自绘标题栏）
}

pub enum FocusPolicy {
    ACTIVATING         // 点击激活应用并成为 key（普通工具窗，默认）
    NON_ACTIVATING     // 点击不激活应用（NSPanel 非激活面板）
    NO_INPUT           // 整窗忽略鼠标与键盘（点击穿透）
}

pub struct WindowOptions {
    kind~: WindowKind = WindowKind::SECONDARY,
    title~: str = "",
    width~: i32,
    height~: i32,
    x~: i32?,
    y~: i32?,
    parent~: Ptr<()>? = None,
    decoration~: WindowDecoration = WindowDecoration::HIDDEN_TITLEBAR,
    resizable~: bool = true,
    movable~: bool = true,
    always_on_top~: bool = false,
    focus_policy~: FocusPolicy = FocusPolicy::ACTIVATING,
    transparent~: bool = false,
    attached_to_parent~: bool = false,
    hidden_on_deactivate~: bool = false,
    focus_on_open~: bool = true,
    min_width~: i32 = 120,
    min_height~: i32 = 80,
}

pub fn window_create_ex(opts: WindowOptions): Ptr<()>
pub fn window_show(window: Ptr<()>): i32
pub fn window_hide(window: Ptr<()>): i32
pub fn window_focus(window: Ptr<()>): i32
pub fn window_is_visible(window: Ptr<()>): bool
pub fn window_set_size(window: Ptr<()>, width: i32, height: i32): i32
pub fn window_set_position(window: Ptr<()>, x: i32, y: i32): i32
pub fn window_set_always_on_top(window: Ptr<()>, on: bool): i32
pub fn window_set_ignores_mouse(window: Ptr<()>, ignore: bool): i32
pub fn window_set_focus_policy(window: Ptr<()>, policy: FocusPolicy): i32
pub fn window_has_focus(window: Ptr<()>): bool
pub fn window_is_main(window: Ptr<()>): bool
```

命名与签名实现时按现有 `lxpf` 风格校正（例如枚举值命名、`~` 默认参数能否跨模块用于 FFI 包装）；对外语义保持不变。

### 4.2 macOS 原生窗口映射

创建统一走 `NSApplication sharedApplication` 一次初始化；**只有首次创建窗口时**执行 `finishLaunching` / 设置激活策略，后续窗口不再重复初始化。`window_create_ex` 按类型选择：

| 配置 | macOS 原生对象与属性 |
| --- | --- |
| `MAIN` | 现有 `NSWindow` + `NSTitledWindowMask & ... & NSFullSizeContentViewWindowMask`，隐藏标题栏、透明标题栏、无分隔线，保持 Linc 现有外观 |
| `SECONDARY` / `FLOATING_PANEL` + `HIDDEN_TITLEBAR` | `NSPanel`（或动态子类 `LxpfPanel`）+ `NSWindowStyleMaskTitled | NSWindowStyleMaskFullSizeContentView | NSWindowStyleMaskResizable`，透明隐藏标题栏；`always_on_top` 时 level=`NSFloatingWindowLevel`（3），否则 Normal |
| `BORDERLESS_HUD` / `BORDERLESS` | `NSPanel` + `NSWindowStyleMaskBorderless`（可叠加 `NSWindowStyleMaskNonactivatingPanel`），`opaque=NO`、`backgroundColor=clearColor`、内容视图 layer 背景透明，按 `transparent` 决定是否透明底 |
| `NON_ACTIVATING` | `NSPanel` 设置 `NSWindowStyleMaskNonactivatingPanel`、`becomesKeyOnlyIfNeeded` 按需；点击不激活应用；键盘输入仅在该面板成为 key 时进入 |
| `NO_INPUT` | `setIgnoresMouseEvents:YES`，可选不成为 key；键盘事件不投递；用于纯显示 HUD |
| `always_on_top` | `level = NSFloatingWindowLevel`；可选预设 `NSStatusWindowLevel` 给更高层 HUD；是否跨 Space 通过 `collectionBehavior` 配置（默认 `CanJoinAllSpaces | FullScreenAuxiliary` 仅用于 HUD，普通工具窗用 `MoveToActiveSpace` 或不设置） |
| `attached_to_parent` | `addChildWindow:ordered:NSWindowAbove`，父窗移动/隐藏时跟随；关闭父窗时自动关闭子窗；`parent == null` 时回落到普通独立窗 |

**必须解决的平台细节**：

1. **动态子类**：`NSWindow` 默认 borderless 不能成为 key；需要为 `NSPanel` 动态创建子类覆盖 `canBecomeKeyWindow`（按 `FocusPolicy` 返回）与 `canBecomeMainWindow`（工具面板返回 NO），避免主窗口失去唯一 main window 语义。
2. **透明窗口呈现**：`setOpaque:NO`、`setBackgroundColor:[NSColor clearColor]`、contentView `wantsLayer=YES` 且 layer 背景透明；`present_frame` 已按目标窗口的 layer 提交，需要确认 `clearColor` 下 RGBA 预乘 alpha 不被窗口背景二次合成覆盖。
3. **窗口阴影**：`setHasShadow:` 可配置；透明圆角面板默认保留系统阴影，`BORDERLESS` 可关闭。
4. **屏幕坐标**：`window_set_position` 的 `x/y` 仍以主屏左上角为原点、y 向下（与现有 Linc/ lxpf 约定一致）。多屏时不能只取主屏高度换算，必须用 `NSScreen` 集合把 lx 坐标转换到 Cocoa 全局底左坐标；屏幕配置变化（`NSApplicationDidChangeScreenParametersNotification`）时刷新缓存/重新夹取可选。`window_set_position` 允许把窗口放到主窗口外，不默认夹回主屏。
5. **窗口层级与激活**：创建非主窗口不修改 `NSApp.mainMenu`，不抢占 key/main（除非 `focus_on_open`）；`window_focus` 才 `makeKeyAndOrderFront:`；`NO_INPUT` 仅 `orderFront:`。

### 4.3 多窗口状态隔离（必须重构的全局状态）

当前 `platform.c` 中以下状态必须从“全局单例”改为“按窗口句柄索引的注册表”（主窗口仍可保留一个快捷指针兼容旧 API）：

| 全局变量/逻辑 | 改造 |
| --- | --- |
| `g_main_window` | 保留为“主窗口”指针；新增窗口表 `LxpfWindowState`（native window 指针 → 每窗状态），`lxpf_window_create` 创建主窗口并登记，`window_create_ex` 创建/登记其他窗口 |
| `g_window_delegate` / `g_resize_pending` / `g_window_w/h` | 改为每窗 state 字段：resize 通知记录到对应窗口；`window_width/height` 按传入句柄读取对应缓存；delegate 回调携带 window 指针 |
| `g_window_closed` / close delegate | 改为每窗 `closed` 标志；主窗口关闭仍映射 `EVENT_QUIT`（退出应用），非主窗口关闭映射新的 `EVENT_WINDOW_CLOSE`（只关闭该 Surface） |
| `g_last_event` / `g_deferred_event` | 改为每窗事件队列或统一事件队列带 `owner_window`；`event_mouse_* / key / text / modifiers` 按当前事件所属窗口返回；不再全局单槽 |
| `g_ime_*`（预编辑/提交/光标等） | 改为每窗 IME 状态；NSTextInputClient 回调（`setMarkedText`/`insertText`/`firstRectForCharacterRange` 等）从 contentView 反查所属窗口并写入对应 state |
| `g_traffic_window` / 交通灯自定义 | 仅对主窗口生效；`window_set_traffic_lights` 传入副窗时返回 -1 或忽略 |
| 首次激活/`finishLaunching` | 增加 `g_app_initialized`，仅首次建窗执行；后续副窗不重置 `g_main_window`、不重新设置 activation policy |
| resize 应用 `lxpf_resize_apply` | 按通知的 window 句柄操作该窗口的 layer/frame，不假设只有主窗 |

窗口销毁：`window_destroy` 从注册表移除、清理 delegate/IME/队列，主窗口销毁触发应用退出流程，副窗销毁只回收该窗口并释放关联的 layer/bitmap 引用（bitmap 归 lxui 所有，lxpf 不持有）。

### 4.4 多窗口事件分发

保留现有单窗口 API 兼容，但新增更适合多窗口的入口：

```text
// 轮询任意窗口事件：返回事件类型，0 表示超时/无事件；
// 通过 event_window() 查询本次事件所属原生窗口句柄（应用级事件可能为 null）。
pub fn event_poll_any(timeout_ms: i32): i32
pub fn event_window(): Ptr<()>
pub fn event_is_app_level(): bool

// 兼容旧 API：只取指定窗口事件；其他窗口的事件缓存到各自队列，不丢弃。
pub fn poll_event(window: Ptr<()>): i32
pub fn wait_event(window: Ptr<()>, timeout_ms: i32): i32
```

实现要求：

- `NSApp nextEventMatchingMask:untilDate:inMode:dequeue:` 取出事件后，读取 `NSEvent.window` 确定所属窗口：
  - 鼠标/键盘/滚轮/IME/resize/close 事件归属具体窗口；事件携带的坐标保持相对该窗口内容区左上角（与现有 lxui 事件一致）。
  - 应用菜单事件（`NSApp` menu action）归属主窗口/应用级，由 `EVENT_MENU` 返回。
  - 窗口失去 key/激活（`NSWindowDidBecomeKey`/`ResignKey`）按窗口记录，`window_is_active(handle)` 查询该窗口自身状态，而不是全局 `NSApp.isActive` 一刀切。
- 非激活面板（`NON_ACTIVATING`）的鼠标点击应正常收到 `mouseDown`/`mouseUp`/拖动事件，但不把 `NSApp` 激活；键盘事件仅在面板成为 key 时投递。
- 每个窗口独立 IME：中文输入法在某面板激活时，只影响该面板的预编辑/提交；切换窗口时取消/提交旧窗口未完成组合（按 macOS 标准 `resignKey` 行为）。
- 主窗口默认行为不变：现有 Linc `poll_event(window)` / `wait_event(window, timeout)` 继续可用；实现上可以走“单窗口过滤视图”。

### 4.5 呈现与窗口属性查询

- `present_frame(window, ...)` / `present_frame_rgba(window, ...)` 已接收窗口句柄，保持按句柄呈现；确保局部覆盖层清理（`lxpf_region_overlay`）按窗口 layer 查找，不误删其他窗口层。
- 查询接口补齐：`window_is_floating(window)` / `window_level(window)` / `window_is_borderless(window)` / `window_is_transparent(window)` 主要供测试与调试断言；生产路径可不用。
- 窗口尺寸查询 `window_width/height`、`window_scale`、`window_x/y` 均按句柄返回各自值；缩放变化时每窗单独产生 `EVENT_RESIZE` 与 scale 更新。

## 5. lxui 运行时设计

### 5.1 Surface 模型

引入 `Surface`（未来可公开类型）表示“一个原生窗口上的一棵 lxui UI”：

```text
pub struct SurfaceHandle {
    pub id: u64,
}

pub struct SurfaceConfig {
    pub title: str,
    pub width: f32,
    pub height: f32,
    pub x: f32?,
    pub y: f32?,
    pub window: WindowOptions,   // 透传 lxpf 配置（原生句柄由 lxui 管理）
    pub theme: Theme?,
    pub focus_on_open: bool = true,
}
```

每个 Surface 拥有独立的：

- `RuntimeSlot`（现有结构拆分）：`InputState`、主题、`width/height/scale`、事件队列、值树/布局树、帧位图、damage/frame cache、动画状态、HUD（若启用）；
- 绑定的原生窗口句柄 `Ptr<()>`；
- 可选关闭回调、tick 回调、构建/事件回调。

主窗口就是 `SurfaceHandle(0)`（兼容现有 `g_slots[0]`），独立悬浮面板是新的 Surface。`RuntimeSlot` 当前已按 Vec 存放，但所有函数写死 `g_slots[0]`，需改为 `slot_by_id` / 遍历所有活跃 slot。

### 5.2 API 草案

在 `packages/lxui/app_runtime.lx` 之外新增 `packages/lxui/floating_window.lx`（或 `surface.lx` + `multi_window.lx`），对应用暴露简单 API：

```text
pub fn open_floating_panel<S: HotState>(
    state: S,
    build: fn(&mut BuildCtx, &mut S, &mut ThemeRuntime): Widget,
    opts: SurfaceConfig,
) -> SurfaceHandle

pub fn open_floating_panel_ex<S: HotState>(
    state: S,
    build: fn(&mut BuildCtx, &mut S, &mut ThemeRuntime): Widget,
    on_event: fn(&mut S, &HostEvent): EventOutcome,
    on_tick: fn(&mut S, i64): TickResult,
    opts: SurfaceConfig,
) -> SurfaceHandle

pub fn update_floating_panel(handle: SurfaceHandle, opts: SurfaceConfig) -> bool
pub fn set_floating_panel_visible(handle: SurfaceHandle, visible: bool) -> bool
pub fn move_floating_panel(handle: SurfaceHandle, x: i32, y: i32) -> bool
pub fn resize_floating_panel(handle: SurfaceHandle, width: i32, height: i32) -> bool
pub fn close_floating_panel(handle: SurfaceHandle) -> bool
pub fn floating_panel_handle(handle: SurfaceHandle) -> Ptr<()>   // 低层互操作/测试用
```

调用时机：必须在主窗口事件循环启动前或在 `on_event` / `on_tick` / build 回调内调用（与主循环同线程）；禁止在子线程直接创建窗口。内部请求先进入待处理队列，主循环在帧边界创建/销毁原生窗口，避免输入回调中销毁自己。

面板内容回调使用与主窗口相同的 `App`/`HotState` 机制：应用可传独立的局部状态类型，也可通过共享的 ID 资源/回调访问主应用状态（v1 提供机制，不强迫共享内存模型）。

### 5.3 统一多窗口事件循环

把 `run_window_loop` 拆成 `MultiWindowRunner`：

1. **等待**：计算所有活跃 Surface 的最短等待时间（含各自动画、tick、HUD），调用 `lxpf::event_poll_any(timeout)`；超时后遍历各 Surface 调 `on_tick`。
2. **分发**：用 `event_window()` 找到对应 Surface；把 lxpf 事件转换为该 Surface 的 `HostEvent`（坐标已是该窗口内容区逻辑坐标），只写入该 Surface 的事件队列；主窗口菜单/全局快捷键仍走主 Surface。
3. **窗口生命周期**：控制台处理 `EVENT_WINDOW_CLOSE` → 关闭对应 Surface（触发 `on_close` 回调；应用可选择先确认再 `close_floating_panel`）；主窗口 `EVENT_QUIT` 保持退出整个应用。
4. **渲染**：对每个需要重绘的 Surface 独立构建/布局/绘制到自己的 `Bitmap`，再 `present_frame_rgba` 到对应原生窗口；某个面板重绘失败/未变化不影响其他窗口。
5. **动画/节流**：各 Surface 独立维护 `animating`/damage/frame cache；HUD 仅主窗口现有逻辑保留，面板默认不启用全局 FPS HUD（可通过独立 Surface 内容自行绘制）。
6. **焦点**：`window_is_active(handle)` 决定该 Surface 的 `InputState` 失焦状态；焦点切换不影响其他 Surface 的滚动/输入缓冲。关闭/隐藏面板后焦点回到主窗口（macOS `makeKeyAndOrderFront` 主窗）。

性能约束：每帧只遍历活跃 Surface（通常 1 主窗 + 1~2 面板）；无输入、无动画的 Surface 不构建/不重绘、不送帧，保持闲置零成本。

### 5.4 面板窗口内容与窗口内浮层

- 独立面板里的 `ui` DSL / `Widget` 树复用现有 `build_view` 管线；`Widget::floating_panel` 只是面板内部的一个可拖动区域，不会变成新的原生窗口。
- 面板内的 popup/dropdown/tooltip 仍被裁剪在面板自己的渲染位图内；当面板尺寸不足以弹出时按现有窗口内规则处理（或应用自行把面板放大），不做跨窗口浮层。
- 面板默认背景使用 `theme.background` / 面板背景；`transparent = true` 时由内容树中不透明区域决定可见形状，`present_frame` 的 RGBA alpha 直接透出桌面（需 §4.2 的原生透明窗口设置配合）。
- 标题栏：v1 不自动绘制独立面板标题栏，交给内容树自绘或使用 `HIDDEN_TITLEBAR` + 拖动区域命中调用 `window_begin_drag(handle)`；如果应用使用 `TITLED` 则显示系统标题栏。

### 5.5 生命周期与状态共享

- 创建顺序：先 `lxpf::window_create_ex` 拿到原生句柄，再注册 Surface（绑定位图/输入/主题），首次显示前完成首帧渲染，避免闪白。
- 关闭顺序：先停止该 Surface 接收事件/绘制，再从运行时表移除，最后 `window_destroy`；关闭回调只调用一次。
- 隐藏（`window_hide`）保留 Surface 状态（输入、滚动、树），再次显示不重建；销毁才释放。应用如需释放可调用 `close_floating_panel`。
- 主题：Surface 可独立传 `Theme`；默认继承应用当前主题；主题切换时主运行时遍历所有 Surface 更新 `ThemeRuntime` 并触发重绘。
- 状态共享：`build` 状态属于各自 Surface；若面板要显示主编辑器状态，建议用现有全局/资源句柄模式传递只读快照或回调，不直接把主 Surface 的 `InputState` 指向两个窗口。Linc 接入时由 Linc 维护 `Editor` 主状态，面板状态保存面板自身的滚动/收起等局部 UI 状态。

### 5.6 热重载边界（v1）

现有 `lx-dev-host` / `HotState` 快照只覆盖主窗口 `g_slots[0]`。v1 设计为：

- 热重载保留主窗口行为不回归；
- 独立悬浮面板在热重载触发时关闭并标记；新模块启动/主应用重建后由应用重新 `open_floating_panel`，不把面板原生窗口/输入状态序列化进快照；
- 后续需要时再把 `SurfaceHandle` 表纳入快照（作为单独的后续批次）。

## 6. Linc 接入预期（验证场景）

先用 Linc 的简单场景做端到端验证，不要求首版就实现所有产品面板：

- 入口：Linc 增加一个调试/演示用命令打开独立悬浮面板（例如“在新窗口打开当前文档只读预览”或“新建独立终端面板”），面板内容由 lxui 树渲染并显示在主窗口外。
- 行为要求：面板可拖到主窗口外任意位置；主窗口继续编辑不卡顿；面板可置顶/关闭；关闭只关面板不退出 Linc；主窗口缩放/移动不强制夹回面板（除非启用 `attached_to_parent`）。
- 状态：面板使用主编辑器文档的只读快照或事件订阅；面板有独立滚动与尺寸状态；不共享主窗口 `InputState`。

## 7. 取舍与待确认问题

| 问题 | 本稿建议 | 说明 |
| --- | --- | --- |
| 是否把独立悬浮窗做成 `floating_panel` 的 `windowed` 模式 | 不做；新增独立窗口 API | 避免改变窗口内浮层面板已有拖动/缩放/命中语义；两者坐标空间不同 |
| `attached_to_parent` 是否进 v1 | 进接口、macOS 用 `addChildWindow` 实现 | 普通悬浮工具窗常用；默认关闭，不影响独立定位 |
| 非激活面板是否默认支持键盘 | 支持成为 key，`NON_ACTIVATING` 只影响应用激活 | 面板内输入框/命令面板可能需要键盘；纯 HUD 用 `NO_INPUT` |
| 透明窗口是否首版支持 | 支持 macOS `transparent` 选项 | HUD/圆角浮窗必需；需真实窗口像素验证 alpha 合成 |
| 多屏坐标转换 | 必须按 `NSScreen` 全局坐标重写 | 否则“窗口外”在多屏/负坐标下不可用 |
| Linux/Windows | 保留 API 与 stub，返回 null/-1 | 与现有 lxpf 平台策略一致，macOS 先行 |

## 8. 分批落地与验收

### 批次 1：lxpf 多窗口基础与窗口配置

- 重构 `platform.c` 的窗口状态为按句柄注册表；补齐 `WindowOptions`、`window_create_ex`、show/hide/focus/size/position/level/ignores_mouse/透明与边框/焦点策略。
- 修复多屏坐标换算；仅首次建窗初始化应用；副窗不抢主窗/不修改主菜单。
- 验收：`lxpf` 示例创建主窗 + 两个独立窗口（一个在主窗外、一个置顶无边框），查询位置/层级/边框/焦点状态，关闭副窗主窗仍存；`window_create` 旧路径无回归。

### 批次 2：lxpf 多窗口事件与呈现隔离

- 新增 `event_poll_any` / `event_window`，把 resize/close/IME/鼠标键盘/滚轮状态改为每窗隔离；`poll_event(window)` 兼容过滤。
- 每窗独立 `present_frame` 与 resize/scale 通知；验证多窗同时送帧不串层、弹窗 resize 只影响自身。
- 验收：lxpf 示例同时在两个窗口注入/接收事件，断言鼠标坐标和窗口归属、关闭事件只到对应窗口、IME 状态互不污染；真实 macOS 冒烟。

### 批次 3：lxui Surface 与独立面板 API

- 拆分 `RuntimeSlot` 多 slot 使用；实现 `open_floating_panel` / `close` / `update` / `visible` / `move` / `resize` 与统一循环。
- 事件按 `event_window` 路由到 Surface；每 Surface 独立布局/绘制/damage/动画/tick；主窗口现有入口继续工作。
- 验收：`packages/lxui/examples/stage8_floating_window/`（离屏渲染断言 + 可运行真实窗口示例），覆盖面板内容绘制到主窗外坐标、输入事件命中、关闭回调、悬浮置顶、透明/点击穿透属性与主窗口并存。

### 批次 4：产品接入与回归

- Linc 接入演示面板；补充 `check-quick.sh` 快检与 `interaction_check`；更新 lxui/lxpf 设计稿与 README。
- 验收：真实 Linc 窗口打开独立悬浮面板并拖到主窗口外、主窗口继续响应输入、关闭面板不退出 Linc、主窗口正常退出。

## 9. 风险与验证要点

- **事件归属错乱**是最大风险：必须在 lxpf 层用真实 `NSEvent.window` 过滤，禁止靠“最后创建的窗口”猜测；每个窗口独立队列/IME/关闭状态。
- **呈现串层/残留**：多窗口各自 layer 的 `present_frame`、局部 overlay、resize 缓存必须全部按句柄隔离；用两个窗口同时动画的像素断言验证。
- **主窗口回归**：本改造会动 `window_create`/`poll_event`/`present_frame` 公共路径，现有 Linc 示例、`window_e2e`、`lxui` 全部回归必须保持通过。
- **非激活/点击穿透**：`NON_ACTIVATING` 与 `NO_INPUT` 需要真实 macOS 窗口验证，不能只靠像素/状态机断言；Qt/CMD 测试在无 GUI CI 上按平台跳过真实窗口冒烟、保留逻辑测试。
- **透明 alpha**：`present_frame` 输出 RGBA；macOS 透明窗口下需验证圆角外 alpha=0 不显示黑边，必要时调整 content layer `backgroundColor`/`opaque` 或预乘处理。

## 10. 实现进度（2026-12-31，批次 1~3 完成）

- **lxpf 原生层**（`packages/lxpf/ffi/platform.c`、`window.lx`、`input.lx`）：窗口状态改为按句柄注册表（最多 32 窗），resize/close/IME/延迟事件/内容视图/尺寸等按窗口隔离；新增 `lxpf_window_create_ex`、`window_create_panel`、窗口属性/控制（show/hide/focus/is_visible/set_size/set_always_on_top/set_ignores_mouse/level/is_main/is_borderless/is_transparent/has_focus/attach_parent）、`lxpf_window_main`，以及 `lxpf_wait_event_any` / `lxpf_event_window`。`NON_ACTIVATING` 面板点击内容区/缩放热区时不再激活应用；主窗销毁或全部窗口销毁时才释放全局 delegate/事件对象。`window_e2e` 已扩展覆盖独立面板创建/属性/附着/隐藏显示/销毁和主窗存活。
- **lxui 多 Surface**（`packages/lxui/app_runtime.lx`）：新增 `FloatingPanelOptions`、`FloatingPanelHandle`（`copy`）、`open_floating_panel` / `_ex` / `_offscreen`、`close/set_visible/focus/move/resize/set_always_on_top/set_ignores_mouse/floating_panel_render_at`。`run_window_loop` 已接入面板 tick/渲染/呈现/事件路由/`EVENT_WINDOW_CLOSE`/resize/退出清理：主窗与面板通过 `wait_event_any` + `event_window()` 区分，面板拥有独立 `RuntimeSlot`/位图/输入/动画状态；自定义渲染路径不再误改主 slot 的 `animating`。
- **验证入口**：`packages/lxpf/examples/window_e2e/main.lx`、`packages/lxui/examples/stage8_floating_window/main.lx`（先跑离屏断言，再启动真实主窗+独立无边框置顶面板，面板 180ms 自动关闭、主窗 900ms 后退出）。`lx check packages/lxpf`、`lx check packages/lxui`、`clang -fsyntax-only -std=c11 packages/lxpf/ffi/platform.c` 通过。
- **批次 4 Go to File 接入（2026-12-31）**：Linc 的 Go to File 已迁移到独立悬浮面板：主窗口通过 `packages/linc/quick_open_bridge.lx` 登记打开/采纳/取消请求，`packages/linc/quick_open_panel.lx` 以自包含状态 + `open_floating_panel_ex` 渲染独立无边框置顶面板（520×470，打开聚焦、可移动），`app.lx` 负责创建/聚焦/消费请求/关闭与主窗口点击关闭；`close_floating_panel` 销毁有焦点面板后恢复主窗焦点。面板启用透明窗口 + alpha 0 主题底色，根卡片按主窗 palette 风格绘制 8pt 圆角/1px 描边/抬亮底色，真实 Linc 窗口验证圆角与透明边缘；回归示例 `packages/linc/examples/quick_open_panel_check` 覆盖圆角外 alpha=0 断言。
- **剩余边界**：Linux/Windows 仍走原有 stub；透明窗口 alpha 合成、多屏坐标、IME 在独立面板中的真实交互尚未做专项真机测试；其他产品面板（项目搜索/Git 日志等）仍为主窗口内浮层。

- **批次 5 Find in Files 接入（2026-12-31）**：Linc 的「在文件中查找 / 替换」迁移到独立悬浮面板：`find_files_bridge.lx` 承载 SHOW/OPEN_HIT/REPLACE_ALL/CANCEL 请求与独立替换结果邮箱，`find_files_panel.lx` 维护自包含搜索/预览/交互状态并以 660×540 透明圆角卡片（`find_files_panel_layout` 铺满）运行在独立 Surface，视图复用 `view/panels/find_files.lx`；`app.lx` 负责创建/聚焦/消费请求/点击关闭与任务取消。回归示例 `packages/linc/examples/find_files_panel_check` 覆盖桥消息、替换结果独立邮箱、打开命中、全部替换二次确认、离屏圆角 alpha 与 Editor 集成。
