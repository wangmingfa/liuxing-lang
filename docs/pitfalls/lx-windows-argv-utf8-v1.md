# Windows 命令行参数 UTF-8 解码 - v1

## 背景与验收目标

Windows 上 `lx run` 运行编译后的 LX 程序（例如 Linc）时，程序内 `args()` 收到的中文等非
ASCII 参数乱码，导致 `--query 流星` 一类路径/查询参数匹配失败。目标是让 `args()` 在
Windows 与 POSIX 一样给出 UTF-8 字符串，且不改变入口的 `main(int argc, char **argv)`
形态与 Linux/macOS 行为。

## 现象与根因

- 生成的 C 入口是 `int main(int argc, char **argv)`；Windows CRT 传入的 `argv` 使用进程
  ANSI 代码页（中文 Windows 为 GBK/CP936），并不是 UTF-8。
- 运行库 `lx_args_capture` 原先直接保存 `argv + 1`，`lx_arg_at` 再按字节 `strlen` 包成
  `lx_str`；于是 `str` 里的字节不是合法 UTF-8，中文/emoji 参数全部损坏。
- 根因在运行时入口参数捕获层，与语言语义、GC 或代码生成字符串表示无关。

## 改动

- `crates/lx/src/codegen.rs` 的 `lx_args_capture`：
  - Windows 分支忽略 ANSI `argc/argv`，改用
    `GetCommandLineW()` + `CommandLineToArgvW()` 取宽字符参数；
  - 跳过 `wargv[0]` 程序名，对每个用户参数用
    `WideCharToMultiByte(CP_UTF8, 0, ws, -1, ...)` 转成 NUL 结尾的 UTF-8 缓冲；
  - 转换后的 `char **` 保存在进程生命周期静态变量中，`args()` 取 `lx_str` 视图的口径不变；
  - POSIX 分支保持原 `argv + 1` 零拷贝视图。
- Windows 生成代码增加 `#include <shellapi.h>`，`buildcfg.rs` 为 Windows 链接补
  `-lshell32`（`CommandLineToArgvW` 所在库）。
- 测试：`crates/lx/tests/args_cli.rs::unicode_program_args_preserve_utf8` 覆盖普通与
  `--split` 模式下的中文、空格、`--flag` 与 emoji 参数；codegen 单测断言生成 C 包含宽字符
  命令行解析与 UTF-8 转换；`buildcfg` 单测断言 Windows 链接参数含 `-lshell32`。

## 失败尝试与边界

- 不在 `lx_arg_at` 里按需转码：`args()` 每次调用都会重复转换且需要一个稳定的缓存；
  启动时一次转换并与 POSIX 一样给进程生命周期视图更简单。
- 不改成 `wmain`：会改变所有生成程序入口签名，且现有入口/测试/工具链都按 `main` 约定；
  在 `main` 内直接读宽字符命令行即可。
- 未在本地 macOS 实机跑 Windows 二进制；Windows 侧由新增 `args_cli` 用例在 CI Windows job
  验证，需确认 MinGW/clang 能解析 `shellapi.h` 并链接 `-lshell32`。

## 后续可复用清单

1. Windows 生成的 C 程序需要非 ASCII 文本时，优先从宽字符 Win32 API 取数据再转 UTF-8，
   不要相信 ANSI `argv` / 默认代码页字符串。
2. 给 Windows 链接新增系统 DLL 时，同步在 `buildcfg.rs` 的 Windows `ldflags` 加对应库，
   并补单测防止只在本机 macOS/Linux 通过。
3. 跨平台参数行为变更至少同时测普通模式与 `--split` 模式，因为运行库/入口在两个链接形态中
   的落点不同。