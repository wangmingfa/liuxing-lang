# Linc 终端底色不一致 / 滚动条不显示 / 命令后提示符延迟 v1

## 背景与现象

在 v1（`linc-terminal-scroll-v1.md`）把终端底色改为 One Dark `#1e2127`、接入自定义滚动条与每帧滚轮方向修复后，用户继续反馈三件事：

1. 终端正文底色仍和编辑区不一致（编辑区是主题面板底色 `#252529` 左右，终端是偏蓝的 `#1e2127`）；希望抽一个公共背景色变量，所有面板共用。
2. 终端已经能滚动，但滚动条始终不显示。
3. 在终端里执行命令，日志打印结束后约半秒才出现新的 shell 提示符。

## 根因

- **底色分裂**：`view.lx::island_background(theme)` 只给编辑器/侧栏/Git 日志岛用，而 `terminal_paint.lx` 用固定常量 `#1e2127` 填画布；两套底色各写各的，终端必然和编辑区不同。
- **滚动条不显示**：`Editor.set_scroll_hover` 的 clamp 仍是 `6`，而终端滚动条区域 `SCROLL_HOVER_TERMINAL=7`；`scroll_hover_region_at` 对终端正文返回 `7` 后被夹成 `6`，`build_shell` 的渲染条件 `scroll_hover == 7 || scrollbar_hover == 7` 永远不成立（`set_scrollbar_hover` 已改成 7，但只有恰好按在隐形滑块上才会变 7）。所以滚轮能改 offset、画布重绘，但 hover 滚动条永远不画。
- **半秒延迟**：`linc_on_tick` 只在 `now_ms - last_watch_ms >= WATCH_INTERVAL_MS`（500ms）分支里调用 `tick_services`，而终端 PTY 的 `terminal_panel_pump` 在 `tick_services` 里。按键时 `terminal_panel_pump(..., 25)` 只读取 25ms 内到达的数据；starship 提示符通常在命令输出之后才写 PTY，于是要等下一次 500ms 文件监视 tick 才被读出来。

## 改动

- `theme.lx` 新增 `panel_background(theme: &Theme)`：`theme.surface.mix(&theme.foreground, 0.03)`；`view.lx` 删除私有 `island_background`，编辑器/侧栏/主岛/Git 日志岛/终端岛/快捷打开/LSP/设置卡片统一用它；`terminal_paint_sync(term, bg: Color)` 由 `build_terminal_panel` 传入 `panel_background(theme)`，默认格背景、反显前景与画布填充都用该 `snap_bg`。
- `editor.lx::set_scroll_hover` clamp 提升到 `7`（与 `set_scrollbar_hover` 一致）；终端悬停/滚轮触发 `SCROLL_HOVER_TERMINAL` 后即可画出滑块。
- `app.lx` 把终端 pump 从 `tick_services` 拆成 `tick_terminal_pumps`，在 `linc_on_tick` 每帧（tick 间隔 15ms）非阻塞调用，后台标签一并排空；文件监视/插件服务仍保持 500ms 节奏。
- 回归：`interaction_check::check_terminal_scroll` 新增 `set_scroll_hover(7)` 不被夹成 6 及悬停前后滑块像素必须变化的断言；`check_terminal_text_style` / `check_terminal_island` 改为断言终端整岛、编辑区空白处均等于 `panel_background(theme)`。

## 失败尝试与边界

- 仅改画布填充色而未抽公共函数：下一次调主题或改面板底色仍会漂移，因此统一收进 `theme.lx::panel_background`。
- 把整个 `tick_services` 提到每帧：插件 tick/文件轮询/会话检测会跟着高频跑，放大无关开销且改变既有调度语义，只把终端 PTY pump 拆出来每帧排空。
- `terminal_panel_pump` 的 `loop` 本身已读至 EAGAIN；问题不在单次读字节数，而在调用频率（500ms vs 15ms）。

## 可复用清单

- 自定义 hover 区域新增枚举值（7/8/…）时，检查所有 `set_*_hover` 的 clamp 上限，并写 setter 断言而非只测几何/命中函数。
- 任何“异步输出要等半秒”的现象先查是否被 `WATCH_INTERVAL_MS=500` 之类的低频服务 tick 门控。
- 面板底色统一走 `theme.lx::panel_background(theme)`，不要在画布或私有 helper 里写死颜色/另算 mix。
- 回归要同时断言：公共底色取值、编辑区与终端像素相等、hover setter 返回值、setter 后的渲染像素变化。
