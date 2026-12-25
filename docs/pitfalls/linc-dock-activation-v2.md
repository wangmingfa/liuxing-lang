# Linc 点 Dock 图标回到前台延迟约 1 秒（v2：AppKit 激活事件被丢弃）

## 背景与验收目标

`lx run packages/linc` 启动的 Linc 在 macOS 上点击 Dock 图标后应立刻把主窗口带回前台并激活应用。v1 记录了把 `[NSApp activate]` 换成 `activateIgnoringOtherApps:YES` 的尝试，但用户反馈问题仍在；v2 通过 `LXPF_DEBUG_LOG` 日志定位到真正根因并修复。

## 测量/复现口径

- 机器：本机 macOS（Apple Silicon），Linc 由 `lx run packages/linc` 启动，`lxpf` 的 `platform.c` 在运行时由 `lx` 编译进临时可执行文件。
- 复现：切到 Finder，用 System Events 点击 Dock 的 `Linc` 图标；同时用 `AXMain` / `AXMinimized` / `frontmost` 观察窗口级状态，并开启 `LXPF_DEBUG_LOG=/tmp/linc-dock.log` 记录时间戳。
- 关键日志点：`delegate: applicationShouldHandleReopen`、`bring_front`、`activate_app`、`wait_event: event type=...`、`lxpf_dbg_state`（`appActive`/`keyWin`/`mainWin`/窗口 `vis/key/main/mini`）。

## 现象与证据

修复前点击 Dock 图标，日志显示：

```
... wait_event: event type=13 waited=12ms
... wait_event: system event: appActive=0 policy=0 keyWin=0x0 mainWin=0x0 win=0x... vis=1 key=0 main=0 mini=0
... (约 1 秒后)
... delegate: applicationShouldHandleReopen hasVisible=1
... bring_front: before: appActive=0 policy=0 keyWin=0x0 mainWin=0x0 win=0x... vis=1 key=0 main=0 mini=0
... activate_app: after: appActive=0 policy=0 keyWin=0x0 mainWin=0x0 ...
```

即 Dock 点击后 AppKit 已投递 `NSEventTypeAppKitDefined`（type 13），但 `lxpf_wait_event` 把它直接丢弃；`NSApp` 的 `isActive` 始终为 0、`keyWindow`/`mainWindow` 为 NULL，窗口没有真正成为 key/main。约 1 秒后 reopen AppleEvent 到达才触发 `makeKeyAndOrderFront:`，用户感知为延迟 1 秒。

把 type 13 交回 `[NSApp sendEvent:]` 后，同一操作日志变为：

```
... wait_event: event type=13 waited=13ms
... forward_appkit_event: sendEvent type=13
... delegate: applicationWillBecomeActive
... delegate: applicationDidBecomeActive
... delegate: didBecomeActive: appActive=1 policy=2 keyWin=0x... mainWin=0x... win=0x... vis=1 key=1 main=1
... delegate: applicationShouldHandleReopen hasVisible=1   (7ms 后)
```

窗口在点击后约 0.13s 内成为 key/main 并置前；`AXMain=true` + `frontmost=true` 实测约 0.25s（含 osascript/AX 查询开销）。

## 根因

`lxpf` 自己实现事件循环，只调用 `nextEventMatchingMask:untilDate:inMode:dequeue:` 取事件，但只把鼠标/键盘等事件转给宿主，未把 AppKit 的激活/系统事件（`NSEventTypeAppKitDefined`=13、`NSEventTypeSystemDefined`=14）交回 `NSApp sendEvent:`。AppKit 依赖这些事件更新 `isActive`、`keyWindow`、`mainWindow` 并回调 `applicationWillBecomeActive:`/`applicationDidBecomeActive:`；丢弃后激活状态不更新，只能等约 1 秒后的 reopen AppleEvent 补救。

## 改动与效果

- `packages/lxpf/ffi/platform.c` 新增 `lxpf_forward_appkit_event(event, type)`：type 13/14 统一调用 `[NSApp sendEvent:]` 并返回已处理；`lxpf_wait_event` 与 `lxpf_poll_event` 都在路由窗口 chrome 事件之前调用它。
- 调试日志改为 opt-in：仅当设置 `LXPF_DEBUG_LOG=<path>` 时才写文件并同步 stderr；默认无日志、无额外开销。
- 保留 `LxpfAppDelegate` 的 `applicationDidBecomeActive:` / `applicationShouldHandleReopen:hasVisibleWindows:` 与最小化 `deminiaturize:`。

## 失败尝试与边界

- v1 只改 `activateIgnoringOtherApps:` 不够：`lsappinfo front` 虽然很快切到 Linc，但 `NSApp isActive` 仍为 0、窗口不是 key/main，实际窗口仍要等 reopen。
- 把转发分支只加在 `lxpf_poll_event` 无效：`lxpf_wait_event` 有自己的事件处理路径，不经过 `poll_event`。
- `NSDockTile setLabel:` 会抛 `NSInvalidArgumentException`；`setProcessName:` 不改 Dock 标签（Dock 取可执行文件名），见 `packages/linc/README.md`。
- 非 macOS 平台仍为 stub，不涉及本问题。

## 后续可复用清单

1. 自建 `NSApplication` 事件循环时，`NSEventTypeAppKitDefined`(13) / `NSEventTypeSystemDefined`(14) 必须交回 `[NSApp sendEvent:]`，否则激活状态、key/main window 不会更新。
2. 排查「应用已 front 但窗口不置前」时，同时看 `lsappinfo front` 与 `NSApp isActive`/`keyWindow`/`mainWindow`，不要只看进程级 frontmost。
3. 调试平台激活问题时用 opt-in 环境变量抓时间线日志（`LXPF_DEBUG_LOG`），避免默认刷日志。
4. 最小化恢复先 `deminiaturize:` 再 `makeKeyAndOrderFront:`；还原动画期间 `AXMinimized` 短暂仍为 true，验证时等动画结束。
