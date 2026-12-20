# 流星语言 FFI 设计 v1

> 本文件是**设计稿**，只回答「FFI 怎么做、先定什么、哪些要拍板」，不改语法、不改语义、不动代码。
> 文中的 Liuxing 片段一律标 `text`，C 片段标 `c`，TOML / JS 片段各自标注，都不参与 `lx check` 的编译校验（门禁会跳过没有 `lx` 围栏的文件）。
> 现状基线：v1.1 修订（2026-12-16）实测于 `main` HEAD `c827bb1`；文中的条数、参数位置、flag 取值都是当次读数，仓库与 MoonUI 都会变，实现前请重新核。
> v1 初稿的行号取自某个未注明的中间提交（与 `230cdcc` 也对不上），本轮已按 `c827bb1` 全部重测并替换。
> **v1.2 决议落地（2026-12-16，HEAD `1e83dc9`）**：作者已逐条拍板 P1–P15，结论见 §8 表「决议」列；本轮把建议转成决议、配置节名按作者意见由 `[[native]]` 改为 `[[ffi]]`（与 `#[ffi]` 属性对应），并化解 §9 的口径冲突——FFI 阶段 0 独立推进，lxui 稿第 95 行「别开 FFI 阶段 0」那条备注对纯 FFI 工作不作数。文中「待拍板」「建议」字样除历史叙述外均已被决议覆盖。
> 定位：本稿承接「系统接口分层设计 v1」明确留给 FFI 的位置（该稿第 149 行「本稿只定句柄归属；ABI/所有权/线程注册另立设计稿」）。
>
> **实现进展（2026-12-16，`feat/ffi`）**：阶段 0 构建配置基建（12-20 target CLI/交叉编译入口完整交付：`--target` 覆盖 run、`--sysroot`/`--cc` 交叉入口、`lx target` 汇报子命令、交叉提示、产物名按目标判 .exe）、阶段 1（`extern fn` 无函数体、`#[ffi(...)]` 属性解析与校验、`symbol`/ABI 映射、P13 声明去重）与阶段 2（`Ptr<T>`、P4-B 字符串 `char* + len`、P9 调用期 keep、P10 owned move、P11 `FfiError`/`last_error()`、P12 纯标量 struct、P15 阻塞期停世协议）已实现并有回归测试（`crates/lx/tests/ffi.rs`）与教程 23 章；阶段 3（闭包边界/函数指针回调、外部线程注册注销）已由 `流星语言FFI阶段3设计-v1.md` 定稿并落地，见教程 23.6；阶段 4（`extern type`、`null` 与 `Ptr`↔整数转换、extern 返回 `str`、C 返回函数指针、闭包/方法值回调、手工线程注册 API）由 `流星语言FFI阶段4设计-v1.md` 定稿并落地，见教程 23.2/23.3/23.6；阶段 5 第一批（泛型顶层函数回调、`fn mut` 回调、变参 C 函数、`extern type` 泛型参数）由 `流星语言FFI阶段5设计-v1.md` 定稿并落地，见教程 23.1/23.3/23.6/23.7。阶段 6 第二批闭包回调长期保活（`ffi_cb_keep`/`ffi_cb_release`、`FfiCallback<fn(...): ...>` 线性句柄、64 槽保活池与 GC 永久根、跨调用/跨线程/GC 下有效）由 `流星语言FFI阶段6设计-v1.md` 定稿并落地，见教程 23.6/23.7；`Ptr<T>` 路线已拍板（方案 C：维持不透明句柄，不引入 `unsafe`/解引用/算术/下标，读写走 C 适配层访问器），见教程 23.3/23.7。阶段 7 保活回调的 C `void *userdata` 透传（`ffi_cb_userdata(handle) -> Ptr<()>` 稳定/非空/互异令牌，回调签名含 `Ptr<()>` userdata 形参原样转发）由 `流星语言FFI阶段7设计-v1.md` 定稿并落地，见教程 23.6/23.7。阶段 8 `Vec<T>` 借用映射（形参标 `borrow` 时展开为 `T *data, int64_t len`，元素限标量、`Ptr<T>` 与纯标量 struct，不移动容器并在调用期 GC 保活元素缓冲）由 `流星语言FFI阶段8设计-v1.md` 定稿并落地，见教程 23.1/23.2/23.7。阶段 9 切片借用映射（`&[T]`/`&mut [T]` 形参标 `borrow` 展开为 `const T*`/`T* + int64_t len`，元素白名单同 Vec，调用期 GC 保活底层缓冲）由 `流星语言FFI阶段9设计-v1.md` 定稿并落地，见教程 23.1/23.2/23.7。阶段 10 C 返回 `Vec<T>`（按值视图结构体 `{const void *data; int64_t len;}` 接收并立即深拷贝进托管 Vec，元素白名单同 Vec 形参，空视图得空 Vec，非法 data/len 终止，切片返回仍拒绝）由 `流星语言FFI阶段10设计-v1.md` 定稿并落地，见教程 23.1/23.2/23.7。阶段 11 回调函数指针边界补齐：C 返回函数指针的返回位置允许 `fn mut(...)`（独占句柄语义、C ABI 不变），并验证 C 返回函数指针可直接经 `ffi_cb_keep` 长期保活为 `FfiCallback` 句柄，由 `流星语言FFI阶段11设计-v1.md` 定稿并落地，见教程 23.1/23.6/23.7。阶段 12 `blocking fn` 作 C 回调：允许 `blocking fn` 直接作 extern 回调实参与 `ffi_cb_keep` 保活（同步阻塞上下文直接执行），`async fn` 仍拒绝 `LX0323`，由 `流星语言FFI阶段12设计-v1.md` 定稿并落地，见教程 23.6/23.7。阶段 13 回调与 C 返回函数指针的返回位置支持 `Ptr<T>`（C 侧 `void *`，可返回 `null`；`str`/容器/嵌套回调返回仍拒绝），由 `流星语言FFI阶段13设计-v1.md` 定稿并落地，见教程 23.6/23.7。阶段 14 C 变参额外实参支持 `Ptr<T>` 与 `str`/`&str`（`Ptr` 按 `void *` 直传，字符串按临时 NUL 终止 `const char*` 拷贝、调用后释放），由 `流星语言FFI阶段14设计-v1.md` 定稿并落地，见教程 23.1/23.7。阶段 15 纯标量 struct 字段放宽包含 `Ptr<T>`（及定长数组），带指针字段的 struct 可按值/容器元素/回调参数返回，由 `流星语言FFI阶段15设计-v1.md` 定稿并落地，见教程 23.1。阶段 16 `async fn` 作 C 回调与保活（适配器同步驱动 Future 至完成，含挂起 async 的 NULL waker poll 循环），由 `流星语言FFI阶段16设计-v1.md` 定稿并落地，见教程 23.6/23.7。阶段 17 容器元素放宽 `str` 与嵌套 `Vec<Vec<T>>`（借用按 lx_str/lx_vec 布局，返回逐元素深拷贝/递归深拷贝），由 `流星语言FFI阶段17设计-v1.md` 定稿并落地，见教程 23.1/23.2/23.7。阶段 18 C 变参额外实参支持纯标量 struct（按值传入，C 侧 `va_arg(ap, S)` 读取），由 `流星语言FFI阶段18设计-v1.md` 定稿并落地，见教程 23.1/23.7。阶段 19 C 变参额外实参支持函数指针（顶层 fn/extern fn 裸名与闭包，签名白名单同回调），由 `流星语言FFI阶段19设计-v1.md` 定稿并落地，见教程 23.1/23.7。阶段 20 回调形参支持一层嵌套回调（C 函数指针经 trampoline 包为 lx 闭包），由 `流星语言FFI阶段20设计-v1.md` 定稿并落地，见教程 23.6/23.7。阶段 21 回调形参支持容器 `Vec<T>`（按 `const T* + len` 深拷贝成 lx 自有 Vec）与 `&[T]`/`&mut [T]`（按 `const T*`/`T* + len` 构造借用切片视图），由 `流星语言FFI阶段21设计-v1.md` 定稿并落地，见教程 23.6/23.7。阶段 22 回调与 C 返回函数指针的返回位置支持 `str`（C ABI NUL 终止 `const char*`，lx 回调返回 malloc 所有权交 C，C 函数指针返回拷贝进托管 `lx_str`），由 `流星语言FFI阶段22设计-v1.md` 定稿并落地，见教程 23.6/23.7。阶段 23 纯标量 struct 支持嵌套纯标量 struct 字段（深度上限 16，传参/返回/容器元素/回调/变参一并生效），由 `流星语言FFI阶段23设计-v1.md` 定稿并落地，见教程 23.1/23.7。

> **剩余边界集中清单**：见 [`流星语言FFI剩余边界-v1.md`](./流星语言FFI剩余边界-v1.md)（按影响、当前行为与绕行方式汇总未支持项；阶段 0–23 之外的新进展请同步更新该文件）。
> **2026-12-18 边界拍板**：`Map`/`Set` 直接映射与 C 返回切片从「缺口」移入该清单 §3「已拍板不放开」——
> 前者 C 侧无可承诺的标准布局（拢成键值数组后自行建表），后者借用视图生命周期无法在 FFI 边界表达
> （C 返回数组统一走 `Vec<T>` 或 `Ptr<T>` + 长度）；`sema.rs` 返回分支的切片 `LX0321` 文案与 `&str` 拆开。


## 0. 结论摘要

1. **FFI 的前置基建是构建配置，不是 `extern` 声明。** lx 的 cc 调用把 `-std=c99 -O1 -pthread`（编译）与 `-lm`（链接）写死在 `main.rs` 的 4 处，`CC` 只能换编译器、换不了 flag；manifest 里没有任何 target/platform/flags 字段。跨平台 FFI 一进来，这份硬编码立刻撑不住——macOS 要 `-framework`，Linux 要 `pkg-config`/`-lgtk-4`，Windows 要 `.lib` 与 MSVC 方言。**先把「target 选择器 + 分层配置合并」做出来，再谈 extern**，否则每个平台后端都得改一遍编译器调用。
2. **语法贴 MoonBit 蓝本，但收敛成属性体系。** `extern "c" fn f(a: T) -> R = "symbol"` 的重命名形态解决 C 符号污染，`#borrow(path)/#owned(path)` 解决「C 侧只借用不保存指针」的契约——`#borrow` 在 MoonUI 自有代码里实测 **144** 处，是高频需求，正好补 lx 保守借用检查缺的「人给编译器补信息」出口；`#owned` 在 MoonUI 自有代码里是 **0** 处（只在 vendored 的 skill 模板里出现 2 次），v1 仍应提供但不必按高频功能排期。建议统一收敛进 `#[ffi(...)]` 属性体系——**代价是属性解析器要新增实参语法**（当前 `impl`/`fn` 上的属性除 `derive` 外带参数一律报 `LX0282`，见 §3.1），不是零改动复用。
3. **ABI 映射表是核心交付物，且大部分是现成的。** lx 后端本就吐 C99，整数是定宽 `intN_t`，字符串是 `lx_str { const char *data; int64_t len; }`（首尾都能对上 MoonUI 的 `Bytes + len` 分开传）。真正要拍板的是 bool 的表示、字符串是拆两段还是传整个结构、以及 `*T` 的所有权标注。
4. **三条已定案护栏不能推翻**：外部库内存不属托管堆、必须 `defer` 释放（DESIGN §24.6）；FFI 指针默认不 `share`，跨线程要 `unsafe share` 显式担责（资源规范 §17.2）；持有裸指针的类型必须在类型文档声明所有权且 `drop()` 只释放一次（§7.5）。**另有一条常被误当护栏、实际未实现**：阻塞在 FFI 的线程「GC 不等待」——`lx_gc_blocking_enter/exit` 定义了但无人调用，见 P15（§8.1）。
5. **分期落地**：阶段 0 构建配置基建（前置）→ 阶段 1 只做 C99 声明生成 + 符号重命名 + 标量 ABI（跑通 `getpid`/`abs`；**不能用 `printf`，lx 无变参支持**）→ 阶段 2 字符串/指针 ABI + 所有权注解 → 阶段 3 闭包交互 + 线程注册 + 函数指针兼容（DESIGN §23.1/23.3/23.5 三个待定）。先验证通路，难的所有权/回调后置。
6. **成本判断**：TASKS.md 标「大」。标量通路在 ABI 层成本低（后端已是 C99），但语法层不低：`FnDecl.body` 是 `Block` 而非 `Option<Block>`，`extern fn` 无函数体要先把它改可选，波及全部读该字段的位置。成本集中在「配置基建 + 声明/属性语法 + sema 所有权契约 + codegen 全调用点按名重排」四块；闭包/线程/回调是另一个量级，别和前两阶段捆绑。
7. **本轮又挖出七处没被标记的空白，其中三处比 P1–P7 更根本**：①`*T` 在语法层根本不存在（`Type`/`Ty` 都没有指针种类），但 §3.2/§4 都在引用它（P8，**已定稿 `Ptr<T>` 方案**）；②GC 虽是**非移动** mark-sweep，但「不搬家」≠「不回收」，`borrow` 实参必须跨 extern 调用压 GC 根（P9，**v1.1 重写**：`lx_gc_scope_push` 不产生根，真正的缺口是视图跨块存活）；③「阻塞在 FFI 的线程 GC 不等待」只是 DESIGN 的设计意图，运行时的 `lx_gc_blocking_enter/exit` **定义但从未被调用**，STW 等式只认 `mark_waiter`（P15，v1.1 新增）。另有 `owned` 与 move/`defer` 的边界（P10）、错误映射细则（P11）、struct 按值 ABI 白名单（P12）、symbol 去重（P13），以及两份设计文档对 GC 的口径矛盾（P14，**已裁决以 DESIGN 为准**）。详见 §8.1。

## 1. 现状与护栏

### 1.1 lx 代码现状（实测锚点）

| 层 | 现状 | 位置 |
| --- | --- | --- |
| 词法 | 无 `extern` token（`keyword()` 全表无此关键字） | `crates/lx/src/lexer.rs:251` |
| AST | `Param { name: Option<String>, self_kind, is_mut, ty }`，无 default、无所有权注解字段；`FnDecl.body: Block` 是**必填**，没有无函数体的形态 | `crates/lx/src/ast.rs:79`、`:51` |
| 属性 | `Attr { span, name, args: Vec<String> }`；白名单只有 `derive/test/should_panic/snapshot/ignore`，除 `derive` 外带参数一律 `LX0282` | `crates/lx/src/parser.rs:479`、`:688` |
| 语义 | 用户函数调用唯一 arity 检查 `args.len() != params.len()`；无默认参数、无按名匹配 | `crates/lx/src/sema.rs:6214` |
| 代码生成 | 所有调用点按位置发射 `for (i, a) in args.iter().enumerate()`，函数/方法/闭包/关联函数十几处 | `crates/lx/src/codegen.rs`（多处） |
| manifest | `Manifest { name, version, kind, lib_path, bins, deps }`，**无 target/platform/flags 字段**；解析器是私手写的逐行 `k = "v"`，**不支持数组、不支持带引号的嵌套表名** | `crates/lx/src/manifest.rs:94`、`:204` |
| 构建 | `CC` 环境变量默认 `cc`；`-std=c99 <LX_OPT_LEVEL> -pthread` / `-pthread -lm` 硬编码在 4 处命令拼接；平台分支只有 `cfg!(windows)` 补 `.exe`；**无任何产物缓存**（每次编到 `temp_dir()/lx-<stem>-<pid>.c`） | `crates/lx/src/main.rs:691,740,744,1011,986` |
| 字符串表示 | `typedef struct lx_str { const char *data; int64_t len; } lx_str;` | `crates/lx/src/csplit.rs:468` |
| 编辑器语法 | `grammar.js` 已有 `type_arguments`（`Ptr<T>` 语法层零改动），但 `extern` 无对应规则 | `extensions/tree-sitter-lx/grammar.js` |

结论：**没有 extern 生成路径**（印证 TASKS.md 条目）。后端吐 C99 意味着 **ABI 层**几乎不需要新基建，但语法层不是：无函数体的 `extern fn`、带实参的属性、数组形态的配置项都要新写。

### 1.2 已定案护栏（不要推翻）

- **外部内存归属**：DESIGN §24.6——外部库分配的内存不属于托管堆，必须在 `defer` 中释放，不能依赖 GC。
- **指针 share**：资源规范 v1.1 §17.2 / 决议 C-13、C-15——FFI 指针（`*T`、`*mut T`、外部句柄、fd 的裸整数句柄）默认不 `share`；跨线程要 `unsafe share` 显式声明，作者承担全部安全责任。
- **裸指针所有权**：资源规范 §7.5——持有裸指针并自行释放的类型必须在类型文档中声明所有权，`drop()` 中保证指针全程有效、无别名可变访问、只释放一次。
- **线程注册**：DESIGN（§999 附近）——通过 FFI 或外部库进入 lx runtime 的线程需要明确的注册机制；阻塞在 FFI/外部 I/O 的线程要走 `lx_gc_blocking_enter()` / `lx_gc_blocking_exit()`，避免 GC 无限等待（§1057、§1589）。

  **注意：这条现在是设计意图，不是已落地护栏。** 运行时里两个函数确实存在（`codegen.rs:3565`），但 `lx_gc_blocking_enter` 只做 `blocking += 1`，作用是「本线程暂时不触发回收」；STW 的等待等式是 `lx_gc_parked + lx_gc_safe_blocked < others`（`codegen.rs:3485`），而 `lx_gc_safe_blocked` 只由 `lx_gc_mark_waiter()` 递增（`codegen.rs:3167`）。已注册线程若阻塞在 C 调用里，仍计入 `others`，回收会一直等它。**这不是既有护栏，是 P15 要补的洞**（§8.1）。
- **错误模型**：`Result` 为主（`panic` 是成对便利入口），FFI 调用失败如何映射回 `Result` 需与这条一致。

### 1.3 MoonUI 蓝本实测（当次数值）

MoonUI 本地副本（HEAD `0a3f612`，2026-12-09），**排除 `_build/` 生成目录**后 662 个 `.mbt`：

| 构造 | 次数 | 用途 |
| --- | --- | --- |
| `extern "c" fn` 声明 | 464 | 绑定 native 后端 C 函数 |
| `#borrow(path, …)` | 144 | 声明 C 侧只借用、不保存指针 |
| `#owned(path)` | 0（另 2 次在 vendored skill 模板里） | 声明转移所有权给 C 侧 |

> v1 初稿写的 926 / 452 / 32 三个数在本机副本上**复现不出来**：1173 是**含 `_build/`** 的 `.mbt` 总数，不是源码数；`#owned` 在自有代码里一处都没有。这三个数请以本表为准，并在实现前重新核（MoonUI 仍在演进）。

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
| 资源规范 v1.1 第 37 行（**已改**） | 现为「…、GC 实现细节（Liuxing 使用**非移动** Mark-Sweep tracing GC：对象回收时不搬动，但会被回收；详见 DESIGN §13）」 | 已与 DESIGN 对齐（v1 初稿此处是「Liuxing 不使用追踪式 GC」，属笔误） |
| DESIGN §13.1 | 「Liuxing 第一版采用 Go 风格 Tracing GC」 | 与代码一致 |
| DESIGN `:757`、`:1140` | 「第一版采用 Non-moving Mark-Sweep」「正式决议：Non-moving Mark-Sweep + Size-Class Allocator」 | 与代码一致 |

代码侧证据：`codegen.rs:3011` 的 `lx_gc_hdr` 对象头、`:3392` 的 `lx_gc_mark_all` 标记阶段、`:2730` 的 `lx_str_slice`（返回 `s.data + lo` 的内部视图，非移动）、`csplit.rs` 的托管缓冲区——都是 tracing + 非移动的实现。`:3340` 的 `lx_gc_find_containing` 专门处理「切片/视图指向对象内部」的标记，也印证了非移动前提。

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

声明形态（P1 已拍板 A：`#[ffi(...)] extern fn` 统一属性）：

```text
#[ffi(abi = "c", symbol = "moonui_native_send_key",
     borrow = ["title", "key"])]
extern fn send_key(title: &str, key: &str, mods: i32, down: i32) -> i32;
```

- `extern fn`：FunctionDecl 加一个 `is_extern` 标记，`body` 改成 `Option<Block>`。**这不是「只加一个布尔字段」**：`FnDecl.body` 当前是必填 `Block`（`ast.rs:51`），`fn_decl` 无条件调 `self.block()`（`parser.rs:737`），改可选后所有读 `body` 的位置都要处理 `None`（sema 函数体检查、codegen 函数发射、`lx doc`）。声明以 `;` 结尾——lx 的 `Tok::Semi` 目前只出现在语句层，item 不跟分号，这是 FFI 引入的第一条 item 级分号。
- 属性实参**是新增语法**，不是「复用现有属性路径」：`Attr.args` 是 `Vec<String>` 裸标识符，除 `derive` 外任何属性带参数都报 `LX0282`（`parser.rs:479/505/688`）。要支持 `abi = "c"`（`key = "字符串"`）、`borrow = ["title"]`（数组字面量）和无名字符串（`extern "c"` 若要保留），解析器要新增：`key = value` 形态、字符串/数组字面量、按属性名分派的白名单。`abi = "c"`：v1 只支持 `"c"`；其他值报 unsupported。
- `symbol = "..."`：缺省时按 lx 函数名原样链接；给了就用给定符号（MoonUI 的加前缀策略）。
- 参数表：`name: Type`，与现有 `param = [ "mut" ] ident ":" type` 保持一致，先不加默认值（另见「参数默认值」评估）。**`borrow`/`owned` 用形参名引用，而 `Param.name` 是 `Option<String>`**（`ast.rs:79`）：匿名形参（`fn f(i64)`）无法被引用，拼错的形参名、重复列名都需要各自的诊断码——P13 要覆盖这一条。
- **`extern` 调用是否要求 `unsafe`**：本稿明确取「**不要求**」，理由与 v1 的 `borrow` 弱落地（P2）一致——FFI 的不健全性已经由 `borrow`/`owned` 契约声明显式承担，再加一层 `unsafe` 只是重复背书。若后续 `borrow` 改为强落地（P2 方案 B），这条要重议。

**为什么不另起 `#borrow(...)` 独立注解**：lx 已有统一属性体系，把 `borrow`/`owned`/`abi`/`symbol` 收进 `#[ffi(...)]` 一处声明，省 parser 分叉，也让「这条 extern 的全部契约」可读地聚在一起。备选是保留 MoonBit 式独立 `#borrow`，但要多一套 token/语法，收益不明显。**成本平手**：两种形态都要新写属性实参解析，`#[ffi(...)]` 只是把新语法收在一处、白名单更容易维护。

### 3.2 所有权契约属性（关键，需拍板 P2）

| 属性 | 语义 | 落地强度（P2 已拍板 A：v1 弱落地，文档+lint） |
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
| `bool` | C `bool`（`<stdbool.h>`，P3 已改口径） | 值 | lx 后端本来就发 `bool`（`codegen.rs:117`，struct 字段实测也是 `bool`）。**不再建议映射 `int`**：那会与既有 struct 布局形成两套约定，且与 P12「纯标量 struct 布局天然与 C 一致」冲突。跨 C API 的 0/1 归一化由包装函数做 |
| `char` | `uint32_t`（**ABI 表新增**） | 值 | lx 的 `char` 是 Unicode 标量而不是 C 的 `char`（`codegen.rs:119`）。**不能拿来传 C 字符串**，必须走 `str`/`&str` |
| `str` | 方案 A：`lx_str` 整体；方案 B：`const char* + int64_t` 两段 | 值 / 两实参 | 见 §5.1（B 为主） |
| `&str`（形参） | `const lx_str *`（**实测，不是整体值**） | 指针 | 后端对 `&str` 形参发 `const lx_str * a0`，与 `str` 按值传不同。§5.1 方案 B 是把它再拆成 `data, len` 两实参 |
| `Ptr<T>` | `void*` | 值 | 默认不 `share`（§17.2），须 `borrow`/`owned` 标注；规格见 §8.1 P8（已定稿）。**v1 只支持 `extern` 声明里出现的 `Ptr<T>`**，见下「外部类型名」 |
| `()` / 无返回 | `void` | — | — |

**外部类型名（v1.1 新增，P8 的前置）**：`Ptr<T>` 复用泛型路径，但 `T` 必须是 sema 认识的类型——`Ptr<sqlite3>` 现在会报 `LX0207: 未知类型`（实测）。v1 只支持 `Ptr<()>`（纯地址）与 `Ptr<已在 lx 里声明的类型>`。要写 `Ptr<sqlite3>` 必须先有一条外部类型声明（如 `extern type sqlite3;`），本稿不设计它，列为阶段 2 的可选扩展；对应的 C 声明一律发 `void*`，不受影响。

**NUL 终止（v1.1 新增）**：`lx_str` 带长度但**不保证 `data[len] == '\0'`**——`lx_str_slice`/`trim_*` 返回的是原缓冲的内部视图（`codegen.rs:2732`、`:5144`）。传给按 NUL 判尾的 C API（`strlen`、`strcpy`）前必须由包装函数复制到临时 NUL 终止缓冲，或显式传 len。这条要在 `#[ffi]` 的 `borrow` 文档串里写明。

**P3（bool）v1.1 改为已定：映射 C `bool`**（理由见上表）；**P4（str 传法）** 仍见 §5.1。

## 5. 字符串与指针边界（两个必答点）

### 5.1 字符串怎么传（P4）

- **方案 A（整体传 `lx_str`）**：C 侧收到 `lx_str{const char* data; int64_t len;}`。优点改起来最简单（一个结构体值）；缺点要求 C 侧按 lx 的 ABI 读这个结构，通用性差，只适合专门给 lx 写的 C 库。
- **方案 B（拆 `char* + len` 两段）**：`#[ffi(..., borrow = ["title"])]` 时按 `lx_str` 拆成两个 C 实参（如 MoonUI 的 `title, title_len`）。优点通用，能接任意按长度取字符串的 C API；缺点要在 codegen 里约定「哪些参数对是 buffer/len」，签名与实参的对应关系要固定规则（建议：**紧随其后的下一个形参即 len**，且类型必须是整型）。

**P4 已拍板：B 先做，A 作为可选优化后置**（本稿初期曾建议先 A，v1.1 修正，拍板确认）。MoonUI 自有代码实测 464 处 `extern "c" fn` 几乎全是 `Bytes + len` 两段式，「C 侧愿意 include lx 私有 ABI 头」是少数场景；先 B 才能在阶段 1 就接真实的第三方 C 库。

**方案 B 的语义代价（v1.1 补）**：一个 lx 形参对应**两个** C 实参，这会打破三处现有假设：
1. **arity 检查**：`sema.rs:6214` 是 `args.len() != params.len()`，B 下必须改为「按 ABI 展开后的实参数」计数；
2. **按位置发射**：codegen 十几处 `args.iter().enumerate()` 要对 `str`/`&str` 形参发两个实参；
3. **`&str` 的真实 C 类型是 `const lx_str *`**（实测），B 下要拆成 `data`（`const char*`）与 `len`（`int64_t`）两个标量，而不是把指针本身传过去。

规则定为「紧随其后的下一个形参即 len」时，必须同时规定：该形参在 lx 侧**不出现**（不是用户可写的第二个参数），类型固定为 `int64_t`；用户若显式写了第二个形参，报诊断。

两者都要求 `borrow` 契约声明，避免悬垂指针；实参的调用期根保护见 P9。

### 5.2 函数一等值 / 泛型推断的边界

默认值与命名参数的评估已明确「不引入」。FFI 里同理：`extern fn` 是静态符号绑定，不作为一等函数值传递（函数指针兼容是 DESIGN §23.3 待定，见 §7）。泛型 `extern fn<T>` 在 v1 不支持——C 侧没有泛型，单态化后再绑定符号超出 v1 范围。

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

在 `lx.toml` 新增一节（P5 已拍板用 `[[ffi]]`，与 `#[ffi]` 属性对应）。

**前置：当前 manifest 解析器读不了下面这份配置。** `manifest.rs::parse`（`:204`）是私手写的逐行 `key = "value"`；`unquote` 只剥引号，`parse_inline_table`（`:528`）只认 `{k = v}`。因此 `cflags = ["-std=c99"]` 会**不报错地**被读成字面字符串 `["-std=c99"]`，而 `[ffi.build.target."cfg(os=macos)"]` 这种带引号的嵌套表名根本不支持。阶段 0 要么换用真的 TOML 解析器，要么在现有解析器上加「数组字面量 + 带引号表名」两段；这笔账没算进去的话，§9「阶段 0 是纯增益前置」不成立。

```toml
[[ffi]]                          # 一组 FFI 绑定 + 可选 C 源（P5 定名，与 #[ffi] 对应）
source = "ffi/adapter.c"

[ffi.build]
cflags  = ["-std=c99", "-Wall"]
ldflags = ["-lm"]

[ffi.build.target."cfg(os=macos)"]
cflags  = ["-framework", "Cocoa", "-framework", "Metal"]   # 追加

[ffi.build.target."cfg(os=linux)"]
ldflags = ["-lgtk-4", "-lcairo"]                           # 追加

[ffi.build.target."cfg(os=windows)"]
ldflags = ["user32.lib", "gdi32.lib"]                       # 形态不同

[ffi.build.target."cfg(os=macos, arch=aarch64)"]
cflags = ["-arch", "arm64"]                                 # 更具体的命中优先
```

规则：
- **谓词可组合**：`cfg(os=…, arch=…)`，多个条件取交集；支持 `os=…` 单独命中。
- **分层合并**：`cflags`/`ldflags` 命中多条则**追加**（顺序按 specificity 从泛到特），标量项（如 `opt-level`）**更具体者覆盖**。
- **继承而非复制**：per-target 只写差异，base 始终生效——直接针对 MoonUI「每个壳抄一份 flag」的坑。

### 6.4 编译参数进缓存键

外部 C 产物的缓存键 = `源文件 mtime + 编译器 + cflags/ldflags 的 hash + target 三元组`。
flag 变了必须重编，否则重演 MoonUI「改 flag 没 clean、`dead_strip` 静默失效」的坑（T233/T157）。

**现状提醒（v1.1 补）**：lx 现在**没有任何构建缓存**——每次 `lx build` 都编到 `temp_dir()/lx-<stem>-<pid>.c`（`main.rs:986`），进程退出即散。所以本节不是「改进现有缓存键」，而是**新增一层外部 C 产物缓存**，应显式记进阶段 0 的工作量；否则 §10「改 flag 后缓存键变化、触发重编」这条测不了。

### 6.5 编译器方言与 v1 支持范围

| 方言 | flag 形态 | v1 |
| --- | --- | --- |
| GCC / clang | `-lfoo`、`-framework Cocoa`、`-std=c99` | **支持**（先验证通路） |
| MSVC | `foo.lib`、`/link`、`/Gy` | 后置（Windows 若要，先走 MinGW/Clang-Cl 规避翻译） |

明确写进设计：**v1 只承诺 GCC/clang 方言**。交叉编译入口已随阶段 0 完整交付：`--target` 选目标（`build`/`run`/`lx target` 三处同优先级：`--target` > `LX_TARGET` > 宿主探测）、`--cc`（或 `CC` 环境变量）给交叉编译器前缀（`aarch64-linux-gnu-gcc`）、`--sysroot <路径>` 给 sysroot（以 `--sysroot=<路径>` 进 cflags，GCC/clang 都认，进 FFI 对象缓存键）；**不做二进制自动探测**——目标与宿主不同而编译器仍是默认 `cc` 时，构建在 stderr 打一行提示教用户指定工具链，`lx target` 子命令可先查看生效的 os/arch/triple/cc/sysroot。产物名（默认输出与 `--split` 中间目录名）按**目标**平台判 `.exe`，不再按宿主 `cfg!(windows)` 误判。

### 6.6 按 OS / 架构差异的全维度清单（不止「同一 C 文件的编译参数」）

除「同一份 C 在不同 OS 编译参数不同」外，至少还要覆盖这些维度，统一收进 §6.3 的 cfg 模型，别散落 `if cfg!`：

| 维度 | 具体差异 | 例子 |
| --- | --- | --- |
| 架构 / 指针宽度 | arch、32/64 位 ABI、对齐 | x86_64 vs aarch64、`-arch arm64`、指针宽度影响 `*T` 布局 |
| 编译器方言 | toolchain | GCC/clang 的 `-l`/`-framework` vs MSVC 的 `.lib`/`link.exe` |
| 构建模式 | profile | debug `-O0 -g` vs release `-O3`；lx 现用 `LX_OPT_LEVEL`（`main.rs:1161`，`0/1/2/3/s`，默认 `-O1`）控制**生成代码**的优化级别，FFI 的 cflags 要跟它对齐。`LX_PROFILE` 只在 `main.rs:138` 的 help 文本里出现，且注明「仅 lx.sh 用」，**不是**代码生成 profile，别拿它当依据 |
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

## 7. DESIGN 三个待定项（后期，别和前两阶段捆绑）

> 位置更正（v1.1）：这三项在 **§23.1 / §23.3 / §23.5**，不是 §24。§24 是「P1-01…P1-09 决议」，不含 FFI 待定。

| 待定项 | 为什么难 | v1 边界建议 |
| --- | --- | --- |
| 闭包与 FFI 交互（DESIGN §23.1，`:1343`） | 闭包捕获环境影响调用约定，环境提升即移动（§24.3） | v1 不允许闭包作 extern 实参；函数指针兼容另立 |
| FFI 函数指针兼容（DESIGN §23.3，`:1357-1358`） | lx 函数类型与 C 函数指针签名/调用约定不同 | v1 不支持回传/传递函数指针 |
| FFI 线程注册注销（DESIGN §23.5，`:1376`） | 外部线程进 runtime 要注册；阻塞要走 `lx_gc_blocking_enter/exit` | v1 只支持「lx 线程同步调用 C」，不支持 C 回调进 lx。**但见 P15：`blocking_enter/exit` 当前无人调用，「同步调用 C」本身就会拖住 STW** |

三项都属另一个量级，建议阶段 3 单独设计，不阻塞阶段 0-2。

## 8. 必须作者拍板的问题汇总

作者已于 2026-12-16 逐条拍板，下表「决议」列即最终口径（不再是建议）；实现照此执行，改口径需重新拍板。

| 编号 | 问题 | 选项 | 决议（2026-12-16 拍板） |
| --- | --- | --- | --- |
| P1 | 语法形态 | A) `#[ffi(...)] extern fn` 统一属性；B) MoonBit 式独立 `#borrow` + `extern "c"` | **A**：统一 `#[ffi(...)] extern fn`，复用属性体系（原建议即 A） |
| P2 | `borrow` 落地强度 | A) 弱（文档+lint，v1）；B) 强（sema 豁免借用检查） | **A 弱落地先行**（文档+lint，不进 sema），B 后置 |
| P3 | bool 表示 | A) 映射 `int` 并归一化 0/1；B) C `bool`（`<stdbool.h>`） | **B**：C `bool`。后端本来就发 `bool`，struct 字段实测也是 `bool`；选 A 会造出两套约定并撞 P12（v1.1 已定，拍板确认） |
| P4 | 字符串传法 | A) 整体 `lx_str`；B) 拆 `char* + len` | **B 先做、A 后置可选**（拍板确认；§5.1 与本节已对齐） |
| P5 | 配置节名/形状 | `[[native]]` / `[[ffi]]` + `[*.build.target]` 等 | **`[[ffi]]` 系列**（作者 2026-12-16 改：用 `ffi` 与 `#[ffi]` 属性对应，不用稿子原建议的 `native`）。结构照 §6.3，只换节名 |
| P6 | MSVC 支持 | v1 只 GCC/clang；或 v1 含 MSVC | **只 GCC/clang**，Windows 走 MinGW/Clang-Cl；保留 `--target` 前缀与 `--sysroot` 入口（原建议即此） |
| P7 | 错误映射 | FFI 失败 → `Result` 还是 `panic` | **不自动映射，由包装函数决定**（贴 Result 为主）；细则见 P11（原建议即此） |
| P8 | 指针/句柄类型表示 | A) 新 `Ptr<T>` 不透明句柄；B) `u64` 承载；C) `#[ffi]` 内隐式 `void*` | **A**：`Ty::Ptr` 独立、parser 零改动；完整规格见 §8.1（v1.1 已定，拍板确认） |
| P9 | `borrow` 实参的调用期 GC 根 | A) 调用点自动压根；B) sema 拒绝非变量实参 | **A+C**：调用点压根（视图跨块时），且与 P15 叠加——keep 必须在 `blocking_enter` 之前（§8.1 v1.1 重写） |
| P10 | `owned` 与 move/`defer` 边界 | 见 §8.1 四个子问题 | **全套**：按已移动处理、拒 Copy、复用 `LX0201`、禁双重释放（原建议即此） |
| P11 | FFI 错误映射细则 | 见 §8.1 四行表 | **全套**：不自动映射返回码；`NULL`→`Option<Ptr<T>>`；标准 `FfiError`；`last_error()` 读 errno（原建议即此） |
| P12 | struct/枚举按值跨 FFI | A) 只允许纯标量字段；B) 一律禁止 | **A**：只允许字段全为标量/定长数组的 struct 按值传，其余 sema 拒绝并提示 `Ptr<T>`（原建议即此） |
| P13 | `extern fn` 可见性与符号去重 | 见 §8.1 四行表 | **全套**：沿用可见性；按 symbol 去重；异签名同符号报错；缺省用 lx 函数名；形参名校验 `LX0319`；borrow/owned 互斥（原建议即此） |
| P14 | GC 口径裁决（P2 的前提） | 以 DESIGN（非移动 tracing）为准 / 以资源规范为准 | **以 DESIGN 为准**（v1.1 已裁决落地，§1.4；拍板确认） |
| P15 | FFI 阻塞期的 GC 停世协议（v1.1 新增） | 见 §8.1 | **C+A**：codegen 在每次 extern 调用外包 `blocking_enter/exit`（C），enter 内部改走 `mark_waiter`（A）；borrow 实参 keep 在 enter 之前；同步改 DESIGN §24.8 |

### 8.1 本轮新增空白的选项与后果

#### P8 指针 / 句柄类型表示（**已定稿：方案 A**，先于 §3/§4）

现状：`Type`（`ast.rs:647`）只有 `Path/Ref/Array/Slice/Tuple/Fn/Dyn/Never`；`Ty`（`sema.rs:126`）只有 `Unit/Never/Bool/Char/Int/Float/Str/Named/Ref/Array/Slice/Tuple/Fn/Param/Future/Error`。**两处都没有指针/句柄种类**，而 §3.2、§4 已经在引用 `*T`。

| 选项 | 说明 | 代价 | 后果 |
| --- | --- | --- | --- |
| **A `Ptr<T>` 不透明句柄（已选）** | 只可传参、返回、比较、判空、移动；不解引用、不做指针算术 | 动 `Ty` / `render` / `is_share` / codegen 四处（**parser 零改动**，见下） | 语义最干净；`share` 推导与 `defer` 释放都有明确落点。**`FILE*`/`sqlite3*` 需要外部类型名，v1 尚不能直接表达**（见下「v1 适用范围」） |
| B 句柄用 `u64` 承载 | 学 fd 的做法 | 零改动 | 32 位平台指针宽度会被截断（实错）；任意整数可当句柄混用，类型安全全丢 |
| C `#[ffi]` 内隐式 `void*` | 只在 extern 声明里出现 | parser 改动最小 | 形成「半私有类型」，sema 无法做 move/share 推理，P10 无处落地 |

##### P8 定稿规格

**语法：`Ptr<T>` 复用泛型路径，parser 与 tree-sitter 零改动。**

这是本轮最重要的实现洞察：`Vec<T>`/`Option<T>`/`Result<T,E>` 在语法层都只是普通的 `Type::Path { path:["Vec"], args:[T] }`，识别发生在 sema 里按名字特判（`sema.rs:2836` 的 `"Vec"` 分支、`:741` 的 `install_builtin_types`）。`Ptr<T>` 走同一条路径即可，**不需要新关键字、不需要动 `ty_core`、不需要动 `grammar.js`**（`grammar.js` 的 `type_arguments` 已能解析任意泛型实参）。

**v1 适用范围（v1.1 补，原论证过强）**：`T` 必须是 sema 已知类型。`Ptr<sqlite3>` 会报 `LX0207: 未知类型`（实测），`Ptr<Unit>` 同样非法（lx 的 unit 写作 `()`）。所以：

- v1 支持 `Ptr<()>`（纯地址句柄，C 侧同样是 `void*`）与 `Ptr<lx 已声明类型>`；
- 「泛型实参在 C 侧未必有对应类型」的论证仍然成立（反正发 `void*`），但 **sema 侧的类型名必须先存在**；
- `FILE*`/`sqlite3*` 这类外部不透明名的声明形式（`extern type name;`）本稿不设计，列阶段 2 可选扩展。在那之前，对外部库句柄一律用 `Ptr<()>`，类型语义靠包装 struct 承载。

**类型表示：独立为 `Ty::Ptr(Box<Ty>)`，不并入 `Ty::Named`。**

理由：`is_share`（`sema.rs:10377`）是穷举 match（含 `Ty::Named`/`Ty::Ref`/`Ty::Future` 分支），独立变体会**强制**编译器提醒每个需要决策的位置（share、移动、诊断），不会像 `Named` 那样静默落到通用分支；也为将来 open 裸指针运算留了落点。语法层的 `Path{name:"Ptr"}` 在 sema 入口处转成 `Ty::Ptr`。

| 能力 | 允许 | 说明 |
| --- | --- | --- |
| 传参 / 返回 | ✅ | extern 声明的参数与返回类型 |
| 比较相等 / 判空 | ✅ | 判空走 `Option<Ptr<T>>` |
| 存入 struct 字段 / 容器元素 | ✅ | `Vec<Ptr<T>>` 合法 |
| 移动 | ✅ | 不 `Copy`，见下 |
| 解引用 `*p` | ❌ `LX0316` | 不透明句柄不暴露 pointee |
| 指针算术 / 索引 | ❌ `LX0317` | 同上 |
| 缺泛型实参 `Ptr` | ❌ `LX0318` | 句柄类型必须带 `T`（**纯地址写 `Ptr<()>`**；`Ptr<Unit>` 会报 `LX0207`，`Unit` 不是 lx 的类型名） |
| 实参是未知类型 | ❌ `LX0207`（既有） | `Ptr<sqlite3>` 现在过不了，见下「v1 适用范围」 |
| 从整数铸造 | ❌ 不提供 | 只能由 `#[ffi]` 声明的 C 函数产出，防止野生指针 |

- **`Copy`**：`Ptr<T>` **不是 `Copy`**。C 里复制 `FILE*` 是常见操作，但 lx 无法知道哪个副本负责释放，默认 Copy 会直接埋双重释放。v1 不提供 `.dup()`；需要共享就传 `&Ptr<T>`。
- **`share`**：`is_share` 加 `Ty::Ptr(_) => false`，与资源规范 §17.2「FFI 指针默认不 share」一致；跨线程必须 `unsafe share`。
- **codegen**：`CTy::Ptr` 统一发 `void*`（擦掉 `T`）。不用 `T*` 的理由：泛型实参在 C 侧未必有对应类型，且不完全类型本就是个不透明名字；`void*` 免去隐式转换告警。`Ptr<()>` 与 `Ptr<T>` 在 C 侧同形，靠 lx 侧类型区分。
- **可空**：C 的 `NULL` 用 `Option<Ptr<T>>` 表达；v1 不做 niche 优化（`None`/`Some` 仍是两级 enum），布局代价交给后续。**但 `extern fn` 本身只返回 `Ptr<T>`，不返回 `Option<Ptr<T>>`**——否则 C 侧就要返回 lx 的 `Option` 结构，与 §4/§5「只承诺标量 + `lx_str`/`void*`」冲突。`Option` 由 lx 侧的包装 fn 判断 `NULL` 后构造（P11）。
- **释放**：包装类型持有 `Ptr<X>`，`close()`/`defer` 里调 `extern fn x_free(p: Ptr<X>)`；`owned` 参数传出去后 lx 侧不再负责（P10）。

**实现时机：FFI 阶段 2。** 本稿定的是口径；按本仓库「口径未定的语法别先写 parser」（TASKS.md 第 50 行 P2 条同一原则）的规矩，代码与 extern 通路一起落，不单独先加一个无产出路径的类型。

**阶段 2 实现清单**（含验证，均不超过 ~10 行改动）：

| 位置 | 改动 |
| --- | --- |
| `sema.rs` 类型解析入口 | `Path{name:"Ptr", args:[T]}` → `Ty::Ptr(T)`；校验实参个数（`LX0318`）与实参类型可解析（`LX0207`） |
| `sema.rs` `Ty` 的 `render()`（`:202`） | 加 `Ty::Ptr(t) => format!("Ptr<{}>", t.render())` |
| `sema.rs:10377` `is_share` | 加 `Ty::Ptr(_) => false` |
| `sema.rs` 一元/二元运算检查 | `Deref`、算术、索引遇到 `Ty::Ptr` 报 `LX0316`/`LX0317` |
| `codegen.rs` `CTy` 枚举 | 加 `CTy::Ptr`，映射到 `"void*"` |
| `codegen.rs` `mangle_ty`（`:1500` 附近） | **穷举 match，加 `CTy::Ptr` 会直接编译失败**——必须补名字（如 `"p"`），否则同一模板会为不同 `T` 生成重名 typedef |
| 测试 | `cargo test -p lx` 加三个负向例（解引用、算术、缺实参）+ 一个正向例（传参与比较） |

> 错误码 `LX0316`/`LX0317`/`LX0318` 当前未被占用（仓库现有最大是 `LX0315`），可直接用。

#### P9 `borrow` 实参的调用期 GC 根保护（**v1.1 重写**）

非移动 GC 只保证「不搬家」，**不保证「不在你持有期间回收」**。资源规范 `:1543` 已经踩过同类坑（panic 载荷改为「借用 + GC 根」才修掉跨线程 use-after-free）。

**先纠正 v1 初稿的两处事实错误**：

1. **`lx_gc_scope_push/pop` 不产生根。** `lx_gc_scope_push`（`codegen.rs:3257`）只是把 `lx_gc_enter()` 的标记（`keep_n`、`top` 两个水位）压栈，`scope_pop` 调 `lx_gc_leave` 回退水位（`:3252`）。它唯一的作用是「块结束时把本块登记的根**撤掉**」，本身不登记任何东西。
2. **同块临时值已有根。** 所有分配都走 `lx_gc_new`（`:3703`），它 `lx_gc_alloc` 后立刻 `lx_gc_keep(p)`；keepbuf 直到块 `scope_pop` 才回退，而 STW 会扫每个线程的 keepbuf（`lx_gc_mark_all`，`:3392`）。所以 `f(s.trim())` 里的 `trim` 结果**在块内是安全的**，v1 初稿的「可能没有根」不成立；选项 B 的「`let` 临时值仍可能不在根活跃区间」也不成立。

**真正的缺口（v1.1 定位）**：`lx_str_slice`/`trim_*` 返回的是**原缓冲的内部视图**（`codegen.rs:2732` 直接 `s.data + lo`），视图本身不持有对象。若视图**跨块存活**（存进 struct 字段、返回给调用者、捕获进闭包），原缓冲所在的 `lx_gc_new` 块已 `scope_pop`、keep 早已撤销，只剩「视图指针是否还被某个根扫到」——`lx_gc_find_containing`（`:3340`）能把内部指针算回所属对象，所以只要视图落在某个被扫的根槽里就是安全的；落在**未登记**的位置（C 侧保存的 `char*`）就不是。

| 选项 | 说明 | 后果 |
| --- | --- | --- |
| A 只在**视图跨块**时压根 | extern 调用点对 `&str` 实参生成显式 `lx_gc_keep(视图.data)`（或把视图整块 `lx_gc_push`），返回后由外层块 `scope_pop` 统一撤 | 精准；成本是每个 `&str` extern 实参一条 keep（不是一对 push/pop） |
| B sema 拒绝非变量实参 | 强制 `let t = s.trim()` 后再传 | **不解决**：`let` 出来的视图照样跨块悬垂，拒绝临时值只是换了写法 |
| C 不特殊处理，靠 `find_containing` | 依赖「视图必在某个被扫根槽里」 | 调用期成立，**C 侧保存指针时失效**——而 `borrow` 的语义正是「C 侧不保存」，所以 C 是一个可辩护的选择，但需要 sema 强制校验 |

建议 **A + C 的组合**：`borrow` 参数走 A（显式 keep），同时把 P2 的 `borrow` 落地强度从纯文档提到「至少 lint」（C 侧保存指针无法被编译器证明，只能靠契约）。

**另需覆盖返回值窗口（v1.1 新增）**：`fn mk(): str { "a" + "b" }` 生成的 callee 是 `return lx_str_concat(...)`（实测 `/tmp` 探针），caller 拿到后才 `lx_str v = lx_mk(); lx_gc_push(&v, ...)`。若 callee 返回值在 caller 登记前发生 GC，同样丢对象。这是**既存缺口**，FFI 让它更容易触发（C 函数返回的 `lx_str` 若由 lx 回调分配）。P9 的测试要同时覆盖「borrow 传视图」和「extern 返回 str」两条路径。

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
| `borrow`/`owned` 引用了不存在的形参名 | 报错（建议新码 `LX0319`） |
| 引用了匿名形参（`Param.name == None`） | 报错（同上）；`extern fn` 的形参是否强制具名，P13 一并定 |
| 同一形参既 `borrow` 又 `owned` | 报错（契约互斥） |

#### P15 FFI 阻塞期的 GC 停世协议（**v1.1 新增，安全缺口**）

DESIGN 把 `lx_gc_blocking_enter/exit` 当成「阻塞线程不被 GC 等待」的护栏（`:1589` 的表格行）。**运行时没接上**：

- `lx_gc_blocking_enter` 只做 `lx_gc_t.blocking += 1`（`codegen.rs:3565`），作用是「本线程这段时间不触发回收」；
- STW 的等待等式是 `lx_gc_parked + lx_gc_safe_blocked < others`（`:3485`）；
- `lx_gc_safe_blocked` 只由 `lx_gc_mark_waiter()` 递增（`:3167`），**`blocking_enter` 不碰它**；
- 全仓库**没有任何地方调用** `lx_gc_blocking_enter()`（只出现在函数定义与一处字符串断言里）。

后果：任意一个已注册线程只要分配过就进了 `lx_gc_nthreads`，它阻塞在 C 调用里时仍计入 `others`，回收者会在 `lx_gc_cond_wait` 里一直等它返回。阶段 1「lx 线程同步调用 C」本身就会踩到这个洞——不是 C 回调进 lx 才踩。

| 选项 | 说明 | 后果 |
| --- | --- | --- |
| A 复用 waiter 协议 | `blocking_enter` 改为同时调 `lx_gc_mark_waiter()`，`exit` 调 `lx_gc_unmark_waiter()` | 与执行器等待点同一条路径，语义一致；风险是阻塞期间该线程的根栈被回收者直扫（`mark_waiter` 的纪律正是「标记窗口内不得操作 GC 状态」），所以进入前必须先把实参压根 |
| B 只调 `blocking += 1` 并纳入等式 | 让 STW 额外扣掉 `lx_gc_t.blocking > 0` 的线程 | 不改 waiter 纪律；但要让回收者读各线程 `blocking`，需要跨线程可见性（现在是 TLS） |
| C codegen 在每次 extern 调用外包一层 enter/exit | 声明生成与调用点都自动加 | 最省心，代价是每条 FFI 调用都变成可能的 GC 触发点（`blocking_exit` 在阈值到时会收） |

建议 **C + A**：codegen 自动包 enter/exit（C），`enter` 内部走 `mark_waiter`（A）。这与 P9 叠加：`borrow` 实参的 `lx_gc_keep` 必须在 `blocking_enter` **之前**执行，否则停世窗口里刚 keep 的条目还不可见。

**注意别把它当已定案**：本项若拍板 A/C，DESIGN §24.8 / 资源规范 §17.x 的相关行要同步改——现在是「已规定、未实现」，改完才是「已实现」。

## 9. 分期落地路径（成本从低到高）

- **阶段 0（前置基建）**：target 选择器 + manifest 配置节 + `BuildSpec` 收拢 + **新增外部 C 产物缓存**。工作量含：`manifest.rs` 要能读数组字面量与带引号的嵌套表名（当前解析器读不了，见 §6.3）；缓存是从零加（当前无任何构建缓存，见 §6.4）。先把 §6 立起来，哪怕此时还没有 extern。**已完整交付（12-20）**：除上述基建外，target CLI/交叉编译入口补齐——`--target` 覆盖到 `run`、`--sysroot`/`--cc` 两个交叉入口（进 cflags 与缓存键）、`lx target` 汇报子命令、交叉目标 + 默认 cc 的工具链提示、产物名按目标判 `.exe`；回归见 `crates/lx/tests/build_target.rs` 与 `buildcfg.rs` 单测。
- **阶段 1（标量通路）**：词法 `extern` token → 无函数体的 `extern fn`（`FnDecl.body` 改 `Option<Block>`，全链路处理 `None`）→ 属性实参语法（`key = "v"` / 数组 / 无名串，见 §3.1）→ `symbol` 重命名与去重（P13）→ codegen 生成 C 声明与调用 → 用 **`getpid`/`abs`/`puts`** 验证通路。**不要用 `printf`**：lx 没有变参支持，`extern fn printf(fmt: &str, ...)` 表达不出来。此阶段不碰 sema 所有权契约、不需要 `Ptr<T>`。
- **阶段 2（字符串/指针 + 所有权）**：先落 **P8 `Ptr<T>`**（§3.2/§4 的表要等它）→ 字符串传法（B 为主、A 可选）+ NUL 终止约定 → P9 调用期根保护（视图跨块 + 返回值窗口）→ **P15 阻塞期停世协议**（阶段 1 的同步 C 调用已经会踩）→ `borrow`/`owned` 契约 + P10 边界 → P11 错误映射 → P12 struct 白名单 → 托管内存 `defer` 释放落地。
- **阶段 3（DESIGN §23.1/23.3/23.5 三待定）**：闭包/函数指针/线程注册，单独出设计稿。

**如果只先做一件**：做阶段 0 的 target 配置基建——它不依赖任何 ABI 决策，且是后续每个平台 FFI 的前提。**但「纯增益」要加个限定**：manifest 解析器要扩（数组 + 嵌套引号表名），且要在 `BuildSpec` 收拢时理顺 `main.rs` 里写死的 cc / link flag。

**口径冲突已解决（2026-12-16 作者拍板）**：lxui 复刻稿曾在待决备注里写「未定之前…不要开 FFI 阶段 0 的构建配置改动」，那是针对 **lxui 复刻**的拍板前提；本次是**纯 FFI 工作**，与该前提无关。作者已拍板 FFI 阶段 0 独立推进、那条备注对本次不作数，并在 lxui 稿同步注明（避免两处口径打架）。

## 10. 测试与验证策略

- **配置基建**：同一份 `[[ffi]]` 配置在 `os=macos/linux/windows` 下解析出的 `cflags/ldflags` 断言；改 flag 后缓存键变化、触发重编的回归。
- **ABI 映射**：每类定宽整数往返一个 C 函数；bool 0/1 归一化；字符串 A/B 两种传法各一个用例。
- **所有权**：`owned` 参数后 lx 侧不可再访问（move 语义）；`borrow` 参数调用后底层缓冲仍可用；未标注指针被拒。
- **平台**：本地 clang + `CC=gcc-14` 各跑一遍（AGENTS.md 提示 GCC/clang 对 C99 宽容度不同）；CI 的 ubuntu/windows/macOS 三平台兜底。
- **P9 根保护**：两条路径各一例——① `borrow` 传跨块视图（存进 struct 后再传给 extern）② extern 返回 `str`；压低 `LX_GC_MAX_HEAP` 强制触发 GC，在 ASan 下断言不出现 use-after-free。**不要只测 `f(s.trim())`**：同块临时值已被 `lx_gc_new` 的 keep 兜住，测它测不出缺口。
- **P12 struct 布局**：含纯标量字段（**含 `bool` 字段**，验证是 1 字节而非 `int`）的 struct 往返 C 函数，对 `sizeof` 与字段偏移做断言；含 `str` 字段的 struct 应被拒绝。
- **P13 符号去重**：两个模块声明同一 symbol 只生成一份 C 声明；异签名同 symbol 必须报错；`borrow` 引用拼错/匿名形参/既 borrow 又 owned 各报错。
- **P15 阻塞协议**：注册线程在 extern 里 `sleep`，另一线程触发 STW，断言回收在超时内完成（当前实现会挂住）。
- **ABI 边界**：`char` 往返（值域 `0..=0x10FFFF`，不发生 UTF-8 编码）、`&str` 形参的 C 类型是 `const lx_str *`、NUL 终止视图（slice/trim 结果）传给 `strlen` 的负向例。
- **门禁**：六条——`./scripts/test-fast.sh`、`lx check docs/tutorial/*.md docs/design/*.md --verify-output`、`lx reference --check`、`lx fmt --check core/*.lx $(find examples -name "*.lx" | sort) tests/core/*.lx`、`cargo fmt --check`、`! grep -rn '^AIGC:' docs/ README.md AGENTS.md .agents/ core/ examples/ tests/ crates/`（v1.1 补齐：AGENTS.md 已加入第 6 条 AIGC front-matter 检查）。

## 11. 与 TASKS.md 的关系

- TASKS.md FFI 条（P3，「大」）已含 MoonBit 蓝本备注；本稿是该条目「设计先行」要求的产出，**不另立条目、不改动看板**。
- 本稿把条目的「先定 ABI、裸指针所有权、线程注册协议」展开为可执行骨架，并新增一条条目此前没强调的前置项：**跨平台编译配置基建**（§6）。
- 实现开工前的拍板已完成（2026-12-16）：P1–P15 结论已回填本稿 §8「决议」列与 TASKS.md FFI 条备注；阶段 0+1 由作者拍板一并推进。**P15（阻塞协议）与阶段 1 的同步 C 调用捆绑落地**——它决定阶段 1 在多线程 + GC 触发时能否跑通，不能拖到阶段 2。

## 附录 A：本轮取证来源

- **lx 现状**：`main.rs`（cc 参数 4 处 `:691/740/744/1011`、`CC` 默认值 `:935/970/1736/1972`、`cfg!(windows)` 补 `.exe`、`LX_OPT_LEVEL` `:1161`）、`manifest.rs:94/204`、`ast.rs:79/51/647`、`sema.rs:126/2836/741/10377/6214`、`codegen.rs`（按位置发射）、`csplit.rs:468`（lx_str）——均为 `main` HEAD `c827bb1` 当次读数。
- **本轮（P8–P15）新增取证**：`ast.rs:647` 的 `Type` 枚举与 `sema.rs:126` 的 `Ty` 枚举均无指针/句柄种类；`codegen.rs:5416` 用户 struct 发射为 `typedef struct {name} {…}`（字段按声明顺序、无 packing，`bool` 字段实测发 `bool`）；DESIGN `:757`/`:1140`/`:1679` 非移动 mark-sweep 决议；`codegen.rs:3011`（`lx_gc_hdr`）、`:3392`（`lx_gc_mark_all`）、`:2732`（`lx_str_slice` 内部视图）、`:3340`（`lx_gc_find_containing`）的 tracing 实现证据；资源规范 `:1543`（panic 载荷「借用 + GC 根」与 ASan 报错）。
- **v1.1 修订取证（P9/P15/P8 外部类型）**：`codegen.rs:3257`（`lx_gc_scope_push` 只压水位）、`:3245`（`lx_gc_enter`）、`:3703`（`lx_gc_new` 分配即 keep）、`:3277`（`lx_gc_keep`）、`:3565`（`lx_gc_blocking_enter` 仅 `blocking += 1`）、`:3167`（`lx_gc_mark_waiter`）、`:3485`（STW 等待等式）；`parser.rs:737`（`fn_decl` 无条件读 body）、`:479/505/688`（`LX0282` 属性实参拒绝）；`manifest.rs:528`（只认 `{k=v}`）、`:581`（`unquote` 不认数组）；`main.rs:986`（每次编到临时目录，无缓存）、`:138`（`LX_PROFILE` 仅 help 文本）；实测 `Ptr<i64>`/`Ptr<Unit>` 均报 `LX0207`。
- **护栏**：DESIGN.md §24.6 / §999 / §1057 / §1589；§23.1/23.3/23.5（`:1343/`:1353/`:1372`）；资源规范 v1.1 §7.5 / §17.2（决议 C-13、C-15）；系统接口分层设计-v1.md 第 149 行。
- **MoonUI 蓝本**：本地副本 HEAD `0a3f612`（2026-12-09），排除 `_build/` 后 662 个 `.mbt`；`extern "c" fn` 464、`#borrow(` 144、`#owned` 0（另 2 次在 vendored skill 模板）；含 `_build/` 的 1173 不是源码数。`backends/native-macos/scaffold.mbt` 声明样例；`prebuild-link.js` 头注（hostOS 归一化、cc-link-flags 分层坑、flag 进缓存键 T233/T157、MSVC 方言差异）。**`moon.mod.json` 在本机副本里不存在**（v1 初稿提到其 preferred/supported-target，未能核实）。
- **取值声明**：上述条数、flag、行号都是 2026-12-16 的实测值；实现前按技能要求重新核，不要把本稿取值当永久定案。
