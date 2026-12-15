---
title: 流星语言 FFI 设计 v1
summary: "给出 lx 对接 C 库（C FFI）的完整设计骨架：语法/属性形态（extern \"c\" + 符号重命名 + 所有权契约）、C99 ABI 类型映射表、所有权与借用契约的落地边界、作为前置基建的跨平台与目标差异化编译配置（target 选择优先级、cfg 谓词 + base/per-target 分层、缓存键、编译器方言、按 OS/架构差异的全维度清单）、DESIGN §24 三个待定项，以及必须作者拍板的问题与分期落地路径。本稿只做设计，不含实现。"
doc_version: 1
status: 设计稿（待评审，不含实现）
date: 2026-12-15
related: 流星语言资源、异步与并发设计规范-v1.1.md §7.5/§17.2、流星语言系统接口分层设计-v1.md、DESIGN.md §24、.agents/TASKS.md FFI 条（P3）
language: zh-CN
---

# 流星语言 FFI 设计 v1

> 本文件是**设计稿**，只回答「FFI 怎么做、先定什么、哪些要拍板」，不改语法、不改语义、不动代码。
> 文中的 Liuxing 片段一律标 `text`，C 片段标 `c`，TOML / JS 片段各自标注，都不参与 `lx check` 的编译校验（门禁会跳过没有 `lx` 围栏的文件）。
> 现状基线：本轮实测于 `main` HEAD `230cdcc`；文中的条数、参数位置、flag 取值都是当次读数，仓库与 MoonUI 都会变，实现前请重新核。
> 定位：本稿承接「系统接口分层设计 v1」明确留给 FFI 的位置（该稿第 149 行「本稿只定句柄归属；ABI/所有权/线程注册另立设计稿」）。

## 0. 结论摘要

1. **FFI 的前置基建是构建配置，不是 `extern` 声明。** lx 的 cc 调用把 `-std=c99 -O1 -pthread`（编译）与 `-lm`（链接）写死在 `main.rs` 的 4 处，`CC` 只能换编译器、换不了 flag；manifest 里没有任何 target/platform/flags 字段。跨平台 FFI 一进来，这份硬编码立刻撑不住——macOS 要 `-framework`，Linux 要 `pkg-config`/`-lgtk-4`，Windows 要 `.lib` 与 MSVC 方言。**先把「target 选择器 + 分层配置合并」做出来，再谈 extern**，否则每个平台后端都得改一遍编译器调用。
2. **语法贴 MoonBit 蓝本，但收敛成属性体系。** `extern "c" fn f(a: T) -> R = "symbol"` 的重命名形态解决 C 符号污染，`#borrow(path)/#owned(path)` 解决「C 侧只借用不保存指针」的契约——后者是 MoonUI 实测 452 处 `#borrow`、32 处 `#owned` 的高频需求，正好补 lx 保守借用检查缺的「人给编译器补信息」出口。建议统一收敛进已有的 `#[ffi(...)]` 属性体系，而不是新造注解语法。
3. **ABI 映射表是核心交付物，且大部分是现成的。** lx 后端本就吐 C99，整数是定宽 `intN_t`，字符串是 `lx_str { const char *data; int64_t len; }`（首尾都能对上 MoonUI 的 `Bytes + len` 分开传）。真正要拍板的是 bool 的表示、字符串是拆两段还是传整个结构、以及 `*T` 的所有权标注。
4. **三条已定案护栏不能推翻**：外部库内存不属托管堆、必须 `defer` 释放（DESIGN §24.6）；FFI 指针默认不 `share`，跨线程要 `unsafe share` 显式担责（资源规范 §17.2）；持有裸指针的类型必须在类型文档声明所有权且 `drop()` 只释放一次（§7.5）。
5. **分期落地**：阶段 0 构建配置基建（前置）→ 阶段 1 只做 C99 声明生成 + 符号重命名 + 标量 ABI（跑通 `printf`/`getpid`）→ 阶段 2 字符串/指针 ABI + 所有权注解 → 阶段 3 闭包交互 + 线程注册 + 函数指针兼容（DESIGN §24 三个待定）。先验证通路，难的所有权/回调后置。
6. **成本判断**：TASKS.md 标「大」。标量通路成本低（后端已是 C99），成本几乎全在「配置基建 + sema 所有权契约 + codegen 全调用点按名重排」三块；闭包/线程/回调是另一个量级，别和前两阶段捆绑。

## 1. 现状与护栏

### 1.1 lx 代码现状（实测锚点）

| 层 | 现状 | 位置 |
| --- | --- | --- |
| 词法 | 无 `extern` token（`keyword()` 全表无此关键字） | `crates/lx/src/lexer.rs` |
| AST | `Param { name, self_kind, is_mut, ty }`，无 default、无所有权注解字段 | `crates/lx/src/ast.rs:79` |
| 语义 | 用户函数调用唯一 arity 检查 `args.len() != params.len()`；无默认参数、无按名匹配 | `crates/lx/src/sema.rs:5800` |
| 代码生成 | 所有调用点按位置发射 `for (i, a) in args.iter().enumerate()`，函数/方法/闭包/关联函数十几处 | `crates/lx/src/codegen.rs`（多处） |
| manifest | `Manifest { name, version, kind, lib_path, bins, deps }`，**无 target/platform/flags 字段** | `crates/lx/src/manifest.rs:94` |
| 构建 | `CC` 环境变量默认 `cc`；`-std=c99 -O1 -pthread` / `-lm` 硬编码在 4 处命令拼接；平台分支只有 `cfg!(windows)` 补 `.exe` | `crates/lx/src/main.rs:670,719,723,990,1713,1953` |
| 字符串表示 | `typedef struct lx_str { const char *data; int64_t len; } lx_str;` | `crates/lx/src/csplit.rs:468` |
| 编辑器语法 | `extensions/tree-sitter-lx/grammar.js` 需同步扩展 | `extensions/tree-sitter-lx/` |

结论：**没有 extern 生成路径**（印证 TASKS.md 条目），但后端吐 C99 意味着声明生成这一层几乎不需要新基建。

### 1.2 已定案护栏（不要推翻）

- **外部内存归属**：DESIGN §24.6——外部库分配的内存不属于托管堆，必须在 `defer` 中释放，不能依赖 GC。
- **指针 share**：资源规范 v1.1 §17.2 / 决议 C-13、C-15——FFI 指针（`*T`、`*mut T`、外部句柄、fd 的裸整数句柄）默认不 `share`；跨线程要 `unsafe share` 显式声明，作者承担全部安全责任。
- **裸指针所有权**：资源规范 §7.5——持有裸指针并自行释放的类型必须在类型文档中声明所有权，`drop()` 中保证指针全程有效、无别名可变访问、只释放一次。
- **线程注册**：DESIGN（§999 附近）——通过 FFI 或外部库进入 lx runtime 的线程需要明确的注册机制；阻塞在 FFI/外部 I/O 的线程要走 `lx_gc_blocking_enter()` / `lx_gc_blocking_exit()`，避免 GC 无限等待（§1057、§1589）。
- **错误模型**：`Result` 为主（`panic` 是成对便利入口），FFI 调用失败如何映射回 `Result` 需与这条一致。

### 1.3 MoonUI 蓝本实测（当次数值）

MoonUI 全库（1173 个 `.mbt`）：

| 构造 | 次数 | 用途 |
| --- | --- | --- |
| `extern "c"` 声明 | 926 | 绑定 native 后端 C 函数 |
| `#borrow(path, …)` | 452 | 声明 C 侧只借用、不保存指针 |
| `#owned(path)` | 32 | 声明转移所有权给 C 侧 |

典型形态（来自 `backends/native-macos/scaffold.mbt`）：

```moonbit
#borrow(title, key)
extern "c" fn c_send_key_in_window(
  title : Bytes, title_len : Int32,
  key : Bytes, key_len : Int32,
  mods : Int32, down : Int32,
) -> Int32 = "moonui_native_send_key_in_window"
```

三个可借鉴点：
1. **符号重命名**（`= "symbol"`）：C 侧统一加前缀 `moonui_native_*`，避免污染全局符号。
2. **借用契约**（`#borrow`）：声明「C 侧只借用、不保存指针」，于是能安全递出 `&str` 底层缓冲而不转移所有权——补 lx 保守 NLL 缺的「人补信息」出口。
3. **字符串拆两段**（`Bytes + len`）：C 侧收 `char*` 长度对，和 lx 的 `lx_str {data, len}` 天然对齐。

**MoonUI 的构建配置反向教训**（`prebuild-link.js` 头注，血泪记录）：
- flag 不顺 import 传，导致每个执行壳都抄一份 `cc-link-flags`——配置要能分层继承，别靠复制。
- 改了 flag 没 clean，继续拿旧 `.o`，`dead_strip` 静默失效（T233/T157）——**编译参数必须进缓存键**。
- OS 归一化：`MOON_HOST_OS` 透传优先、`process.platform` 兜底，统一映射成 `macos/windows/linux`，兼容 `darwin`/`win32` 别名。
- 编译器方言：`clang/gcc` 用 `-framework Cocoa`/`-lobjc`，MSVC 用 `.lib` + `link.exe`；同一 flag 不能通用。

## 2. 目标与非目标

**目标**
- 让 lx 能调用 C 函数与 C 库：声明语法、符号重命名、ABI 映射、所有权契约。
- 提供一套可继承、可分平台/架构生效的编译与链接配置，作为 FFI 的前置基建。
- 明确哪些要作者拍板，给出选项与后果，不替作者决定。

**非目标（本稿不涉及）**
- 不实现：`extern` 生成、sema 契约检查、codegen 重排、配置解析——本稿只定设计。
- 不做 C++ ABI（名字修饰、类、异常）、不做反向 FFI（把 lx 函数暴露给 C 回调）的完整方案——后者只在 §7 列待定边界。
- 不改托管堆/GC 的所有权模型，只在其上开受控出口。

## 3. 语法与属性形态

### 3.1 声明（贴 MoonBit，收敛进属性）

设计提案（待拍板 P1）：

```text
#[ffi(abi = "c", symbol = "moonui_native_send_key",
     borrow = ["title", "key"])]
extern fn send_key(title: &str, key: &str, mods: i32, down: i32) -> i32;
```

- `extern fn`：FunctionDecl 加一个 `is_extern` 标记（无函数体），复用现有 `#[属性]` 解析路径（已有 `#[derive]`/`#[test]`）。
- `abi = "c"`：v1 只支持 `"c"`；其他值报 unsupported。
- `symbol = "..."`：缺省时按 lx 函数名原样链接；给了就用给定符号（MoonUI 的加前缀策略）。
- 参数表：`name: Type`，与现有 `param = [ "mut" ] ident ":" type` 保持一致，先不加默认值（另见「参数默认值」评估）。

**为什么不另起 `#borrow(...)` 独立注解**：lx 已有统一属性体系，把 `borrow`/`owned`/`abi`/`symbol` 收进 `#[ffi(...)]` 一处声明，省 parser 分叉，也让「这条 extern 的全部契约」可读地聚在一起。备选是保留 MoonBit 式独立 `#borrow`，但要多一套 token/语法，收益不明显。

### 3.2 所有权契约属性（关键，需拍板 P2）

| 属性 | 语义 | 落地强度（待定） |
| --- | --- | --- |
| `borrow = [names...]` | C 侧只读借用、不保存指针；不转移所有权，调用后 lx 仍持有 | 弱：纯文档 + lint；强：sema 据此放宽 `&str` 借用检查 |
| `owned = [names...]` | 所有权移交 C 侧，lx 不再释放；可传 `*T`/句柄 | 强：sema 标记该参数「已移动」，与现有 move 语义一致 |
| 默认（未标注） | 标量按值传递；指针/`&str` 类型**要求显式标注**，否则拒绝生成 | 强制：缺标注即拒绝生成 |

`borrow` 的落地强度是核心分歧：
- **弱落地**（推荐 v1）：`#borrow` 只是给代码生成与审阅看的契约，不进 sema。优点是不碰 sema 类型表示、成本低、无unsound风险引入；缺点是编译器不帮你保证 C 侧真的没存指针。
- **强落地**：sema 允许 `borrow` 参数传 `&str` 底层缓冲而不触发所有权转移。优点更接近 MoonBit  ergonomics；缺点要在借用检查里开一个「按 extern 签名豁免」的口子，需 `unsafe` 责任声明配套。

## 4. ABI 类型映射表（C99）

后端本就吐 C99，映射以 `stdint.h` 定宽类型为锚。

| lx 类型 | C99 类型 | 传递 | 备注 |
| --- | --- | --- | --- |
| `i8/i16/i32/i64` | `int8_t/int16_t/int32_t/int64_t` | 值 | 直接对应 |
| `u8/u16/u32/u64` | `uint8_t/…/uint64_t` | 值 | 直接对应 |
| `f32/f64` | `float/double` | 值 | 直接对应 |
| `bool` | `int` 或 `_Bool`（**待拍板 P3**） | 值 | MoonUI 侧多用 `Int32` 传 0/1，建议 v1 映射 `int` 并显式归一化 0/1 |
| `str` / `&str` | `lx_str` 整体，或 `const char* + int64_t` 两段 | 视契约 | 见 §5 |
| `*T` / 外部句柄 | `void*` 或具体指针类型 | 值 | 默认不 `share`（§17.2），须 `borrow`/`owned` 标注 |
| `()` / 无返回 | `void` | — | — |

**待拍板 P3（bool）** 与 **待拍板 P4（str 传法）** 见 §5。

## 5. 字符串与指针边界（两个必答点）

### 5.1 字符串怎么传（P4）

- **方案 A（整体传 `lx_str`）**：C 侧收到 `lx_str{const char* data; int64_t len;}`。优点改起来最简单（一个结构体值）；缺点要求 C 侧按 lx 的 ABI 读这个结构，通用性差，只适合专门给 lx 写的 C 库。
- **方案 B（拆 `char* + len` 两段）**：`#[ffi(..., borrow = ["title"])]` 时按 `lx_str` 拆成两个 C 实参（如 MoonUI 的 `title, title_len`）。优点通用，能接任意按长度取字符串的 C API；缺点要在 codegen 里约定「哪些参数对是 buffer/len」，签名与实参的对应关系要固定规则（建议：**紧随其后的下一个形参即 len**，且类型必须是整型）。

**建议 v1 先做 A**（打通通路），B 作为紧跟的一步；两者都要求 `borrow` 契约声明，避免悬垂指针。

### 5.2 函数一等值 / 泛型推断的边界

默认值与命名参数的评估已明确「不引入」。FFI 里同理：`extern fn` 是静态符号绑定，不作为一等函数值传递（函数指针兼容是 DESIGN §24 待定，见 §7）。泛型 `extern fn<T>` 在 v1 不支持——C 侧没有泛型，单态化后再绑定符号超出 v1 范围。

## 6. 跨平台与目标差异化编译配置（前置基建）

> 这一章是 FFI 能不能真正落地的关键，独立于 `extern` 语法；即使先只做标量 FFI，也建议同步把这套基建立起来。

### 6.1 为什么要前置

现状（本轮实测，`main.rs`）：
- `CC` 环境变量默认 `cc`（4 处：`main.rs:914/949/1697/1933`）；
- 编译参数写死 `-std=c99 -O1 -pthread`（`main.rs:670-676`、`990`、`1713`、`1953`），链接补 `-pthread`、`-lm`（`main.rs:719/723`）；
- 平台分支只有 `cfg!(windows)` 补 `.exe` 后缀（`main.rs:399/711/980`）；
- `manifest.rs` 的 `Manifest` 只有 `name/version/kind/lib_path/bins/deps`——没有任何 target/platform/flags 字段。

结论：`CC` 能换编译器，但 flag 是 GCC/clang 风格写死的，换 MSVC 直接不认；平台差异散落 `cfg!`。FFI 带来外部 C 源和系统库后，差异会爆炸（见 §6.7），必须先有统一配置模型。

### 6.2 target 选择优先级与归一化

```
命令行 --target  >  环境变量 LX_TARGET  >  宿主探测（std::env::consts::OS / ARCH）
```

- OS 归一化成 `macos / windows / linux`（Rust `consts::OS` 已是这套），兼容 `darwin → macos`、`win32 → windows` 别名（抄 MoonUI `hostOS()`）。
- ARCH 用 `consts::ARCH`：`x86_64 / aarch64`（注意同一 macOS 上 Intel 与 Apple Silicon 不同）。
- 归一化只做一次，后面所有配置匹配都用归一化后的值。

### 6.3 配置模型：cfg 谓词 + base/per-target 分层合并

在 `lx.toml` 新增一节（属性名待拍板 P5，这里用 `[[native]]` 示意）：

```toml
[[native]]                       # 一组 FFI 绑定 + 可选 C 源
source = "native/adapter.c"

[native.build]
cflags  = ["-std=c99", "-Wall"]
ldflags = ["-lm"]

[native.build.target."cfg(os=macos)"]
cflags  = ["-framework", "Cocoa", "-framework", "Metal"]   # 追加

[native.build.target."cfg(os=linux)"]
ldflags = ["-lgtk-4", "-lcairo"]                           # 追加

[native.build.target."cfg(os=windows)"]
ldflags = ["user32.lib", "gdi32.lib"]                       # 形态不同

[native.build.target."cfg(os=macos, arch=aarch64)"]
cflags = ["-arch", "arm64"]                                 # 更具体的命中优先
```

规则：
- **谓词可组合**：`cfg(os=…, arch=…)`，多个条件取交集；支持 `os=…` 单独命中。
- **分层合并**：`cflags`/`ldflags` 命中多条则**追加**（顺序按 specificity 从泛到特），标量项（如 `opt-level`）**更具体者覆盖**。
- **继承而非复制**：per-target 只写差异，base 始终生效——直接针对 MoonUI「每个壳抄一份 flag」的坑。

### 6.4 编译参数进缓存键

外部 C 产物的缓存键 = `源文件 mtime + 编译器 + cflags/ldflags 的 hash + target 三元组`。
flag 变了必须重编，否则重演 MoonUI「改 flag 没 clean、`dead_strip` 静默失效」的坑（T233/T157）。

### 6.5 编译器方言与 v1 支持范围

| 方言 | flag 形态 | v1 |
| --- | --- | --- |
| GCC / clang | `-lfoo`、`-framework Cocoa`、`-std=c99` | **支持**（先验证通路） |
| MSVC | `foo.lib`、`/link`、`/Gy` | 后置（Windows 若要，先走 MinGW/Clang-Cl 规避翻译） |

明确写进设计：**v1 只承诺 GCC/clang 方言**，并保留 `--target` 指定交叉编译器前缀（`aarch64-linux-gnu-gcc`）与 `--sysroot` 的入口，不做二进制自动探测。

### 6.6 按 OS / 架构差异的全维度清单（不止「同一 C 文件的编译参数」）

除「同一份 C 在不同 OS 编译参数不同」外，至少还要覆盖这些维度，统一收进 §6.3 的 cfg 模型，别散落 `if cfg!`：

| 维度 | 具体差异 | 例子 |
| --- | --- | --- |
| 架构 / 指针宽度 | arch、32/64 位 ABI、对齐 | x86_64 vs aarch64、`-arch arm64`、指针宽度影响 `*T` 布局 |
| 编译器方言 | toolchain | GCC/clang 的 `-l`/`-framework` vs MSVC 的 `.lib`/`link.exe` |
| 构建模式 | profile | debug `-O0 -g` vs release `-O3`；lx 已有 `LX_PROFILE`，FFI 参数要跟着切 |
| sanitizer / 诊断 | profile | ASan/UBSan 开关；lx 的 `LX_GC_REUSE=0` 就是为 ASan 留的出口，配置里要能加 `-fsanitize=address` |
| 链接形态 | os | 动态库后缀 `.so`/`.dylib`/`.dll`、`rpath` vs `install_name`、静态 vs 动态 |
| 系统库可用性 | os | pthread（Windows 没有，lx 现在却无条件 `-pthread`）、libm（已在补）、`dlopen`/`dlsym` |
| 条件 API / 头文件 | os + arch | 平台有没有某函数/框架，用 `#ifdef` 或 lx 侧 cfg 喂给 C |
| 交叉编译 | target ≠ host | 编译器前缀、`--sysroot`、目标头文件路径 |

**特别提醒**：现在 `cfg!(windows)` 补 `.exe` 是无条件的，但「编译参数是 GCC 风格」也是无条件的——这两者已经埋了冲突（Windows 上若用 MSVC，`-std=c99 -pthread` 根本不认）。做 target 配置时正好把这层历史包袱一起理顺。

### 6.7 构建链改动面（落地位置）

把 `main.rs` 里散落的 cc/link 调用收拢成一个统一结构：

```text
BuildSpec {
  cc,           // 来自 CC 或配置
  cflags: [...],
  ldflags: [...],
  sources: [...],
  target: { os, arch, triple },
}
```

`--emit-c` 之外的所有路径（整段 build、`--split` 逐单元、run 临时可执行文件）都从 `BuildSpec` 取参数，不再各处硬编码 `.args(["-std=c99", ...])`。

## 7. DESIGN §24 三个待定项（后期，别和前两阶段捆绑）

| 待定项 | 为什么难 | v1 边界建议 |
| --- | --- | --- |
| 闭包与 FFI 交互 | 闭包捕获环境影响调用约定，环境提升即移动（§24.3） | v1 不允许闭包作 extern 实参；函数指针兼容另立 |
| FFI 函数指针兼容 | lx 函数类型与 C 函数指针签名/调用约定不同 | v1 不支持回传/传递函数指针 |
| FFI 线程注册注销 | 外部线程进 runtime 要注册；阻塞要走 `lx_gc_blocking_enter/exit` | v1 只支持「lx 线程同步调用 C」，不支持 C 回调进 lx |

三项都属另一个量级，建议阶段 3 单独设计，不阻塞阶段 0-2。

## 8. 必须作者拍板的问题汇总

| 编号 | 问题 | 选项 | 建议 |
| --- | --- | --- | --- |
| P1 | 语法形态 | A) `#[ffi(...)] extern fn` 统一属性；B) MoonBit 式独立 `#borrow` + `extern "c"` | A（复用属性体系） |
| P2 | `borrow` 落地强度 | A) 弱（文档+lint，v1）；B) 强（sema 豁免借用检查） | A 先行，B 后置 |
| P3 | bool 表示 | A) 映射 `int` 并归一化 0/1；B) `_Bool` | A（贴 MoonUI 的 Int32 实践） |
| P4 | 字符串传法 | A) 整体 `lx_str`；B) 拆 `char* + len` | A 先做，B 紧跟 |
| P5 | 配置节名/形状 | `[[native]]` + `[native.build.target]` 等，属性名可换 | 先定结构，名可议 |
| P6 | MSVC 支持 | v1 只 GCC/clang；或 v1 含 MSVC | 只 GCC/clang，Windows 走 MinGW/Clang-Cl |
| P7 | 错误映射 | FFI 失败 → `Result` 还是 `panic` | 贴「Result 为主」，由包装函数决定 |

## 9. 分期落地路径（成本从低到高）

- **阶段 0（前置基建）**：target 选择器 + manifest 配置节 + `BuildSpec` 收拢 + 缓存键。先把 §6 立起来，哪怕此时还没有 extern。
- **阶段 1（标量通路）**：词法/语法 `extern fn` + `#[ffi]` 属性解析 → AST `is_extern` → `symbol` 重命名 → codegen 生成 C 声明与调用 → 用 `printf`/`getpid` 验证通路。此阶段不碰 sema 所有权契约。
- **阶段 2（字符串/指针 + 所有权）**：`lx_str` 传法（A→B）、`*T`/句柄、`borrow`/`owned` 契约、sema 标注「已移动」、托管内存 `defer` 释放落地。
- **阶段 3（§24 三待定）**：闭包/函数指针/线程注册，单独出设计稿。

**如果只先做一件**：做阶段 0 的 target 配置基建——它是纯增益、不依赖任何 ABI 决策，且是后续每个平台 FFI 的前提。

## 10. 测试与验证策略

- **配置基建**：同一份 `[[native]]` 配置在 `os=macos/linux/windows` 下解析出的 `cflags/ldflags` 断言；改 flag 后缓存键变化、触发重编的回归。
- **ABI 映射**：每类定宽整数往返一个 C 函数；bool 0/1 归一化；字符串 A/B 两种传法各一个用例。
- **所有权**：`owned` 参数后 lx 侧不可再访问（move 语义）；`borrow` 参数调用后底层缓冲仍可用；未标注指针被拒。
- **平台**：本地 clang + `CC=gcc-14` 各跑一遍（AGENTS.md 提示 GCC/clang 对 C99 宽容度不同）；CI 的 ubuntu/windows/macOS 三平台兜底。
- **门禁**：`cargo test -p lx`、`lx check docs/tutorial/*.md docs/design/*.md --verify-output`、`lx reference --check`、`lx fmt --check`、`cargo fmt --check`。

## 11. 与 TASKS.md 的关系

- TASKS.md FFI 条（P3，「大」）已含 MoonBit 蓝本备注；本稿是该条目「设计先行」要求的产出，**不另立条目、不改动看板**。
- 本稿把条目的「先定 ABI、裸指针所有权、线程注册协议」展开为可执行骨架，并新增一条条目此前没强调的前置项：**跨平台编译配置基建**（§6）。
- 实现开工前，若 §8 的 P1-P7 有拍板结论，先把结论回填进本稿与 TASKS.md 备注，再动代码。

## 附录 A：本轮取证来源

- **lx 现状**：`main.rs`（cc 参数 4 处、CC 默认值、cfg!(windows)）、`manifest.rs:94`、`ast.rs:79`、`sema.rs:5800`、`codegen.rs`（按位置发射）、`csplit.rs:468`（lx_str）——均为 `main` HEAD `230cdcc` 当次读数。
- **护栏**：DESIGN.md §24.6 / §999 / §1057 / §1589；资源规范 v1.1 §7.5 / §17.2（决议 C-13、C-15）；系统接口分层设计-v1.md 第 123/149 行。
- **MoonUI 蓝本**：全库 1173 个 `.mbt`；`extern "c"` 926、`#borrow` 452、`#owned` 32；`backends/native-macos/scaffold.mbt` 声明样例；`prebuild-link.js` 头注（hostOS 归一化、cc-link-flags 分层坑、flag 进缓存键 T233/T157、MSVC 方言差异）；`moon.mod.json` 的 preferred/supported-target。
- **取值声明**：上述条数、flag、行号都是 2026-12-15 的实测值；实现前按技能要求重新核，不要把本稿取值当永久定案。
