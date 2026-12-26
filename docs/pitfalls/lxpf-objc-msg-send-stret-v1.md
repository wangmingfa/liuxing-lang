# lxpf macOS x86_64 上 CGRect 返回值误用 objc_msgSend 崩溃（v1）

## 背景与验收目标

`packages/lxpf/ffi/platform.c` 的 macOS 实现全部经 `objc_msgSend` 调 AppKit。Apple Silicon（arm64）上 `cargo test -p lx --test platform_ffi` 与 `lxui::lxpf_window_e2e_presents_lxui_frame` 都通过；换到 x86_64 macOS 后，这两项在窗口创建的第一步就崩：

- `platform_ffi_macos_impl`：`NSInvalidArgumentException: -[LxpfContentView ]: unrecognized selector ...`，栈落在 `lxpf_primary_screen_height`；
- `lxui::lxpf_window_e2e_presents_lxui_frame`：SIGSEGV。

目标：x86_64 macOS 上 `platform_demo` 与 `window_e2e` 跑通（`window_e2e=ok`），arm64 行为不变。

## 测量/复现口径

- 机器：wmf 的 Mac Pro（Hackintosh，x86_64，macOS 26），单屏 1920×1080，`frame=0,0 1920×1080`、`visibleFrame=0,82 1920×968`（`/tmp/probe_screens6.c` 探针）。
- 触发：`./scripts/test-fast.sh` 中 `cargo test -p lx --test platform_ffi`、`--test lxui -- lxpf_window_e2e_presents_lxui_frame`。
- 最小复现：`[NSScreen screens]` → `firstObject` 后对 `primary` 调 `frame` / `visibleFrame`。

## 现象与证据

- `((CGRect(*)(id, SEL))objc_msgSend)(primary, sel_registerName("frame"))` → 进程 SIGSEGV（探针 `/tmp/probe_screen3.c`）；
- 同一处换成 `((void(*)(void*, id, SEL))objc_msgSend_stret)(&r, primary, sel)` → 正常返回 `frame=(0,0,1920,1080)`、`visibleFrame=(0,82,1920,968)`（`/tmp/probe_screen4.c`）。

## 根因

x86_64 SysV ABI 下，返回值超过 16 字节的结构体不走寄存器，由调用方传隐藏返回缓冲区（sret）；ObjC runtime 为此提供 `objc_msgSend_stret(stretAddr, self, _cmd, ...)`。`CGRect` 是 32 字节（4×CGFloat），把它 cast 成 `CGRect(*)(id, SEL)` 调普通 `objc_msgSend`：没传隐藏缓冲，被调方法却按 stret 约定写内存/寄存器，结果不可用——轻则读到垃圾值，重则崩溃或 unrecognized selector。arm64 的 `objc_msgSend` 原生支持任意结构体返回、没有 stret 变体，所以 Apple Silicon 上一直正常。

同文件里其它结构体返回：`CGSize` 16 字节（仍在 rax:rdx 返回）继续走 `objc_msgSend` 没问题，受影响的只有 `CGRect`。

## 改动与效果

`packages/lxpf/ffi/platform.c`（`#ifdef __APPLE__` 段内、`typedef unsigned long NSUInteger;` 之后）新增：

- `typedef void (*lxpf_stret_fn)(void*, id, SEL);`
- `static inline CGRect lxpf_msg_rect(id obj, SEL sel)`：`#if defined(__x86_64__)` 走 `((lxpf_stret_fn)(void*)objc_msgSend_stret)(&r, obj, sel)`，其余架构保留原 `((CGRect(*)(id, SEL))objc_msgSend)(obj, sel)`；
- 把 15 处 `((CGRect(*)(id, SEL))objc_msgSend)(` 全部换成 `lxpf_msg_rect(`（交通灯 `frame`、IME `window frame`、居中 `visibleFrame`/`frame`、`lxpf_set_window_position_raw`、`lxpf_primary_screen_height`、窗口查 frame 等）。

验证（x86_64 macOS 26，用已签名 `lx` + `CC` 包装器手工构建，见「边界」）：

- `platform_demo`：rc=0，窗口 320×480 创建/移动（`set_pos=0`、`pos_after=200,180`）/居中（`centered=true`）/销毁、事件、呈现、字体（`glyphs=5`、`raster ink=346 peak=255`）、剪贴板、无障碍、watch、process、argv、pty 全部输出与 `platform_ffi_macos_impl` 的断言逐项一致；
- `window_e2e`：`present=0 traffic=0 current=0 ... active_ok=true active_null=0`、`window_e2e=ok`；
- 唯一不一致是 `s=window pos=234,140`（测试期望 `120,140`），见下。

## 失败尝试与边界

- **pos 偏移不是补丁引入的，已证实是台前调度**：`/tmp/probe_win5.c` 复现——`initWithContentRect:rect(120,…)` 后 `frame=(120,460)` 正确，`makeKeyAndOrderFront:` 之后 AppKit 把 x 改成 234（+114）；当时 `defaults read com.apple.WindowManager` 为 `GloballyEnabled = 1`（台前调度开着），`set_position(200,180)` 后读回仍是 `200,180`，说明是台前调度对新窗口的摆放，与 ABI 补丁无关。用户把台前调度关掉（`GloballyEnabled = 0`）后复跑 `cargo test -p lx --test platform_ffi` → **ok（1 passed）**，初始 pos 回到 `120,140`。
- arm64 分支表达式与改动前完全一致（仅包进 `#else`），不影响 Apple Silicon；Linux/Windows 不编这段。
- 验证过程中本机（12-26 16:03 起）曾出现短暂系统异常：**未签名可执行文件 exec 后卡死**，`cargo` / `test-fast` 一度跑不了（当时用已签名 `/tmp/lx_signed` + `CC=/tmp/cc_adhoc.sh` 手工构建验证）。异常恢复后已正常补跑：`cargo test -p lx --test lxui -- lxpf_window_e2e_presents_lxui_frame` ok、`cargo test -p lx --test platform_ffi` 在台前调度关闭时 ok；`test-fast` 121 个二进制 5 失败（4 个 TLS 相关为本机只有 Homebrew `openssl@4` 而 `codegen.rs` 只找 `openssl@3` 的环境问题，1 个是台前调度开着时的 `platform_ffi` pos 断言）。

## 后续可复用清单

1. macOS 上 `objc_msgSend` 返回值是结构体：> 16 字节（`CGRect` 等）在 x86_64 必须走 `objc_msgSend_stret`；≤ 16 字节（`CGPoint`/`CGSize`/`NSRange`）可继续用 `objc_msgSend`。
2. 遇到「Apple Silicon 全绿、x86_64 崩在 AppKit 调用」，先怀疑 ABI（stret / 调用覆盖寄存器参数），用几十行 C 探针直接对 `objc_msgSend*` 验证，比在测试里猜快。
3. 统一包一层 `lxpf_msg_rect`，避免以后又新增 `((CGRect(*)(id, SEL))objc_msgSend)` 调用点；grep 该模式应只剩 helper 里的 arm64 分支。