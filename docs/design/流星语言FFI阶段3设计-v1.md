# 流星语言 FFI 阶段 3 设计 v1：C 回调、函数指针与线程注册

> 本文件是**设计稿**，承接 `流星语言FFI设计-v1.md` §7/§9 的三个待定项（DESIGN §23.1 闭包与 FFI 交互、§23.3 FFI 函数指针兼容、§23.5 FFI 线程注册注销）。
> 文中 Liuxing 片段用 `text` 围栏，C 片段用 `c`/`text` 围栏，不参与 `lx check` 编译校验。
> 基线：阶段 0–2 已落地（`main` 合并 `feat/ffi` 后，`crates/lx/tests/ffi.rs` 17 例全绿）。本稿定阶段 3 的最小可用面。
> **后续扩展**：阶段 3 稿中的“闭包拒绝作回调 / C 返回函数指针不支持 / 手工线程 API 未提供 / extern 返回 `str` 未支持”等边界已由阶段 4 放宽或补齐，最新口径见 `流星语言FFI阶段4设计-v1.md` 与教程 23 章；本稿保留为阶段 3 当时的范围记录。

## 0. 结论摘要

阶段 3 只承诺一个方向：**lx 把非捕获顶层函数交给 C，当作 C 函数指针回调；C 可以同步或在任意外部线程调用它**。
把 C 函数指针返回给 lx 当一等值、把带捕获的闭包传给 C、C 变量参数回调（`...`）都不在 v1 内。

1. **类型语法零新增**：`extern fn` 形参位置写 `fn(T1, T2): R` 就表示 C 函数指针（裸函数地址，无 `lx_closure` 的 `env` 字段）。普通 lx 代码里的 `fn(...)` 仍是 `lx_closure`（`{fn, env}`）。
2. **回调只接受裸函数名**：调用点实参必须是可见的顶层 lx `fn`（无泛型、非 `async`、非 `blocking`）或 `extern fn` 的函数名；闭包字面量、闭包变量、方法值一律报 `LX0323`。
3. **lx → C 用自动生成的 C 适配器**：每个被用作回调的 lx 函数生成一份 `lx_ffi_cb_<name>`，拥有与 C 函数指针完全一致的签名；`extern fn` 本身已有 C ABI 声明，直接把 `&symbol` 传给 C 即可。
4. **外部线程自动注册注销**：适配器入口调用 `lx_ffi_thread_enter()`（首次进入登记进 GC 线程表，退出时 `lx_ffi_thread_leave()` 摘链释放）；lx 线程在 `extern` 调用期间被 `blocking_enter` 标记为 waiter，回调进入 lx 前先**暂停 waiter 标记并清阻塞计数**，退出时恢复，避免「一边被 GC 当已停稳直扫、一边在改堆」。
5. **panic 不穿越 C 帧**：适配器装 `lx_unwind_frame`/`lx_setjmp`，捕获到 lx Panic 时打印 `panic: ...` 并 `abort()`（C 调用方无法接收 lx 的 unwind，穿越 C 帧是未定义行为）。
6. **`str`/`&str` 回调形参做托管拷贝**：C 侧传 `(const char*, int64_t)`，适配器用 `lx_ffi_str_copy` 拷成托管 `lx_str`，回调返回后即使 C 缓冲失效、lx 侧把字符串存下来也安全；`&str` 形参在调用 lx 函数时取拷贝的地址。回调返回 `str`/`Ptr` 不支持（所有权无法约定）。

## 1. 类型与合法性

### 1.1 回调形参的声明

```text
#[ffi(symbol = "lx_apply")]
extern fn c_apply(cb: fn(i32): i32, x: i32): i32;
```

- `cb` 的 lx 类型是 `fn(i32): i32`，在 `extern fn` 里按 C 类型 `int32_t (*)(int32_t)` 发射。
- `fn mut(...)` 拒绝（`LX0321`：C 没有可变闭包调用约定）。
- `borrow`/`owned` 不能标注回调形参（`LX0319`：函数指针按值传，没有所有权移交给 C 的语义）。
- 嵌套回调（回调形参本身又带回调）拒绝（`LX0321`）。
- `extern fn` 的**返回**位置不能写 `fn(...)`（`LX0321`：C 返回的函数指针如何转成 lx 值未定，阶段 3 v1 不做）。
- 回调形参的类型映射与普通 `extern fn` 形参一致：
  - 参数：标量（`i8..u64`/`isize`/`usize`/`bool`/`char`/`f64`）、纯标量 struct、`Ptr<T>`（只借）、`str`/`&str`（`const char* + int64_t`，托管拷贝）；
  - 返回：标量、`()`、纯标量 struct；`str`、`Ptr<T>`、引用、容器、`f32` 与 `fn` 都拒绝（`LX0321`）。

### 1.2 调用点的实参检查

调用 `c_apply(cb, 1)` 时，`sema::call` 对 `FfiKind::Callback` 形参额外检查：

- 实参必须是 `ExprKind::Path` 且能解析为当前可见的顶层函数；解析不到或是局部变量（函数值变量、闭包变量）→ `LX0323`。
- 目标是顶层 lx `fn` 时：不能有泛型参数、不能是 `async`/`blocking`（`LX0323`）。
- 目标函数签名（形参类型列表与返回类型）必须与回调形参的 `fn(...)` 类型完全一致（按 `Ty::render` 比较）→ 不一致报 `LX0321`。
- 目标是 `extern fn` 时同样按签名匹配，且该 `extern fn` 的 `#[ffi]` 元数据须合法；直接将 C 符号地址交给调用处。
- 闭包字面量 `|x| x + 1` 即使无捕获也拒绝：`\(LX0323)`，理由与阶段 2 边界一致（不把闭包环境/提升语义带进 C ABI）。

## 2. 代码生成

### 2.1 `extern fn` 的 C 声明

`ExternKind::Callback` 的形参按函数指针声明：

```c
extern int32_t lx_apply(int32_t (*a0)(int32_t), int32_t a1);
```

回调形参内部的 `str`/`&str` 在函数指针参数表中展开为 `const char *, int64_t`：

```c
/* cb: fn(str): i64  →  int64_t (*cb)(const char *, int64_t) */
```

调用点：先写临时变量，再进入 P15 的 `lx_gc_blocking_enter`，因为函数指针本身只是地址，不需要 `lx_gc_keep`。lx 函数实参写 `&lx_ffi_cb_<fn>`；`extern fn` 实参写 `&<symbol>`。`extern fn` 作为回调直接使用时，不额外生成包装。

### 2.2 lx 函数的 C 适配器

对每个被用作回调的 lx 顶层函数 `f` 生成一次（缓存复用，`--split` 下随调用点所在单元）：

```c
static int32_t lx_ffi_cb_f(int32_t a0) {
    int _cb_saved = 0;
    int _cb_reg = lx_ffi_thread_enter(&_cb_saved);
    lx_gc_scope_push();
    lx_unwind_frame _uf;
    _uf.prev = lx_unwind_top;
    lx_unwind_top = &_uf;
    if (lx_setjmp(_uf.jb) == 0) {
        lx_str _s0 = lx_ffi_str_copy(a0, a0_len); /* 仅 str/&str 形参时生成 */
        int32_t _r = lx_f(_s0);
        lx_unwind_top = _uf.prev;
        lx_gc_scope_pop();
        lx_ffi_thread_leave(_cb_reg, _cb_saved);
        return _r;
    } else {
        lx_unwind_top = _uf.prev;
        lx_gc_scope_pop();
        lx_ffi_thread_leave(_cb_reg, _cb_saved);
        fprintf(stderr, "panic: %.*s\n", (int)lx_panic_msg.len, lx_panic_msg.data);
        lx_panicking = 0;
        abort();
    }
}
```

- `&str` 形参：`_s0` 是 `lx_str` 值，调用 lx 函数时传 `&_s0`（匹配 lx 生成的 `const lx_str *` 形参）；`str` 形参直接传 `_s0`。
- `Ptr<T>` 形参直接传 `void*` 值，不制作拷贝也不接管所有权（回调内按只借使用；语言层没有回调形参的 owned 契约）。
- 返回纯标量 struct 时 `_r` 用对应 struct 类型接收；返回 `()` 时直接调用并在成功分支 `return;`。
- 适配器与 lx 函数原型在同一编译单元/头文件里可见；适配器定义排在所有 lx 函数原型之后、lambdas 段内。

### 2.3 线程注册注销协议（P16）

运行时新增两个 `static` 函数（放在 `lx_gc_thread_exit` 之后）：

```c
static int lx_ffi_thread_enter(int *saved_blocking) {
    int registered = 0;
    if (!lx_gc_tls_ready) {
        lx_gc_tls_init();      /* 外部线程首次进入：建根栈、登记进 lx_gc_threads，mt 开关置位 */
        registered = 1;
    }
    int n = lx_gc_t.blocking;
    *saved_blocking = n;
    lx_gc_t.blocking = 0;      /* 回调体是 lx 代码，不再是阻塞在 C 里 */
    for (int i = 0; i < n; i += 1) lx_gc_unmark_waiter();
    return registered;
}

static void lx_ffi_thread_leave(int registered, int saved_blocking) {
    if (saved_blocking > 0) {
        lx_gc_t.blocking = saved_blocking;
        for (int i = 0; i < saved_blocking; i += 1) lx_gc_mark_waiter();
    }
    if (registered) {
        lx_gc_thread_exit();   /* 摘链、free 私有缓冲、tls_ready = 0 */
    }
}
```

协议细则：

- **新外部线程**：`lx_gc_tls_ready == 0` → `lx_gc_tls_init()` 登记后 `registered = 1`；回调返回后 `lx_gc_thread_exit()` 注销，线程不向 runtime 留残留。若外部线程连续多次调用回调（如 C 层循环），每次回调各自进入/退出即可，不要求 C 手工保活注册。
- **lx 线程同步回调**：线程已在 GC 表里（`registered = 0`）。同步回调发生时，该线程很可能正处在 `extern fn` 调用内，`lx_gc_t.blocking = n > 0` 且被 `mark_waiter` 计了 n 次 `safe_blocked`。进入前保存 `n`、清零阻塞计数、撤销 n 次 waiter；回调里的 lx 代码按普通 mutator 运行（分配可触发回收、可在安全点停车）。离开时先恢复阻塞计数并重新 `mark_waiter()` n 次，再由外层 `lx_gc_blocking_exit()` 在真正返回 C 后收尾。
- **嵌套回调**：内层 `enter` 看到当前线程已 ready，不会重复注册；`saved_blocking = 0`，不改变外层标记；离开时什么也不做。若回调内再调用 `extern fn`，内层 `blocking_enter/exit` 成对增减，离开后外层状态与进入前逐位一致。
- **GC 根扫描**：回调体通过 lx 函数生成代码自己的局部根栈/参数槽登记根；适配器里的 `_s0` 在调用 lx 函数前由 lx 函数形参槽登记，字符串拷贝本身由 `lx_gc_scope_push/pop` 的 keep 缓冲兜根。适配器退出前先 pop scope 再注销线程，保证注销时私有缓冲里不再有存活条目。
- **不提供 C 侧手工 API**：本协议由生成的适配器自动调用；C 适配层不直接调用 runtime 的 static 函数（`adapter.c` 与 lx 生成 C 分开编译，static 符号不可见）。需要把 lx 函数暴露给外部线程时，把 lx 函数名作为回调传给 C 库（C 库保存函数指针并在自己的线程里调用）即可。

### 2.4 panic 屏障

适配器在调用 lx 函数前压入 `lx_unwind_frame`。lx 函数内 `panic(...)` 时 `longjmp` 落到适配器的 `else` 分支：先还原 `lx_unwind_top`、`lx_gc_scope_pop()`、`lx_ffi_thread_leave()`，再打印 `panic: <消息>` 到 stderr，复位 `lx_panicking` 并调用 `abort()`。**不允许 panic 穿过 C 帧返回给 C 调用方**（C 无法感知 lx 的 unwind 协议，继续执行会破坏 C 栈状态）；v1 选择 fail-fast（进程 abort），文档与教程明确写出。

## 3. 备选与取舍

| 问题 | 备选 | 取舍 |
| --- | --- | --- |
| 回调类型语法 | A) 新增 `extern fn(...)` / `*fn` 类型语法；B) 复用 `fn(...)` 在 extern 形参位置表示 C 函数指针（采用） | B 不新增词法/AST 类型、不改 parser；普通 lx 位置语义不变，仅在 `extern fn` 形参位置解释为 C 函数指针，实现面集中在 sema `analyze_ffi` 与 codegen `ExternSig` |
| 闭包能否作回调 | A) 支持无捕获闭包；B) 全部拒绝（采用） | 捕获闭包的环境提升与 C 持有函数指针的生命周期无法自动对齐（C 可能异步/跨线程调用）；无捕获闭包还要判「提升后是否仍无捕获」并定义何时可转裸指针。v1 统一拒绝，报 `LX0323` 并提示写顶层 `fn` |
| 适配器还是要求 C 侧写 trampoline | A) lx 编译器自动生成适配器（采用）；B) 要求 C 适配层提供 `lx_cb_*` 包装 | A 让 `#[ffi(symbol=...)] extern fn` 单独声明即可用；B 把线程注册/panic 屏障/str 拷贝责任转嫁给用户且极易漏 |
| 外部线程注册粒度 | A) 每次回调自动 enter/leave（采用）；B) 要求 C 显式 register/unregister | B 需要暴露公共符号给 adapter.c，且 C 库线程生命周期不受用户控制（pthread 入口在库里），无法可靠手工配对；A 对每次回调配对，异常路径也能覆盖 |
| 回调 panic 处理 | A) abort（采用）；B) 吞掉并返回零值；C) 让 longjmp 穿过 C 帧 | B 会把错误静默成合法返回值，C 侧无法区分；C 是未定义行为。A 明确 fail-fast |
| 回调 str 参数 | A) 栈上借用视图；B) 托管拷贝（采用） | A 在回调返回后失效，用户若把字符串存进 lx 对象/drop 里就是悬垂；B 多一次拷贝，但语义与 lx 字符串所有权一致、GC 可追踪。C 侧回调期间的 `(const char*, int64_t)` 仍是只读借用 |
| 返回函数指针给 lx | A) v1 不支持（采用）；B) 增加 `CFn<...>` 类型 | B 会引入新的一等函数值表示与调用约定，超出阶段 3 最小可用面；留待后续需要（如事件循环）再立项 |

## 4. 边界（明确不做）

- 闭包/捕获环境作为回调（`LX0323`）；方法值、trait 对象、泛型函数实例作为回调（`LX0323`）。
- `extern fn` 返回函数指针；把 C 函数指针存进变量再转交（`let p = c_apply;` 或把 `c_apply` 当回调传）；函数指针作 struct 字段或容器元素。
- 变参回调、C++ 成员函数指针、`extern "system"` 等其它调用约定。
- 用户可调用的显式线程注册/注销 API（如 `ffi_thread_enter()`）；自动适配器已覆盖 C 回调路径，手工 API 留待有引擎集成需求时另行设计。
- 外部线程跨多次独立 `adapter.c` 调用之间保活 GC 注册（每次回调进入/退出；若 C 库把回调指针长期保存反复调用，每次调用都会重新 enter/exit，功能正确但每次有 TLS 建表/释放开销）。

## 5. 测试策略

- **正向**：lx 顶层函数作回调（标量、纯标量 struct、`Ptr<T>`、`str`/`&str` 参数与标量/struct/`()` 返回）；`extern fn` 直接作回调；C 侧同步调用（`c_apply(cb, x)`）；C 侧保存函数指针后跨线程/延迟调用。
- **GC 与线程**：外部线程回调中分配大量 lx 字符串与容器，压低 `LX_GC_THRESHOLD` 触发回收，主线程同时分配；确认不崩溃且 GC 能等待/识别注册线程并可正常回收。同步回调来自 lx 线程且回调内再次调用 `extern fn sleep`，另一线程触发 GC，验证 `blocking`/waiter 状态正确恢复不挂死。
- **str 语义**：C 回调参数传栈/堆临时缓冲，回调返回后 C 立即覆写缓冲；lx 侧把参数存进 `Vec<str>` 返回后再打印，验证托管拷贝仍为原内容。
- **panic 屏障**：C 调用 lx 回调，回调内 `panic("cb-boom")`，子进程应非零终止（SIGABRT），stderr 含 `panic: cb-boom`。
- **负向**：闭包字面量作回调 `LX0323`、闭包变量作回调 `LX0323`、泛型/async 顶层函数作回调 `LX0323`；回调签名不匹配 `LX0321`；回调形参带 `borrow`/`owned` `LX0319`；`fn mut` 回调 `LX0321`；回调返回 `str`/`Ptr`/嵌套回调 `LX0321`。
- **门禁**：六条照旧；`cargo fmt --check`、`lx check docs/tutorial/*.md docs/design/*.md --verify-output`、`lx reference --check`、`lx fmt --check core/*.lx $(find examples -name "*.lx" | sort) tests/core/*.lx`、AIGC 检查。
