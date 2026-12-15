---
AIGC:
  Label: "1"
  ContentProducer: 001191340100MA8QP9WJ5400000
  ProduceID: 95c6f63d-6c80-4d6b-adcf-447581959295:0d48a84b-4a1b-442f-bcbd-709b2bca34fd
  ReservedCode1: ""
  ContentPropagator: 001191340100MA8QP9WJ5400000
  PropagateID: 95c6f63d-6c80-4d6b-adcf-447581959295:0d48a84b-4a1b-442f-bcbd-709b2bca34fd
  ReservedCode2: ""
---
---
AIGC:
  Label: "1"
  ContentProducer: 001191340100MA8QP9WJ5400000
  ProduceID: 95c6f63d-6c80-4d6b-adcf-447581959295:0d48a84b-4a1b-442f-bcbd-709b2bca34fd
  ReservedCode1: ""
  ContentPropagator: 001191340100MA8QP9WJ5400000
  PropagateID: 95c6f63d-6c80-4d6b-adcf-447581959295:0d48a84b-4a1b-442f-bcbd-709b2bca34fd
  ReservedCode2: ""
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
7. **本轮又挖出六处没被标记的空白，其中两处比 P1–P7 更根本**：①`*T` 在语法层根本不存在（`Type`/`Ty` 都没有指针种类），但 §3.2/§4 都在引用它（P8，**已定稿 `Ptr<T>` 方案**）；②GC 虽是**非移动** mark-sweep，但「不搬家」≠「不回收」，`borrow` 实参必须跨 extern 调用压 GC 根（P9）。另有 `owned` 与 move/`defer` 的边界（P10）、错误映射细则（P11）、struct 按值 ABI 白名单（P12）、symbol 去重（P13），以及两份设计文档对 GC 的口径矛盾（P14，**已裁决以 DESIGN 为准**）。详见 §8.1。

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

### 1.4 口径冲突：GC 到底是不是非移动（P14，**已裁决**）

| 出处 | 原话 | 判断 |
| --- | --- | --- |
| 资源规范 v1.1 第 37 行 | 「不在本文范围：…、GC（Liuxing 不使用追踪式 GC）」 | 与代码不符，疑为笔误 |
| DESIGN §13.1 | 「Liuxing 第一版采用 Go 风格 Tracing GC」 | 与代码一致 |
| DESIGN `:757`、`:1140` | 「第一版采用 Non-moving Mark-Sweep」「正式决议：Non-moving Mark-Sweep + Size-Class Allocator」 | 与代码一致 |

代码侧证据：`codegen.rs:2684` 的 `lx_gc_hdr` 对象头、`:2774` 的 `lx_gc_mark` 标记阶段、`csplit.rs` 的托管缓冲区——都是 tracing + 非移动的实现。

**为什么这不是措辞问题**：`borrow` 的安全性完全建立在「GC 回收时不搬动对象」之上。若对象会移动，§5.1 的借用论证要整体重写。

**裁决（已落地）**：以 DESIGN 为准——lx 使用**非移动（non-moving）Mark-Sweep tracing GC**：对象不搬动，但会被回收。资源规范 v1.1 第 37 行已改写为「GC 实现细节（非移动 Mark-Sweep tracing，见 DESIGN §13）」，矛盾消除。

这条裁决的直接后果：① `borrow` 的「不搬家」前提成立，P2 可以走强落地；② 但「不搬家 ≠ 不回收」，所以 P9 的调用期根保护不能省。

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
| `owned = [names...]` | 所有权移交 C 侧，lx 不再释放；可传 `Ptr<T>`（规格见 §8.1 P8） | 强：sema 标记该参数「已移动」，与现有 move 语义一致（细则见 P10） |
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
| `*T` / 外部句柄 | `void*` 或具体指针类型 | 值 | 默认不 `share`（§17.2），须 `borrow`/`owned` 标注；**统一写作 `Ptr<T>`，规格见 §8.1 P8（已定稿）** |
| `()` / 无返回 | `void` | — | — |

**待拍板 P3（bool）** 与 **待拍板 P4（str 传法）** 见 §5。

## 5. 字符串与指针边界（两个必答点）

### 5.1 字符串怎么传（P4）

- **方案 A（整体传 `lx_str`）**：C 侧收到 `lx_str{const char* data; int64_t len;}`。优点改起来最简单（一个结构体值）；缺点要求 C 侧按 lx 的 ABI 读这个结构，通用性差，只适合专门给 lx 写的 C 库。
- **方案 B（拆 `char* + len` 两段）**：`#[ffi(..., borrow = ["title"])]` 时按 `lx_str` 拆成两个 C 实参（如 MoonUI 的 `title, title_len`）。优点通用，能接任意按长度取字符串的 C API；缺点要在 codegen 里约定「哪些参数对是 buffer/len」，签名与实参的对应关系要固定规则（建议：**紧随其后的下一个形参即 len**，且类型必须是整型）。

**建议 v1 先做 B，A 作为可选优化后置**（本稿初期曾建议先 A，本轮修正）：MoonUI 实测 926 处 `extern` 几乎全是 `Bytes + len` 两段式，「C 侧愿意 include lx 私有 ABI 头」是少数场景；先 B 才能在阶段 1 就接真实的第三方 C 库。两者都要求 `borrow` 契约声明，避免悬垂指针；实参的调用期根保护见 P9。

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
| P7 | 错误映射 | FFI 失败 → `Result` 还是 `panic` | 贴「Result 为主」，由包装函数决定；细则拆解见 P11 |
| P8 | 指针/句柄类型表示 | A) 新 `Ptr<T>` 不透明句柄；B) `u64` 承载；C) `#[ffi]` 内隐式 `void*` | **已定：A**。语法复用泛型路径（parser 零改动），`Ty::Ptr` 独立；完整规格见 §8.1 |
| P9 | `borrow` 实参的调用期 GC 根 | A) 调用点自动压根；B) sema 拒绝非变量实参 | A |
| P10 | `owned` 与 move/`defer` 边界 | 见 §8.1 四个子问题 | 按已移动处理、拒 Copy、复用 `LX0201`、禁双重释放 |
| P11 | FFI 错误映射细则 | 见 §8.1 四行表 | 不自动映射返回码；`NULL`→`Option<Ptr<T>>`；标准 `FfiError` |
| P12 | struct/枚举按值跨 FFI | A) 只允许纯标量字段；B) 一律禁止 | A（布局天然与 C 一致，见 §8.1） |
| P13 | `extern fn` 可见性与符号去重 | 见 §8.1 四行表 | 沿用可见性规则；按 symbol 去重；异签名同符号报错 |
| P14 | GC 口径裁决（P2 的前提） | 以 DESIGN（非移动 tracing）为准 / 以资源规范为准 | **已定：以 DESIGN 为准**，已改资源规范那行措辞（§1.4） |

### 8.1 本轮新增空白的选项与后果

#### P8 指针 / 句柄类型表示（**已定稿：方案 A**，先于 §3/§4）

现状：`Type`（`ast.rs:620`）只有 `Path/Ref/Array/Slice/Tuple/Fn/Dyn/Never`；`Ty`（`sema.rs:115`）只有 `Unit/Never/Bool/Char/Int/Float/Str/Named/Ref/Array/Slice/Tuple/Fn/Param/Future/Error`。**两处都没有指针/句柄种类**，而 §3.2、§4 已经在引用 `*T`。

| 选项 | 说明 | 代价 | 后果 |
| --- | --- | --- | --- |
| **A `Ptr<T>` 不透明句柄（已选）** | 只可传参、返回、比较、判空、移动；不解引用、不做指针算术 | 动 `Ty` / `render` / `is_share` / codegen 四处（**parser 零改动**，见下） | 语义最干净；`share` 推导与 `defer` 释放都有明确落点；`FILE*`/`sqlite3*` 能直接表达 |
| B 句柄用 `u64` 承载 | 学 fd 的做法 | 零改动 | 32 位平台指针宽度会被截断（实错）；任意整数可当句柄混用，类型安全全丢 |
| C `#[ffi]` 内隐式 `void*` | 只在 extern 声明里出现 | parser 改动最小 | 形成「半私有类型」，sema 无法做 move/share 推理，P10 无处落地 |

##### P8 定稿规格

**语法：`Ptr<T>` 复用泛型路径，parser 与 tree-sitter 零改动。**

这是本轮最重要的实现洞察：`Vec<T>`/`Option<T>`/`Result<T,E>` 在语法层都只是普通的 `Type::Path { path:["Vec"], args:[T] }`，识别发生在 sema 里按名字特判（`sema.rs:2593` 的 `"Vec"` 分支、`:715` 的 `install_builtin_types`）。`Ptr<T>` 走同一条路径即可，**不需要新关键字、不需要动 `ty_core`、不需要动 `grammar.js`**。

**类型表示：独立为 `Ty::Ptr(Box<Ty>)`，不并入 `Ty::Named`。**

理由：`is_share`（`sema.rs:9822`）是穷举 match，独立变体会**强制**编译器提醒每个需要决策的位置（share、移动、诊断），不会像 `Named` 那样静默落到通用分支；也为将来 open 裸指针运算留了落点。语法层的 `Path{name:"Ptr"}` 在 sema 入口处转成 `Ty::Ptr`。

| 能力 | 允许 | 说明 |
| --- | --- | --- |
| 传参 / 返回 | ✅ | extern 声明的参数与返回类型 |
| 比较相等 / 判空 | ✅ | 判空走 `Option<Ptr<T>>` |
| 存入 struct 字段 / 容器元素 | ✅ | `Vec<Ptr<T>>` 合法 |
| 移动 | ✅ | 不 `Copy`，见下 |
| 解引用 `*p` | ❌ `LX0316` | 不透明句柄不暴露 pointee |
| 指针算术 / 索引 | ❌ `LX0317` | 同上 |
| 缺泛型实参 `Ptr` | ❌ `LX0318` | 句柄类型必须带 `T`（`Ptr<Unit>` 可作「纯地址」） |
| 从整数铸造 | ❌ 不提供 | 只能由 `#[ffi]` 声明的 C 函数产出，防止野生指针 |

- **`Copy`**：`Ptr<T>` **不是 `Copy`**。C 里复制 `FILE*` 是常见操作，但 lx 无法知道哪个副本负责释放，默认 Copy 会直接埋双重释放。v1 不提供 `.dup()`；需要共享就传 `&Ptr<T>`。
- **`share`**：`is_share` 加 `Ty::Ptr(_) => false`，与资源规范 §17.2「FFI 指针默认不 share」一致；跨线程必须 `unsafe share`。
- **codegen**：`CTy::Ptr` 统一发 `void*`（擦掉 `T`）。不用 `T*` 的理由：泛型实参在 C 侧未必有对应类型，且 `sqlite3*` 这类不完全类型在 lx 里本来就是个不透明名字；`void*` 免去隐式转换告警。`Ptr<Unit>` 与 `Ptr<T>` 在 C 侧同形，靠 lx 侧类型区分。
- **可空**：C 的 `NULL` 用 `Option<Ptr<T>>` 表达；v1 不做 niche 优化（`None`/`Some` 仍是两级 enum），布局代价交给后续。
- **释放**：包装类型持有 `Ptr<X>`，`close()`/`defer` 里调 `extern fn x_free(p: Ptr<X>)`；`owned` 参数传出去后 lx 侧不再负责（P10）。

**实现时机：FFI 阶段 2。** 本稿定的是口径；按本仓库「口径未定的语法别先写 parser」（TASKS.md 第 50 行 P2 条同一原则）的规矩，代码与 extern 通路一起落，不单独先加一个无产出路径的类型。

**阶段 2 实现清单**（含验证，均不超过 ~10 行改动）：

| 位置 | 改动 |
| --- | --- |
| `sema.rs` 类型解析入口 | `Path{name:"Ptr", args:[T]}` → `Ty::Ptr(T)`；校验实参个数（`LX0318`） |
| `sema.rs` `Ty` 的 `render()` | 加 `Ty::Ptr(t) => format!("Ptr<{}>", t.render())` |
| `sema.rs:9822` `is_share` | 加 `Ty::Ptr(_) => false` |
| `sema.rs` 一元/二元运算检查 | `Deref`、算术、索引遇到 `Ty::Ptr` 报 `LX0316`/`LX0317` |
| `codegen.rs` `CTy` 枚举 | 加 `CTy::Ptr`，映射到 `"void*"` |
| 测试 | `cargo test -p lx` 加三个负向例（解引用、算术、缺实参）+ 一个正向例（传参与比较） |

#### P9 `borrow` 实参的调用期 GC 根保护（安全缺口）

非移动 GC 只保证「不搬家」，**不保证「不在你持有期间回收」**。`f(s.trim())` 这类临时值在 extern 调用窗口里可能没有根，GC 一跑就回收 → C 侧拿到已释放缓冲。资源规范 `:1543` 已经踩过同类坑（panic 载荷改为「借用 + GC 根」才修掉跨线程 use-after-free）。

| 选项 | 说明 | 后果 |
| --- | --- | --- |
| A 调用点自动压根 | codegen 在每个 extern 调用外压临时根作用域（复用 `lx_gc_scope_push/pop`），返回后弹 | 临时值也安全；成本是每调用一对压弹 |
| B sema 拒绝非变量实参 | 强制 `let t = s.trim()` 后再传 | ergonomics 退化明显，且 `let` 临时值仍可能不在根活跃区间，没真解决 |

建议 A。

#### P10 `owned` 与 move / `defer` 的语义边界

| 子问题 | 建议结论 |
| --- | --- |
| `owned` 后能否在 `defer` 体里访问该变量 | 不能，按已移动处理 |
| `owned` 传 `Copy` 类型 | 拒绝（对 Copy 无意义，且掩盖意图） |
| 传后再读该变量 | 复用 `LX0201`「使用已移动的值」，不新增错误码 |
| 与 DESIGN §24.6「外部内存必须 `defer` 释放」 | 写清「`owned` 移交后不得再对该句柄 `defer` 释放」，否则双重释放 |

#### P11 FFI 错误映射细则

原 P7 只写「贴 Result 为主」，不可执行。拆成四条：

| 子问题 | 建议结论 |
| --- | --- |
| 返回码怎么变 `Result` | v1 **不自动映射**：不猜「0 成功」还是「负值错误」，由包装 fn 手写 |
| `NULL` 怎么表达 | `Option<Ptr<T>>`（依赖 P8） |
| `E` 用什么类型 | 标准类型 `FfiError { code: i32, msg: Option<str> }`；`msg` 由库自己的 `*_strerror` 填，不假设 strerror 语义 |
| errno | 提供 `last_error()` 读取入口，不做隐式捕获 |

#### P12 struct / 枚举按值跨 FFI

事实：用户 struct 直接吐成 `typedef struct {name} { 字段... }`（`codegen.rs:5031-5033`），字段按声明顺序、无 packing 属性 → **纯标量字段的 struct 布局天然与 C 一致**。但含 `str`/`Vec`/`enum`/闭包的字段不是 C 兼容布局（`lx_str`、`lx_closure` 是 lx 私有表示）。

建议：v1 只允许「字段全为标量或定长数组」的 struct 按值传递，其余在 sema 拒绝并提示改用 `Ptr<T>` 句柄。需新增一条检查。

#### P13 `extern fn` 可见性与符号去重

| 子问题 | 建议结论 |
| --- | --- |
| 是否需要 `pub` | 沿用现有可见性规则：`pub extern fn` 跨模块可用，非 pub 仅同模块 |
| 同一 symbol 多处声明 | 按 symbol 名去重，只生成一份 C 声明 |
| 不同签名映射同一 symbol | 报错（语义必然错） |
| 缺省 `symbol` 时的名字 | 用 lx 函数名，不带 `mod` 前缀（C 符号扁平），文档提示冲突风险 |

## 9. 分期落地路径（成本从低到高）

- **阶段 0（前置基建）**：target 选择器 + manifest 配置节 + `BuildSpec` 收拢 + 缓存键。先把 §6 立起来，哪怕此时还没有 extern。
- **阶段 1（标量通路）**：词法/语法 `extern fn` + `#[ffi]` 属性解析 → AST `is_extern` → `symbol` 重命名与去重（P13）→ codegen 生成 C 声明与调用 → 用 `printf`/`getpid` 验证通路。此阶段不碰 sema 所有权契约、不需要 `Ptr<T>`。
- **阶段 2（字符串/指针 + 所有权）**：先落 **P8 `Ptr<T>`**（§3.2/§4 的表要等它）→ 字符串传法（B 为主、A 可选）→ P9 调用期根保护 → `borrow`/`owned` 契约 + P10 边界 → P11 错误映射 → P12 struct 白名单 → 托管内存 `defer` 释放落地。
- **阶段 3（§24 三待定）**：闭包/函数指针/线程注册，单独出设计稿。

**如果只先做一件**：做阶段 0 的 target 配置基建——它是纯增益、不依赖任何 ABI 决策，且是后续每个平台 FFI 的前提。

## 10. 测试与验证策略

- **配置基建**：同一份 `[[native]]` 配置在 `os=macos/linux/windows` 下解析出的 `cflags/ldflags` 断言；改 flag 后缓存键变化、触发重编的回归。
- **ABI 映射**：每类定宽整数往返一个 C 函数；bool 0/1 归一化；字符串 A/B 两种传法各一个用例。
- **所有权**：`owned` 参数后 lx 侧不可再访问（move 语义）；`borrow` 参数调用后底层缓冲仍可用；未标注指针被拒。
- **平台**：本地 clang + `CC=gcc-14` 各跑一遍（AGENTS.md 提示 GCC/clang 对 C99 宽容度不同）；CI 的 ubuntu/windows/macOS 三平台兜底。
- **P9 根保护**：`borrow` 传临时值（`f(s.trim())`）+ 压低 `LX_GC_MAX_HEAP` 强制触发 GC，在 ASan 下断言不出现 use-after-free。
- **P12 struct 布局**：含纯标量字段的 struct 往返 C 函数，对 `sizeof` 与字段偏移做断言；含 `str` 字段的 struct 应被拒绝。
- **P13 符号去重**：两个模块声明同一 symbol 只生成一份 C 声明；异签名同 symbol 必须报错。
- **门禁**：`cargo test -p lx`、`lx check docs/tutorial/*.md docs/design/*.md --verify-output`、`lx reference --check`、`lx fmt --check`、`cargo fmt --check`。

## 11. 与 TASKS.md 的关系

- TASKS.md FFI 条（P3，「大」）已含 MoonBit 蓝本备注；本稿是该条目「设计先行」要求的产出，**不另立条目、不改动看板**。
- 本稿把条目的「先定 ABI、裸指针所有权、线程注册协议」展开为可执行骨架，并新增一条条目此前没强调的前置项：**跨平台编译配置基建**（§6）。
- 实现开工前，若 §8 的 P1-P14 有拍板结论，先把结论回填进本稿与 TASKS.md 备注，再动代码；其中 **P8（`Ptr<T>`）与 P14（GC 口径）建议先行**——它们分别决定 §3/§4 的写法与 P2 的论证基础。

## 附录 A：本轮取证来源

- **lx 现状**：`main.rs`（cc 参数 4 处、CC 默认值、cfg!(windows)）、`manifest.rs:94`、`ast.rs:79`、`sema.rs:5800`、`codegen.rs`（按位置发射）、`csplit.rs:468`（lx_str）——均为 `main` HEAD `230cdcc` 当次读数。
- **本轮（P8-P14）新增取证**：`ast.rs:620` 的 `Type` 枚举与 `sema.rs:115` 的 `Ty` 枚举均无指针/句柄种类；`codegen.rs:5031-5033` 用户 struct 发射为 `typedef struct {name} {…}`（字段按声明顺序、无 packing）；DESIGN `:757`/`:1140`/`:1679` 非移动 mark-sweep 决议；`codegen.rs:2684`（`lx_gc_hdr`）、`:2774`（`lx_gc_mark`）的 tracing 实现证据；资源规范 `:1543`（panic 载荷「借用 + GC 根」与 ASan 报错）。
- **护栏**：DESIGN.md §24.6 / §999 / §1057 / §1589；资源规范 v1.1 §7.5 / §17.2（决议 C-13、C-15）；系统接口分层设计-v1.md 第 123/149 行。
- **MoonUI 蓝本**：全库 1173 个 `.mbt`；`extern "c"` 926、`#borrow` 452、`#owned` 32；`backends/native-macos/scaffold.mbt` 声明样例；`prebuild-link.js` 头注（hostOS 归一化、cc-link-flags 分层坑、flag 进缓存键 T233/T157、MSVC 方言差异）；`moon.mod.json` 的 preferred/supported-target。
- **取值声明**：上述条数、flag、行号都是 2026-12-15 的实测值；实现前按技能要求重新核，不要把本稿取值当永久定案。
