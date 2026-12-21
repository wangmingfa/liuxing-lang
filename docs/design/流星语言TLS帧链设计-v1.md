---
title: 流星语言 TLS 帧链设计 v1
summary: "把展开路径上要用的局部量从 C 自动存储期搬到线程静态帧值槽，让 C11 7.13.2.1 的「longjmp 后不确定值」规则根本不适用，而不是靠 volatile 逐类型打补丁。本稿给出：现状实测（默认 -O1 下聚合量与捕获单元指针已经出错）、帧链形状与生命周期、三个必答问题、三方案对比与推荐、改动面与分阶段落地、三档 -O 的验证策略。"
doc_version: 1
status: 设计稿（待评审，不含实现）
date: 2026-12-12
related: 流星语言资源、异步与并发设计规范-v1.1.md §5.7、README.md 已知限制第 27 条
language: zh-CN
---

# 流星语言 TLS 帧链设计 v1

> 本文件是**设计稿**，只讨论「展开（panic-unwind）路径上的局部量怎么可靠存活」，不改语法、不改语义。
> 文中的 Liuxing 片段一律标 `text`，C 片段标 `c`，都不参与 `lx check` 的编译校验（门禁会跳过没有 `lx` 围栏的文件）。
> 现状基线：`cfb4a1b`（§5.1 预扫描 + 标量 `volatile`）之后、`17c91a5` 之前的行为，代码未变。

## 0. 结论摘要

1. **现行机制只解决了标量。** `cfb4a1b` 给「defer 体按值读、且没被取地址、且是标量」的槽位加 `volatile`。聚合量、捕获单元指针、async/任务体三类都不在覆盖范围内，其中前两类不是「形式 UB」，而是**今天就能打错的实缺陷**（见 §1.5）。
2. **volatile 是补丁，帧链是解法。** `volatile` 让对象「不被当成不确定值」，属于在 C11 7.13.2.1 这条规则里讨价还价；把槽位搬到**非自动存储期**（线程静态帧值槽）则让这条规则**根本不适用**，不需要逐类型判 `is_unwind_scalar`。
3. **推荐方案 C：只把「清理路径触达」的局部量放进帧值槽。** 代价正比于 `byval ∪ addr` 集合大小（每函数个位数），并且天然覆盖聚合量、捕获单元指针、被取地址的标量——正是现在的活缺陷。
4. **async 状态机字段不进链。** `e->v_k` 本来就在堆上，不受该规则管辖；任务会被 work stealing 挪线程，进 TLS 反而错。
5. **改动面集中在 `crates/lx/src/codegen.rs`**：运行时前导 1 处、块降落垫 1 处、早退弹链 1 处、槽位声明 10 处、读侧 1 处、捕获单元声明 4 处、async/task 体补预扫描 2 处、任务/线程边界复位 4 处。无 ABI 变化（只影响生成的 C）。
6. **分三步落地**：阶段 1 用值槽消掉两项活缺陷（不碰标量），阶段 2 把标量也搬进去、`volatile` 降级为读侧标注，阶段 3 退掉 `LX_RELOAD` 并改写 README 第 27 条。

## 1. 现状：现在的帧里只有 `jmp_buf`，值还在栈上

### 1.1 两个机制叠在一起

`cfb4a1b` 之后是这样两件事配合的：

- **预扫描**：进入函数体前用 `UnwindReads` 走一遍 AST，得到 `byval`（defer 体里按值读到的名字）与 `addr`（任何位置取过地址的名字）两个集合。
- **发射期打标**：`decl_q()` 给「标量 ∧ 在 byval ∧ 不在 addr」的槽位加 `volatile`，同时记进 `unwind_vol` 供事后对账。

```c
// 生成结果（真实产物，clang -O0 之外的档位才有意义）
volatile int64_t v_k = INT64_C(0);   // 标量：defer 体按值读 → 加限定符
P v_s = ((P){.x = 0, .y = 0});       // 聚合量：跳过，见 §1.5 缺口 ③
```

两道对账（`debug_assertions` 下才开）守的是「走查器漏了读法」与「某个声明点没走 `decl_q`」：

| 断言 | 位置 | 守什么 |
| --- | --- | --- |
| `check_defer_reads` | `codegen.rs:7932`（断言 7934） | 发射期真正按值读到的名字，预扫描必须收过；其中「标量 + 没取址 + 不是捕获单元」必须真拿到 `volatile` |
| `debug_check_vol_addr` | `codegen.rs:7963` | 声明成 `volatile` 的槽位，函数体里不能出现它的地址 |

### 1.2 帧的真身：只有控制流恢复信息

```c
/* codegen.rs ~1995，C 前导模板 */
typedef struct lx_unwind_frame {
    struct lx_unwind_frame *prev;
    jmp_buf jb;
} lx_unwind_frame;

static __thread lx_unwind_frame *lx_unwind_top;
static __thread int lx_panicking;
static __thread lx_str lx_panic_msg;
```

关键点：**链上只有「跳回哪里」，没有任何「值」**。值仍然留在 `lx_g` 的 C 栈帧里，也就是 C11 7.13.2.1 说的「automatic storage duration … local to the function containing the setjmp … changed between the setjmp invocation and longjmp call」——这正是规则管辖的对象。

实测尺寸（macOS arm64，`sizeof(jmp_buf)=148`）：帧头 160 B，加 `payload/water/bytes/on_heap` 后 184 B（+15%）。

### 1.3 装帧点与弹出点

装帧点（`lx_unwind_top = …`）在全仓 `codegen.rs` 里出现 12 处（另有测试断言里的字符串匹配不计）：

| 用途 | 位置 | 备注 |
| --- | --- | --- |
| 任务体入口 | `lx_rt_run` ~2984 | 装一次，panic 时记 `t->panicked` |
| async 状态机 step | ~5175 | 每次 step 装一次，挂起前弹净 |
| spawn 任务体 | ~6068 | 同上 |
| OS 线程体 | ~12784 | 线程启动时装一次 |
| `spawn` / `spawn_blocking` 包装 | ~12851 / 12855 / 12922 | 任务帧 |
| `LX_GUARD` 宏 | ~2026 | 单个清理动作的保护区 |
| 块级降落垫 | ~9187 | 每个块一个，见下 |

块级降落垫（`gen_block_impl`）**无条件**给每个块装帧，连没有清理的 `while` 体也装。真实产物（`lx_g`）里能看到 `_lx_u29` 就是这么来的：

```c
static int64_t lx_g(void) {
    lx_cleanup_report _lx_rep = {0};
    lx_unwind_frame _lx_u31;                 /* 函数体帧 */
    _lx_u31.prev = lx_unwind_top;
    lx_unwind_top = &_lx_u31;
    lx_gc_scope_push();
    if (lx_setjmp(_lx_u31.jb) != 0) {        /* ← 规则管辖的就是这里 */
        lx_panic_note(&_lx_rep);
        goto _lx_clean_31;
    }
    volatile int64_t v_k = INT64_C(0);
    P v_s = ((P){.x = 0, .y = 0});
    int64_t v_i = INT64_C(0);
    while (v_i < 3) {
        lx_unwind_frame _lx_u29;             /* 循环体的空帧：没有任何清理 */
        _lx_u29.prev = lx_unwind_top;
        lx_unwind_top = &_lx_u29;
        lx_gc_scope_push();
        if (lx_setjmp(_lx_u29.jb) != 0) { lx_panic_note(&_lx_rep); goto _lx_clean_29; }
        v_k = (v_k + 1);
        v_s.x = (v_s.x + 1);
        v_i += 1;
        _lx_clean_29:;
        lx_unwind_top = _lx_u29.prev;
        lx_gc_scope_pop();
        lx_cleanup_flush(&_lx_rep);
        LX_RETHROW_IF_PANICKING();
    }
    (void)((lx_panic_raise(((lx_str){ "boom", INT64_C(4) })), (int64_t)0));
    lx_unwind_top = lx_unwind_top->prev;     /* 早退路径：手工弹链 */
    int64_t _ret30 = 0;
LX_GUARD(_lx_rep, 2, printf("%lld\n", v_k););
LX_GUARD(_lx_rep, 1, printf("%lld\n", v_s.x););
    ...
    _lx_clean_31:;
    lx_unwind_top = _lx_u31.prev;            /* 展开路径：先出链，再跑清理 */
LX_GUARD(_lx_rep, 2, printf("%lld\n", v_k););
LX_GUARD(_lx_rep, 1, printf("%lld\n", v_s.x););
    lx_cleanup_flush(&_lx_rep);
    LX_RETHROW_IF_PANICKING();
    lx_unreachable_end();
}
```

三条重要事实：

1. **展开路径先出链、后跑清理**（`lx_unwind_top = _lx_u31.prev;` 在 `LX_GUARD` 之前）。这样清理里再 panic，落到外层帧而不是本块，不会自激循环。任何新设计都必须保住这个顺序。
2. **早退路径（`return`/`break`/`continue`/`?`）自己弹链**：`restore_unwind_to`（~9011）逐层 `lx_unwind_top = lx_unwind_top->prev;`，不经过任何 `_lx_clean_*` 标签。
3. **空帧纯属开销**：`while` 体这套 setjmp 对语义没有贡献（无清理可跑），是后续可裁的收益点（§9 阶段 4）。

### 1.4 槽位命名、`c_slot()` 与 env 提升

- 槽位名是 `v_{name}`；遮蔽重命名成 `v_{name}_r37`，`slot_source_name()`（~740）负责还原，预扫描的集合按源码名匹配。
- `CTy::c_slot()`（~111）把 `unit` 映射成 `unsigned char`（第 1 项 `let r = h.await` 的修复），**声明具体类型的值槽也必须走它**，否则 `void` 字段是非法 C。
- async fn / spawn 任务体的局部量会被「提升」成 env 字段 `((lx_tenv_7*)_env)->v_k`，`var_expr[name]` 里以 `(` 开头。`decl_q` 遇到 `(` 开头的槽位直接返回空串（`slot_source_name` 取不到名），`check_defer_reads` 也显式跳过：**状态机字段本轮明确不加限定符**。
- 捕获变量被装箱：`_cell_k_1 = lx_gc_alloc(sizeof(*_cell_k_1))`，`var_expr[name] = (*_cell_k_1)`，闭包 env 里存的是**指向单元的指针**（`e->k = _cell_k_1`）。这条决定了缺口 ② 的性质。

### 1.5 四条边界，其中三条是活缺陷

`is_unwind_scalar()`（~722）注释说「实测那些量在 -O2 下本来就是对的：地址逃逸已经足够」，**这一句被本稿实测推翻了一半**。三个最小复现（fixture 记录见附录 B）：

| # | 缺口 | 最小复现形状 | `-O0` | `-O1`（`lx run` 默认档） | `-O2` | 判定 |
| --- | --- | --- | --- | --- | --- | --- |
| ① | **async fn / spawn 任务体整段不做预扫描** | `async fn g` 里 `defer println(k)`，`k` 是局部量 | — | `codegen.rs:7934` 断言直接 panic（rc=101），**一个 C 字都不生成** | 同左（与档位无关） | **活缺陷**：`cargo build` 的 debug 二进制编不出任何「async + defer 读局部量」的程序；release 静默漏掉 `volatile` |
| ② | **defer 体里创建捕获闭包**：捕获单元指针 `_cell_k_1` 是自动变量，`cell_decl` 从不经过 `decl_q` | `defer println(take(() => k))`，循环里改 `k`，然后 panic | `12`（对） | **SIGSEGV**，rc=139，无输出 | 未复测（编译耗时超时） | **活缺陷**：`in_defer` 不穿透闭包体 → cell 指针没进 `byval` → 展开后指针是不确定值 |
| ③ | **聚合量按值读** | `struct P`，`defer println(s.x)`，循环里 `s.x += 1` | `3`（对） | **`73896`**（应为 3） | **`73896`** | **活缺陷**，且发生在**默认档位** |
| ④ | async 状态机字段 `e->v_k` | 被缺口 ① 挡住，暂时编不出 | — | — | — | **非缺陷**：堆对象，不属 C11 7.13.2.1 的管辖范围（见 §3.6） |

两条重要修正：

- 缺口 ② 的性质变了。原判断是「闭包不继承 `in_defer_body` 只会让走查器口径不严」，实测显示**它直接导致 `-O1` 段错误**：`_cell_k_1` 在 setjmp 之后被赋值，longjmp 回来后按标准已是不确定值，clang 把它留在被破坏的寄存器里。
- 缺口 ③ 的注释「实测在 -O2 下本来就是对的」只对**部分形状**成立。`&s` 逃逸时编译器不敢缓存；但本用例里 `s` 的地址从未被取，SRA 把 `x` 提升进了寄存器，展开路径读到的就是残值。**结论：`addr` 判据不能当作「聚合量因此安全」的依据。**

### 1.6 为什么 `volatile` 不够

**标准层面**：`volatile` 的效力是「这个对象即使被改过，longjmp 回来后值仍然有效」。它没有改变**存储位置**，只是给对象加了一条豁免理由。而聚合量一旦加限定符，`&s` 变成 `volatile P *`，往 `lx_gc_push(&s, …)`、`lx_drop_X(&s)`、`obj.method(...)` 这些 `P *` 形参里传就是限定符不兼容（C11 6.7.3p6 / 6.5.16.1p1 的约束），得先 memcpy 到临时量——而「读进临时量」这一步读的**仍是不确定值**，只是大概率对。

**实现层面**：这是「逐类型打补丁」的路线。每加一类新类型（数组、元组、`Option<T>` 的 C 表示、状态机字段、捕获单元指针），都要再判一次能不能加限定符、再量一次优化档位。本稿实测已经证明这条路**漏了两类**，而且漏在默认档位。

**帧链的路线**把问题从「豁免」改成「不适用」：值槽放在静态存储期，C11 7.13.2.1 的整条规则（automatic storage duration + 非 volatile + 被改过）一条都不成立。

## 2. 目标与非目标

### 目标

| # | 目标 |
| --- | --- |
| G1 | 让「展开路径上的局部量」不再落在 C11 7.13.2.1 的管辖范围内（不是绕开，是让规则的三个条件一个都不成立） |
| G2 | 覆盖现在漏掉的三类：聚合量、捕获单元指针、被取过地址的标量 |
| G3 | 不改语法、不改错误码、不改运行语义；同一个程序在 `-O0/-O1/-O2` 下输出一致，且等于 `-O0` 的语义 |
| G4 | 不增加 `setjmp` 次数；正常路径零分配（溢出除外）；不引入每帧 `malloc` |
| G5 | 分阶段可独立合入，每阶段 main 常绿、四门禁全过 |
| G6 | 把现有的两道对账断言升级为「新机制的守卫」，而不是删掉 |

### 非目标

| # | 非目标 | 理由 |
| --- | --- | --- |
| N1 | 改 async 状态机 env 布局（`e->v_k`） | 堆对象，不在规则范围内；任务会跨线程迁移（§3.6） |
| N2 | 改 `defer` 语义与执行顺序 | 逆序、块尾、先出链后跑清理，都是既有契约（§5.7） |
| N3 | 改 panic 载荷传递（`lx_panic_msg` 借用） | §5.4 已定 |
| N4 | 「函数级单帧 + `switch(0)`」重构 | 收益是减少 `setjmp` 次数，与本课题正交，单列 |
| N5 | 改 GC 根协议 | 只新增一条约束：值槽进链后，它的地址不能再活过本帧（§3.3 阶段 3） |

## 3. TLS 帧链设计

### 3.1 形状：帧头 + 值槽区 + 线程静态水位

帧头只多 24 B（160 → 184）：

```c
#define LX_FRAME_ARENA (64u * 1024u)

typedef struct lx_unwind_frame {
    struct lx_unwind_frame *prev;
    jmp_buf jb;          /* 控制流：跳回哪里（不变） */
    void    *payload;    /* 本帧值槽区起点（新增） */
    uint32_t water;      /* 进帧时的水位（新增） */
    uint32_t bytes;      /* 本帧值槽区字节数（新增） */
    uint8_t  on_heap;    /* 溢出退化时走 malloc（新增） */
} lx_unwind_frame;

static __thread lx_unwind_frame *lx_unwind_top;
static __thread unsigned char lx_frame_arena[LX_FRAME_ARENA];
static __thread uint32_t lx_frame_used;
```

值槽区**按块布局**（初稿写的是「按函数」，落地时校正）：每块一个 `lx_frg_{fid}`，与块降落垫 `_lx_u{fid}` 一一对应。原因：装帧点在 `gen_block_impl`，一个函数体里可能叠着多层块降落垫，各层 payload 必须各自回收（`lx_frame_release` 在各自块尾）；若按函数合并成一份，某一块的 `release` 会把还在用的兄弟/外层槽位一起收掉。

结构体只含「本块需要进链的槽位」（字段顺序按声明顺序，便于调试时看地址）：

```c
typedef struct lx_frg_31 {
    P       v_s;      /* 聚合量 */
    int64_t v_k;      /* 阶段 2 之后标量也在这里 */
} lx_frg_31;
```

**字段类型必须走 `CTy::c_slot()`**（`unit` → `unsigned char`），否则 `()` 类型的槽位会生成 `void` 字段——非法 C。这是第 1 项（`let r = h.await`）的同一个坑，不要重复踩。

**数组字段只能 `memcpy` 落值**（初稿漏了这条）：C 里数组不能整体赋值，`_fr31->v_a = (int64_t[3]){1,2,3};` 直接编不过。声明点必须发

```c
memcpy(_fr31->v_a, (int64_t[3]){1, 2, 3}, sizeof _fr31->v_a);
```

后续整数组赋值同理（数组字面量走复合字面量，`sizeof` 取槽位本身）。

### 3.2 为什么这样就「不适用」：三条腿

| 腿 | 内容 | 靠什么守 |
| --- | --- | --- |
| L1 存储期 | 值槽在 `static __thread` 数组或 `malloc` 块里，**不是自动存储期**。C11 7.13.2.1p3 只对「automatic storage duration 且 local to the containing function」的对象判不确定值 | 机制本身（无需守） |
| L2 帧头不在「被改过」集合 | `prev/bytes/water/payload/on_heap` 全部在 `lx_frame_enter()` 里一次赋完，`lx_setjmp` 之后**只读不写** | 发射形状固定 + landing 里 `LX_FRAME_CHECK(f)` 断言 `bytes` 与入帧时一致 |
| L3 写先于展开点落盘 | 值槽指针经 `lx_unwind_top`（TLS 全局）逃逸，编译器必须假设任何外部调用都可能读它；而展开只由 `lx_panic_raise()`（一次调用）发起 | 读侧再走 `LX_SLOT()`（volatile 左值）压掉「把值缓进寄存器」的保守优化 |

注意 L2：**帧头本身仍然是自动变量**，它能用是因为「没被改过」，不是因为被搬走了。这一条以前靠约定，现在写进唯一的赋值点 + 断言。

### 3.3 入链 / 出链：三个原语，一个都不能裸写

因为**展开路径先出链、后跑清理**（§1.3 事实 1），而清理还要读值槽，所以「出链」与「回收」必须拆开：

```c
/* 入链：一次性写完帧头，返回值槽区 */
static void *lx_frame_enter(lx_unwind_frame *f, size_t n) {
    f->prev    = lx_unwind_top;
    f->bytes   = (uint32_t)n;
    f->water   = lx_frame_used;
    f->on_heap = 0;
    if (lx_frame_used + n <= (uint32_t)sizeof lx_frame_arena) {
        f->payload  = lx_frame_arena + lx_frame_used;
        lx_frame_used += (uint32_t)n;
    } else {                      /* 退化路径：只在进帧时分配，绝不在展开路径分配 */
        f->payload  = malloc(n ? n : 1);
        f->on_heap  = 1;
    }
    lx_unwind_top = f;
    return f->payload;
}

/* 出链：只改控制流链，值槽还给清理用 */
static void lx_frame_pop(void) {
    lx_unwind_top = lx_unwind_top->prev;
}

/* 回收：清理跑完之后调；用帧头而不是栈顶，所以顺序无所谓 */
static void lx_frame_release(lx_unwind_frame *f) {
    if (f->on_heap) free(f->payload);
    else if (f->water < lx_frame_used) lx_frame_used = f->water;
}

/* 早退（return/break/continue/?）：清理已内联跑完，可一次做完 */
static void lx_frame_exit(void) {
    lx_unwind_frame *f = lx_unwind_top;
    lx_unwind_top = f->prev;
    if (f->on_heap) free(f->payload);
    else lx_frame_used = f->water;
}

/* 任务/线程边界兜底：泄漏的帧不跨任务 */
static void lx_frame_reset(uint32_t water);
```

发射形状（改造前后对比）：

```c
/* 现在 */
    lx_unwind_frame _lx_u31;
    _lx_u31.prev = lx_unwind_top;
    lx_unwind_top = &_lx_u31;
    lx_gc_scope_push();
    if (lx_setjmp(_lx_u31.jb) != 0) { lx_panic_note(&_lx_rep); goto _lx_clean_31; }

/* 改造后 */
    lx_unwind_frame _lx_u31;
    lx_frg_31 *_fr31 = (lx_frg_31 *)lx_frame_enter(&_lx_u31, sizeof *_fr31);
    lx_gc_scope_push();
    if (lx_setjmp(_lx_u31.jb) != 0) { lx_panic_note(&_lx_rep); goto _lx_clean_31; }
    _fr31->v_s = ((P){.x = 0, .y = 0});
    …
    _lx_clean_31:;
    lx_frame_pop();                    /* 与现在同一位置：清理之前 */
    LX_GUARD(_lx_rep, 1, printf("%lld\n", LX_SLOT(_fr31->v_s.x)););
    lx_cleanup_flush(&_lx_rep);
    lx_frame_release(&_lx_u31);        /* 清理之后 */
    LX_RETHROW_IF_PANICKING();
```

**规则（当成不变式，用测试守）：**

1. 生成的 C 里**不允许出现裸的 `lx_unwind_top = `**（除 `lx_frame_*` 自身与 `lx_frame_reset`）。加一条 codegen 测试：扫产物字符串，期望只剩 `lx_unwind_top = f->prev` 形式。
2. 帧的进出严格 LIFO；跳帧（只装不弹）由 §4.2 的边界断言兼底层。
3. `lx_frame_release` 用帧头而不是栈顶，所以「清理里又装了临时帧」不会把水位弄错。
4. **取过地址的槽位（`addr` 集合）第一阶段不进链**。它们进链后地址就是 arena 地址，生命周期从「作用域」变成「帧」，GC 根的 `lx_gc_push(&slot, …)` 会拿到一个比作用域长的地址——这是阶段 3 的审查点（§9）。

### 3.4 三类槽位：谁进链、谁打限定符

改造后 `decl_q` 从「返回限定符字符串」变成「决定槽位住在哪」：

| 槽位类别 | 判据 | 存储位置 | 读法 |
| --- | --- | --- | --- |
| `Payload` | 在 `byval ∪ addr`，且可安全搬运（阶段 1：聚合量 + 捕获单元指针；阶段 2：再加标量） | 帧值槽 | `LX_SLOT(_fr->v_x)` |
| `Volatile` | 过渡期兜底（阶段 2 之后清空） | C 栈 | 原样 |
| `Plain` | 其余 | C 栈 | 原样 |

`LX_SLOT(v)` 的定义就是现有的 `LX_RELOAD` 同形状，只是作用对象换成了静态存储期的字段（对后者，volatile 不再是「豁免」，只是防缓存）：

```c
#define LX_SLOT(v) (*(__typeof__(v) volatile *)&(v))
```

### 3.5 与线程：为什么 TLS 是对的，以及它要求的不变式

`lx_task_spawn` 把任务丢进 inject 队列，worker 取走执行；**已开始同步执行的任务不会中途换线程**（§17.1 的 1:1 模型），所以「当前线程 = 当前正在跑的函数栈」成立，帧链挂在线程上是对的。

实测确认两件事：

- `lx_rt_run`（~2984）在入口装帧、**在返回前两条路径都弹净**（`lx_unwind_top = uf.prev;` 分别在 managed 分支与函数尾）。所以帧不会活过任务体。
- async step 的 `_lx_usm` 帧在 `gen_async_poll`/`gen_spawn_taskified` 模板里同样是「入口装、每个出口弹」，**挂起前显式弹到 `_lx_usm.prev`** 再 `return 1`。所以**帧链不跨挂起点**。

不变式（写进 `lx_rt_run` 与线程体）：

```c
uint32_t base_water = lx_frame_used;
lx_unwind_frame *base_top = lx_unwind_top;
… 跑任务 …
LX_FRAME_BALANCED(base_top, base_water);  /* debug：不等就 abort 并打印 */
lx_frame_reset(base_water);                /* release：强制归零，自愈 */
```

### 3.6 与 async 状态机 env：明确不进链

- `e->v_k` 由 `lx_gc_alloc` 分配，**堆存储期**，不属 C11 7.13.2.1 管辖；它的读错风险来自别的机制（GC 根漏登记），与本课题无关。
- 任务可被 work stealing 挪到另一个线程。若把状态机字段放进 `__thread` 帧值槽，挂起/恢复后会读到**别的线程**的槽——比 UB 更糟。
- 所以：`decl_q`/`slot_home` 遇到 `(` 开头的槽位继续返回 `Plain`，并在 `check_defer_reads` 里把「跳过」写成显式注释（已有），不改成「也搬进链」。

唯一要新增的，是**把预扫描补上**（缺口 ①）：`gen_async_poll`（~5086）与 `gen_spawn_taskified`（5937）现在**根本没调 `prescan_unwind`**，于是 `unwind_byval` 是空的，debug 断言必炸、release 静默漏标。调用点只有 `gen_fn`（4914）、方法体（6273）、闭包体（10085）三处。

### 3.7 与 defer / panic-unwind 的交互

- **清理里读值槽**：帧已出链但 payload 还活着（`release` 在清理后），所以 `defer` 里读到的仍是最新值。
- **清理里再 panic**：`LX_GUARD` 自带帧，落到外一层的当前栈顶（不是本块），不会重入；本块的 `release` 被跳过 → 水位由外层 `release` 自愈（§4.2）。
- **重抛**：`LX_RETHROW_IF_PANICKING()` 在 `release` 之后，所以异常流的下一跳看到的水位已经干净。
- **`defer` 体里创建闭包（缺口 ②）**：捕获单元指针 `_cell_k_1` 进链后，展开路径读到的是 arena 里的有效指针，不再是寄存器残值。

### 3.8 init flag 与 `unit` 占位

- `volatile unsigned char _lx_iN`（初始化标志）**留在 C 栈**：它本来就是 `volatile`，不在规则里，且每个 `let` 一个，搬进链只增加字节。
- 值槽里的 `unit` 用 `c_slot()` 的 `unsigned char` 占位，不许出现 `void` 字段。

### 3.9 退化与降级

| 情况 | 行为 |
| --- | --- |
| arena 用尽 | 该帧走 `malloc` 块（只在进帧路径，不进展开路径）；`release` 时 `free` |
| 跳帧导致堆块未释放 | 任务/线程边界 `lx_frame_reset(water)` 统一释放并重置水位 |
| 编译目标无 TLS | 本项目 runtime 已经依赖 `__thread`（`lx_unwind_top`），无新增要求；若真遇到，整机制退化为 `Volatile` 老路径（一个宏开关 `LX_FRAME_OFF`） |
| 老编译器不支持 `__extension__ typeof` | `LX_SLOT` 用 `memcpy` 版本兑底；不引入新依赖 |

### 3.10 与现有对账断言的关系

| 现有断言 | 改造后 |
| --- | --- |
| `check_defer_reads` 第一条（走查器漏读法） | **保留**，并扩大：发射期看到的 byval 名字必须都在链上 |
| `check_defer_reads` 第二条（标量没拿到 volatile） | 改为「该进链却没进链」 |
| `debug_check_vol_addr`（volatile 槽位不能取址） | 阶段 2 之后只剩 `Plain` 槽位，断言改成「`Payload` 槽位的地址不得逃出本帧」 |
| 新增 | 产物扫描：不许裸 `lx_unwind_top =`；帧头字段 setjmp 后无写 |

## 4. 必答三问

### 4.1 `lx_task_spawn` 多线程下，每线程的帧链怎么隔离？

**答案：帧链与值槽区都是 `__thread`，每个 worker 各一条；隔离的正确性靠两条已实测的不变式，而不是靠运气：**

1. `lx_unwind_top` 与 `lx_frame_used` 是 `static __thread`，worker 未初始化时水位为 0、栈顶为 NULL；新线程第一个帧 `prev = NULL`。
2. **已开始执行的任务不换线程**；任务体返回前弹净自帧（`lx_rt_run` 双路径）。所以「某线程的链上只会有该线程当前调用栈的帧」。
3. 异步任务挂起时帧已弹到 `_lx_usm.prev`，恢复时在新线程重新装——链上不会带着上个线程的帧头（否则 `prev` 会变成悬垂指针，比读错值更严重）。

验证方式（§8.2）：`LX_THREADS=4` + 4 个任务各自嵌套三层 defer 读自己的 tag，断言 4 行输出恰为 `t0..t3` 的排列；重跑 200 次收集竞态。

### 4.2 panic 展开时，帧链怎么弹出而不泄漏？

**答案是三个层面同时兑现：**

1. **控制流不跳帧**。`longjmp` 永远跳到 `lx_unwind_top`（最内层），所以展开是逐帧的：每层的降落垫都会执行，先 `lx_frame_pop()` 再跑清理再 `lx_frame_release()`。不存在「跨过某帧」。
2. **早退路径走同一原语**。`return`/`break`/`continue`/`?` 不走降落垫，而是 `restore_unwind_to()` 逐层弹——改造后它调 `lx_frame_exit()`，把「出链 + 回收」一起做完（此时清理已在前面内联跑完）。**这是最容易漏改的一处**，漏了就是水位漂移（后续帧拿到别人的槽）。
3. **水位自愈 + 边界断言**。若清理里再 panic，`release` 被跳过：arena 水位等到外层 `release` 就回落（`water` 单调递减），堆块由任务边界 `lx_frame_reset()` 收掉。debug 下断言「任务进出时 `lx_unwind_top`/水位回到基线」，release 下强制归零自愈。

**arena 自身不会泄漏**：静态数组，没有释放概念；「泄漏」的唯一形式是水位偏高，而上界是「当前调用栈上所有帧的字节和」，不随循环几次增长。堆兑底块同理，每个帧最多一块，任务边界全收。

### 4.3 与 `setjmp` / `longjmp`（及现有 unwind 实现）怎么配合？

| 事项 | 结论 |
| --- | --- |
| `setjmp` 的调用上下文 | 不变：仍是 `if (lx_setjmp(f->jb) != 0)` 语句形式，不嵌入表达式（C11 7.13.2.1p2 要求「整控制表达式 / 与常量比较 / 丢弃」） |
| `setjmp` 次数 | 不变（每块一次）；帧里多出的 24 B 在栈上，不影响 `_setjmp` 保存的寄存器集 |
| `jmp_buf` 位置 | 不变（仍在自动变量里）。它的内容由 `setjmp` 写，longjmp 后不需要读——不属「不确定值」争议 |
| 帧头字段 | 只在 `lx_frame_enter()` 里写，setjmp 后只读（L2） |
| 值槽 | 非自动存储期（L1），规则不适用 |
| 现有 `LX_RELOAD` | 保留为兼容层（句柄释放站点 `8114/8120` 等标量读）；阶段 3 被 `LX_SLOT` 取代后可退场——但**不要在同一阶段同时改两套机制** |
| `setjmp` 两档（标量 volatile / 聚合形式 UB） | README 第 27 条的「两档」描述在阶段 2 之后可以改写为「局部量按存储位置分档」，不再提 UB |
| 与 `lx_gc_scope_push/pop` 的顺序 | 不变：帧先装上，`gc_scope_push` 在 `setjmp` 之前且在帧之后；两者生命周期本来就不一致（GC 作用域按块，帧按块），不要合并 |

## 5. 替代方案对比

### 5.1 方案 A：继续用 `volatile`，扩到聚合量

把 `struct P` 声明成 `volatile struct P v_s`，所有读都走 `LX_RELOAD`。

- 技术障碍：`&v_s` 变成 `volatile P *`，往 `lx_gc_push(&v_s, …)`、`lx_drop_P(&v_s)`、`P::method(&v_s)` 这些 `P *` 形参里传就是限定符不兼容（C11 6.7.3p6 / 6.5.16.1p1），得先 memcpy 到临时量；而「读进临时量」这一步读的仍是不确定值。
- 量级：每个取址点、每个方法调用点都要加 memcpy；热点路径上不可接受。
- **否决。**

### 5.2 方案 B：全部 locals 都进帧值槽

语义最干净（没有「那些进、那些不进」的判据），但：

- 每个循环变量赋值都变成内存写，抑制寄存器分配。
- `&x` 一律变成持久地址（arena），逃逸分析、GC 根登记、句柄释放全部要重审。
- 调试体验变差（locals 不在栈帧上）。
- **v1 否决**，但它是阶段 4 之后的自然终点。

### 5.3 方案 C：只把「清理路径触达」的 locals 进链（推荐）

集合就是现在预扫描已经算出来的 `byval ∪ addr`，无需新分析：

- 代价正比于集合大小（每函数个位数），不是全部 locals。
- 天然覆盖现在的三个活缺陷：聚合量、cell 指针、阶段 2 的标量。
- `addr` 集合里头的槽位需要阶段 3 单独审（地址生命周期变长），但如果不搬它们，就还剩一个口子——所以是「分阶段」而不是「不做」。

### 5.4 对比表

| 维度 | A 继续 volatile | B 全部进链 | **C 清理触达进链（推荐）** |
| --- | --- | --- | --- |
| 彻底性 | 逐类型补丁，永远可能漏（已漏两类） | 彻底 | 彻底（对清理路径） |
| 改动量 | 小，但无底洞 | 大（逃逸/GC/句柄全要重审） | 中（§6） |
| 热点代价 | memcpy 与限符传染 | 抑制寄存器分配 | 阶段 1 净增 0，阶段 2 仅 byval∪addr 标量 |
| 现行活缺陷 | 修不掉（②③） | 全消 | 全消 |
| 能否分阶段合入 | 不适用 | 难（一次性） | 能（阶段 1/2/3） |
| 主要风险 | 再漏一类 | 工程风险与回归面 | `addr` 槽位的生命周期（阶段 3 处理） |

**推荐 C，阶段 1 先把两类活缺陷消掉，阶段 2 收口标量，阶段 3 收口 `addr` 并退 `LX_RELOAD`。**

## 6. 改动面（文件级 + 位置）

### 6.1 `crates/lx/src/codegen.rs`（唯一必须改的 Rust 文件）

| 位置 | 行号 | 改什么 | 阶段 |
| --- | --- | --- | --- |
| C 运行前导 | 1995–2055 | 帧头扩字段；新增 arena / `lx_frame_enter/pop/release/exit/reset` / `LX_SLOT` / `LX_FRAME_BALANCED`；`LX_RELOAD` 保留 | 1 |
| `gen_block_impl` 降落垫 | 9135，出链 9195 | 入帧改 `lx_frame_enter` + 声明 `_fr{fid}`；出链改 `lx_frame_pop()`；块尾 `lx_frame_release()` | 1 |
| `restore_unwind_to` | 9011（弹链 9013） | 逐层弹改为 `lx_frame_exit()`；**最易漏改** | 1 |
| `finish_defer_scope` | 8971 | 逻辑不变，只加断言（在 `release` 之前跑） | 1 |
| `cell_decl` 与三个 cell 声明点 | 7614 / 7846 / 9337 / 10101 | 捕获单元指针进值槽（缺口 ②） | 1 |
| `decl_q` → `slot_home` | 7896 | 从「返回限定符」改为「返回存储类 + 是否 payload」 | 1 |
| 十个槽位声明点 | 6222 / 7816 / 8023 / 9405 / 9414 / 9594 / 9652 / 9708 / 9761 / 10111 | 接 `slot_home`；声明落在 `_fr` 上 | 1 |
| 读侧发射（`var_expr`） | `~488` 附近的 `var_expr` 构建 + 各处 `expr` 发射 | payload 槽位发 `_fr->v_x` / `LX_SLOT(_fr->v_x)` | 1/2 |
| `gen_async_poll` | 5086 | 调 `prescan_unwind`（缺口 ①） | 0 |
| `gen_spawn_taskified` | 5937 | 同上 | 0 |
| `lx_rt_run` / 线程体 / spawn 体 | 2984 / 12784 / 12851 / 12855 / 12922 | 边界 `LX_FRAME_BALANCED` + `lx_frame_reset` | 1 |
| `LX_GUARD` | 2026 | 不变（自带帧，套一层即可） | — |
| `gen_tsm` 字段（`e->v_k`） | 6068 附近模板 | 明确不进链，只加注释与守卫（§3.6） | 1 |

#### 6.1.1 阶段 1 实际落地（2026-12-13，与上表的偏差回写在这里）

落地了的：

- 帧头扩到 5 字段（`prev` / `jb` / `payload` / `water` / `on_heap`），加 64 KiB 线程静态 arena、64 项 retire 列表，五个原语 `lx_frame_enter` / `lx_frame_pop` / `lx_frame_release` / `lx_frame_exit` / `lx_frame_retire_flush`。
- `gen_block_impl`：有值槽的块发 `typedef struct lx_frg_{fid}` + `lx_frame_enter`，出链走 `lx_frame_pop()`，块尾 `finish_defer_scope` 的 `release` 参数补 `lx_frame_release()`。
- 声明点与读侧：`StmtKind::Let` 的普通分支早退把聚合量的值落进 `_fr{fid}->v_x`（数组走 `memcpy`），`var_expr[name]` 直接指到值槽，读写与取址共用一个 lvalue。
- `gen_return_impl`：返回值先算进 `_ret{n}` 临时量，再出链 / retire，最后 `return`；`Break` / `Continue` 同样先 `lx_frame_retire_flush()`。
- `restore_unwind_to` **逐层判定**：只有 `fields` 非空的层能走 `lx_frame_exit()`，裸压栈的层仍只改 `lx_unwind_top`（裸帧的 `payload` / `water` / `on_heap` 是未初始化的栈垃圾，交给 `lx_frame_release` 会 `free` 野指针）。
- 值槽取号点保持在块体之后（块首只发一个块内唯一占位符，块尾替换成真编号），所以没进链的程序生成的 C 与阶段 0 一字不改。

没落地的（归后面的阶段，不是漏改）：

- `lx_frame_reset(water)` / `LX_FRAME_BALANCED` / `LX_SLOT`：阶段 2–4。
- 十处手写帧点（`LX_GUARD`、`lx_rt_run`、`gen_async_poll`、`gen_spawn_taskified`、线程体、spawn 包装）仍裸压栈，不参与值槽；裸帧交给 `lx_frame_exit()` 有野指针风险，所以本轮一律保留。
- 标量仍走 `volatile`；`LX_RELOAD` 未退；sema 与语法未动。
- `?` 提前返回路径不调 `restore_unwind_to`（帧链泄漏）是**既有**缺陷，不属于阶段 1，已登记。
- 进链的 `let` 还会留一条没用到的局部声明（`Conn v_c;`），纯 cosmetic，阶段 4 裁空帧时一并收。

### 6.2 测试与文档

| 文件 | 改什么 |
| --- | --- |
| `crates/lx/tests/unwind_volatile.rs` | 现有 1 例扩成三档 `-O` |
| `crates/lx/tests/unwind_frame_chain.rs`（新） | 三档 × 4 个 fixture + 乘积层次 + 线程隔离 + 水位断言 |
| `tests/core/*.lx`（新 4 个） | 聚合量、捕获单元、嵌套早退、多线程 |
| `docs/design/流星语言资源、异步与并发设计规范-v1.1.md` §5.7 | 阶段落地后增补「值槽」段 |
| `README.md` 第 27 条 / 已知限制 | 阶段 2 之后改写（不再提 UB） |
| `.agents/TASKS.md` | 本任务行（已完成时） |

## 7. 性能与 ABI 影响

### 7.1 不变量

**`setjmp` 次数一个不增。** 规范 §5.7 已有的实测（`setjmp` → `_setjmp` 31 s → 1.5 s）说明真正贵的是「`setjmp` 的次数与实现」，不是帧头大小。本设计一个都不增。

### 7.2 栈与静态内存

| 项 | 数值 |
| --- | --- |
| 帧头 | 160 B → **176 B**（+16 B；实测 `sizeof(lx_unwind_frame)=176`、`sizeof(jmp_buf)=148`，`8+148+8+4+1=169` 被对齐补齐到 176——原估 184 偏高 8 B） |
| 值槽区 | **每块**一个 `sizeof(lx_frg_{fid})`（§3.1 已校正：按块不按函数），与「本块要进链的字段」字节和相同；无字段的块不发结构体，传 `0` |
| 嵌套 100 层 | 栈 +2.4 KB |
| 静态 arena | 每线程 64 KiB（可调）；4 线程 = 256 KiB |

### 7.3 指令级代价（必须实测，不能拍脑袋）

| 阶段 | 新增的写 | 预期 |
| --- | --- | --- |
| 阶段 1 | 聚合量 / cell 指针的赋值多一次 store | **净增 0**：这些量本来就在内存（地址被取、或结构体） |
| 阶段 2 | `byval` 标量从寄存器变成内存 | 每循环迭代 +2 次内存访问；靠 Bench 量，上限目标 ≤ 3 % |
| 阶段 3 | `addr` 标量 | 本来就在内存，净增 0 |
| 读侧 `LX_SLOT` | 一次 load | 已有 `LX_RELOAD` 同量级 |

实测方案（写进 PR 描述）：`bench/unwind_loop.lx`（1e8 次自增 + 一个 defer 读），分别用旧/新 codegen 在 `-O0/-O1/-O2` 各跑 3 次取中位数；另附 `examples/` 全量 md5 对照。

阶段 1 实测（2026-12-13）：

- 进链的都是聚合量，本来就在内存里；`-O1` 下 defer 闭包调用 200M 次，阶段 0 的基线 3.49–3.64 s → 3.61–3.72 s（约 +4%，与阶段 0 引入闭包那笔同量级），没有额外可观测代价。
- **`examples/` 的 md5 对照不再是可靠门禁**：`lx build --emit-c` 的输出依赖哈希迭代顺序（同一份二进制连跑两次，`examples/async/race.lx` 的生成 C md5 就不同——多个 `lx_*_poll` 的发射顺序会变）。所以门禁改成**行为等价**：75 个 example 用旧/新 codegen 各自生成 C、`cc -O1` 编译、跑，比对 stdout + 退出码 → 74 个完全一致；`spawn_blocking_storm` 当时报了一条偶发 SIGSEGV（旧二进制 5 次里也崩 1 次，与新改动无关，不崩时输出 md5 相同）；后经查明就是 `lx_task_group_task_done` 读已释放句柄那个既有缺陷（origin/main `7c1b132` 已修），合并后 -O1/-O2 各跑 20 次零崩溃、输出 md5 相同。

### 7.4 ABI

- 只影响生成的 C，不影响 `lx` 的 CLI / 包格式 / LSP 协议；无头文件契约变化。
- 不新增导出符号（全部 `static`，与现有 runtime 一致）。
- 与 debugger：locals 仍在栈上（阶段 1），阶段 2 后 `byval` 标量不可见——用 `_fr` 伪变量补齐（写进 §9 验收）。

## 8. 测试与验证策略

### 8.1 三档 `-O`（回归底线）

现有 `unwind_volatile.rs` 只跑默认档（`-O1`），而本稿的三条缺陷在 `-O0` **全部不现**——只在默认档现。所以：

```rust
fn run_at(fixture: &str, opt: &str) -> (String, i32) { /* CC=<wrapper> lx run */ }
// opt: "O0" | "O1" | "O2"，包装脚本由测试自己生成（不依赖 /tmp 遗留）
```

每个新用例都要三档全跑，期望输出**与档位无关**。

### 8.2 `LX_THREADS=4` 并发

- 4 任务 × 三层 `defer`（每层读自己的 tag）→ 输出排序后必为 `t0..t3`。
- 重跑 200 次（每轮新进程），任意一轮出现错值/异常退出即失败。
- 再加一条负对照：`LX_THREADS=1` 下同样必须对。

### 8.3 用例清单

| # | 用例 | 期望 | 证明什么 |
| --- | --- | --- | --- |
| 1 | 聚合量按值读（缺口 ③ 现状复现） | `3` | 阶段 1 后三档一致 |
| 2 | `defer` 里造捕获闭包（缺口 ②） | `12` + rc 101 | 阶段 1 后不再 SIGSEGV |
| 3 | async fn + defer 读局部量（缺口 ①） | 能编出 C，`7` | 先补预扫描 |
| 4 | 嵌套三层 defer，内层 panic 外层读 | 三层逆序输出 + rc 101 | 逐帧弹、值槽不串 |
| 5 | 早退路径 `return`/`break`/`?` 带 defer | 与 `-O0` 一致 | 水位不漂移 |
| 6 | 水位断言：深递归 1000 层后回基线 | `used` 回到 0 | 不泄漏 |
| 7 | 线程隔离（§8.2） | `t0..t3` | 每线程独立 |
| 8 | arena 溢出（把嵌套推到 > 64 KiB） | 堆兑底 + 输出正确 | 退化路径不崩 |

### 8.4 为什么这算「证明」

单靠跑测试不能证明没有 UB，所以论证分五层：

1. **标准层**：L1–L3 三条（§3.2）把 7.13.2.1p3 的三个条件逐一拆掉。
2. **形状层**：产物扫描断言——无裸 `lx_unwind_top =`；帧头字段在 `setjmp` 之后无写（用 `grep` 产物 + codegen 单测）。
3. **实测层**：三档 `-O` × 8 个用例，且附**负对照**：把新 codegen 关掉（`LX_FRAME_OFF`）时，用例 1/2 必须分别在 `-O1` 复现 `73896` / SIGSEGV——证明用例本身有鉴别力。
4. **工具层**：`-fsanitize=address,undefined` 跑非并发用例；ASan 不追踪静态 arena 的作用域，靠 debug 下 `lx_frame_release` 填 `0xA5`（`LX_FRAME_POISON`）补偿。
5. **断言层**：任务边界的 `LX_FRAME_BALANCED` 与块尾的 `LX_FRAME_CHECK` 在 debug 下把「静默错位」转成硬失败。

## 9. 分阶段落地建议

| 阶段 | 内容 | 验收 | 预估 |
| --- | --- | --- | --- |
| **0（可先单独合）** | `gen_async_poll` / `gen_spawn_taskified` 补 `prescan_unwind`；两行改动 + 2 例 | 缺口 ① 不再 panic；其余不变 | 小 |
| **1** | 帧值槽基础设施 + 聚合量 / cell 指针入链；标量维持 `volatile`；弹链全改原语 | 用例 1/2 三档全对；四门禁绿；`examples` md5 不变 | 中 |
| **2（已落地 2026-12-13，`daca2c8`）** | 标量入链：`payload_ok` 去掉标量排除、`decl_assign` 接 `payload_home`、`bind_slot_decl` 接管 4 个 `for` 绑定点 + 第 5 点（`for i in a..b` 的循环变量原本内联在 `for` 头部，绕过 `decl_q`）；**`volatile` 不降 `LX_SLOT`**，只剩形参 / 闭包形参 / drop-hoist 三个消费者（理由见 §9.1） | 7 个新 fixture 三档全绿；`cargo test -p lx` 629；clippy 清单净增 0；87 个 example 的生成 C 与上一提交规范化后逐字节一致 | 中 |
| **3（已落地 2026-12-14，见 §9.2）** | `addr` 槽位入链（GC 根生命周期审查）；句柄读点位按「链上 / 未链上」分流 | `debug_check_vol_addr` 删除、换成「取址必进链」的发射期断言；`unwind_addr_*.lx` 三档全绿 | 中偏大 |
| **4（空帧裁剪已落地 2026-12-15，见 §9.3）** | 空帧裁剪（§1.3 事实 3）；函数级单帧 / `switch(0)` 按§9.3 的理由留到下一阶段 | 75 个 example 的 `lx_setjmp(` 总数 11219 → 8387；三档 `-O` 输出不变 | 大 |
| **5（函数级单帧已落地 2026-12-15，见 §9.4）** | 函数级单帧 / `switch(0)`：每函数一个降落垫 + `_lx_st` 分派；只并 `jmp_buf`，值槽语义零改动；语句表达式 / `LX_GUARD` / `catch` 边界不动（poll / 任务体后于 §9.7 收口） | 75 个 example 的 `lx_setjmp(` 8387 → 4591（-45.3%）；每 C 函数 `setjmp` ≤ 1 有断言锁住；三档 `-O` 输出不变 | 大 |

**不建议跳阶段：** 阶段 1 不动标量，是为了把「新增机制」与「已有机制退场」分开；两者同时改，出错时无法定位是那一半。
### 9.1 阶段 2 落地记录（2026-12-13）

**判定准则**：`payload_ok` 只去掉 `is_unwind_scalar(t)` 这一条，其余六条排除（`Array(_, None)`、`sm`、drop-hoist、`addr`、非 `byval`、空帧栈）一字未动。标量一旦进链，`_fr{fid}->v_x` 是 `__thread` 静态存储期的值槽，不属 C11 7.13.2.1 管辖，`-O1`/`-O2` 下的 defer 读值不再靠编译器「别优化掉」。

**五个发射点**：`decl_assign`（`match` / `if let` / 解构绑定）、`for` 的数组式 / 迭代器式 / `for x in Vec` 三个绑定、以及**第五个**：`for i in a..b` 的循环变量原本直接内联在 `for` 头部（`for (int64_t v_i = 0; …)`），完全绕过 `decl_q`，是把标量搬进值槽时最容易漏的一处（`unwind_scalar_for.lx` 起初就卡在这里）。

**`volatile` 为何不降成读侧 `LX_SLOT`**：值槽是 `__thread` 静态存储期对象，`longjmp` 回来读它根本不在 7.13.2.1 的管辖范围内（那条管的是「局部自动变量被修改后从 `setjmp` 返回」）。而 `LX_SLOT` 会让**每一次**读强制访存（`*(volatile T *)&slot`），热循环里就是 3 % 预算的硬开销，换不到正确性。它留作阶段 3 的可选硬化手段，前提是届时能拿性能报告说服人。

**为什么形参 / 闭包形参 / drop-hoist 还留 `volatile`**（已收口，见 §9.5）：这三处在块帧 `lx_frame_enter()` 之前发射，那一刻还没有 `_fr{fid}` 可写；要覆盖得先有函数级帧（阶段 5 的「函数级单帧 / `switch(0)`」，`daca2c8` 之后的下一阶段）。阶段 2 之后 `volatile` 只剩「形参」这一个消费者，所以 `decl_q` 没删、也没退成三值枚举——留着它等阶段 5 一次性收摊（2026-12-15 已收，见 §9.5：声明段推迟到帧装配时发射、值槽形态 `T * volatile v_n`、`lx_slot_enter` 不再写 `prev`）。

**已知边界（既有缺陷，非阶段 2 引入）**：`match` 分支块发射成 `__extension__({ lx_gc_scope_push(); … })`，没有独立的 `lx_unwind_frame` push + `setjmp`。分支体里 panic 会 `longjmp` 越过这个作用域块，该分支内的 `defer` 不执行（实测 `02c4379` 与阶段 2 二进制都只输出 `panic: boom`，两种二进制行为一致）。修它要么给分支块独立帧，要么把 `match` 的分支体改成块语句，都属阶段 3 之后的活；`unwind_scalar_match.lx` 已改写绕开这个形状。

**另一条与本题无关的旧瑕疵**：`emit-c` 的 poll 段顺序不确定——`poll_cache` 是 `std::collections::HashMap`，同一份二进制连跑两次生成的 C 也不同（`examples/async/race.lx` 连跑 8 次 8 个 md5，差异全在 `lx_*_poll` 的前置声明与定义顺序）。所以任何逐字节比对门禁都必须先把 poll 段排序规范化，md5 判等报废。已记入 `.agents/TASKS.md` 的 P2。


### 9.2 阶段 3 落地记录（2026-12-14）

**改法两行**：`payload_ok` 去掉 `addr` 排除，`check_defer_reads` 里对 `addr` 槽位改成「必须 `_fr`」。

**为什么不再怕 `volatile` 传染**：阶段 1 把 `addr` 留在栈上，理由是加了限定符的槽位不能直接把地址递给 `T *` 形参（`volatile T *` 与 `T *` 不是同一类型）。值槽本身是 `__thread` 静态存储期的普通对象，不带限定符；取址表达式 `&v_x` 走 `var_expr` 映射，进链后自然变成 `&_fr{fid}->v_x`，`defer` 读槽与 `T *` 形参见到的都是普通指针。

**实测的活缺陷（修前 / 修后）**：`let mut k = 0; let r = &mut k; … panic` 后面 `defer println(k)`，`-O0`/`-O1` 对、`-O2` 打 `4484040919`；聚合量同样的形状打 `4386543831`。修后三档都是最后写入的值（标量 `8`、聚合量 `10`、`Vec` 长度 `5`）。

**GC 根生命周期审查结论**：`lx_gc_push(&_fr{fid}->v_x, …)` 的地址从「栈槽，作用域结束即失效」变成「arena 槽，到 `lx_frame_release` 才回收」。发射顺序本来就是这个方向——`_lx_clean_{fid}` 标签先 `lx_frame_pop()`（只出控制流链），再跑清理序列（`defer` 体 → `lx_gc_scope_pop()`），最后一次才 `lx_frame_release(&_lx_u{fid})`（早退路径是 `lx_frame_exit()` 挂 retire 列表、`lx_frame_retire_flush()` 出栈回收）。根弹在回收之前，所以保守扫描不会看到已经还给 arena 的地址；即使看到，也只是把死指针当根多标一次，不会解引用。`unwind_addr_vec.lx` 用文本断言把这条顺序钉住：清理段里 `lx_gc_scope_pop()` 必须出现在 `lx_frame_release(` 之前。

**断言替换**：`debug_check_vol_addr`（扫「加了 volatile 的槽位不能出现 `&slot`」）整个删除。阶段 3 之后 `decl_q` 只会给「没取过地址」的槽位加限定符，这条扫描在构造上就不可能命中；换成 `check_defer_reads` 里带牙的那条：`defer` 体按值读、又取过地址的槽位，槽位表达式必须是 `_fr…`（形参 / `drop` hoist / 捕获单元 / 状态机字段这几条走不了块帧的路径显式放行）。

**`LX_RELOAD` 的退场范围**：只在「链上」的句柄释放站点退场——`emit_drop_of` 新增 `unwind_read(base)`，`base` 是 `_fr…` 就直接读，否则照旧 `LX_RELOAD` 包一层。任务体 / 线程体的 `_lx_sink` 还原仍在函数级（没有块帧可挂），留给阶段 4；也就是说这一阶段把兼容层**收窄**而不是删除，README 第 27 条按这个口径写。

### 9.3 阶段 4 落地记录：空帧裁剪（2026-12-15）

**改法**：`gen_block_impl` 生成块体前先用语法判据 `block_needs_frame` 定下本层要不要帧，裁掉的层只剩块体本身加 `lx_cleanup_flush(&_lx_rep); LX_RETHROW_IF_PANICKING();`（即 §1.3 的目标形态）。判据取**语法白名单**，不看生成结果：`restore_unwind_to`（`return` / `break` / `continue` / `?`）在块体生成途中就要知道本层压没压栈，决策必须提前定下来（占位符延后解析看不到这个请求）。

**判据要求两件事，缺一不可**：

1. 本块**不登记任何清理**——`defer`、局部量释放、「已初始化」标志，长的都是展开时要跑的东西；没有它，降落垫只剩那两句空操作。
2. 本块**不做任何 GC 登记**——`lx_gc_scope_push()` 现在是每个块一对；裁掉 `setjmp` 之后展开路径不会再回到本块执行 `pop`，留着 `push` 就会在 `lx_gc_t.mstack` 上白留一格（每展开一次长一格）；判据保证块内不登记根，所以「连 `push` 一起省」与原来等价。
   反向的坑也存在：只砍帧不砍 GC，那么 `gc_pending()` 会让块内 `return` 多发一次 `pop`，提前回收外层根 → UAF。

**注意 §9.2 的「函数级」例外**：裁掉的层不声明 `lx_unwind_frame`、不写 `prev`/`top`、不 `gc_scope_push`、不发 `setjmp`、没有 `_lx_clean_*` 标签、块尾不出链；`restore_unwind_to` 改按层读 `FrCtx.frameless` 跳过裁剪层（既不 `lx_frame_exit()` 也不裸弹），`unwind_depth` 记账照旧逐层 `+=/-=`。`payload_ok` 对裁剪层返回 false；判据被破时用 `assert!`（release 也生效）当场炸掉，而不是静默少跑清理。

**编号不变**：裁剪块照旧消耗 `block_id` / `fr_seq`，所以其他块生成的 C 字节级不变（`_lx_u{fid}` 号码不偏移），结果只有被裁层自己变短。

**实测（`lx_setjmp(` 个数，改前 → 改后）**：

| 集合 | 文件数 | 总数 | 变化 |
| --- | --- | --- | --- |
| `examples/*.lx` | 75 | 11219 → 8387 | **-2832（-25.2%）** |
| `tests/core/*.lx` | 71 | 10930 → 8169 | **-2761（-25.3%）** |

代表性样本（同一份源码、只换编译器）：

| 样本 | 形状 | 改前 | 改后 | 差 |
| --- | --- | --- | --- | --- |
| `examples/async/timeout.lx` | 递归 | 150 | 113 | -37 |
| `examples/std/collections_iter.lx` | 循环 + 早退 | 150 | 109 | -41 |
| `examples/errors/result.lx` | 嵌套错误处理（`?` + `match`，本语言无 `try/catch`） | 147 | 110 | -37 |
| `examples/errors/defer.lx` | `defer` | 148 | 110 | -38 |
| `examples/async/task_group_await.lx` | task group + await | 175 | 138 | -37 |

绝对值虚高（每份文件都包含 core/std 全量实例化，约 150 处），所以只有**同一非平台的编译器前后 delta** 有意义；上表的 `-37 ~ -41` 就是“每份文件里那几十个空帧块”的规模，而不是编译器自己的体积变化。

**回归护栏**：`tests/core/unwind_empty_frame.lx` 把同一个计算写两遍（空帧版 / 有帧版，输出必须逐字节相同），并让 panic 展开越过一层被裁掉的函数帧（那层没压栈，展开路径上就绝不能去退 `lx_unwind_top`）；`crates/lx/tests/unwind_empty_frame.rs` 直接数生成的 C：空帧循环体里一个 `setjmp` 都不许有、函数体只有尾表达式/`return` 时整条函数帧被裁、同一循环体加一条 `let` 恰多一个降落垫。断言只认结构不认块编号（std 泛型实例里也有 `while (v_i < v_n)`，必须先裁到目标函数）。

**本次不做「函数级单帧 / `switch(0)`」**：它把 N 个块帧压成一个、并改掉降落垫的控制流结构，展开路径与清理序列都要重写，与上文「语义完全等价只省开销」的取舍相反；而且它才能把形参 / 闭包形参 / drop-hoist 的 `volatile` 收摄（见 §9.1 末段）。留作下一阶段，单独一笔、单独回滚。

### 9.4 阶段 5 落地记录：函数级单帧 / `switch(0)`（2026-12-15）

**改法**：走单帧的函数在入口压一次 `lx_unwind_frame _lx_fn`、只 `lx_setjmp(_lx_fn.jb)` 一次；块级只剩「记自己在第几层」和函数内序号的 `switch`：

```c
    volatile int _lx_st = 0;
    lx_unwind_frame _lx_fn;
    _lx_fn.prev = lx_unwind_top;
    lx_unwind_top = &_lx_fn;
    if (lx_setjmp(_lx_fn.jb) != 0) {
        lx_panic_note(&_lx_rep);
        switch (_lx_st) {
        case 1: goto _lx_clean_12;
        case 2: goto _lx_clean_15;
        default: goto _lx_clean_fn;
        }
    }
```

块入口 `_lx_st = <本层号>`、块尾 `_lx_st = <外层号>`（外层没有有帧块就是 `0`），所以展开时 `_lx_st` 指向的就是「最后一个已进入、还没清理完」的层。

**只并 `jmp_buf`，值槽语义零改动**：`lx_frame_enter` 拆成 `lx_slot_enter`（只从 arena 分一块值槽，不碰 `lx_unwind_top`）与 `lx_slot_exit`（挂 retire 列表，满则交给 `lx_frame_release`）。块尾的 `lx_frame_release` 换 `lx_slot_exit`；帧结构体 `_lx_u{fid}` 照旧按块作用域声明，只是不再压控制流链。单帧下一整条函数共用 `_lx_fn` 一个帧头，`lx_unwind_top` 在函数内的块进出之间不动。

**`restore_unwind_to` 分三层**：chained 层（未接入单帧的区域与 `expr catch` 边界）照旧 `lx_frame_exit()` / 写 `prev`；单帧层只 `lx_slot_exit(&_lx_u{fid})`；frameless 层（§9.3 裁掉的）直接跳过。函数级出口（`return` / `?` / 块尾）统一多发一次 `lx_unwind_top = _lx_fn.prev;`，重复赋值幂等，所以早退与正常出口共用同一段代码。

**本次排除、保持旧形态的地方**（均按「语义等价优先」取舍）：

- 语句表达式（`gen_block_value` / `gen_loop_value` / `gen_if_value` 等包出来的 `__extension__({ … })`）：生成期 `region > 0` 时整个块退回旧形态（自己 `setjmp` + 压链），不赌「`goto` 跳不进 / 跳不出语句表达式」在 clang 各档下可靠。其中 `match` 已在 §9.6 改为直接语句降低、并在 §9.8 推广到所有子表达式位置，不再属于语句表达式；其余语句表达式位置仍保持旧形态。
- `poll` / 任务体 / 线程体 / `LX_GUARD`：自带降落垫，不动。
- 上游新加的 `expr catch (e) { … }` 边界：自带 `_lx_c{fid}` 降落垫，登记成 `chained`，不进分派表。

**与 `errdefer` 合流**：`errdefer` 的标志 `_lx_e{fid}` 在单帧函数里提到函数作用域声明（分派表要置得上它），展开时写成 `case n: _lx_e{fid} = 1; goto _lx_clean_{fid};`，块入口复位成 0。`tests/core/errdefer.lx` 三档输出与 `lx run` 逐字节一致。

**一个真 bug（本轮才发现，与形态无关）**：阶段 5 初次跑起来时 `-O1`/`-O2` 直接 SIGILL（rc 132，clang 把清理余段删成 `ud2`）。真因不是「`goto` 跳进块」，而是帧结构体 `_lx_u{fid}` 在 `longjmp` 前后被写又被读，C11 7.13.2.1p3 规定这种自动变量值不确定，clang 按 UB 优化掉了后续全部清理。修法不改任何发射形态：`lx_frame_enter` / `lx_slot_enter` / `lx_frame_release` / `lx_frame_pop` / `lx_frame_exit` 内部改走 `volatile lx_unwind_frame *vf = f;`，对外签名与语义不变。**原定的「帧声明 + `_lx_clean_*` 标签整体 hoist 到函数作用域」（方案 A）实测对 SIGILL 无收益，本轮未采纳**，只保留这条最小修复。

**实测（`lx_setjmp(` 个数，改前 → 改后，同一基底 `50e8f90`）**：

| 集合 | 文件数 | 总数 | 变化 |
| --- | --- | --- | --- |
| `examples/*.lx` | 75 | 8387 → 4591 | **-3796（-45.3%）** |
| `tests/core/*.lx`（老文件） | 87 | 10001 → 5307 | **-4694（-46.9%）** |
| `tests/core/unwind_single_frame.lx`（新增） | 1 | — → 61 | — |

代表性样本：

| 样本 | 改前 | 改后 | 差 |
| --- | --- | --- | --- |
| `examples/async/timeout.lx` | 113 | 63 | -50 |
| `examples/std/collections_iter.lx` | 109 | 57 | -52 |
| `examples/errors/result.lx` | 110 | 59 | -51 |
| `examples/errors/defer.lx` | 110 | 59 | -51 |
| `examples/errors/panic_unwind.lx` | 111 | 60 | -51 |
| `examples/basics/hello.lx` | 107 | 57 | -50 |

每份文件都含 core/std 全量实例化（约 110 处），所以绝对值虚高，只有同一基底的 delta 有意义：**每个函数稳定省掉约 50 处降落垫**，剩下的 57 左右是「每函数一个 `_lx_fn` 降落垫」加上排除区（语句表达式 / `poll` / 任务体 / `LX_GUARD` / `catch` 边界）。

**回归护栏**：

- `tests/core/unwind_single_frame.lx`：嵌套块退出后继续执行、`return` 早退、`panic` 越过整条函数单帧再被外层捕获，`-O0`/`-O1`/`-O2` 输出逐字节相同。
- `crates/lx/tests/tls_single_frame.rs`：每个 C 函数最多一个 `lx_setjmp(`；带帧函数恰好一个且必须是 `lx_setjmp(_lx_fn.jb)`；分派表 `case` 集合与正文出现的 `_lx_clean_*` 标签一一对应（防止某个块被登记进表却没人接手）。
- `crates/lx/tests/unwind_empty_frame.rs`：断言从「块帧花一个降落垫」改成「块帧不花降落垫，只多一个分派号与一层 `lx_gc_scope_push()`」。

**新不变式（写进断言）**：每个 C 函数块级 `setjmp` ≤ 1。以后任何改动若让某个函数回到「每块一个 `setjmp`」，上面那个 Rust 测试会直接失败。

### 9.5 阶段 5 收口：形参 / 闭包形参 / drop-hoist 的 `volatile` 收摄（2026-12-15）

**背景**：§9.1 末段留的三个 `volatile` 消费者——函数入口压帧之前就发射的形参、闭包形参、`drop` hoist 槽位。阶段 5 的函数级单帧（`_lx_fn`）落地后，这三处有了值槽落点，收摄条件成熟。

**改法**：

1. **声明段推迟到帧装配时发射**（`gen_fn_named` / `gen_method` / `closure` 三处）：形参信息先收集（名字 / 类型 / arg 名），块体生成完按 `cases` 是否为空决定形态——有块需帧（单帧启用）走值槽，无帧退回带 `volatile` 的栈槽（`decl_q` 老口径）。值槽映射（`var_expr` → `(*v_n)`）在块体生成**前**预设（`check_defer_reads` 的断言在块体生成期跑），无单帧时回退成栈槽名。
2. **值槽形态**：`T * volatile v_n = (T *)lx_slot_enter(&_lx_fn, sizeof(T)); *v_n = a_i;`——指针形态同块帧值槽（`* volatile _fr{fid}`）：指针本身是自动存储期局部量，longjmp 回来非 volatile 会被按 UB 优化掉（-O1 实测读到 4382803866）。值槽在 arena 静态存储期，读侧不用 `LX_RELOAD`（`unwind_read` 识别 `(*v_` 前缀直接返回）。GC 根按值槽口径 `lx_gc_push(v_n, …)`。
3. **`lx_slot_enter` 不再写 `vf->prev`**：它原本是块帧压链语义（`prev = lx_unwind_top`），形参值槽拿函数级帧 `_lx_fn` 调它时把 `prev` 覆盖成自己——函数出口 `lx_unwind_top = _lx_fn.prev` 退到自己，RETHROW 的 longjmp 目标错乱，**死循环**（实测 hang 5 分钟，sample 调用图显示 `lx_f` ↔ `lx_main` 反复 longjmp）。单帧块帧的 `prev` 没人读（`restore_unwind_to` 单帧层只 `lx_slot_exit`），chained 层走 `lx_frame_enter` 自己写 prev——删掉安全。
4. **drop-hoist 槽位**：`drop` 方法体恒有 `LX_GUARD`（cases 非空、单帧启用），`gen_drop_body` 的 hoist 段同样搬值槽（`drop_slot_decl` 带 `decl_q` 的那些标量槽位）。`sm` / `drop_hoist` 自身区域内（`payload_ok_param` 排除）保持栈槽。

**实测（`unwind_scalar_param.lx`，改前 → 改后）**：`-O0` 输出 `9`（不变）；`-O1`/`-O2` 改前 `4382803866`（指针被优化掉读到垃圾）→ 改后 `9`（三档一致）。`lx_slot_enter(&_lx_fn, sizeof(int64_t))` 进生成 C，`volatile int64_t v_n` 消失。

**断言更新**：`unwind_scalar_frame.rs` 的 `param_still_uses_volatile` 改名 `param_hoisted_to_slot`——断言从「形参带 volatile、不进值槽」翻成「进 `lx_slot_enter` 值槽、映射 `(*v_n)`、不带 volatile」。`check_defer_reads` 的 debug 断言放行 `(*v_` 前缀（值槽指针形态同 `_fr` 一样是静态存储期）。

### 9.6 阶段 5 补口：match 臂带块接入函数级单帧（2026-12-17）

**问题**：`match` 此前作值一律包进 `__extension__ ({ ... })`；语句表达式 `region > 0`，臂块里的 `while`/`if` 块退回块级 `setjmp`，一个带多个臂块的函数会出现多个 `lx_setjmp(`，破坏「每 C 函数 ≤ 1」不变量；`core/json.lx` 的 `stringify_value`/`Json::get` 就是这种写法。

**改法**：

- `gen_match_inner` / `gen_guarded_match` 支持直接语句模式（direct）：不在语句表达式里生成，结果写调用方给定的临时量；
- `StmtKind::Expr(match)`、`let x = match`（带标注或从分支体推断均可）、`return match`、简单左值 `x = match` 走直接语句模式，调用方把匹配分派放进普通 `{ ... }` 块；
- direct 模式下臂体为 `ExprKind::Block` 时用 `gen_block_impl_ctx(..., Some((dest, ty)))` 直接展开，块尾表达式赋给结果临时量，不再走 `gen_block_value` 的语句表达式包装；臂块与块内 `while`/`if` 于是都落在 C 函数体内，`region == 0`，统一走函数入口 `_lx_fn` + `_lx_st` 分派表（C 允许从函数入口 goto 到 switch case 块内的清理标签）；
- 仍处于任意子表达式位置（如 `println(match ...)`）的 `match` 保持语句表达式旧形态，`region > 0` 回退块级帧；臂体为非块的普通表达式也仍走原 `gen_match_arm_body` 表达式路径。（此条为 12-17 当轮范围；12-21 的 §9.8 已把所有子表达式位置也改为语句块 + 临时量提升，不再发 `__extension__`。）

**回归**：`tests/core/unwind_single_frame.lx` 新增 `match_blocks`（臂块内含 `while`、`if`、局部 `defer`）；`crates/lx/tests/tls_single_frame.rs` 新增 `match_arm_blocks_stay_single_frame`，断言该函数仍只有 1 个 `lx_setjmp(_lx_fn.jb)` 且存在 `switch (_lx_st)` 分派表；三档 `-O0/-O1/-O2` 输出逐字节一致。

### 9.7 阶段 5 补口：async 状态机 poll / 任务体接入函数级单帧（2026-12-18）

**问题**：§9.4 落地时显式排除 poll / 任务体——`gen_async_poll` 与 `gen_spawn_taskified` 不建 `FnFrame` 上下文，任务体里的循环/分支块各自发块级降落垫（`_lx_u{fid}` + `lx_setjmp`），与同步函数的函数级单帧不统一（`async_tcp_stream.lx` 的 `main_poll` 实测 2 个 `lx_setjmp`）。

**改法**：

- 两处装配（`gen_async_poll_key` 覆盖 async fn 与 async 方法、`gen_spawn_taskified` 任务体）在生成 body 前 `fn_frame_begin()`（`single=true`），体内块经 `gen_stmt_block` → `gen_block_impl_ctx` 自动接入 `_lx_st` 分派（块入口赋号、块尾回退、`goto _lx_clean_{fid}` 与清理标签照旧）；挂起点只在顶层语句（E0408 挡死块内 await），挂起出口时 `_lx_st` 恒 0，无需复位。
- 装配时把当前帧（`self.fn_frame`）的 `cases` **取走**再用——`fn_frame_begin` 返回的是换下来的外层帧（cases 恒空），块生成期推进的是新帧；先前误读旧帧导致「块发了 `_lx_st` 语句却没声明」（编译报 undeclared identifier）。
- `_lx_usm` 的 else 分支按 cases 发 `switch (_lx_st)` 分派表（`case N: goto _lx_clean_N`，`errdefer` 标志同 §9.4 提到函数作用域），cases 空（体内无块需帧）时整段不发，生成的 C 与旧形态逐字一致；占位符装配同 `fn_frame_finish` 口径——`strip_st_placeholders` 整段删 `_lx_st` 复位语句（单帧下冗余），`POP_FN_TOKEN` 换 `lx_unwind_top = _lx_usm.prev;`。
- 收益：`main_poll` 2 → 1 个 `lx_setjmp`；poll 与同步函数形态统一。

**回归**：`crates/lx/tests/tls_single_frame.rs` 新增 `poll_functions_are_single_frame`（`async_tcp_stream.lx` 的每个 poll ≤ 1 个 setjmp，带清理报告的状态机 poll 恰好入口一个 `_lx_usm` + `switch (e->_state)`，无块级 `lx_frame_enter`）；`unwind_single_frame.lx` 三档 `-O0/-O1/-O2` 输出逐字节一致；async / net 套件全绿。

### 9.8 阶段 5 补口：`match` 子表达式下降为语句 + 临时量提升（2026-12-21）

**问题**：§9.6 只把求值根位置的 `match` 改成直接语句，任意子表达式位置（函数实参、`&&`/`||` 操作数、`if`/`while` 条件、守卫、臂体、块值尾表达式等）仍包成 `__extension__ ({ … })`。GNU 语句表达式不是标准 C99，MSVC / `-pedantic-errors` 会拒绝；同时它把 `region` 推高到 `> 0`，臂块会退回块级帧。

**改法**：

- `Codegen` 新增提升缓冲 `hoist: Vec<String>`：`gen_match` 不再包 `in_stmt_expr`，先取块级临时量 `_mv{id}`（与既有直接调用点的取号方式一致：先自增 `block_id` 再取号，避免嵌套臂体里的 `match` 撞名），把 `switch`/if 链及结果赋值生成进普通 `{ … }` 块并追加到缓冲，表达式位置返回临时量名；数组返回值声明为临时数组，臂体结果经 `emit_val_assign` 拷入。语句结束时由 `gen_stmt` 把缓冲内容前置到本句之前；函数体、块值、if 值分支、catch、闭包、async 状态机挂起点、spawn 任务体、`defer` 等入口保存并恢复缓冲，保证不漏到错误位置。
- 改变执行条件/时机的子表达式各自用 `hoist_scope` 把提升限制在本层：`&&`/`||` 右操作数生成 `if` 守卫（左侧惰性短路，右操作数里降级出的语句只在右侧真正求值时执行）；`while` 条件改成 `while (1) { <pre> if (!cond) break; <body> }` 每轮重新求值；`else if` 条件非空时展开成 `} else { <pre> if … }`；`match` 守卫的降级语句落在该臂块内、守卫判断之前；`defer` 体把降级语句内联成 `{ <pre> call; }` 保持在作用域退出时求值；臂体/块尾等把提升语句拼进对应块内。
- 带守卫的 `match` 不再发 `goto m_end_{id}` 标签，改用块内 `bool _md{id}` 标志收敛「命中后不再尝试后续分支」：`defer` 的清理代码在正常/panic 两条路径会被内联两遍，C 标签是函数作用域，重复会直接编译失败；标志声明在各 `{ … }` 块内没有此问题。
- 非 `match` 的语句表达式（块表达式作值、`if` 作值、`?`、`catch`、下标、闭包调用、模板插值等）保持原样，不扩大本笔范围。

**回归**：`tests/core/match_hoist.lx` 覆盖枚举/标量/守卫/嵌套 `match`、`if`/`while` 与 else-if 条件、`&&`/`||` 短路与副作用、闭包、`defer`、结构体/数组/元组/字符串拼接/unit 返回值等位置；`crates/lx/tests/match_hoist.rs` 断言运行输出，并从 `--emit-c` 检查用户函数里含 `m_scrut` 的 `__extension__` 为 0、纯 match 函数完全不出现 `__extension__` 与 `m_end_` 标签。全量 `bash scripts/test-fast.sh` 98 个测试二进制全绿（含新增 `match_hoist` 套件）。

## 附录 A：不依赖本设计、建议先单独修的两笔

1. **async / 任务体补预扫描**（阶段 0）。现状：任何 `async fn` 带 `defer` 读局部量，debug 二进制直接 panic（rc=101），release 静默不加 `volatile`。修法：`gen_async_poll`（5086）与 `gen_spawn_taskified`（5937）入口各加一行 `self.prescan_unwind(&f.body);`，并把 `check_defer_reads` 的 panic 消息补上「可能是任务体没做预扫描」。
2. **捕获单元指针入 `byval`**。现状：`cell_decl` 完全不经过 `decl_q`，所以 `defer` 里读捕获变量的那个 cell 指针在 `-O1` 下可能悬垂（实测 SIGSEGV）。最小修法：把 cell 指针的声明也走 `decl_q`，并在 `unwind_reads` 的 Closure 分支上继承 `in_defer`。

这两笔都不需要帧值槽，可以独立审、独立回滚。

## 附录 B：实测记录（2026-12-12，macOS arm64 / clang）

复现命令：

```text
$ lx build p.lx --emit-c --c p.c            # 看产物
$ CC=/tmp/ccO0 lx run p.lx ; CC=/tmp/ccO1 lx run p.lx ; CC=/tmp/ccO2 lx run p.lx
```

其中 `ccO0`/`ccO1`/`ccO2` 是两个字段的 shell 脚本：`#!/bin/sh` 行之后 `exec cc "$@" -O0`（或 `-O1`/`-O2`），把 `-O` 追加在最后以覆盖默认档。

| 用例 | 形状 | `-O0` | `-O1` | `-O2` |
| --- | --- | --- | --- | --- |
| `p.lx` | 标量 `k` + 聚合量 `s.x`，循环 3 次后 panic | `3` / `3` | `3` / `73896` | `3` / `73896` |
| `c2.lx` | `defer println(take(() => k))`，循环 12 次后 panic | `12` | SIGSEGV（rc 139，无输出） | 未复测 |
| `c3.lx` | `defer println(take(() => 7))`（无捕获） | `7` | `7` | — |
| `a3.lx` | `async fn g` + `defer println(k)` | codegen panic @ 7934（三档相同） | 同 | 同 |

结论：

- 标量 `volatile` 那一档**是对的**（三档都是 3）；
- 聚合量在**默认档**就是错的；
- 捕获单元指针在**默认档**直接段错误；
- 现行注释「聚合量实测在 -O2 下正确」只在部分形状下成立（地址逃逸时）。

一个附带现象（未归因到本课题）：`c2.lx` 用 `lx run`（默认档）只返回 rc=1、无任何输出；直接用 `cc -O1` 编译同一份 C 则是 rc=139。两者都是错，只是驱动层把信号转成了 1，需要单独确认 `lx run` 对子进程异常退出的报错路径。
