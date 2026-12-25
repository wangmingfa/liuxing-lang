# Linc 点 Dock 图标回到前台延迟约 1 秒

## 背景与验收目标

`lx run packages/linc` 启动的 Linc 在 macOS 上点击 Dock 图标后应立刻把主窗口带回前台并激活应用；实测能回到前台，但肉眼可见约 1 秒延迟，目标是与系统应用（Finder）一致、点击后立即置前。

## 测量/复现口径

- 机器：本机 macOS（Apple Silicon），Linc 由 `lx run packages/linc` 启动，`lxpf` 的 `platform.c` 在运行时由 `lx` 编译进临时可执行文件。
- 复现：切到 Finder，再用 System Events 点击 Dock 的 `Linc` 图标，轮询 `lsappinfo front` 直到变回 Linc 的 ASN，记录耗时。
- 基线：同样方式点击 Dock 的「访达」图标，`lsappinfo front` 变为 Finder 的耗时约 0.18–0.20s（含 osascript 调用开销）。

## 现象与证据

- 修复前（`lxpf_activate_app` 优先调用 `[NSApp activate]`）：点击 `Linc` 后 `lsappinfo front` 约 0.50s 才切到 Linc，扣除 osascript 开销仍比 Finder 基线慢约 0.3s；实际手动点击体感约 1 秒。
- 改为始终调用 `[NSApp activateIgnoringOtherApps:YES]` 后：同一脚本测得约 0.18s，与 Finder 基线一致；最小化后点击 Dock 图标恢复并置前约 0.23s（窗口还原动画结束后 `AXMinimized=false`）。

## 根因

`lxpf_activate_app` 原先在 `respondsToSelector:@selector(activate)` 为真时调用 macOS 14 引入的 `[NSApp activate]`。该 API 是协作式激活（cooperative activation），是否立即把应用提到最前由系统决定，可能被延迟；`activateIgnoringOtherApps:` 虽然旧，但仍会立即请求激活。Dock 点击本身已触发 `applicationShouldHandleReopen:hasVisibleWindows:` / `applicationDidBecomeActive:`，延迟来自激活调用而非事件循环（`wait_event` 超时 16ms）。

## 改动与效果

- `packages/lxpf/ffi/platform.c` 的 `lxpf_activate_app` 去掉 `respondsToSelector:@"activate"` 分支，统一调用 `activateIgnoringOtherApps:YES`。
- 保留 `LxpfAppDelegate` 的 `applicationDidBecomeActive:` / `applicationShouldHandleReopen:hasVisibleWindows:`：最小化先 `deminiaturize:`，再 `makeKeyAndOrderFront:` 并激活。

## 失败尝试与边界

- 曾尝试只靠 `setProcessName:` 改 Dock 名称：不影响 `LSDisplayName`（Dock 标签取可执行文件名），见 `packages/linc/README.md` 的命名说明。
- 曾尝试 `NSDockTile setLabel:`：`NSDockTile` 没有该 selector，直接抛 `NSInvalidArgumentException` 崩溃。
- 非 macOS 平台仍为 stub，不涉及本问题。

## 后续可复用清单

1. macOS 上「能激活但慢」先对比系统应用基线的 `lsappinfo front` 耗时，区分脚本开销与真实延迟。
2. 检查是否误用了 macOS 14 的协作式 `activate`；需要立即置前时用 `activateIgnoringOtherApps:YES`。
3. 最小化窗口恢复要先 `deminiaturize:` 再 `makeKeyAndOrderFront:`；还原动画期间 `AXMinimized` 短暂仍为 true，验证时等动画结束。
