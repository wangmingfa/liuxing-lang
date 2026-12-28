# lxpf PTY terminate 竞态卡死（v1）

## 背景与验收目标

Linc 终端改为多标签后，新建标签并立即关闭/退出（无头脚本 `TerminalNew` 后直接清理、GUI 刚点 `+` 又点 `×`）会出现整个进程永久卡住。目标：任何时刻终止任意 PTY 会话都能在有界时间内返回并清理句柄，不阻塞事件循环。

## 复现口径

macOS（Apple Silicon / x86_64 同类）本机，仓库工作树中：

```sh
# 连续 expose 两个终端标签，随后无头清理全部 PTY：第二条新会话会卡死
./target/debug/lx run packages/linc/main.lx -- --headless --shell /bin/sh --terminal --keys TerminalNew
# 超时观察（预期一直不退出）
ps -axo pid,ppid,pgid,stat,command | grep -E 'linc|bash|/bin/sh'
sample <linc_pid> 1
```

`sample` 显示主线程停在 `lxpf_pty_terminate` 内的 `__wait4`，子进程仍以 `?Es (bash)` 存在。

## 现象与证据

- 单标签打开后等待一轮事件循环再关闭正常；`TerminalNew`（fork 后立刻清理）必现。
- 临时在 `lxpf_pty_terminate` 加日志后可见两次 terminate 都进入：第一次收到 `SIGHUP/SIGTERM` 后成功 reap；第二次在 `waitpid(pid, &st, 0)` 永久阻塞。
- 最小化复现：同一进程连续 `openpty/fork` 两个 `/bin/sh`，不等待子进程完成 `setsid` 就调用 `pty_terminate`；第二个子进程尚未建立新会话组，但随后仍 exec 成 shell 存活。

## 根因

`packages/lxpf/ffi/platform.c` 的 POSIX `lxpf_pty_terminate` / `lxpf_pty_close` 只向进程组发信号：

```c
kill(-p->pid, SIGHUP);
kill(-p->pid, SIGTERM);
/* ... 20 次 WNOHANG 轮询 ... */
kill(-p->pid, SIGKILL);
waitpid(p->pid, &st, 0);   /* 阻塞 */
```

`pty_spawn` 的 fork 返回后，子进程需要自行执行 `setsid()` 才会把 pgid 设成自己的 pid。父进程在子进程完成 `setsid` 前调用 terminate 时，`kill(-pid, ...)` 命中不存在的进程组返回 `ESRCH`；若父进程轮询期间未等到子进程建组，`SIGKILL` 同样落空，随后 `waitpid(pid, 0)` 无限等待一个仍在运行的 shell。单标签场景通常隔了用户操作时间，掩盖了竞态；多标签“新建后立即关闭/清理”把它稳定暴露出来。

## 改动与效果

`platform.c` 新增（#ifndef _WIN32）：

- `lxpf_pty_signal(pid, sig)`：同时发 `kill(-pid, sig)`（覆盖 setsid 后的整个前台进程组）与 `kill(pid, sig)`（覆盖尚未 setsid 的直接子进程）。
- `lxpf_pty_reap_wait(p, tries)`：仅用 `waitpid(pid, &st, WNOHANG)` + 10ms 间隔轮询，最多 `tries*10ms`，绝不无限阻塞。

`lxpf_pty_terminate` 先温和信号 + 200ms 有界回收，再 `SIGKILL` + 1s 有界回收（超时仅标记 `reaped` 与退出码 -1，不阻塞 UI）；`lxpf_pty_close` 兜底销毁路径也改为直接信号 + 有界回收。修复后上述复现命令在 1 秒内正常退出并输出 `terminal_tabs=2`；Linc 终端既有 `--shell /bin/sh` 回归与交互检查全绿。

## 失败尝试与边界

- 只把 `waitpid(..., 0)` 改成 `WNOHANG` 不阻塞：不卡死但 `kill(-pid)` 仍落空，子 shell 泄漏成孤儿继续运行。
- 只等待更久再杀：只是降低复现概率，未消除竞态；高负载或测试并行时仍会命中。
- Windows `_WIN32` 分支未改（`TerminateProcess` + `WaitForSingleObject` 自带超时）；本机无 Windows 实机，未做运行验证。
- 极端超时（>1s 仍未回收）后句柄被标记 reaped，理论上可能遗留僵尸到父进程退出；正常 SIGKILL 直接命中 pid 时 100ms 内即回收，此边界仅作防卡死兜底。

## 可复用清单

1. 任何“fork 后子进程再 setsid/exec”的句柄，终止信号必须同时覆盖 pid 与 `-pid`，不能假设子进程已完成 setsid。
2. 清理路径禁止无界 `waitpid(pid, ..., 0)`；用 WNOHANG 循环 + 明确预算，超时走错误/兜底并继续释放资源。
3. 多标签/多会话把“创建即销毁”当作常规路径做回归（无头连续动作），不要只测单会话长期交互。
