/* 由 lx 生成（M4.4） */
/* glibc 在 -std=c99 下默认隐藏 POSIX 声明，clock_gettime / nanosleep
会变成隐式声明（Linux 上整份产物编不过）；macOS 的 libc 不要求。
必须写在所有 #include 之前。 */
#if defined(__linux__) && !defined(_POSIX_C_SOURCE)
#define _POSIX_C_SOURCE 200809L
#endif
#include <stdint.h>
#include <stdbool.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <setjmp.h>
#include <pthread.h>
#include <unistd.h>
#include <time.h>
/* Windows：MinGW 没有 sysconf/_SC_NPROCESSORS_ONLN，核数改用 Win32 */
#ifdef _WIN32
#define WIN32_LEAN_AND_MEAN
#define NOMINMAX
#include <windows.h>
#endif

typedef struct lx_closure { void *fn; void *env; } lx_closure;
typedef struct lx_str { const char *data; int64_t len; } lx_str;
/* §9 清理报告：定长、不分配、槽位满后只计数 */
enum { LX_CK_RELEASE = 1, LX_CK_CLOSE = 2, LX_CK_PANIC = 3, LX_CK_STALL = 4 };
typedef struct lx_cleanup_rec { uint16_t site; uint8_t kind; int32_t code; } lx_cleanup_rec;
#define LX_CLEANUP_SLOTS 8
typedef struct lx_cleanup_report {
lx_cleanup_rec slot[LX_CLEANUP_SLOTS];
uint8_t len;
uint32_t overflow;
lx_str panic_msg;   /* §9.2 first_panic：首个清理期 Panic 的载荷 */
uint8_t has_panic;
uint8_t cancelled;  /* §10.1/§10.4：取消不是失败，不计入 total() */
} lx_cleanup_report;
static void lx_cleanup_push(lx_cleanup_report *r, uint16_t site, uint8_t kind, int32_t code) {
if (r->len < LX_CLEANUP_SLOTS) {
r->slot[r->len].site = site;
r->slot[r->len].kind = kind;
r->slot[r->len].code = code;
r->len += 1;
} else { r->overflow += 1; }
}
static uint32_t lx_cleanup_total(const lx_cleanup_report *r) {
return (uint32_t)r->len + r->overflow;
}
/* §9.3 站点表项：记录里只存编号，字符串都指向静态存储 */
typedef struct lx_site { const char *file; uint32_t line; const char *ty; const char *path; const char *note; } lx_site;
/* §9.3 站点表：编号 → 文件 / 行 / 类型 / 字段路径（记录里只存编号，无指针） */
static const lx_site lx_sites[] = {
    { "tests/core/unit_sm_local.lx", 1, "-", "", "unknown" },
    { "tests/core/unit_sm_local.lx", 14, "", "", "task-group" },
    { "tests/core/unit_sm_local.lx", 14, "lx_task_handle *", "", "release" },
};
#define LX_SITE_COUNT ((uint32_t)(sizeof(lx_sites) / sizeof(lx_sites[0])))

/* §9.3 读取接口：明细只遍历 inline[0..len]，total = len + overflow。
渲染在读取路径上做（允许分配），清理路径本身永远不格式化字符串。 */
static uint32_t lx_cleanup_failures(const lx_cleanup_report *r) {
return (uint32_t)r->len;
}
static uint32_t lx_cleanup_overflow(const lx_cleanup_report *r) {
return r->overflow;
}
static const char *lx_cleanup_kind_name(uint8_t k) {
switch (k) {
case LX_CK_RELEASE: return "release";
case LX_CK_CLOSE: return "close";
case LX_CK_PANIC: return "panic";
case LX_CK_STALL: return "stall";
default: return "?";
}
}
static void lx_gc_root_add(void *p);
static void *lx_gc_new(size_t n);
/* §9.3 站点表项：记录里只存编号，字符串都指向静态存储 */
/* 第 i 条明细渲染成一行：`<kind> <file>:<line> <type>.<path> code=<c>`。
越界返回空串；site 编号越界（表满退化）落到 0 号「未知」条目。 */
static int lx_cleanup_fmt_rec(const lx_cleanup_rec *rec, char *buf, int cap) {
const lx_site *st = (rec->site < LX_SITE_COUNT) ? &lx_sites[rec->site] : &lx_sites[0];
int n;
if (st->ty[0] && st->path[0]) {
n = snprintf(buf, (size_t)cap, "%s %s:%u %s.%s code=%d",
lx_cleanup_kind_name(rec->kind), st->file, (unsigned)st->line,
st->ty, st->path, (int)rec->code);
} else if (st->ty[0]) {
n = snprintf(buf, (size_t)cap, "%s %s:%u %s code=%d",
lx_cleanup_kind_name(rec->kind), st->file, (unsigned)st->line,
st->ty, (int)rec->code);
} else {
n = snprintf(buf, (size_t)cap, "%s %s:%u code=%d",
lx_cleanup_kind_name(rec->kind), st->file, (unsigned)st->line,
(int)rec->code);
}
if (n < 0) { n = 0; }
if (n > cap - 1) { n = cap - 1; }
return n;
}
static lx_str lx_cleanup_detail(const lx_cleanup_report *r, int32_t i) {
if (i < 0 || (uint32_t)i >= (uint32_t)r->len) { return (lx_str){ "", INT64_C(0) }; }
char buf[256];
int n = lx_cleanup_fmt_rec(&r->slot[i], buf, (int)sizeof buf);
char *p = lx_gc_new((size_t)n + 1);
if (!p) { fprintf(stderr, "panic: out of memory\n"); exit(1); }
memcpy(p, buf, (size_t)n + 1);
return (lx_str){ p, n };
}
static lx_str lx_cleanup_panic_msg(const lx_cleanup_report *r) {
return r->has_panic ? r->panic_msg : (lx_str){ "", INT64_C(0) };
}
/* 报告的使用方（进程退出钩子、测试）统一渲染：结构化事实在这里变成日志 */
static void lx_cleanup_render(const lx_cleanup_report *r, FILE *f) {
for (uint32_t i = 0; i < (uint32_t)r->len; i += 1) {
lx_str d = lx_cleanup_detail(r, (int32_t)i);
fprintf(f, "cleanup: %.*s\n", (int)d.len, d.data);
}
if (r->overflow > 0) {
fprintf(f, "cleanup: %u more failures (details dropped)\n", r->overflow);
}
if (r->has_panic) {
fprintf(f, "cleanup: panic: %.*s\n", (int)r->panic_msg.len, r->panic_msg.data);
}
}
/* §9.4 spill：调用方在**清理之外**显式开启的堆收集——把当前函数的报告
整体并入进程级存储（每份报告各自的明细全保留）并清空源报告。malloc
只发生在这条路径上，清理路径本身仍然不分配；分配失败退化为只计数。 */
static lx_cleanup_report *lx_spill_reports = NULL;
static uint32_t lx_spill_count = 0, lx_spill_cap = 0;
static uint32_t lx_spill_overflow = 0;
/* 多线程（§17.1）：工作线程的函数收尾都可能 spill，表与计数加锁 */
static pthread_mutex_t lx_spill_mtx = PTHREAD_MUTEX_INITIALIZER;
static int32_t lx_cleanup_spill(lx_cleanup_report *r) {
int32_t total = (int32_t)lx_cleanup_total(r);
if (total == 0) { return 0; }
pthread_mutex_lock(&lx_spill_mtx);
if (lx_spill_count == lx_spill_cap) {
uint32_t nc = lx_spill_cap ? lx_spill_cap * 2 : 8;
lx_cleanup_report *np = (lx_cleanup_report *)malloc((size_t)nc * sizeof(lx_cleanup_report));
if (!np) {
lx_spill_overflow += (uint32_t)total;
r->len = 0; r->overflow = 0; r->has_panic = 0;
pthread_mutex_unlock(&lx_spill_mtx);
return total;
}
if (lx_spill_reports) {
memcpy(np, lx_spill_reports, (size_t)lx_spill_count * sizeof(lx_cleanup_report));
free(lx_spill_reports);
}
lx_spill_reports = np;
lx_spill_cap = nc;
}
lx_cleanup_report *dst = &lx_spill_reports[lx_spill_count];
*dst = *r;
/* ② §5.4：载荷借用 `lx_panic_msg`（GC 根持有），不复制、不接管所有权
——spill 记录只持一份切片，谁都不释放它。 */
lx_spill_count += 1;
r->len = 0; r->overflow = 0; r->has_panic = 0;
r->panic_msg = (lx_str){ "", INT64_C(0) };
pthread_mutex_unlock(&lx_spill_mtx);
return total;
}
static uint32_t lx_cleanup_spilled_total(void) {
uint32_t n = lx_spill_overflow;
for (uint32_t j = 0; j < lx_spill_count; j += 1) {
n += lx_cleanup_total(&lx_spill_reports[j]);
}
return n;
}
static const lx_cleanup_rec *lx_spill_find(int32_t i) {
if (i < 0) { return NULL; }
uint32_t idx = (uint32_t)i;
uint32_t n = 0;
for (uint32_t j = 0; j < lx_spill_count; j += 1) {
const lx_cleanup_report *cur = &lx_spill_reports[j];
if (idx < n + (uint32_t)cur->len) { return &cur->slot[idx - n]; }
n += cur->len;
}
return NULL;
}
static lx_str lx_cleanup_spilled_detail(int32_t i) {
const lx_cleanup_rec *rec = lx_spill_find(i);
if (!rec) { return (lx_str){ "", INT64_C(0) }; }
char buf[256];
int n = lx_cleanup_fmt_rec(rec, buf, (int)sizeof buf);
char *p = lx_gc_new((size_t)n + 1);
if (!p) { fprintf(stderr, "panic: out of memory\n"); exit(1); }
memcpy(p, buf, (size_t)n + 1);
return (lx_str){ p, n };
}
/* §9.5 进程退出钩子：main 正常返回后把堆收集渲染到 stderr，每份并入的
报告各走一遍 lx_cleanup_render。panic 退出（exit 101）不经过这里——
panic 消息自身已经打印，且报告还挂在各自函数的栈帧里。 */
static void lx_cleanup_exit_hook(void) {
if (lx_spill_count == 0 && lx_spill_overflow == 0) { return; }
for (uint32_t j = 0; j < lx_spill_count; j += 1) {
lx_cleanup_render(&lx_spill_reports[j], stderr);
}
if (lx_spill_overflow > 0) {
fprintf(stderr, "cleanup: %u more failures (details dropped)\n", lx_spill_overflow);
}
}
static void lx_cleanup_spill_free(void) {
/* ② §5.4：spill 记录里的载荷只是借用，不归它释放 */
free(lx_spill_reports);
lx_spill_reports = NULL;
lx_spill_count = 0;
lx_spill_cap = 0;
}
/* §5 Panic：清理期的 Panic 被延迟——记录后继续释放，全部处理完再重抛。
`lx_panicking` 为真表示已有 Panic 在传播（尚未到顶层），此时再 Panic
即 §5.3 的双重 Panic，直接 abort，不再尝试展开。 */
typedef struct lx_unwind_frame { struct lx_unwind_frame *prev; jmp_buf jb; } lx_unwind_frame;
static __thread lx_unwind_frame *lx_unwind_top;
static __thread int lx_panicking;
static __thread lx_str lx_panic_msg;
static void lx_panic_rethrow(void) {
if (lx_unwind_top) longjmp(lx_unwind_top->jb, 1);
fflush(stderr);
fprintf(stderr, "panic: %.*s\n", (int)lx_panic_msg.len, lx_panic_msg.data);
exit(101);
}
static void lx_panic_raise(lx_str msg) {
if (lx_panicking) {
fflush(stderr);
fprintf(stderr, "panic during cleanup: %.*s\n", (int)msg.len, msg.data);
abort();
}
lx_panicking = 1;
lx_panic_msg = msg;
if (msg.data) lx_gc_root_add((void *)msg.data);
lx_panic_rethrow();
}
/* 保护边界捕获到 Panic：写一条 DropPanicked，首个载荷存进报告（§5.2、§9.2） */
static void lx_cleanup_caught(lx_cleanup_report *r, uint16_t site) {
if (!r->has_panic) {
lx_cleanup_push(r, site, LX_CK_PANIC, 0);
r->has_panic = 1;
r->panic_msg = lx_panic_msg;
}
}
/* §5.1 / §8.3 单次释放的保护边界：失败或 Panic 都不得中断同一计划中的其它释放 */
#define LX_GUARD(rep, site, call) \
do { \
lx_unwind_frame _lx_g; \
_lx_g.prev = lx_unwind_top; \
lx_unwind_top = &_lx_g; \
if (lx_setjmp(_lx_g.jb) == 0) { call; lx_unwind_top = _lx_g.prev; } \
else { lx_unwind_top = _lx_g.prev; lx_cleanup_caught(&(rep), (site)); } \
} while (0)
/* 清理计划跑完后，把延迟的 Panic 继续向上抛（§5.2） */
#define LX_RETHROW_IF_PANICKING() do { if (lx_panicking) lx_panic_rethrow(); } while (0)
/* ② §5.1：非 void 函数体的正常出口是块尾的 `return`，展开出口必
走 rethrow——函数末尾永远到不了。包成宏，以后换实现只改一处。 */
#define lx_unreachable_end() __builtin_unreachable()

             /* ② 块级降落垫每次进块都要 `setjmp`。glibc/macOS 的 `setjmp` 会

                额外保存信号屏蔽字（两次系统调用），热循环里把它变成 10 倍以上

                开销；`_setjmp` 只存寄存器，与 `longjmp` 配对使用完全等价。 */

             #if defined(_WIN32)
/* MinGW 的 `_setjmp` 是两参内建（`__intrinsic_setjmpex`），一参写法编不过；
Windows 上退回标准 `setjmp`（它本来就只存寄存器，没有 glibc 的信号屏蔽字开销）。 */
#define lx_setjmp(b) setjmp(b)
#else
#define lx_setjmp(b) _setjmp(b)
#endif
/* §5.1：清理路径读局部量必须走 volatile 重载。longjmp 回来后，
被赋值过的非 volatile 自动变量的值按 C 标准是不确定的：clang
-O2 会把「只在一侧赋值」的局部量留在寄存器里，展开回来读到
的就是野指针（② 实测：任务句柄变成栈地址，释放时 UAF）。
这些局部量的地址已经被析构调用取走（落栈），volatile 重载
保证从内存里取。 */
#define LX_RELOAD(v) (*(__typeof__(v) volatile *)&(v))
/* 后面的字符串/切片 helper 要用托管分配口，而 GC 运行时更靠后输出，
这里先行声明。 */
static void *lx_gc_new(size_t n);
static int64_t lx_str_len(lx_str s) { return s.len; }
static bool lx_str_eq(lx_str a, lx_str b) {
if (a.len != b.len) return false;
return a.len == 0 || memcmp(a.data, b.data, (size_t)a.len) == 0;
}
static int32_t lx_str_cmp(lx_str a, lx_str b) {
int64_t n = a.len < b.len ? a.len : b.len;
for (int64_t i = 0; i < n; i += 1) {
unsigned char x = (unsigned char)a.data[i];
unsigned char y = (unsigned char)b.data[i];
if (x != y) return x < y ? -1 : 1;
}
if (a.len < b.len) return -1;
if (a.len > b.len) return 1;
return 0;
}
static lx_str lx_str_concat(lx_str a, lx_str b) {
int64_t n = a.len + b.len;
char *p = lx_gc_new((size_t)n + 1);
if (!p) { fprintf(stderr, "panic: out of memory\n"); exit(1); }
memcpy(p, a.data, (size_t)a.len);
memcpy(p + a.len, b.data, (size_t)b.len);
p[n] = '\0';
return (lx_str){ p, n };
}
static lx_str lx_str_slice(lx_str s, int64_t lo, int64_t hi) {
if (lo < 0 || hi < lo || hi > s.len) { fprintf(stderr, "panic: string slice out of bounds\n"); exit(1); }
return (lx_str){ s.data + lo, hi - lo };
}
static lx_str lx_str_from_i64(int64_t v) {
char buf[32];
int n = snprintf(buf, sizeof buf, "%lld", (long long)v);
char *p = lx_gc_new((size_t)n + 1);
if (!p) { fprintf(stderr, "panic: out of memory\n"); exit(1); }
memcpy(p, buf, (size_t)n + 1);
return (lx_str){ p, n };
}
static lx_str lx_str_from_f64(double v) {
char buf[32];
int n = snprintf(buf, sizeof buf, "%g", v);
char *p = lx_gc_new((size_t)n + 1);
if (!p) { fprintf(stderr, "panic: out of memory\n"); exit(1); }
memcpy(p, buf, (size_t)n + 1);
return (lx_str){ p, n };
}
static lx_str lx_str_from_char(char c) {
char *p = lx_gc_new(2);
if (!p) { fprintf(stderr, "panic: out of memory\n"); exit(1); }
p[0] = c; p[1] = '\0';
return (lx_str){ p, 1 };
}
static char lx_str_at(lx_str s, int64_t i) {
if (i < 0 || i >= s.len) { fprintf(stderr, "panic: string index out of bounds\n"); exit(1); }
return s.data[i];
}


/* §9.4 归并：子报告并入父报告。明细上界是常数（LX_CLEANUP_SLOTS），
   超出只累加计数，因此整体 O(1)、不分配、不重排；Panic 载荷只搬引用
   （归 GC 根持有，不拷贝也不释放）。最早发生的失败优先保留。 */
static void lx_cleanup_merge(lx_cleanup_report *dst, const lx_cleanup_report *src) {
    uint32_t i;
    if (!dst || !src || dst == src) { return; }
    for (i = 0; i < (uint32_t)src->len; i += 1) {
        if (dst->len < LX_CLEANUP_SLOTS) { dst->slot[dst->len] = src->slot[i]; dst->len += 1; }
        else { dst->overflow += 1; }
    }
    dst->overflow += src->overflow;
    if (src->has_panic && !dst->has_panic) { dst->has_panic = 1; dst->panic_msg = src->panic_msg; }
    if (src->cancelled) { dst->cancelled = 1; }
}

/* §10.4：当前线程上的保护边界（任务体 / 线程体 / 组）报告。函数体在自己的
   出口把本地报告并进来；没有边界时直接丢弃（§10.1 第一行「丢弃」）。
   用 TLS 而不是参数：清理路径不能新增调用约定，也不延长任何对象的生命周期。 */
static __thread lx_cleanup_report *lx_cleanup_sink;

/* 函数体出口：把本地报告并入当前边界。并入后清空源——同一函数有多个出口
   （块尾、提前 return、展开），不清就会重复计数，total() 也就不准了。 */
static void lx_cleanup_flush(lx_cleanup_report *r) {
    if (!r->len && !r->overflow && !r->has_panic && !r->cancelled) { return; }
    if (!lx_cleanup_sink || lx_cleanup_sink == r) { return; }
    lx_cleanup_merge(lx_cleanup_sink, r);
    r->len = 0;
    r->overflow = 0;
    r->has_panic = 0;
    r->cancelled = 0;
    r->panic_msg = (lx_str){ "", INT64_C(0) };
}


#define LX_GC_ON 1
/* 空闲链复用会让"读到已释放又被复用的块"变成静默读到零值，ASan 抓不到。
   LX_GC_REUSE=0 退回直接 free，配合 -fsanitize=address 复现悬垂读。 */
#define LX_GC_REUSE 1
/* C11.2 留下的口径：按累计分配字节触发，而不是按分配次数——缓冲托管之后
   单次分配可以是几 MB，按次数计数会让一整个几何增长序列都堆到下一轮。 */
/* C11.3 按 DESIGN §19.2 改成自适应：回收后按存活堆比例抬阈值，
   H_next = L + max(L × G, M)。比较口径是"已提交字节"而非存活字节
   （§24.7 P1-07：非移动 GC 的堆不缩，只看存活会低估）。
   G = 50%、M = 256KB。§24.7 给 M 的建议初值是 16MiB，那是按服务端堆算的，
   本实现的典型工作集在几 MB 量级，M 取 16MiB 等于永远不回收，所以收敛到
   与初值同量级；G 落在 §24.7 允许的 0.25–1.0 区间内。
   初值可由编译期环境变量 LX_GC_THRESHOLD 覆盖（单位字节，见 parse_gc_threshold）。 */
#define LX_GC_THRESHOLD 262144
#define LX_GC_MIN_GROWTH (1 << 18)
#define LX_GC_GROWTH_PCT 50

/* C11.4：对象头压到一个 size_t（原来 next + size + marked 占 24 字节，是海量
   小字符串场景下开回收反而更占内存的主因）。标记位占用最低位——所有登记尺寸
   都向上取到 16 的倍数，低 4 位天然是 0。侵入式链表一并去掉：对象统一挂在
   lx_gc_objs 数组上，而它原本每次回收都要重建的"排序起点索引"就是同一份表。 */
typedef struct lx_gc_hdr {
    size_t size;
} lx_gc_hdr;
#define LX_GC_MARK 1u
#define LX_GC_BYTES(h) ((h)->size & ~(size_t)LX_GC_MARK)
#define LX_GC_MARKED(h) (((h)->size & (size_t)LX_GC_MARK) != 0)
#define LX_GC_SET_MARKED(h) ((h)->size |= (size_t)LX_GC_MARK)
#define LX_GC_CLR_MARKED(h) ((h)->size &= ~(size_t)LX_GC_MARK)
#define LX_GC_PAYLOAD(o) ((void *)((unsigned char *)(o) + sizeof(lx_gc_hdr)))

static lx_gc_hdr **lx_gc_objs;
static size_t lx_gc_objs_n;
static size_t lx_gc_objs_cap;
/* DESIGN §20.2 固定尺寸等级：16B 起、16B 一级、512B 封顶，超过走裸分配路径。
   清扫下来的块按等级挂进空闲链，链头写在块自己的 payload 里（payload 至少
   16 字节，放得下一个指针）。§24.7 建议"16B 起、约 1.25 倍递增"，但同一份
   建议又要求 16B 对齐，小尺寸段两种取法本来就是同一批数，所以做成等差。 */
#define LX_GC_CLASS_MIN 16
#define LX_GC_CLASS_STEP 16
#define LX_GC_CLASS_MAX 512
#define LX_GC_NCLASSES (LX_GC_CLASS_MAX / LX_GC_CLASS_STEP)
static lx_gc_hdr *lx_gc_free[LX_GC_NCLASSES];
/* C11.5（§20.2 + §24.7）：512B–32KiB 的中对象也走固定档位，不再一块一 malloc。
   下限段用 1.25–1.5 倍级差（640/768/1024/…），避免把 600B 的对象舍入成 4KiB
   ——那是 6 倍内部碎片，比不回收还糟；4KiB 以上一律整页，所以上限段就是
   字面意义的按页分配。超过 32KiB 走独立大对象路径：不 Pool、清扫即 free。 */
#define LX_GC_BIG_MAX ((size_t)32 * 1024)
static const size_t lx_gc_big_sizes[] = { 640, 768, 1024, 1280, 1536, 2048, 3072,
                                          4096, 6144, 8192, 12288, 16384, 24576, 32768 };
#define LX_GC_NBIG 14 /* 与上面 lx_gc_big_sizes 的元素个数一致 */
static lx_gc_hdr *lx_gc_free_big[LX_GC_NBIG];

/* 请求大小 → 能装下它的最小档位；超出 32KiB 返回 -1（走大对象路径） */
static int lx_gc_big_class(size_t size, size_t *want) {
    for (size_t i = 0; i < LX_GC_NBIG; i += 1) {
        if (size <= lx_gc_big_sizes[i]) { *want = lx_gc_big_sizes[i]; return (int)i; }
    }
    return -1;
}

/* 已分配块的尺寸 → 档位。清扫时必须精确匹配：尺寸凑巧落进档位区间不算命中，
   否则会把 5000B 的块挂到 6144B 的链上，下一轮按 6144B 复用就多了 1KB。 */
static int lx_gc_big_exact(size_t size) {
    for (size_t i = 0; i < LX_GC_NBIG; i += 1) {
        if (lx_gc_big_sizes[i] == size) return (int)i;
    }
    return -1;
}
static size_t lx_gc_reused;
static size_t lx_gc_pool_bytes;
static lx_gc_hdr **lx_gc_tab;
static size_t lx_gc_tab_cap;
static size_t lx_gc_live_count(void);

static size_t lx_gc_live;
static size_t lx_gc_committed;
static size_t lx_gc_threshold = LX_GC_THRESHOLD;
/* C11.5（§24.7）：堆上限（字节，0 = 不限）。逼近时强制回收，回收后仍不够就
   终止。用"已提交字节"当口径，不读 RSS——跨平台拿 RSS 要平台分支，
   而 §24.7 要的是"逼近上限就回收"这个行为，不是某个具体的内核计数。 */
static size_t lx_gc_max_heap;
/* §24.8 阻塞点：包住外部 I/O、FFI、锁等待。进入后不再触发回收，退出时补一次。
   单线程非移动 GC 没有"等待该线程"的问题，这里的语义就是"这段时间别回收"：
   阻塞期间新分配的块只进了 keepbuf，回收会把它们连同调用方未登记的指针一起扫掉。
   多线程后 blocking 计数搬到 TLS（lx_gc_t.blocking），只约束本线程的分配。 */
static size_t lx_gc_blocked;
static size_t lx_gc_runs;
static size_t lx_gc_freed;
static size_t lx_gc_peak;
static lx_gc_hdr **lx_gc_wl;
static size_t lx_gc_wl_n;
static size_t lx_gc_wl_cap;
/* —— 多线程改造（§17.1 的运行时前提）——
   原实现假设整个进程只有一个线程：根栈、keepbuf、影子标记栈全是全局变量，
   回收在任意分配点同步发生。多线程后这套同步回收不再成立，v0 采用真正的
   停世握手（TSAN 手跑验证过两级教训）：
   1. 只给分配加锁不够——回收要扫描各线程 keepbuf/根栈 *内容*，mutator
      同时在改对象载荷就是数据竞争（保守扫描读到半截指针还可能漏标）；
   2. "alloc 之后、keep 之前"的空窗里新对象还没进任何根集合，另一线程
      此时启动回收会把它当垃圾收掉（UAF）。
   所以回收必须等**所有**注册线程在安全点停稳（park），期间谁都不许动堆：
   - 共享堆状态（对象表/哈希索引/空闲链/计数器）由 lx_gc_alloc_mtx 保护；
   - 停世协议（want_stop/parked/注册表）由 lx_gc_park_mtx 保护，安全点
     = 每次 GC 操作的出口：mutator 写完缓冲再停车，回收者看到全员停稳
     才开始扫——park 之前的一切写入经 park_mtx 的释放/获取建立
     happens-before，缓冲写本身不需要锁；
   - 执行器的阻塞等待（lx_rt_wait / worker 空闲）记入 safe_blocked：
     等待方不持有任何 GC 状态，等待期间回收可以直接扫它，算"已停稳"。
   lx_gc_mt 在第二个线程注册后置位；单线程程序（今天的全部程序）走
   原来的无锁快路径，行为与开销都不变。 */
typedef struct lx_gc_mark {
    size_t keep;
    size_t top;
} lx_gc_mark;

typedef struct lx_gc_tls {
    void **rb;               /* 根栈：登记成根的栈槽区间 */
    size_t *rw;
    size_t top;
    size_t rcap;
    void **keepbuf;          /* 按值保留缓冲 */
    size_t keep_n;
    size_t keep_cap;
    lx_gc_mark *mstack;      /* 影子标记栈：进入作用域 push、离开 pop */
    size_t msp;
    size_t mcap;
    int blocking;            /* §24.8 阻塞点嵌套计数 */
    struct lx_gc_tls *next;  /* 线程注册表链 */
} lx_gc_tls;

static __thread lx_gc_tls lx_gc_t;
static __thread int lx_gc_tls_ready;
static pthread_mutex_t lx_gc_alloc_mtx = PTHREAD_MUTEX_INITIALIZER;
static pthread_mutex_t lx_gc_park_mtx = PTHREAD_MUTEX_INITIALIZER;
static pthread_cond_t lx_gc_park_cv = PTHREAD_COND_INITIALIZER;
static pthread_cond_t lx_gc_resume_cv = PTHREAD_COND_INITIALIZER;
static int lx_gc_want_stop;                  /* 回收者请求：全员到安全点停车 */
static int lx_gc_parked;                     /* 已停车线程数 */
static int lx_gc_safe_blocked;               /* 阻塞在执行器等待点：等价已停稳 */
static int lx_gc_collect_busy;               /* 回收互斥：同一时刻只一个回收者 */
static lx_gc_tls *lx_gc_threads;             /* 注册表：回收时扫每个线程的根 */
static int lx_gc_nthreads;
static pthread_once_t lx_gc_once = PTHREAD_ONCE_INIT;
/* 多线程开关：第二个线程注册后置位（写入发生在该注册持有的锁内）。
   spawn_thread 每次都可能新建线程——读方（锁快路径、安全点）与新线程的
   注册写可以真并发，volatile 只保证可见性不保证原子性（TSAN 手跑抓过），
   这里用 GCC/Clang 内建原子（C99 没有 _Atomic）。单线程程序永远读到 0，
   走无锁快路径。 */
static volatile int lx_gc_mt;
static int lx_gc_mt_load(void) { return __atomic_load_n(&lx_gc_mt, __ATOMIC_ACQUIRE); }

static void lx_gc_lock(void) { if (lx_gc_mt_load()) pthread_mutex_lock(&lx_gc_alloc_mtx); }
static void lx_gc_unlock(void) { if (lx_gc_mt_load()) pthread_mutex_unlock(&lx_gc_alloc_mtx); }

/* 安全点：mutator 在这里响应停世请求。请求在就停车，等回收者放行。
   调用约定：安全点必须放在"该操作全部写入完成之后"——停车即承诺
   之前的写对回收者可见（HB 经 park_mtx）。 */
static void lx_gc_safepoint(void) {
    if (!lx_gc_mt_load() || !lx_gc_tls_ready) return;
    pthread_mutex_lock(&lx_gc_park_mtx);
    if (lx_gc_want_stop) {
        lx_gc_parked += 1;
        pthread_cond_broadcast(&lx_gc_park_cv);
        while (lx_gc_want_stop)
            pthread_cond_wait(&lx_gc_resume_cv, &lx_gc_park_mtx);
        lx_gc_parked -= 1;
        pthread_cond_broadcast(&lx_gc_park_cv);
    }
    pthread_mutex_unlock(&lx_gc_park_mtx);
}

/* 执行器的阻塞等待点（lx_rt_wait / worker 空闲）：等待期间不碰任何 GC
   状态，回收者可以直扫本线程，记入 safe_blocked 等价"已停稳"。
   纪律：标记窗口内不得出现任何 GC 操作——两个窗口之间（醒来 → 撤销
   标记）若停世请求在途，先补停车再继续，杜绝"已停稳"与"正在动堆"
   双重计数。 */
static void lx_gc_mark_waiter(void) {
    pthread_mutex_lock(&lx_gc_park_mtx);
    lx_gc_safe_blocked += 1;
    pthread_cond_broadcast(&lx_gc_park_cv);
    pthread_mutex_unlock(&lx_gc_park_mtx);
}

static void lx_gc_unmark_waiter(void) {
    pthread_mutex_lock(&lx_gc_park_mtx);
    lx_gc_safe_blocked -= 1;
    if (lx_gc_want_stop) {
        lx_gc_parked += 1;
        pthread_cond_broadcast(&lx_gc_park_cv);
        while (lx_gc_want_stop)
            pthread_cond_wait(&lx_gc_resume_cv, &lx_gc_park_mtx);
        lx_gc_parked -= 1;
    }
    pthread_cond_broadcast(&lx_gc_park_cv);
    pthread_mutex_unlock(&lx_gc_park_mtx);
}

/* 共享结构只初始化一次；每线程缓冲在首次触碰 GC 的线程上各自分配 */
static void lx_gc_boot_shared(void) {
    lx_gc_tab_cap = 1024;
    lx_gc_tab = (lx_gc_hdr **)calloc(lx_gc_tab_cap, sizeof(lx_gc_hdr *));
    lx_gc_wl_cap = 128;
    lx_gc_wl = (lx_gc_hdr **)malloc(lx_gc_wl_cap * sizeof(lx_gc_hdr *));
    {
        const char *cap = getenv("LX_GC_MAX_HEAP");
        if (cap) { long v = atol(cap); if (v > 0) lx_gc_max_heap = (size_t)v; }
    }
}

static void lx_gc_tls_init(void) {
    if (lx_gc_tls_ready) return;
    lx_gc_tls_ready = 1;
    pthread_once(&lx_gc_once, lx_gc_boot_shared);
    lx_gc_t.rcap = 128;
    lx_gc_t.rb = (void **)malloc(lx_gc_t.rcap * sizeof(void *));
    lx_gc_t.rw = (size_t *)malloc(lx_gc_t.rcap * sizeof(size_t));
    lx_gc_t.keep_cap = 64;
    lx_gc_t.keepbuf = (void **)malloc(lx_gc_t.keep_cap * sizeof(void *));
    /* 注册进线程表：回收要扫每个线程的根栈与 keepbuf。注册一律持真锁、
       与 mt 开关无关——两个线程同时首次触碰 GC 时，注册表不能写歪。 */
    pthread_mutex_lock(&lx_gc_park_mtx);
    lx_gc_t.next = lx_gc_threads;
    lx_gc_threads = &lx_gc_t;
    lx_gc_nthreads += 1;
    if (lx_gc_nthreads > 1) __atomic_store_n(&lx_gc_mt, 1, __ATOMIC_RELEASE);
    pthread_mutex_unlock(&lx_gc_park_mtx);
}

/* 工作线程退出前调用：先响应可能在途的停世请求（否则回收者会等一个
   永远不会停车的线程），再从注册表摘链、释放私有缓冲。
   之后本线程不得再碰 GC。 */
static void lx_gc_thread_exit(void) {
    if (!lx_gc_tls_ready) return;
    pthread_mutex_lock(&lx_gc_park_mtx);
    while (lx_gc_want_stop) {
        lx_gc_parked += 1;
        pthread_cond_broadcast(&lx_gc_park_cv);
        while (lx_gc_want_stop)
            pthread_cond_wait(&lx_gc_resume_cv, &lx_gc_park_mtx);
        lx_gc_parked -= 1;
        pthread_cond_broadcast(&lx_gc_park_cv);
    }
    lx_gc_tls **pp = &lx_gc_threads;
    while (*pp && *pp != &lx_gc_t) pp = &(*pp)->next;
    if (*pp) *pp = lx_gc_t.next;
    lx_gc_nthreads -= 1;
    pthread_mutex_unlock(&lx_gc_park_mtx);
    lx_gc_tls_ready = 0;
    free(lx_gc_t.rb);
    free(lx_gc_t.rw);
    free(lx_gc_t.keepbuf);
    free(lx_gc_t.mstack);
}

static lx_gc_mark lx_gc_enter(void) {
    lx_gc_mark m;
    m.keep = lx_gc_t.keep_n;
    m.top = lx_gc_t.top;
    return m;
}

static void lx_gc_leave(lx_gc_mark m) {
    if (m.keep < lx_gc_t.keep_n) lx_gc_t.keep_n = m.keep;
    if (m.top < lx_gc_t.top) lx_gc_t.top = m.top;
}

static void lx_gc_scope_push(void) {
    if (!LX_GC_ON) return;
    lx_gc_tls_init();
    if (lx_gc_t.msp == lx_gc_t.mcap) {
        lx_gc_t.mcap = lx_gc_t.mcap * 2 + 16;
        lx_gc_t.mstack = (lx_gc_mark *)realloc(lx_gc_t.mstack, lx_gc_t.mcap * sizeof(lx_gc_mark));
    }
    lx_gc_t.mstack[lx_gc_t.msp++] = lx_gc_enter();
    lx_gc_safepoint();
}

static void lx_gc_scope_pop(void) {
    if (!LX_GC_ON || lx_gc_t.msp == 0) return;
    lx_gc_t.msp -= 1;
    lx_gc_leave(lx_gc_t.mstack[lx_gc_t.msp]);
    lx_gc_safepoint();
}

/* 按值保留：对象刚分配出来、还没落进任何已登记的栈槽时用它兜住。
   缓冲本身在堆上，所以条目永不悬垂，最多是超额存活。 */
static void lx_gc_keep(void *payload) {
    if (!LX_GC_ON || !payload) return;
    lx_gc_tls_init();
    if (lx_gc_t.keep_n == lx_gc_t.keep_cap) {
        lx_gc_t.keep_cap *= 2;
        lx_gc_t.keepbuf = (void **)realloc(lx_gc_t.keepbuf, lx_gc_t.keep_cap * sizeof(void *));
    }
    lx_gc_t.keepbuf[lx_gc_t.keep_n++] = payload;
    /* 出口安全点：写完再停车。alloc→keep 之间没有安全点，本函数若在
       写入前停车，回收者会把刚分配、还没进任何根集合的对象收掉。 */
    lx_gc_safepoint();
}

static size_t lx_gc_hash(const void *payload) {
    size_t x = (size_t)payload;
    x = (x >> 4) * (size_t)0x9e3779b97f4a7c15ULL;
    return x ^ (x >> 29);
}

static lx_gc_hdr **lx_gc_slot(const void *payload) {
    size_t mask = lx_gc_tab_cap - 1;
    size_t i = lx_gc_hash(payload) & mask;
    while (lx_gc_tab[i] && LX_GC_PAYLOAD(lx_gc_tab[i]) != payload)
        i = (i + 1) & mask;
    return &lx_gc_tab[i];
}

/* 登记数组扩容：先留好位置再 malloc，避免分配成功却没地方登记。
   表项本身是 GC 指针，但这份数组只在回收内部使用、每次回收都由分配路径
   重新写满，不参与扫描，所以不需要登记成根。 */
static int lx_gc_obj_reserve(void) {
    if (lx_gc_objs_n + 1 <= lx_gc_objs_cap) return 1;
    size_t nc = lx_gc_objs_cap ? lx_gc_objs_cap * 2 : 64;
    lx_gc_hdr **nx = (lx_gc_hdr **)realloc(lx_gc_objs, nc * sizeof(lx_gc_hdr *));
    if (!nx) return 0;
    lx_gc_objs = nx;
    lx_gc_objs_cap = nc;
    return 1;
}

/* 重建索引：必须遍历存活对象表，不能复用旧表——清扫后旧表里还留着
   已释放对象的指针，照抄会把悬垂表项当成有效对象。 */
static void lx_gc_rebuild(void) {
    size_t n = 1024;
    while (n / 2 < lx_gc_live * 2 + 8) n *= 2;
    lx_gc_hdr **old = lx_gc_tab;
    lx_gc_tab = (lx_gc_hdr **)calloc(n, sizeof(lx_gc_hdr *));
    lx_gc_tab_cap = n;
    size_t mask = n - 1;
    for (size_t k = 0; k < lx_gc_objs_n; k += 1) {
        lx_gc_hdr *h = lx_gc_objs[k];
        size_t j = lx_gc_hash(LX_GC_PAYLOAD(h)) & mask;
        while (lx_gc_tab[j]) j = (j + 1) & mask;
        lx_gc_tab[j] = h;
    }
    free(old);
}

/* 排序起点索引：切片与字符串视图指向对象 *内部*（`v.data + k`、`s.data + lo`），
   按 payload 起点做精确哈希一定查不到。查不到时再二分找 "最后一个起点 <= w"，
   落在 [start, start+size) 内即认定指向该对象。宁多活一轮也不提前释放。 */
static int lx_gc_cmp_start(const void *a, const void *b) {
    const void *pa = LX_GC_PAYLOAD(*(lx_gc_hdr *const *)a);
    const void *pb = LX_GC_PAYLOAD(*(lx_gc_hdr *const *)b);
    if (pa == pb) return 0;
    return pa < pb ? -1 : 1;
}

static void lx_gc_build_starts(void) {
    if (lx_gc_objs_n > 1) qsort(lx_gc_objs, lx_gc_objs_n, sizeof(lx_gc_hdr *), lx_gc_cmp_start);
}

static lx_gc_hdr *lx_gc_find_containing(void *w) {
    size_t lo = 0;
    size_t hi = lx_gc_objs_n;
    while (lo < hi) {
        size_t mid = (lo + hi) / 2;
        if (LX_GC_PAYLOAD(lx_gc_objs[mid]) <= w) lo = mid + 1; else hi = mid;
    }
    if (lo == 0) return 0;
    lx_gc_hdr *h = lx_gc_objs[lo - 1];
    unsigned char *base = (unsigned char *)LX_GC_PAYLOAD(h);
    unsigned char *p = (unsigned char *)w;
    if (p >= base && p < base + LX_GC_BYTES(h)) return h;
    return 0;
}

static void lx_gc_mark_word(void *w) {
    if (!w) return;
    lx_gc_hdr *h = *lx_gc_slot(w);
    if (!h) h = lx_gc_find_containing(w);
    if (!h || LX_GC_MARKED(h)) return;
    LX_GC_SET_MARKED(h);
    if (lx_gc_wl_n == lx_gc_wl_cap) {
        lx_gc_wl_cap *= 2;
        lx_gc_wl = (lx_gc_hdr **)realloc(lx_gc_wl, lx_gc_wl_cap * sizeof(lx_gc_hdr *));
    }
    lx_gc_wl[lx_gc_wl_n++] = h;
}

static void lx_gc_scan(const void *base, size_t words) {
    const unsigned char *p = (const unsigned char *)base;
    size_t w = sizeof(void *);
    for (size_t i = 0; i + w <= words * w; i += w) {
        void *v;
        memcpy(&v, p + i, w);
        lx_gc_mark_word(v);
    }
}

/* M7：挂起任务的持久根（定义与 API 在任务运行时区，回收时扫描） */
static void **lx_gc_proots;
static size_t lx_gc_proots_n, lx_gc_proots_cap;
static pthread_mutex_t lx_gc_proots_mtx = PTHREAD_MUTEX_INITIALIZER;

static void lx_gc_mark_all(void) {
    /* 回收在 lx_gc_alloc_mtx 内进行：注册表此刻不会增删，各线程缓冲静止。
       每个线程各自的 keepbuf 与根栈都要扫——对象由哪个线程分配、根登记在
       哪个线程，与"它现在被谁引用"无关。 */
    for (lx_gc_tls *t = lx_gc_threads; t; t = t->next) {
        lx_gc_scan(t->keepbuf, t->keep_n);
        for (size_t i = 0; i < t->top; i += 1)
            lx_gc_scan(t->rb[i], t->rw[i]);
    }
    /* M7：挂起任务的持久根（定义与 API 在任务运行时区，这里只扫） */
    pthread_mutex_lock(&lx_gc_proots_mtx);
    if (lx_gc_proots_n) lx_gc_scan(lx_gc_proots, lx_gc_proots_n);
    pthread_mutex_unlock(&lx_gc_proots_mtx);
    while (lx_gc_wl_n) {
        lx_gc_hdr *h = lx_gc_wl[--lx_gc_wl_n];
        lx_gc_scan(LX_GC_PAYLOAD(h), LX_GC_BYTES(h) / sizeof(void *));
    }
}

/* 回收本体：必须在 lx_gc_alloc_mtx 内调用（多线程时）。mutator 路径
   （lx_gc_alloc）已持锁，直接走这里；外部触发（blocking_exit、exit 钩子）
   走下面带锁的 lx_gc_collect。 */
static void lx_gc_collect_locked(void) {
    lx_gc_runs += 1;
    for (size_t i = 0; i < lx_gc_objs_n; i += 1) LX_GC_CLR_MARKED(lx_gc_objs[i]);
    lx_gc_wl_n = 0;
    /* 标记之前重建起点索引：上一轮回收之后新分配的对象还没进索引，而视图指针
       要靠它解析；标记结束后不再查这份表，残留的已释放项无害。 */
    lx_gc_build_starts();
    lx_gc_mark_all();
    size_t alive = 0;
    size_t dead = 0;
    /* 数组就地压实：保序，所以压实之后起点索引仍然是排好序的 */
    for (size_t i = 0; i < lx_gc_objs_n; i += 1) {
        lx_gc_hdr *h = lx_gc_objs[i];
        if (LX_GC_MARKED(h)) { lx_gc_objs[alive] = h; alive += 1; } else {
            size_t bs = LX_GC_BYTES(h);
            int c;
            dead += bs + sizeof(lx_gc_hdr);
            if (LX_GC_REUSE && bs <= (size_t)LX_GC_CLASS_MAX) {
                /* 归还同级空闲链，不还给分配器 */
                c = (int)((bs - LX_GC_CLASS_MIN) / LX_GC_CLASS_STEP);
                *(lx_gc_hdr **)LX_GC_PAYLOAD(h) = lx_gc_free[c];
                lx_gc_free[c] = h;
            } else if (LX_GC_REUSE && (c = lx_gc_big_exact(bs)) >= 0) {
                /* 中对象档位：整块留着下次复用（档位大小就是这个块的尺寸） */
                *(lx_gc_hdr **)LX_GC_PAYLOAD(h) = lx_gc_free_big[c];
                lx_gc_free_big[c] = h;
            } else {
                free(h);
            }
        }
    }
    lx_gc_objs_n = alive;
    lx_gc_live = alive;
    lx_gc_committed -= dead;
    lx_gc_freed += dead;
    /* §19.2：下一轮的触发线抬到"当前已提交 + 按比例的增长量" */
    size_t grow = (lx_gc_committed * (size_t)LX_GC_GROWTH_PCT) / 100;
    if (grow < (size_t)LX_GC_MIN_GROWTH) grow = (size_t)LX_GC_MIN_GROWTH;
    lx_gc_threshold = lx_gc_committed + grow;
    lx_gc_rebuild();
}

/* 停世请求查询：必须经 park 锁读（写方在 park 锁内改 want_stop，
   用分配锁去读它 TSAN 会报竞争——两把锁之间没有 happens-before） */
static int lx_gc_stop_requested(void) {
    pthread_mutex_lock(&lx_gc_park_mtx);
    int w = lx_gc_want_stop;
    pthread_mutex_unlock(&lx_gc_park_mtx);
    return w;
}

/* 停世回收：请求全员停车 → 等计数到齐（parked + 安全阻塞的执行器等待者）
   → 扫描回收 → 放行。同一时刻只允许一个回收者；后来者直接返回，触发方
   （alloc 的重评估循环）下一轮再看情况。 */
static void lx_gc_collect_stw(void) {
    lx_gc_lock();
    int empty = !LX_GC_ON || lx_gc_live == 0;
    lx_gc_unlock();
    if (empty) return;
    pthread_mutex_lock(&lx_gc_park_mtx);
    if (lx_gc_collect_busy) {
        pthread_mutex_unlock(&lx_gc_park_mtx);
        return;
    }
    lx_gc_collect_busy = 1;
    lx_gc_want_stop = 1;
    pthread_mutex_unlock(&lx_gc_park_mtx);

    pthread_mutex_lock(&lx_gc_park_mtx);
    /* 回收者自己也可能是注册线程：它不停车，从等式里扣掉 */
    int others = lx_gc_nthreads - (lx_gc_tls_ready ? 1 : 0);
    while (lx_gc_parked + lx_gc_safe_blocked < others)
        pthread_cond_wait(&lx_gc_park_cv, &lx_gc_park_mtx);
    pthread_mutex_unlock(&lx_gc_park_mtx);

    /* 全员停稳后无人争用分配锁，但回收本体对共享状态的写入仍要持锁：
       之后其它线程在 alloc_mtx 下读这些计数（触发判断、空表快查）时，
       HB 必须经这把锁建立（TSAN 抓过裸写 live 与后续读的竞争）。 */
    lx_gc_lock();
    lx_gc_collect_locked();
    lx_gc_unlock();

    pthread_mutex_lock(&lx_gc_park_mtx);
    lx_gc_want_stop = 0;
    lx_gc_collect_busy = 0;
    pthread_cond_broadcast(&lx_gc_resume_cv);
    pthread_mutex_unlock(&lx_gc_park_mtx);
}

void lx_gc_collect(void) {
    lx_gc_tls_init();
    lx_gc_collect_stw();
}

/* 内存统计只走 stderr、只在 LX_GC_STATS 非空时输出：DESIGN §19.3 的决议是
   "只提供自动 GC"，不向语言层开放手动回收接口，但允许诊断工具。 */
static void lx_gc_report(void) {
    if (!getenv("LX_GC_STATS")) return;
    fprintf(stderr, "lx gc: runs=%zu live=%zu committed=%zu freed=%zu peak=%zu threshold=%zu reused=%zu pool=%zu blocked=%zu\n",
            lx_gc_runs, lx_gc_live_count(), lx_gc_committed, lx_gc_freed, lx_gc_peak, lx_gc_threshold, lx_gc_reused, lx_gc_pool_bytes, lx_gc_blocked);
}

/* 程序结束统一释放托管对象，让 ASan/valgrind 的输出只剩真正的越界与悬垂。 */
static void lx_gc_free_all(void) {
    lx_gc_lock();
    for (size_t i = 0; i < lx_gc_objs_n; i += 1) free(lx_gc_objs[i]);
    /* 空闲链上的块也要还回去，否则 ASan 只看到一堆假泄漏 */
    for (int c = 0; c < LX_GC_NCLASSES; c += 1) {
        lx_gc_hdr *f = lx_gc_free[c];
        while (f) { lx_gc_hdr *nx = *(lx_gc_hdr **)LX_GC_PAYLOAD(f); free(f); f = nx; }
        lx_gc_free[c] = 0;
    }
    for (size_t c = 0; c < LX_GC_NBIG; c += 1) {
        lx_gc_hdr *f = lx_gc_free_big[c];
        while (f) { lx_gc_hdr *nx = *(lx_gc_hdr **)LX_GC_PAYLOAD(f); free(f); f = nx; }
        lx_gc_free_big[c] = 0;
    }
    lx_gc_live = 0;
    lx_gc_committed = 0;
    lx_gc_objs_n = 0;
    lx_gc_unlock();
}

static size_t lx_gc_live_count(void) { return lx_gc_live; }

static size_t lx_gc_push(void *base, size_t words) {
    size_t top = lx_gc_t.top;
    if (!LX_GC_ON || words == 0) return top;
    lx_gc_tls_init();
    if (lx_gc_t.top == lx_gc_t.rcap) {
        lx_gc_t.rcap *= 2;
        lx_gc_t.rb = (void **)realloc(lx_gc_t.rb, lx_gc_t.rcap * sizeof(void *));
        lx_gc_t.rw = (size_t *)realloc(lx_gc_t.rw, lx_gc_t.rcap * sizeof(size_t));
    }
    lx_gc_t.rb[lx_gc_t.top] = base;
    lx_gc_t.rw[lx_gc_t.top] = words;
    lx_gc_t.top += 1;
    /* 同 keep：根区间登记完成之后才允许停车 */
    lx_gc_safepoint();
    return lx_gc_t.top;
}

static void lx_gc_pop_to(size_t top) {
    if (top < lx_gc_t.top) lx_gc_t.top = top;
    lx_gc_safepoint();
}

/* §24.8 阻塞点：外部 I/O、FFI、锁等待期间不触发回收。允许嵌套，退到最外层时
   补一次——阻塞期间攒下的垃圾在这里一次性收掉。单线程非移动 GC 不需要"等这个
   线程停下来"，所以语义收敛成"这段时间别收"：阻塞期间分配的块只进了 keepbuf，
   而调用方手里的外部指针还没登记成根，这时候回收就是误杀。 */
void lx_gc_blocking_enter(void) { lx_gc_t.blocking += 1; }

void lx_gc_blocking_exit(void) {
    if (lx_gc_t.blocking == 0) return;
    lx_gc_lock();
    lx_gc_t.blocking -= 1;
    int trigger = lx_gc_t.blocking == 0 && LX_GC_ON
        && lx_gc_committed >= lx_gc_threshold;
    lx_gc_unlock();
    /* 回收必须放掉分配锁再停世：其它线程在 alloc_mtx 上排队停不了车 */
    if (trigger) lx_gc_collect_stw();
}

/* 分配收尾：登记对象表、清零 payload、挂进哈希。新建块和复用块走同一条路，
   省得两处写歪——复用块上一轮留下的还是老数据，必须重刷。 */
static void *lx_gc_finish(lx_gc_hdr *h) {
    if (!lx_gc_obj_reserve()) {
        fprintf(stderr, "panic: out of memory\n");
        exit(1);
    }
    size_t size = LX_GC_BYTES(h);
    void *p = LX_GC_PAYLOAD(h);
    memset(p, 0, size);
    lx_gc_objs[lx_gc_objs_n++] = h;
    lx_gc_live += 1;
    if (!LX_GC_ON) return p;
    lx_gc_committed += size + sizeof(lx_gc_hdr);
    if (lx_gc_committed > lx_gc_peak) lx_gc_peak = lx_gc_committed;
    size_t need = (lx_gc_live + 1) * 10;
    if (need > lx_gc_tab_cap * 7) lx_gc_rebuild();
    *lx_gc_slot(p) = h;
    return p;
}

static void *lx_gc_alloc(size_t size) {
    lx_gc_tls_init();
    /* 一律向上取到 16 的倍数：标记位借用最低位，尺寸必须保证低位为空
       （lx_gc_new(17) 这类奇数字节数请求不取整就会串位）；16 也是
       DESIGN §24.7 给 v0 定的对齐/最小等级。 */
    size = (size + 15) & ~(size_t)15;
    /* 0 字节请求也至少要一个最小档：贴档计算 (size - LX_GC_CLASS_MIN) 是
       无符号减法，size 为 0 时会下溢成一个天文数字，转 int 后成负数，
       lx_gc_free[cls] 直接越界读（ASan 报 global-buffer-overflow）。
       生成端不该发 0，但运行时这一层也要兜住。 */
    if (size < (size_t)LX_GC_CLASS_MIN) size = (size_t)LX_GC_CLASS_MIN;
    /* 中对象先贴档位再算占用：贴档会让实际字节数变大，触发判断必须按贴完的算 */
    int big = -1;
    if (size > (size_t)LX_GC_CLASS_MAX && size <= LX_GC_BIG_MAX) {
        size_t want = 0;
        big = lx_gc_big_class(size, &want);
        if (big >= 0) size = want;
    }
    size_t total = sizeof(lx_gc_hdr) + size;
    int counted = 0;
    int collected = 0;   /* 触发回收每次分配最多一轮，防止无垃圾时空转 */
    int oom_retry = 0;   /* malloc 失败回收重试一次，再失败就终止 */
    lx_gc_hdr *h = NULL;
    for (;;) {
        /* 入口安全点：停世请求在途时先停，别把共享堆状态改到一半 */
        lx_gc_safepoint();
        /* 以下全部触碰共享堆状态（计数器、对象表、空闲链、哈希索引），
           多线程时持 alloc 锁；本线程阻塞中则不触发回收（此时调用方——
           外部 I/O / FFI——的指针还没登记成根）。 */
        lx_gc_lock();
        while (lx_gc_stop_requested()) {
            /* 拿到锁之后停世请求才来：先去停车，回来重新评估 */
            lx_gc_unlock();
            lx_gc_safepoint();
            lx_gc_lock();
        }
        if (LX_GC_ON && lx_gc_t.blocking && !counted) { lx_gc_blocked += 1; counted = 1; }
        /* 回收必须在把新对象挂上链表之前发生：此刻调用方还没登记它的根
           （DESIGN §15.3），若先挂再回收，新对象会被自己的触发回收抹掉。
           触发比较已提交字节 + 本次需求，而不是累计分配量（§24.7）；
           堆上限同理（§24.7）。回收期间必须放掉分配锁——其它线程在
           alloc_mtx 上排队是停不了车的，攥着锁等停车计数会死锁。 */
        if (LX_GC_ON && !lx_gc_t.blocking && !collected
            && (lx_gc_committed + total >= lx_gc_threshold
                || (lx_gc_max_heap && lx_gc_committed + total > lx_gc_max_heap))) {
            collected = 1;
            lx_gc_unlock();
            lx_gc_collect_stw();
            continue;
        }
        /* §24.7 堆上限：回收完仍装不下才终止 */
        if (LX_GC_ON && !lx_gc_t.blocking && lx_gc_max_heap
            && lx_gc_committed + total > lx_gc_max_heap) {
            fprintf(stderr, "panic: out of memory (heap cap %zu)\n", lx_gc_max_heap);
            exit(1);
        }
        /* §19.1 末句：大对象单独照顾——一块就吃掉阈值一半以上时，回收完还不够
           留余量，会连着几轮空转，这里抬一次阈值让它过。 */
        if (LX_GC_ON && total * 2 >= lx_gc_threshold) {
            size_t need = lx_gc_committed + total * 2;
            if (need > lx_gc_threshold) lx_gc_threshold = need;
        }
        /* §20.2：同级有空闲块就复用，不再问分配器要内存，已提交字节也不变 */
        if (LX_GC_REUSE && size <= (size_t)LX_GC_CLASS_MAX) {
            int cls = (int)((size - LX_GC_CLASS_MIN) / LX_GC_CLASS_STEP);
            lx_gc_hdr *f = lx_gc_free[cls];
            if (f) {
                lx_gc_free[cls] = *(lx_gc_hdr **)LX_GC_PAYLOAD(f);
                f->size = size;
                lx_gc_reused += 1;
                void *r = lx_gc_finish(f);
                lx_gc_unlock();
                /* 注意：alloc 不设出口安全点——分配与紧随其后的 keep 之间
                   是"对象已进共享表、还没进任何根集合"的空窗，在此停车
                   回收方会把新对象当垃圾收掉。停车点统一收敛到 keep/push/
                   scope 的出口（TSAN 手跑抓出的 UAF）。 */
                return r;
            }
        } else if (LX_GC_REUSE && big >= 0 && lx_gc_free_big[big]) {
            lx_gc_hdr *f = lx_gc_free_big[big];
            lx_gc_free_big[big] = *(lx_gc_hdr **)LX_GC_PAYLOAD(f);
            f->size = size;
            lx_gc_reused += 1;
            void *r = lx_gc_finish(f);
            lx_gc_unlock();
            return r;
        }
        h = (lx_gc_hdr *)malloc(total);
        if (!h && LX_GC_ON && !lx_gc_t.blocking && !oom_retry) {
            oom_retry = 1;
            lx_gc_unlock();
            lx_gc_collect_stw();
            continue;
        }
        break;
    }
    if (!h) { fprintf(stderr, "panic: out of memory\n"); exit(1); }
    h->size = size;
    lx_gc_pool_bytes += total;
    void *r = lx_gc_finish(h);
    lx_gc_unlock();
    return r;
}

/* 分配即兜根：对象还没落进任何已登记的栈槽之前，靠 keepbuf 撑到本作用域结束。
   缓冲的分配点全部走这里，否则中途一次回收就能把刚分配的块收走。 */
static void *lx_gc_new(size_t n) {
    void *p = lx_gc_alloc(n);
    lx_gc_keep(p);
    return p;
}

/* —— 执行器运行时（§17.1：1:1 绑定 + work stealing）——
   v0 形态：N 个 OS 工作线程（默认核数，LX_THREADS 覆盖），每线程一条本地
   双端队列（mutex 保护），全局一条注入队列。取活顺序：本地队头（LIFO，
   缓存友好）→ 注入队列 → 从别的线程的本地队列队尾窃取（FIFO，最老的任务
   先离开创建线程）。任务值（闭包环境 + 结果槽）在线程间搬移——share 检查
   （§17.2）是编译期的事，运行时只管搬。
   决定 B（v0 偏差，文档已标注）：句柄等待是同步阻塞（condvar），不是
   挂起恢复。工作线程内 Panic 记进任务 outcome，不杀线程：任务体外装一层
   unwind 帧，longjmp 落进来后复位 __thread 的 panicking 状态继续跑下一个
   任务（Panic 载荷复制进独立缓冲，不等 GC）。
   现在还没有 spawn 语法（M3/M4 接线），本运行时先落地并用手写 harness
   验证（TSAN）。lx_rt_* 保持外部可见，方便 harness 直接驱动。 */
typedef struct lx_rt_task lx_rt_task;
struct lx_rt_task {
    void (*fn)(void *env, lx_rt_task *self);   /* 生成的任务体包装 */
    void *env;                                 /* 闭包环境（§17.2 已 share） */
    void *result;                              /* 任务结果（任务体写入） */
    int done;
    int panicked;
    int managed;                               /* 任务体自带完成通知与回收：
                                                  lx_rt_run 不再标 done，跑完即 free */
    lx_str panic_msg;                          /* 独立缓冲，task_free 时释放 */
    pthread_mutex_t mtx;
    pthread_cond_t cv;
    struct lx_rt_task *next;                   /* 队列链 */
};

typedef struct lx_rt_deque {
    lx_rt_task *head, *tail;
    pthread_mutex_t mtx;
} lx_rt_deque;

static lx_rt_deque *lx_rt_qs;                  /* 每工作线程一条本地队列 */
static lx_rt_task *lx_rt_inject_head, *lx_rt_inject_tail;
static pthread_mutex_t lx_rt_inject_mtx = PTHREAD_MUTEX_INITIALIZER;
static pthread_cond_t lx_rt_idle_cv = PTHREAD_COND_INITIALIZER;  /* 配合 inject_mtx：有活或收工 */
static int lx_rt_stopping;
static int lx_rt_registered;
static pthread_t *lx_rt_tids;
static int lx_rt_nworkers;
static int lx_rt_started;

static __thread lx_rt_deque *lx_rt_local;      /* NULL = 非工作线程 */

static void lx_rt_task_free(lx_rt_task *t);
static lx_rt_task *lx_rt_submit_ex(void (*fn)(void *, lx_rt_task *), void *env, int managed);

static void lx_rt_deque_push(lx_rt_deque *q, lx_rt_task *t) {
    t->next = NULL;
    pthread_mutex_lock(&q->mtx);
    if (q->tail) q->tail->next = t; else q->head = t;
    q->tail = t;
    pthread_mutex_unlock(&q->mtx);
}

static lx_rt_task *lx_rt_deque_pop(lx_rt_deque *q) {
    pthread_mutex_lock(&q->mtx);
    lx_rt_task *t = q->head;
    if (t) {
        q->head = t->next;
        if (!q->head) q->tail = NULL;
    }
    pthread_mutex_unlock(&q->mtx);
    return t;
}

/* 从别的线程的本地队列队尾窃取（单链表，队尾即末结点） */
static lx_rt_task *lx_rt_steal(void) {
    for (int k = 0; k < lx_rt_nworkers; k += 1) {
        lx_rt_deque *q = &lx_rt_qs[k];
        if (q == lx_rt_local) continue;
        pthread_mutex_lock(&q->mtx);
        lx_rt_task *p = q->head;
        if (p) {
            lx_rt_task *prev = NULL;
            while (p->next) { prev = p; p = p->next; }
            if (prev) { prev->next = NULL; q->tail = prev; }
            else { q->head = NULL; q->tail = NULL; }
        }
        pthread_mutex_unlock(&q->mtx);
        if (p) return p;
    }
    return NULL;
}

static void lx_rt_inject(lx_rt_task *t) {
    t->next = NULL;
    pthread_mutex_lock(&lx_rt_inject_mtx);
    if (lx_rt_inject_tail) lx_rt_inject_tail->next = t; else lx_rt_inject_head = t;
    lx_rt_inject_tail = t;
    pthread_cond_broadcast(&lx_rt_idle_cv);
    pthread_mutex_unlock(&lx_rt_inject_mtx);
}

static lx_rt_task *lx_rt_inject_pop(void) {
    pthread_mutex_lock(&lx_rt_inject_mtx);
    lx_rt_task *t = lx_rt_inject_head;
    if (t) {
        lx_rt_inject_head = t->next;
        if (!lx_rt_inject_head) lx_rt_inject_tail = NULL;
    }
    pthread_mutex_unlock(&lx_rt_inject_mtx);
    return t;
}

/* §17.5：当前线程是否属于阻塞池——观测内建 on_blocking_pool() 读它，
   用来验证「阻塞任务始终待在阻塞池」（挂起恢复也不例外）。 */
static __thread int lx_rt_in_blocking_worker;
static int lx_on_blocking_pool(void) { return lx_rt_in_blocking_worker; }

static void lx_rt_run(lx_rt_task *t) {
    lx_unwind_frame uf;
    uf.prev = lx_unwind_top;
    lx_unwind_top = &uf;
    if (lx_setjmp(uf.jb) == 0) {
        t->fn(t->env, t);
        /* managed 任务（spawn 的任务体）：完成通知与结果回传由任务体自己
           做（句柄 cv + 组计数），这里跑完直接回收，不留 rt 结构泄漏 */
        if (t->managed) {
            lx_unwind_top = uf.prev;
            lx_rt_task_free(t);
            return;
        }
    } else {
        /* 任务体 Panic：记进 outcome，复位本线程的 panicking 状态，
           不杀线程——下一个任务照常跑（§17.1）。载荷复制进独立缓冲。 */
        /* 任务体 Panic：记进 outcome，复位本线程的 panicking 状态，
           不杀线程——下一个任务照常跑（§17.1）。
           §5.4：载荷直接借用 `lx_panic_msg`（`lx_panic_raise` 已把它挂到
           GC 根），不做堆拷贝——否则任务结构释放会把消息缓冲发掉，
           而等待方还要拿它渲染。 */
        t->panicked = 1;
        t->panic_msg = lx_panic_msg;
        lx_panicking = 0;
    }
    lx_unwind_top = uf.prev;
    pthread_mutex_lock(&t->mtx);
    t->done = 1;
    pthread_cond_broadcast(&t->cv);
    pthread_mutex_unlock(&t->mtx);
}

static void *lx_rt_worker_main(void *arg) {
    int idx = (int)(size_t)arg;
    lx_gc_tls_init();
    lx_rt_local = &lx_rt_qs[idx];
    /* 注册完成通知 lx_rt_start：主线程此后提交的任务才保证被看见，
       GC 的多线程开关也在这之后才翻转。 */
    pthread_mutex_lock(&lx_rt_inject_mtx);
    lx_rt_registered += 1;
    pthread_cond_broadcast(&lx_rt_idle_cv);
    pthread_mutex_unlock(&lx_rt_inject_mtx);
    for (;;) {
        lx_rt_task *t = lx_rt_deque_pop(lx_rt_local);
        if (!t) t = lx_rt_inject_pop();
        if (!t) t = lx_rt_steal();
        if (t) { lx_rt_run(t); continue; }
        pthread_mutex_lock(&lx_rt_inject_mtx);
        if (lx_rt_stopping) { pthread_mutex_unlock(&lx_rt_inject_mtx); break; }
        /* 空闲等待 = 安全阻塞：回收者可直接扫本线程（GC 状态静止） */
        lx_gc_mark_waiter();
        pthread_cond_wait(&lx_rt_idle_cv, &lx_rt_inject_mtx);
        pthread_mutex_unlock(&lx_rt_inject_mtx);
        /* 同 lx_rt_wait：醒来先响应停世，再去找活 */
        lx_gc_unmark_waiter();
    }
    lx_gc_thread_exit();
    return NULL;
}

int lx_rt_start(int n) {
    if (lx_rt_started) return lx_rt_nworkers;
    /* 决定 C：默认核数，环境变量 LX_THREADS 覆盖（§17.1：线程数启动时定，
       不提供超订参数；要更多并发用 spawn_thread / spawn_blocking 扩池） */
    if (n <= 0) {
        const char *env = getenv("LX_THREADS");
        if (env) { long v = atol(env); if (v > 0) n = (int)v; }
        if (n <= 0) {
#ifdef _WIN32
            SYSTEM_INFO si;
            GetSystemInfo(&si);
            long c = (long)si.dwNumberOfProcessors;
#else
            long c = sysconf(_SC_NPROCESSORS_ONLN);
#endif
            n = c > 0 ? (int)c : 1;
        }
    }
    lx_rt_qs = (lx_rt_deque *)calloc((size_t)n, sizeof(lx_rt_deque));
    lx_rt_tids = (pthread_t *)calloc((size_t)n, sizeof(pthread_t));
    if (!lx_rt_qs || !lx_rt_tids) { fprintf(stderr, "panic: out of memory\n"); exit(1); }
    for (int i = 0; i < n; i += 1) pthread_mutex_init(&lx_rt_qs[i].mtx, NULL);
    lx_rt_nworkers = n;
    lx_rt_started = 1;
    for (int i = 0; i < n; i += 1)
        pthread_create(&lx_rt_tids[i], NULL, lx_rt_worker_main, (void *)(size_t)i);
    pthread_mutex_lock(&lx_rt_inject_mtx);
    while (lx_rt_registered < n) pthread_cond_wait(&lx_rt_idle_cv, &lx_rt_inject_mtx);
    pthread_mutex_unlock(&lx_rt_inject_mtx);
    return n;
}

lx_rt_task *lx_rt_submit(void (*fn)(void *, lx_rt_task *), void *env) {
    return lx_rt_submit_ex(fn, env, 0);
}

/* managed = 任务体自带完成通知（spawn 路径）：lx_rt_run 跑完即回收 */
lx_rt_task *lx_rt_submit_ex(void (*fn)(void *, lx_rt_task *), void *env, int managed) {
    lx_rt_task *t = (lx_rt_task *)calloc(1, sizeof(lx_rt_task));
    if (!t) { fprintf(stderr, "panic: out of memory\n"); exit(1); }
    t->fn = fn;
    t->env = env;
    t->managed = managed;
    pthread_mutex_init(&t->mtx, NULL);
    pthread_cond_init(&t->cv, NULL);
    if (lx_rt_local) {
        lx_rt_deque_push(lx_rt_local, t);
        /* §17.1：本地入队也要唤醒一个空闲 worker——提交者可能就是自己
           （spawn 之后立刻 lx_task_wait 阻塞），任务留在自己的 deque 里
           没人偷就再也醒不来：空闲线程只在 inject 入队时被 broadcast。 */
        pthread_mutex_lock(&lx_rt_inject_mtx);
        pthread_cond_signal(&lx_rt_idle_cv);
        pthread_mutex_unlock(&lx_rt_inject_mtx);
    } else lx_rt_inject(t);
    return t;
}

/* 决定 B：句柄等待 = 同步阻塞（condvar），v0 偏差已文档化。
   等待期间登记为安全阻塞：回收者可直接扫本线程（GC 状态静止）。 */
void *lx_rt_wait(lx_rt_task *t) {
    lx_gc_mark_waiter();
    pthread_mutex_lock(&t->mtx);
    while (!t->done) pthread_cond_wait(&t->cv, &t->mtx);
    pthread_mutex_unlock(&t->mtx);
    /* 醒来时可能正逢回收：先按安全点协议响应，再碰结果 */
    lx_gc_unmark_waiter();
    return t->result;
}

void lx_rt_task_free(lx_rt_task *t) {
    if (!t) return;
    /* ② §5.4：panic_msg 是借用的 `lx_panic_msg`（GC 根持有），这里不释放 */
    pthread_mutex_destroy(&t->mtx);
    pthread_cond_destroy(&t->cv);
    free(t);
}

/* §17.5 阻塞池：与工作池分离的线程集合，容量独立配置（默认 2×核数，
   LX_BLOCKING 覆盖）。排队不占用工作线程，work stealing 不会把阻塞任务
   搬进工作池。懒启动：第一次提交阻塞任务时才拉起线程。 */
static lx_rt_task *lx_rt_bq_head, *lx_rt_bq_tail;
static pthread_mutex_t lx_rt_bq_mtx = PTHREAD_MUTEX_INITIALIZER;
static pthread_cond_t lx_rt_bq_cv = PTHREAD_COND_INITIALIZER;
static int lx_rt_bstopping;
static pthread_t *lx_rt_btids;
static int lx_rt_bn;
static int lx_rt_bstarted;
/* 懒启动只有一个赢家：worker 里并发提交第一个阻塞任务时，无锁的
   `if (bstarted) return;` 会让两个线程都看到 0，各自建一套线程——
   后建的那套把 `lx_rt_btids` 覆盖掉，既泄漏线程又在 shutdown 时 join 不到。
   用独立互斥锁而不是 pthread_once：shutdown 之后要能重新建池。 */
static pthread_mutex_t lx_rt_bstart_mtx = PTHREAD_MUTEX_INITIALIZER;

static void *lx_rt_blocking_main(void *arg) {
    (void)arg;
    lx_gc_tls_init();
    lx_rt_in_blocking_worker = 1;
    for (;;) {
        pthread_mutex_lock(&lx_rt_bq_mtx);
        lx_rt_task *t = lx_rt_bq_head;
        if (t) {
            lx_rt_bq_head = t->next;
            if (!lx_rt_bq_head) lx_rt_bq_tail = NULL;
        } else if (lx_rt_bstopping) {
            pthread_mutex_unlock(&lx_rt_bq_mtx);
            break;
        } else {
            /* 空闲等待 = 安全阻塞（回收者可直接扫本线程） */
            lx_gc_mark_waiter();
            pthread_cond_wait(&lx_rt_bq_cv, &lx_rt_bq_mtx);
            lx_gc_unmark_waiter();
            pthread_mutex_unlock(&lx_rt_bq_mtx);
            continue;
        }
        pthread_mutex_unlock(&lx_rt_bq_mtx);
        lx_rt_run(t);
    }
    lx_gc_thread_exit();
    return NULL;
}

static void lx_rt_blocking_kickoff(void) {
    pthread_mutex_lock(&lx_rt_bstart_mtx);
    if (lx_rt_bstarted) {
        pthread_mutex_unlock(&lx_rt_bstart_mtx);
        return;
    }
    int n = 0;
    const char *env = getenv("LX_BLOCKING");
    if (env) { long v = atol(env); if (v > 0) n = (int)v; }
    if (n <= 0) {
#ifdef _WIN32
        SYSTEM_INFO si;
        GetSystemInfo(&si);
        long c = (long)si.dwNumberOfProcessors;
#else
        long c = sysconf(_SC_NPROCESSORS_ONLN);
#endif
        n = (c > 0 ? (int)c : 1) * 2;
    }
    lx_rt_btids = (pthread_t *)calloc((size_t)n, sizeof(pthread_t));
    if (!lx_rt_btids) { fprintf(stderr, "panic: out of memory\n"); exit(1); }
    lx_rt_bn = n;
    lx_rt_bstarted = 1;
    for (int i = 0; i < n; i += 1)
        pthread_create(&lx_rt_btids[i], NULL, lx_rt_blocking_main, NULL);
    pthread_mutex_unlock(&lx_rt_bstart_mtx);
}

static void lx_rt_submit_blocking(void (*fn)(void *, lx_rt_task *), void *env, int managed) {
    lx_rt_blocking_kickoff();
    lx_rt_task *t = (lx_rt_task *)calloc(1, sizeof(lx_rt_task));
    if (!t) { fprintf(stderr, "panic: out of memory\n"); exit(1); }
    t->fn = fn;
    t->env = env;
    t->managed = managed;
    pthread_mutex_init(&t->mtx, NULL);
    pthread_cond_init(&t->cv, NULL);
    pthread_mutex_lock(&lx_rt_bq_mtx);
    t->next = NULL;
    if (lx_rt_bq_tail) lx_rt_bq_tail->next = t; else lx_rt_bq_head = t;
    lx_rt_bq_tail = t;
    /* 每次提交只可能被一个 worker 取走，唤醒一个就够：worker 是在持
       bq_mtx 的情况下走到 cond_wait 的，不存在「已发 signal 但还没进等」
       的丢失窗口。broadcast 会让 2×核数个线程同时惊群抢同一把锁。 */
    pthread_cond_signal(&lx_rt_bq_cv);
    pthread_mutex_unlock(&lx_rt_bq_mtx);
}

/* 收工：先标记 shutdown 唤醒空闲线程，join 之后把注入队列里还没被取走的
   任务在主线程跑完（worker 只在队列空 + shutdown 时退出，正常不会剩；
   这是防御性兜底）。调用契约：shutdown 前所有句柄都已 wait。 */
void lx_rt_shutdown(void) {
    if (!lx_rt_started) return;
    pthread_mutex_lock(&lx_rt_inject_mtx);
    lx_rt_stopping = 1;
    pthread_cond_broadcast(&lx_rt_idle_cv);
    pthread_mutex_unlock(&lx_rt_inject_mtx);
    for (int i = 0; i < lx_rt_nworkers; i += 1) pthread_join(lx_rt_tids[i], NULL);
    lx_rt_task *t;
    while ((t = lx_rt_inject_pop())) lx_rt_run(t);
    /* 停阻塞池（§17.5）：契约是 shutdown 前所有句柄都已 wait，剩余任务
       只可能是防御性兜底——排队未启动的在主线程跑完 */
    pthread_mutex_lock(&lx_rt_bq_mtx);
    lx_rt_bstopping = 1;
    pthread_cond_broadcast(&lx_rt_bq_cv);
    pthread_mutex_unlock(&lx_rt_bq_mtx);
    for (int i = 0; i < lx_rt_bn; i += 1) pthread_join(lx_rt_btids[i], NULL);
    while ((t = lx_rt_bq_head)) {
        lx_rt_bq_head = t->next;
        if (!lx_rt_bq_head) lx_rt_bq_tail = NULL;
        lx_rt_run(t);
    }
    free(lx_rt_btids);
    lx_rt_btids = NULL;
    lx_rt_bn = 0;
    pthread_mutex_lock(&lx_rt_bstart_mtx);
    lx_rt_bstarted = 0;
    pthread_mutex_unlock(&lx_rt_bstart_mtx);
    lx_rt_bstopping = 0;
    for (int i = 0; i < lx_rt_nworkers; i += 1) pthread_mutex_destroy(&lx_rt_qs[i].mtx);
    free(lx_rt_qs);
    free(lx_rt_tids);
    lx_rt_qs = NULL;
    lx_rt_tids = NULL;
    lx_rt_nworkers = 0;
    lx_rt_started = 0;
    lx_rt_stopping = 0;
}


typedef struct lx_future {
    int (*fn)(void *env, void *ret, void *waker);
    void *env;
    /* §16.7：future 级取消（v0 只由组合子内部与 sleep 使用，没有语言级
       `cancel(future)` 入口）。置位后不再注册新计时器；再次 poll 立即
       Ready，产出与「已到期 / 已产出」一致——幂等，可重复 poll。 */
    int cancelled;
    /* 取消钩子：解除本 future 持有的计时器注册，并向下递归到内层 future。
       NULL = 无事可做（yield_now / 状态机 future 无计时器）。 */
    void (*cancel)(void *env);
} lx_future;

/* 幂等：只置位一次，钩子只跑一次。 */
static void lx_future_cancel(lx_future *f) {
    if (!f || f->cancelled) return;
    f->cancelled = 1;
    if (f->cancel) f->cancel(f->env);
}

/* M7：waker 唤醒 = 把挂起的任务重新提交执行器注入队列（任何工作线程都可
   取走——挂起态搬移就是重新入队，搬移的是任务指针，状态机值在 GC 堆上
   不动）。waker 即任务句柄指针；实现在任务运行时区。 */
static void lx_waker_wake(void *w);
int lx_check_cancelled(void);

/* M7：持久根 API——挂起期间任务体状态机不再被任何线程栈引用，登记进
   全局根表保活（变量定义在 GC 区、mark_all 扫描），恢复完成后移除。 */
static void lx_gc_root_add(void *p) {
    pthread_mutex_lock(&lx_gc_proots_mtx);
    if (lx_gc_proots_n == lx_gc_proots_cap) {
        lx_gc_proots_cap = lx_gc_proots_cap * 2 + 16;
        lx_gc_proots = (void **)realloc(lx_gc_proots, lx_gc_proots_cap * sizeof(void *));
    }
    lx_gc_proots[lx_gc_proots_n++] = p;
    pthread_mutex_unlock(&lx_gc_proots_mtx);
}
static void lx_gc_root_remove(void *p) {
    pthread_mutex_lock(&lx_gc_proots_mtx);
    for (size_t i = 0; i < lx_gc_proots_n; i += 1) {
        if (lx_gc_proots[i] == p) {
            lx_gc_proots[i] = lx_gc_proots[lx_gc_proots_n - 1];
            lx_gc_proots_n -= 1;
            break;
        }
    }
    pthread_mutex_unlock(&lx_gc_proots_mtx);
}


static void lx_panic_note(lx_cleanup_report *r) {
    if (!r->has_panic) {
        r->has_panic = 1;
        r->panic_msg = lx_panic_msg;
    }
}


typedef struct lx_thread_handle {
    pthread_t tid;
    int started, done, joined, has_panic;
    pthread_mutex_t mtx;
    pthread_cond_t cv;
    lx_closure task;
    lx_str panic_msg;
    lx_cleanup_report cleanup;   /* §10.4：本保护边界的清理报告 */
} lx_thread_handle;

static void *lx_thread_ret(lx_thread_handle *h) {
    return (void *)((char *)h + sizeof(lx_thread_handle));
}

static lx_thread_handle *lx_thread_spawn(lx_closure *task, size_t ret_size, void *(*body)(void *)) {
    lx_thread_handle *h = (lx_thread_handle *)lx_gc_new(sizeof(lx_thread_handle) + ret_size);
    memset(h, 0, sizeof(*h));
    h->task = *task;
    pthread_mutex_init(&h->mtx, NULL);
    pthread_cond_init(&h->cv, NULL);
    /* 规范：线程创建失败返回 Err。v0 还没有 Result 化的 spawn 入口，
       偏差：在创建线程上 panic（走正常的展开清理）。 */
    if (pthread_create(&h->tid, NULL, body, h) != 0) {
        lx_str msg = { "cannot create OS thread", (int64_t)strlen("cannot create OS thread") };
        lx_panic_raise(msg);
    }
    h->started = 1;
    return h;
}

/* 决定 B：句柄等待 = 同步阻塞（condvar）；等待期间登记为安全阻塞 */
void *lx_thread_wait(lx_thread_handle *h) {
    lx_gc_mark_waiter();
    pthread_mutex_lock(&h->mtx);
    while (!h->done) pthread_cond_wait(&h->cv, &h->mtx);
    h->joined = 1;
    pthread_mutex_unlock(&h->mtx);
    lx_gc_unmark_waiter();
    pthread_join(h->tid, NULL);
    if (h->has_panic) {
        /* 任务体的 panic 传播到等待方（§5 的展开语义照常走） */
        lx_panicking = 0;
        lx_panic_raise(h->panic_msg);
    }
    return lx_thread_ret(h);
}

/* 块退出时对未等待的句柄采取「等待」而非取消——OS 线程不可强杀（§17.4）。
   已 join 过的句柄（joined=1）直接返回。 */
void lx_thread_ensure_join(lx_thread_handle *h) {
    if (h && h->started && !h->joined) lx_thread_wait(h);
}


typedef struct lx_task_group lx_task_group;
struct lx_task_group {
    pthread_mutex_t mtx;
    pthread_cond_t cv;      /* drain 等待：pending 归零时唤醒 */
    int pending;            /* 未完成的 spawn 任务数 */
    int refs;               /* 存活引用：块自身 + 未释放的句柄 */
    int cancelled;          /* 组级取消标志（§17.7 沿组边界向下传播） */
    struct lx_task_handle *kids;   /* 块内未释放的句柄链：组级取消逐个置位并唤醒 */
    lx_task_group *parent;         /* 外层组：嵌套 task_group 的取消沿链向下传播 */
    struct lx_task_group *first_child; /* 本组内直接创建的子组（嵌套 task_group） */
    struct lx_task_group *sibling;     /* 父组 first_child 链上的下一个子组 */
    lx_cleanup_report cleanup;   /* §10.4：本保护边界的清理报告（子任务向上归并） */
};

/* M10（§16.3）：句柄 await 的等待方链——挂起等待用 waker 重新入队，不占
   线程；节点是 malloc 的纯 C 小结构，不进出 GC 堆。 */
typedef struct lx_hwait { void *waker; struct lx_hwait *next; } lx_hwait;

typedef struct lx_task_handle lx_task_handle;
struct lx_task_handle {
    lx_task_group *group;
    int done, joined, has_panic, cancelled;
    /* M7 真挂起：任务体状态机 poll 返回 Pending 时任务让出 worker。
       suspended=1 表示挂在 waker 上（不在任何队列）；queued=1 表示已重新
       入队（防止重复 wake 双份入队）；wake_pending 表示 poll 内已发生唤醒
       （yield_now），包装循环在让出前检查它、直接重入队自己。 */
    int suspended, queued, wake_pending;
    /* M8：计时器手上的 waker 引用数；released 表示句柄已走完释放路径、只等计时器归还。 */
    int timer_refs, released;
    /* §17.5：阻塞池任务归属。挂起唤醒后的续跑要回到阻塞池，不能落进
       工作池，否则阻塞代码占用 async worker，池隔离失效。 */
    int blocking;
    void *body_fn;          /* 任务体包装：waker 重新提交时用 */
    void *tsm_env;          /* 任务体状态机 env（挂起期间登记持久根） */
    pthread_mutex_t mtx;
    pthread_cond_t cv;
    lx_closure task;        /* 任务闭包；由句柄保持 GC 可达 */
    lx_str panic_msg;
    lx_hwait *waiters;      /* M10：句柄 await 的挂起等待方链 */
    lx_cleanup_report cleanup;   /* §10.4：TaskOutcome 的清理报告 */
    struct lx_task_handle *kprev, *knext;   /* 组的 kids 链（纯 C 链表，不进 GC 堆） */
};

/* check_cancelled() 的 TLS 上下文：任务体内指向当前任务句柄，
   task_group 块体内指向当前组；两者都不在时恒为 false */
static __thread lx_task_handle *lx_task_cur;
static __thread lx_task_group *lx_task_group_cur;

static void *lx_task_ret(lx_task_handle *h) {
    return (void *)((char *)h + sizeof(lx_task_handle));
}

/* §17.5：挂起态恢复要回到任务自己的池。阻塞池任务的 waker 重新入队若走
   lx_rt_submit_ex，任务就被搬到工作池上续跑——阻塞代码占了 async worker，
   「排队不占用工作线程」的隔离在恢复路径上被悄悄破掉。 */
static void lx_task_resubmit(lx_task_handle *h) {
    if (h->blocking) (void)lx_rt_submit_blocking((void (*)(void *, lx_rt_task *))h->body_fn, h, 1);
    else (void)lx_rt_submit_ex((void (*)(void *, lx_rt_task *))h->body_fn, h, 1);
}

static lx_task_group *lx_task_group_new(void) {
    lx_task_group *g = (lx_task_group *)calloc(1, sizeof(lx_task_group));
    if (!g) { fprintf(stderr, "panic: out of memory\n"); exit(1); }
    pthread_mutex_init(&g->mtx, NULL);
    pthread_cond_init(&g->cv, NULL);
    g->refs = 1;
    return g;
}

static void lx_task_group_free(lx_task_group *g) {
    pthread_mutex_destroy(&g->mtx);
    pthread_cond_destroy(&g->cv);
    free(g);
}

/* §16.6 / §17.7：进入块的 TLS 上下文——块体内 check_cancelled() 读得到本组；
   嵌套时以本组为父，取消沿 parent 链向下传播（内层组后建也能看到外层取消）。 */
static void lx_task_group_enter(lx_task_group *g) {
    g->parent = lx_task_group_cur;
    if (g->parent) {
        /* 挂进父组的子组链：组级取消要能一路叫醒孙子任务 */
        pthread_mutex_lock(&g->parent->mtx);
        g->sibling = g->parent->first_child;
        g->parent->first_child = g;
        pthread_mutex_unlock(&g->parent->mtx);
    }
    lx_task_group_cur = g;
}

/* §16.3 + §16.6：组内挂起点让出 worker 时的上下文交接。挂起中的任务不在
   任何线程上，TLS 不能继续指着本组——否则本 worker 顺手跑的别的任务会看到
   别人的取消位；恢复时再由 open_boundary_case 生成的 resume 重新进入。 */
static void lx_task_group_suspend(lx_task_group *g) {
    if (lx_task_group_cur == g) lx_task_group_cur = g->parent;
}
static void lx_task_group_resume(lx_task_group *g) { lx_task_group_cur = g; }
/* 沿 parent 链查取消位：本组 + 所有外层组 */
static int lx_task_group_chain_cancelled(lx_task_group *g) {
    while (g) {
        pthread_mutex_lock(&g->mtx);
        int c = g->cancelled;
        pthread_mutex_unlock(&g->mtx);
        if (c) return 1;
        g = g->parent;
    }
    return 0;
}

/* §16.6 / §17.7：组级取消。置位后逐个唤醒本组句柄上的子任务——子任务是
   协作式的，在自己的 .await / check_cancelled() 处看到标志后才收尾。
   幂等：重复调用只是再置一次位。锁序固定为「组锁 → 句柄锁」；释放路径
   不会嵌套持有句柄锁再取组锁，因此不会互锁。 */
void lx_task_group_cancel(lx_task_group *g) {
    if (!g) return;
    pthread_mutex_lock(&g->mtx);
    g->cancelled = 1;
    /* 先向下传播：子组里的任务与孙子任务同样要醒（只置本组位会让它们
       睡满自己那段计时器） */
    for (lx_task_group *c = g->first_child; c; c = c->sibling) lx_task_group_cancel(c);    for (lx_task_handle *h = (lx_task_handle *)g->kids; h; h = (lx_task_handle *)h->knext) {
        pthread_mutex_lock(&h->mtx);
        h->cancelled = 1;
        pthread_mutex_unlock(&h->mtx);
        lx_waker_wake(h);   /* 挂起的子任务立即重新入队，不必等计时器到点 */
    }
    pthread_mutex_unlock(&g->mtx);
}

void lx_task_group_end(lx_task_group *g);

/* §16.6 块退出语义（`return` / `?` / panic）：先取消其余子任务，再等它们
   完成清理——清理不可取消（§10.2），所以取消之后照常 drain。 */
void lx_task_group_abort(lx_task_group *g) {
    lx_task_group_cancel(g);
    lx_task_group_end(g);
}

static lx_task_handle *lx_task_spawn(lx_closure *task, size_t ret_size,
                                     void (*body)(void *, lx_rt_task *),
                                     lx_task_group *g) {
    if (!lx_rt_started) lx_rt_start(0);
    lx_task_handle *h = (lx_task_handle *)malloc(sizeof(lx_task_handle) + ret_size);
    if (!h) { fprintf(stderr, "panic: out of memory\n"); exit(1); }
    memset(h, 0, sizeof(*h));
    h->group = g;
    h->task = *task;
    h->body_fn = (void *)body;
    pthread_mutex_init(&h->mtx, NULL);
    pthread_cond_init(&h->cv, NULL);
    if (g) {
        pthread_mutex_lock(&g->mtx);
        g->pending += 1;
        g->refs += 1;
        /* §16.6：句柄挂进组 kids 链，组级取消据此逐个唤醒子任务 */
        h->kprev = (lx_task_handle *)0;
        h->knext = (lx_task_handle *)g->kids;
        if (g->kids) ((lx_task_handle *)g->kids)->kprev = h;
        g->kids = (struct lx_task_handle *)h;
        pthread_mutex_unlock(&g->mtx);
    }
    lx_rt_submit_ex(body, h, 1);
    return h;
}

/* §17.5 spawn_blocking：同 spawn 的句柄与任务体，任务提交阻塞池。
   组可以为 NULL（块外调用不计 drain；组内调用传组，计入 pending）。 */
static lx_task_handle *lx_task_spawn_blocking(lx_closure *task, size_t ret_size,
                                              void (*body)(void *, lx_rt_task *),
                                              lx_task_group *g) {
    if (!lx_rt_started) lx_rt_start(0);
    lx_task_handle *h = (lx_task_handle *)malloc(sizeof(lx_task_handle) + ret_size);
    if (!h) { fprintf(stderr, "panic: out of memory\n"); exit(1); }
    memset(h, 0, sizeof(*h));
    h->group = g;
    h->task = *task;
    h->body_fn = (void *)body;
    pthread_mutex_init(&h->mtx, NULL);
    pthread_cond_init(&h->cv, NULL);
    if (g) {
        pthread_mutex_lock(&g->mtx);
        g->pending += 1;
        g->refs += 1;
        /* §16.6：句柄挂进组 kids 链，组级取消据此逐个唤醒子任务 */
        h->kprev = (lx_task_handle *)0;
        h->knext = (lx_task_handle *)g->kids;
        if (g->kids) ((lx_task_handle *)g->kids)->kprev = h;
        g->kids = (struct lx_task_handle *)h;
        pthread_mutex_unlock(&g->mtx);
    }
    h->blocking = 1;
    lx_rt_submit_blocking(body, h, 1);
    return h;
}

/* M7：waker 唤醒。挂起源在 poll 内/后调用。任务正在跑时只置标志（由持有
   任务体循环的 worker 在让出前自行重入队，避免双份并发 poll 同一状态机）；
   任务已挂起且不在队列时立即重新入队——挂起态搬移 = 重新入队，可被任意
   工作线程窃走。 */
static void lx_waker_wake(void *w) {
    lx_task_handle *h = (lx_task_handle *)w;
    if (!h || !h->body_fn) return;
    pthread_mutex_lock(&h->mtx);
    h->wake_pending = 1;
    if (h->suspended && !h->queued) {
        h->suspended = 0;
        h->queued = 1;
        h->wake_pending = 0;
        lx_task_resubmit(h);
    }
    pthread_mutex_unlock(&h->mtx);
}

/* M10（§16.3）：句柄 `.await` 的真挂起。Ready 返回 0（结果在 lx_task_ret）；
   Pending 返回 1，并把等待方 waker 登记到句柄的等待链上。登记与「done
   判定」在同一把句柄锁内完成，完成路径也在同一把锁里摘链——不会丢唤醒。
   同一 waker 只登记一次：被取消唤醒重入 poll 时不会挂两份。 */
static int lx_task_await_poll(lx_task_handle *h, void *w) {
    lx_hwait *n;
    if (!h) return 0;
    if (!w) {
        /* 没有 waker（不在执行器任务里驱动）：退回同步阻塞，保证不挂死 */
        lx_gc_mark_waiter();
        pthread_mutex_lock(&h->mtx);
        while (!h->done) pthread_cond_wait(&h->cv, &h->mtx);
        pthread_mutex_unlock(&h->mtx);
        lx_gc_unmark_waiter();
        return 0;
    }
    pthread_mutex_lock(&h->mtx);
    if (h->done) { pthread_mutex_unlock(&h->mtx); return 0; }
    for (n = h->waiters; n; n = n->next) {
        if (n->waker == w) { pthread_mutex_unlock(&h->mtx); return 1; }
    }
    n = (lx_hwait *)malloc(sizeof(lx_hwait));
    if (!n) { pthread_mutex_unlock(&h->mtx); return 1; }
    n->waker = w;
    n->next = h->waiters;
    h->waiters = n;
    pthread_mutex_unlock(&h->mtx);
    return 1;
}

/* M10：任务完成统一出口——done 置位、叫醒 condvar 等待者（同步 await 与
   release 兜底），再摘链唤醒挂起等待者。唤醒放到锁外做，避免「句柄锁 →
   等待方句柄锁」的嵌套。 */
static void lx_task_finish(lx_task_handle *h) {
    lx_hwait *w;
    pthread_mutex_lock(&h->mtx);
    h->done = 1;
    pthread_cond_broadcast(&h->cv);
    w = h->waiters;
    h->waiters = (lx_hwait *)0;
    pthread_mutex_unlock(&h->mtx);
    while (w) {
        lx_hwait *nx = w->next;
        lx_waker_wake(w->waker);
        free(w);
        w = nx;
    }
}

/* M10：挂起等待结束后的取值入口（panic 照 §5 传给等待方，joined 只置一次） */
static void *lx_task_await_done(lx_task_handle *h) {
    pthread_mutex_lock(&h->mtx);
    h->joined = 1;
    pthread_mutex_unlock(&h->mtx);
    if (h->has_panic) {
        lx_panicking = 0;
        lx_panic_raise(h->panic_msg);
    }
    return lx_task_ret(h);
}

/* M7：`yield_now` 内建挂起源。首次 poll：唤醒 waker（任务重新入队，让出
   当前 worker）并返回 Pending；再次 poll：Ready。状态（int）在 GC env 里。 */
static int lx_yieldnow_poll(void *envv, void *ret, void *w) {
    int *st = (int *)envv;
    (void)ret;
    if (*st == 0) {
        *st = 1;
        lx_waker_wake(w);
        return 1;
    }
    return 0;
}


/* M8（§16.7）\uff1a\u8ba1\u65f6\u5668\u7cfb\u6302\u8d77\u6e90\u7684\u5730\u57fa\u2014\u2014\u5355\u8c03\u6beb\u79d2\u65f6\u949f\u3001\u6309 deadline \u6392\u5e8f\u7684
   \u6700\u5c0f\u5806\u6ce8\u518c\u8868\u3001\u4e13\u7528\u8ba1\u65f6\u5668\u7ebf\u7a0b\u3002\u8ba1\u65f6\u5668\u7ebf\u7a0b\u4e0d\u8fdb GC \u4e16\u754c\uff1a条目里\u53ea\u5b58
   \u6574\u6570\u548c waker \u6307\u9488\uff1b唤醒\u590d\u7528 M7 \u7684 lx_waker_wake（\u628a\u4efb\u52a1\u91cd\u65b0\u5165\u961f）\u3002 */
static int64_t lx_now_ms(void) {
#ifdef _WIN32
    return (int64_t)GetTickCount64();
#else
    struct timespec _ts;
    clock_gettime(CLOCK_MONOTONIC, &_ts);
    return (int64_t)_ts.tv_sec * INT64_C(1000) + (int64_t)(_ts.tv_nsec / 1000000);
#endif
}

/* deadline_in(ms) = \u73b0\u5728 + ms（\u8d1f\u503c\u5f52\u96f6）\u3002\u6295\u9012\u5c31\u662f\u4e00\u4e2a i64\uff0c\u53ef\u4ee5\u5b58\u53d8\u91cf/reflow */
static int64_t lx_deadline_in(int64_t ms) {
    return lx_now_ms() + (ms > 0 ? ms : 0);
}

/* \u65e0 waker \u7684\u540c\u6b65\u7b49\u5f85（\u9a71\u52a8\u5668\u5916\u7684 sleep）\uff1a\u76f4\u63a5\u963b\u585e\u5230\u70b9\u3002 */
static void lx_sleep_blocking(int64_t left_ms) {
    if (left_ms <= 0) return;
#ifdef _WIN32
    Sleep((DWORD)(left_ms > 0x7fffffff ? 0x7fffffff : left_ms));
#else
    struct timespec _ts;
    _ts.tv_sec = (time_t)(left_ms / 1000);
    _ts.tv_nsec = (long)(left_ms % 1000) * 1000000L;
    (void)nanosleep(&_ts, NULL);
#endif
}

/* waker \u5f15\u7528\u8ba1\u6570\uff1a\u8ba1\u65f6\u5668\u53ef\u80fd\u6bd4\u4efb\u52a1\u53e5\u67c4\u6d3b\u5f97\u66f4\u4e45（future \u88ab\u4e22\u5f03\u4f46\u8ba1\u65f6\u5668\u5df2\u6ce8\u518c）\uff0c
   \u6240\u4ee5\u53e5\u67c4\u91ca\u653e\u8def\u5f84\u8981\u7b49\u6700\u540e\u4e00\u4e2a\u8ba1\u65f6\u5668\u5f52\u8fd8\u5f15\u7528（\u89c1 lx_task_handle_release）\u3002 */
static void lx_task_handle_free(lx_task_handle *h) {
    /* ② 不释放 panic_msg.data（借用的 `lx_panic_msg`，归 GC 根管） */
    pthread_mutex_destroy(&h->mtx);
    pthread_cond_destroy(&h->cv);
    free(h);
}

static void lx_task_handle_timer_ref(void *w) {
    lx_task_handle *h = (lx_task_handle *)w;
    pthread_mutex_lock(&h->mtx);
    h->timer_refs += 1;
    pthread_mutex_unlock(&h->mtx);
}

static void lx_task_handle_timer_unref(void *w) {
    lx_task_handle *h = (lx_task_handle *)w;
    pthread_mutex_lock(&h->mtx);
    h->timer_refs -= 1;
    int last = (h->timer_refs == 0 && h->released);
    pthread_mutex_unlock(&h->mtx);
    if (last) lx_task_handle_free(h);
}

typedef struct lx_timer_ent {
    int64_t deadline;   /* \u5355\u8c03\u6beb\u79d2\u7edd\u5bf9\u65f6\u523b */
    uint64_t id;        /* \u6ce8\u518c\u4ee4\u724c\uff1acancel \u53ea\u6309 id \u67e5\uff0c\u4e0d\u89e3\u5f15\u7528\u4ee4\u724c\uff0c\u907f\u514d\u60ac\u5782 */
    void *waker;        /* \u4efb\u52a1\u53e5\u67c4\uff1bNULL = \u65e0\u4eba\u53ef\u5524\u9192 */
} lx_timer_ent;

static lx_timer_ent **lx_tim_heap;
static int64_t lx_tim_len, lx_tim_cap;
static pthread_mutex_t lx_tim_mtx = PTHREAD_MUTEX_INITIALIZER;
static pthread_cond_t lx_tim_cv = PTHREAD_COND_INITIALIZER;
static pthread_t lx_tim_thread;
static int lx_tim_started;
static uint64_t lx_tim_next_id = 1;

/* \u540c\u523b\u5148\u6ce8\u518c\u5148\u9192（id \u9012\u589e）\uff0c\u4fdd\u8bc1\u5e76\u53d1\u8ba2\u5355\u7684\u5524\u9192\u987a\u5e8f\u786e\u5b9a */
static int lx_tim_less(const lx_timer_ent *a, const lx_timer_ent *b) {
    if (a->deadline != b->deadline) return a->deadline < b->deadline;
    return a->id < b->id;
}

static void lx_tim_sift_up(int64_t i) {
    while (i > 0) {
        int64_t up = (i - 1) / 2;
        if (!lx_tim_less(lx_tim_heap[i], lx_tim_heap[up])) break;
        lx_timer_ent *t = lx_tim_heap[i];
        lx_tim_heap[i] = lx_tim_heap[up];
        lx_tim_heap[up] = t;
        i = up;
    }
}

static void lx_tim_sift_down(int64_t i) {
    for (;;) {
        int64_t l = i * 2 + 1, r = l + 1, m = i;
        if (l < lx_tim_len && lx_tim_less(lx_tim_heap[l], lx_tim_heap[m])) m = l;
        if (r < lx_tim_len && lx_tim_less(lx_tim_heap[r], lx_tim_heap[m])) m = r;
        if (m == i) break;
        lx_timer_ent *t = lx_tim_heap[i];
        lx_tim_heap[i] = lx_tim_heap[m];
        lx_tim_heap[m] = t;
        i = m;
    }
}

static void lx_tim_push(lx_timer_ent *e) {
    if (lx_tim_len == lx_tim_cap) {
        int64_t cap = lx_tim_cap ? lx_tim_cap * 2 : 8;
        lx_timer_ent **p = (lx_timer_ent **)realloc(lx_tim_heap, (size_t)cap * sizeof(*p));
        if (!p) { fprintf(stderr, "panic: out of memory\\n"); exit(1); }
        lx_tim_heap = p;
        lx_tim_cap = cap;
    }
    lx_tim_heap[lx_tim_len] = e;
    lx_tim_len += 1;
    lx_tim_sift_up(lx_tim_len - 1);
}

/* \u6309\u4e0b\u6807\u6458\u9664\uff1a\u672b\u5c3e\u8865\u4f4d\u540e\u5148\u5f80\u4e0b\u3001\u518d\u5f80\u4e0a\u8c03（\u4e24\u4e2a\u65b9\u5411\u90fd\u53ea\u80fd\u662f\u4e00\u4e2a） */
static void lx_tim_remove_at(int64_t i) {
    lx_tim_len -= 1;
    if (i != lx_tim_len) {
        lx_tim_heap[i] = lx_tim_heap[lx_tim_len];
        lx_tim_sift_down(i);
        lx_tim_sift_up(i);
    }
}

static lx_timer_ent *lx_tim_pop(void) {
    if (lx_tim_len == 0) return (lx_timer_ent *)0;
    lx_timer_ent *e = lx_tim_heap[0];
    lx_tim_remove_at(0);
    return e;
}

/* \u8ba1\u65f6\u5668\u7ebf\u7a0b\uff1a\u5806\u9876\u672a\u5230\u70b9\u5c31\u6309\u5269\u4f59\u65f6\u95f4\u5b9a\u65f6\u7b49\uff0c\u5230\u70b9\u6458\u51fa\u5e76\u5728\u9501\u5916\u5524\u9192\u3002
   \u65b0\u63d2\u5165\u7684\u66f4\u65e9 deadline \u4f1a broadcast \u6253\u65ad\u7b49\u5f85\uff1b\u9192\u6765\u540e\u91cd\u65b0\u6309\u5355\u8c03\u65f6\u949f\u5224\u5b9a\uff0c
   \u5899\u949f\u8df3\u53d8\u53ea\u5f71\u54cd\u5ef6\u8fdf\u3001\u4e0d\u5f71\u54cd\u6b63\u786e\u6027（\u65e9\u9192\u4f1a\u518d\u7b49\u4e00\u8f6e）\u3002 */
static void *lx_tim_main(void *arg) {
    (void)arg;
    pthread_mutex_lock(&lx_tim_mtx);
    for (;;) {
        if (lx_tim_len == 0) {
            pthread_cond_wait(&lx_tim_cv, &lx_tim_mtx);
            continue;
        }
        int64_t now = lx_now_ms();
        int64_t wait = lx_tim_heap[0]->deadline - now;
        if (wait > 0) {
            struct timespec ts;
#ifdef _WIN32
            ts.tv_sec = (long)time((time_t *)0) + (long)(wait / 1000);
            ts.tv_nsec = (long)(wait % 1000) * 1000000L;
#else
            clock_gettime(CLOCK_REALTIME, &ts);
            ts.tv_sec += (time_t)(wait / 1000);
            ts.tv_nsec += (long)(wait % 1000) * 1000000L;
            if (ts.tv_nsec >= 1000000000L) {
                ts.tv_sec += 1;
                ts.tv_nsec -= 1000000000L;
            }
#endif
            pthread_cond_timedwait(&lx_tim_cv, &lx_tim_mtx, &ts);
            continue;
        }
        lx_timer_ent *e = lx_tim_pop();
        if (!e) continue;
        void *w = e->waker;
        pthread_mutex_unlock(&lx_tim_mtx);
        if (w) lx_waker_wake(w);
        free(e);
        if (w) lx_task_handle_timer_unref(w);
        pthread_mutex_lock(&lx_tim_mtx);
    }
    pthread_mutex_unlock(&lx_tim_mtx);
    return (void *)0;
}

/* \u6ce8\u518c\uff1a\u8fd4\u56de\u4ee4\u724c（\u4e0d\u662f\u6307\u9488）\u3002waker \u4e3a NULL \u65f6\u5230\u70b9\u53ea\u6e05\u7406\u4e0d\u5524\u9192\u3002 */
static int64_t lx_timer_register(int64_t deadline, void *waker) {
    lx_timer_ent *e = (lx_timer_ent *)calloc(1, sizeof(lx_timer_ent));
    if (!e) { fprintf(stderr, "panic: out of memory\\n"); exit(1); }
    e->deadline = deadline;
    e->waker = waker;
    if (waker) lx_task_handle_timer_ref(waker);
    pthread_mutex_lock(&lx_tim_mtx);
    e->id = lx_tim_next_id;
    lx_tim_next_id += 1;
    lx_tim_push(e);
    if (!lx_tim_started) {
        lx_tim_started = 1;
        if (pthread_create(&lx_tim_thread, (const pthread_attr_t *)0, lx_tim_main,
                           (void *)0) == 0) {
            pthread_detach(lx_tim_thread);
        }
    }
    pthread_cond_broadcast(&lx_tim_cv);
    pthread_mutex_unlock(&lx_tim_mtx);
    return (int64_t)e->id;
}

/* \u53d6\u6d88\uff1a\u53ea\u5728\u672a\u89e6\u53d1\u65f6\u547d\u4e2d\uff1b\u4ee4\u724c\u5df2\u89e6\u53d1/\u5df2\u64a4\u9500\u65f6\u4e3a no-op\u3002 */
static void lx_timer_cancel(int64_t tok) __attribute__((unused));
static void lx_timer_cancel(int64_t tok) {
    if (tok == 0) return;
    lx_timer_ent *hit = (lx_timer_ent *)0;
    pthread_mutex_lock(&lx_tim_mtx);
    for (int64_t i = 0; i < lx_tim_len; i += 1) {
        if (lx_tim_heap[i]->id == (uint64_t)tok) {
            hit = lx_tim_heap[i];
            lx_tim_remove_at(i);
            break;
        }
    }
    pthread_mutex_unlock(&lx_tim_mtx);
    if (hit) {
        void *w = hit->waker;
        free(hit);
        if (w) lx_task_handle_timer_unref(w);
    }
}

/* §17.20：已注册、尚未触发或取消的计时器数量（观测用：验证取消真的把
   计时器摘掉了，而不是留一个陈旧唤醒）。持堆锁读取，多线程安全。 */
static int64_t lx_timer_pending(void) __attribute__((unused));
static int64_t lx_timer_pending(void) {
    pthread_mutex_lock(&lx_tim_mtx);
    int64_t n = lx_tim_len;
    pthread_mutex_unlock(&lx_tim_mtx);
    return n;
}
typedef struct lx_sleep_env {
    int64_t deadline;   /* \u5355\u8c03\u6beb\u79d2\u7edd\u5bf9\u65f6\u523b */
    int64_t tok;        /* \u6ce8\u518c\u4ee4\u724c（0 = \u672a\u6ce8\u518c） */
    int st;             /* 0 = \u672a\u6ce8\u518c\uff0c1 = \u5df2\u6ce8\u518c\uff0c2 = Ready */
} lx_sleep_env;

/* `sleep(d)` 的 poll\uff1a\u9996\u6b21\u6ce8\u518c\u8ba1\u65f6\u5668\u5e76 Pending\uff0c\u5230\u70b9\u540e\u518d\u6765\u5c31 Ready\u3002
   \u65e9\u9192（\u65e7\u8ba1\u65f6\u5668\u6b8b\u7559\u7684 waker\u3001\u5047\u5524\u9192）\u65f6\u81ea\u5df1\u7684\u8ba1\u65f6\u5668\u4ecd\u5728\uff0c\u7b49\u5b83\u518d\u54cd\u3002 */
static int lx_sleep_poll(void *envv, void *ret, void *w) {
    lx_sleep_env *e = (lx_sleep_env *)envv;
    (void)ret;
    if (e->st == 2) return 0; /* 幂等：已取消/已触发后再 poll 立即 Ready */
    if (e->st != 2 && lx_check_cancelled()) {
        /* §10.2：取消点在 .await——睡到一半被取消就不必等满时长，也不伪造
           结果：只把这一次 sleep 提前收尾，任务体自己决定下一步。 */
        if (e->tok) { lx_timer_cancel(e->tok); e->tok = 0; }
        e->st = 2;
        return 0;
    }
    if (e->st == 0) {
        if (!w) {
            lx_sleep_blocking(e->deadline - lx_now_ms());
            e->st = 2;
            return 0;
        }
        e->st = 1;
        e->tok = lx_timer_register(e->deadline, w);
        return 1;
    }
    if (lx_now_ms() < e->deadline) return 1;
    e->st = 2;
    return 0;
}

/* `sleep` 的取消钩子：解除计时器注册并直接置 Ready——取消点与 poll 里的
   检查走同一条终态（不伪造结果，只是不再睡满剩余时长）。 */
static void lx_sleep_cancel(void *envv) {
    lx_sleep_env *e = (lx_sleep_env *)envv;
    if (e->tok) { lx_timer_cancel(e->tok); e->tok = 0; }
    e->st = 2;
}

/* M8（§16.7）：组合子 future 的站点无关外壳。结果槽按站点不同
   （`Result<T, Timeout>` 或竞速的 `T`），所以 poll 函数是站点级的，
   外壳与状态统一。 */
typedef struct lx_wt_env {
    lx_future *inner;   /* 内层 future（包在 GC 对象里，随外壳保活） */
    int64_t deadline;   /* 单调毫秒绝对时刻 */
    int64_t tok;        /* 自己的计时器令牌（0 = 未注册） */
} lx_wt_env;

typedef struct lx_race_env {
    lx_future *a;
    lx_future *b;
} lx_race_env;

/* §16.7：组合子 future 的取消钩子——向下递归到内层 future（它们的计时器
   一并解除），再撤掉自己的看门狗。两个分支都取消后，wrapper 再 poll 时
   内层已立即 Ready，走正常路径产出（with_timeout 拿到 Ok(内层值)、race
   取 a 的值），无需额外状态。 */
static void lx_wt_cancel(void *envv) {
    lx_wt_env *e = (lx_wt_env *)envv;
    lx_future_cancel(e->inner);
    if (e->tok) { lx_timer_cancel(e->tok); e->tok = 0; }
}
static void lx_race_cancel(void *envv) {
    lx_race_env *e = (lx_race_env *)envv;
    lx_future_cancel(e->a);
    lx_future_cancel(e->b);
}

/* 任务体收尾：pending 归零时唤醒 drain */
static void lx_task_group_task_done(lx_task_handle *h) {
    lx_task_group *g;
    if (!h) return;
    g = h->group;
    if (!g) return;
    pthread_mutex_lock(&g->mtx);
    /* §10.3 / §9.4：子任务报告向上归并——只搬记录与引用，不分配、不重排 */
    lx_cleanup_merge(&g->cleanup, &h->cleanup);
    g->pending -= 1;
    if (g->pending <= 0) pthread_cond_broadcast(&g->cv);
    pthread_mutex_unlock(&g->mtx);
}

/* §16.6 块退出语义：正常退出 = 等待块内全部未完成子任务完成再返回。
   等待期间登记为安全阻塞（回收者可直接扫本线程）。 */
void lx_task_group_end(lx_task_group *g) {
    lx_gc_mark_waiter();
    pthread_mutex_lock(&g->mtx);
    while (g->pending > 0) pthread_cond_wait(&g->cv, &g->mtx);
    /* 从父组子组链上摘下来（本组已 drain，之后不会再需要取消传播） */
    if (g->parent) {
        pthread_mutex_lock(&g->parent->mtx);
        lx_task_group **pp = &g->parent->first_child;
        while (*pp && *pp != g) pp = &(*pp)->sibling;
        if (*pp) *pp = g->sibling;
        pthread_mutex_unlock(&g->parent->mtx);
    }    g->refs -= 1;
    int dead = (g->refs == 0);
    pthread_mutex_unlock(&g->mtx);
    lx_gc_unmark_waiter();
    lx_task_group_cur = g->parent;   /* 恢复外层上下文（嵌套块 / 任务体基线） */
    /* refs 归零后不可能再有新 spawn（spawn 只在块词法范围内出现），
       也不会再有 pending（drain 已等完），可以安全释放 */
    if (dead) lx_task_group_free(g);
}

void *lx_task_wait(lx_task_handle *h) {
    lx_gc_mark_waiter();
    pthread_mutex_lock(&h->mtx);
    while (!h->done) pthread_cond_wait(&h->cv, &h->mtx);
    h->joined = 1;
    pthread_mutex_unlock(&h->mtx);
    lx_gc_unmark_waiter();
    if (h->has_panic) {
        /* 子任务 panic 传播到等待方（§5 展开语义照常走） */
        lx_panicking = 0;
        lx_panic_raise(h->panic_msg);
    }
    return lx_task_ret(h);
}

/* 句柄释放路径：先等任务完成（结果槽写入已收尾），再归还组引用。
   没被 await 过的句柄在这里兜底等待——块退出 drain 覆盖不到的
   「句柄先于块结束离开作用域」情形由此补齐。 */
void lx_task_handle_release(lx_task_handle *h) {
    if (!h) return;
    pthread_mutex_lock(&h->mtx);
    int need_wait = !h->done;
    pthread_mutex_unlock(&h->mtx);
    if (need_wait) (void)lx_task_wait(h);
    lx_task_group *g = h->group;
    int dead = 0;
    if (g) {
        pthread_mutex_lock(&g->mtx);
        /* §16.6：先从组 kids 链里摘下（组释放前句柄必然已归还） */
        if (h->kprev) h->kprev->knext = h->knext;
        else if (g->kids == (struct lx_task_handle *)h) g->kids = h->knext;
        if (h->knext) h->knext->kprev = h->kprev;
        h->kprev = h->knext = (struct lx_task_handle *)0;
        g->refs -= 1;
        dead = (g->refs == 0 && g->pending == 0);
        pthread_mutex_unlock(&g->mtx);
    }
    /* M8：计时器可能还握着这个 waker（被丢弃的 sleep / 超时的
       with_timeout）：等最后一个计时器归还引用再真正释放。 */
    pthread_mutex_lock(&h->mtx);
    int can_free = (h->timer_refs == 0);
    if (!can_free) h->released = 1;
    pthread_mutex_unlock(&h->mtx);
    if (can_free) lx_task_handle_free(h);
    if (dead) lx_task_group_free(g);
}

/* §17.7：协作式取消。cancel(h) 只置单任务标志；check_cancelled() 读
   当前上下文——任务体读自己的标志（再或组标志），块体读组标志。 */
void lx_task_cancel(lx_task_handle *h) {
    if (!h) return;
    pthread_mutex_lock(&h->mtx);
    int was = h->cancelled;
    h->cancelled = 1;
    pthread_mutex_unlock(&h->mtx);
    /* 幂等：已置过位就不再重复唤醒；挂起的任务要立即重新入队，才可能在
       下一个 .await 处看到标志（否则得等自己的计时器到点） */
    if (!was) lx_waker_wake(h);
}

int lx_check_cancelled(void) {
    if (lx_task_cur) {
        pthread_mutex_lock(&lx_task_cur->mtx);
        int c = lx_task_cur->cancelled;
        pthread_mutex_unlock(&lx_task_cur->mtx);
        if (c) return 1;
    }
    /* §17.7：组级取消沿 parent 链向下传播——嵌套组里的子任务也看得到外层组的取消 */
    return lx_task_group_chain_cancelled(lx_task_group_cur);
}


static int lx_str_is_ws(char c) { return c==' '||c=='\t'||c=='\n'||c=='\r'; }
static lx_str lx_str_trim_start(lx_str s) {
    int64_t lo = 0;
    while (lo < s.len && lx_str_is_ws(s.data[lo])) lo += 1;
    return (lx_str){ s.data + lo, s.len - lo };
}
static lx_str lx_str_trim_end(lx_str s) {
    int64_t hi = s.len;
    while (hi > 0 && lx_str_is_ws(s.data[hi - 1])) hi -= 1;
    return (lx_str){ s.data, hi };
}
static lx_str lx_str_trim(lx_str s) { return lx_str_trim_end(lx_str_trim_start(s)); }
static lx_str lx_str_to_lower(lx_str s) {
    char *p = lx_gc_new((size_t)s.len + 1);
    if (!p) { fprintf(stderr, "panic: out of memory\n"); exit(1); }
    for (int64_t i = 0; i < s.len; i += 1) {
        unsigned char c = (unsigned char)s.data[i];
        p[i] = (c >= 'A' && c <= 'Z') ? (char)(c + 32) : (char)c;
    }
    p[s.len] = '\0';
    return (lx_str){ p, s.len };
}
static lx_str lx_str_to_upper(lx_str s) {
    char *p = lx_gc_new((size_t)s.len + 1);
    if (!p) { fprintf(stderr, "panic: out of memory\n"); exit(1); }
    for (int64_t i = 0; i < s.len; i += 1) {
        unsigned char c = (unsigned char)s.data[i];
        p[i] = (c >= 'a' && c <= 'z') ? (char)(c - 32) : (char)c;
    }
    p[s.len] = '\0';
    return (lx_str){ p, s.len };
}
static bool lx_str_starts_with(lx_str s, lx_str pre) {
    return pre.len <= s.len && memcmp(s.data, pre.data, (size_t)pre.len) == 0;
}
static bool lx_str_ends_with(lx_str s, lx_str suf) {
    return suf.len <= s.len && memcmp(s.data + (s.len - suf.len), suf.data, (size_t)suf.len) == 0;
}
static int64_t lx_str_index_of(lx_str s, lx_str sub) {
    if (sub.len == 0) return 0;
    if (sub.len > s.len) return -1;
    for (int64_t i = 0; i + sub.len <= s.len; i += 1)
        if (memcmp(s.data + i, sub.data, (size_t)sub.len) == 0) return i;
    return -1;
}
static bool lx_str_contains(lx_str s, lx_str sub) { return lx_str_index_of(s, sub) >= 0; }
static int64_t lx_str_count(lx_str s, lx_str sub) {
    if (sub.len == 0) return 0;
    int64_t n = 0;
    for (int64_t i = 0; i + sub.len <= s.len; ) {
        if (memcmp(s.data + i, sub.data, (size_t)sub.len) == 0) { n += 1; i += sub.len; }
        else { i += 1; }
    }
    return n;
}
static lx_str lx_str_repeat(lx_str s, int64_t n) {
    if (n < 0) n = 0;
    int64_t total = s.len * n;
    char *p = lx_gc_new((size_t)total + 1);
    if (!p) { fprintf(stderr, "panic: out of memory\n"); exit(1); }
    for (int64_t k = 0; k < n; k += 1) memcpy(p + k * s.len, s.data, (size_t)s.len);
    p[total] = '\0';
    return (lx_str){ p, total };
}
static lx_str lx_str_replace(lx_str s, lx_str from, lx_str to) {
    if (from.len == 0) return (lx_str){ s.data, s.len };
    int64_t cnt = 0;
    for (int64_t i = 0; i + from.len <= s.len; ) {
        if (memcmp(s.data + i, from.data, (size_t)from.len) == 0) { cnt += 1; i += from.len; }
        else { i += 1; }
    }
    int64_t total = (s.len - cnt * from.len) + cnt * to.len;
    char *p = lx_gc_new((size_t)total + 1);
    if (!p) { fprintf(stderr, "panic: out of memory\n"); exit(1); }
    int64_t w = 0;
    for (int64_t i = 0; i < s.len; ) {
        if (i + from.len <= s.len && memcmp(s.data + i, from.data, (size_t)from.len) == 0) {
            memcpy(p + w, to.data, (size_t)to.len); w += to.len; i += from.len;
        } else { p[w] = s.data[i]; w += 1; i += 1; }
    }
    p[total] = '\0';
    return (lx_str){ p, total };
}
/* S2：按 UTF-8 解出一个码点，*n 写回消耗的字节数。
   只校验首字节与续字节的形状，不做最长编码/代理区校验；坏字节各产出一个 U+FFFD。 */
static int64_t lx_utf8_decode(lx_str s, int64_t i, int64_t *n) {
    unsigned char c = (unsigned char)s.data[i];
    if (c < 0x80) { *n = 1; return (int64_t)c; }
    int len = (c >= 0xF0) ? 4 : (c >= 0xE0) ? 3 : (c >= 0xC0) ? 2 : 0;
    if (len == 0 || i + len > s.len) { *n = 1; return 0xFFFD; }
    int64_t cp = c & (len == 2 ? 0x1F : len == 3 ? 0x0F : 0x07);
    for (int k = 1; k < len; k += 1) {
        unsigned char cc = (unsigned char)s.data[i + k];
        if (0x80 != (cc & 0xC0)) { *n = 1; return 0xFFFD; }
        cp = (cp << 6) | (cc & 0x3F);
    }
    *n = len;
    return cp;
}
/* S2：十进制整数解析。整串必须消费完：允许一个正负号，其余全是数字；
   空串、多余字符、溢出都返回 false。 */
static bool lx_str_parse_i64(lx_str s, int64_t *out) {
    int64_t i = 0;
    int neg = 0;
    uint64_t acc = 0;
    if (s.len == 0) return false;
    if (s.data[0] == '+' || s.data[0] == '-') { neg = (s.data[0] == '-'); i = 1; }
    if (i >= s.len) return false;
    for (; i < s.len; i += 1) {
        unsigned char c = (unsigned char)s.data[i];
        if (c < '0' || c > '9') return false;
        unsigned d = (unsigned)(c - '0');
        if (acc > (UINT64_MAX - d) / 10u) return false;
        acc = acc * 10u + d;
        if (!neg && acc > (uint64_t)INT64_MAX) return false;
        if (neg && acc > (uint64_t)INT64_MAX + 1u) return false;
    }
    *out = neg ? (int64_t)(0u - acc) : (int64_t)acc;
    return true;
}
static bool lx_str_parse_i32(lx_str s, int32_t *out) {
    int64_t v = 0;
    if (!lx_str_parse_i64(s, &v)) return false;
    if (v < INT32_MIN || v > INT32_MAX) return false;
    *out = (int32_t)v;
    return true;
}
/* S2：浮点解析交给 strtod，但要求 endptr 走到串尾（不忽略尾随字符）。 */
static bool lx_str_parse_f64(lx_str s, double *out) {
    if (s.len == 0) return false;
    /* strtod 会跳过前导空白，这里显式拒绝，口径与 to_i32/to_i64 一致 */
    if (lx_str_is_ws(s.data[0])) return false;
    char *buf = lx_gc_new((size_t)s.len + 1);
    if (!buf) { fprintf(stderr, "panic: out of memory\n"); exit(1); }
    memcpy(buf, s.data, (size_t)s.len);
    buf[s.len] = '\0';
    char *end = NULL;
    double v = strtod(buf, &end);
    if (!end || end != buf + s.len) return false;
    *out = v;
    return true;
}
typedef struct lx_vec_u32 { void *data; int64_t len; int64_t cap; } lx_vec_u32;

typedef struct lx_vec_s { void *data; int64_t len; int64_t cap; } lx_vec_s;

typedef struct lx_tup_u32_i64 { uint32_t f0; int64_t f1; } lx_tup_u32_i64;

typedef struct lx_tup_s_s { lx_str f0; lx_str f1; } lx_tup_s_s;

typedef struct core__ord__Ordering { int32_t tag; } core__ord__Ordering;

typedef struct Option__u32 {
    int32_t tag;
    union {
        struct { uint32_t f0; } Some;
    } u;
} Option__u32;

typedef struct Option__ts_s {
    int32_t tag;
    union {
        struct { lx_tup_s_s f0; } Some;
    } u;
} Option__ts_s;

typedef struct Option__s {
    int32_t tag;
    union {
        struct { lx_str f0; } Some;
    } u;
} Option__s;


static lx_vec_u32 lx_vec_u32_new(void) { lx_vec_u32 v = {NULL, 0, 0}; return v; }
static int64_t lx_vec_u32_len(const lx_vec_u32 *v) { return v->len; }
static void lx_vec_u32_check(const lx_vec_u32 *v, int64_t i) { if (i < 0 || i >= v->len) { fprintf(stderr, "panic: vec index out of bounds\n"); exit(1); } }
static void lx_vec_u32_push(lx_vec_u32 *v, uint32_t x) {
    if (v->len == v->cap) {
        int64_t nc = v->cap ? v->cap * 2 : 4;
        void *nd;
        if (LX_GC_ON) { nd = lx_gc_alloc((size_t)nc * sizeof(uint32_t)); if (v->data) memcpy(nd, v->data, (size_t)v->cap * sizeof(uint32_t)); lx_gc_keep(nd); } else { nd = realloc(v->data, (size_t)nc * sizeof(uint32_t)); }
        if (!nd) { fprintf(stderr, "panic: out of memory\n"); exit(1); }
        v->data = nd; v->cap = nc;
    }
    ((uint32_t *)v->data)[v->len++] = x;
}
static Option__u32 lx_vec_u32_pop(lx_vec_u32 *v) {
    Option__u32 r;
    if (v->len == 0) { r.tag = 1; return r; }
    v->len -= 1;
    r.tag = 0; r.u.Some.f0 = ((uint32_t *)v->data)[v->len]; return r;
}

static lx_vec_s lx_vec_s_new(void) { lx_vec_s v = {NULL, 0, 0}; return v; }
static int64_t lx_vec_s_len(const lx_vec_s *v) { return v->len; }
static void lx_vec_s_check(const lx_vec_s *v, int64_t i) { if (i < 0 || i >= v->len) { fprintf(stderr, "panic: vec index out of bounds\n"); exit(1); } }
static void lx_vec_s_push(lx_vec_s *v, lx_str x) {
    if (v->len == v->cap) {
        int64_t nc = v->cap ? v->cap * 2 : 4;
        void *nd;
        if (LX_GC_ON) { nd = lx_gc_alloc((size_t)nc * sizeof(lx_str)); if (v->data) memcpy(nd, v->data, (size_t)v->cap * sizeof(lx_str)); lx_gc_keep(nd); } else { nd = realloc(v->data, (size_t)nc * sizeof(lx_str)); }
        if (!nd) { fprintf(stderr, "panic: out of memory\n"); exit(1); }
        v->data = nd; v->cap = nc;
    }
    ((lx_str *)v->data)[v->len++] = x;
}
static Option__s lx_vec_s_pop(lx_vec_s *v) {
    Option__s r;
    if (v->len == 0) { r.tag = 1; return r; }
    v->len -= 1;
    r.tag = 0; r.u.Some.f0 = ((lx_str *)v->data)[v->len]; return r;
}

static bool lx_core__char__core_char_is_ws_byte(uint32_t a0);
static uint32_t lx_core__str__core_fold_byte(char a0);
static bool lx_core__str__core_is_ws(char a0);
static bool lx_core__str__core_matches_at(lx_str a0, int64_t a1, lx_str a2);
static int64_t lx_core__str__core_index_of(lx_str a0, lx_str a1);
static lx_tup_u32_i64 lx_core__str__core_utf8_decode(lx_str a0, int64_t a1);
static void lx_work(void);
static void lx_runner(void);
static void lx_main(void);
static core__ord__Ordering lx_impl_bool_cmp(bool v_self, const bool * a0);
static core__ord__Ordering lx_impl_char_cmp(char v_self, const char * a0);
static bool lx_impl_char_is_ascii(char v_self);
static bool lx_impl_char_is_ascii_alphabetic(char v_self);
static bool lx_impl_char_is_ascii_alphanumeric(char v_self);
static bool lx_impl_char_is_ascii_digit(char v_self);
static bool lx_impl_char_is_ascii_lowercase(char v_self);
static bool lx_impl_char_is_ascii_uppercase(char v_self);
static bool lx_impl_char_is_ascii_whitespace(char v_self);
static char lx_impl_char_to_ascii_lower(char v_self);
static char lx_impl_char_to_ascii_upper(char v_self);
static Option__u32 lx_impl_char_to_digit(char v_self, uint32_t a0);
static bool core__ord__Ordering_is_eq(const core__ord__Ordering *v_self);
static bool core__ord__Ordering_is_gt(const core__ord__Ordering *v_self);
static bool core__ord__Ordering_is_lt(const core__ord__Ordering *v_self);
static core__ord__Ordering core__ord__Ordering_reverse(const core__ord__Ordering *v_self);
static core__ord__Ordering core__ord__Ordering_then(const core__ord__Ordering *v_self, core__ord__Ordering a0);
static core__ord__Ordering core__ord__Ordering_then_with(const core__ord__Ordering *v_self, lx_closure a0);
static core__ord__Ordering lx_impl_f64_cmp(double v_self, const double * a0);
static core__ord__Ordering lx_impl_i32_cmp(int32_t v_self, const int32_t * a0);
static core__ord__Ordering lx_impl_i64_cmp(int64_t v_self, const int64_t * a0);
static bool lx_impl_str_ascii_case_eq(lx_str v_self, lx_str a0);
static lx_vec_u32 lx_impl_str_chars(lx_str v_self);
static core__ord__Ordering lx_impl_str_cmp(lx_str v_self, const lx_str * a0);
static bool lx_impl_str_contains(lx_str v_self, lx_str a0);
static int64_t lx_impl_str_count(lx_str v_self, lx_str a0);
static bool lx_impl_str_ends_with(lx_str v_self, lx_str a0);
static int64_t lx_impl_str_index_of(lx_str v_self, lx_str a0);
static bool lx_impl_str_is_ascii(lx_str v_self);
static int64_t lx_impl_str_len_chars(lx_str v_self);
static lx_vec_s lx_impl_str_lines(lx_str v_self);
static lx_str lx_impl_str_replace(lx_str v_self, lx_str a0, lx_str a1);
static int64_t lx_impl_str_rindex_of(lx_str v_self, lx_str a0);
static Option__ts_s lx_impl_str_rsplit_once(lx_str v_self, lx_str a0);
static lx_vec_s lx_impl_str_split(lx_str v_self, lx_str a0);
static Option__ts_s lx_impl_str_split_once(lx_str v_self, lx_str a0);
static lx_vec_s lx_impl_str_split_whitespace(lx_str v_self);
static lx_vec_s lx_impl_str_splitn(lx_str v_self, int64_t a0, lx_str a1);
static bool lx_impl_str_starts_with(lx_str v_self, lx_str a0);
static Option__s lx_impl_str_strip_prefix(lx_str v_self, lx_str a0);
static Option__s lx_impl_str_strip_suffix(lx_str v_self, lx_str a0);
static lx_vec_u32 lx_impl_str_to_bytes(lx_str v_self);
static lx_str lx_impl_str_to_lower(lx_str v_self);
static lx_str lx_impl_str_to_upper(lx_str v_self);
static lx_str lx_impl_str_trim(lx_str v_self);
static lx_str lx_impl_str_trim_end(lx_str v_self);
static lx_str lx_impl_str_trim_end_matches(lx_str v_self, lx_closure a0);
static lx_str lx_impl_str_trim_matches(lx_str v_self, lx_closure a0);
static lx_str lx_impl_str_trim_start(lx_str v_self);
static lx_str lx_impl_str_trim_start_matches(lx_str v_self, lx_closure a0);
static core__ord__Ordering lx_impl_u32_cmp(uint32_t v_self, const uint32_t * a0);


typedef struct lx_fe_runner {
    int32_t _state;
    lx_future * _p0;
    unsigned char v_v;
} lx_fe_runner;

typedef struct lx_tenv_2 {
    int32_t _state;
    lx_future * _p0;
} lx_tenv_2;

static int lx_async_tramp_1(void *env, void *ret, void *w);
static int lx_tsm_2(void *_env, void *_ret, void *_w);
static void lx_task_body_3(void *arg, lx_rt_task *self);


static int lx_runner_poll(void *_envv, void *_ret, void *_w);

static int lx_runner_poll(void *_envv, void *_ret, void *_w) {
    lx_fe_runner *e = (lx_fe_runner *)_envv;
    lx_cleanup_report _lx_rep = {0};
    lx_gc_scope_push();
    lx_unwind_frame _lx_usm;
    _lx_usm.prev = lx_unwind_top;
    lx_unwind_top = &_lx_usm;
    if (lx_setjmp(_lx_usm.jb) == 0) {
    switch (e->_state) {
    case 0: {
    }
    case 1: {
    if (!e->_p0) { e->_p0 = (lx_future *)(__extension__ ({
    int *_ys = (int *)lx_gc_alloc(sizeof(int));
    lx_gc_keep((void *)_ys);
    *_ys = 0;
    lx_future *_f = (lx_future *)lx_gc_alloc(sizeof(lx_future));
    lx_gc_keep((void *)_f);
    _f->fn = &lx_yieldnow_poll;
    _f->env = (void *)_ys;
    _f->cancelled = 0;
    _f->cancel = (void (*)(void *))0;
    _f;
})); }
    if (e->_p0->fn(e->_p0->env, (void *)0, _w)) { e->_state = 1; lx_unwind_top = _lx_usm.prev; lx_gc_scope_pop(); return 1; }
    e->_p0 = (lx_future *)0;
    __extension__ ({ lx_future *_fa0 = __extension__ ({
    lx_future *_f1 = (lx_future *)lx_gc_alloc(sizeof(lx_future));
    lx_gc_keep((void *)_f1);
    _f1->fn = &lx_async_tramp_1;
    _f1->env = (void *)0;
    _f1->cancelled = 0;
    _f1->cancel = (void (*)(void *))0;
    _f1;
}); _fa0->fn(_fa0->env, (void *)((char *)_fa0 + sizeof(lx_future)), (void *)0); (void)0; });
    (e->v_v) = 0;
    printf("%d\n", 8);
    }
    }
    } else {
        lx_panic_note(&_lx_rep);
    }
    lx_unwind_top = _lx_usm.prev;
    lx_gc_scope_pop();
    lx_cleanup_flush(&_lx_rep);
    LX_RETHROW_IF_PANICKING();
    return 0;
}

static int lx_async_tramp_1(void *env, void *ret, void *w) {
    typedef struct {  } _ft1;
    _ft1 *a = (_ft1 *)env;
    lx_work();
    (void)ret;
    return 0;
    lx_unreachable_end();
}

static int lx_tsm_2(void *_env, void *_ret, void *_w) {
    lx_tenv_2 *e = (lx_tenv_2 *)_env;
    lx_cleanup_report _lx_rep = {0};
    (void)_w;
    lx_unwind_frame _lx_usm;
    _lx_usm.prev = lx_unwind_top;
    lx_unwind_top = &_lx_usm;
    lx_gc_scope_push();
    if (lx_setjmp(_lx_usm.jb) != 0) { lx_panic_note(&_lx_rep); goto _lx_clean_sm; }
    switch (e->_state) {
    case 0: {
    }
    case 1: {
    if (!e->_p0) { e->_p0 = (lx_future *)(__extension__ ({
    lx_fe_runner *_e = (lx_fe_runner *)lx_gc_alloc(sizeof(lx_fe_runner));
    lx_gc_keep((void *)_e);
    _e->_state = 0;
    _e->_p0 = (void *)0;
    lx_future *_f = (lx_future *)lx_gc_alloc(sizeof(lx_future));
    lx_gc_keep((void *)_f);
    _f->fn = &lx_runner_poll;
    _f->env = (void *)_e;
    _f->cancelled = 0;
    _f->cancel = (void (*)(void *))0;
    _f;
})); }
    if (e->_p0->fn(e->_p0->env, (void *)0, _w)) { e->_state = 1; lx_unwind_top = _lx_usm.prev; lx_gc_scope_pop(); return 1; }
    e->_p0 = (lx_future *)0;
    }
    }
    _lx_clean_sm:;
    lx_unwind_top = _lx_usm.prev;
    lx_gc_scope_pop();
    lx_cleanup_flush(&_lx_rep);
    LX_RETHROW_IF_PANICKING();
    return 0;
    lx_unreachable_end();
}

static void lx_task_body_3(void *arg, lx_rt_task *self) {
    lx_task_handle *_h = (lx_task_handle *)arg;
    lx_task_handle *_sc = lx_task_cur;
    lx_task_group *_sg = lx_task_group_cur;
    lx_task_cur = _h;
    lx_task_group_cur = _h->group;
    /* §10.4：本任务就是保护边界，函数体的报告往这里汇 */
    lx_cleanup_report *_lx_sink = lx_cleanup_sink;
    lx_cleanup_sink = &_h->cleanup;
    lx_unwind_frame _uf;
    _uf.prev = lx_unwind_top;
    lx_unwind_top = &_uf;
    if (lx_setjmp(_uf.jb) == 0) {
        pthread_mutex_lock(&_h->mtx);
        _h->queued = 0;
        _h->suspended = 0;
        lx_gc_root_remove(_h->tsm_env);
        pthread_mutex_unlock(&_h->mtx);
        int _pr;
        for (;;) {
            _pr = ((int (*)(void *, void *, void *))_h->task.fn)(_h->task.env, lx_task_ret(_h), (void *)_h);
            if (_pr == 0) break;
            pthread_mutex_lock(&_h->mtx);
            if (_h->wake_pending) {
                _h->wake_pending = 0;
                _h->queued = 1;
                lx_task_resubmit(_h);
                pthread_mutex_unlock(&_h->mtx);
                lx_unwind_top = _uf.prev;
                lx_task_cur = _sc;
                lx_task_group_cur = _sg;
                return;
            }
            _h->suspended = 1;
            lx_gc_root_add(_h->tsm_env);
            pthread_mutex_unlock(&_h->mtx);
            lx_unwind_top = _uf.prev;
            lx_task_cur = _sc;
            lx_task_group_cur = _sg;
            return;
        }
        lx_unwind_top = _uf.prev;
    } else {
        lx_unwind_top = _uf.prev;
        _h->has_panic = 1;
        /* ② §5.4：载荷直接借用 `lx_panic_msg`（`lx_panic_raise` 已把它挂到 GC 根），
           不做堆拷贝——否则句柄释放会把消息缓冲发掉，而等待方还要拿它渲染。 */
        _h->panic_msg = lx_panic_msg;
        lx_panicking = 0;
        lx_gc_root_remove(_h->tsm_env);
    }
    /* 取消不算失败，只记到 TaskOutcome（§10.1） */
    if (_h->cancelled) _h->cleanup.cancelled = 1;
    lx_cleanup_sink = LX_RELOAD(_lx_sink);
    lx_task_cur = _sc;
    lx_task_group_cur = _sg;
    lx_task_finish(_h);
    lx_task_group_task_done(_h);
}

static lx_str lx_tup_u32_i64_to_string(lx_tup_u32_i64 v);
static lx_str lx_tup_s_s_to_string(lx_tup_s_s v);
static bool lx_core__char__core_char_is_ws_byte(uint32_t a0) {
    lx_cleanup_report _lx_rep = {0};
    uint32_t v_b = a0;
    lx_unwind_frame _lx_u2;
    _lx_u2.prev = lx_unwind_top;
    lx_unwind_top = &_lx_u2;
    lx_gc_scope_push();
    if (lx_setjmp(_lx_u2.jb) != 0) {
        lx_panic_note(&_lx_rep);
        goto _lx_clean_2;
    }
    lx_unwind_top = lx_unwind_top->prev;
    lx_gc_scope_pop();
    return ((((v_b == 32) || (v_b == 9)) || (v_b == 10)) || (v_b == 13));
    _lx_clean_2:;
    lx_unwind_top = _lx_u2.prev;
    lx_gc_scope_pop();
    lx_cleanup_flush(&_lx_rep);
    LX_RETHROW_IF_PANICKING();
    lx_cleanup_flush(&_lx_rep);
    lx_unreachable_end();
}

static uint32_t lx_core__str__core_fold_byte(char a0) {
    lx_cleanup_report _lx_rep = {0};
    char v_c = a0;
    lx_unwind_frame _lx_u4;
    _lx_u4.prev = lx_unwind_top;
    lx_unwind_top = &_lx_u4;
    lx_gc_scope_push();
    if (lx_setjmp(_lx_u4.jb) != 0) {
        lx_panic_note(&_lx_rep);
        goto _lx_clean_4;
    }
    uint32_t v_b = (((uint32_t)v_c) & 0xFF);
    if ((v_b >= 65) && (v_b <= 90)) {
        lx_unwind_frame _lx_u3;
        _lx_u3.prev = lx_unwind_top;
        lx_unwind_top = &_lx_u3;
        lx_gc_scope_push();
        if (lx_setjmp(_lx_u3.jb) != 0) {
            lx_panic_note(&_lx_rep);
            goto _lx_clean_3;
        }
        lx_unwind_top = lx_unwind_top->prev;
        lx_unwind_top = lx_unwind_top->prev;
        lx_gc_scope_pop();
        lx_gc_scope_pop();
        return (v_b + 32);
        _lx_clean_3:;
        lx_unwind_top = _lx_u3.prev;
        lx_gc_scope_pop();
        lx_cleanup_flush(&_lx_rep);
        LX_RETHROW_IF_PANICKING();
    }
    lx_unwind_top = lx_unwind_top->prev;
    lx_gc_scope_pop();
    return v_b;
    _lx_clean_4:;
    lx_unwind_top = _lx_u4.prev;
    lx_gc_scope_pop();
    lx_cleanup_flush(&_lx_rep);
    LX_RETHROW_IF_PANICKING();
    lx_cleanup_flush(&_lx_rep);
    lx_unreachable_end();
}

static bool lx_core__str__core_is_ws(char a0) {
    lx_cleanup_report _lx_rep = {0};
    char v_c = a0;
    lx_unwind_frame _lx_u5;
    _lx_u5.prev = lx_unwind_top;
    lx_unwind_top = &_lx_u5;
    lx_gc_scope_push();
    if (lx_setjmp(_lx_u5.jb) != 0) {
        lx_panic_note(&_lx_rep);
        goto _lx_clean_5;
    }
    lx_unwind_top = lx_unwind_top->prev;
    lx_gc_scope_pop();
    return ((((v_c == ' ') || (v_c == '\t')) || (v_c == '\n')) || (v_c == '\r'));
    _lx_clean_5:;
    lx_unwind_top = _lx_u5.prev;
    lx_gc_scope_pop();
    lx_cleanup_flush(&_lx_rep);
    LX_RETHROW_IF_PANICKING();
    lx_cleanup_flush(&_lx_rep);
    lx_unreachable_end();
}

static bool lx_core__str__core_matches_at(lx_str a0, int64_t a1, lx_str a2) {
    lx_cleanup_report _lx_rep = {0};
    lx_str v_s = a0;
    lx_gc_push(&v_s, sizeof(v_s) / sizeof(void *));
    int64_t v_i = a1;
    lx_str v_pat = a2;
    lx_gc_push(&v_pat, sizeof(v_pat) / sizeof(void *));
    lx_unwind_frame _lx_u11;
    _lx_u11.prev = lx_unwind_top;
    lx_unwind_top = &_lx_u11;
    lx_gc_scope_push();
    if (lx_setjmp(_lx_u11.jb) != 0) {
        lx_panic_note(&_lx_rep);
        goto _lx_clean_11;
    }
    int64_t v_n = ((int64_t)lx_str_len(v_s));
    int64_t v_m = ((int64_t)lx_str_len(v_pat));
    if ((v_i + v_m) > v_n) {
        lx_unwind_frame _lx_u6;
        _lx_u6.prev = lx_unwind_top;
        lx_unwind_top = &_lx_u6;
        lx_gc_scope_push();
        if (lx_setjmp(_lx_u6.jb) != 0) {
            lx_panic_note(&_lx_rep);
            goto _lx_clean_6;
        }
        lx_unwind_top = lx_unwind_top->prev;
        lx_unwind_top = lx_unwind_top->prev;
        lx_gc_scope_pop();
        lx_gc_scope_pop();
        return false;
        _lx_clean_6:;
        lx_unwind_top = _lx_u6.prev;
        lx_gc_scope_pop();
        lx_cleanup_flush(&_lx_rep);
        LX_RETHROW_IF_PANICKING();
    }
    int64_t v_k = 0;
    while (v_k < v_m) {
        lx_unwind_frame _lx_u10;
        _lx_u10.prev = lx_unwind_top;
        lx_unwind_top = &_lx_u10;
        lx_gc_scope_push();
        if (lx_setjmp(_lx_u10.jb) != 0) {
            lx_panic_note(&_lx_rep);
            goto _lx_clean_10;
        }
        if (__extension__ ({ lx_str _sid7 = v_s; lx_str_at(_sid7, (int64_t)((v_i + v_k))); }) != __extension__ ({ lx_str _sid8 = v_pat; lx_str_at(_sid8, (int64_t)(v_k)); })) {
            lx_unwind_frame _lx_u9;
            _lx_u9.prev = lx_unwind_top;
            lx_unwind_top = &_lx_u9;
            lx_gc_scope_push();
            if (lx_setjmp(_lx_u9.jb) != 0) {
                lx_panic_note(&_lx_rep);
                goto _lx_clean_9;
            }
            lx_unwind_top = lx_unwind_top->prev;
            lx_unwind_top = lx_unwind_top->prev;
            lx_unwind_top = lx_unwind_top->prev;
            lx_gc_scope_pop();
            lx_gc_scope_pop();
            lx_gc_scope_pop();
            return false;
            _lx_clean_9:;
            lx_unwind_top = _lx_u9.prev;
            lx_gc_scope_pop();
            lx_cleanup_flush(&_lx_rep);
            LX_RETHROW_IF_PANICKING();
        }
        v_k = (v_k + 1);
        _lx_clean_10:;
        lx_unwind_top = _lx_u10.prev;
        lx_gc_scope_pop();
        lx_cleanup_flush(&_lx_rep);
        LX_RETHROW_IF_PANICKING();
    }
    lx_unwind_top = lx_unwind_top->prev;
    lx_gc_scope_pop();
    return true;
    _lx_clean_11:;
    lx_unwind_top = _lx_u11.prev;
    lx_gc_scope_pop();
    lx_cleanup_flush(&_lx_rep);
    LX_RETHROW_IF_PANICKING();
    lx_cleanup_flush(&_lx_rep);
    lx_unreachable_end();
}

static int64_t lx_core__str__core_index_of(lx_str a0, lx_str a1) {
    lx_cleanup_report _lx_rep = {0};
    lx_str v_s = a0;
    lx_gc_push(&v_s, sizeof(v_s) / sizeof(void *));
    lx_str v_pat = a1;
    lx_gc_push(&v_pat, sizeof(v_pat) / sizeof(void *));
    lx_unwind_frame _lx_u16;
    _lx_u16.prev = lx_unwind_top;
    lx_unwind_top = &_lx_u16;
    lx_gc_scope_push();
    if (lx_setjmp(_lx_u16.jb) != 0) {
        lx_panic_note(&_lx_rep);
        goto _lx_clean_16;
    }
    int64_t v_n = ((int64_t)lx_str_len(v_s));
    int64_t v_m = ((int64_t)lx_str_len(v_pat));
    if (v_m == 0) {
        lx_unwind_frame _lx_u12;
        _lx_u12.prev = lx_unwind_top;
        lx_unwind_top = &_lx_u12;
        lx_gc_scope_push();
        if (lx_setjmp(_lx_u12.jb) != 0) {
            lx_panic_note(&_lx_rep);
            goto _lx_clean_12;
        }
        lx_unwind_top = lx_unwind_top->prev;
        lx_unwind_top = lx_unwind_top->prev;
        lx_gc_scope_pop();
        lx_gc_scope_pop();
        return 0;
        _lx_clean_12:;
        lx_unwind_top = _lx_u12.prev;
        lx_gc_scope_pop();
        lx_cleanup_flush(&_lx_rep);
        LX_RETHROW_IF_PANICKING();
    }
    if (v_m > v_n) {
        lx_unwind_frame _lx_u13;
        _lx_u13.prev = lx_unwind_top;
        lx_unwind_top = &_lx_u13;
        lx_gc_scope_push();
        if (lx_setjmp(_lx_u13.jb) != 0) {
            lx_panic_note(&_lx_rep);
            goto _lx_clean_13;
        }
        lx_unwind_top = lx_unwind_top->prev;
        lx_unwind_top = lx_unwind_top->prev;
        lx_gc_scope_pop();
        lx_gc_scope_pop();
        return (-1);
        _lx_clean_13:;
        lx_unwind_top = _lx_u13.prev;
        lx_gc_scope_pop();
        lx_cleanup_flush(&_lx_rep);
        LX_RETHROW_IF_PANICKING();
    }
    int64_t v_i = 0;
    while ((v_i + v_m) <= v_n) {
        lx_unwind_frame _lx_u15;
        _lx_u15.prev = lx_unwind_top;
        lx_unwind_top = &_lx_u15;
        lx_gc_scope_push();
        if (lx_setjmp(_lx_u15.jb) != 0) {
            lx_panic_note(&_lx_rep);
            goto _lx_clean_15;
        }
        if (lx_core__str__core_matches_at(v_s, v_i, v_pat)) {
            lx_unwind_frame _lx_u14;
            _lx_u14.prev = lx_unwind_top;
            lx_unwind_top = &_lx_u14;
            lx_gc_scope_push();
            if (lx_setjmp(_lx_u14.jb) != 0) {
                lx_panic_note(&_lx_rep);
                goto _lx_clean_14;
            }
            lx_unwind_top = lx_unwind_top->prev;
            lx_unwind_top = lx_unwind_top->prev;
            lx_unwind_top = lx_unwind_top->prev;
            lx_gc_scope_pop();
            lx_gc_scope_pop();
            lx_gc_scope_pop();
            return v_i;
            _lx_clean_14:;
            lx_unwind_top = _lx_u14.prev;
            lx_gc_scope_pop();
            lx_cleanup_flush(&_lx_rep);
            LX_RETHROW_IF_PANICKING();
        }
        v_i = (v_i + 1);
        _lx_clean_15:;
        lx_unwind_top = _lx_u15.prev;
        lx_gc_scope_pop();
        lx_cleanup_flush(&_lx_rep);
        LX_RETHROW_IF_PANICKING();
    }
    lx_unwind_top = lx_unwind_top->prev;
    lx_gc_scope_pop();
    return (-1);
    _lx_clean_16:;
    lx_unwind_top = _lx_u16.prev;
    lx_gc_scope_pop();
    lx_cleanup_flush(&_lx_rep);
    LX_RETHROW_IF_PANICKING();
    lx_cleanup_flush(&_lx_rep);
    lx_unreachable_end();
}

static lx_tup_u32_i64 lx_core__str__core_utf8_decode(lx_str a0, int64_t a1) {
    lx_cleanup_report _lx_rep = {0};
    lx_str v_s = a0;
    lx_gc_push(&v_s, sizeof(v_s) / sizeof(void *));
    int64_t v_i = a1;
    lx_unwind_frame _lx_u28;
    _lx_u28.prev = lx_unwind_top;
    lx_unwind_top = &_lx_u28;
    lx_gc_scope_push();
    if (lx_setjmp(_lx_u28.jb) != 0) {
        lx_panic_note(&_lx_rep);
        goto _lx_clean_28;
    }
    int64_t v_n = ((int64_t)lx_str_len(v_s));
    uint32_t v_b0 = (((uint32_t)__extension__ ({ lx_str _sid17 = v_s; lx_str_at(_sid17, (int64_t)(v_i)); })) & 0xFF);
    if (v_b0 < 0x80) {
        lx_unwind_frame _lx_u18;
        _lx_u18.prev = lx_unwind_top;
        lx_unwind_top = &_lx_u18;
        lx_gc_scope_push();
        if (lx_setjmp(_lx_u18.jb) != 0) {
            lx_panic_note(&_lx_rep);
            goto _lx_clean_18;
        }
        lx_unwind_top = lx_unwind_top->prev;
        lx_unwind_top = lx_unwind_top->prev;
        lx_gc_scope_pop();
        lx_gc_scope_pop();
        return ((lx_tup_u32_i64){ .f0 = v_b0, .f1 = INT64_C(1) });
        _lx_clean_18:;
        lx_unwind_top = _lx_u18.prev;
        lx_gc_scope_pop();
        lx_cleanup_flush(&_lx_rep);
        LX_RETHROW_IF_PANICKING();
    }
    int64_t v_len = 0;
    if (v_b0 >= 0xF0) {
        lx_unwind_frame _lx_u19;
        _lx_u19.prev = lx_unwind_top;
        lx_unwind_top = &_lx_u19;
        lx_gc_scope_push();
        if (lx_setjmp(_lx_u19.jb) != 0) {
            lx_panic_note(&_lx_rep);
            goto _lx_clean_19;
        }
        v_len = 4;
        _lx_clean_19:;
        lx_unwind_top = _lx_u19.prev;
        lx_gc_scope_pop();
        lx_cleanup_flush(&_lx_rep);
        LX_RETHROW_IF_PANICKING();
    } else if (v_b0 >= 0xE0) {
        lx_unwind_frame _lx_u20;
        _lx_u20.prev = lx_unwind_top;
        lx_unwind_top = &_lx_u20;
        lx_gc_scope_push();
        if (lx_setjmp(_lx_u20.jb) != 0) {
            lx_panic_note(&_lx_rep);
            goto _lx_clean_20;
        }
        v_len = 3;
        _lx_clean_20:;
        lx_unwind_top = _lx_u20.prev;
        lx_gc_scope_pop();
        lx_cleanup_flush(&_lx_rep);
        LX_RETHROW_IF_PANICKING();
    } else if (v_b0 >= 0xC0) {
        lx_unwind_frame _lx_u21;
        _lx_u21.prev = lx_unwind_top;
        lx_unwind_top = &_lx_u21;
        lx_gc_scope_push();
        if (lx_setjmp(_lx_u21.jb) != 0) {
            lx_panic_note(&_lx_rep);
            goto _lx_clean_21;
        }
        v_len = 2;
        _lx_clean_21:;
        lx_unwind_top = _lx_u21.prev;
        lx_gc_scope_pop();
        lx_cleanup_flush(&_lx_rep);
        LX_RETHROW_IF_PANICKING();
    }
    if ((v_len == 0) || ((v_i + v_len) > v_n)) {
        lx_unwind_frame _lx_u22;
        _lx_u22.prev = lx_unwind_top;
        lx_unwind_top = &_lx_u22;
        lx_gc_scope_push();
        if (lx_setjmp(_lx_u22.jb) != 0) {
            lx_panic_note(&_lx_rep);
            goto _lx_clean_22;
        }
        lx_unwind_top = lx_unwind_top->prev;
        lx_unwind_top = lx_unwind_top->prev;
        lx_gc_scope_pop();
        lx_gc_scope_pop();
        return ((lx_tup_u32_i64){ .f0 = 0xFFFD, .f1 = INT64_C(1) });
        _lx_clean_22:;
        lx_unwind_top = _lx_u22.prev;
        lx_gc_scope_pop();
        lx_cleanup_flush(&_lx_rep);
        LX_RETHROW_IF_PANICKING();
    }
    uint32_t v_mask = 0x1F;
    if (v_len == 3) {
        lx_unwind_frame _lx_u23;
        _lx_u23.prev = lx_unwind_top;
        lx_unwind_top = &_lx_u23;
        lx_gc_scope_push();
        if (lx_setjmp(_lx_u23.jb) != 0) {
            lx_panic_note(&_lx_rep);
            goto _lx_clean_23;
        }
        v_mask = 0x0F;
        _lx_clean_23:;
        lx_unwind_top = _lx_u23.prev;
        lx_gc_scope_pop();
        lx_cleanup_flush(&_lx_rep);
        LX_RETHROW_IF_PANICKING();
    } else if (v_len == 4) {
        lx_unwind_frame _lx_u24;
        _lx_u24.prev = lx_unwind_top;
        lx_unwind_top = &_lx_u24;
        lx_gc_scope_push();
        if (lx_setjmp(_lx_u24.jb) != 0) {
            lx_panic_note(&_lx_rep);
            goto _lx_clean_24;
        }
        v_mask = 0x07;
        _lx_clean_24:;
        lx_unwind_top = _lx_u24.prev;
        lx_gc_scope_pop();
        lx_cleanup_flush(&_lx_rep);
        LX_RETHROW_IF_PANICKING();
    }
    uint32_t v_cp = (v_b0 & v_mask);
    int64_t v_k = 1;
    while (v_k < v_len) {
        lx_unwind_frame _lx_u27;
        _lx_u27.prev = lx_unwind_top;
        lx_unwind_top = &_lx_u27;
        lx_gc_scope_push();
        if (lx_setjmp(_lx_u27.jb) != 0) {
            lx_panic_note(&_lx_rep);
            goto _lx_clean_27;
        }
        uint32_t v_cc = (((uint32_t)__extension__ ({ lx_str _sid25 = v_s; lx_str_at(_sid25, (int64_t)((v_i + v_k))); })) & 0xFF);
        if ((v_cc & 0xC0) != 0x80) {
            lx_unwind_frame _lx_u26;
            _lx_u26.prev = lx_unwind_top;
            lx_unwind_top = &_lx_u26;
            lx_gc_scope_push();
            if (lx_setjmp(_lx_u26.jb) != 0) {
                lx_panic_note(&_lx_rep);
                goto _lx_clean_26;
            }
            lx_unwind_top = lx_unwind_top->prev;
            lx_unwind_top = lx_unwind_top->prev;
            lx_unwind_top = lx_unwind_top->prev;
            lx_gc_scope_pop();
            lx_gc_scope_pop();
            lx_gc_scope_pop();
            return ((lx_tup_u32_i64){ .f0 = 0xFFFD, .f1 = INT64_C(1) });
            _lx_clean_26:;
            lx_unwind_top = _lx_u26.prev;
            lx_gc_scope_pop();
            lx_cleanup_flush(&_lx_rep);
            LX_RETHROW_IF_PANICKING();
        }
        v_cp = ((v_cp << 6) | (v_cc & 0x3F));
        v_k = (v_k + 1);
        _lx_clean_27:;
        lx_unwind_top = _lx_u27.prev;
        lx_gc_scope_pop();
        lx_cleanup_flush(&_lx_rep);
        LX_RETHROW_IF_PANICKING();
    }
    lx_unwind_top = lx_unwind_top->prev;
    lx_gc_scope_pop();
    return ((lx_tup_u32_i64){ .f0 = v_cp, .f1 = v_len });
    _lx_clean_28:;
    lx_unwind_top = _lx_u28.prev;
    lx_gc_scope_pop();
    lx_cleanup_flush(&_lx_rep);
    LX_RETHROW_IF_PANICKING();
    lx_cleanup_flush(&_lx_rep);
    lx_unreachable_end();
}

static void lx_work(void) {
    lx_cleanup_report _lx_rep = {0};
    lx_unwind_frame _lx_u30;
    _lx_u30.prev = lx_unwind_top;
    lx_unwind_top = &_lx_u30;
    lx_gc_scope_push();
    if (lx_setjmp(_lx_u30.jb) != 0) {
        lx_panic_note(&_lx_rep);
        goto _lx_clean_30;
    }
    printf("%d\n", 7);
    _lx_clean_30:;
    lx_unwind_top = _lx_u30.prev;
    lx_gc_scope_pop();
    lx_cleanup_flush(&_lx_rep);
    LX_RETHROW_IF_PANICKING();
    lx_cleanup_flush(&_lx_rep);
}

static void lx_main(void) {
    lx_cleanup_report _lx_rep = {0};
    volatile unsigned char _lx_i1 = 0;
    lx_unwind_frame _lx_u34;
    _lx_u34.prev = lx_unwind_top;
    lx_unwind_top = &_lx_u34;
    lx_gc_scope_push();
    if (lx_setjmp(_lx_u34.jb) != 0) {
        lx_panic_note(&_lx_rep);
        goto _lx_clean_34;
    }
    (void)(__extension__ ({
    lx_task_group *_tg31 = lx_task_group_new();
    lx_task_group_enter(_tg31);
    __extension__ ({
    lx_gc_scope_push();
        lx_task_handle * v_h = __extension__ ({ lx_closure _st3 = __extension__ ({ lx_tenv_2 *e = (lx_tenv_2*)lx_gc_alloc(sizeof(lx_tenv_2));
    lx_gc_keep(e);
    e->_state = 0;
    e->_p0 = (void *)0;
    (lx_closure){ .fn = (void*)&lx_tsm_2, .env = e }; }); lx_task_handle *_h3 = lx_task_spawn(&_st3, 0, &lx_task_body_3, _tg31); _h3->tsm_env = (void *)_st3.env; _h3; });
        _lx_i1 = 1;
        ((void)lx_task_wait(v_h));
        lx_gc_scope_pop();
        printf("%d\n", 9);
        lx_gc_scope_push();
        if (_lx_i1) {
            _lx_i1 = 0;
            LX_GUARD(_lx_rep, 2, lx_task_handle_release(LX_RELOAD(v_h)););
        }
        lx_gc_scope_pop();
        lx_cleanup_flush(&_lx_rep);
        LX_RETHROW_IF_PANICKING();
});
    LX_GUARD(_lx_rep, 1, lx_task_group_end(_tg31););
}));
    _lx_clean_34:;
    lx_unwind_top = _lx_u34.prev;
    lx_gc_scope_pop();
    lx_cleanup_flush(&_lx_rep);
    LX_RETHROW_IF_PANICKING();
    lx_cleanup_flush(&_lx_rep);
    lx_cleanup_spill(&_lx_rep);
}

static bool lx_impl_char_is_ascii(char v_self) {
    lx_cleanup_report _lx_rep = {0};
    lx_unwind_frame _lx_u35;
    _lx_u35.prev = lx_unwind_top;
    lx_unwind_top = &_lx_u35;
    lx_gc_scope_push();
    if (lx_setjmp(_lx_u35.jb) != 0) {
        lx_panic_note(&_lx_rep);
        goto _lx_clean_35;
    }
    lx_unwind_top = lx_unwind_top->prev;
    lx_gc_scope_pop();
    return ((((uint32_t)v_self) & 0xFF) < 128);
    _lx_clean_35:;
    lx_unwind_top = _lx_u35.prev;
    lx_gc_scope_pop();
    lx_cleanup_flush(&_lx_rep);
    LX_RETHROW_IF_PANICKING();
    lx_cleanup_flush(&_lx_rep);
    lx_unreachable_end();
}

static bool lx_impl_char_is_ascii_digit(char v_self) {
    lx_cleanup_report _lx_rep = {0};
    lx_unwind_frame _lx_u36;
    _lx_u36.prev = lx_unwind_top;
    lx_unwind_top = &_lx_u36;
    lx_gc_scope_push();
    if (lx_setjmp(_lx_u36.jb) != 0) {
        lx_panic_note(&_lx_rep);
        goto _lx_clean_36;
    }
    uint32_t v_b = (((uint32_t)v_self) & 0xFF);
    lx_unwind_top = lx_unwind_top->prev;
    lx_gc_scope_pop();
    return ((v_b >= 48) && (v_b <= 57));
    _lx_clean_36:;
    lx_unwind_top = _lx_u36.prev;
    lx_gc_scope_pop();
    lx_cleanup_flush(&_lx_rep);
    LX_RETHROW_IF_PANICKING();
    lx_cleanup_flush(&_lx_rep);
    lx_unreachable_end();
}

static bool lx_impl_char_is_ascii_lowercase(char v_self) {
    lx_cleanup_report _lx_rep = {0};
    lx_unwind_frame _lx_u37;
    _lx_u37.prev = lx_unwind_top;
    lx_unwind_top = &_lx_u37;
    lx_gc_scope_push();
    if (lx_setjmp(_lx_u37.jb) != 0) {
        lx_panic_note(&_lx_rep);
        goto _lx_clean_37;
    }
    uint32_t v_b = (((uint32_t)v_self) & 0xFF);
    lx_unwind_top = lx_unwind_top->prev;
    lx_gc_scope_pop();
    return ((v_b >= 97) && (v_b <= 122));
    _lx_clean_37:;
    lx_unwind_top = _lx_u37.prev;
    lx_gc_scope_pop();
    lx_cleanup_flush(&_lx_rep);
    LX_RETHROW_IF_PANICKING();
    lx_cleanup_flush(&_lx_rep);
    lx_unreachable_end();
}

static bool lx_impl_char_is_ascii_uppercase(char v_self) {
    lx_cleanup_report _lx_rep = {0};
    lx_unwind_frame _lx_u38;
    _lx_u38.prev = lx_unwind_top;
    lx_unwind_top = &_lx_u38;
    lx_gc_scope_push();
    if (lx_setjmp(_lx_u38.jb) != 0) {
        lx_panic_note(&_lx_rep);
        goto _lx_clean_38;
    }
    uint32_t v_b = (((uint32_t)v_self) & 0xFF);
    lx_unwind_top = lx_unwind_top->prev;
    lx_gc_scope_pop();
    return ((v_b >= 65) && (v_b <= 90));
    _lx_clean_38:;
    lx_unwind_top = _lx_u38.prev;
    lx_gc_scope_pop();
    lx_cleanup_flush(&_lx_rep);
    LX_RETHROW_IF_PANICKING();
    lx_cleanup_flush(&_lx_rep);
    lx_unreachable_end();
}

static bool lx_impl_char_is_ascii_alphabetic(char v_self) {
    lx_cleanup_report _lx_rep = {0};
    lx_unwind_frame _lx_u39;
    _lx_u39.prev = lx_unwind_top;
    lx_unwind_top = &_lx_u39;
    lx_gc_scope_push();
    if (lx_setjmp(_lx_u39.jb) != 0) {
        lx_panic_note(&_lx_rep);
        goto _lx_clean_39;
    }
    lx_unwind_top = lx_unwind_top->prev;
    lx_gc_scope_pop();
    return (lx_impl_char_is_ascii_uppercase(v_self) || lx_impl_char_is_ascii_lowercase(v_self));
    _lx_clean_39:;
    lx_unwind_top = _lx_u39.prev;
    lx_gc_scope_pop();
    lx_cleanup_flush(&_lx_rep);
    LX_RETHROW_IF_PANICKING();
    lx_cleanup_flush(&_lx_rep);
    lx_unreachable_end();
}

static bool lx_impl_char_is_ascii_alphanumeric(char v_self) {
    lx_cleanup_report _lx_rep = {0};
    lx_unwind_frame _lx_u40;
    _lx_u40.prev = lx_unwind_top;
    lx_unwind_top = &_lx_u40;
    lx_gc_scope_push();
    if (lx_setjmp(_lx_u40.jb) != 0) {
        lx_panic_note(&_lx_rep);
        goto _lx_clean_40;
    }
    lx_unwind_top = lx_unwind_top->prev;
    lx_gc_scope_pop();
    return (lx_impl_char_is_ascii_digit(v_self) || lx_impl_char_is_ascii_alphabetic(v_self));
    _lx_clean_40:;
    lx_unwind_top = _lx_u40.prev;
    lx_gc_scope_pop();
    lx_cleanup_flush(&_lx_rep);
    LX_RETHROW_IF_PANICKING();
    lx_cleanup_flush(&_lx_rep);
    lx_unreachable_end();
}

static bool lx_impl_char_is_ascii_whitespace(char v_self) {
    lx_cleanup_report _lx_rep = {0};
    lx_unwind_frame _lx_u41;
    _lx_u41.prev = lx_unwind_top;
    lx_unwind_top = &_lx_u41;
    lx_gc_scope_push();
    if (lx_setjmp(_lx_u41.jb) != 0) {
        lx_panic_note(&_lx_rep);
        goto _lx_clean_41;
    }
    lx_unwind_top = lx_unwind_top->prev;
    lx_gc_scope_pop();
    return lx_core__char__core_char_is_ws_byte((((uint32_t)v_self) & 0xFF));
    _lx_clean_41:;
    lx_unwind_top = _lx_u41.prev;
    lx_gc_scope_pop();
    lx_cleanup_flush(&_lx_rep);
    LX_RETHROW_IF_PANICKING();
    lx_cleanup_flush(&_lx_rep);
    lx_unreachable_end();
}

static char lx_impl_char_to_ascii_lower(char v_self) {
    lx_cleanup_report _lx_rep = {0};
    lx_unwind_frame _lx_u43;
    _lx_u43.prev = lx_unwind_top;
    lx_unwind_top = &_lx_u43;
    lx_gc_scope_push();
    if (lx_setjmp(_lx_u43.jb) != 0) {
        lx_panic_note(&_lx_rep);
        goto _lx_clean_43;
    }
    uint32_t v_b = (((uint32_t)v_self) & 0xFF);
    if ((v_b >= 65) && (v_b <= 90)) {
        lx_unwind_frame _lx_u42;
        _lx_u42.prev = lx_unwind_top;
        lx_unwind_top = &_lx_u42;
        lx_gc_scope_push();
        if (lx_setjmp(_lx_u42.jb) != 0) {
            lx_panic_note(&_lx_rep);
            goto _lx_clean_42;
        }
        lx_unwind_top = lx_unwind_top->prev;
        lx_unwind_top = lx_unwind_top->prev;
        lx_gc_scope_pop();
        lx_gc_scope_pop();
        return ((char)(v_b + 32));
        _lx_clean_42:;
        lx_unwind_top = _lx_u42.prev;
        lx_gc_scope_pop();
        lx_cleanup_flush(&_lx_rep);
        LX_RETHROW_IF_PANICKING();
    }
    lx_unwind_top = lx_unwind_top->prev;
    lx_gc_scope_pop();
    return v_self;
    _lx_clean_43:;
    lx_unwind_top = _lx_u43.prev;
    lx_gc_scope_pop();
    lx_cleanup_flush(&_lx_rep);
    LX_RETHROW_IF_PANICKING();
    lx_cleanup_flush(&_lx_rep);
    lx_unreachable_end();
}

static char lx_impl_char_to_ascii_upper(char v_self) {
    lx_cleanup_report _lx_rep = {0};
    lx_unwind_frame _lx_u45;
    _lx_u45.prev = lx_unwind_top;
    lx_unwind_top = &_lx_u45;
    lx_gc_scope_push();
    if (lx_setjmp(_lx_u45.jb) != 0) {
        lx_panic_note(&_lx_rep);
        goto _lx_clean_45;
    }
    uint32_t v_b = (((uint32_t)v_self) & 0xFF);
    if ((v_b >= 97) && (v_b <= 122)) {
        lx_unwind_frame _lx_u44;
        _lx_u44.prev = lx_unwind_top;
        lx_unwind_top = &_lx_u44;
        lx_gc_scope_push();
        if (lx_setjmp(_lx_u44.jb) != 0) {
            lx_panic_note(&_lx_rep);
            goto _lx_clean_44;
        }
        lx_unwind_top = lx_unwind_top->prev;
        lx_unwind_top = lx_unwind_top->prev;
        lx_gc_scope_pop();
        lx_gc_scope_pop();
        return ((char)(v_b - 32));
        _lx_clean_44:;
        lx_unwind_top = _lx_u44.prev;
        lx_gc_scope_pop();
        lx_cleanup_flush(&_lx_rep);
        LX_RETHROW_IF_PANICKING();
    }
    lx_unwind_top = lx_unwind_top->prev;
    lx_gc_scope_pop();
    return v_self;
    _lx_clean_45:;
    lx_unwind_top = _lx_u45.prev;
    lx_gc_scope_pop();
    lx_cleanup_flush(&_lx_rep);
    LX_RETHROW_IF_PANICKING();
    lx_cleanup_flush(&_lx_rep);
    lx_unreachable_end();
}

static Option__u32 lx_impl_char_to_digit(char v_self, uint32_t a0) {
    lx_cleanup_report _lx_rep = {0};
    uint32_t v_radix = a0;
    lx_unwind_frame _lx_u51;
    _lx_u51.prev = lx_unwind_top;
    lx_unwind_top = &_lx_u51;
    lx_gc_scope_push();
    if (lx_setjmp(_lx_u51.jb) != 0) {
        lx_panic_note(&_lx_rep);
        goto _lx_clean_51;
    }
    uint32_t v_b = (((uint32_t)v_self) & 0xFF);
    uint32_t v_v = 0;
    bool v_known = true;
    if ((v_b >= 48) && (v_b <= 57)) {
        lx_unwind_frame _lx_u46;
        _lx_u46.prev = lx_unwind_top;
        lx_unwind_top = &_lx_u46;
        lx_gc_scope_push();
        if (lx_setjmp(_lx_u46.jb) != 0) {
            lx_panic_note(&_lx_rep);
            goto _lx_clean_46;
        }
        v_v = (v_b - 48);
        _lx_clean_46:;
        lx_unwind_top = _lx_u46.prev;
        lx_gc_scope_pop();
        lx_cleanup_flush(&_lx_rep);
        LX_RETHROW_IF_PANICKING();
    } else if ((v_b >= 97) && (v_b <= 122)) {
        lx_unwind_frame _lx_u47;
        _lx_u47.prev = lx_unwind_top;
        lx_unwind_top = &_lx_u47;
        lx_gc_scope_push();
        if (lx_setjmp(_lx_u47.jb) != 0) {
            lx_panic_note(&_lx_rep);
            goto _lx_clean_47;
        }
        v_v = (v_b - 87);
        _lx_clean_47:;
        lx_unwind_top = _lx_u47.prev;
        lx_gc_scope_pop();
        lx_cleanup_flush(&_lx_rep);
        LX_RETHROW_IF_PANICKING();
    } else if ((v_b >= 65) && (v_b <= 90)) {
        lx_unwind_frame _lx_u48;
        _lx_u48.prev = lx_unwind_top;
        lx_unwind_top = &_lx_u48;
        lx_gc_scope_push();
        if (lx_setjmp(_lx_u48.jb) != 0) {
            lx_panic_note(&_lx_rep);
            goto _lx_clean_48;
        }
        v_v = (v_b - 55);
        _lx_clean_48:;
        lx_unwind_top = _lx_u48.prev;
        lx_gc_scope_pop();
        lx_cleanup_flush(&_lx_rep);
        LX_RETHROW_IF_PANICKING();
    } else {
        lx_unwind_frame _lx_u49;
        _lx_u49.prev = lx_unwind_top;
        lx_unwind_top = &_lx_u49;
        lx_gc_scope_push();
        if (lx_setjmp(_lx_u49.jb) != 0) {
            lx_panic_note(&_lx_rep);
            goto _lx_clean_49;
        }
        v_known = false;
        _lx_clean_49:;
        lx_unwind_top = _lx_u49.prev;
        lx_gc_scope_pop();
        lx_cleanup_flush(&_lx_rep);
        LX_RETHROW_IF_PANICKING();
    }
    if (((!v_known) || (v_radix == 0)) || (v_v >= v_radix)) {
        lx_unwind_frame _lx_u50;
        _lx_u50.prev = lx_unwind_top;
        lx_unwind_top = &_lx_u50;
        lx_gc_scope_push();
        if (lx_setjmp(_lx_u50.jb) != 0) {
            lx_panic_note(&_lx_rep);
            goto _lx_clean_50;
        }
        lx_unwind_top = lx_unwind_top->prev;
        lx_unwind_top = lx_unwind_top->prev;
        lx_gc_scope_pop();
        lx_gc_scope_pop();
        return ((Option__u32){ .tag = 1 });
        _lx_clean_50:;
        lx_unwind_top = _lx_u50.prev;
        lx_gc_scope_pop();
        lx_cleanup_flush(&_lx_rep);
        LX_RETHROW_IF_PANICKING();
    }
    lx_unwind_top = lx_unwind_top->prev;
    lx_gc_scope_pop();
    return ((Option__u32){ .tag = 0, .u.Some = { .f0 = v_v } });
    _lx_clean_51:;
    lx_unwind_top = _lx_u51.prev;
    lx_gc_scope_pop();
    lx_cleanup_flush(&_lx_rep);
    LX_RETHROW_IF_PANICKING();
    lx_cleanup_flush(&_lx_rep);
    lx_unreachable_end();
}

static core__ord__Ordering core__ord__Ordering_reverse(const core__ord__Ordering *v_self) {
    lx_cleanup_report _lx_rep = {0};
    lx_unwind_frame _lx_u52;
    _lx_u52.prev = lx_unwind_top;
    lx_unwind_top = &_lx_u52;
    lx_gc_scope_push();
    if (lx_setjmp(_lx_u52.jb) != 0) {
        lx_panic_note(&_lx_rep);
        goto _lx_clean_52;
    }
    lx_unwind_top = lx_unwind_top->prev;
    lx_gc_scope_pop();
    return __extension__ ({
    core__ord__Ordering m_scrut = (*v_self);
    core__ord__Ordering m_val;
    switch (m_scrut.tag) {
        case 0: {
            m_val = ((core__ord__Ordering){ .tag = 2 });
            break;
        }
        case 1: {
            m_val = ((core__ord__Ordering){ .tag = 1 });
            break;
        }
        case 2: {
            m_val = ((core__ord__Ordering){ .tag = 0 });
            break;
        }
        default: break;
    }
    m_val;
});
    _lx_clean_52:;
    lx_unwind_top = _lx_u52.prev;
    lx_gc_scope_pop();
    lx_cleanup_flush(&_lx_rep);
    LX_RETHROW_IF_PANICKING();
    lx_cleanup_flush(&_lx_rep);
    lx_unreachable_end();
}

static bool core__ord__Ordering_is_lt(const core__ord__Ordering *v_self) {
    lx_cleanup_report _lx_rep = {0};
    lx_unwind_frame _lx_u53;
    _lx_u53.prev = lx_unwind_top;
    lx_unwind_top = &_lx_u53;
    lx_gc_scope_push();
    if (lx_setjmp(_lx_u53.jb) != 0) {
        lx_panic_note(&_lx_rep);
        goto _lx_clean_53;
    }
    lx_unwind_top = lx_unwind_top->prev;
    lx_gc_scope_pop();
    return __extension__ ({
    core__ord__Ordering m_scrut = (*v_self);
    bool m_val;
    switch (m_scrut.tag) {
        case 0: {
            m_val = true;
            break;
        }
        default: {
m_val = false;
        }
    }
    m_val;
});
    _lx_clean_53:;
    lx_unwind_top = _lx_u53.prev;
    lx_gc_scope_pop();
    lx_cleanup_flush(&_lx_rep);
    LX_RETHROW_IF_PANICKING();
    lx_cleanup_flush(&_lx_rep);
    lx_unreachable_end();
}

static bool core__ord__Ordering_is_eq(const core__ord__Ordering *v_self) {
    lx_cleanup_report _lx_rep = {0};
    lx_unwind_frame _lx_u54;
    _lx_u54.prev = lx_unwind_top;
    lx_unwind_top = &_lx_u54;
    lx_gc_scope_push();
    if (lx_setjmp(_lx_u54.jb) != 0) {
        lx_panic_note(&_lx_rep);
        goto _lx_clean_54;
    }
    lx_unwind_top = lx_unwind_top->prev;
    lx_gc_scope_pop();
    return __extension__ ({
    core__ord__Ordering m_scrut = (*v_self);
    bool m_val;
    switch (m_scrut.tag) {
        case 1: {
            m_val = true;
            break;
        }
        default: {
m_val = false;
        }
    }
    m_val;
});
    _lx_clean_54:;
    lx_unwind_top = _lx_u54.prev;
    lx_gc_scope_pop();
    lx_cleanup_flush(&_lx_rep);
    LX_RETHROW_IF_PANICKING();
    lx_cleanup_flush(&_lx_rep);
    lx_unreachable_end();
}

static bool core__ord__Ordering_is_gt(const core__ord__Ordering *v_self) {
    lx_cleanup_report _lx_rep = {0};
    lx_unwind_frame _lx_u55;
    _lx_u55.prev = lx_unwind_top;
    lx_unwind_top = &_lx_u55;
    lx_gc_scope_push();
    if (lx_setjmp(_lx_u55.jb) != 0) {
        lx_panic_note(&_lx_rep);
        goto _lx_clean_55;
    }
    lx_unwind_top = lx_unwind_top->prev;
    lx_gc_scope_pop();
    return __extension__ ({
    core__ord__Ordering m_scrut = (*v_self);
    bool m_val;
    switch (m_scrut.tag) {
        case 2: {
            m_val = true;
            break;
        }
        default: {
m_val = false;
        }
    }
    m_val;
});
    _lx_clean_55:;
    lx_unwind_top = _lx_u55.prev;
    lx_gc_scope_pop();
    lx_cleanup_flush(&_lx_rep);
    LX_RETHROW_IF_PANICKING();
    lx_cleanup_flush(&_lx_rep);
    lx_unreachable_end();
}

static core__ord__Ordering core__ord__Ordering_then(const core__ord__Ordering *v_self, core__ord__Ordering a0) {
    lx_cleanup_report _lx_rep = {0};
    core__ord__Ordering v_other = a0;
    lx_unwind_frame _lx_u56;
    _lx_u56.prev = lx_unwind_top;
    lx_unwind_top = &_lx_u56;
    lx_gc_scope_push();
    if (lx_setjmp(_lx_u56.jb) != 0) {
        lx_panic_note(&_lx_rep);
        goto _lx_clean_56;
    }
    lx_unwind_top = lx_unwind_top->prev;
    lx_gc_scope_pop();
    return __extension__ ({
    core__ord__Ordering m_scrut = (*v_self);
    core__ord__Ordering m_val;
    switch (m_scrut.tag) {
        case 1: {
            m_val = v_other;
            break;
        }
        case 0: {
            m_val = ((core__ord__Ordering){ .tag = 0 });
            break;
        }
        case 2: {
            m_val = ((core__ord__Ordering){ .tag = 2 });
            break;
        }
        default: break;
    }
    m_val;
});
    _lx_clean_56:;
    lx_unwind_top = _lx_u56.prev;
    lx_gc_scope_pop();
    lx_cleanup_flush(&_lx_rep);
    LX_RETHROW_IF_PANICKING();
    lx_cleanup_flush(&_lx_rep);
    lx_unreachable_end();
}

static core__ord__Ordering core__ord__Ordering_then_with(const core__ord__Ordering *v_self, lx_closure a0) {
    lx_cleanup_report _lx_rep = {0};
    lx_closure v_f = a0;
    lx_gc_push(&v_f, sizeof(v_f) / sizeof(void *));
    lx_unwind_frame _lx_u57;
    _lx_u57.prev = lx_unwind_top;
    lx_unwind_top = &_lx_u57;
    lx_gc_scope_push();
    if (lx_setjmp(_lx_u57.jb) != 0) {
        lx_panic_note(&_lx_rep);
        goto _lx_clean_57;
    }
    lx_unwind_top = lx_unwind_top->prev;
    lx_gc_scope_pop();
    return __extension__ ({
    core__ord__Ordering m_scrut = (*v_self);
    core__ord__Ordering m_val;
    switch (m_scrut.tag) {
        case 1: {
            m_val = (((core__ord__Ordering (*)(void*))v_f.fn)(v_f.env));
            break;
        }
        case 0: {
            m_val = ((core__ord__Ordering){ .tag = 0 });
            break;
        }
        case 2: {
            m_val = ((core__ord__Ordering){ .tag = 2 });
            break;
        }
        default: break;
    }
    m_val;
});
    _lx_clean_57:;
    lx_unwind_top = _lx_u57.prev;
    lx_gc_scope_pop();
    lx_cleanup_flush(&_lx_rep);
    LX_RETHROW_IF_PANICKING();
    lx_cleanup_flush(&_lx_rep);
    lx_unreachable_end();
}

static core__ord__Ordering lx_impl_i32_cmp(int32_t v_self, const int32_t * a0) {
    lx_cleanup_report _lx_rep = {0};
    const int32_t * v_other = a0;
    lx_gc_push(&v_other, sizeof(v_other) / sizeof(void *));
    lx_unwind_frame _lx_u60;
    _lx_u60.prev = lx_unwind_top;
    lx_unwind_top = &_lx_u60;
    lx_gc_scope_push();
    if (lx_setjmp(_lx_u60.jb) != 0) {
        lx_panic_note(&_lx_rep);
        goto _lx_clean_60;
    }
    if (v_self < (*v_other)) {
        lx_unwind_frame _lx_u58;
        _lx_u58.prev = lx_unwind_top;
        lx_unwind_top = &_lx_u58;
        lx_gc_scope_push();
        if (lx_setjmp(_lx_u58.jb) != 0) {
            lx_panic_note(&_lx_rep);
            goto _lx_clean_58;
        }
        lx_unwind_top = lx_unwind_top->prev;
        lx_unwind_top = lx_unwind_top->prev;
        lx_gc_scope_pop();
        lx_gc_scope_pop();
        return ((core__ord__Ordering){ .tag = 0 });
        _lx_clean_58:;
        lx_unwind_top = _lx_u58.prev;
        lx_gc_scope_pop();
        lx_cleanup_flush(&_lx_rep);
        LX_RETHROW_IF_PANICKING();
    }
    if (v_self > (*v_other)) {
        lx_unwind_frame _lx_u59;
        _lx_u59.prev = lx_unwind_top;
        lx_unwind_top = &_lx_u59;
        lx_gc_scope_push();
        if (lx_setjmp(_lx_u59.jb) != 0) {
            lx_panic_note(&_lx_rep);
            goto _lx_clean_59;
        }
        lx_unwind_top = lx_unwind_top->prev;
        lx_unwind_top = lx_unwind_top->prev;
        lx_gc_scope_pop();
        lx_gc_scope_pop();
        return ((core__ord__Ordering){ .tag = 2 });
        _lx_clean_59:;
        lx_unwind_top = _lx_u59.prev;
        lx_gc_scope_pop();
        lx_cleanup_flush(&_lx_rep);
        LX_RETHROW_IF_PANICKING();
    }
    lx_unwind_top = lx_unwind_top->prev;
    lx_gc_scope_pop();
    return ((core__ord__Ordering){ .tag = 1 });
    _lx_clean_60:;
    lx_unwind_top = _lx_u60.prev;
    lx_gc_scope_pop();
    lx_cleanup_flush(&_lx_rep);
    LX_RETHROW_IF_PANICKING();
    lx_cleanup_flush(&_lx_rep);
    lx_unreachable_end();
}

static core__ord__Ordering lx_impl_u32_cmp(uint32_t v_self, const uint32_t * a0) {
    lx_cleanup_report _lx_rep = {0};
    const uint32_t * v_other = a0;
    lx_gc_push(&v_other, sizeof(v_other) / sizeof(void *));
    lx_unwind_frame _lx_u63;
    _lx_u63.prev = lx_unwind_top;
    lx_unwind_top = &_lx_u63;
    lx_gc_scope_push();
    if (lx_setjmp(_lx_u63.jb) != 0) {
        lx_panic_note(&_lx_rep);
        goto _lx_clean_63;
    }
    if (v_self < (*v_other)) {
        lx_unwind_frame _lx_u61;
        _lx_u61.prev = lx_unwind_top;
        lx_unwind_top = &_lx_u61;
        lx_gc_scope_push();
        if (lx_setjmp(_lx_u61.jb) != 0) {
            lx_panic_note(&_lx_rep);
            goto _lx_clean_61;
        }
        lx_unwind_top = lx_unwind_top->prev;
        lx_unwind_top = lx_unwind_top->prev;
        lx_gc_scope_pop();
        lx_gc_scope_pop();
        return ((core__ord__Ordering){ .tag = 0 });
        _lx_clean_61:;
        lx_unwind_top = _lx_u61.prev;
        lx_gc_scope_pop();
        lx_cleanup_flush(&_lx_rep);
        LX_RETHROW_IF_PANICKING();
    }
    if (v_self > (*v_other)) {
        lx_unwind_frame _lx_u62;
        _lx_u62.prev = lx_unwind_top;
        lx_unwind_top = &_lx_u62;
        lx_gc_scope_push();
        if (lx_setjmp(_lx_u62.jb) != 0) {
            lx_panic_note(&_lx_rep);
            goto _lx_clean_62;
        }
        lx_unwind_top = lx_unwind_top->prev;
        lx_unwind_top = lx_unwind_top->prev;
        lx_gc_scope_pop();
        lx_gc_scope_pop();
        return ((core__ord__Ordering){ .tag = 2 });
        _lx_clean_62:;
        lx_unwind_top = _lx_u62.prev;
        lx_gc_scope_pop();
        lx_cleanup_flush(&_lx_rep);
        LX_RETHROW_IF_PANICKING();
    }
    lx_unwind_top = lx_unwind_top->prev;
    lx_gc_scope_pop();
    return ((core__ord__Ordering){ .tag = 1 });
    _lx_clean_63:;
    lx_unwind_top = _lx_u63.prev;
    lx_gc_scope_pop();
    lx_cleanup_flush(&_lx_rep);
    LX_RETHROW_IF_PANICKING();
    lx_cleanup_flush(&_lx_rep);
    lx_unreachable_end();
}

static core__ord__Ordering lx_impl_i64_cmp(int64_t v_self, const int64_t * a0) {
    lx_cleanup_report _lx_rep = {0};
    const int64_t * v_other = a0;
    lx_gc_push(&v_other, sizeof(v_other) / sizeof(void *));
    lx_unwind_frame _lx_u66;
    _lx_u66.prev = lx_unwind_top;
    lx_unwind_top = &_lx_u66;
    lx_gc_scope_push();
    if (lx_setjmp(_lx_u66.jb) != 0) {
        lx_panic_note(&_lx_rep);
        goto _lx_clean_66;
    }
    if (v_self < (*v_other)) {
        lx_unwind_frame _lx_u64;
        _lx_u64.prev = lx_unwind_top;
        lx_unwind_top = &_lx_u64;
        lx_gc_scope_push();
        if (lx_setjmp(_lx_u64.jb) != 0) {
            lx_panic_note(&_lx_rep);
            goto _lx_clean_64;
        }
        lx_unwind_top = lx_unwind_top->prev;
        lx_unwind_top = lx_unwind_top->prev;
        lx_gc_scope_pop();
        lx_gc_scope_pop();
        return ((core__ord__Ordering){ .tag = 0 });
        _lx_clean_64:;
        lx_unwind_top = _lx_u64.prev;
        lx_gc_scope_pop();
        lx_cleanup_flush(&_lx_rep);
        LX_RETHROW_IF_PANICKING();
    }
    if (v_self > (*v_other)) {
        lx_unwind_frame _lx_u65;
        _lx_u65.prev = lx_unwind_top;
        lx_unwind_top = &_lx_u65;
        lx_gc_scope_push();
        if (lx_setjmp(_lx_u65.jb) != 0) {
            lx_panic_note(&_lx_rep);
            goto _lx_clean_65;
        }
        lx_unwind_top = lx_unwind_top->prev;
        lx_unwind_top = lx_unwind_top->prev;
        lx_gc_scope_pop();
        lx_gc_scope_pop();
        return ((core__ord__Ordering){ .tag = 2 });
        _lx_clean_65:;
        lx_unwind_top = _lx_u65.prev;
        lx_gc_scope_pop();
        lx_cleanup_flush(&_lx_rep);
        LX_RETHROW_IF_PANICKING();
    }
    lx_unwind_top = lx_unwind_top->prev;
    lx_gc_scope_pop();
    return ((core__ord__Ordering){ .tag = 1 });
    _lx_clean_66:;
    lx_unwind_top = _lx_u66.prev;
    lx_gc_scope_pop();
    lx_cleanup_flush(&_lx_rep);
    LX_RETHROW_IF_PANICKING();
    lx_cleanup_flush(&_lx_rep);
    lx_unreachable_end();
}

static core__ord__Ordering lx_impl_f64_cmp(double v_self, const double * a0) {
    lx_cleanup_report _lx_rep = {0};
    const double * v_other = a0;
    lx_gc_push(&v_other, sizeof(v_other) / sizeof(void *));
    lx_unwind_frame _lx_u69;
    _lx_u69.prev = lx_unwind_top;
    lx_unwind_top = &_lx_u69;
    lx_gc_scope_push();
    if (lx_setjmp(_lx_u69.jb) != 0) {
        lx_panic_note(&_lx_rep);
        goto _lx_clean_69;
    }
    if (v_self < (*v_other)) {
        lx_unwind_frame _lx_u67;
        _lx_u67.prev = lx_unwind_top;
        lx_unwind_top = &_lx_u67;
        lx_gc_scope_push();
        if (lx_setjmp(_lx_u67.jb) != 0) {
            lx_panic_note(&_lx_rep);
            goto _lx_clean_67;
        }
        lx_unwind_top = lx_unwind_top->prev;
        lx_unwind_top = lx_unwind_top->prev;
        lx_gc_scope_pop();
        lx_gc_scope_pop();
        return ((core__ord__Ordering){ .tag = 0 });
        _lx_clean_67:;
        lx_unwind_top = _lx_u67.prev;
        lx_gc_scope_pop();
        lx_cleanup_flush(&_lx_rep);
        LX_RETHROW_IF_PANICKING();
    }
    if (v_self > (*v_other)) {
        lx_unwind_frame _lx_u68;
        _lx_u68.prev = lx_unwind_top;
        lx_unwind_top = &_lx_u68;
        lx_gc_scope_push();
        if (lx_setjmp(_lx_u68.jb) != 0) {
            lx_panic_note(&_lx_rep);
            goto _lx_clean_68;
        }
        lx_unwind_top = lx_unwind_top->prev;
        lx_unwind_top = lx_unwind_top->prev;
        lx_gc_scope_pop();
        lx_gc_scope_pop();
        return ((core__ord__Ordering){ .tag = 2 });
        _lx_clean_68:;
        lx_unwind_top = _lx_u68.prev;
        lx_gc_scope_pop();
        lx_cleanup_flush(&_lx_rep);
        LX_RETHROW_IF_PANICKING();
    }
    lx_unwind_top = lx_unwind_top->prev;
    lx_gc_scope_pop();
    return ((core__ord__Ordering){ .tag = 1 });
    _lx_clean_69:;
    lx_unwind_top = _lx_u69.prev;
    lx_gc_scope_pop();
    lx_cleanup_flush(&_lx_rep);
    LX_RETHROW_IF_PANICKING();
    lx_cleanup_flush(&_lx_rep);
    lx_unreachable_end();
}

static core__ord__Ordering lx_impl_char_cmp(char v_self, const char * a0) {
    lx_cleanup_report _lx_rep = {0};
    const char * v_other = a0;
    lx_gc_push(&v_other, sizeof(v_other) / sizeof(void *));
    lx_unwind_frame _lx_u72;
    _lx_u72.prev = lx_unwind_top;
    lx_unwind_top = &_lx_u72;
    lx_gc_scope_push();
    if (lx_setjmp(_lx_u72.jb) != 0) {
        lx_panic_note(&_lx_rep);
        goto _lx_clean_72;
    }
    if (v_self < (*v_other)) {
        lx_unwind_frame _lx_u70;
        _lx_u70.prev = lx_unwind_top;
        lx_unwind_top = &_lx_u70;
        lx_gc_scope_push();
        if (lx_setjmp(_lx_u70.jb) != 0) {
            lx_panic_note(&_lx_rep);
            goto _lx_clean_70;
        }
        lx_unwind_top = lx_unwind_top->prev;
        lx_unwind_top = lx_unwind_top->prev;
        lx_gc_scope_pop();
        lx_gc_scope_pop();
        return ((core__ord__Ordering){ .tag = 0 });
        _lx_clean_70:;
        lx_unwind_top = _lx_u70.prev;
        lx_gc_scope_pop();
        lx_cleanup_flush(&_lx_rep);
        LX_RETHROW_IF_PANICKING();
    }
    if (v_self > (*v_other)) {
        lx_unwind_frame _lx_u71;
        _lx_u71.prev = lx_unwind_top;
        lx_unwind_top = &_lx_u71;
        lx_gc_scope_push();
        if (lx_setjmp(_lx_u71.jb) != 0) {
            lx_panic_note(&_lx_rep);
            goto _lx_clean_71;
        }
        lx_unwind_top = lx_unwind_top->prev;
        lx_unwind_top = lx_unwind_top->prev;
        lx_gc_scope_pop();
        lx_gc_scope_pop();
        return ((core__ord__Ordering){ .tag = 2 });
        _lx_clean_71:;
        lx_unwind_top = _lx_u71.prev;
        lx_gc_scope_pop();
        lx_cleanup_flush(&_lx_rep);
        LX_RETHROW_IF_PANICKING();
    }
    lx_unwind_top = lx_unwind_top->prev;
    lx_gc_scope_pop();
    return ((core__ord__Ordering){ .tag = 1 });
    _lx_clean_72:;
    lx_unwind_top = _lx_u72.prev;
    lx_gc_scope_pop();
    lx_cleanup_flush(&_lx_rep);
    LX_RETHROW_IF_PANICKING();
    lx_cleanup_flush(&_lx_rep);
    lx_unreachable_end();
}

static core__ord__Ordering lx_impl_bool_cmp(bool v_self, const bool * a0) {
    lx_cleanup_report _lx_rep = {0};
    const bool * v_other = a0;
    lx_gc_push(&v_other, sizeof(v_other) / sizeof(void *));
    lx_unwind_frame _lx_u75;
    _lx_u75.prev = lx_unwind_top;
    lx_unwind_top = &_lx_u75;
    lx_gc_scope_push();
    if (lx_setjmp(_lx_u75.jb) != 0) {
        lx_panic_note(&_lx_rep);
        goto _lx_clean_75;
    }
    if (v_self < (*v_other)) {
        lx_unwind_frame _lx_u73;
        _lx_u73.prev = lx_unwind_top;
        lx_unwind_top = &_lx_u73;
        lx_gc_scope_push();
        if (lx_setjmp(_lx_u73.jb) != 0) {
            lx_panic_note(&_lx_rep);
            goto _lx_clean_73;
        }
        lx_unwind_top = lx_unwind_top->prev;
        lx_unwind_top = lx_unwind_top->prev;
        lx_gc_scope_pop();
        lx_gc_scope_pop();
        return ((core__ord__Ordering){ .tag = 0 });
        _lx_clean_73:;
        lx_unwind_top = _lx_u73.prev;
        lx_gc_scope_pop();
        lx_cleanup_flush(&_lx_rep);
        LX_RETHROW_IF_PANICKING();
    }
    if (v_self > (*v_other)) {
        lx_unwind_frame _lx_u74;
        _lx_u74.prev = lx_unwind_top;
        lx_unwind_top = &_lx_u74;
        lx_gc_scope_push();
        if (lx_setjmp(_lx_u74.jb) != 0) {
            lx_panic_note(&_lx_rep);
            goto _lx_clean_74;
        }
        lx_unwind_top = lx_unwind_top->prev;
        lx_unwind_top = lx_unwind_top->prev;
        lx_gc_scope_pop();
        lx_gc_scope_pop();
        return ((core__ord__Ordering){ .tag = 2 });
        _lx_clean_74:;
        lx_unwind_top = _lx_u74.prev;
        lx_gc_scope_pop();
        lx_cleanup_flush(&_lx_rep);
        LX_RETHROW_IF_PANICKING();
    }
    lx_unwind_top = lx_unwind_top->prev;
    lx_gc_scope_pop();
    return ((core__ord__Ordering){ .tag = 1 });
    _lx_clean_75:;
    lx_unwind_top = _lx_u75.prev;
    lx_gc_scope_pop();
    lx_cleanup_flush(&_lx_rep);
    LX_RETHROW_IF_PANICKING();
    lx_cleanup_flush(&_lx_rep);
    lx_unreachable_end();
}

static core__ord__Ordering lx_impl_str_cmp(lx_str v_self, const lx_str * a0) {
    lx_cleanup_report _lx_rep = {0};
    const lx_str * v_other = a0;
    lx_gc_push(&v_other, sizeof(v_other) / sizeof(void *));
    lx_unwind_frame _lx_u78;
    _lx_u78.prev = lx_unwind_top;
    lx_unwind_top = &_lx_u78;
    lx_gc_scope_push();
    if (lx_setjmp(_lx_u78.jb) != 0) {
        lx_panic_note(&_lx_rep);
        goto _lx_clean_78;
    }
    if (lx_str_cmp(v_self, (*v_other)) < 0) {
        lx_unwind_frame _lx_u76;
        _lx_u76.prev = lx_unwind_top;
        lx_unwind_top = &_lx_u76;
        lx_gc_scope_push();
        if (lx_setjmp(_lx_u76.jb) != 0) {
            lx_panic_note(&_lx_rep);
            goto _lx_clean_76;
        }
        lx_unwind_top = lx_unwind_top->prev;
        lx_unwind_top = lx_unwind_top->prev;
        lx_gc_scope_pop();
        lx_gc_scope_pop();
        return ((core__ord__Ordering){ .tag = 0 });
        _lx_clean_76:;
        lx_unwind_top = _lx_u76.prev;
        lx_gc_scope_pop();
        lx_cleanup_flush(&_lx_rep);
        LX_RETHROW_IF_PANICKING();
    }
    if (lx_str_cmp(v_self, (*v_other)) > 0) {
        lx_unwind_frame _lx_u77;
        _lx_u77.prev = lx_unwind_top;
        lx_unwind_top = &_lx_u77;
        lx_gc_scope_push();
        if (lx_setjmp(_lx_u77.jb) != 0) {
            lx_panic_note(&_lx_rep);
            goto _lx_clean_77;
        }
        lx_unwind_top = lx_unwind_top->prev;
        lx_unwind_top = lx_unwind_top->prev;
        lx_gc_scope_pop();
        lx_gc_scope_pop();
        return ((core__ord__Ordering){ .tag = 2 });
        _lx_clean_77:;
        lx_unwind_top = _lx_u77.prev;
        lx_gc_scope_pop();
        lx_cleanup_flush(&_lx_rep);
        LX_RETHROW_IF_PANICKING();
    }
    lx_unwind_top = lx_unwind_top->prev;
    lx_gc_scope_pop();
    return ((core__ord__Ordering){ .tag = 1 });
    _lx_clean_78:;
    lx_unwind_top = _lx_u78.prev;
    lx_gc_scope_pop();
    lx_cleanup_flush(&_lx_rep);
    LX_RETHROW_IF_PANICKING();
    lx_cleanup_flush(&_lx_rep);
    lx_unreachable_end();
}

static lx_vec_u32 lx_impl_str_chars(lx_str v_self) {
    lx_cleanup_report _lx_rep = {0};
    lx_unwind_frame _lx_u81;
    _lx_u81.prev = lx_unwind_top;
    lx_unwind_top = &_lx_u81;
    lx_gc_scope_push();
    if (lx_setjmp(_lx_u81.jb) != 0) {
        lx_panic_note(&_lx_rep);
        goto _lx_clean_81;
    }
    lx_vec_u32 v_out = lx_vec_u32_new();
    lx_gc_push(&v_out, sizeof(v_out) / sizeof(void *));
    int64_t v_n = ((int64_t)lx_str_len(v_self));
    int64_t v_i = 0;
    while (v_i < v_n) {
        lx_unwind_frame _lx_u80;
        _lx_u80.prev = lx_unwind_top;
        lx_unwind_top = &_lx_u80;
        lx_gc_scope_push();
        if (lx_setjmp(_lx_u80.jb) != 0) {
            lx_panic_note(&_lx_rep);
            goto _lx_clean_80;
        }
        lx_tup_u32_i64 __tup80 = lx_core__str__core_utf8_decode(v_self, v_i);
        uint32_t v_cp = (__tup80).f0;
        int64_t v_step = (__tup80).f1;
        lx_vec_u32_push(&v_out, v_cp);
        v_i = (v_i + v_step);
        _lx_clean_80:;
        lx_unwind_top = _lx_u80.prev;
        lx_gc_scope_pop();
        lx_cleanup_flush(&_lx_rep);
        LX_RETHROW_IF_PANICKING();
    }
    lx_unwind_top = lx_unwind_top->prev;
    lx_gc_scope_pop();
    return v_out;
    _lx_clean_81:;
    lx_unwind_top = _lx_u81.prev;
    lx_gc_scope_pop();
    lx_cleanup_flush(&_lx_rep);
    LX_RETHROW_IF_PANICKING();
    lx_cleanup_flush(&_lx_rep);
    lx_unreachable_end();
}

static lx_vec_s lx_impl_str_lines(lx_str v_self) {
    lx_cleanup_report _lx_rep = {0};
    lx_unwind_frame _lx_u89;
    _lx_u89.prev = lx_unwind_top;
    lx_unwind_top = &_lx_u89;
    lx_gc_scope_push();
    if (lx_setjmp(_lx_u89.jb) != 0) {
        lx_panic_note(&_lx_rep);
        goto _lx_clean_89;
    }
    lx_vec_s v_out = lx_vec_s_new();
    lx_gc_push(&v_out, sizeof(v_out) / sizeof(void *));
    int64_t v_n = ((int64_t)lx_str_len(v_self));
    int64_t v_i = 0;
    int64_t v_start = 0;
    while (v_i <= v_n) {
        lx_unwind_frame _lx_u88;
        _lx_u88.prev = lx_unwind_top;
        lx_unwind_top = &_lx_u88;
        lx_gc_scope_push();
        if (lx_setjmp(_lx_u88.jb) != 0) {
            lx_panic_note(&_lx_rep);
            goto _lx_clean_88;
        }
        if ((v_i == v_n) || (__extension__ ({ lx_str _sid82 = v_self; lx_str_at(_sid82, (int64_t)(v_i)); }) == '\n')) {
            lx_unwind_frame _lx_u87;
            _lx_u87.prev = lx_unwind_top;
            lx_unwind_top = &_lx_u87;
            lx_gc_scope_push();
            if (lx_setjmp(_lx_u87.jb) != 0) {
                lx_panic_note(&_lx_rep);
                goto _lx_clean_87;
            }
            int64_t v_end = v_i;
            if ((v_end > v_start) && (__extension__ ({ lx_str _sid83 = v_self; lx_str_at(_sid83, (int64_t)((v_end - 1))); }) == '\r')) {
                lx_unwind_frame _lx_u84;
                _lx_u84.prev = lx_unwind_top;
                lx_unwind_top = &_lx_u84;
                lx_gc_scope_push();
                if (lx_setjmp(_lx_u84.jb) != 0) {
                    lx_panic_note(&_lx_rep);
                    goto _lx_clean_84;
                }
                v_end = (v_end - 1);
                _lx_clean_84:;
                lx_unwind_top = _lx_u84.prev;
                lx_gc_scope_pop();
                lx_cleanup_flush(&_lx_rep);
                LX_RETHROW_IF_PANICKING();
            }
            if ((v_i < v_n) || (v_end > v_start)) {
                lx_unwind_frame _lx_u86;
                _lx_u86.prev = lx_unwind_top;
                lx_unwind_top = &_lx_u86;
                lx_gc_scope_push();
                if (lx_setjmp(_lx_u86.jb) != 0) {
                    lx_panic_note(&_lx_rep);
                    goto _lx_clean_86;
                }
                lx_vec_s_push(&v_out, __extension__ ({ lx_str _ss85 = v_self; lx_str_slice(_ss85, (int64_t)(v_start), (int64_t)(v_end)); }));
                _lx_clean_86:;
                lx_unwind_top = _lx_u86.prev;
                lx_gc_scope_pop();
                lx_cleanup_flush(&_lx_rep);
                LX_RETHROW_IF_PANICKING();
            }
            v_start = (v_i + 1);
            _lx_clean_87:;
            lx_unwind_top = _lx_u87.prev;
            lx_gc_scope_pop();
            lx_cleanup_flush(&_lx_rep);
            LX_RETHROW_IF_PANICKING();
        }
        v_i = (v_i + 1);
        _lx_clean_88:;
        lx_unwind_top = _lx_u88.prev;
        lx_gc_scope_pop();
        lx_cleanup_flush(&_lx_rep);
        LX_RETHROW_IF_PANICKING();
    }
    lx_unwind_top = lx_unwind_top->prev;
    lx_gc_scope_pop();
    return v_out;
    _lx_clean_89:;
    lx_unwind_top = _lx_u89.prev;
    lx_gc_scope_pop();
    lx_cleanup_flush(&_lx_rep);
    LX_RETHROW_IF_PANICKING();
    lx_cleanup_flush(&_lx_rep);
    lx_unreachable_end();
}

static lx_vec_s lx_impl_str_split(lx_str v_self, lx_str a0) {
    lx_cleanup_report _lx_rep = {0};
    lx_str v_sep = a0;
    lx_gc_push(&v_sep, sizeof(v_sep) / sizeof(void *));
    lx_unwind_frame _lx_u97;
    _lx_u97.prev = lx_unwind_top;
    lx_unwind_top = &_lx_u97;
    lx_gc_scope_push();
    if (lx_setjmp(_lx_u97.jb) != 0) {
        lx_panic_note(&_lx_rep);
        goto _lx_clean_97;
    }
    lx_vec_s v_out = lx_vec_s_new();
    lx_gc_push(&v_out, sizeof(v_out) / sizeof(void *));
    int64_t v_n = ((int64_t)lx_str_len(v_self));
    int64_t v_m = ((int64_t)lx_str_len(v_sep));
    if (v_m == 0) {
        lx_unwind_frame _lx_u90;
        _lx_u90.prev = lx_unwind_top;
        lx_unwind_top = &_lx_u90;
        lx_gc_scope_push();
        if (lx_setjmp(_lx_u90.jb) != 0) {
            lx_panic_note(&_lx_rep);
            goto _lx_clean_90;
        }
        lx_vec_s_push(&v_out, v_self);
        _lx_clean_90:;
        lx_unwind_top = _lx_u90.prev;
        lx_gc_scope_pop();
        lx_cleanup_flush(&_lx_rep);
        LX_RETHROW_IF_PANICKING();
    } else {
        lx_unwind_frame _lx_u96;
        _lx_u96.prev = lx_unwind_top;
        lx_unwind_top = &_lx_u96;
        lx_gc_scope_push();
        if (lx_setjmp(_lx_u96.jb) != 0) {
            lx_panic_note(&_lx_rep);
            goto _lx_clean_96;
        }
        int64_t v_i = 0;
        bool v_done = false;
        while ((v_i <= v_n) && (!v_done)) {
            lx_unwind_frame _lx_u95;
            _lx_u95.prev = lx_unwind_top;
            lx_unwind_top = &_lx_u95;
            lx_gc_scope_push();
            if (lx_setjmp(_lx_u95.jb) != 0) {
                lx_panic_note(&_lx_rep);
                goto _lx_clean_95;
            }
            lx_str v_rest = __extension__ ({ lx_str _ss91 = v_self; lx_str_slice(_ss91, (int64_t)(v_i), (int64_t)(v_n)); });
            lx_gc_push(&v_rest, sizeof(v_rest) / sizeof(void *));
            int64_t v_j = lx_core__str__core_index_of(v_rest, v_sep);
            if (v_j < 0) {
                lx_unwind_frame _lx_u92;
                _lx_u92.prev = lx_unwind_top;
                lx_unwind_top = &_lx_u92;
                lx_gc_scope_push();
                if (lx_setjmp(_lx_u92.jb) != 0) {
                    lx_panic_note(&_lx_rep);
                    goto _lx_clean_92;
                }
                lx_vec_s_push(&v_out, v_rest);
                v_done = true;
                _lx_clean_92:;
                lx_unwind_top = _lx_u92.prev;
                lx_gc_scope_pop();
                lx_cleanup_flush(&_lx_rep);
                LX_RETHROW_IF_PANICKING();
            } else {
                lx_unwind_frame _lx_u94;
                _lx_u94.prev = lx_unwind_top;
                lx_unwind_top = &_lx_u94;
                lx_gc_scope_push();
                if (lx_setjmp(_lx_u94.jb) != 0) {
                    lx_panic_note(&_lx_rep);
                    goto _lx_clean_94;
                }
                lx_vec_s_push(&v_out, __extension__ ({ lx_str _ss93 = v_self; lx_str_slice(_ss93, (int64_t)(v_i), (int64_t)((v_i + v_j))); }));
                v_i = ((v_i + v_j) + v_m);
                _lx_clean_94:;
                lx_unwind_top = _lx_u94.prev;
                lx_gc_scope_pop();
                lx_cleanup_flush(&_lx_rep);
                LX_RETHROW_IF_PANICKING();
            }
            _lx_clean_95:;
            lx_unwind_top = _lx_u95.prev;
            lx_gc_scope_pop();
            lx_cleanup_flush(&_lx_rep);
            LX_RETHROW_IF_PANICKING();
        }
        _lx_clean_96:;
        lx_unwind_top = _lx_u96.prev;
        lx_gc_scope_pop();
        lx_cleanup_flush(&_lx_rep);
        LX_RETHROW_IF_PANICKING();
    }
    lx_unwind_top = lx_unwind_top->prev;
    lx_gc_scope_pop();
    return v_out;
    _lx_clean_97:;
    lx_unwind_top = _lx_u97.prev;
    lx_gc_scope_pop();
    lx_cleanup_flush(&_lx_rep);
    LX_RETHROW_IF_PANICKING();
    lx_cleanup_flush(&_lx_rep);
    lx_unreachable_end();
}

static Option__ts_s lx_impl_str_split_once(lx_str v_self, lx_str a0) {
    lx_cleanup_report _lx_rep = {0};
    lx_str v_sep = a0;
    lx_gc_push(&v_sep, sizeof(v_sep) / sizeof(void *));
    lx_unwind_frame _lx_u101;
    _lx_u101.prev = lx_unwind_top;
    lx_unwind_top = &_lx_u101;
    lx_gc_scope_push();
    if (lx_setjmp(_lx_u101.jb) != 0) {
        lx_panic_note(&_lx_rep);
        goto _lx_clean_101;
    }
    int64_t v_i = lx_core__str__core_index_of(v_self, v_sep);
    if (v_i < 0) {
        lx_unwind_frame _lx_u98;
        _lx_u98.prev = lx_unwind_top;
        lx_unwind_top = &_lx_u98;
        lx_gc_scope_push();
        if (lx_setjmp(_lx_u98.jb) != 0) {
            lx_panic_note(&_lx_rep);
            goto _lx_clean_98;
        }
        lx_unwind_top = lx_unwind_top->prev;
        lx_unwind_top = lx_unwind_top->prev;
        lx_gc_scope_pop();
        lx_gc_scope_pop();
        return ((Option__ts_s){ .tag = 1 });
        _lx_clean_98:;
        lx_unwind_top = _lx_u98.prev;
        lx_gc_scope_pop();
        lx_cleanup_flush(&_lx_rep);
        LX_RETHROW_IF_PANICKING();
    }
    int64_t v_n = ((int64_t)lx_str_len(v_self));
    int64_t v_m = ((int64_t)lx_str_len(v_sep));
    lx_unwind_top = lx_unwind_top->prev;
    lx_gc_scope_pop();
    return ((Option__ts_s){ .tag = 0, .u.Some = { .f0 = ((lx_tup_s_s){ .f0 = __extension__ ({ lx_str _ss99 = v_self; lx_str_slice(_ss99, (int64_t)(0), (int64_t)(v_i)); }), .f1 = __extension__ ({ lx_str _ss100 = v_self; lx_str_slice(_ss100, (int64_t)((v_i + v_m)), (int64_t)(v_n)); }) }) } });
    _lx_clean_101:;
    lx_unwind_top = _lx_u101.prev;
    lx_gc_scope_pop();
    lx_cleanup_flush(&_lx_rep);
    LX_RETHROW_IF_PANICKING();
    lx_cleanup_flush(&_lx_rep);
    lx_unreachable_end();
}

static Option__ts_s lx_impl_str_rsplit_once(lx_str v_self, lx_str a0) {
    lx_cleanup_report _lx_rep = {0};
    lx_str v_sep = a0;
    lx_gc_push(&v_sep, sizeof(v_sep) / sizeof(void *));
    lx_unwind_frame _lx_u105;
    _lx_u105.prev = lx_unwind_top;
    lx_unwind_top = &_lx_u105;
    lx_gc_scope_push();
    if (lx_setjmp(_lx_u105.jb) != 0) {
        lx_panic_note(&_lx_rep);
        goto _lx_clean_105;
    }
    int64_t v_i = lx_impl_str_rindex_of(v_self, v_sep);
    if (v_i < 0) {
        lx_unwind_frame _lx_u102;
        _lx_u102.prev = lx_unwind_top;
        lx_unwind_top = &_lx_u102;
        lx_gc_scope_push();
        if (lx_setjmp(_lx_u102.jb) != 0) {
            lx_panic_note(&_lx_rep);
            goto _lx_clean_102;
        }
        lx_unwind_top = lx_unwind_top->prev;
        lx_unwind_top = lx_unwind_top->prev;
        lx_gc_scope_pop();
        lx_gc_scope_pop();
        return ((Option__ts_s){ .tag = 1 });
        _lx_clean_102:;
        lx_unwind_top = _lx_u102.prev;
        lx_gc_scope_pop();
        lx_cleanup_flush(&_lx_rep);
        LX_RETHROW_IF_PANICKING();
    }
    int64_t v_n = ((int64_t)lx_str_len(v_self));
    int64_t v_m = ((int64_t)lx_str_len(v_sep));
    lx_unwind_top = lx_unwind_top->prev;
    lx_gc_scope_pop();
    return ((Option__ts_s){ .tag = 0, .u.Some = { .f0 = ((lx_tup_s_s){ .f0 = __extension__ ({ lx_str _ss103 = v_self; lx_str_slice(_ss103, (int64_t)(0), (int64_t)(v_i)); }), .f1 = __extension__ ({ lx_str _ss104 = v_self; lx_str_slice(_ss104, (int64_t)((v_i + v_m)), (int64_t)(v_n)); }) }) } });
    _lx_clean_105:;
    lx_unwind_top = _lx_u105.prev;
    lx_gc_scope_pop();
    lx_cleanup_flush(&_lx_rep);
    LX_RETHROW_IF_PANICKING();
    lx_cleanup_flush(&_lx_rep);
    lx_unreachable_end();
}

static lx_vec_s lx_impl_str_splitn(lx_str v_self, int64_t a0, lx_str a1) {
    lx_cleanup_report _lx_rep = {0};
    int64_t v_count = a0;
    lx_str v_sep = a1;
    lx_gc_push(&v_sep, sizeof(v_sep) / sizeof(void *));
    lx_unwind_frame _lx_u117;
    _lx_u117.prev = lx_unwind_top;
    lx_unwind_top = &_lx_u117;
    lx_gc_scope_push();
    if (lx_setjmp(_lx_u117.jb) != 0) {
        lx_panic_note(&_lx_rep);
        goto _lx_clean_117;
    }
    lx_vec_s v_out = lx_vec_s_new();
    lx_gc_push(&v_out, sizeof(v_out) / sizeof(void *));
    int64_t v_n = ((int64_t)lx_str_len(v_self));
    int64_t v_m = ((int64_t)lx_str_len(v_sep));
    int64_t v_total = ((int64_t)v_count);
    if (v_total > 0) {
        lx_unwind_frame _lx_u116;
        _lx_u116.prev = lx_unwind_top;
        lx_unwind_top = &_lx_u116;
        lx_gc_scope_push();
        if (lx_setjmp(_lx_u116.jb) != 0) {
            lx_panic_note(&_lx_rep);
            goto _lx_clean_116;
        }
        if (v_m == 0) {
            lx_unwind_frame _lx_u106;
            _lx_u106.prev = lx_unwind_top;
            lx_unwind_top = &_lx_u106;
            lx_gc_scope_push();
            if (lx_setjmp(_lx_u106.jb) != 0) {
                lx_panic_note(&_lx_rep);
                goto _lx_clean_106;
            }
            lx_vec_s_push(&v_out, v_self);
            _lx_clean_106:;
            lx_unwind_top = _lx_u106.prev;
            lx_gc_scope_pop();
            lx_cleanup_flush(&_lx_rep);
            LX_RETHROW_IF_PANICKING();
        } else {
            lx_unwind_frame _lx_u115;
            _lx_u115.prev = lx_unwind_top;
            lx_unwind_top = &_lx_u115;
            lx_gc_scope_push();
            if (lx_setjmp(_lx_u115.jb) != 0) {
                lx_panic_note(&_lx_rep);
                goto _lx_clean_115;
            }
            int64_t v_left = v_total;
            int64_t v_i = 0;
            bool v_done = false;
            while ((v_i <= v_n) && (!v_done)) {
                lx_unwind_frame _lx_u114;
                _lx_u114.prev = lx_unwind_top;
                lx_unwind_top = &_lx_u114;
                lx_gc_scope_push();
                if (lx_setjmp(_lx_u114.jb) != 0) {
                    lx_panic_note(&_lx_rep);
                    goto _lx_clean_114;
                }
                if (v_left <= 1) {
                    lx_unwind_frame _lx_u108;
                    _lx_u108.prev = lx_unwind_top;
                    lx_unwind_top = &_lx_u108;
                    lx_gc_scope_push();
                    if (lx_setjmp(_lx_u108.jb) != 0) {
                        lx_panic_note(&_lx_rep);
                        goto _lx_clean_108;
                    }
                    lx_vec_s_push(&v_out, __extension__ ({ lx_str _ss107 = v_self; lx_str_slice(_ss107, (int64_t)(v_i), (int64_t)(v_n)); }));
                    v_done = true;
                    _lx_clean_108:;
                    lx_unwind_top = _lx_u108.prev;
                    lx_gc_scope_pop();
                    lx_cleanup_flush(&_lx_rep);
                    LX_RETHROW_IF_PANICKING();
                } else {
                    lx_unwind_frame _lx_u113;
                    _lx_u113.prev = lx_unwind_top;
                    lx_unwind_top = &_lx_u113;
                    lx_gc_scope_push();
                    if (lx_setjmp(_lx_u113.jb) != 0) {
                        lx_panic_note(&_lx_rep);
                        goto _lx_clean_113;
                    }
                    lx_str v_rest = __extension__ ({ lx_str _ss109 = v_self; lx_str_slice(_ss109, (int64_t)(v_i), (int64_t)(v_n)); });
                    lx_gc_push(&v_rest, sizeof(v_rest) / sizeof(void *));
                    int64_t v_j = lx_core__str__core_index_of(v_rest, v_sep);
                    if (v_j < 0) {
                        lx_unwind_frame _lx_u110;
                        _lx_u110.prev = lx_unwind_top;
                        lx_unwind_top = &_lx_u110;
                        lx_gc_scope_push();
                        if (lx_setjmp(_lx_u110.jb) != 0) {
                            lx_panic_note(&_lx_rep);
                            goto _lx_clean_110;
                        }
                        lx_vec_s_push(&v_out, v_rest);
                        v_done = true;
                        _lx_clean_110:;
                        lx_unwind_top = _lx_u110.prev;
                        lx_gc_scope_pop();
                        lx_cleanup_flush(&_lx_rep);
                        LX_RETHROW_IF_PANICKING();
                    } else {
                        lx_unwind_frame _lx_u112;
                        _lx_u112.prev = lx_unwind_top;
                        lx_unwind_top = &_lx_u112;
                        lx_gc_scope_push();
                        if (lx_setjmp(_lx_u112.jb) != 0) {
                            lx_panic_note(&_lx_rep);
                            goto _lx_clean_112;
                        }
                        lx_vec_s_push(&v_out, __extension__ ({ lx_str _ss111 = v_self; lx_str_slice(_ss111, (int64_t)(v_i), (int64_t)((v_i + v_j))); }));
                        v_i = ((v_i + v_j) + v_m);
                        v_left = (v_left - 1);
                        _lx_clean_112:;
                        lx_unwind_top = _lx_u112.prev;
                        lx_gc_scope_pop();
                        lx_cleanup_flush(&_lx_rep);
                        LX_RETHROW_IF_PANICKING();
                    }
                    _lx_clean_113:;
                    lx_unwind_top = _lx_u113.prev;
                    lx_gc_scope_pop();
                    lx_cleanup_flush(&_lx_rep);
                    LX_RETHROW_IF_PANICKING();
                }
                _lx_clean_114:;
                lx_unwind_top = _lx_u114.prev;
                lx_gc_scope_pop();
                lx_cleanup_flush(&_lx_rep);
                LX_RETHROW_IF_PANICKING();
            }
            _lx_clean_115:;
            lx_unwind_top = _lx_u115.prev;
            lx_gc_scope_pop();
            lx_cleanup_flush(&_lx_rep);
            LX_RETHROW_IF_PANICKING();
        }
        _lx_clean_116:;
        lx_unwind_top = _lx_u116.prev;
        lx_gc_scope_pop();
        lx_cleanup_flush(&_lx_rep);
        LX_RETHROW_IF_PANICKING();
    }
    lx_unwind_top = lx_unwind_top->prev;
    lx_gc_scope_pop();
    return v_out;
    _lx_clean_117:;
    lx_unwind_top = _lx_u117.prev;
    lx_gc_scope_pop();
    lx_cleanup_flush(&_lx_rep);
    LX_RETHROW_IF_PANICKING();
    lx_cleanup_flush(&_lx_rep);
    lx_unreachable_end();
}

static lx_str lx_impl_str_trim_matches(lx_str v_self, lx_closure a0) {
    lx_cleanup_report _lx_rep = {0};
    lx_closure v_f = a0;
    lx_gc_push(&v_f, sizeof(v_f) / sizeof(void *));
    lx_unwind_frame _lx_u123;
    _lx_u123.prev = lx_unwind_top;
    lx_unwind_top = &_lx_u123;
    lx_gc_scope_push();
    if (lx_setjmp(_lx_u123.jb) != 0) {
        lx_panic_note(&_lx_rep);
        goto _lx_clean_123;
    }
    int64_t v_n = ((int64_t)lx_str_len(v_self));
    int64_t v_lo = 0;
    while ((v_lo < v_n) && (((bool (*)(void*, char))v_f.fn)(v_f.env, __extension__ ({ lx_str _sid118 = v_self; lx_str_at(_sid118, (int64_t)(v_lo)); })))) {
        lx_unwind_frame _lx_u119;
        _lx_u119.prev = lx_unwind_top;
        lx_unwind_top = &_lx_u119;
        lx_gc_scope_push();
        if (lx_setjmp(_lx_u119.jb) != 0) {
            lx_panic_note(&_lx_rep);
            goto _lx_clean_119;
        }
        v_lo = (v_lo + 1);
        _lx_clean_119:;
        lx_unwind_top = _lx_u119.prev;
        lx_gc_scope_pop();
        lx_cleanup_flush(&_lx_rep);
        LX_RETHROW_IF_PANICKING();
    }
    int64_t v_hi = v_n;
    while ((v_hi > v_lo) && (((bool (*)(void*, char))v_f.fn)(v_f.env, __extension__ ({ lx_str _sid120 = v_self; lx_str_at(_sid120, (int64_t)((v_hi - 1))); })))) {
        lx_unwind_frame _lx_u121;
        _lx_u121.prev = lx_unwind_top;
        lx_unwind_top = &_lx_u121;
        lx_gc_scope_push();
        if (lx_setjmp(_lx_u121.jb) != 0) {
            lx_panic_note(&_lx_rep);
            goto _lx_clean_121;
        }
        v_hi = (v_hi - 1);
        _lx_clean_121:;
        lx_unwind_top = _lx_u121.prev;
        lx_gc_scope_pop();
        lx_cleanup_flush(&_lx_rep);
        LX_RETHROW_IF_PANICKING();
    }
    lx_unwind_top = lx_unwind_top->prev;
    lx_gc_scope_pop();
    return __extension__ ({ lx_str _ss122 = v_self; lx_str_slice(_ss122, (int64_t)(v_lo), (int64_t)(v_hi)); });
    _lx_clean_123:;
    lx_unwind_top = _lx_u123.prev;
    lx_gc_scope_pop();
    lx_cleanup_flush(&_lx_rep);
    LX_RETHROW_IF_PANICKING();
    lx_cleanup_flush(&_lx_rep);
    lx_unreachable_end();
}

static lx_str lx_impl_str_trim_start_matches(lx_str v_self, lx_closure a0) {
    lx_cleanup_report _lx_rep = {0};
    lx_closure v_f = a0;
    lx_gc_push(&v_f, sizeof(v_f) / sizeof(void *));
    lx_unwind_frame _lx_u127;
    _lx_u127.prev = lx_unwind_top;
    lx_unwind_top = &_lx_u127;
    lx_gc_scope_push();
    if (lx_setjmp(_lx_u127.jb) != 0) {
        lx_panic_note(&_lx_rep);
        goto _lx_clean_127;
    }
    int64_t v_n = ((int64_t)lx_str_len(v_self));
    int64_t v_lo = 0;
    while ((v_lo < v_n) && (((bool (*)(void*, char))v_f.fn)(v_f.env, __extension__ ({ lx_str _sid124 = v_self; lx_str_at(_sid124, (int64_t)(v_lo)); })))) {
        lx_unwind_frame _lx_u125;
        _lx_u125.prev = lx_unwind_top;
        lx_unwind_top = &_lx_u125;
        lx_gc_scope_push();
        if (lx_setjmp(_lx_u125.jb) != 0) {
            lx_panic_note(&_lx_rep);
            goto _lx_clean_125;
        }
        v_lo = (v_lo + 1);
        _lx_clean_125:;
        lx_unwind_top = _lx_u125.prev;
        lx_gc_scope_pop();
        lx_cleanup_flush(&_lx_rep);
        LX_RETHROW_IF_PANICKING();
    }
    lx_unwind_top = lx_unwind_top->prev;
    lx_gc_scope_pop();
    return __extension__ ({ lx_str _ss126 = v_self; lx_str_slice(_ss126, (int64_t)(v_lo), (int64_t)(v_n)); });
    _lx_clean_127:;
    lx_unwind_top = _lx_u127.prev;
    lx_gc_scope_pop();
    lx_cleanup_flush(&_lx_rep);
    LX_RETHROW_IF_PANICKING();
    lx_cleanup_flush(&_lx_rep);
    lx_unreachable_end();
}

static lx_str lx_impl_str_trim_end_matches(lx_str v_self, lx_closure a0) {
    lx_cleanup_report _lx_rep = {0};
    lx_closure v_f = a0;
    lx_gc_push(&v_f, sizeof(v_f) / sizeof(void *));
    lx_unwind_frame _lx_u131;
    _lx_u131.prev = lx_unwind_top;
    lx_unwind_top = &_lx_u131;
    lx_gc_scope_push();
    if (lx_setjmp(_lx_u131.jb) != 0) {
        lx_panic_note(&_lx_rep);
        goto _lx_clean_131;
    }
    int64_t v_n = ((int64_t)lx_str_len(v_self));
    int64_t v_hi = v_n;
    while ((v_hi > 0) && (((bool (*)(void*, char))v_f.fn)(v_f.env, __extension__ ({ lx_str _sid128 = v_self; lx_str_at(_sid128, (int64_t)((v_hi - 1))); })))) {
        lx_unwind_frame _lx_u129;
        _lx_u129.prev = lx_unwind_top;
        lx_unwind_top = &_lx_u129;
        lx_gc_scope_push();
        if (lx_setjmp(_lx_u129.jb) != 0) {
            lx_panic_note(&_lx_rep);
            goto _lx_clean_129;
        }
        v_hi = (v_hi - 1);
        _lx_clean_129:;
        lx_unwind_top = _lx_u129.prev;
        lx_gc_scope_pop();
        lx_cleanup_flush(&_lx_rep);
        LX_RETHROW_IF_PANICKING();
    }
    lx_unwind_top = lx_unwind_top->prev;
    lx_gc_scope_pop();
    return __extension__ ({ lx_str _ss130 = v_self; lx_str_slice(_ss130, (int64_t)(0), (int64_t)(v_hi)); });
    _lx_clean_131:;
    lx_unwind_top = _lx_u131.prev;
    lx_gc_scope_pop();
    lx_cleanup_flush(&_lx_rep);
    LX_RETHROW_IF_PANICKING();
    lx_cleanup_flush(&_lx_rep);
    lx_unreachable_end();
}

static lx_str lx_impl_str_trim_start(lx_str v_self) {
    lx_cleanup_report _lx_rep = {0};
    lx_unwind_frame _lx_u135;
    _lx_u135.prev = lx_unwind_top;
    lx_unwind_top = &_lx_u135;
    lx_gc_scope_push();
    if (lx_setjmp(_lx_u135.jb) != 0) {
        lx_panic_note(&_lx_rep);
        goto _lx_clean_135;
    }
    int64_t v_n = ((int64_t)lx_str_len(v_self));
    int64_t v_lo = 0;
    while ((v_lo < v_n) && lx_core__str__core_is_ws(__extension__ ({ lx_str _sid132 = v_self; lx_str_at(_sid132, (int64_t)(v_lo)); }))) {
        lx_unwind_frame _lx_u133;
        _lx_u133.prev = lx_unwind_top;
        lx_unwind_top = &_lx_u133;
        lx_gc_scope_push();
        if (lx_setjmp(_lx_u133.jb) != 0) {
            lx_panic_note(&_lx_rep);
            goto _lx_clean_133;
        }
        v_lo = (v_lo + 1);
        _lx_clean_133:;
        lx_unwind_top = _lx_u133.prev;
        lx_gc_scope_pop();
        lx_cleanup_flush(&_lx_rep);
        LX_RETHROW_IF_PANICKING();
    }
    lx_unwind_top = lx_unwind_top->prev;
    lx_gc_scope_pop();
    return __extension__ ({ lx_str _ss134 = v_self; lx_str_slice(_ss134, (int64_t)(v_lo), (int64_t)(v_n)); });
    _lx_clean_135:;
    lx_unwind_top = _lx_u135.prev;
    lx_gc_scope_pop();
    lx_cleanup_flush(&_lx_rep);
    LX_RETHROW_IF_PANICKING();
    lx_cleanup_flush(&_lx_rep);
    lx_unreachable_end();
}

static lx_str lx_impl_str_trim_end(lx_str v_self) {
    lx_cleanup_report _lx_rep = {0};
    lx_unwind_frame _lx_u139;
    _lx_u139.prev = lx_unwind_top;
    lx_unwind_top = &_lx_u139;
    lx_gc_scope_push();
    if (lx_setjmp(_lx_u139.jb) != 0) {
        lx_panic_note(&_lx_rep);
        goto _lx_clean_139;
    }
    int64_t v_n = ((int64_t)lx_str_len(v_self));
    int64_t v_hi = v_n;
    while ((v_hi > 0) && lx_core__str__core_is_ws(__extension__ ({ lx_str _sid136 = v_self; lx_str_at(_sid136, (int64_t)((v_hi - 1))); }))) {
        lx_unwind_frame _lx_u137;
        _lx_u137.prev = lx_unwind_top;
        lx_unwind_top = &_lx_u137;
        lx_gc_scope_push();
        if (lx_setjmp(_lx_u137.jb) != 0) {
            lx_panic_note(&_lx_rep);
            goto _lx_clean_137;
        }
        v_hi = (v_hi - 1);
        _lx_clean_137:;
        lx_unwind_top = _lx_u137.prev;
        lx_gc_scope_pop();
        lx_cleanup_flush(&_lx_rep);
        LX_RETHROW_IF_PANICKING();
    }
    lx_unwind_top = lx_unwind_top->prev;
    lx_gc_scope_pop();
    return __extension__ ({ lx_str _ss138 = v_self; lx_str_slice(_ss138, (int64_t)(0), (int64_t)(v_hi)); });
    _lx_clean_139:;
    lx_unwind_top = _lx_u139.prev;
    lx_gc_scope_pop();
    lx_cleanup_flush(&_lx_rep);
    LX_RETHROW_IF_PANICKING();
    lx_cleanup_flush(&_lx_rep);
    lx_unreachable_end();
}

static lx_str lx_impl_str_trim(lx_str v_self) {
    lx_cleanup_report _lx_rep = {0};
    lx_unwind_frame _lx_u140;
    _lx_u140.prev = lx_unwind_top;
    lx_unwind_top = &_lx_u140;
    lx_gc_scope_push();
    if (lx_setjmp(_lx_u140.jb) != 0) {
        lx_panic_note(&_lx_rep);
        goto _lx_clean_140;
    }
    lx_unwind_top = lx_unwind_top->prev;
    lx_gc_scope_pop();
    return lx_impl_str_trim_end(lx_impl_str_trim_start(v_self));
    _lx_clean_140:;
    lx_unwind_top = _lx_u140.prev;
    lx_gc_scope_pop();
    lx_cleanup_flush(&_lx_rep);
    LX_RETHROW_IF_PANICKING();
    lx_cleanup_flush(&_lx_rep);
    lx_unreachable_end();
}

static bool lx_impl_str_starts_with(lx_str v_self, lx_str a0) {
    lx_cleanup_report _lx_rep = {0};
    lx_str v_pat = a0;
    lx_gc_push(&v_pat, sizeof(v_pat) / sizeof(void *));
    lx_unwind_frame _lx_u141;
    _lx_u141.prev = lx_unwind_top;
    lx_unwind_top = &_lx_u141;
    lx_gc_scope_push();
    if (lx_setjmp(_lx_u141.jb) != 0) {
        lx_panic_note(&_lx_rep);
        goto _lx_clean_141;
    }
    lx_unwind_top = lx_unwind_top->prev;
    lx_gc_scope_pop();
    return (lx_core__str__core_index_of(v_self, v_pat) == 0);
    _lx_clean_141:;
    lx_unwind_top = _lx_u141.prev;
    lx_gc_scope_pop();
    lx_cleanup_flush(&_lx_rep);
    LX_RETHROW_IF_PANICKING();
    lx_cleanup_flush(&_lx_rep);
    lx_unreachable_end();
}

static bool lx_impl_str_ends_with(lx_str v_self, lx_str a0) {
    lx_cleanup_report _lx_rep = {0};
    lx_str v_pat = a0;
    lx_gc_push(&v_pat, sizeof(v_pat) / sizeof(void *));
    lx_unwind_frame _lx_u143;
    _lx_u143.prev = lx_unwind_top;
    lx_unwind_top = &_lx_u143;
    lx_gc_scope_push();
    if (lx_setjmp(_lx_u143.jb) != 0) {
        lx_panic_note(&_lx_rep);
        goto _lx_clean_143;
    }
    int64_t v_n = ((int64_t)lx_str_len(v_self));
    int64_t v_m = ((int64_t)lx_str_len(v_pat));
    if (v_m > v_n) {
        lx_unwind_frame _lx_u142;
        _lx_u142.prev = lx_unwind_top;
        lx_unwind_top = &_lx_u142;
        lx_gc_scope_push();
        if (lx_setjmp(_lx_u142.jb) != 0) {
            lx_panic_note(&_lx_rep);
            goto _lx_clean_142;
        }
        lx_unwind_top = lx_unwind_top->prev;
        lx_unwind_top = lx_unwind_top->prev;
        lx_gc_scope_pop();
        lx_gc_scope_pop();
        return false;
        _lx_clean_142:;
        lx_unwind_top = _lx_u142.prev;
        lx_gc_scope_pop();
        lx_cleanup_flush(&_lx_rep);
        LX_RETHROW_IF_PANICKING();
    }
    lx_unwind_top = lx_unwind_top->prev;
    lx_gc_scope_pop();
    return lx_core__str__core_matches_at(v_self, (v_n - v_m), v_pat);
    _lx_clean_143:;
    lx_unwind_top = _lx_u143.prev;
    lx_gc_scope_pop();
    lx_cleanup_flush(&_lx_rep);
    LX_RETHROW_IF_PANICKING();
    lx_cleanup_flush(&_lx_rep);
    lx_unreachable_end();
}

static bool lx_impl_str_contains(lx_str v_self, lx_str a0) {
    lx_cleanup_report _lx_rep = {0};
    lx_str v_pat = a0;
    lx_gc_push(&v_pat, sizeof(v_pat) / sizeof(void *));
    lx_unwind_frame _lx_u144;
    _lx_u144.prev = lx_unwind_top;
    lx_unwind_top = &_lx_u144;
    lx_gc_scope_push();
    if (lx_setjmp(_lx_u144.jb) != 0) {
        lx_panic_note(&_lx_rep);
        goto _lx_clean_144;
    }
    lx_unwind_top = lx_unwind_top->prev;
    lx_gc_scope_pop();
    return (lx_core__str__core_index_of(v_self, v_pat) >= 0);
    _lx_clean_144:;
    lx_unwind_top = _lx_u144.prev;
    lx_gc_scope_pop();
    lx_cleanup_flush(&_lx_rep);
    LX_RETHROW_IF_PANICKING();
    lx_cleanup_flush(&_lx_rep);
    lx_unreachable_end();
}

static int64_t lx_impl_str_index_of(lx_str v_self, lx_str a0) {
    lx_cleanup_report _lx_rep = {0};
    lx_str v_pat = a0;
    lx_gc_push(&v_pat, sizeof(v_pat) / sizeof(void *));
    lx_unwind_frame _lx_u145;
    _lx_u145.prev = lx_unwind_top;
    lx_unwind_top = &_lx_u145;
    lx_gc_scope_push();
    if (lx_setjmp(_lx_u145.jb) != 0) {
        lx_panic_note(&_lx_rep);
        goto _lx_clean_145;
    }
    lx_unwind_top = lx_unwind_top->prev;
    lx_gc_scope_pop();
    return lx_core__str__core_index_of(v_self, v_pat);
    _lx_clean_145:;
    lx_unwind_top = _lx_u145.prev;
    lx_gc_scope_pop();
    lx_cleanup_flush(&_lx_rep);
    LX_RETHROW_IF_PANICKING();
    lx_cleanup_flush(&_lx_rep);
    lx_unreachable_end();
}

static int64_t lx_impl_str_count(lx_str v_self, lx_str a0) {
    lx_cleanup_report _lx_rep = {0};
    lx_str v_pat = a0;
    lx_gc_push(&v_pat, sizeof(v_pat) / sizeof(void *));
    lx_unwind_frame _lx_u150;
    _lx_u150.prev = lx_unwind_top;
    lx_unwind_top = &_lx_u150;
    lx_gc_scope_push();
    if (lx_setjmp(_lx_u150.jb) != 0) {
        lx_panic_note(&_lx_rep);
        goto _lx_clean_150;
    }
    int64_t v_n = ((int64_t)lx_str_len(v_self));
    int64_t v_m = ((int64_t)lx_str_len(v_pat));
    if (v_m == 0) {
        lx_unwind_frame _lx_u146;
        _lx_u146.prev = lx_unwind_top;
        lx_unwind_top = &_lx_u146;
        lx_gc_scope_push();
        if (lx_setjmp(_lx_u146.jb) != 0) {
            lx_panic_note(&_lx_rep);
            goto _lx_clean_146;
        }
        lx_unwind_top = lx_unwind_top->prev;
        lx_unwind_top = lx_unwind_top->prev;
        lx_gc_scope_pop();
        lx_gc_scope_pop();
        return 0;
        _lx_clean_146:;
        lx_unwind_top = _lx_u146.prev;
        lx_gc_scope_pop();
        lx_cleanup_flush(&_lx_rep);
        LX_RETHROW_IF_PANICKING();
    }
    int64_t v_hits = 0;
    int64_t v_i = 0;
    while ((v_i + v_m) <= v_n) {
        lx_unwind_frame _lx_u149;
        _lx_u149.prev = lx_unwind_top;
        lx_unwind_top = &_lx_u149;
        lx_gc_scope_push();
        if (lx_setjmp(_lx_u149.jb) != 0) {
            lx_panic_note(&_lx_rep);
            goto _lx_clean_149;
        }
        if (lx_core__str__core_matches_at(v_self, v_i, v_pat)) {
            lx_unwind_frame _lx_u147;
            _lx_u147.prev = lx_unwind_top;
            lx_unwind_top = &_lx_u147;
            lx_gc_scope_push();
            if (lx_setjmp(_lx_u147.jb) != 0) {
                lx_panic_note(&_lx_rep);
                goto _lx_clean_147;
            }
            v_hits = (v_hits + 1);
            v_i = (v_i + v_m);
            _lx_clean_147:;
            lx_unwind_top = _lx_u147.prev;
            lx_gc_scope_pop();
            lx_cleanup_flush(&_lx_rep);
            LX_RETHROW_IF_PANICKING();
        } else {
            lx_unwind_frame _lx_u148;
            _lx_u148.prev = lx_unwind_top;
            lx_unwind_top = &_lx_u148;
            lx_gc_scope_push();
            if (lx_setjmp(_lx_u148.jb) != 0) {
                lx_panic_note(&_lx_rep);
                goto _lx_clean_148;
            }
            v_i = (v_i + 1);
            _lx_clean_148:;
            lx_unwind_top = _lx_u148.prev;
            lx_gc_scope_pop();
            lx_cleanup_flush(&_lx_rep);
            LX_RETHROW_IF_PANICKING();
        }
        _lx_clean_149:;
        lx_unwind_top = _lx_u149.prev;
        lx_gc_scope_pop();
        lx_cleanup_flush(&_lx_rep);
        LX_RETHROW_IF_PANICKING();
    }
    lx_unwind_top = lx_unwind_top->prev;
    lx_gc_scope_pop();
    return v_hits;
    _lx_clean_150:;
    lx_unwind_top = _lx_u150.prev;
    lx_gc_scope_pop();
    lx_cleanup_flush(&_lx_rep);
    LX_RETHROW_IF_PANICKING();
    lx_cleanup_flush(&_lx_rep);
    lx_unreachable_end();
}

static lx_str lx_impl_str_replace(lx_str v_self, lx_str a0, lx_str a1) {
    lx_cleanup_report _lx_rep = {0};
    lx_str v_from = a0;
    lx_gc_push(&v_from, sizeof(v_from) / sizeof(void *));
    lx_str v_to = a1;
    lx_gc_push(&v_to, sizeof(v_to) / sizeof(void *));
    lx_unwind_frame _lx_u156;
    _lx_u156.prev = lx_unwind_top;
    lx_unwind_top = &_lx_u156;
    lx_gc_scope_push();
    if (lx_setjmp(_lx_u156.jb) != 0) {
        lx_panic_note(&_lx_rep);
        goto _lx_clean_156;
    }
    int64_t v_n = ((int64_t)lx_str_len(v_self));
    int64_t v_m = ((int64_t)lx_str_len(v_from));
    if (v_m == 0) {
        lx_unwind_frame _lx_u151;
        _lx_u151.prev = lx_unwind_top;
        lx_unwind_top = &_lx_u151;
        lx_gc_scope_push();
        if (lx_setjmp(_lx_u151.jb) != 0) {
            lx_panic_note(&_lx_rep);
            goto _lx_clean_151;
        }
        lx_unwind_top = lx_unwind_top->prev;
        lx_unwind_top = lx_unwind_top->prev;
        lx_gc_scope_pop();
        lx_gc_scope_pop();
        return v_self;
        _lx_clean_151:;
        lx_unwind_top = _lx_u151.prev;
        lx_gc_scope_pop();
        lx_cleanup_flush(&_lx_rep);
        LX_RETHROW_IF_PANICKING();
    }
    lx_str v_out = ((lx_str){ "", INT64_C(0) });
    lx_gc_push(&v_out, sizeof(v_out) / sizeof(void *));
    int64_t v_i = 0;
    while (v_i < v_n) {
        lx_unwind_frame _lx_u155;
        _lx_u155.prev = lx_unwind_top;
        lx_unwind_top = &_lx_u155;
        lx_gc_scope_push();
        if (lx_setjmp(_lx_u155.jb) != 0) {
            lx_panic_note(&_lx_rep);
            goto _lx_clean_155;
        }
        if (lx_core__str__core_matches_at(v_self, v_i, v_from)) {
            lx_unwind_frame _lx_u152;
            _lx_u152.prev = lx_unwind_top;
            lx_unwind_top = &_lx_u152;
            lx_gc_scope_push();
            if (lx_setjmp(_lx_u152.jb) != 0) {
                lx_panic_note(&_lx_rep);
                goto _lx_clean_152;
            }
            v_out = lx_str_concat(v_out, v_to);
            v_i = (v_i + v_m);
            _lx_clean_152:;
            lx_unwind_top = _lx_u152.prev;
            lx_gc_scope_pop();
            lx_cleanup_flush(&_lx_rep);
            LX_RETHROW_IF_PANICKING();
        } else {
            lx_unwind_frame _lx_u154;
            _lx_u154.prev = lx_unwind_top;
            lx_unwind_top = &_lx_u154;
            lx_gc_scope_push();
            if (lx_setjmp(_lx_u154.jb) != 0) {
                lx_panic_note(&_lx_rep);
                goto _lx_clean_154;
            }
            v_out = lx_str_concat(v_out, __extension__ ({ lx_str _ss153 = v_self; lx_str_slice(_ss153, (int64_t)(v_i), (int64_t)((v_i + 1))); }));
            v_i = (v_i + 1);
            _lx_clean_154:;
            lx_unwind_top = _lx_u154.prev;
            lx_gc_scope_pop();
            lx_cleanup_flush(&_lx_rep);
            LX_RETHROW_IF_PANICKING();
        }
        _lx_clean_155:;
        lx_unwind_top = _lx_u155.prev;
        lx_gc_scope_pop();
        lx_cleanup_flush(&_lx_rep);
        LX_RETHROW_IF_PANICKING();
    }
    lx_unwind_top = lx_unwind_top->prev;
    lx_gc_scope_pop();
    return v_out;
    _lx_clean_156:;
    lx_unwind_top = _lx_u156.prev;
    lx_gc_scope_pop();
    lx_cleanup_flush(&_lx_rep);
    LX_RETHROW_IF_PANICKING();
    lx_cleanup_flush(&_lx_rep);
    lx_unreachable_end();
}

static lx_vec_s lx_impl_str_split_whitespace(lx_str v_self) {
    lx_cleanup_report _lx_rep = {0};
    lx_unwind_frame _lx_u164;
    _lx_u164.prev = lx_unwind_top;
    lx_unwind_top = &_lx_u164;
    lx_gc_scope_push();
    if (lx_setjmp(_lx_u164.jb) != 0) {
        lx_panic_note(&_lx_rep);
        goto _lx_clean_164;
    }
    lx_vec_s v_out = lx_vec_s_new();
    lx_gc_push(&v_out, sizeof(v_out) / sizeof(void *));
    int64_t v_n = ((int64_t)lx_str_len(v_self));
    int64_t v_i = 0;
    while (v_i < v_n) {
        lx_unwind_frame _lx_u163;
        _lx_u163.prev = lx_unwind_top;
        lx_unwind_top = &_lx_u163;
        lx_gc_scope_push();
        if (lx_setjmp(_lx_u163.jb) != 0) {
            lx_panic_note(&_lx_rep);
            goto _lx_clean_163;
        }
        while ((v_i < v_n) && lx_core__str__core_is_ws(__extension__ ({ lx_str _sid157 = v_self; lx_str_at(_sid157, (int64_t)(v_i)); }))) {
            lx_unwind_frame _lx_u158;
            _lx_u158.prev = lx_unwind_top;
            lx_unwind_top = &_lx_u158;
            lx_gc_scope_push();
            if (lx_setjmp(_lx_u158.jb) != 0) {
                lx_panic_note(&_lx_rep);
                goto _lx_clean_158;
            }
            v_i = (v_i + 1);
            _lx_clean_158:;
            lx_unwind_top = _lx_u158.prev;
            lx_gc_scope_pop();
            lx_cleanup_flush(&_lx_rep);
            LX_RETHROW_IF_PANICKING();
        }
        int64_t v_start = v_i;
        while ((v_i < v_n) && (!lx_core__str__core_is_ws(__extension__ ({ lx_str _sid159 = v_self; lx_str_at(_sid159, (int64_t)(v_i)); })))) {
            lx_unwind_frame _lx_u160;
            _lx_u160.prev = lx_unwind_top;
            lx_unwind_top = &_lx_u160;
            lx_gc_scope_push();
            if (lx_setjmp(_lx_u160.jb) != 0) {
                lx_panic_note(&_lx_rep);
                goto _lx_clean_160;
            }
            v_i = (v_i + 1);
            _lx_clean_160:;
            lx_unwind_top = _lx_u160.prev;
            lx_gc_scope_pop();
            lx_cleanup_flush(&_lx_rep);
            LX_RETHROW_IF_PANICKING();
        }
        if (v_i > v_start) {
            lx_unwind_frame _lx_u162;
            _lx_u162.prev = lx_unwind_top;
            lx_unwind_top = &_lx_u162;
            lx_gc_scope_push();
            if (lx_setjmp(_lx_u162.jb) != 0) {
                lx_panic_note(&_lx_rep);
                goto _lx_clean_162;
            }
            lx_vec_s_push(&v_out, __extension__ ({ lx_str _ss161 = v_self; lx_str_slice(_ss161, (int64_t)(v_start), (int64_t)(v_i)); }));
            _lx_clean_162:;
            lx_unwind_top = _lx_u162.prev;
            lx_gc_scope_pop();
            lx_cleanup_flush(&_lx_rep);
            LX_RETHROW_IF_PANICKING();
        }
        _lx_clean_163:;
        lx_unwind_top = _lx_u163.prev;
        lx_gc_scope_pop();
        lx_cleanup_flush(&_lx_rep);
        LX_RETHROW_IF_PANICKING();
    }
    lx_unwind_top = lx_unwind_top->prev;
    lx_gc_scope_pop();
    return v_out;
    _lx_clean_164:;
    lx_unwind_top = _lx_u164.prev;
    lx_gc_scope_pop();
    lx_cleanup_flush(&_lx_rep);
    LX_RETHROW_IF_PANICKING();
    lx_cleanup_flush(&_lx_rep);
    lx_unreachable_end();
}

static Option__s lx_impl_str_strip_prefix(lx_str v_self, lx_str a0) {
    lx_cleanup_report _lx_rep = {0};
    lx_str v_pat = a0;
    lx_gc_push(&v_pat, sizeof(v_pat) / sizeof(void *));
    lx_unwind_frame _lx_u167;
    _lx_u167.prev = lx_unwind_top;
    lx_unwind_top = &_lx_u167;
    lx_gc_scope_push();
    if (lx_setjmp(_lx_u167.jb) != 0) {
        lx_panic_note(&_lx_rep);
        goto _lx_clean_167;
    }
    if (!lx_impl_str_starts_with(v_self, v_pat)) {
        lx_unwind_frame _lx_u165;
        _lx_u165.prev = lx_unwind_top;
        lx_unwind_top = &_lx_u165;
        lx_gc_scope_push();
        if (lx_setjmp(_lx_u165.jb) != 0) {
            lx_panic_note(&_lx_rep);
            goto _lx_clean_165;
        }
        lx_unwind_top = lx_unwind_top->prev;
        lx_unwind_top = lx_unwind_top->prev;
        lx_gc_scope_pop();
        lx_gc_scope_pop();
        return ((Option__s){ .tag = 1 });
        _lx_clean_165:;
        lx_unwind_top = _lx_u165.prev;
        lx_gc_scope_pop();
        lx_cleanup_flush(&_lx_rep);
        LX_RETHROW_IF_PANICKING();
    }
    int64_t v_n = ((int64_t)lx_str_len(v_self));
    int64_t v_m = ((int64_t)lx_str_len(v_pat));
    lx_unwind_top = lx_unwind_top->prev;
    lx_gc_scope_pop();
    return ((Option__s){ .tag = 0, .u.Some = { .f0 = __extension__ ({ lx_str _ss166 = v_self; lx_str_slice(_ss166, (int64_t)(v_m), (int64_t)(v_n)); }) } });
    _lx_clean_167:;
    lx_unwind_top = _lx_u167.prev;
    lx_gc_scope_pop();
    lx_cleanup_flush(&_lx_rep);
    LX_RETHROW_IF_PANICKING();
    lx_cleanup_flush(&_lx_rep);
    lx_unreachable_end();
}

static Option__s lx_impl_str_strip_suffix(lx_str v_self, lx_str a0) {
    lx_cleanup_report _lx_rep = {0};
    lx_str v_pat = a0;
    lx_gc_push(&v_pat, sizeof(v_pat) / sizeof(void *));
    lx_unwind_frame _lx_u170;
    _lx_u170.prev = lx_unwind_top;
    lx_unwind_top = &_lx_u170;
    lx_gc_scope_push();
    if (lx_setjmp(_lx_u170.jb) != 0) {
        lx_panic_note(&_lx_rep);
        goto _lx_clean_170;
    }
    if (!lx_impl_str_ends_with(v_self, v_pat)) {
        lx_unwind_frame _lx_u168;
        _lx_u168.prev = lx_unwind_top;
        lx_unwind_top = &_lx_u168;
        lx_gc_scope_push();
        if (lx_setjmp(_lx_u168.jb) != 0) {
            lx_panic_note(&_lx_rep);
            goto _lx_clean_168;
        }
        lx_unwind_top = lx_unwind_top->prev;
        lx_unwind_top = lx_unwind_top->prev;
        lx_gc_scope_pop();
        lx_gc_scope_pop();
        return ((Option__s){ .tag = 1 });
        _lx_clean_168:;
        lx_unwind_top = _lx_u168.prev;
        lx_gc_scope_pop();
        lx_cleanup_flush(&_lx_rep);
        LX_RETHROW_IF_PANICKING();
    }
    int64_t v_n = ((int64_t)lx_str_len(v_self));
    int64_t v_m = ((int64_t)lx_str_len(v_pat));
    lx_unwind_top = lx_unwind_top->prev;
    lx_gc_scope_pop();
    return ((Option__s){ .tag = 0, .u.Some = { .f0 = __extension__ ({ lx_str _ss169 = v_self; lx_str_slice(_ss169, (int64_t)(0), (int64_t)((v_n - v_m))); }) } });
    _lx_clean_170:;
    lx_unwind_top = _lx_u170.prev;
    lx_gc_scope_pop();
    lx_cleanup_flush(&_lx_rep);
    LX_RETHROW_IF_PANICKING();
    lx_cleanup_flush(&_lx_rep);
    lx_unreachable_end();
}

static int64_t lx_impl_str_rindex_of(lx_str v_self, lx_str a0) {
    lx_cleanup_report _lx_rep = {0};
    lx_str v_pat = a0;
    lx_gc_push(&v_pat, sizeof(v_pat) / sizeof(void *));
    lx_unwind_frame _lx_u174;
    _lx_u174.prev = lx_unwind_top;
    lx_unwind_top = &_lx_u174;
    lx_gc_scope_push();
    if (lx_setjmp(_lx_u174.jb) != 0) {
        lx_panic_note(&_lx_rep);
        goto _lx_clean_174;
    }
    int64_t v_n = ((int64_t)lx_str_len(v_self));
    int64_t v_m = ((int64_t)lx_str_len(v_pat));
    if (v_m == 0) {
        lx_unwind_frame _lx_u171;
        _lx_u171.prev = lx_unwind_top;
        lx_unwind_top = &_lx_u171;
        lx_gc_scope_push();
        if (lx_setjmp(_lx_u171.jb) != 0) {
            lx_panic_note(&_lx_rep);
            goto _lx_clean_171;
        }
        lx_unwind_top = lx_unwind_top->prev;
        lx_unwind_top = lx_unwind_top->prev;
        lx_gc_scope_pop();
        lx_gc_scope_pop();
        return v_n;
        _lx_clean_171:;
        lx_unwind_top = _lx_u171.prev;
        lx_gc_scope_pop();
        lx_cleanup_flush(&_lx_rep);
        LX_RETHROW_IF_PANICKING();
    }
    int64_t v_i = (v_n - v_m);
    while (v_i >= 0) {
        lx_unwind_frame _lx_u173;
        _lx_u173.prev = lx_unwind_top;
        lx_unwind_top = &_lx_u173;
        lx_gc_scope_push();
        if (lx_setjmp(_lx_u173.jb) != 0) {
            lx_panic_note(&_lx_rep);
            goto _lx_clean_173;
        }
        if (lx_core__str__core_matches_at(v_self, v_i, v_pat)) {
            lx_unwind_frame _lx_u172;
            _lx_u172.prev = lx_unwind_top;
            lx_unwind_top = &_lx_u172;
            lx_gc_scope_push();
            if (lx_setjmp(_lx_u172.jb) != 0) {
                lx_panic_note(&_lx_rep);
                goto _lx_clean_172;
            }
            lx_unwind_top = lx_unwind_top->prev;
            lx_unwind_top = lx_unwind_top->prev;
            lx_unwind_top = lx_unwind_top->prev;
            lx_gc_scope_pop();
            lx_gc_scope_pop();
            lx_gc_scope_pop();
            return v_i;
            _lx_clean_172:;
            lx_unwind_top = _lx_u172.prev;
            lx_gc_scope_pop();
            lx_cleanup_flush(&_lx_rep);
            LX_RETHROW_IF_PANICKING();
        }
        v_i = (v_i - 1);
        _lx_clean_173:;
        lx_unwind_top = _lx_u173.prev;
        lx_gc_scope_pop();
        lx_cleanup_flush(&_lx_rep);
        LX_RETHROW_IF_PANICKING();
    }
    lx_unwind_top = lx_unwind_top->prev;
    lx_gc_scope_pop();
    return (-1);
    _lx_clean_174:;
    lx_unwind_top = _lx_u174.prev;
    lx_gc_scope_pop();
    lx_cleanup_flush(&_lx_rep);
    LX_RETHROW_IF_PANICKING();
    lx_cleanup_flush(&_lx_rep);
    lx_unreachable_end();
}

static lx_str lx_impl_str_to_upper(lx_str v_self) {
    lx_cleanup_report _lx_rep = {0};
    lx_unwind_frame _lx_u177;
    _lx_u177.prev = lx_unwind_top;
    lx_unwind_top = &_lx_u177;
    lx_gc_scope_push();
    if (lx_setjmp(_lx_u177.jb) != 0) {
        lx_panic_note(&_lx_rep);
        goto _lx_clean_177;
    }
    int64_t v_n = ((int64_t)lx_str_len(v_self));
    lx_str v_out = ((lx_str){ "", INT64_C(0) });
    lx_gc_push(&v_out, sizeof(v_out) / sizeof(void *));
    int64_t v_i = 0;
    while (v_i < v_n) {
        lx_unwind_frame _lx_u176;
        _lx_u176.prev = lx_unwind_top;
        lx_unwind_top = &_lx_u176;
        lx_gc_scope_push();
        if (lx_setjmp(_lx_u176.jb) != 0) {
            lx_panic_note(&_lx_rep);
            goto _lx_clean_176;
        }
        v_out = lx_str_concat(v_out, lx_str_from_char(lx_impl_char_to_ascii_upper(__extension__ ({ lx_str _sid175 = v_self; lx_str_at(_sid175, (int64_t)(v_i)); }))));
        v_i = (v_i + 1);
        _lx_clean_176:;
        lx_unwind_top = _lx_u176.prev;
        lx_gc_scope_pop();
        lx_cleanup_flush(&_lx_rep);
        LX_RETHROW_IF_PANICKING();
    }
    lx_unwind_top = lx_unwind_top->prev;
    lx_gc_scope_pop();
    return v_out;
    _lx_clean_177:;
    lx_unwind_top = _lx_u177.prev;
    lx_gc_scope_pop();
    lx_cleanup_flush(&_lx_rep);
    LX_RETHROW_IF_PANICKING();
    lx_cleanup_flush(&_lx_rep);
    lx_unreachable_end();
}

static lx_str lx_impl_str_to_lower(lx_str v_self) {
    lx_cleanup_report _lx_rep = {0};
    lx_unwind_frame _lx_u180;
    _lx_u180.prev = lx_unwind_top;
    lx_unwind_top = &_lx_u180;
    lx_gc_scope_push();
    if (lx_setjmp(_lx_u180.jb) != 0) {
        lx_panic_note(&_lx_rep);
        goto _lx_clean_180;
    }
    int64_t v_n = ((int64_t)lx_str_len(v_self));
    lx_str v_out = ((lx_str){ "", INT64_C(0) });
    lx_gc_push(&v_out, sizeof(v_out) / sizeof(void *));
    int64_t v_i = 0;
    while (v_i < v_n) {
        lx_unwind_frame _lx_u179;
        _lx_u179.prev = lx_unwind_top;
        lx_unwind_top = &_lx_u179;
        lx_gc_scope_push();
        if (lx_setjmp(_lx_u179.jb) != 0) {
            lx_panic_note(&_lx_rep);
            goto _lx_clean_179;
        }
        v_out = lx_str_concat(v_out, lx_str_from_char(lx_impl_char_to_ascii_lower(__extension__ ({ lx_str _sid178 = v_self; lx_str_at(_sid178, (int64_t)(v_i)); }))));
        v_i = (v_i + 1);
        _lx_clean_179:;
        lx_unwind_top = _lx_u179.prev;
        lx_gc_scope_pop();
        lx_cleanup_flush(&_lx_rep);
        LX_RETHROW_IF_PANICKING();
    }
    lx_unwind_top = lx_unwind_top->prev;
    lx_gc_scope_pop();
    return v_out;
    _lx_clean_180:;
    lx_unwind_top = _lx_u180.prev;
    lx_gc_scope_pop();
    lx_cleanup_flush(&_lx_rep);
    LX_RETHROW_IF_PANICKING();
    lx_cleanup_flush(&_lx_rep);
    lx_unreachable_end();
}

static bool lx_impl_str_is_ascii(lx_str v_self) {
    lx_cleanup_report _lx_rep = {0};
    lx_unwind_frame _lx_u184;
    _lx_u184.prev = lx_unwind_top;
    lx_unwind_top = &_lx_u184;
    lx_gc_scope_push();
    if (lx_setjmp(_lx_u184.jb) != 0) {
        lx_panic_note(&_lx_rep);
        goto _lx_clean_184;
    }
    int64_t v_n = ((int64_t)lx_str_len(v_self));
    int64_t v_i = 0;
    while (v_i < v_n) {
        lx_unwind_frame _lx_u183;
        _lx_u183.prev = lx_unwind_top;
        lx_unwind_top = &_lx_u183;
        lx_gc_scope_push();
        if (lx_setjmp(_lx_u183.jb) != 0) {
            lx_panic_note(&_lx_rep);
            goto _lx_clean_183;
        }
        if ((((uint32_t)__extension__ ({ lx_str _sid181 = v_self; lx_str_at(_sid181, (int64_t)(v_i)); })) & 0xFF) >= 128) {
            lx_unwind_frame _lx_u182;
            _lx_u182.prev = lx_unwind_top;
            lx_unwind_top = &_lx_u182;
            lx_gc_scope_push();
            if (lx_setjmp(_lx_u182.jb) != 0) {
                lx_panic_note(&_lx_rep);
                goto _lx_clean_182;
            }
            lx_unwind_top = lx_unwind_top->prev;
            lx_unwind_top = lx_unwind_top->prev;
            lx_unwind_top = lx_unwind_top->prev;
            lx_gc_scope_pop();
            lx_gc_scope_pop();
            lx_gc_scope_pop();
            return false;
            _lx_clean_182:;
            lx_unwind_top = _lx_u182.prev;
            lx_gc_scope_pop();
            lx_cleanup_flush(&_lx_rep);
            LX_RETHROW_IF_PANICKING();
        }
        v_i = (v_i + 1);
        _lx_clean_183:;
        lx_unwind_top = _lx_u183.prev;
        lx_gc_scope_pop();
        lx_cleanup_flush(&_lx_rep);
        LX_RETHROW_IF_PANICKING();
    }
    lx_unwind_top = lx_unwind_top->prev;
    lx_gc_scope_pop();
    return true;
    _lx_clean_184:;
    lx_unwind_top = _lx_u184.prev;
    lx_gc_scope_pop();
    lx_cleanup_flush(&_lx_rep);
    LX_RETHROW_IF_PANICKING();
    lx_cleanup_flush(&_lx_rep);
    lx_unreachable_end();
}

static int64_t lx_impl_str_len_chars(lx_str v_self) {
    lx_cleanup_report _lx_rep = {0};
    lx_unwind_frame _lx_u187;
    _lx_u187.prev = lx_unwind_top;
    lx_unwind_top = &_lx_u187;
    lx_gc_scope_push();
    if (lx_setjmp(_lx_u187.jb) != 0) {
        lx_panic_note(&_lx_rep);
        goto _lx_clean_187;
    }
    int64_t v_n = ((int64_t)lx_str_len(v_self));
    int64_t v_i = 0;
    int64_t v_cnt = 0;
    while (v_i < v_n) {
        lx_unwind_frame _lx_u186;
        _lx_u186.prev = lx_unwind_top;
        lx_unwind_top = &_lx_u186;
        lx_gc_scope_push();
        if (lx_setjmp(_lx_u186.jb) != 0) {
            lx_panic_note(&_lx_rep);
            goto _lx_clean_186;
        }
        lx_tup_u32_i64 __tup186 = lx_core__str__core_utf8_decode(v_self, v_i);
        uint32_t v__cp = (__tup186).f0;
        int64_t v_step = (__tup186).f1;
        v_i = (v_i + v_step);
        v_cnt = (v_cnt + 1);
        _lx_clean_186:;
        lx_unwind_top = _lx_u186.prev;
        lx_gc_scope_pop();
        lx_cleanup_flush(&_lx_rep);
        LX_RETHROW_IF_PANICKING();
    }
    lx_unwind_top = lx_unwind_top->prev;
    lx_gc_scope_pop();
    return v_cnt;
    _lx_clean_187:;
    lx_unwind_top = _lx_u187.prev;
    lx_gc_scope_pop();
    lx_cleanup_flush(&_lx_rep);
    LX_RETHROW_IF_PANICKING();
    lx_cleanup_flush(&_lx_rep);
    lx_unreachable_end();
}

static lx_vec_u32 lx_impl_str_to_bytes(lx_str v_self) {
    lx_cleanup_report _lx_rep = {0};
    lx_unwind_frame _lx_u190;
    _lx_u190.prev = lx_unwind_top;
    lx_unwind_top = &_lx_u190;
    lx_gc_scope_push();
    if (lx_setjmp(_lx_u190.jb) != 0) {
        lx_panic_note(&_lx_rep);
        goto _lx_clean_190;
    }
    lx_vec_u32 v_out = lx_vec_u32_new();
    lx_gc_push(&v_out, sizeof(v_out) / sizeof(void *));
    int64_t v_n = ((int64_t)lx_str_len(v_self));
    int64_t v_i = 0;
    while (v_i < v_n) {
        lx_unwind_frame _lx_u189;
        _lx_u189.prev = lx_unwind_top;
        lx_unwind_top = &_lx_u189;
        lx_gc_scope_push();
        if (lx_setjmp(_lx_u189.jb) != 0) {
            lx_panic_note(&_lx_rep);
            goto _lx_clean_189;
        }
        lx_vec_u32_push(&v_out, (((uint32_t)__extension__ ({ lx_str _sid188 = v_self; lx_str_at(_sid188, (int64_t)(v_i)); })) & 0xFF));
        v_i = (v_i + 1);
        _lx_clean_189:;
        lx_unwind_top = _lx_u189.prev;
        lx_gc_scope_pop();
        lx_cleanup_flush(&_lx_rep);
        LX_RETHROW_IF_PANICKING();
    }
    lx_unwind_top = lx_unwind_top->prev;
    lx_gc_scope_pop();
    return v_out;
    _lx_clean_190:;
    lx_unwind_top = _lx_u190.prev;
    lx_gc_scope_pop();
    lx_cleanup_flush(&_lx_rep);
    LX_RETHROW_IF_PANICKING();
    lx_cleanup_flush(&_lx_rep);
    lx_unreachable_end();
}

static bool lx_impl_str_ascii_case_eq(lx_str v_self, lx_str a0) {
    lx_cleanup_report _lx_rep = {0};
    lx_str v_other = a0;
    lx_gc_push(&v_other, sizeof(v_other) / sizeof(void *));
    lx_unwind_frame _lx_u196;
    _lx_u196.prev = lx_unwind_top;
    lx_unwind_top = &_lx_u196;
    lx_gc_scope_push();
    if (lx_setjmp(_lx_u196.jb) != 0) {
        lx_panic_note(&_lx_rep);
        goto _lx_clean_196;
    }
    int64_t v_n = ((int64_t)lx_str_len(v_self));
    int64_t v_m = ((int64_t)lx_str_len(v_other));
    if (v_n != v_m) {
        lx_unwind_frame _lx_u191;
        _lx_u191.prev = lx_unwind_top;
        lx_unwind_top = &_lx_u191;
        lx_gc_scope_push();
        if (lx_setjmp(_lx_u191.jb) != 0) {
            lx_panic_note(&_lx_rep);
            goto _lx_clean_191;
        }
        lx_unwind_top = lx_unwind_top->prev;
        lx_unwind_top = lx_unwind_top->prev;
        lx_gc_scope_pop();
        lx_gc_scope_pop();
        return false;
        _lx_clean_191:;
        lx_unwind_top = _lx_u191.prev;
        lx_gc_scope_pop();
        lx_cleanup_flush(&_lx_rep);
        LX_RETHROW_IF_PANICKING();
    }
    int64_t v_i = 0;
    while (v_i < v_n) {
        lx_unwind_frame _lx_u195;
        _lx_u195.prev = lx_unwind_top;
        lx_unwind_top = &_lx_u195;
        lx_gc_scope_push();
        if (lx_setjmp(_lx_u195.jb) != 0) {
            lx_panic_note(&_lx_rep);
            goto _lx_clean_195;
        }
        if (lx_core__str__core_fold_byte(__extension__ ({ lx_str _sid192 = v_self; lx_str_at(_sid192, (int64_t)(v_i)); })) != lx_core__str__core_fold_byte(__extension__ ({ lx_str _sid193 = v_other; lx_str_at(_sid193, (int64_t)(v_i)); }))) {
            lx_unwind_frame _lx_u194;
            _lx_u194.prev = lx_unwind_top;
            lx_unwind_top = &_lx_u194;
            lx_gc_scope_push();
            if (lx_setjmp(_lx_u194.jb) != 0) {
                lx_panic_note(&_lx_rep);
                goto _lx_clean_194;
            }
            lx_unwind_top = lx_unwind_top->prev;
            lx_unwind_top = lx_unwind_top->prev;
            lx_unwind_top = lx_unwind_top->prev;
            lx_gc_scope_pop();
            lx_gc_scope_pop();
            lx_gc_scope_pop();
            return false;
            _lx_clean_194:;
            lx_unwind_top = _lx_u194.prev;
            lx_gc_scope_pop();
            lx_cleanup_flush(&_lx_rep);
            LX_RETHROW_IF_PANICKING();
        }
        v_i = (v_i + 1);
        _lx_clean_195:;
        lx_unwind_top = _lx_u195.prev;
        lx_gc_scope_pop();
        lx_cleanup_flush(&_lx_rep);
        LX_RETHROW_IF_PANICKING();
    }
    lx_unwind_top = lx_unwind_top->prev;
    lx_gc_scope_pop();
    return true;
    _lx_clean_196:;
    lx_unwind_top = _lx_u196.prev;
    lx_gc_scope_pop();
    lx_cleanup_flush(&_lx_rep);
    LX_RETHROW_IF_PANICKING();
    lx_cleanup_flush(&_lx_rep);
    lx_unreachable_end();
}

static lx_str lx_tup_u32_i64_to_string(lx_tup_u32_i64 v) {
    lx_str r = (lx_str){ "(", INT64_C(1) };
    r = lx_str_concat(r, lx_str_from_i64((int64_t)(uint32_t)(v.f0)));
    r = lx_str_concat(r, (lx_str){ ", ", INT64_C(2) });
    r = lx_str_concat(r, lx_str_from_i64((int64_t)(v.f1)));
    r = lx_str_concat(r, (lx_str){ ")", INT64_C(1) });
    return r;
}
static lx_str lx_tup_s_s_to_string(lx_tup_s_s v) {
    lx_str r = (lx_str){ "(", INT64_C(1) };
    r = lx_str_concat(r, v.f0);
    r = lx_str_concat(r, (lx_str){ ", ", INT64_C(2) });
    r = lx_str_concat(r, v.f1);
    r = lx_str_concat(r, (lx_str){ ")", INT64_C(1) });
    return r;
}
int main(void) {
    lx_main();
    lx_cleanup_exit_hook();
    lx_cleanup_spill_free();
    lx_gc_report();
    lx_gc_free_all();
    return 0;
}
