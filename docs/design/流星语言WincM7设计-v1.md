# 流星语言 Winc M7 设计-v1

> 状态：设计稿（待作者确认关键取舍后拆批实现），2026-12-23。
> 关联：`docs/design/流星语言Winc复刻设计-v1.md`（M1–M6 已落地）、`.agents/TASKS.md`。
> 范围：Winc 复刻的 M7 阶段——内置终端（PTY）、Vim 模式、SSH remote 后端、插件协议与扩展点。
> 原则：界面仍然优先用 `ui` DSL；只有终端网格等 DSL 覆盖不到的能力才直接调用 `lxui` 绘制 API，
> 并在代码处写明原因、同步设计稿与看板。每一批都要有可运行示例、回归测试和明确边界。

## 1. 目标与非目标

### 1.1 目标形态

- **内置终端**：Winc 内可打开终端面板，启动真实 shell/TUI 程序，支持光标移动、颜色、
  回滚缓冲、窗口尺寸同步、复制粘贴、键盘与 IME 输入。
- **Vim 模式**：可在配置中启用模态编辑，提供 Normal/Insert/Visual/Command-line 等核心模式、
  常用移动/操作符/文本对象/寄存器/重复，复用 Winc 现有文档、选区与撤销事务。
- **SSH remote**：通过系统 `ssh` 连接远端主机，远端工作区文件树、打开/保存、终端和 LSP
  与本地工作区体验一致；不要求用户安装流星语言到远端（文件操作走 SFTP）。
- **插件协议**：外部进程插件通过 JSON-RPC（stdio）注册命令、订阅事件、读写文本与声明装饰，
  插件崩溃不拖垮编辑器；提供 lx 插件示例与 SDK 约定。

### 1.2 非目标（M7 v1）

- 不实现 SSH2 传输层密码学（密钥交换、加密、认证、通道复用全部交给系统 OpenSSH）。
- 不兼容 VSCode 扩展 API，不实现 Vimscript 解释器，不追求 100% Vim 行为兼容。
- 插件 OS 级沙箱：macOS 经 `sandbox-exec`（默认允许但禁网络、禁全局写盘，按 `fs.write` 放开工作区写、未声明 `fs.read` 禁读工作区；插件自身目录仍可读）；Linux/Windows 留待对应平台机制。
- 不在本机实现 Windows ConPTY / Linux 新平台 GUI；平台接口按 POSIX 先行、Windows 留 stub。
- 不实现终端六图（sixel/kitty graphics）、完整鼠标上报协议、远程文件监视（v1 可轮询或手动刷新）。
- 不内置第二套 LSP 客户端：远端 LSP 复用现有 `lsp.lx` 与 stdio 传输，只换执行位置。

## 2. 现状与前置缺口

已具备的基础：

- `lxpf::process` 提供 POSIX 双向管道子进程（`/bin/sh -c`，stdin/stdout 管道，超时读、终止、
  关闭），已支撑 Winc LSP 与 Git；Windows 为 stub。
- `lxpf` 已有 macOS 窗口/事件（键盘、UTF-8 文本、修饰键、鼠标、滚轮、resize、IME）、
  剪贴板、送帧、字体度量与字形光栅，以及图像解码；`ui` DSL 有 `<canvas>`/`<custom>` 等自绘入口，
  `Widget` 支持 `on_paint` 回调。
- Winc 已有 `Document`/`Selection`/`Editing` 事务、键位表 `keys.lx`、命令面板 `palette.lx`、
  `Editor` 动作分发、LSP `lsp.lx`、文件树 `workspace.lx`、预览 `preview.lx` 与窗口壳 `view.lx`。

主要缺口：

| 缺口 | 影响 | 处理批次 | 落点 |
| --- | --- | --- | --- |
| 没有 PTY/伪终端与 `argv` 直启 | 无法跑真实 shell/TUI、无法传窗口尺寸与 Ctrl-C/作业控制；shell 拼接有注入风险 | M7-1 / M7-4 | 新增 `packages/lxpf/pty.lx`、扩展 `process.lx` 与 `platform.c` |
| 没有终端屏幕模型与 VT 解析器 | 不能把字节流渲染成网格、颜色、光标和回滚 | M7-1 | 新增 `packages/linc/terminal.lx` |
| `ui` DSL 没有终端网格控件 | 终端区域需要逐格字形绘制与局部脏区 | M7-1 | 优选用 `<canvas>` + `on_paint` 自绘，缺口记录到 §6 与看板 |
| 文件读写/文件树/LSP 直接走本地 `core::file` | 无法切到远端工作区 | M7-4 | 抽出 `WorkspaceBackend`，新增 `packages/linc/remote.lx` |
| 编辑器没有模态按键状态机 | Vim 模式需要独立模式/操作符/计数/寄存器层 | M7-2 | 新增 `packages/linc/vim.lx`，接入 `Editor`/`app.lx` |
| 没有插件清单、JSON-RPC 宿主与扩展点 | 无法注册第三方命令与装饰 | M7-3 | 新增 `packages/linc/plugin.lx` 与插件示例 |
| `lxpf::process` 只能按 shell 命令启动、阻塞读超时 | 插件/远端通道需要 argv 直启与持续非阻塞泵 | M7-3 / M7-4 | 扩展 `lxpf::process`（`proc_spawn_argv`、非阻塞/小超时读） |

## 3. 方案比较与推荐

### 3.1 PTY 终端

| 方案 | 优点 | 缺点 | 结论 |
| --- | --- | --- | --- |
| A. 复用现有管道子进程 | 零平台改动 | 不是 TTY：无行缓冲/原始模式、无 Ctrl-C 信号与作业控制、无窗口尺寸、TUI 程序不可用 | 不采用 |
| B. `lxpf` 增加平台 PTY FFI + 纯 lx 终端模拟器 | 行为可控、可测试、与 lxpf 薄层定位一致、macOS/Linux 共用 POSIX 路径 | 需要写 VT 子集与网格渲染，平台 C 代码增加 | **推荐** |
| C. 嵌入系统终端应用 | 省模拟器 | 无法嵌入 Winc 面板、无法统一键位/主题/测试，平台差异大 | 不采用 |

**推荐 B，具体设计：**

- `packages/lxpf/pty.lx`（FFI + `platform.c`）：
  - `pty_spawn(argv: &[str], cwd: str, cols: i32, rows: i32): Ptr<()>`：POSIX 用
    `forkpty`/`openpty` + `login_tty`/`execvp`，不经过 `/bin/sh -c`，避免参数注入。
    子进程设置 `TERM`（默认 `xterm-256color`）与 `COLORTERM`，独立进程组。
  - `pty_read(handle, &mut [u8], timeout_ms): i64`（非阻塞/短超时）、`pty_write(handle, &[u8]): i64`、
    `pty_resize(handle, cols, rows): i32`（`ioctl(TIOCSWINSZ)` + `SIGWINCH`）、
    `pty_is_alive`、`pty_terminate`（先 `SIGHUP`/`SIGTERM` 进程组再兜底 `SIGKILL`）、
    `pty_close`、`pty_last_error`。
  - 句柄用 `Ptr<()>`，生命周期调用方管理；Windows 分支先 stub，留 `TODO(win32): ConPTY`。
- `packages/linc/terminal.lx` 纯 lx 模型：
  - 屏幕网格：`TermCell { ch/rune, width, fg, bg, attr }`，主/备用屏、光标位置与可见性、
    回滚环形缓冲（默认上限 5000 行）、选区与滚动偏移。
  - 增量 VT 解析状态机：UTF-8 字节解码、C0（BEL/BS/HT/LF/VT/FF/CR）、ESC 序列（保存/恢复光标、
    索引/反索引、字符集忽略）、CSI（光标移动/定位、擦除行/屏、滚动区、插入/删除字符/行、SGR
    16 色/256 色/真彩色、DEC 私有模式光标/备用屏/括号粘贴/自动换行）、OSC（标题与工作目录，
    其余安全忽略）、UTF-8 宽字符列占位。解析器按块喂入，跨块保留未完成序列。
  - 输出环形写入：终端 `read` 管道（或轮询）把字节喂给解析器，产生脏行列表触发 damage 重绘。
- `view.lx` / `app.lx` 接线：
  - 面板壳、标题栏、标签与状态行用 `ui` DSL；终端网格用 `<canvas>`/`on_paint` 直接绘制
    `Bitmap`（等宽字体度量来自 `lxui`/`lxpf`），原因记录在 §6 与代码 TODO。
  - 键位路由：终端聚焦时优先转发原始按键（Enter/Backspace/Tab/Esc/方向/Home/End/PgUp/PgDn/
    Delete/功能键、Ctrl+A..Z 映射控制字节、Alt 前缀、UTF-8 文本与 IME 提交）；面板切换/关闭与
    复制粘贴快捷键保留；失去焦点恢复 Winc 键位表。
  - 剪贴板：复制选区到系统剪贴板；粘贴按括号粘贴模式包裹；未聚焦或只读模式不转发。
  - 窗口 resize、侧栏/面板开关、字体缩放时调用 `pty_resize` 并重排网格。
  - 命令与配置：新增 `terminal_toggle`/`terminal_new`/`terminal_close`/`terminal_clear` 等 action，
    `keys.lx`/`palette.lx` 同步；配置项 `terminal.shell`/`terminal.scrollback`。
  - 可测试性：`--keys`/无头摘要输出终端行列、标题与屏幕文本快照；`interaction_check` 用
    `sh -c 'printf ...; exit'` 驱动真实 PTY，另用录制字节序列做纯模型回归。

### 3.2 Vim 模式

| 方案 | 优点 | 缺点 | 结论 |
| --- | --- | --- | --- |
| A. 实现 Vimscript 兼容层 | 可复用 Vim 配置 | 范围爆炸，语法/运行时/插件 API 远超 M7 预算 | 不采用 |
| B. 纯 lx 核心模态引擎，复用现有编辑事务 | 可控、可测、与 Winc 选区/撤销/搜索一致 | 只覆盖常用子集，不是完整 Vim | **推荐** |
| C. 内嵌外部 vim/nvim | 行为完整 | 进程/协议复杂，无法直接复用 Winc 事务与主题，依赖外部安装 | 不采用 |

**推荐 B，具体设计：**

- `packages/linc/vim.lx`：`VimState { mode, pending_count, pending_operator, pending_register,
  pending_key, visual_anchor, last_change }` 与 `vim_feed_key(state, editor, key)` 状态机。
- v1 范围（按批递进）：
  - 模式：Normal、Insert、Visual（字符）、Visual Line、Command-line；`Esc` 回 Normal，
    状态栏显示 `NORMAL`/`INSERT`/`VISUAL`/`V-LINE` 与 pending 按键。
  - 移动：`h j k l w b e W B E 0 ^ $ gg G f/F/t/T ; ,`、`%` 括号匹配（括号表内）、
    `{ }` 段落、计数前缀、`:` 行跳转；复用 `Selection` 与 `Document` 光标移动辅助。
  - 操作符与文本对象：`d c y > < =` 配合移动与文本对象 `iw aw i" a" i' a' i( a( i[ a[ i{ a{`；
    支持 `dd cc yy >> <<` 行操作与计数。
  - 寄存器：无名寄存器 + 命名 `"a`..`"z` 与只读寄存器（至少 `"0`/`"`），删除/复制/粘贴 `p/P`。
  - 撤销/重做：接入 Winc 现有撤销事务，一次 Normal 操作合并为一条事务，`u` / `Ctrl+R`。
  - 重复：`.` 重复最近一次改动；搜索 `/ ? n N` 复用 `Editor`/`search.lx` 现有查找。
  - 命令模式最小集：`:w`、`:q`、`:wq`、`:q!`、`:e <path>`、`:s/old/new/[g]`、`:set ...`（仅 vim 开关相关项），
    其余命令明确报“not supported”。
  - Insert 模式回落到现有文本输入、IME、自动缩进、撤销合并逻辑；`Ctrl+[` 等价 `Esc`。
- 接线：配置 `vim.enabled`（默认 false）+ 命令面板 `Vim: Toggle`，`app.lx` 在启用时把按键先送
  `vim.lx`；Normal/Visual 模式消费按键，Insert/Command-line 保留编辑器输入路径；状态栏与命令面板
  显示模式；方向键/Home/End 在 Normal 下按 Vim 习惯映射或不生效需在文档写明。
- 边界：不做多光标、宏录制 `q`/`@`、代码折叠、窗口分屏 Vim 命令、Vimscript、插件；首次实现不做
  块选择（`Ctrl+V`）与替换模式 `R`，登记后续待认领。

### 3.3 SSH remote

| 方案 | 优点 | 缺点 | 结论 |
| --- | --- | --- | --- |
| A. 纯 lx 实现 SSH2 + SFTP 协议 | 不依赖外部程序 | 密码学/协议工作量巨大，安全风险高，远超当前范围 | 不采用 |
| B. 只 shell out `ssh` 执行单次命令 | 实现快 | 文件读写/目录/大文件/并发低效且转义脆弱，无持久工作区语义 | 不采用 |
| C. 系统 OpenSSH + SFTP 子进程 + 远端 PTY/LSP 隧道 | 复用 `~/.ssh/config`、agent、ProxyJump、known_hosts；文件走 SFTP；终端走 `ssh -tt` PTY；LSP 走 stdio | 依赖远端有 sftp-server（OpenSSH 默认）与本地 `ssh`；Windows 支持后置 | **推荐** |

**推荐 C，具体设计：**

- 统一工作区后端 `WorkspaceBackend`（`packages/linc/remote.lx` 或 `workspace.lx` 内抽象）：
  `list_dir`、`read_file`、`write_file`、`exists`、`stat`、`canonicalize`、`spawn_lsp`、
  `open_terminal`；`LocalBackend` 包装现有 `core::file`/`lxpf` 行为，`SshBackend` 实现远端；
  `Workspace`/`Editor`/`Document`/`preview` 通过后端取文件，所有本地路径默认走 `LocalBackend`，
  既有测试不回归。
- `lxpf::process` 扩展：增加 `proc_spawn_argv(argv: &[str]): Ptr<()>`（POSIX `execvp` 直启，
  不经 shell，避免注入）与 `proc_read` 的持续非阻塞/短超时读取；现有 `proc_spawn` 保留兼容。
- SSH 传输与文件协议：
  - 连接：`ssh -T -o BatchMode=yes host` 启动 `ssh -s host sftp` 作为子进程，经 stdio 说 SFTP
    v3 二进制包（INIT/VERSION、REALPATH、STAT/LSTAT、OPENDIR/READDIR/CLOSE、OPEN/READ/WRITE/CLOSE、
    MKDIR/REMOVE/RENAME），实现分块读写与错误码映射（ENOENT/EACCES 等）。
  - 终端：`ssh -tt host` 作为命令跑在 `lxpf::pty`（或直接以 ssh 为 argv 的 PTY 子进程），
    复用终端面板；退出/断线显示明确状态。
  - LSP：通过 `ssh -T host <remote-lsp-command>` 管道复用现有 `lsp.lx` 的 JSON-RPC 帧；
    配置里按语言设置远端 LSP 命令。
  - 认证：优先密钥/ssh-agent；`BatchMode=yes` 用于探测与 SFTP，避免卡在密码提示；
    需要交互认证时提示用户先在本地终端/终端面板登录或配置密钥，不保存任何密码/口令。
  - 断线：SFTP 子进程 EOF/退出后状态置 `disconnected`，正在进行的读写返回错误并提示重连；
    重连由用户命令或打开文件时触发，v1 不做后台自动重连队列。
- 命令/配置与 UI：
  - 配置 `remote.hosts` 或直接从命令行 `linc --remote user@host:/path`；命令面板
    “Connect to Host…”、“Disconnect”；状态栏显示 `SSH user@host:path`；文件树与标题栏显示远端标记。
  - 远程文件保存仍遵守 dirty/外部修改提示；远端预览先把字节读到本地再走现有 `preview.lx` 解码；
    远端文件监视 v1 用打开/保存/手动刷新，不做轮询 watcher（登记待认领）。
- 测试：`fake_ssh`/本地 SFTP 响应脚本驱动解析与错误分支（不依赖网络与私钥）；真实 SSH 手工验证
  记录在 README/设计稿边界。CI 跑纯本地 fake 与协议解析回归。

### 3.4 插件协议

| 方案 | 优点 | 缺点 | 结论 |
| --- | --- | --- | --- |
| A. WASM 沙箱运行时 | 强隔离、跨语言 | 需要引入/实现 WASM 运行时、与 lx 工具链和 FFI 割裂，成本高 | 后续再议 |
| B. 外部进程 + stdio JSON-RPC | 崩溃隔离、语言无关、复用 `lxpf::process` 与 JSON 库、易调试 | 非 OS 级沙箱，插件与用户同权限 | **推荐 v1** |
| C. 进程内动态库加载 | 调用开销低 | 无稳定 lx ABI、崩溃影响主进程、平台 dlopen 缺失 | 不采用 |

**推荐 B，具体设计：**

- 插件包：`.linc/plugins/<id>/plugin.toml`（或用户目录 `~/.linc/plugins/<id>/`），字段：
  `id`、`name`、`version`、`entry`（可执行 + args，相对插件目录）、`activation`（`startup`/`onCommand`/
  `onLanguage`）、`capabilities`（声明需要的宿主能力）、`contributes.commands`（命令 id/标题/分组）。
- 协议：`linc-plugin/1`，JSON-RPC 2.0 over stdio，采用与 LSP 相同的 `Content-Length: N\r\n\r\n`
  帧；启动后 `initialize` 握手（host 版本、工作区根、能力列表），`initialized` 通知后进入服务。
- 宿主 API（v1 最小集）：
  - 插件 → 宿主请求：`commands/register`、`workspace/readFile`、`workspace/writeFile`、
    `workspace/listDir`、`editor/getActiveText`、`editor/applyEdits`（范围 + 新文本，走事务）、
    `editor/setDecorations`（行/范围样式、gutter 标记）、`ui/showMessage`、`status/set`。
  - 宿主 → 插件：`commands/execute(id, args)`、`workspace/didOpen|didChange|didSave|didClose`、
    `editor/didChangeActive`。
  - 装饰模型复用 `lxui` 行样式/span 能力；若缺少可扩展点，按“先补代码处 TODO → 看板 → 下一批”
    处理，不直接塞进 `Editor` 私有字段。
- 生命周期与安全：
  - 插件按 `activation` 惰性启动；请求带超时（默认 2s，可按方法配置），超时返回错误并记录日志；
    进程异常退出标记崩溃、限制自动重启次数并在输出面板提示；`shutdown` 请求 + 退出等待 + 强制终止。
  - 能力声明：宿主在 API 调用前检查 manifest 的 `fs.read`/`fs.write`/`net`/`process` 等声明并拒绝
    未声明能力；macOS 启动时由 `sandbox-exec` 施加 OS 级网络/写盘/工作区读取边界，Linux/Windows 当前仍以能力声明为主。
  - 密钥/环境变量不注入插件；工作区路径按宿主 API 传入。
- 实现与测试：`packages/linc/plugin.lx`（manifest 解析、帧传输、JSON-RPC 路由、命令注册、
  Editor API 桥）；`keys.lx`/`palette.lx` 动态合并命令；示例插件放 `packages/linc/examples/plugin_demo/`；
  `interaction_check`/`plugin_check` 用本地假插件脚本覆盖握手、命令执行、编辑应用、装饰、超时、崩溃。

## 4. 分阶段实施与验收

建议顺序：**M7-1 终端 → M7-2 Vim → M7-3 插件协议 → M7-4 SSH remote**。
理由：终端先补齐 `lxpf` PTY 与 `process` 基础，Vim 是最独立的纯 lx 编辑层，插件依赖稳定的
命令/编辑 API，SSH remote 同时依赖 PTY（远程终端）与进程通道（SFTP/LSP），放最后减少返工。

| 批次 | 内容 | 验收锚点 |
| --- | --- | --- |
| M7-1a | `lxpf::pty` FFI、`platform.c` POSIX `forkpty`/`resize`/非阻塞读、`process` argv 直启与测试 | `platform_ffi`/`platform_demo` 覆盖 PTY 启停、尺寸、读取与退出；macOS 真机跑通 `sh`/`printf` |
| M7-1b | `terminal.lx` 网格模型、VT 解析器、回滚、颜色与选区；纯模型单测 | 录制字节流（SGR/光标/擦除/备用屏/宽字符/跨块序列）断言屏幕快照 |
| M7-1c | 终端面板 `ui` DSL 壳 + `<canvas>` 绘制、键位/IME/剪贴板/滚动/resize、命令与配置、无头摘要与 `interaction_check` | `interaction_check` 真实 PTY 输出、切换/输入/缩放/关闭断言；README/设计稿/看板同步 |
| M7-2a | `vim.lx` 模式状态机 + 移动/操作符/文本对象/寄存器/计数/重复；模型回归 | `vim_check` 覆盖 Normal/Insert/Visual/操作符+文本对象/计数/寄存器/`.`，事务与撤销不回归 |
| M7-2b | Editor/app 接线、模式状态栏、`vim.enabled`、命令模式最小集与搜索 | `interaction_check` 键位路由与 `:w/:q/:s` 断言；未支持命令明确报错 |
| M7-3a | `plugin.lx` manifest + JSON-RPC 传输 + 生命周期 + 假插件脚本；命令/编辑/消息/装饰 API | `plugin_check` 握手、命令、applyEdits、装饰、超时、崩溃/退出回归 |
| M7-3b | 配置/插件发现、命令面板合并、键位/动作接线、示例插件与文档 | `interaction_check`/`linc.rs` 插件命令端到端；README/设计稿/看板同步 |
| M7-4a | `WorkspaceBackend` 抽象、`LocalBackend` 回归、`proc_spawn_argv`、`remote.lx` SFTP 客户端与 fake 测试 | 本地工作区行为不变；SFTP 指令/错误映射/大文件分块读写可断言 |
| M7-4b | `SshBackend` 连接/文件树/打开保存/预览、CLI `--remote`、配置与状态栏 | fake ssh/SFTP 端到端；本地回归全绿；真实 SSH 手工验证记录 |
| M7-4c | 远端终端（PTY 跑 `ssh -tt`）与远端 LSP 隧道、断线提示与文档 | `interaction_check` fake 隧道；真实远端手工验证；边界回写看板 |

每批完成标准沿用仓库约定：实现 + 示例/回归 + 设计稿/README/`PROGRESS.md`/看板同笔提交，六条门禁全绿，
合入本地 `main`（本机无 remote 时不 push），一个任务一个 worktree。

### 实施进展

- **M7-1a（12-23 已落地）**：新增 `packages/lxpf/pty.lx` 与 `platform.c` POSIX PTY 实现（`openpty` + `fork` +
  `setsid`/`TIOCSCTTY`、`argv` 直启、`TERM=xterm-256color`/`COLORTERM=truecolor`、非阻塞读写、
  `TIOCSWINSZ` + `SIGWINCH` resize、`SIGHUP`/`SIGTERM`→`SIGKILL` 终止与回收）；`lxpf::process` 新增
  `proc_spawn_argv`（`execvp` 直启不经 shell）；Linux 链接补 `-lutil`；`platform_demo` 新增 argv/PTY
  真实调用（tty、resize 后 `stty size`、写入读取、cwd/TERM、终止）并由 `platform_ffi.rs` 覆盖。
  剩余：Windows PTY stub 后续待认领。
- **M7-1b（12-23 已落地）**：新增 `packages/linc/terminal.lx` 纯 lx 终端模型与增量 VT 解析器
  （无平台依赖）：`TermColor` 默认/256 色/真彩色、`TermAttr` 粗体等属性、`TermCell`/`TermPoint`/
  `TermSelection`/`Terminal` 网格（宽字符 width 2 + 占位 0）、主备屏、回滚缓冲上限、选区（完整行号
  坐标、跨行 `\n`、宽字符占位不重复）、光标/视口滚动、resize 与 reset；`feed` 增量解析跨块 UTF-8、
  C0（BEL/BS/HT/LF/VT/FF/CR）、ESC（保存恢复/HVP 类、`D/M/E`、`c`、字符集跳过）、CSI（光标定位与
  移动、`J/K/X` 擦除、`@/P/L/M` 插入删除、`S/T` 滚动、SGR 16/256/真彩色与属性、`r` 滚动区、DEC
  私有模式 1/7/25/47/1047/1049/2004）、OSC（0/2 标题、7 cwd 剥离 `file://` host）；自由函数入口
  `terminal_new`/`terminal_feed`/`terminal_resize`/`terminal_screen_lines`/`terminal_screen_cell`/
  `terminal_snapshot_lines`/`terminal_visible_lines`/`terminal_set_selection`/`terminal_clear_selection`/
  `terminal_selection_text`/`terminal_scroll_view`/`terminal_scroll_to_bottom`。`model_check` 新增 8 组
  录制字节流快照回归（基础输出/自动换行/宽字符、SGR、光标与擦除/插入删除、回滚与滚动区、主备屏与
  光标保存/DEC 模式、OSC 与跨块序列、选区/resize/reset、自由函数入口）。
- **M7-1c（12-23 已落地，12-28 更新）**：新增 `packages/linc/terminal_panel.lx` 封装 `lxpf::pty` 会话（默认 shell 按
  `terminal.shell` > `$SHELL` > `/bin/sh` 解析，未显式覆盖时以登录 shell `-l` 启动加载 starship 等用户配置，
  `start/spawn_argv/pump/write_text/write_bytes/paste/handle_key/resize/scroll/select/copy/clear_selection/
  summary/title`），键盘转义覆盖 Enter/Tab/Backspace/Esc/方向/Home/End/PgUp/PgDn/Delete/Ctrl/Alt/IME 提交/括号粘贴；
  `view.lx` 以 `ui` DSL 底部面板呈现终端（当前用 rich-spans 行回退，`<canvas>/on_paint` 位图自绘暂缺并在
  代码留 TODO + 看板登记），状态栏显示 `Terminal`；`app.lx` 接入终端焦点优先的键盘/IME/剪贴板/滚轮/尺寸
  同步/pump 与退出清理；`editor.lx`/`keys.lx`/`palette.lx`/`config.lx` 增加 `terminal_toggle`/`terminal_new`/
  `terminal_close`/`terminal_clear`（`mod+\`` 等）、`terminal.shell`/`terminal.scrollback`、命令面板与菜单；
  `main.lx` 增加 `--terminal`/`--shell`、`Term*` 按键脚本与 `terminal=` 摘要；`linc.rs` 用真实 `/bin/sh` PTY
  覆盖 `echo hi`。
- **M7-2（12-23 已落地）**：新增 `packages/linc/vim_state.lx` 与 `vim.lx`（约 2100 行）实现核心模态引擎：
  Normal/Insert/Visual/VisualLine/Command、计数、移动、操作符 `d/c/y/>/</=`/`dd/cc/yy`、文本对象、寄存器、
  `p/P/x/X/r/u/Ctrl+R/.`、`f/F/t/T/;/,`、搜索 `/ ? n N` 与命令行 `:w/:q/:q!/:wq/:e/:s/:%s/:set vim/novim/...`；
  `app.lx` 非终端时先经 Vim 路由（Insert 仅 Esc 归 Vim）、状态栏 `VIM <mode>`、配置 `vim.enabled` 与 CLI
  `--vim`、`vim_toggle` action/菜单；`examples/vim_check` 覆盖移动/操作符/文本对象/Visual/替换/搜索/写盘；
  `linc.rs` 增加 `--vim --keys Vim:...` 回归。
- **M7-3（12-23 已落地）**：新增 `packages/linc/plugin_state.lx` 与 `plugin.lx`：类 TOML manifest（`id/name/
  version/entry/activation/capabilities` + `[[contributes.commands]]`）、`.linc/plugins` 发现、`proc_spawn_argv`
  启动、`Content-Length` JSON-RPC 帧、initialize/initialized 握手、`commands/register`、workspace 文件 API、
  editor `getActiveText/applyEdits/setDecorations`、`ui/showMessage`、`status/set`、能力声明检查、命令合并到
  命令面板、命令执行等待/超时/崩溃状态、restart/shutdown；`editor.lx`/`app.lx`/`view.lx` 接入插件加载、tick、
  装饰渲染（`[text]`/`●` 警告色）；`examples/plugin_check`（Python 示例插件）端到端覆盖握手、动态命令、
  applyEdits、装饰与 `[info]` 消息；`linc.rs` 增加插件 CLI 回归。
- **M7-4（12-23 已落地）**：新增 `packages/linc/remote.lx`：SFTP v3 二进制客户端（INIT/VERSION/REALPATH/STAT/
  LSTAT/OPENDIR/READDIR/CLOSE/OPEN/READ/WRITE/MKDIR/REMOVE/RENAME、标准 attrs flags 解析、handle hex 编码、
  分块读写）、`remote_parse_target/connect/reconnect/terminal_argv/lsp_command/summary` 与
  `WorkspaceBackend`（Local/SSH 分派）；`editor.lx`/`app.lx`/`main.lx` 接入远端工作区文件树/打开/保存/预览、
  CLI `--remote <target>`/`--ssh-prog`、配置 `remote.hosts`、状态栏 `SSH host:root`/`SSH disconnected`、
  `remote_disconnect`/`remote_reconnect` 与菜单；远端终端以 `ssh -tt` argv 桥接、远端 LSP 以 `ssh <host> <cmd>`
  隧道；`examples/remote_check` 提供可执行 fake ssh（内存 SFTP v3 服务）并覆盖 realpath/stat/list/read/write/
  mkdir/rename/remove/backend/断线重连；`linc.rs` 增加远端 CLI 回归。
  剩余边界：Windows PTY stub；lxui `<canvas>/on_paint` 位图自绘落地后替换终端 rich-spans 回退；Vim 宏/块选择
  与远程文件监视按 §7 待认领；真实远端 OpenSSH 手工验证记录待补（当前由 fake ssh/SFTP 端到端覆盖）。

## 5. 关键接口草案（文字约定）

- `lxpf::pty`：
  - `pty_spawn(argv: &[str], cwd: str, cols: i32, rows: i32): Ptr<()>`
  - `pty_read(handle, out: &mut [u8], timeout_ms: i32): i64`（>0 字节数，0 超时，-1 EOF/错误）
  - `pty_write(handle, data: &[u8]): i64`、`pty_resize(handle, cols, rows): i32`
  - `pty_is_alive(handle): i32`、`pty_terminate(handle): i32`、`pty_close(handle): i32`、`pty_last_error(): str`
- `lxpf::process` 增量：
  - `proc_spawn_argv(argv: &[str]): Ptr<()>`；`proc_spawn(command: str)` 保留。
- `terminal.lx`：
  - `Terminal`、`TermCell`、`TermColor`、`TermAttr`、`TermPoint`、`TermSelection`；
  - `Terminal::new(cols, rows, scrollback)`、`feed(data: &[u8])`、`resize(cols, rows)`、`reset()`、
    `screen_lines`/`snapshot_lines`/`visible_lines`/`line_text`、`cell_at`/`cursor`、
    `set_selection`/`clear_selection`/`selection_text`、`scroll_view`/`scroll_to_bottom`；
  - 自由函数 `terminal_new`/`terminal_feed`/`terminal_resize`/`terminal_screen_lines`/
    `terminal_screen_cell`/`terminal_snapshot_lines`/`terminal_visible_lines`/`terminal_set_selection`/
    `terminal_clear_selection`/`terminal_selection_text`/`terminal_scroll_view`/`terminal_scroll_to_bottom`
    （`terminal_handle_key` 属 M7-1c 面板输入层）。
- `vim.lx`：
  - `VimMode`、`VimState`、`VimResult { handled, redraw, pending }`、
    `vim_feed_key(&mut state, editor, key)`、`vim_toggle`、`vim_status_label`。
- `remote.lx`：
  - `WorkspaceBackend`（或等价结构 + 枚举分派）、`LocalBackend`、`SshBackend`、`SftpClient`；
    `remote_parse_target(text)`、`remote_connect`、`remote_read_file`、`remote_write_file`、`remote_list_dir`。
- `plugin.lx`：
  - `PluginManifest`、`PluginHost`、`PluginCommand`、`PluginDecoration`；
    `plugin_load_all(root)`、`plugin_tick(&mut host, editor)`、`plugin_execute_command`、
    `plugin_shutdown_all`。

> 接口最终以 lx 语法与 sema 实际约束为准；若 lx 缺闭包/泛型/错误处理表达，按仓库规则登记缺口，
> 不引入 `unsafe` 或绕过类型系统的临时方案。

## 6. 平台与 lxui 缺口登记约定

实现期间遇到的新缺口必须同步：

1. 在对应代码位置加 `TODO`（包含原因与目标批次）；
2. 在 `.agents/TASKS.md` 追加/更新待认领行（带现状与验收锚点）；
3. 在本节与 `.agents/TASKS.md` 记一笔；能补回 DSL 的重复用法，下一批补进 DSL。

预计首批登记的缺口：

- `ui` DSL 缺终端/网格控件与等宽逐格绘制能力 → 先用 `<canvas>`/`on_paint`，评估是否补 DSL 标签。
- `lxpf` Windows PTY（ConPTY）与 Unix `forkpty` 之外平台 → stub + 待认领。
- 插件缺少 OS 级沙箱与 WASM 运行时 → 文档明确边界，后续单独立项。
- 远程文件监视、远端终端鼠标上报、Vim 宏/块选择 → M7 v1 之后待认领。

## 7. 风险与回滚

- **PTY 平台代码**：子进程/文件描述符泄漏、僵尸进程、信号处理影响宿主窗口；用 RAII/显式 `pty_close`、
  `waitpid(WNOHANG)` 与 macOS 真机测试兜底，Windows 不编译平台分支之外的代码。
- **VT 解析差异**：非法/未完成序列不得崩溃或越界；解析器按字节流状态机，所有缓冲区有上限，
  宽字符/回绕/备用屏用回归覆盖。
- **SSH 安全**：所有远端命令必须 argv 直启或严格单引号转义，禁止把文件路径直接拼进 shell；
  `BatchMode=yes` 避免卡住；不记录口令/私钥；fake 测试不依赖真实网络。
- **插件**：请求超时、进程崩溃隔离、拒绝未声明能力、插件命令冲突（同 id 后者覆盖需提示）；
  文档明确“非沙箱”。
- **Vim 模式**：默认关闭，开启后按键路由错误会阻塞编辑；Normal 模式下必须有明确模式指示与
  `Esc`/`:` 退出路径，回归覆盖现有非 Vim 输入路径不受影响。

## 8. 里程碑验收清单（M7 完成定义）

- 内置终端能启动真实 shell、显示彩色输出、接收键盘/IME、随窗口缩放调整 PTY 尺寸、复制粘贴与回滚。
- Vim 模式默认关闭开关后不影响原编辑体验；开启后常用 Normal/Insert/Visual/操作符/文本对象/寄存器/
  撤销/搜索可用，未支持命令明确提示。
- 插件示例可注册命令、读取/修改当前文档并设置装饰；超时/崩溃不会拖垮 Winc。
- SSH remote 可连接真实主机打开/保存/浏览文件树，远端终端与 LSP 可用；断线有明确提示与重连入口；
  本地工作区回归全绿。
- 所有新增能力都有 demo/回归、文档与看板记录，剩余边界明确登记。

## 7. 实施进展（12-23 M7 剩余边界收口）

- **终端自绘**：`lxui::paint` 增加 `PaintCmd`/`painter_fill_rect`/`painter_draw_text`/`painter_draw_line`，`Widget::canvas(...).on_paint(...)` 回调后按节点 rect/scale 回放；`packages/linc/terminal_paint.lx` 把可见终端网格按背景/前景色与反显分组绘制并画光标，`view.lx` 终端面板切换为自绘。
- **Vim 剩余边界**：`vim_state.lx` 新增 `VIM_VISUAL_BLOCK`、宏状态与 `vim_status_label` 的 `REC @x`；`vim.lx` 支持 `Ctrl+V` 矩形选择与 `d/y/c`、`q{reg}` 录制、`@{reg}`/`@@`/计数回放（深度上限 32），`vim_check` 新增 `check_visual_block`/`check_macros`。
- **远端文件监视**：`remote.lx` 的 `SftpAttrs` 解析 mtime；`watcher.lx` 新增 `remote_file_stamp`/`remote_tree_signature`/`remote_tree_changed`/`remember_remote_doc`/`reset_remote_watcher`；`document.lx` 新增 `reload_from_remote_text`；`Editor.poll_watch` 在远端会话下轮询树签名与文档 mtime，处理删除、外部修改提示与干净文档重载；`remote_check` 补监视断言。
- **真实 OpenSSH 验证**：新增 `examples/real_ssh_check/`，脚本临时生成主机/客户端密钥并启动仅监听 127.0.0.1 的 `sshd`，经包装后的系统 `ssh` 以真实 SFTP v3 完成连接/读写/列举/目录操作与监视签名校验（`real_ssh_check=ok`）。
- **Windows ConPTY**：`platform.c` 的 `_WIN32` 分支实现 `CreatePseudoConsole`/`ResizePseudoConsole`、管道读写、`PeekNamedPipe` 超时读、进程生命周期与关闭；本机 macOS 只能做非 Windows 语法检查，标注为 Windows 实机待验证。
- **终端鼠标上报与窗口尺寸应答**：`terminal.lx` 解析 DEC 鼠标模式 9/1000/1002/1003 与 SGR 1006、UTF-8 1005、urxvt 1015 编码，新增 `terminal_mouse_report`/`terminal_mouse_enabled`/`terminal_take_replies`；解析 CSI 18/14/21/16 `t` 窗口/单元格尺寸查询与 CSI 5/6 `n` DSR 并写入 `replies`；`terminal_panel_pump` 自动把应答写回 PTY，窗口缩放经 `pty_resize`（本地）或本地 PTY → ssh SIGWINCH（远端）透传。`terminal_panel.lx` 新增 `terminal_panel_spawn_remote` 与 `terminal_panel_mouse_at`（窗口坐标→单元格→上报）；`app.lx` 将终端区域的按下/松开/拖拽/移动/滚轮接 `terminal_panel_mouse_at`（鼠标模式开启时滚轮优先上报，否则本地回滚）；`editor.lx`/`main.lx` 支持 `--remote ... --terminal` 直接启动 `ssh -tt` 终端；新增 `examples/m7_mouse_check/` 与 `linc.rs` 回归。
- **插件 OS 级沙箱**：`lxpf::process` 新增 `proc_sandbox_kind`（macOS sandbox-exec 可用返回 1）与 `proc_abs_path`；`plugin_state.lx` 新增 `plugin_sandbox_profile`/`plugin_sandbox_argv`，macOS 启动插件时包装为 `/usr/bin/sandbox-exec -p <profile> <entry...>`，配置禁网络与全局写盘、仅 `fs.write` 允许写工作区根、未声明 `fs.read` 时禁读工作区根并保留插件目录读权限；`plugin.lx` 在发现插件时记录工作区根，路径经 realpath 规范化为绝对路径。新增 `examples/m7_plugin_sandbox/` 与 `linc.rs` 回归（profile、argv、真实 sandbox-exec 内外读写断言）。
- **终端默认 shell 与多标签（12-28）**：默认 shell 改为 `terminal.shell` > `$SHELL` > `/bin/sh`，未显式覆盖时以 `-l` 登录交互 shell 启动（修复 macOS 只起 `/bin/sh` 显示 `sh-3.2$`、starship 提示符不生效）；抽离公共标签栏控件 `packages/linc/tab_bar.lx`（`TabItem`、自适应宽度、`tab_x_at`/`new_tab_x`/命中、`tab_bar_widgets` 胶囊渲染），编辑器顶栏与终端面板多标签共用；`Editor` 改 `terminals: Vec<TerminalPanel>` + `terminal_active`，支持新建/切换/关闭标签（每标签独立 PTY、后台持续 pump、关闭最后标签隐藏终端岛、关闭非活动标签自动修正活动索引）、标题优先 OSC 标题再回退 shell/ssh 标题；`app.lx` 鼠标标签点击/关闭/加号/悬停与键盘/IME/DEC 鼠标/滚轮路由到活动标签；`main.lx` 扩展 `TerminalTab:<n>`/`TerminalCloseTab:<n>` 与 `terminal_tabs=`/`terminal_active=`/`terminal_title=`；`platform.c` 修复 PTY terminate 竞态（同时向 pid 与进程组发信号 + 有界 WNOHANG 回收，见 `docs/pitfalls/pty-terminate-race-v1.md`）；`linc.rs` 与 `interaction_check::check_terminal_tabs` 补回归。
- **终端文本样式对齐 Winc（12-28）**：`terminal_paint.lx` 改走 `painter_draw_text_styled`：等宽字形族 + `TERM_PAINT_MONO_SPACING=0.4pt`（12pt 等宽 0.6em=7.2pt 补到 7.6pt cell），SGR bold/italic 走 `weight=700`/斜体、下划线/删除线按 cell 逐格画 1px 线（覆盖空格与宽字符整格），宽字符单独按首格列定位；调色板改为 Winc 的 One Dark（底 `#1e2127`、正文 `#abb2bf`，ANSI 0-15 为 `#282c34/#e06c75/#98c379/#e5c07b/#61afef/#c678dd/#56b6c2/#abb2bf` 与亮色档），反显/暗淡/隐藏/256 色/真彩色逻辑保持不变。`interaction_check::check_terminal_text_style` 回归覆盖 One Dark 背景/粗体 cyan/magenta/green、下划线/删除线、`MMMM` 等宽宽度与粗体墨迹多于常规；`lxui::paint` 同步新增 `painter_draw_text_styled`。
- **终端统一背景与滚动修复（12-28）**：终端岛 `<boxed>` 改用 `terminal_paint_bg_color()`（One Dark `#1e2127`），标签栏/内边距/画布整块同底色；移除 `build_terminal_panel` 外层 `<scroll>`（lxui 静态假滚动条），接入自定义纵向滚动条（`SCROLL_HOVER_TERMINAL=7`、`terminal_scrollbar_geom`/`terminal_scrollbar_hit`/`terminal_scroll_region_hit`、`scroll_drag_mode=7`、`terminal_panel_set_scroll`），指针在终端正文时显示、可点轨道跳转/拖动滑块；`scroll.lx::terminal_wheel_lines` 统一平台 `scroll_dy`（向上为正）与终端 `scroll_offset`（0=底部、增大=历史）方向，修复滚轮反向/滚不动。回归：`interaction_check::check_terminal_scroll` 与背景像素断言。
- **终端公共底色 + 滚动条显示 + 提示符延迟（12-28）**：`theme.lx::panel_background(theme)` 统一编辑区/侧栏/Git 日志/终端/浮层卡片底色，`terminal_paint_sync(term, panel_background(theme))` 让终端默认背景与编辑区一致；`set_scroll_hover` clamp 修到 7，`SCROLL_HOVER_TERMINAL` 悬停/滚轮时正常显示滚动条；`app.lx::tick_terminal_pumps` 每帧非阻塞排空 PTY，命令输出后新提示符即时出现（不再等 500ms `WATCH_INTERVAL_MS`）。回归：`interaction_check::check_terminal_scroll`（hover setter 与滑块像素）、`check_terminal_text_style`/`check_terminal_island`（终端与编辑区同 `panel_background`）。
- **仍保留边界**：Windows ConPTY 实机运行验证；`lxpf::process` 的 Windows 分支仍为 stub。

