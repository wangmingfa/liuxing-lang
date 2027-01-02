#include "lx_rt.h"

#include "lx_rt.h"

long long lx_alloc_stats_total = 0;
int lx_alloc_stats_on = -1;
pthread_once_t lx_alloc_stats_once = PTHREAD_ONCE_INIT;
void lx_alloc_stats_do_init(void) {
const char *e = getenv("LX_ALLOC_STATS");
int on = (e && strcmp(e, "1") == 0) ? 1 : 0;
__atomic_store_n(&lx_alloc_stats_on, on, __ATOMIC_RELEASE);
}
int lx_alloc_stats_check(void) {
int v = __atomic_load_n(&lx_alloc_stats_on, __ATOMIC_RELAXED);
if (v < 0) {
pthread_once(&lx_alloc_stats_once, lx_alloc_stats_do_init);
v = __atomic_load_n(&lx_alloc_stats_on, __ATOMIC_ACQUIRE);
}
return v;
}
void lx_alloc_note(void) {
if (lx_alloc_stats_check()) __atomic_fetch_add(&lx_alloc_stats_total, 1, __ATOMIC_RELAXED);
}
int lx_inspect_mode_on = 0;
long long lx_inspect_allocs = 0;
long long lx_inspect_bytes = 0;
int lx_inspect_enable(void) { __atomic_store_n(&lx_inspect_mode_on, 1, __ATOMIC_RELEASE); return 1; }
int lx_inspect_active(void) { return __atomic_load_n(&lx_inspect_mode_on, __ATOMIC_RELAXED); }
void *(*lx_alloc_real_malloc)(size_t) = malloc;
void *(*lx_alloc_real_calloc)(size_t, size_t) = calloc;
void *(*lx_alloc_real_realloc)(void *, size_t) = realloc;
void *lx_alloc_malloc(size_t n) { lx_alloc_note(); lx_inspect_note(n); return lx_alloc_real_malloc(n); }
void *lx_alloc_calloc(size_t n, size_t sz) { lx_alloc_note(); lx_inspect_note(n * sz); return lx_alloc_real_calloc(n, sz); }
void *lx_alloc_realloc(void *p, size_t n) { lx_alloc_note(); lx_inspect_note(n); return lx_alloc_real_realloc(p, n); }
long long lx_alloc_count(void) {
if (!lx_alloc_stats_check()) return -1;
return __atomic_load_n(&lx_alloc_stats_total, __ATOMIC_RELAXED);
}
void lx_cleanup_push(lx_cleanup_report *r, uint32_t site, uint8_t kind, int32_t code) {
if (r->len < LX_CLEANUP_SLOTS) {
r->slot[r->len].site = site;
r->slot[r->len].kind = kind;
r->slot[r->len].code = code;
r->len += 1;
} else { r->overflow += 1; }
}
uint32_t lx_cleanup_total(const lx_cleanup_report *r) {
return (uint32_t)r->len + r->overflow;
}
uint32_t lx_cleanup_failures(const lx_cleanup_report *r) {
return (uint32_t)r->len;
}
uint32_t lx_cleanup_overflow(const lx_cleanup_report *r) {
return r->overflow;
}
const char *lx_cleanup_kind_name(uint8_t k) {
switch (k) {
case LX_CK_RELEASE: return "release";
case LX_CK_CLOSE: return "close";
case LX_CK_PANIC: return "panic";
case LX_CK_STALL: return "stall";
default: return "?";
}
}
void lx_gc_root_add(void *p);
void *lx_gc_new(size_t n);
void *lx_gc_new_raw(size_t n);
int lx_cleanup_fmt_rec(const lx_cleanup_rec *rec, char *buf, int cap) {
const lx_site *st = (rec->site < lx_site_count) ? &lx_sites[rec->site] : &lx_sites[0];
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
lx_str lx_cleanup_detail(const lx_cleanup_report *r, int32_t i) {
if (i < 0 || (uint32_t)i >= (uint32_t)r->len) { return (lx_str){ "", INT64_C(0) }; }
char buf[256];
int n = lx_cleanup_fmt_rec(&r->slot[i], buf, (int)sizeof buf);
char *p = lx_gc_new_raw((size_t)n + 1);
if (!p) { fprintf(stderr, "panic: out of memory\n"); exit(1); }
memcpy(p, buf, (size_t)n + 1);
return (lx_str){ p, n };
}
lx_str lx_cleanup_panic_msg(const lx_cleanup_report *r) {
return r->has_panic ? r->panic_msg : (lx_str){ "", INT64_C(0) };
}
void lx_cleanup_render(const lx_cleanup_report *r, FILE *f) {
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
lx_cleanup_report *lx_spill_reports = NULL;
uint32_t lx_spill_count = 0, lx_spill_cap = 0;
uint32_t lx_spill_overflow = 0;
pthread_mutex_t lx_spill_mtx = PTHREAD_MUTEX_INITIALIZER;
int32_t lx_cleanup_spill(lx_cleanup_report *r) {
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
uint32_t lx_cleanup_spilled_total(void) {
uint32_t n = lx_spill_overflow;
for (uint32_t j = 0; j < lx_spill_count; j += 1) {
n += lx_cleanup_total(&lx_spill_reports[j]);
}
return n;
}
const lx_cleanup_rec *lx_spill_find(int32_t i) {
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
lx_str lx_cleanup_spilled_detail(int32_t i) {
const lx_cleanup_rec *rec = lx_spill_find(i);
if (!rec) { return (lx_str){ "", INT64_C(0) }; }
char buf[256];
int n = lx_cleanup_fmt_rec(rec, buf, (int)sizeof buf);
char *p = lx_gc_new_raw((size_t)n + 1);
if (!p) { fprintf(stderr, "panic: out of memory\n"); exit(1); }
memcpy(p, buf, (size_t)n + 1);
return (lx_str){ p, n };
}
void lx_cleanup_exit_hook(void) {
if (lx_spill_count == 0 && lx_spill_overflow == 0) { return; }
for (uint32_t j = 0; j < lx_spill_count; j += 1) {
lx_cleanup_render(&lx_spill_reports[j], stderr);
}
if (lx_spill_overflow > 0) {
fprintf(stderr, "cleanup: %u more failures (details dropped)\n", lx_spill_overflow);
}
}
void lx_cleanup_spill_free(void) {
/* ② §5.4：spill 记录里的载荷只是借用，不归它释放 */
free(lx_spill_reports);
lx_spill_reports = NULL;
lx_spill_count = 0;
lx_spill_cap = 0;
}
__thread lx_unwind_frame *lx_unwind_top;
__thread unsigned char lx_frame_arena[LX_FRAME_ARENA];
__thread uint32_t lx_frame_used;
__thread lx_unwind_frame *lx_frame_retire[LX_FRAME_RETIRE_MAX];
__thread int lx_frame_retire_n;
void *lx_frame_enter(lx_unwind_frame *f, size_t n) {
volatile lx_unwind_frame *vf = f;
vf->prev = lx_unwind_top;
vf->water = lx_frame_used;
vf->on_heap = 0;
vf->payload = (void *)0;
if (n) {
uint32_t need = (uint32_t)n;
if (lx_frame_used + need <= LX_FRAME_ARENA) {
vf->payload = lx_frame_arena + lx_frame_used;
lx_frame_used += (uint32_t)n;
} else {
vf->payload = malloc(n);
vf->on_heap = 1;
}
}
lx_unwind_top = f;
return vf->payload;
}
void *lx_slot_enter(lx_unwind_frame *f, size_t n) {
volatile lx_unwind_frame *vf = f;
/* 不写 `vf->prev`：调用方可能是函数级帧（`_lx_fn`，prev 是
* 外层链接，形参值槽进来一趟就把 prev 覆盖成自己，函数出口退链
* 退到自己 → longjmp 死循环）。单帧块帧的 prev 也没人读——
* `restore_unwind_to` 的单帧层只 `lx_slot_exit`，chained 层走
* `lx_frame_enter` 自己写 prev。 */
vf->water = lx_frame_used;
vf->on_heap = 0;
vf->payload = (void *)0;
if (n) {
uint32_t need = (uint32_t)n;
if (lx_frame_used + need <= LX_FRAME_ARENA) {
vf->payload = lx_frame_arena + lx_frame_used;
lx_frame_used += (uint32_t)n;
} else {
vf->payload = malloc(n);
vf->on_heap = 1;
}
}
return vf->payload;
}
void lx_frame_pop(void) { volatile lx_unwind_frame *vf = lx_unwind_top; lx_unwind_top = vf->prev; }
void lx_frame_release(lx_unwind_frame *f) {
volatile lx_unwind_frame *vf = f;
if (vf->on_heap && vf->payload) {
free(vf->payload);
vf->payload = (void *)0;
vf->on_heap = 0;
} else if (vf->water < lx_frame_used) {
lx_frame_used = vf->water;
}
}
void lx_slot_exit(lx_unwind_frame *f) {
if (lx_frame_retire_n < LX_FRAME_RETIRE_MAX) {
lx_frame_retire[lx_frame_retire_n++] = f;
} else {
lx_frame_release(f);
}
}
void lx_frame_exit(void) {
volatile lx_unwind_frame *vf = lx_unwind_top;
lx_unwind_top = vf->prev;
lx_slot_exit((lx_unwind_frame *)vf);
}
void lx_frame_retire_flush(void) {
while (lx_frame_retire_n > 0) {
lx_frame_release(lx_frame_retire[--lx_frame_retire_n]);
}
}
__thread int lx_panicking;
int lx_any_panicking;
__thread lx_str lx_panic_msg;
__thread const char *lx_panic_file;
__thread int64_t lx_panic_line;
void lx_panic_die_lx_at(lx_str msg, const char *file, int64_t line) {
fflush(stderr);
fprintf(stderr, "panic: %.*s\n", (int)msg.len, msg.data);
if (file && line > 0) fprintf(stderr, "  at %s:%lld\n", file, (long long)line);
exit(1);
}
void lx_panic_die_at(const char *msg, const char *file, int64_t line) {
fflush(stderr);
fprintf(stderr, "panic: %s\n", msg);
if (file && line > 0) fprintf(stderr, "  at %s:%lld\n", file, (long long)line);
exit(1);
}
void lx_panic_rethrow(void) {
if (lx_unwind_top) longjmp(lx_unwind_top->jb, 1);
fflush(stderr);
fprintf(stderr, "panic: %.*s\n", (int)lx_panic_msg.len, lx_panic_msg.data);
if (lx_panic_file && lx_panic_line > 0) fprintf(stderr, "  at %s:%lld\n", lx_panic_file, (long long)lx_panic_line);
exit(101);
}
void lx_panic_raise_at(lx_str msg, const char *file, int64_t line) {
lx_panic_file = file;
lx_panic_line = line;
if (lx_panicking) {
fflush(stderr);
fprintf(stderr, "panic during cleanup: %.*s\n", (int)msg.len, msg.data);
abort();
}
__atomic_store_n(&lx_any_panicking, 1, __ATOMIC_RELAXED);
lx_panicking = 1;
lx_panic_msg = msg;
if (msg.data) lx_gc_root_add((void *)msg.data);
lx_panic_rethrow();
}
void lx_panic_raise(lx_str msg) { lx_panic_raise_at(msg, (const char *)0, 0); }
void lx_cleanup_caught(lx_cleanup_report *r, uint32_t site) {
if (!r->has_panic) {
lx_cleanup_push(r, site, LX_CK_PANIC, 0);
r->has_panic = 1;
r->panic_msg = lx_panic_msg;
}
}
void *lx_gc_new(size_t n);
void *lx_gc_new_raw(size_t n);
int64_t lx_str_len(lx_str s) { return s.len; }
bool lx_str_eq(lx_str a, lx_str b) {
if (a.len != b.len) return false;
return a.len == 0 || memcmp(a.data, b.data, (size_t)a.len) == 0;
}
uint64_t lx_mix64(uint64_t x) {
x ^= x >> 33; x *= 0xff51afd7ed558ccdULL; x ^= x >> 33;
return x;
}
uint64_t lx_f64_bits(double v) {
uint64_t u; if (v == 0.0) v = 0.0; memcpy(&u, &v, sizeof u); return u;
}
uint64_t lx_str_hash_seeded(lx_str s, uint64_t seed) {
uint64_t h = seed;
for (int64_t i = 0; i < s.len; i += 1) { h ^= (unsigned char)s.data[i]; h *= 1099511628211ULL; }
return h;
}
int32_t lx_str_cmp(lx_str a, lx_str b) {
int64_t n = a.len < b.len ? a.len : b.len;
if (n > 0) {
int c = memcmp(a.data, b.data, (size_t)n);
if (c != 0) return c < 0 ? -1 : 1;
}
if (a.len < b.len) return -1;
if (a.len > b.len) return 1;
return 0;
}
lx_str lx_ffi_str_copy(const char *data, int64_t len) {
if (len <= 0) return (lx_str){ "", 0 };
char *p = lx_gc_new_raw((size_t)len + 1);
if (!p) { fprintf(stderr, "panic: out of memory\n"); exit(1); }
memcpy(p, data, (size_t)len);
p[len] = 0;
return (lx_str){ p, len };
}
lx_str lx_ffi_str_cstr(const char *s) {
if (!s) return (lx_str){ "", 0 };
return lx_ffi_str_copy(s, (int64_t)strlen(s));
}
char *lx_ffi_str_cstr_dup(lx_str s) {
char *p = (char *)malloc((size_t)s.len + 1);
if (!p) { fprintf(stderr, "panic: out of memory\n"); exit(1); }
if (s.len > 0) memcpy(p, s.data, (size_t)s.len);
p[s.len] = 0;
return p;
}
lx_str lx_str_concat(lx_str a, lx_str b) {
int64_t n = a.len + b.len;
char *p = lx_gc_new_raw((size_t)n + 1);
if (!p) { fprintf(stderr, "panic: out of memory\n"); exit(1); }
memcpy(p, a.data, (size_t)a.len);
memcpy(p + a.len, b.data, (size_t)b.len);
p[n] = '\0';
return (lx_str){ p, n };
}
lx_str lx_str_slice(lx_str s, int64_t lo, int64_t hi, const char *file, int64_t line) {
if (lo < 0 || hi < lo || hi > s.len) { lx_panic_die_at("string slice out of bounds", file, line); }
return (lx_str){ s.data + lo, hi - lo };
}
lx_str lx_str_from_i64(int64_t v) {
char buf[32];
int n = snprintf(buf, sizeof buf, "%lld", (long long)v);
char *p = lx_gc_new_raw((size_t)n + 1);
if (!p) { fprintf(stderr, "panic: out of memory\n"); exit(1); }
memcpy(p, buf, (size_t)n + 1);
return (lx_str){ p, n };
}
lx_str lx_str_from_u64(uint64_t v) {
char buf[32];
int n = snprintf(buf, sizeof buf, "%llu", (unsigned long long)v);
char *p = lx_gc_new_raw((size_t)n + 1);
if (!p) { fprintf(stderr, "panic: out of memory\n"); exit(1); }
memcpy(p, buf, (size_t)n + 1);
return (lx_str){ p, n };
}
lx_str lx_str_from_f64(double v) {
char buf[32];
int n = snprintf(buf, sizeof buf, "%g", v);
char *p = lx_gc_new_raw((size_t)n + 1);
if (!p) { fprintf(stderr, "panic: out of memory\n"); exit(1); }
memcpy(p, buf, (size_t)n + 1);
return (lx_str){ p, n };
}
lx_str lx_str_from_cp(uint32_t cp) {
char buf[4];
int n;
if (cp > 0x10FFFF || (cp >= 0xD800 && cp <= 0xDFFF)) cp = 0xFFFD;
if (cp < 0x80) {
buf[0] = (char)cp; n = 1;
} else if (cp < 0x800) {
buf[0] = (char)(0xC0 | (cp >> 6));
buf[1] = (char)(0x80 | (cp & 0x3F));
n = 2;
} else if (cp < 0x10000) {
buf[0] = (char)(0xE0 | (cp >> 12));
buf[1] = (char)(0x80 | ((cp >> 6) & 0x3F));
buf[2] = (char)(0x80 | (cp & 0x3F));
n = 3;
} else {
buf[0] = (char)(0xF0 | (cp >> 18));
buf[1] = (char)(0x80 | ((cp >> 12) & 0x3F));
buf[2] = (char)(0x80 | ((cp >> 6) & 0x3F));
buf[3] = (char)(0x80 | (cp & 0x3F));
n = 4;
}
char *p = lx_gc_new_raw((size_t)n + 1);
if (!p) { fprintf(stderr, "panic: out of memory\n"); exit(1); }
memcpy(p, buf, (size_t)n);
p[n] = '\0';
return (lx_str){ p, n };
}
lx_str lx_str_from_cps(const void *data, int64_t n) {
const uint32_t *cs = (const uint32_t *)data;
int64_t total = 0, k = 0, i;
for (i = 0; i < n; i++) {
uint32_t cp = cs[i];
if (cp > 0x10FFFF || (cp >= 0xD800 && cp <= 0xDFFF)) cp = 0xFFFD;
total += cp < 0x80 ? 1 : cp < 0x800 ? 2 : cp < 0x10000 ? 3 : 4;
}
char *p = lx_gc_new_raw((size_t)total + 1);
if (!p) { fprintf(stderr, "panic: out of memory\n"); exit(1); }
for (i = 0; i < n; i++) {
uint32_t cp = cs[i];
if (cp > 0x10FFFF || (cp >= 0xD800 && cp <= 0xDFFF)) cp = 0xFFFD;
if (cp < 0x80) {
p[k++] = (char)cp;
} else if (cp < 0x800) {
p[k++] = (char)(0xC0 | (cp >> 6));
p[k++] = (char)(0x80 | (cp & 0x3F));
} else if (cp < 0x10000) {
p[k++] = (char)(0xE0 | (cp >> 12));
p[k++] = (char)(0x80 | ((cp >> 6) & 0x3F));
p[k++] = (char)(0x80 | (cp & 0x3F));
} else {
p[k++] = (char)(0xF0 | (cp >> 18));
p[k++] = (char)(0x80 | ((cp >> 12) & 0x3F));
p[k++] = (char)(0x80 | ((cp >> 6) & 0x3F));
p[k++] = (char)(0x80 | (cp & 0x3F));
}
}
p[k] = '\0';
return (lx_str){ p, total };
}
             bool lx_str_from_utf8(const uint8_t *data, int64_t n, lx_str *out) {
int64_t i = 0;
while (i < n) {
uint8_t c = data[i];
if (c < 0x80) { i += 1; continue; }
int len = (c >= 0xF0) ? 4 : (c >= 0xE0) ? 3 : (c >= 0xC0) ? 2 : 0;
if (len == 0 || i + len > n) return false;
if (c == 0xC0 || c == 0xC1) return false;
if (len == 2 && c > 0xDF) return false;
if (len == 3 && (c < 0xE0 || c > 0xEF)) return false;
if (len == 4 && (c < 0xF0 || c > 0xF4)) return false;
for (int k = 1; k < len; k += 1) {
uint8_t _b = data[i + k];
if (_b < 0x80 || _b > 0xBF) return false;
}
if (len == 2) {
uint16_t cp = ((uint16_t)(c & 0x1F) << 6) | (uint16_t)(data[i+1] & 0x3F);
if (cp < 0x80) return false;
} else if (len == 3) {
uint16_t cp = ((uint16_t)(c & 0x0F) << 12) | ((uint16_t)(data[i+1] & 0x3F) << 6) | (uint16_t)(data[i+2] & 0x3F);
if (cp < 0x800) return false;
if (cp >= 0xD800 && cp <= 0xDFFF) return false;
} else if (len == 4) {
uint32_t cp = ((uint32_t)(c & 0x07) << 18) | ((uint32_t)(data[i+1] & 0x3F) << 12) | ((uint32_t)(data[i+2] & 0x3F) << 6) | (uint32_t)(data[i+3] & 0x3F);
if (cp < 0x10000 || cp > 0x10FFFF) return false;
}
i += len;
}
char *p = lx_gc_new_raw((size_t)n + 1);
if (!p) { fprintf(stderr, "panic: out of memory\n"); exit(1); }
if (n > 0) memcpy(p, data, (size_t)n);
p[n] = '\0';
*out = (lx_str){ p, n };
return true;
}
bool lx_str_parse_u64(lx_str s, uint64_t *out) {
int64_t i = 0;
if (s.len == 0) return false;
if (s.data[0] == '+' || s.data[0] == '-') return false;
uint64_t acc = 0;
for (; i < s.len; i += 1) {
unsigned char c = (unsigned char)s.data[i];
if (c < '0' || c > '9') return false;
unsigned d = (unsigned)(c - '0');
if (acc > (UINT64_MAX - d) / 10u) return false;
acc = acc * 10u + d;
}
*out = acc;
return true;
}
bool lx_str_parse_u32(lx_str s, uint32_t *out) {
uint64_t v = 0;
if (!lx_str_parse_u64(s, &v)) return false;
if (v > (uint64_t)UINT32_MAX) return false;
*out = (uint32_t)v;
return true;
}
bool lx_str_parse_u16(lx_str s, uint16_t *out) {
uint64_t v = 0;
if (!lx_str_parse_u64(s, &v)) return false;
if (v > (uint64_t)UINT16_MAX) return false;
*out = (uint16_t)v;
return true;
}
bool lx_str_parse_u8(lx_str s, uint8_t *out) {
uint64_t v = 0;
if (!lx_str_parse_u64(s, &v)) return false;
if (v > (uint64_t)UINT8_MAX) return false;
*out = (uint8_t)v;
return true;
}
bool lx_str_parse_hex_u64(lx_str s, uint64_t *out) {
int64_t i = 0;
if (s.len == 0) return false;
if (s.data[0] == '+' || s.data[0] == '-') return false;
if (s.len >= 2 && s.data[0] == '0' && (s.data[1] == 'x' || s.data[1] == 'X')) i = 2;
if (i >= s.len) return false;
uint64_t acc = 0;
for (; i < s.len; i += 1) {
unsigned char c = (unsigned char)s.data[i];
unsigned d;
if (c >= '0' && c <= '9') d = (unsigned)(c - '0');
else if (c >= 'a' && c <= 'f') d = (unsigned)(c - 'a' + 10);
else if (c >= 'A' && c <= 'F') d = (unsigned)(c - 'A' + 10);
else return false;
if (acc > (UINT64_MAX - d) / 16u) return false;
acc = acc * 16u + d;
}
*out = acc;
return true;
}
bool lx_str_parse_hex_i64(lx_str s, int64_t *out) {
uint64_t v = 0;
if (!lx_str_parse_hex_u64(s, &v)) return false;
if (v > (uint64_t)INT64_MAX) return false;
*out = (int64_t)v;
return true;
}
bool lx_str_parse_f64(lx_str s, double *out);
bool lx_str_parse_f32(lx_str s, float *out) {
double v = 0;
if (!lx_str_parse_f64(s, &v)) return false;
if (v < -FLT_MAX || v > FLT_MAX) return false;
*out = (float)v;
return true;
}
bool lx_str_parse_bool(lx_str s, bool *out) {
if (s.len == 4 && memcmp(s.data, "true", 4) == 0) { *out = true; return true; }
if (s.len == 5 && memcmp(s.data, "false", 5) == 0) { *out = false; return true; }
return false;
}
uint8_t lx_str_at(lx_str s, int64_t i, const char *file, int64_t line) {
if (i < 0 || i >= s.len) { lx_panic_die_at("string index out of bounds", file, line); }
return (uint8_t)s.data[i];
}
char *lx_io_cstr(lx_str s) {
    char *p = lx_gc_new_raw((size_t)s.len + 1);
    if (!p) { fprintf(stderr, "panic: out of memory\n"); exit(1); }
    if (s.len > 0) memcpy(p, s.data, (size_t)s.len);
    p[s.len] = '\0';
    return p;
}
int32_t lx_io_class(int32_t e) {
    if (e == ENOENT) return 1;
    if (e == EACCES || e == EPERM) return 2;
    return 3;
}
lx_str lx_io_msg(const char *what, lx_str path, int32_t e) {
    const char *d = strerror(e);
    int64_t wn = (int64_t)strlen(what);
    int64_t dn = (int64_t)strlen(d);
    int64_t n = wn + 2 + dn + 2 + path.len;
    char *p = lx_gc_new_raw((size_t)n + 1);
    if (!p) { fprintf(stderr, "panic: out of memory\n"); exit(1); }
    memcpy(p, what, (size_t)wn);
    memcpy(p + wn + 2, d, (size_t)dn);
    if (path.len > 0) memcpy(p + wn + 2 + dn + 2, path.data, (size_t)path.len);
    p[wn] = ':'; p[wn + 1] = ' ';
    p[wn + 2 + dn] = ':'; p[wn + 2 + dn + 1] = ' ';
    p[n] = '\0';
    return (lx_str){ p, n };
}
int32_t lx_io_file_kind(lx_str path, int64_t *out_kind, lx_str *msg) {
    *out_kind = 2;
    if (path.len <= 0) { *msg = lx_io_msg("stat", path, ENOENT); return lx_io_class(ENOENT); }
    if (memchr(path.data, '\0', (size_t)path.len)) {
        *msg = lx_io_msg("stat", path, EINVAL);
        return lx_io_class(EINVAL);
    }
#ifdef _WIN32
    char *p = lx_io_cstr(path);
    DWORD a = GetFileAttributesA(p);
    if (a == INVALID_FILE_ATTRIBUTES) {
        DWORD le = GetLastError();
        int e = (le == ERROR_FILE_NOT_FOUND || le == ERROR_PATH_NOT_FOUND) ? ENOENT
              : (le == ERROR_ACCESS_DENIED ? EACCES : EIO);
        *msg = lx_io_msg("stat", path, e);
        return lx_io_class(e);
    }
    *out_kind = (a & FILE_ATTRIBUTE_DIRECTORY) ? 1 : 0;
    return 0;
#else
    char *p = lx_io_cstr(path);
    struct stat st;
    if (stat(p, &st) != 0) {
        int e = errno;
        *msg = lx_io_msg("stat", path, e);
        return lx_io_class(e);
    }
    {
        unsigned int mode_kind = (unsigned int)(st.st_mode & S_IFMT);
        if (mode_kind == S_IFDIR) *out_kind = 1;
        else if (mode_kind == S_IFREG) *out_kind = 0;
        else *out_kind = 2;
    }
    return 0;
#endif
}
int32_t lx_io_list_dir(lx_str path, lx_str *out, lx_str *msg) {
    *out = (lx_str){ NULL, 0 };
    if (path.len <= 0) { *msg = lx_io_msg("read_dir", path, ENOENT); return lx_io_class(ENOENT); }
    if (memchr(path.data, '\0', (size_t)path.len)) {
        *msg = lx_io_msg("read_dir", path, EINVAL);
        return lx_io_class(EINVAL);
    }
    size_t cap = 256, len = 0;
    char *buf = (char *)malloc(cap);
    if (!buf) { fprintf(stderr, "panic: out of memory\n"); exit(1); }
#ifdef _WIN32
    char *p = lx_io_cstr(path);
    size_t pl = strlen(p);
    size_t need = pl + 3;
    char *pat = (char *)malloc(need);
    if (!pat) { free(buf); fprintf(stderr, "panic: out of memory\n"); exit(1); }
    memcpy(pat, p, pl);
    if (pl == 0 || (pat[pl - 1] != '/' && pat[pl - 1] != '\\')) pat[pl++] = '\\';
    pat[pl++] = '*';
    pat[pl] = '\0';
    WIN32_FIND_DATAA fd;
    HANDLE h = FindFirstFileA(pat, &fd);
    free(pat);
    if (h == INVALID_HANDLE_VALUE) {
        DWORD le = GetLastError();
        int e = (le == ERROR_FILE_NOT_FOUND || le == ERROR_PATH_NOT_FOUND) ? ENOENT
              : (le == ERROR_ACCESS_DENIED ? EACCES : EIO);
        free(buf);
        *msg = lx_io_msg("read_dir", path, e);
        return lx_io_class(e);
    }
    do {
        const char *nm = fd.cFileName;
        if (strcmp(nm, ".") == 0 || strcmp(nm, "..") == 0) continue;
        size_t nl = strlen(nm);
        if (len + nl + 1 > cap) {
            while (len + nl + 1 > cap) cap *= 2;
            char *nb = (char *)realloc(buf, cap);
            if (!nb) { FindClose(h); free(buf); fprintf(stderr, "panic: out of memory\n"); exit(1); }
            buf = nb;
        }
        memcpy(buf + len, nm, nl);
        len += nl;
        buf[len++] = '\0';
    } while (FindNextFileA(h, &fd));
    FindClose(h);
#else
    char *p = lx_io_cstr(path);
    DIR *d = opendir(p);
    if (!d) {
        int e = errno;
        free(buf);
        *msg = lx_io_msg("read_dir", path, e);
        return lx_io_class(e);
    }
    struct dirent *ent;
    while ((ent = readdir(d)) != NULL) {
        const char *nm = ent->d_name;
        if (strcmp(nm, ".") == 0 || strcmp(nm, "..") == 0) continue;
        size_t nl = strlen(nm);
        if (len + nl + 1 > cap) {
            while (len + nl + 1 > cap) cap *= 2;
            char *nb = (char *)realloc(buf, cap);
            if (!nb) { closedir(d); free(buf); fprintf(stderr, "panic: out of memory\n"); exit(1); }
            buf = nb;
        }
        memcpy(buf + len, nm, nl);
        len += nl;
        buf[len++] = '\0';
    }
    closedir(d);
#endif
    {
        char *g = lx_gc_new_raw(len + 1);
        if (!g) { free(buf); fprintf(stderr, "panic: out of memory\n"); exit(1); }
        if (len > 0) memcpy(g, buf, len);
        g[len] = '\0';
        free(buf);
        *out = (lx_str){ g, (int64_t)len };
    }
    return 0;
}
int32_t lx_io_read_file(lx_str path, lx_str *out, lx_str *msg) {
    int32_t e = 0;
    size_t cap = 4096, len = 0, got = 0;
    char *buf = (char *)malloc(cap);
    FILE *f = fopen(lx_io_cstr(path), "rb");
    if (!f) { free(buf); e = errno; *msg = lx_io_msg("read", path, e); return lx_io_class(e); }
    if (!buf) { fclose(f); *msg = lx_io_msg("read", path, ENOMEM); return 3; }
    for (;;) {
        if (len == cap) {
            size_t nc = cap * 2;
            char *nb = (char *)realloc(buf, nc);
            if (!nb) { free(buf); fclose(f); *msg = lx_io_msg("read", path, ENOMEM); return 3; }
            buf = nb; cap = nc;
        }
        got = fread(buf + len, 1, cap - len, f);
        len += got;
        if (got == 0) break;
    }
    if (ferror(f)) e = errno;
    fclose(f);
    if (e != 0) { free(buf); *msg = lx_io_msg("read", path, e); return lx_io_class(e); }
    {
        char *p = lx_gc_new_raw(len + 1);
        if (!p) { free(buf); fprintf(stderr, "panic: out of memory\n"); exit(1); }
        if (len > 0) memcpy(p, buf, len);
        p[len] = '\0';
        free(buf);
        *out = (lx_str){ p, (int64_t)len };
    }
    return 0;
}
int32_t lx_io_write_file(lx_str path, lx_str data, int32_t append, int64_t *nb, lx_str *msg) {
    int32_t e = 0;
    const char *what = append ? "append" : "write";
    FILE *f = fopen(lx_io_cstr(path), append ? "ab" : "wb");
    if (!f) { e = errno; *msg = lx_io_msg(what, path, e); return lx_io_class(e); }
    if (data.len > 0) {
        size_t w = fwrite(data.data, 1, (size_t)data.len, f);
        if (w < (size_t)data.len) e = errno;
    }
    if (fclose(f) != 0 && e == 0) e = errno;
    if (e != 0) { *msg = lx_io_msg(what, path, e); return lx_io_class(e); }
    *nb = data.len;
    return 0;
}
int32_t lx_io_read_line(lx_str *out, lx_str *msg) {
    size_t cap = 128, len = 0;
    int c = 0;
    int32_t e = 0;
    char *buf = (char *)malloc(cap);
    if (!buf) { *msg = lx_io_msg("read", (lx_str){ "stdin", 5 }, ENOMEM); return 3; }
    fflush(stdout);
    while ((c = fgetc(stdin)) != EOF) {
        if (c == '\n') break;
        if (len == cap) {
            size_t nc = cap * 2;
            char *nb = (char *)realloc(buf, nc);
            if (!nb) { free(buf); *msg = lx_io_msg("read", (lx_str){ "stdin", 5 }, ENOMEM); return 3; }
            buf = nb; cap = nc;
        }
        buf[len++] = (char)c;
    }
    if (c == EOF && ferror(stdin)) e = errno;
    if (e != 0) { free(buf); *msg = lx_io_msg("read", (lx_str){ "stdin", 5 }, e); return 3; }
    if (c == EOF && len == 0) { free(buf); return 1; }
    if (len > 0 && buf[len - 1] == '\r') len -= 1;
    {
        char *p = lx_gc_new_raw(len + 1);
        if (!p) { free(buf); fprintf(stderr, "panic: out of memory\n"); exit(1); }
        if (len > 0) memcpy(p, buf, len);
        p[len] = '\0';
        free(buf);
        *out = (lx_str){ p, (int64_t)len };
    }
    return 0;
}
int32_t lx_proc_spawn(lx_str cmd, lx_str *args, int64_t nargs, int32_t cap, lx_proc_handle **out, lx_str *msg) {
    int fds[2] = { -1, -1 };
    if (cap) {
        if (pipe(fds) != 0) {
            *msg = (lx_str){ "spawn_process: 无法创建管道", 23 };
            return 3;
        }
    }
    pid_t pid = fork();
    if (pid < 0) {
        if (cap) { close(fds[0]); close(fds[1]); }
        *msg = (lx_str){ "spawn_process: fork 失败", 18 };
        return 5;
    }
    if (pid == 0) {
        /* 子进程：stdout 接管道，stdin/stderr 继承；execvp 失败 _exit(127) */
        if (cap) {
            dup2(fds[1], STDOUT_FILENO);
            close(fds[0]); close(fds[1]);
        }
        char **av = (char **)malloc((size_t)(nargs + 2) * sizeof(char *));
        if (!av) { _exit(127); }
        av[0] = (char *)malloc(cmd.len + 1);
        if (!av[0]) { _exit(127); }
        if (cmd.len > 0) memcpy(av[0], cmd.data, cmd.len);
        av[0][cmd.len] = '\0';
        for (int64_t i = 0; i < nargs; i += 1) {
            av[i + 1] = (char *)malloc(args[i].len + 1);
            if (!av[i + 1]) { _exit(127); }
            if (args[i].len > 0) memcpy(av[i + 1], args[i].data, args[i].len);
            av[i + 1][args[i].len] = '\0';
        }
        av[nargs + 1] = NULL;
        execvp((char *)av[0], av);
        _exit(127); /* execvp 只在失败时返回 */
    }
    /* 父进程 */
    if (cap) { close(fds[1]); }
    lx_proc_handle *h = (lx_proc_handle *)malloc(sizeof(lx_proc_handle));
    if (!h) {
        if (cap) close(fds[0]);
        *msg = (lx_str){ "spawn_process: 句柄分配失败", 24 };
        return 3;
    }
    h->pid = pid;
    h->cap = cap ? fds[0] : -1;
    h->buf = NULL;
    h->len = 0;
    h->waited = 0;
    *out = h;
    return 0;
}
void lx_proc_drain(lx_proc_handle *h) {
    if (!h || h->cap < 0 || h->waited) { return; }
    int64_t cap = 65536, len = 0;
    char *buf = (char *)malloc((size_t)cap);
    if (!buf) { close(h->cap); h->cap = -1; return; }
    for (;;) {
        ssize_t n = read(h->cap, buf + len, (size_t)(cap - len));
        if (n < 0) { if (errno == EINTR) { continue; } break; }
        if (n == 0) { break; }
        len += n;
        if (len == cap) {
            char *grown = (char *)malloc((size_t)cap * 2);
            if (!grown) { break; }
            memcpy(grown, buf, (size_t)len);
            free(buf);  /* 缓冲是 malloc 的，直接 free 后换大缓冲 */
            buf = grown; cap *= 2;
        }
    }
    close(h->cap);
    h->cap = -1;
    free(h->buf);
    h->buf = buf;
    h->len = len;
}
int32_t lx_proc_wait(lx_proc_handle *h, int32_t *code, lx_str *msg) {
    if (!h) { *msg = (lx_str){ "proc_wait: 句柄为空", 14 }; return 3; }
    if (h->waited) { *msg = (lx_str){ "proc_wait: 进程已等待过", 17 }; return 4; }
    lx_proc_drain(h);
    int st = 0;
    if (waitpid(h->pid, &st, 0) < 0) {
        *msg = (lx_str){ "proc_wait: waitpid 失败", 19 };
        return 3;
    }
    h->waited = 1;
    if (WIFEXITED(st)) { *code = WEXITSTATUS(st); return 0; }
    if (WIFSIGNALED(st)) { *code = 128 + WTERMSIG(st); return 0; }
    *code = -1;
    return 0;
}
int32_t lx_proc_output(lx_proc_handle *h, char **buf, int64_t *len, lx_str *msg) {
    if (!h) { *msg = (lx_str){ "proc_output: 句柄为空", 15 }; return 3; }
    if (h->waited) { *msg = (lx_str){ "proc_output: 进程已等待过", 19 }; return 4; }
    lx_proc_drain(h);
    int st = 0;
    if (waitpid(h->pid, &st, 0) < 0) {
        *msg = (lx_str){ "proc_output: waitpid 失败", 20 };
        return 3;
    }
    h->waited = 1;
    *buf = h->buf; *len = h->len;
    h->buf = NULL; h->len = 0;
    return 0;
}
int32_t lx_proc_kill(lx_proc_handle *h, lx_str *msg) {
    if (!h) { *msg = (lx_str){ "proc_kill: 句柄为空", 14 }; return 3; }
    if (h->waited) { *msg = (lx_str){ "proc_kill: 进程已退出", 14 }; return 4; }
    if (kill(h->pid, SIGKILL) != 0) {
        *msg = (lx_str){ "proc_kill: kill 失败", 16 };
        return 3;
    }
    return 0;
}
void lx_proc_close(lx_proc_handle *h) {
    if (!h) { return; }
    if (!h->waited) {
        kill(h->pid, SIGKILL);
        int st = 0;
        waitpid(h->pid, &st, 0); /* 回收；失败也别留句柄 */
    }
    if (h->cap >= 0) { close(h->cap); }
    free(h->buf);
    free(h);
}
void lx_gc_wait_block_begin(void);
void lx_gc_wait_block_end(void);
lx_str lx_net_lit(const char *s) {
    int64_t n = (int64_t)strlen(s);
    char *p = lx_gc_new_raw((size_t)n + 1);
    if (!p) { fprintf(stderr, "panic: out of memory\n"); exit(1); }
    memcpy(p, s, (size_t)n + 1);
    return (lx_str){ p, n };
}
lx_str lx_net_err(const char *what, int32_t e) {
    const char *d = strerror((int)e);
    if (!d) d = "unknown error";
    int64_t wn = (int64_t)strlen(what);
    int64_t dn = (int64_t)strlen(d);
    char *p = lx_gc_new_raw((size_t)(wn + 2 + dn) + 1);
    if (!p) { fprintf(stderr, "panic: out of memory\n"); exit(1); }
    memcpy(p, what, (size_t)wn);
    p[wn] = ':'; p[wn + 1] = ' ';
    memcpy(p + wn + 2, d, (size_t)dn);
    p[wn + 2 + dn] = '\0';
    return (lx_str){ p, wn + 2 + dn };
}
lx_str lx_net_detail(const char *what, const char *d) {
    if (!d) d = "unknown error";
    int64_t wn = (int64_t)strlen(what);
    int64_t dn = (int64_t)strlen(d);
    char *p = lx_gc_new_raw((size_t)(wn + 2 + dn) + 1);
    if (!p) { fprintf(stderr, "panic: out of memory\n"); exit(1); }
    memcpy(p, what, (size_t)wn);
    p[wn] = ':'; p[wn + 1] = ' ';
    memcpy(p + wn + 2, d, (size_t)dn);
    p[wn + 2 + dn] = '\0';
    return (lx_str){ p, wn + 2 + dn };
}
int32_t lx_file_open(lx_str path, int32_t create, int64_t *out_fd, lx_str *msg) {
    *out_fd = -1;
    if (path.len <= 0) { *msg = lx_net_lit("File: 路径不能为空"); return 1; }
    if (memchr(path.data, '\0', (size_t)path.len)) { *msg = lx_net_lit("File: 路径包含 NUL 字节"); return 1; }
    char *p = (char *)malloc((size_t)path.len + 1);
    if (!p) { *msg = lx_net_lit("File: 内存不足"); return 3; }
    memcpy(p, path.data, (size_t)path.len);
    p[path.len] = '\0';
    int flags = create ? (O_WRONLY | O_CREAT | O_TRUNC) : O_RDONLY;
    int fd;
    do { fd = open(p, flags, 0644); } while (fd < 0 && errno == EINTR);
    int e = errno;
    free(p);
    if (fd < 0) { *msg = lx_net_detail(create ? "File create" : "File open", strerror(e)); return 2; }
    *out_fd = (int64_t)fd;
    return 0;
}
int32_t lx_file_read(int64_t fd, int64_t max, char **out, int64_t *outlen, lx_str *msg) {
    *out = NULL; *outlen = 0;
    if (fd < 0) { *msg = lx_net_lit("File: 无效句柄"); return 1; }
    if (max < 0) { *msg = lx_net_lit("File: max 不能为负"); return 1; }
    if (max == 0) return 0;
    if (max > 67108864) { *msg = lx_net_lit("File: max 超过 64 MiB 上限"); return 1; }
    char *buf = (char *)malloc((size_t)max);
    if (!buf) { *msg = lx_net_lit("File: 内存不足"); return 3; }
    for (;;) {
        ssize_t n = read((int)fd, buf, (size_t)max);
        if (n < 0) {
            int e = errno;
            if (e == EINTR) continue;
            free(buf);
            *msg = lx_net_detail("File read", strerror(e));
            return 2;
        }
        if (n == 0) { free(buf); return 0; }
        *out = buf; *outlen = (int64_t)n;
        return 0;
    }
}
int32_t lx_file_write(int64_t fd, const char *data, int64_t len, lx_str *msg) {
    if (fd < 0) { *msg = lx_net_lit("File: 无效句柄"); return 1; }
    if (len < 0 || (len > 0 && !data)) { *msg = lx_net_lit("File: 参数非法"); return 1; }
    int64_t off = 0;
    while (off < len) {
        int64_t chunk = len - off;
        if (chunk > 1073741824) chunk = 1073741824;
        ssize_t n = write((int)fd, data + off, (size_t)chunk);
        if (n < 0) {
            int e = errno;
            if (e == EINTR) continue;
            *msg = lx_net_detail("File write", strerror(e));
            return 2;
        }
        if (n == 0) { *msg = lx_net_lit("File write: 写入 0 字节"); return 2; }
        off += (int64_t)n;
    }
    return 0;
}
int32_t lx_file_close(int64_t fd, lx_str *msg) {
    if (fd < 0) return 0;
    if (close((int)fd) != 0) {
        int e = errno;
        if (e == EINTR) return 0;
        *msg = lx_net_detail("File close", strerror(e));
        return 2;
    }
    return 0;
}
int32_t lx_io_mkdir(lx_str path, lx_str *msg) {
    if (path.len <= 0) { *msg = lx_io_msg("mkdir", path, ENOENT); return lx_io_class(ENOENT); }
    if (memchr(path.data, '\0', (size_t)path.len)) { *msg = lx_io_msg("mkdir", path, EINVAL); return lx_io_class(EINVAL); }
    char *p = lx_io_cstr(path);
    if (mkdir(p, 0755) != 0) { int e = errno; *msg = lx_io_msg("mkdir", path, e); return lx_io_class(e); }
    return 0;
}
int32_t lx_io_remove_file(lx_str path, lx_str *msg) {
    if (path.len <= 0) { *msg = lx_io_msg("remove", path, ENOENT); return lx_io_class(ENOENT); }
    if (memchr(path.data, '\0', (size_t)path.len)) { *msg = lx_io_msg("remove", path, EINVAL); return lx_io_class(EINVAL); }
    char *p = lx_io_cstr(path);
    if (unlink(p) != 0) { int e = errno; *msg = lx_io_msg("remove", path, e); return lx_io_class(e); }
    return 0;
}
int32_t lx_io_remove_dir(lx_str path, lx_str *msg) {
    if (path.len <= 0) { *msg = lx_io_msg("rmdir", path, ENOENT); return lx_io_class(ENOENT); }
    if (memchr(path.data, '\0', (size_t)path.len)) { *msg = lx_io_msg("rmdir", path, EINVAL); return lx_io_class(EINVAL); }
    char *p = lx_io_cstr(path);
    if (rmdir(p) != 0) { int e = errno; *msg = lx_io_msg("rmdir", path, e); return lx_io_class(e); }
    return 0;
}
int32_t lx_io_rename(lx_str from, lx_str to, lx_str *msg) {
    if (from.len <= 0 || to.len <= 0) { *msg = lx_io_msg("rename", from, ENOENT); return lx_io_class(ENOENT); }
    if (memchr(from.data, '\0', (size_t)from.len) || memchr(to.data, '\0', (size_t)to.len)) {
        *msg = lx_io_msg("rename", from, EINVAL); return lx_io_class(EINVAL);
    }
    char *pf = lx_io_cstr(from);
    char *pt = lx_io_cstr(to);
    if (rename(pf, pt) != 0) { int e = errno; *msg = lx_io_msg("rename", from, e); return lx_io_class(e); }
    return 0;
}
int32_t lx_io_metadata(lx_str path, int64_t *out_kind, int64_t *out_len, int64_t *out_mtime, lx_str *msg) {
    *out_kind = 2; *out_len = 0; *out_mtime = 0;
    if (path.len <= 0) { *msg = lx_io_msg("stat", path, ENOENT); return lx_io_class(ENOENT); }
    if (memchr(path.data, '\0', (size_t)path.len)) { *msg = lx_io_msg("stat", path, EINVAL); return lx_io_class(EINVAL); }
    char *p = lx_io_cstr(path);
    struct stat st;
    if (stat(p, &st) != 0) { int e = errno; *msg = lx_io_msg("stat", path, e); return lx_io_class(e); }
    unsigned int mk = (unsigned int)(st.st_mode & S_IFMT);
    if (mk == S_IFDIR) *out_kind = 1;
    else if (mk == S_IFREG) *out_kind = 0;
    else *out_kind = 2;
    *out_len = (int64_t)st.st_size;
    *out_mtime = (int64_t)st.st_mtime;
    return 0;
}
int32_t lx_file_seek(int64_t fd, int64_t offset, int64_t whence, int64_t *out_pos, lx_str *msg) {
    *out_pos = -1;
    if (fd < 0) { *msg = lx_net_lit("File: 无效句柄"); return 1; }
    if (whence < 0 || whence > 2) { *msg = lx_net_lit("File: whence 必须是 0/1/2"); return 1; }
    off_t pos = lseek((int)fd, (off_t)offset, (int)whence);
    if (pos < 0) { int e = errno; *msg = lx_net_detail("File seek", strerror(e)); return 2; }
    *out_pos = (int64_t)pos;
    return 0;
}
int32_t lx_file_flush(int64_t fd, lx_str *msg) {
    if (fd < 0) { *msg = lx_net_lit("File: 无效句柄"); return 1; }
    if (fsync((int)fd) != 0) { int e = errno; *msg = lx_net_detail("File flush", strerror(e)); return 2; }
    return 0;
}
int32_t lx_net_connect(lx_str host, int32_t port, int64_t *out_fd, lx_str *msg) {
    if (port <= 0 || port > 65535) { *msg = lx_net_lit("connect: 端口必须在 1..65535"); return 1; }
    if (host.len <= 0) { *msg = lx_net_lit("connect: 主机为空"); return 1; }
    char *h = (char *)malloc((size_t)host.len + 1);
    if (!h) { *msg = lx_net_lit("connect: 内存不足"); return 3; }
    if (host.len > 0) memcpy(h, host.data, (size_t)host.len);
    h[host.len] = '\0';
    char portbuf[16];
    snprintf(portbuf, sizeof portbuf, "%d", (int)port);
    struct addrinfo hints;
    memset(&hints, 0, sizeof hints);
    hints.ai_family = AF_UNSPEC;
    hints.ai_socktype = SOCK_STREAM;
    hints.ai_protocol = IPPROTO_TCP;
    struct addrinfo *res = NULL;
    lx_gc_wait_block_begin();
    int gai = getaddrinfo(h, portbuf, &hints, &res);
    lx_gc_wait_block_end();
    free(h);
    if (gai != 0) { *msg = lx_net_detail("connect 地址解析", gai_strerror(gai)); return 2; }
    int last = 0;
    int64_t got = -1;
    for (struct addrinfo *ai = res; ai; ai = ai->ai_next) {
        int fd = socket(ai->ai_family, ai->ai_socktype, ai->ai_protocol);
        if (fd < 0) { last = errno; continue; }
        { int _one = 1; setsockopt(fd, SOL_SOCKET, SO_NOSIGPIPE, &_one, (socklen_t)sizeof _one); }
        int rc;
        lx_gc_wait_block_begin();
        do { rc = connect(fd, ai->ai_addr, ai->ai_addrlen); } while (rc < 0 && errno == EINTR);
        int ce = errno;
        lx_gc_wait_block_end();
        if (rc == 0) { got = (int64_t)fd; break; }
        last = ce;
        close(fd);
    }
    freeaddrinfo(res);
    if (got < 0) { *msg = lx_net_err("connect", last ? last : ECONNREFUSED); return 2; }
    *out_fd = got;
    return 0;
}
int32_t lx_net_send(int64_t fd, const char *data, int64_t len, lx_str *msg) {
    if (fd < 0) { *msg = lx_net_lit("send: 无效句柄"); return 1; }
    if (len < 0 || (len > 0 && !data)) { *msg = lx_net_lit("send: 参数非法"); return 1; }
    int64_t off = 0;
    while (off < len) {
        int64_t chunk = len - off;
        if (chunk > 1073741824) chunk = 1073741824;
        lx_gc_wait_block_begin();
        ssize_t n = send((int)fd, data + off, (size_t)chunk, 0);
        int e = errno;
        lx_gc_wait_block_end();
        if (n < 0) {
            if (e == EINTR) continue;
            if (e == EAGAIN || e == EWOULDBLOCK) { *msg = lx_net_lit("timeout"); return 4; }
            *msg = lx_net_err("send", e);
            return 2;
        }
        if (n == 0) { *msg = lx_net_lit("send: 连接已关闭"); return 3; }
        off += (int64_t)n;
    }
    return 0;
}
int32_t lx_net_recv(int64_t fd, int64_t max, char **out, int64_t *outlen, lx_str *msg) {
    *out = NULL; *outlen = 0;
    if (fd < 0) { *msg = lx_net_lit("recv: 无效句柄"); return 1; }
    if (max < 0) { *msg = lx_net_lit("recv: max 不能为负"); return 1; }
    if (max == 0) return 0;
    if (max > 67108864) { *msg = lx_net_lit("recv: max 超过 64 MiB 上限"); return 1; }
    char *buf = (char *)malloc((size_t)max);
    if (!buf) { *msg = lx_net_lit("recv: 内存不足"); return 3; }
    for (;;) {
        lx_gc_wait_block_begin();
        ssize_t n = recv((int)fd, buf, (size_t)max, 0);
        int e = errno;
        lx_gc_wait_block_end();
        if (n < 0) {
            if (e == EINTR) continue;
            free(buf);
            if (e == EAGAIN || e == EWOULDBLOCK) { *msg = lx_net_lit("timeout"); return 4; }
            *msg = lx_net_err("recv", e);
            return 2;
        }
        if (n == 0) { free(buf); return 0; }
        *out = buf; *outlen = (int64_t)n;
        return 0;
    }
}
int32_t lx_net_shutdown(int64_t fd, lx_str *msg) {
    if (fd < 0) { *msg = lx_net_lit("shutdown: 无效句柄"); return 1; }
    if (shutdown((int)fd, SHUT_WR) != 0) {
        int e = errno;
        if (e == ENOTCONN) return 0;
        *msg = lx_net_err("shutdown", e);
        return 2;
    }
    return 0;
}
int32_t lx_net_close(int64_t fd, lx_str *msg) {
    if (fd < 0) return 0;
    if (close((int)fd) != 0) {
        int e = errno;
        if (e == EINTR) return 0;
        *msg = lx_net_err("close", e);
        return 2;
    }
    return 0;
}
int32_t lx_net_set_timeout(int64_t fd, int64_t ms, lx_str *msg) {
    if (fd < 0) { *msg = lx_net_lit("set_timeout: 无效句柄"); return 1; }
    if (ms < 0) { *msg = lx_net_lit("set_timeout: 毫秒数不能为负"); return 1; }
    struct timeval tv;
    tv.tv_sec = (time_t)(ms / 1000);
    tv.tv_usec = (suseconds_t)((ms % 1000) * 1000);
    if (setsockopt((int)fd, SOL_SOCKET, SO_RCVTIMEO, &tv, (socklen_t)sizeof tv) != 0 ||
        setsockopt((int)fd, SOL_SOCKET, SO_SNDTIMEO, &tv, (socklen_t)sizeof tv) != 0) {
        *msg = lx_net_err("set_timeout", errno);
        return 2;
    }
    return 0;
}
int lx_net_apply_reuse_opts(int64_t fd, int32_t reuse_addr, int32_t reuse_port, lx_str *msg) {
    if (reuse_addr) {
        int one = 1;
        if (setsockopt((int)fd, SOL_SOCKET, SO_REUSEADDR, &one, (socklen_t)sizeof one) != 0) {
            *msg = lx_net_err("socket option", errno);
            return 0;
        }
    }
    if (reuse_port) {
#ifdef SO_REUSEPORT
        int one = 1;
        if (setsockopt((int)fd, SOL_SOCKET, SO_REUSEPORT, &one, (socklen_t)sizeof one) != 0) {
            *msg = lx_net_err("socket option", errno);
            return 0;
        }
#else
        *msg = lx_net_lit("reuse_port: 当前平台不支持");
        return 0;
#endif
    }
    return 1;
}
int32_t lx_net_listen_options(lx_str host, int32_t port, int32_t reuse_addr, int32_t reuse_port, int64_t *out_fd, lx_str *msg) {
    if (port < 0 || port > 65535) { *msg = lx_net_lit("listen: 端口必须在 0..65535"); return 1; }
#ifdef SO_REUSEPORT
    (void)reuse_port;
#else
    if (reuse_port) { *msg = lx_net_lit("reuse_port: 当前平台不支持"); return 2; }
#endif
    if (host.len <= 0) { *msg = lx_net_lit("listen: 主机为空"); return 1; }
    char *h = (char *)malloc((size_t)host.len + 1);
    if (!h) { *msg = lx_net_lit("listen: 内存不足"); return 3; }
    if (host.len > 0) memcpy(h, host.data, (size_t)host.len);
    h[host.len] = '\0';
    char portbuf[16];
    snprintf(portbuf, sizeof portbuf, "%d", (int)port);
    struct addrinfo hints;
    memset(&hints, 0, sizeof hints);
    hints.ai_family = AF_UNSPEC;
    hints.ai_socktype = SOCK_STREAM;
    hints.ai_protocol = IPPROTO_TCP;
    hints.ai_flags = AI_PASSIVE;
    struct addrinfo *res = NULL;
    lx_gc_wait_block_begin();
    int gai = getaddrinfo(h, portbuf, &hints, &res);
    lx_gc_wait_block_end();
    free(h);
    if (gai != 0) { *msg = lx_net_detail("listen 地址解析", gai_strerror(gai)); return 2; }
    int last = 0;
    int64_t got = -1;
    for (struct addrinfo *ai = res; ai; ai = ai->ai_next) {
        int s = socket(ai->ai_family, ai->ai_socktype, ai->ai_protocol);
        if (s < 0) { last = errno; continue; }
        lx_str omsg = (lx_str){ NULL, 0 };
        if (!lx_net_apply_reuse_opts((int64_t)s, reuse_addr, reuse_port, &omsg)) {
            *msg = omsg;
            close(s);
            freeaddrinfo(res);
            return 2;
        }
        int r = bind(s, ai->ai_addr, ai->ai_addrlen);
        if (r == 0) { r = listen(s, 128); }
        if (r == 0) { got = (int64_t)s; break; }
        last = errno;
        close(s);
    }
    freeaddrinfo(res);
    if (got < 0) { *msg = lx_net_err("listen", last ? last : EADDRINUSE); return 2; }
    *out_fd = got;
    return 0;
}
int32_t lx_net_listen(lx_str host, int32_t port, int64_t *out_fd, lx_str *msg) {
    return lx_net_listen_options(host, port, 1, 0, out_fd, msg);
}
int32_t lx_net_accept(int64_t fd, int64_t *out_fd, lx_str *msg) {
    if (fd < 0) { *msg = lx_net_lit("accept: 无效句柄"); return 1; }
    /* macOS/BSD 的 accept 不认 SO_RCVTIMEO：监听 socket 设了超时则先用 poll 等可读，
       超时返回 4（"timeout"）；EINTR 时按剩余预算继续等。 */
    {
        struct timeval tv;
        socklen_t tvl = (socklen_t)sizeof tv;
        if (getsockopt((int)fd, SOL_SOCKET, SO_RCVTIMEO, &tv, &tvl) == 0 && (tv.tv_sec > 0 || tv.tv_usec > 0)) {
            int64_t budget = (int64_t)tv.tv_sec * 1000 + (int64_t)(tv.tv_usec + 999) / 1000;
            if (budget < 1) budget = 1;
            int64_t remain = budget;
            struct timespec t0;
            struct timespec t1;
            clock_gettime(CLOCK_MONOTONIC, &t0);
            for (;;) {
                struct pollfd pfd;
                pfd.fd = (int)fd;
                pfd.events = POLLIN;
                pfd.revents = 0;
                lx_gc_wait_block_begin();
                int pr = poll(&pfd, 1, (int)(remain > 2147483647 ? 2147483647 : remain));
                int pe = errno;
                lx_gc_wait_block_end();
                if (pr > 0) break;
                if (pr == 0) { *msg = lx_net_lit("timeout"); return 4; }
                if (pe != EINTR) { *msg = lx_net_err("accept", pe); return 2; }
                clock_gettime(CLOCK_MONOTONIC, &t1);
                int64_t el = (int64_t)(t1.tv_sec - t0.tv_sec) * 1000 + (int64_t)(t1.tv_nsec - t0.tv_nsec) / 1000000;
                remain = budget - el;
                if (remain <= 0) { *msg = lx_net_lit("timeout"); return 4; }
            }
        }
    }
    for (;;) {
        lx_gc_wait_block_begin();
        int c = accept((int)fd, NULL, NULL);
        int e = errno;
        lx_gc_wait_block_end();
        if (c >= 0) { *out_fd = (int64_t)c; return 0; }
        if (e == EINTR) continue;
        if (e == EAGAIN || e == EWOULDBLOCK || e == ETIMEDOUT) { *msg = lx_net_lit("timeout"); return 4; }
        *msg = lx_net_err("accept", e);
        return 2;
    }
}
int32_t lx_net_local_port(int64_t fd, int32_t *out_port, lx_str *msg) {
    if (fd < 0) { *msg = lx_net_lit("local_port: 无效句柄"); return 1; }
    struct sockaddr_storage ss;
    socklen_t len = (socklen_t)sizeof ss;
    memset(&ss, 0, sizeof ss);
    if (getsockname((int)fd, (struct sockaddr *)&ss, &len) != 0) {
        *msg = lx_net_err("local_port", errno);
        return 2;
    }
    if (ss.ss_family == AF_INET) {
        *out_port = (int32_t)ntohs(((struct sockaddr_in *)&ss)->sin_port);
        return 0;
    }
    if (ss.ss_family == AF_INET6) {
        *out_port = (int32_t)ntohs(((struct sockaddr_in6 *)&ss)->sin6_port);
        return 0;
    }
    *msg = lx_net_lit("local_port: 不支持的地址族");
    return 1;
}
int32_t lx_net_set_nodelay(int64_t fd, int32_t on, lx_str *msg) {
    if (fd < 0) { *msg = lx_net_lit("set_nodelay: 无效句柄"); return 1; }
    int v = on ? 1 : 0;
    if (setsockopt((int)fd, IPPROTO_TCP, TCP_NODELAY, &v, (socklen_t)sizeof v) != 0) {
        *msg = lx_net_err("set_nodelay", errno);
        return 2;
    }
    return 0;
}
int32_t lx_net_set_keepalive(int64_t fd, int32_t on, lx_str *msg) {
    if (fd < 0) { *msg = lx_net_lit("set_keepalive: 无效句柄"); return 1; }
    int v = on ? 1 : 0;
    if (setsockopt((int)fd, SOL_SOCKET, SO_KEEPALIVE, &v, (socklen_t)sizeof v) != 0) {
        *msg = lx_net_err("set_keepalive", errno);
        return 2;
    }
    return 0;
}
int32_t lx_net_udp_option(int64_t fd, int32_t opt, int64_t ival, lx_str s1, lx_str s2, lx_str *msg) {
    if (fd < 0) { *msg = lx_net_lit("udp_option: 无效句柄"); return 1; }
    if (opt == 1) {
        int v = ival ? 1 : 0;
        if (setsockopt((int)fd, SOL_SOCKET, SO_BROADCAST, &v, (socklen_t)sizeof v) != 0) {
            *msg = lx_net_err("set_broadcast", errno); return 2;
        }
        return 0;
    }
    if (opt == 2 || opt == 3) {
        char g[64];
        if (s1.len <= 0 || s1.len >= (int64_t)sizeof g) { *msg = lx_net_lit("udp_multicast: 组播地址必须是 IPv4 字面量"); return 1; }
        memcpy(g, s1.data, (size_t)s1.len); g[s1.len] = '\0';
        struct in_addr ga;
        if (inet_pton(AF_INET, g, &ga) != 1) { *msg = lx_net_lit("udp_multicast: 组播地址必须是 IPv4 字面量"); return 1; }
        struct in_addr ia;
        memset(&ia, 0, sizeof ia);
        if (s2.len > 0) {
            char ib[64];
            if (s2.len >= (int64_t)sizeof ib) { *msg = lx_net_lit("udp_multicast: 接口地址必须是 IPv4 字面量"); return 1; }
            memcpy(ib, s2.data, (size_t)s2.len); ib[s2.len] = '\0';
            if (inet_pton(AF_INET, ib, &ia) != 1) { *msg = lx_net_lit("udp_multicast: 接口地址必须是 IPv4 字面量"); return 1; }
        }
        struct ip_mreq m;
        memset(&m, 0, sizeof m);
        m.imr_multiaddr = ga;
        m.imr_interface = ia;
        int name = (opt == 2) ? IP_ADD_MEMBERSHIP : IP_DROP_MEMBERSHIP;
        const char *what = (opt == 2) ? "join_multicast_v4" : "leave_multicast_v4";
        if (setsockopt((int)fd, IPPROTO_IP, name, &m, (socklen_t)sizeof m) != 0) {
            *msg = lx_net_err(what, errno); return 2;
        }
        return 0;
    }
    if (opt == 4 || opt == 5) {
        unsigned char v = (unsigned char)(ival & 0xff);
        int name = (opt == 4) ? IP_MULTICAST_LOOP : IP_MULTICAST_TTL;
        const char *what = (opt == 4) ? "set_multicast_loop_v4" : "set_multicast_ttl_v4";
        if (setsockopt((int)fd, IPPROTO_IP, name, &v, (socklen_t)sizeof v) != 0) {
            *msg = lx_net_err(what, errno); return 2;
        }
        return 0;
    }
    if (opt == 6 || opt == 7) {
        char g[128];
        if (s1.len <= 0 || s1.len >= (int64_t)sizeof g) { *msg = lx_net_lit("udp_multicast: 组播地址必须是 IPv6 字面量"); return 1; }
        memcpy(g, s1.data, (size_t)s1.len); g[s1.len] = '\0';
        struct in6_addr ga;
        if (inet_pton(AF_INET6, g, &ga) != 1) { *msg = lx_net_lit("udp_multicast: 组播地址必须是 IPv6 字面量"); return 1; }
        if (ival < 0 || ival > 4294967295LL) { *msg = lx_net_lit("udp_multicast: 组播接口索引超出范围"); return 1; }
        struct ipv6_mreq m;
        memset(&m, 0, sizeof m);
        m.ipv6mr_multiaddr = ga;
        m.ipv6mr_interface = (unsigned int)ival;
        int name = (opt == 6) ? IPV6_JOIN_GROUP : IPV6_LEAVE_GROUP;
        const char *what = (opt == 6) ? "join_multicast_v6" : "leave_multicast_v6";
        if (setsockopt((int)fd, IPPROTO_IPV6, name, &m, (socklen_t)sizeof m) != 0) {
            *msg = lx_net_err(what, errno); return 2;
        }
        return 0;
    }
    if (opt == 8 || opt == 9) {
        int v = (int)ival;
        int name = (opt == 8) ? IPV6_MULTICAST_LOOP : IPV6_MULTICAST_HOPS;
        const char *what = (opt == 8) ? "set_multicast_loop_v6" : "set_multicast_ttl_v6";
        if (setsockopt((int)fd, IPPROTO_IPV6, name, &v, (socklen_t)sizeof v) != 0) {
            *msg = lx_net_err(what, errno); return 2;
        }
        return 0;
    }
    *msg = lx_net_lit("udp_option: 未知选项");
    return 1;
}
int32_t lx_net_peer_port(int64_t fd, int32_t *out_port, lx_str *msg) {
    if (fd < 0) { *msg = lx_net_lit("peer_port: 无效句柄"); return 1; }
    struct sockaddr_storage ss;
    socklen_t len = (socklen_t)sizeof ss;
    memset(&ss, 0, sizeof ss);
    if (getpeername((int)fd, (struct sockaddr *)&ss, &len) != 0) {
        *msg = lx_net_err("peer_port", errno);
        return 2;
    }
    if (ss.ss_family == AF_INET) {
        *out_port = (int32_t)ntohs(((struct sockaddr_in *)&ss)->sin_port);
        return 0;
    }
    if (ss.ss_family == AF_INET6) {
        *out_port = (int32_t)ntohs(((struct sockaddr_in6 *)&ss)->sin6_port);
        return 0;
    }
    *msg = lx_net_lit("peer_port: 不支持的地址族");
    return 1;
}
lx_str lx_net_strdup(const char *s, int64_t n) {
    char *p = lx_gc_new_raw((size_t)n + 1);
    if (!p) { fprintf(stderr, "panic: out of memory\n"); exit(1); }
    if (n > 0) memcpy(p, s, (size_t)n);
    p[n] = '\0';
    return (lx_str){ p, n };
}
int32_t lx_net_sock_read_wait(int fd, lx_str *msg) {
    struct timeval tv;
    socklen_t tvl = (socklen_t)sizeof tv;
    if (getsockopt(fd, SOL_SOCKET, SO_RCVTIMEO, &tv, &tvl) != 0) return 0;
    if (tv.tv_sec <= 0 && tv.tv_usec <= 0) return 0;
    int64_t budget = (int64_t)tv.tv_sec * 1000 + (int64_t)(tv.tv_usec + 999) / 1000;
    if (budget < 1) budget = 1;
    int64_t remain = budget;
    struct timespec t0, t1;
    clock_gettime(CLOCK_MONOTONIC, &t0);
    for (;;) {
        struct pollfd pfd;
        pfd.fd = fd;
        pfd.events = POLLIN;
        pfd.revents = 0;
        int pr = poll(&pfd, 1, (int)(remain > 2147483647 ? 2147483647 : remain));
        if (pr > 0) return 0;
        if (pr == 0) { *msg = lx_net_lit("timeout"); return 4; }
        if (errno != EINTR) { *msg = lx_net_err("udp_recv", errno); return 2; }
        clock_gettime(CLOCK_MONOTONIC, &t1);
        int64_t el = (int64_t)(t1.tv_sec - t0.tv_sec) * 1000 + (int64_t)(t1.tv_nsec - t0.tv_nsec) / 1000000;
        remain = budget - el;
        if (remain <= 0) { *msg = lx_net_lit("timeout"); return 4; }
    }
}
int32_t lx_net_udp_bind_options(lx_str host, int32_t port, int32_t reuse_addr, int32_t reuse_port, int64_t *out_fd, lx_str *msg) {
    if (port < 0 || port > 65535) { *msg = lx_net_lit("udp_bind: 端口必须在 0..65535"); return 1; }
#ifdef SO_REUSEPORT
    (void)reuse_port;
#else
    if (reuse_port) { *msg = lx_net_lit("reuse_port: 当前平台不支持"); return 2; }
#endif
    const char *h = "0.0.0.0";
    char *hb = NULL;
    if (host.len > 0) {
        hb = (char *)malloc((size_t)host.len + 1);
        if (!hb) { *msg = lx_net_lit("udp_bind: 内存不足"); return 3; }
        memcpy(hb, host.data, (size_t)host.len);
        hb[host.len] = '\0';
        h = hb;
    }
    char portbuf[16];
    snprintf(portbuf, sizeof portbuf, "%d", (int)port);
    struct addrinfo hints;
    memset(&hints, 0, sizeof hints);
    hints.ai_family = AF_UNSPEC;
    hints.ai_socktype = SOCK_DGRAM;
    hints.ai_protocol = IPPROTO_UDP;
    hints.ai_flags = AI_PASSIVE;
    struct addrinfo *res = NULL;
    int gai = getaddrinfo(h, portbuf, &hints, &res);
    free(hb);
    if (gai != 0) { *msg = lx_net_detail("udp_bind 地址解析", gai_strerror(gai)); return 2; }
    int last = 0;
    int64_t got = -1;
    for (struct addrinfo *ai = res; ai; ai = ai->ai_next) {
        int s = socket(ai->ai_family, ai->ai_socktype, ai->ai_protocol);
        if (s < 0) { last = errno; continue; }
        lx_str omsg = (lx_str){ NULL, 0 };
        if (!lx_net_apply_reuse_opts((int64_t)s, reuse_addr, reuse_port, &omsg)) {
            *msg = omsg;
            close(s);
            freeaddrinfo(res);
            return 2;
        }
        if (bind(s, ai->ai_addr, ai->ai_addrlen) == 0) { got = (int64_t)s; break; }
        last = errno;
        close(s);
    }
    freeaddrinfo(res);
    if (got < 0) { *msg = lx_net_err("udp_bind", last ? last : EADDRINUSE); return 2; }
    *out_fd = got;
    return 0;
}
int32_t lx_net_udp_bind(lx_str host, int32_t port, int64_t *out_fd, lx_str *msg) {
    return lx_net_udp_bind_options(host, port, 0, 0, out_fd, msg);
}
int32_t lx_net_udp_connect(lx_str host, int32_t port, int64_t *out_fd, lx_str *msg) {
    if (port <= 0 || port > 65535) { *msg = lx_net_lit("udp_connect: 端口必须在 1..65535"); return 1; }
    if (host.len <= 0) { *msg = lx_net_lit("udp_connect: 主机为空"); return 1; }
    char *h = (char *)malloc((size_t)host.len + 1);
    if (!h) { *msg = lx_net_lit("udp_connect: 内存不足"); return 3; }
    memcpy(h, host.data, (size_t)host.len);
    h[host.len] = '\0';
    char portbuf[16];
    snprintf(portbuf, sizeof portbuf, "%d", (int)port);
    struct addrinfo hints;
    memset(&hints, 0, sizeof hints);
    hints.ai_family = AF_UNSPEC;
    hints.ai_socktype = SOCK_DGRAM;
    hints.ai_protocol = IPPROTO_UDP;
    struct addrinfo *res = NULL;
    int gai = getaddrinfo(h, portbuf, &hints, &res);
    free(h);
    if (gai != 0) { *msg = lx_net_detail("udp_connect 地址解析", gai_strerror(gai)); return 2; }
    int last = 0;
    int64_t got = -1;
    for (struct addrinfo *ai = res; ai; ai = ai->ai_next) {
        int s = socket(ai->ai_family, ai->ai_socktype, ai->ai_protocol);
        if (s < 0) { last = errno; continue; }
        if (connect(s, ai->ai_addr, ai->ai_addrlen) == 0) { got = (int64_t)s; break; }
        last = errno;
        close(s);
    }
    freeaddrinfo(res);
    if (got < 0) { *msg = lx_net_err("udp_connect", last ? last : ECONNREFUSED); return 2; }
    *out_fd = got;
    return 0;
}
int32_t lx_net_udp_send(int64_t fd, const char *data, int64_t len, lx_str *msg) {
    if (fd < 0) { *msg = lx_net_lit("udp_send: 无效句柄"); return 1; }
    if (len < 0 || (len > 0 && !data)) { *msg = lx_net_lit("udp_send: 参数非法"); return 1; }
    if (len > 65507) { *msg = lx_net_lit("UdpSocket: 数据报超过 65507 字节"); return 1; }
    const char *p = data ? data : "";
    for (;;) {
        ssize_t n = send((int)fd, p, (size_t)len, 0);
        if (n < 0) {
            int e = errno;
            if (e == EINTR) continue;
            if (e == EAGAIN || e == EWOULDBLOCK) { *msg = lx_net_lit("timeout"); return 4; }
            *msg = lx_net_err("udp_send", e);
            return 2;
        }
        if (n != len) { *msg = lx_net_lit("udp_send: 数据报发送不完整"); return 2; }
        return 0;
    }
}
int32_t lx_net_udp_send_to(int64_t fd, const char *data, int64_t len, lx_str host, int32_t port, lx_str *msg) {
    if (fd < 0) { *msg = lx_net_lit("udp_send: 无效句柄"); return 1; }
    if (len < 0 || (len > 0 && !data)) { *msg = lx_net_lit("udp_send: 参数非法"); return 1; }
    if (len > 65507) { *msg = lx_net_lit("UdpSocket: 数据报超过 65507 字节"); return 1; }
    if (port <= 0 || port > 65535) { *msg = lx_net_lit("udp_send: 端口必须在 1..65535"); return 1; }
    if (host.len <= 0) { *msg = lx_net_lit("udp_send: 主机为空"); return 1; }
    char *h = (char *)malloc((size_t)host.len + 1);
    if (!h) { *msg = lx_net_lit("udp_send: 内存不足"); return 3; }
    memcpy(h, host.data, (size_t)host.len);
    h[host.len] = '\0';
    char portbuf[16];
    snprintf(portbuf, sizeof portbuf, "%d", (int)port);
    struct addrinfo hints;
    memset(&hints, 0, sizeof hints);
    hints.ai_family = AF_UNSPEC;
    hints.ai_socktype = SOCK_DGRAM;
    hints.ai_protocol = IPPROTO_UDP;
    struct addrinfo *res = NULL;
    int gai = getaddrinfo(h, portbuf, &hints, &res);
    free(h);
    if (gai != 0) { *msg = lx_net_detail("udp_send 地址解析", gai_strerror(gai)); return 2; }
    const char *p = data ? data : "";
    int last = 0;
    int32_t done = 0;
    for (struct addrinfo *ai = res; ai; ai = ai->ai_next) {
        for (;;) {
            ssize_t n = sendto((int)fd, p, (size_t)len, 0, ai->ai_addr, ai->ai_addrlen);
            if (n < 0) {
                int e = errno;
                if (e == EINTR) continue;
                if (e == EAGAIN || e == EWOULDBLOCK) { freeaddrinfo(res); *msg = lx_net_lit("timeout"); return 4; }
                last = e;
                break;
            }
            if (n != len) { freeaddrinfo(res); *msg = lx_net_lit("udp_send: 数据报发送不完整"); return 2; }
            done = 1;
            break;
        }
        if (done) break;
    }
    freeaddrinfo(res);
    if (!done) { *msg = lx_net_err("udp_send", last ? last : EADDRNOTAVAIL); return 2; }
    return 0;
}
int32_t lx_net_udp_recv(int64_t fd, int64_t max, char **out, int64_t *outlen, lx_str *msg) {
    *out = NULL; *outlen = 0;
    if (fd < 0) { *msg = lx_net_lit("udp_recv: 无效句柄"); return 1; }
    if (max <= 0) { *msg = lx_net_lit("UdpSocket: max 必须大于 0"); return 1; }
    int64_t lim = max > 65535 ? 65535 : max;
    int32_t w = lx_net_sock_read_wait((int)fd, msg);
    if (w != 0) return w;
    char *tmp = (char *)malloc(65536);
    if (!tmp) { *msg = lx_net_lit("udp_recv: 内存不足"); return 3; }
    for (;;) {
        ssize_t n = recv((int)fd, tmp, 65536, 0);
        if (n < 0) {
            int e = errno;
            if (e == EINTR) continue;
            free(tmp);
            if (e == EAGAIN || e == EWOULDBLOCK) { *msg = lx_net_lit("timeout"); return 4; }
            *msg = lx_net_err("udp_recv", e);
            return 2;
        }
        if (n > lim) {
            free(tmp);
            *msg = lx_net_lit("UdpSocket: 数据报超过 max 字节");
            return 2;
        }
        if (n > 0) {
            char *buf = (char *)malloc((size_t)n);
            if (!buf) { free(tmp); *msg = lx_net_lit("udp_recv: 内存不足"); return 3; }
            memcpy(buf, tmp, (size_t)n);
            *out = buf;
            *outlen = (int64_t)n;
        }
        free(tmp);
        return 0;
    }
}
int32_t lx_net_udp_recv_from(int64_t fd, int64_t max, char **out, int64_t *outlen, lx_str *out_host, int32_t *out_port, lx_str *msg) {
    *out = NULL; *outlen = 0;
    *out_host = (lx_str){ NULL, 0 };
    *out_port = 0;
    if (fd < 0) { *msg = lx_net_lit("udp_recv_from: 无效句柄"); return 1; }
    if (max <= 0) { *msg = lx_net_lit("UdpSocket: max 必须大于 0"); return 1; }
    int64_t lim = max > 65535 ? 65535 : max;
    int32_t w = lx_net_sock_read_wait((int)fd, msg);
    if (w != 0) return w;
    char *tmp = (char *)malloc(65536);
    if (!tmp) { *msg = lx_net_lit("udp_recv_from: 内存不足"); return 3; }
    for (;;) {
        struct sockaddr_storage from;
        socklen_t fromlen = (socklen_t)sizeof from;
        memset(&from, 0, sizeof from);
        ssize_t n = recvfrom((int)fd, tmp, 65536, 0, (struct sockaddr *)&from, &fromlen);
        if (n < 0) {
            int e = errno;
            if (e == EINTR) continue;
            free(tmp);
            if (e == EAGAIN || e == EWOULDBLOCK) { *msg = lx_net_lit("timeout"); return 4; }
            *msg = lx_net_err("udp_recv_from", e);
            return 2;
        }
        if (n > lim) {
            free(tmp);
            *msg = lx_net_lit("UdpSocket: 数据报超过 max 字节");
            return 2;
        }
        char hbuf[128];
        hbuf[0] = '\0';
        int ok = 0;
        if (from.ss_family == AF_INET) {
            if (inet_ntop(AF_INET, &((struct sockaddr_in *)&from)->sin_addr, hbuf, (socklen_t)sizeof hbuf)) {
                *out_port = (int32_t)ntohs(((struct sockaddr_in *)&from)->sin_port);
                ok = 1;
            }
        } else if (from.ss_family == AF_INET6) {
            if (inet_ntop(AF_INET6, &((struct sockaddr_in6 *)&from)->sin6_addr, hbuf, (socklen_t)sizeof hbuf)) {
                *out_port = (int32_t)ntohs(((struct sockaddr_in6 *)&from)->sin6_port);
                ok = 1;
            }
        }
        if (!ok) { free(tmp); *msg = lx_net_lit("udp_recv_from: 不支持的地址族"); return 2; }
        *out_host = lx_net_strdup(hbuf, (int64_t)strlen(hbuf));
        if (n > 0) {
            char *buf = (char *)malloc((size_t)n);
            if (!buf) { free(tmp); *msg = lx_net_lit("udp_recv_from: 内存不足"); return 3; }
            memcpy(buf, tmp, (size_t)n);
            *out = buf;
            *outlen = (int64_t)n;
        }
        free(tmp);
        return 0;
    }
}
int32_t lx_net_unix_path(lx_str path, struct sockaddr_un *su, socklen_t *out_len, lx_str *msg) {
    if (path.len <= 0) { *msg = lx_net_lit("UnixSocket: 路径不能为空"); return 1; }
    int32_t abstract = (path.data[0] == '@' || path.data[0] == '\0') ? 1 : 0;
    if (abstract) {
        if (path.len <= 1) { *msg = lx_net_lit("UnixSocket: 抽象名称不能为空"); return 1; }
        if (path.len - 1 >= (int64_t)sizeof(su->sun_path)) { *msg = lx_net_lit("UnixSocket: 路径过长"); return 1; }
#ifndef __linux__
        (void)out_len;
        *msg = lx_net_lit("UnixSocket: 当前平台不支持抽象命名空间");
        return 1;
#else
        memset(su, 0, sizeof *su);
        su->sun_family = AF_UNIX;
        su->sun_path[0] = '\0';
        memcpy(su->sun_path + 1, path.data + 1, (size_t)(path.len - 1));
        *out_len = (socklen_t)(offsetof(struct sockaddr_un, sun_path) + 1 + (size_t)(path.len - 1));
        return 0;
#endif
    }
    if (path.len >= (int64_t)sizeof(su->sun_path)) { *msg = lx_net_lit("UnixSocket: 路径过长"); return 1; }
    memset(su, 0, sizeof *su);
    su->sun_family = AF_UNIX;
    memcpy(su->sun_path, path.data, (size_t)path.len);
    su->sun_path[path.len] = '\0';
    *out_len = (socklen_t)(offsetof(struct sockaddr_un, sun_path) + (size_t)path.len + 1);
    return 0;
}
int32_t lx_net_unix_connect(lx_str path, int64_t *out_fd, lx_str *msg) {
    *out_fd = -1;
    struct sockaddr_un su;
    socklen_t sulen = 0;
    if (lx_net_unix_path(path, &su, &sulen, msg) != 0) return 1;
    int s = socket(AF_UNIX, SOCK_STREAM, 0);
    if (s < 0) { *msg = lx_net_err("UnixSocket connect", errno); return 2; }
#ifdef SO_NOSIGPIPE
    { int _one = 1; setsockopt(s, SOL_SOCKET, SO_NOSIGPIPE, &_one, (socklen_t)sizeof _one); }
#endif
    if (connect(s, (struct sockaddr *)&su, sulen) != 0) {
        int e = errno;
        close(s);
        *msg = lx_net_err("UnixSocket connect", e);
        return 2;
    }
    *out_fd = (int64_t)s;
    return 0;
}
int32_t lx_net_unix_listen(lx_str path, int64_t *out_fd, lx_str *msg) {
    *out_fd = -1;
    struct sockaddr_un su;
    socklen_t sulen = 0;
    if (lx_net_unix_path(path, &su, &sulen, msg) != 0) return 1;
    int s = socket(AF_UNIX, SOCK_STREAM, 0);
    if (s < 0) { *msg = lx_net_err("UnixSocket listen", errno); return 2; }
#ifdef SO_NOSIGPIPE
    { int _one = 1; setsockopt(s, SOL_SOCKET, SO_NOSIGPIPE, &_one, (socklen_t)sizeof _one); }
#endif
    if (bind(s, (struct sockaddr *)&su, sulen) != 0) {
        int e = errno;
        close(s);
        *msg = lx_net_err("UnixSocket bind", e);
        return 2;
    }
    if (listen(s, SOMAXCONN) != 0) {
        int e = errno;
        close(s);
        *msg = lx_net_err("UnixSocket listen", e);
        return 2;
    }
    *out_fd = (int64_t)s;
    return 0;
}
int32_t lx_net_unix_accept(int64_t fd, int64_t *out_fd, lx_str *msg) {
    return lx_net_accept(fd, out_fd, msg);
}
int32_t lx_net_unix_dgram_open(int32_t nonblock, int64_t *out_fd, lx_str *msg) {
    *out_fd = -1;
    int s = socket(AF_UNIX, SOCK_DGRAM, 0);
    if (s < 0) { *msg = lx_net_err("UnixSocket socket", errno); return 2; }
#ifdef SO_NOSIGPIPE
    { int _one = 1; setsockopt(s, SOL_SOCKET, SO_NOSIGPIPE, &_one, (socklen_t)sizeof _one); }
#endif
    if (nonblock) {
        int fl = fcntl(s, F_GETFL, 0);
        if (fl < 0 || fcntl(s, F_SETFL, fl | O_NONBLOCK) != 0) {
            int e = errno;
            close(s);
            *msg = lx_net_err("UnixSocket", e);
            return 2;
        }
    }
    *out_fd = (int64_t)s;
    return 0;
}
int32_t lx_net_unix_dgram_bind(lx_str path, int32_t nonblock, int64_t *out_fd, lx_str *msg) {
    *out_fd = -1;
    struct sockaddr_un su;
    socklen_t sulen = 0;
    if (lx_net_unix_path(path, &su, &sulen, msg) != 0) return 1;
    int64_t fd = -1;
    int32_t rc = lx_net_unix_dgram_open(nonblock, &fd, msg);
    if (rc != 0) return rc;
    if (bind((int)fd, (struct sockaddr *)&su, sulen) != 0) {
        int e = errno;
        close((int)fd);
        *msg = lx_net_err("UnixSocket bind", e);
        return 2;
    }
    *out_fd = fd;
    return 0;
}
int32_t lx_net_unix_dgram_connect(lx_str path, int32_t nonblock, int64_t *out_fd, lx_str *msg) {
    *out_fd = -1;
    struct sockaddr_un su;
    socklen_t sulen = 0;
    if (lx_net_unix_path(path, &su, &sulen, msg) != 0) return 1;
    int64_t fd = -1;
    int32_t rc = lx_net_unix_dgram_open(nonblock, &fd, msg);
    if (rc != 0) return rc;
    if (connect((int)fd, (struct sockaddr *)&su, sulen) != 0) {
        int e = errno;
        close((int)fd);
        *msg = lx_net_err("UnixSocket connect", e);
        return 2;
    }
    *out_fd = fd;
    return 0;
}
int32_t lx_net_unix_dgram_unbound(int32_t nonblock, int64_t *out_fd, lx_str *msg) {
    return lx_net_unix_dgram_open(nonblock, out_fd, msg);
}
int32_t lx_net_unix_dgram_send(int64_t fd, const char *data, int64_t len, lx_str *msg) {
    if (fd < 0) { *msg = lx_net_lit("UnixDatagram: 无效句柄"); return 1; }
    if (len < 0 || (len > 0 && !data)) { *msg = lx_net_lit("UnixDatagram: 参数非法"); return 1; }
    const char *p = data ? data : "";
    for (;;) {
        ssize_t n = send((int)fd, p, (size_t)len, 0);
        if (n < 0) {
            int e = errno;
            if (e == EINTR) continue;
            if (e == EAGAIN || e == EWOULDBLOCK) { *msg = lx_net_lit("timeout"); return 4; }
            *msg = lx_net_err("UnixDatagram send", e);
            return 2;
        }
        if (n != len) { *msg = lx_net_lit("UnixDatagram: 数据报发送不完整"); return 2; }
        return 0;
    }
}
int32_t lx_net_unix_dgram_send_to(int64_t fd, const char *data, int64_t len, lx_str path, lx_str *msg) {
    if (fd < 0) { *msg = lx_net_lit("UnixDatagram: 无效句柄"); return 1; }
    if (len < 0 || (len > 0 && !data)) { *msg = lx_net_lit("UnixDatagram: 参数非法"); return 1; }
    struct sockaddr_un su;
    socklen_t sulen = 0;
    if (lx_net_unix_path(path, &su, &sulen, msg) != 0) return 1;
    const char *p = data ? data : "";
    for (;;) {
        ssize_t n = sendto((int)fd, p, (size_t)len, 0, (struct sockaddr *)&su, sulen);
        if (n < 0) {
            int e = errno;
            if (e == EINTR) continue;
            if (e == EAGAIN || e == EWOULDBLOCK) { *msg = lx_net_lit("timeout"); return 4; }
            *msg = lx_net_err("UnixDatagram send", e);
            return 2;
        }
        if (n != len) { *msg = lx_net_lit("UnixDatagram: 数据报发送不完整"); return 2; }
        return 0;
    }
}
int32_t lx_net_unix_dgram_recv_core(int64_t fd, int64_t max, int32_t with_from, char **out, int64_t *outlen, lx_str *out_path, lx_str *msg) {
    *out = NULL; *outlen = 0; *out_path = (lx_str){ NULL, 0 };
    if (fd < 0) { *msg = lx_net_lit("UnixDatagram: 无效句柄"); return 1; }
    if (max <= 0) { *msg = lx_net_lit("UnixDatagram: max 必须大于 0"); return 1; }
    int32_t w = lx_net_sock_read_wait((int)fd, msg);
    if (w != 0) return w;
    if (max < 0 || (uint64_t)max > (uint64_t)((size_t)-1) - 1) { *msg = lx_net_lit("UnixDatagram: 内存不足"); return 3; }
    char *tmp = (char *)malloc((size_t)max + 1);
    if (!tmp) { *msg = lx_net_lit("UnixDatagram: 内存不足"); return 3; }
    for (;;) {
        struct sockaddr_un from;
        socklen_t fromlen = (socklen_t)sizeof from;
        memset(&from, 0, sizeof from);
        ssize_t n;
        if (with_from) n = recvfrom((int)fd, tmp, (size_t)max + 1, 0, (struct sockaddr *)&from, &fromlen);
        else n = recv((int)fd, tmp, (size_t)max + 1, 0);
        if (n < 0) {
            int e = errno;
            if (e == EINTR) continue;
            free(tmp);
            if (e == EAGAIN || e == EWOULDBLOCK) { *msg = lx_net_lit("timeout"); return 4; }
            *msg = lx_net_err("UnixDatagram recv", e);
            return 2;
        }
        if (n > max) {
            free(tmp);
            *msg = lx_net_lit("UnixDatagram: 数据报超过 max 字节");
            return 2;
        }
        if (with_from) {
            size_t off = (size_t)offsetof(struct sockaddr_un, sun_path);
            if (from.sun_family == AF_UNIX && (size_t)fromlen > off) {
                size_t avail = (size_t)fromlen - off;
                if (avail > sizeof(from.sun_path)) avail = sizeof(from.sun_path);
#ifdef __linux__
                if (avail > 0 && from.sun_path[0] == '\0') {
                    size_t nlen = avail > 1 ? avail - 1 : 0;
                    char pb[sizeof(from.sun_path) + 1];
                    pb[0] = '@';
                    if (nlen > 0) memcpy(pb + 1, from.sun_path + 1, nlen);
                    *out_path = lx_net_strdup(pb, (int64_t)(nlen + 1));
                } else
#endif
                {
                    size_t plen = 0;
                    while (plen < avail && from.sun_path[plen] != '\0') plen++;
                    if (plen > 0) *out_path = lx_net_strdup(from.sun_path, (int64_t)plen);
                }
            }
        }
        if (n > 0) {
            char *buf = (char *)malloc((size_t)n);
            if (!buf) { free(tmp); *msg = lx_net_lit("UnixDatagram: 内存不足"); return 3; }
            memcpy(buf, tmp, (size_t)n);
            *out = buf;
            *outlen = (int64_t)n;
        }
        free(tmp);
        return 0;
    }
}
int32_t lx_net_unix_dgram_recv(int64_t fd, int64_t max, char **out, int64_t *outlen, lx_str *msg) {
    lx_str path = (lx_str){ NULL, 0 };
    return lx_net_unix_dgram_recv_core(fd, max, 0, out, outlen, &path, msg);
}
int32_t lx_net_unix_dgram_recv_from(int64_t fd, int64_t max, char **out, int64_t *outlen, lx_str *out_path, lx_str *msg) {
    return lx_net_unix_dgram_recv_core(fd, max, 1, out, outlen, out_path, msg);
}
int32_t lx_net_unix_peer_credentials(int64_t fd, int32_t *out_pid, int64_t *out_uid, int64_t *out_gid, lx_str *msg) {
    *out_pid = 0; *out_uid = 0; *out_gid = 0;
    if (fd < 0) { *msg = lx_net_lit("UnixSocket: 无效句柄"); return 1; }
#ifdef __linux__
    struct ucred cr;
    socklen_t clen = (socklen_t)sizeof cr;
    memset(&cr, 0, sizeof cr);
    if (getsockopt((int)fd, SOL_SOCKET, SO_PEERCRED, &cr, &clen) != 0) {
        *msg = lx_net_err("UnixSocket peer_credentials", errno);
        return 2;
    }
    *out_pid = (int32_t)cr.pid;
    *out_uid = (int64_t)cr.uid;
    *out_gid = (int64_t)cr.gid;
    return 0;
#else
    uid_t uid = 0;
    gid_t gid = 0;
    if (getpeereid((int)fd, &uid, &gid) != 0) {
        *msg = lx_net_err("UnixSocket peer_credentials", errno);
        return 2;
    }
    *out_pid = 0;
    *out_uid = (int64_t)uid;
    *out_gid = (int64_t)gid;
    return 0;
#endif
}
int32_t lx_net_unix_set_passcred(int64_t fd, int32_t on, lx_str *msg) {
    if (fd < 0) { *msg = lx_net_lit("UnixSocket: 无效句柄"); return 1; }
#ifdef __linux__
    int v = on ? 1 : 0;
    if (setsockopt((int)fd, SOL_SOCKET, SO_PASSCRED, &v, (socklen_t)sizeof v) != 0) {
        *msg = lx_net_err("UnixSocket set_passcred", errno);
        return 2;
    }
    return 0;
#else
    (void)on;
    *msg = lx_net_lit("UnixSocket: 当前平台不支持 SCM_CREDENTIALS");
    return 2;
#endif
}
int32_t lx_net_unix_recv_cred(int64_t fd, int64_t max, char **out, int64_t *outlen, int32_t *out_pid, int64_t *out_uid, int64_t *out_gid, lx_str *msg) {
    *out = NULL; *outlen = 0; *out_pid = 0; *out_uid = 0; *out_gid = 0;
    if (fd < 0) { *msg = lx_net_lit("UnixSocket: 无效句柄"); return 1; }
    if (max <= 0) { *msg = lx_net_lit("UnixSocket: max 必须大于 0"); return 1; }
    if (max > 67108864) { *msg = lx_net_lit("UnixSocket: max 超过 64 MiB 上限"); return 1; }
#ifndef __linux__
    *msg = lx_net_lit("UnixSocket: 当前平台不支持 SCM_CREDENTIALS");
    return 2;
#else
    int32_t w = lx_net_sock_read_wait((int)fd, msg);
    if (w != 0) return w;
    char *buf = (char *)malloc((size_t)max);
    if (!buf) { *msg = lx_net_lit("UnixSocket: 内存不足"); return 3; }
    for (;;) {
        struct iovec iov;
        iov.iov_base = buf;
        iov.iov_len = (size_t)max;
        char ctrl[CMSG_SPACE(sizeof(struct ucred))];
        memset(ctrl, 0, sizeof ctrl);
        struct msghdr mh;
        memset(&mh, 0, sizeof mh);
        mh.msg_iov = &iov;
        mh.msg_iovlen = 1;
        mh.msg_control = ctrl;
        mh.msg_controllen = sizeof ctrl;
        ssize_t n = recvmsg((int)fd, &mh, 0);
        if (n < 0) {
            int e = errno;
            if (e == EINTR) continue;
            free(buf);
            if (e == EAGAIN || e == EWOULDBLOCK) { *msg = lx_net_lit("timeout"); return 4; }
            *msg = lx_net_err("UnixSocket recv_with_credentials", e);
            return 2;
        }
        if (n == 0) { free(buf); return 0; }
        if (mh.msg_flags & MSG_CTRUNC) {
            free(buf);
            *msg = lx_net_lit("UnixSocket: 凭据控制消息被截断");
            return 2;
        }
        int got = 0;
        struct ucred cr;
        memset(&cr, 0, sizeof cr);
        struct cmsghdr *cm;
        for (cm = CMSG_FIRSTHDR(&mh); cm != NULL; cm = CMSG_NXTHDR(&mh, cm)) {
            if (cm->cmsg_level == SOL_SOCKET && cm->cmsg_type == SCM_CREDENTIALS &&
                cm->cmsg_len >= CMSG_LEN(sizeof(struct ucred))) {
                memcpy(&cr, CMSG_DATA(cm), sizeof cr);
                got = 1;
                break;
            }
        }
        if (!got) {
            free(buf);
            *msg = lx_net_lit("UnixSocket: 未收到凭据");
            return 2;
        }
        *out = buf;
        *outlen = (int64_t)n;
        *out_pid = (int32_t)cr.pid;
        *out_uid = (int64_t)cr.uid;
        *out_gid = (int64_t)cr.gid;
        return 0;
    }
#endif
}
int32_t lx_net_unix_dgram_recv_cred(int64_t fd, int64_t max, int32_t with_from, char **out, int64_t *outlen, lx_str *out_path, int32_t *out_pid, int64_t *out_uid, int64_t *out_gid, lx_str *msg) {
    *out = NULL; *outlen = 0; *out_path = (lx_str){ NULL, 0 };
    *out_pid = 0; *out_uid = 0; *out_gid = 0;
    if (fd < 0) { *msg = lx_net_lit("UnixDatagram: 无效句柄"); return 1; }
    if (max <= 0) { *msg = lx_net_lit("UnixDatagram: max 必须大于 0"); return 1; }
#ifndef __linux__
    (void)with_from;
    *msg = lx_net_lit("UnixSocket: 当前平台不支持 SCM_CREDENTIALS");
    return 2;
#else
    int32_t w = lx_net_sock_read_wait((int)fd, msg);
    if (w != 0) return w;
    if (max < 0 || (uint64_t)max > (uint64_t)((size_t)-1) - 1) { *msg = lx_net_lit("UnixDatagram: 内存不足"); return 3; }
    char *tmp = (char *)malloc((size_t)max + 1);
    if (!tmp) { *msg = lx_net_lit("UnixDatagram: 内存不足"); return 3; }
    for (;;) {
        struct sockaddr_un from;
        socklen_t fromlen = (socklen_t)sizeof from;
        memset(&from, 0, sizeof from);
        struct iovec iov;
        iov.iov_base = tmp;
        iov.iov_len = (size_t)max + 1;
        char ctrl[CMSG_SPACE(sizeof(struct ucred))];
        memset(ctrl, 0, sizeof ctrl);
        struct msghdr mh;
        memset(&mh, 0, sizeof mh);
        mh.msg_iov = &iov;
        mh.msg_iovlen = 1;
        mh.msg_control = ctrl;
        mh.msg_controllen = sizeof ctrl;
        mh.msg_name = with_from ? (void *)&from : NULL;
        mh.msg_namelen = with_from ? fromlen : 0;
        ssize_t n = recvmsg((int)fd, &mh, 0);
        if (n < 0) {
            int e = errno;
            if (e == EINTR) continue;
            free(tmp);
            if (e == EAGAIN || e == EWOULDBLOCK) { *msg = lx_net_lit("timeout"); return 4; }
            *msg = lx_net_err("UnixDatagram recv_with_credentials", e);
            return 2;
        }
        if (n > max) {
            free(tmp);
            *msg = lx_net_lit("UnixDatagram: 数据报超过 max 字节");
            return 2;
        }
        if (mh.msg_flags & MSG_CTRUNC) {
            free(tmp);
            *msg = lx_net_lit("UnixSocket: 凭据控制消息被截断");
            return 2;
        }
        int got = 0;
        struct ucred cr;
        memset(&cr, 0, sizeof cr);
        struct cmsghdr *cm;
        for (cm = CMSG_FIRSTHDR(&mh); cm != NULL; cm = CMSG_NXTHDR(&mh, cm)) {
            if (cm->cmsg_level == SOL_SOCKET && cm->cmsg_type == SCM_CREDENTIALS &&
                cm->cmsg_len >= CMSG_LEN(sizeof(struct ucred))) {
                memcpy(&cr, CMSG_DATA(cm), sizeof cr);
                got = 1;
                break;
            }
        }
        if (!got) {
            free(tmp);
            *msg = lx_net_lit("UnixSocket: 未收到凭据");
            return 2;
        }
        if (with_from) {
            fromlen = mh.msg_namelen;
            size_t off = (size_t)offsetof(struct sockaddr_un, sun_path);
            if (from.sun_family == AF_UNIX && (size_t)fromlen > off) {
                size_t avail = (size_t)fromlen - off;
                if (avail > sizeof(from.sun_path)) avail = sizeof(from.sun_path);
                if (avail > 0 && from.sun_path[0] == '\0') {
                    size_t nlen = avail > 1 ? avail - 1 : 0;
                    char pb[sizeof(from.sun_path) + 1];
                    pb[0] = '@';
                    if (nlen > 0) memcpy(pb + 1, from.sun_path + 1, nlen);
                    *out_path = lx_net_strdup(pb, (int64_t)(nlen + 1));
                } else {
                    size_t plen = 0;
                    while (plen < avail && from.sun_path[plen] != '\0') plen++;
                    if (plen > 0) *out_path = lx_net_strdup(from.sun_path, (int64_t)plen);
                }
            }
        }
        if (n > 0) {
            char *buf = (char *)malloc((size_t)n);
            if (!buf) { free(tmp); *msg = lx_net_lit("UnixDatagram: 内存不足"); return 3; }
            memcpy(buf, tmp, (size_t)n);
            *out = buf;
            *outlen = (int64_t)n;
        }
        *out_pid = (int32_t)cr.pid;
        *out_uid = (int64_t)cr.uid;
        *out_gid = (int64_t)cr.gid;
        free(tmp);
        return 0;
    }
#endif
}
int32_t lx_net_unix_take_fd(struct msghdr *mh, int *out_fd, lx_str *msg) {
    *out_fd = -1;
    int got = -1;
    int extra = 0;
    struct cmsghdr *cm;
    for (cm = CMSG_FIRSTHDR(mh); cm != NULL; cm = CMSG_NXTHDR(mh, cm)) {
        if (cm->cmsg_level == SOL_SOCKET && cm->cmsg_type == SCM_RIGHTS &&
            cm->cmsg_len >= CMSG_LEN(sizeof(int))) {
            size_t nfds = (cm->cmsg_len - CMSG_LEN(0)) / sizeof(int);
            int *fdp = (int *)CMSG_DATA(cm);
            for (size_t i = 0; i < nfds; i++) {
                if (got < 0) got = fdp[i];
                else { if (fdp[i] >= 0) close(fdp[i]); extra = 1; }
            }
        }
    }
    if (mh->msg_flags & MSG_CTRUNC) {
        if (got >= 0) close(got);
        *msg = lx_net_lit("UnixSocket: 文件描述符控制消息被截断");
        return 2;
    }
    if (extra) {
        if (got >= 0) close(got);
        *msg = lx_net_lit("UnixSocket: 一次只能接收一个文件描述符");
        return 2;
    }
    if (got < 0) {
        *msg = lx_net_lit("UnixSocket: 未收到文件描述符");
        return 2;
    }
    *out_fd = got;
    return 0;
}
int32_t lx_net_unix_send_with_fd(int64_t fd, const char *data, int64_t len, int64_t pass_fd, lx_str *msg) {
    if (fd < 0) { *msg = lx_net_lit("UnixSocket: 无效句柄"); return 1; }
    if (pass_fd < 0) { *msg = lx_net_lit("UnixSocket: 文件描述符已关闭"); return 1; }
    if (len <= 0 || !data) { *msg = lx_net_lit("UnixSocket: 发送文件描述符时数据不能为空"); return 1; }
    struct iovec iov;
    iov.iov_base = (void *)data;
    iov.iov_len = (size_t)len;
    union { struct cmsghdr align; char buf[CMSG_SPACE(sizeof(int))]; } ctrl;
    memset(&ctrl, 0, sizeof ctrl);
    struct msghdr mh;
    memset(&mh, 0, sizeof mh);
    mh.msg_iov = &iov;
    mh.msg_iovlen = 1;
    mh.msg_control = ctrl.buf;
    mh.msg_controllen = sizeof ctrl.buf;
    struct cmsghdr *cm = CMSG_FIRSTHDR(&mh);
    cm->cmsg_level = SOL_SOCKET;
    cm->cmsg_type = SCM_RIGHTS;
    cm->cmsg_len = CMSG_LEN(sizeof(int));
    int raw = (int)pass_fd;
    memcpy(CMSG_DATA(cm), &raw, sizeof raw);
    for (;;) {
        ssize_t n = sendmsg((int)fd, &mh, 0);
        if (n < 0) {
            int e = errno;
            if (e == EINTR) continue;
            if (e == EAGAIN || e == EWOULDBLOCK) { *msg = lx_net_lit("timeout"); return 4; }
            *msg = lx_net_err("UnixSocket send_with_fd", e);
            return 2;
        }
        if (n == 0) { *msg = lx_net_lit("UnixSocket: 对端已关闭"); return 3; }
        int64_t off = (int64_t)n;
        while (off < len) {
            int64_t chunk = len - off;
            if (chunk > 1073741824) chunk = 1073741824;
            ssize_t m = send((int)fd, data + off, (size_t)chunk, 0);
            if (m < 0) {
                int e = errno;
                if (e == EINTR) continue;
                if (e == EAGAIN || e == EWOULDBLOCK) { *msg = lx_net_lit("timeout"); return 4; }
                *msg = lx_net_err("UnixSocket send_with_fd", e);
                return 2;
            }
            if (m == 0) { *msg = lx_net_lit("UnixSocket: 对端已关闭"); return 3; }
            off += (int64_t)m;
        }
        return 0;
    }
}
int32_t lx_net_unix_recv_with_fd(int64_t fd, int64_t max, char **out, int64_t *outlen, int64_t *out_pass_fd, lx_str *msg) {
    *out = NULL; *outlen = 0; *out_pass_fd = -1;
    if (fd < 0) { *msg = lx_net_lit("UnixSocket: 无效句柄"); return 1; }
    if (max <= 0) { *msg = lx_net_lit("UnixSocket: max 必须大于 0"); return 1; }
    if (max > 67108864) { *msg = lx_net_lit("UnixSocket: max 超过 64 MiB 上限"); return 1; }
    int32_t w = lx_net_sock_read_wait((int)fd, msg);
    if (w != 0) return w;
    char *buf = (char *)malloc((size_t)max);
    if (!buf) { *msg = lx_net_lit("UnixSocket: 内存不足"); return 3; }
    for (;;) {
        struct iovec iov;
        iov.iov_base = buf;
        iov.iov_len = (size_t)max;
        union { struct cmsghdr align; char buf[CMSG_SPACE(sizeof(int) * 4)]; } ctrl;
        memset(&ctrl, 0, sizeof ctrl);
        struct msghdr mh;
        memset(&mh, 0, sizeof mh);
        mh.msg_iov = &iov;
        mh.msg_iovlen = 1;
        mh.msg_control = ctrl.buf;
        mh.msg_controllen = sizeof ctrl.buf;
        ssize_t n = recvmsg((int)fd, &mh, 0);
        if (n < 0) {
            int e = errno;
            if (e == EINTR) continue;
            free(buf);
            if (e == EAGAIN || e == EWOULDBLOCK) { *msg = lx_net_lit("timeout"); return 4; }
            *msg = lx_net_err("UnixSocket recv_with_fd", e);
            return 2;
        }
        int got_fd = -1;
        if (lx_net_unix_take_fd(&mh, &got_fd, msg) != 0) { free(buf); return 2; }
        *out = buf;
        *outlen = (int64_t)n;
        *out_pass_fd = (int64_t)got_fd;
        return 0;
    }
}
int32_t lx_net_unix_dgram_send_with_fd(int64_t fd, const char *data, int64_t len, int64_t pass_fd, lx_str path, int32_t with_path, lx_str *msg) {
    if (fd < 0) { *msg = lx_net_lit("UnixDatagram: 无效句柄"); return 1; }
    if (pass_fd < 0) { *msg = lx_net_lit("UnixSocket: 文件描述符已关闭"); return 1; }
    if (len <= 0 || !data) { *msg = lx_net_lit("UnixSocket: 发送文件描述符时数据不能为空"); return 1; }
    struct sockaddr_un su;
    socklen_t sulen = 0;
    if (with_path) {
        if (lx_net_unix_path(path, &su, &sulen, msg) != 0) return 1;
    }
    struct iovec iov;
    iov.iov_base = (void *)data;
    iov.iov_len = (size_t)len;
    union { struct cmsghdr align; char buf[CMSG_SPACE(sizeof(int))]; } ctrl;
    memset(&ctrl, 0, sizeof ctrl);
    struct msghdr mh;
    memset(&mh, 0, sizeof mh);
    mh.msg_iov = &iov;
    mh.msg_iovlen = 1;
    mh.msg_control = ctrl.buf;
    mh.msg_controllen = sizeof ctrl.buf;
    mh.msg_name = with_path ? (void *)&su : NULL;
    mh.msg_namelen = with_path ? sulen : 0;
    struct cmsghdr *cm = CMSG_FIRSTHDR(&mh);
    cm->cmsg_level = SOL_SOCKET;
    cm->cmsg_type = SCM_RIGHTS;
    cm->cmsg_len = CMSG_LEN(sizeof(int));
    int raw = (int)pass_fd;
    memcpy(CMSG_DATA(cm), &raw, sizeof raw);
    for (;;) {
        ssize_t n = sendmsg((int)fd, &mh, 0);
        if (n < 0) {
            int e = errno;
            if (e == EINTR) continue;
            if (e == EAGAIN || e == EWOULDBLOCK) { *msg = lx_net_lit("timeout"); return 4; }
            *msg = lx_net_err("UnixDatagram send_with_fd", e);
            return 2;
        }
        if (n != len) { *msg = lx_net_lit("UnixDatagram: 数据报发送不完整"); return 2; }
        return 0;
    }
}
int32_t lx_net_unix_dgram_recv_with_fd(int64_t fd, int64_t max, int32_t with_from, char **out, int64_t *outlen, lx_str *out_path, int64_t *out_pass_fd, lx_str *msg) {
    *out = NULL; *outlen = 0; *out_path = (lx_str){ NULL, 0 }; *out_pass_fd = -1;
    if (fd < 0) { *msg = lx_net_lit("UnixDatagram: 无效句柄"); return 1; }
    if (max <= 0) { *msg = lx_net_lit("UnixDatagram: max 必须大于 0"); return 1; }
    int32_t w = lx_net_sock_read_wait((int)fd, msg);
    if (w != 0) return w;
    if (max < 0 || (uint64_t)max > (uint64_t)((size_t)-1) - 1) { *msg = lx_net_lit("UnixDatagram: 内存不足"); return 3; }
    char *tmp = (char *)malloc((size_t)max + 1);
    if (!tmp) { *msg = lx_net_lit("UnixDatagram: 内存不足"); return 3; }
    for (;;) {
        struct sockaddr_un from;
        socklen_t fromlen = (socklen_t)sizeof from;
        memset(&from, 0, sizeof from);
        struct iovec iov;
        iov.iov_base = tmp;
        iov.iov_len = (size_t)max + 1;
        union { struct cmsghdr align; char buf[CMSG_SPACE(sizeof(int) * 4)]; } ctrl;
        memset(&ctrl, 0, sizeof ctrl);
        struct msghdr mh;
        memset(&mh, 0, sizeof mh);
        mh.msg_iov = &iov;
        mh.msg_iovlen = 1;
        mh.msg_control = ctrl.buf;
        mh.msg_controllen = sizeof ctrl.buf;
        mh.msg_name = with_from ? (void *)&from : NULL;
        mh.msg_namelen = with_from ? fromlen : 0;
        ssize_t n = recvmsg((int)fd, &mh, 0);
        if (n < 0) {
            int e = errno;
            if (e == EINTR) continue;
            free(tmp);
            if (e == EAGAIN || e == EWOULDBLOCK) { *msg = lx_net_lit("timeout"); return 4; }
            *msg = lx_net_err("UnixDatagram recv_with_fd", e);
            return 2;
        }
        if (n > max) {
            int got_fd = -1;
            lx_str ignored = (lx_str){ NULL, 0 };
            if (lx_net_unix_take_fd(&mh, &got_fd, &ignored) == 0 && got_fd >= 0) close(got_fd);
            free(tmp);
            *msg = lx_net_lit("UnixDatagram: 数据报超过 max 字节");
            return 2;
        }
        int got_fd = -1;
        if (lx_net_unix_take_fd(&mh, &got_fd, msg) != 0) { free(tmp); return 2; }
        if (with_from) {
            fromlen = mh.msg_namelen;
            size_t off = (size_t)offsetof(struct sockaddr_un, sun_path);
            if (from.sun_family == AF_UNIX && (size_t)fromlen > off) {
                size_t avail = (size_t)fromlen - off;
                if (avail > sizeof(from.sun_path)) avail = sizeof(from.sun_path);
                if (avail > 0 && from.sun_path[0] == '\0') {
                    size_t nlen = avail > 1 ? avail - 1 : 0;
                    char pb[sizeof(from.sun_path) + 1];
                    pb[0] = '@';
                    if (nlen > 0) memcpy(pb + 1, from.sun_path + 1, nlen);
                    *out_path = lx_net_strdup(pb, (int64_t)(nlen + 1));
                } else {
                    size_t plen = 0;
                    while (plen < avail && from.sun_path[plen] != '\0') plen++;
                    if (plen > 0) *out_path = lx_net_strdup(from.sun_path, (int64_t)plen);
                }
            }
        }
        if (n > 0) {
            char *buf = (char *)malloc((size_t)n);
            if (!buf) { close(got_fd); free(tmp); *msg = lx_net_lit("UnixDatagram: 内存不足"); return 3; }
            memcpy(buf, tmp, (size_t)n);
            *out = buf;
            *outlen = (int64_t)n;
        }
        *out_pass_fd = (int64_t)got_fd;
        free(tmp);
        return 0;
    }
}
void lx_cleanup_merge(lx_cleanup_report *dst, const lx_cleanup_report *src) {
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
__thread lx_cleanup_report *lx_cleanup_sink;
void lx_cleanup_flush(lx_cleanup_report *r) {
    if (!r->len && !r->overflow && !r->has_panic && !r->cancelled) { return; }
    if (!lx_cleanup_sink || lx_cleanup_sink == r) { return; }
    lx_cleanup_merge(lx_cleanup_sink, r);
    r->len = 0;
    r->overflow = 0;
    r->has_panic = 0;
    r->cancelled = 0;
    r->panic_msg = (lx_str){ "", INT64_C(0) };
}
lx_gc_hdr **lx_gc_objs;
size_t lx_gc_objs_n;
size_t lx_gc_objs_cap;
lx_gc_hdr *lx_gc_free[LX_GC_NCLASSES];
const size_t lx_gc_big_sizes[] = { 640, 768, 1024, 1280, 1536, 2048, 3072,
                                          4096, 6144, 8192, 12288, 16384, 24576, 32768,
                                          65536, 131072 };
lx_gc_hdr *lx_gc_free_big[LX_GC_NBIG];
int lx_gc_big_class(size_t size, size_t *want) {
    for (size_t i = 0; i < LX_GC_NBIG; i += 1) {
        if (size <= lx_gc_big_sizes[i]) { *want = lx_gc_big_sizes[i]; return (int)i; }
    }
    return -1;
}
int lx_gc_big_exact(size_t size) {
    for (size_t i = 0; i < LX_GC_NBIG; i += 1) {
        if (lx_gc_big_sizes[i] == size) return (int)i;
    }
    return -1;
}
size_t lx_gc_reused;
size_t lx_gc_pool_bytes;
lx_gc_hdr **lx_gc_tab;      /* 新生代精确哈希（payload → hdr），每轮重建 */
size_t lx_gc_tab_cap;
lx_gc_hdr **lx_gc_oldtab;   /* 老年代精确哈希（常驻，只在晋升/重大回收变更） */
size_t lx_gc_oldtab_cap;
size_t lx_gc_live_count(void);
size_t lx_gc_live;
size_t lx_gc_committed;
size_t lx_gc_threshold = LX_GC_THRESHOLD;
size_t lx_gc_max_heap;
size_t lx_gc_blocked;
size_t lx_gc_runs;
size_t lx_gc_freed;
size_t lx_gc_peak;
lx_gc_hdr **lx_gc_wl;
size_t lx_gc_wl_n;
size_t lx_gc_wl_cap;
lx_gc_hdr **lx_gc_old;
size_t lx_gc_old_n;
size_t lx_gc_old_cap;
lx_gc_hdr **lx_gc_old_new;
size_t lx_gc_old_new_n;
size_t lx_gc_old_new_cap;
size_t lx_gc_nursery_threshold = (size_t)1048576;
size_t lx_gc_young_alloc;
int lx_gc_minor_mode;
size_t lx_gc_minors;
size_t lx_gc_majors;
size_t lx_gc_promoted;
size_t lx_gc_minor_ns;
size_t lx_gc_major_ns;
int64_t lx_now_ns(void);
lx_gc_tls lx_gc_main_state;
__thread lx_gc_tls lx_gc_thread_state;
volatile int lx_gc_mt;
int lx_gc_mt_hint;
int lx_gc_mt_load(void) { return __atomic_load_n(&lx_gc_mt, __ATOMIC_ACQUIRE); }
int lx_gc_mt_fast(void) { return __atomic_load_n(&lx_gc_mt_hint, __ATOMIC_RELAXED); }
pthread_t lx_gc_main_pthread;
void __attribute__((constructor)) lx_gc_capture_main_pthread(void) {
    lx_gc_main_pthread = pthread_self();
}
int lx_gc_thread_is_main(void) {
#if defined(__APPLE__)
    return pthread_main_np();
#elif defined(__linux__)
    return gettid() == getpid();
#elif defined(_WIN32)
    return pthread_equal(pthread_self(), lx_gc_main_pthread) ? 1 : 0;
#else
    return 1;
#endif
}
pthread_mutex_t lx_gc_alloc_mtx = PTHREAD_MUTEX_INITIALIZER;
pthread_mutex_t lx_gc_park_mtx = PTHREAD_MUTEX_INITIALIZER;
pthread_cond_t lx_gc_park_cv = PTHREAD_COND_INITIALIZER;
pthread_cond_t lx_gc_resume_cv = PTHREAD_COND_INITIALIZER;
int lx_gc_want_stop;                  /* 回收者请求：全员到安全点停车 */
int lx_gc_parked;                     /* 已停车线程数 */
int lx_gc_safe_blocked;               /* 阻塞在执行器等待点：等价已停稳 */
int lx_gc_collect_busy;               /* 回收互斥：同一时刻只一个回收者 */
lx_gc_tls *lx_gc_threads;             /* 注册表：回收时扫每个线程的根 */
int lx_gc_nthreads;
pthread_once_t lx_gc_once = PTHREAD_ONCE_INIT;
uintptr_t lx_gc_heap_lo = (uintptr_t)-1;
uintptr_t lx_gc_heap_hi = 0;
void lx_gc_lock(void) { if (lx_gc_mt_load()) pthread_mutex_lock(&lx_gc_alloc_mtx); }
void lx_gc_unlock(void) { if (lx_gc_mt_load()) pthread_mutex_unlock(&lx_gc_alloc_mtx); }
void LX_SAFEPOINT_ATTR lx_gc_safepoint(void) {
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
void lx_gc_mark_waiter(void) {
    pthread_mutex_lock(&lx_gc_park_mtx);
    lx_gc_safe_blocked += 1;
    pthread_cond_broadcast(&lx_gc_park_cv);
    pthread_mutex_unlock(&lx_gc_park_mtx);
}
void lx_gc_unmark_waiter(void) {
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
void lx_gc_wait_block_begin(void) {
    if (lx_gc_tls_ready) lx_gc_mark_waiter();
}
void lx_gc_wait_block_end(void) {
    if (!lx_gc_tls_ready) return;
#ifdef _WIN32
    int we = WSAGetLastError();
    lx_gc_unmark_waiter();
    WSASetLastError(we);
#else
    int e = errno;
    lx_gc_unmark_waiter();
    errno = e;
#endif
}
void lx_gc_boot_shared(void) {
    lx_gc_tab_cap = 1024;
    lx_gc_tab = (lx_gc_hdr **)calloc(lx_gc_tab_cap, sizeof(lx_gc_hdr *));
    lx_gc_wl_cap = 128;
    lx_gc_wl = (lx_gc_hdr **)malloc(lx_gc_wl_cap * sizeof(lx_gc_hdr *));
    {
        const char *cap = getenv("LX_GC_MAX_HEAP");
        if (cap) { long v = atol(cap); if (v > 0) lx_gc_max_heap = (size_t)v; }
    }
    lx_gc_nursery_threshold = (size_t)LX_GC_NURSERY;
    if (lx_gc_nursery_threshold == 0) {
        lx_gc_nursery_threshold = (size_t)1048576;
        if (lx_gc_nursery_threshold < 16384) lx_gc_nursery_threshold = 16384;
    }
}
void lx_gc_tls_init(void) {
    lx_gc_tls *t0 = lx_gc_cur_thread();
    if (t0->ready) return;
    if (!lx_gc_thread_is_main())
        __atomic_store_n(&lx_gc_mt, 1, __ATOMIC_RELEASE); lx_gc_mt_hint = 1;
    t0->ready = 1;
    pthread_once(&lx_gc_once, lx_gc_boot_shared);
    t0->rcap = 128;
    t0->rb = (void **)malloc(t0->rcap * sizeof(void *));
    t0->rw = (size_t *)malloc(t0->rcap * sizeof(void *));
    t0->keep_cap = 64;
    t0->keepbuf = (void **)malloc(t0->keep_cap * sizeof(void *));
    t0->keep_old = (uint64_t *)calloc((t0->keep_cap + 63) / 64, sizeof(uint64_t));
    /* 注册进线程表：回收要扫每个线程的根栈与 keepbuf。注册一律持真锁、
       与 mt 开关无关——两个线程同时首次触碰 GC 时，注册表不能写歪。 */
    pthread_mutex_lock(&lx_gc_park_mtx);
    t0->next = lx_gc_threads;
    lx_gc_threads = t0;
    lx_gc_nthreads += 1;
    if (lx_gc_nthreads > 1) __atomic_store_n(&lx_gc_mt, 1, __ATOMIC_RELEASE); lx_gc_mt_hint = 1;
    pthread_mutex_unlock(&lx_gc_park_mtx);
}
void lx_gc_thread_exit(void) {
    if (!lx_gc_cur_thread()->ready) return;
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
    free(lx_gc_t.keep_old);
    free(lx_gc_t.mstack);
    free(lx_gc_t.wb_keys);
}
int lx_ffi_thread_enter(int *saved_blocking) {
    int registered = 0;
    if (!lx_gc_cur_thread()->ready) {
        lx_gc_tls_init();
        registered = 1;
    }
    int n = lx_gc_t.blocking;
    *saved_blocking = n;
    lx_gc_t.blocking = 0;
    for (int i = 0; i < n; i += 1) lx_gc_unmark_waiter();
    return registered;
}
void lx_ffi_thread_leave(int registered, int saved_blocking) {
    if (saved_blocking > 0) {
        lx_gc_t.blocking = saved_blocking;
        for (int i = 0; i < saved_blocking; i += 1) lx_gc_mark_waiter();
    }
    if (registered) {
        lx_gc_thread_exit();
    }
}
int lx_ffi_thread_register(void) {
    if (!lx_gc_cur_thread()->ready) {
        lx_gc_tls_init();
        return 1;
    }
    return 0;
}
void lx_ffi_thread_unregister(int token) {
    if (token) {
        lx_gc_thread_exit();
    }
}
lx_gc_mark lx_gc_enter(void) {
    lx_gc_mark m;
    m.keep = lx_gc_t.keep_n;
    m.top = lx_gc_t.top;
    return m;
}
void lx_gc_leave(lx_gc_mark m) {
    if (m.keep < lx_gc_t.keep_n) lx_gc_t.keep_n = m.keep;
    if (m.top < lx_gc_t.top) lx_gc_t.top = m.top;
}
void lx_gc_keep_grow(lx_gc_tls *t) {
    size_t ow = (t->keep_cap + 63) / 64;
    t->keep_cap *= 2;
    size_t nw = (t->keep_cap + 63) / 64;
    t->keepbuf = (void **)realloc(t->keepbuf, t->keep_cap * sizeof(void *));
    t->keep_old = (uint64_t *)realloc(t->keep_old, nw * sizeof(uint64_t));
    if (nw > ow) memset(t->keep_old + ow, 0, (nw - ow) * sizeof(uint64_t));
}
void lx_gc_keep_raw_slow(void *payload) {
    lx_gc_tls *t = &lx_gc_t;
    lx_gc_tls_init();
    if (t->keep_n == t->keep_cap) lx_gc_keep_grow(t);
    lx_gc_keep_put(t, payload);
}
void lx_gc_set_ret(const void *base, size_t bytes, size_t pops) {
    if (!LX_GC_ON) return;
    lx_gc_tls *t = &lx_gc_t;
    if (!lx_gc_tls_ready) lx_gc_tls_init();
    t->ret_base = base;
    t->ret_bytes = bytes;
    t->ret_depth = t->msp >= pops ? t->msp - pops : 0;
    t->ret_kept = 0;
    if (lx_gc_mt_load()) lx_gc_safepoint();
}
void lx_gc_clear_ret(void) {
    if (!LX_GC_ON) return;
    lx_gc_tls *t = &lx_gc_t;
    if (t->ret_base && !t->ret_kept) lx_gc_keep_region(t->ret_base, t->ret_bytes);
    t->ret_base = 0;
    t->ret_bytes = 0;
    t->ret_depth = 0;
    t->ret_kept = 0;
}
void lx_gc_scope_push_slow(void) {
    lx_gc_tls_init();
    if (lx_gc_t.msp == lx_gc_t.mcap) {
        lx_gc_t.mcap = lx_gc_t.mcap * 2 + 16;
        lx_gc_t.mstack = (lx_gc_mark *)realloc(lx_gc_t.mstack, lx_gc_t.mcap * sizeof(lx_gc_mark));
    }
    lx_gc_t.mstack[lx_gc_t.msp++] = lx_gc_enter();
    lx_gc_safepoint();
}
void lx_gc_scope_pop_extra(void) {
    lx_gc_tls *t = &lx_gc_t;
    if (t->ret_base && t->msp == t->ret_depth) {
        lx_gc_keep_region(t->ret_base, t->ret_bytes);
        t->ret_kept = 1;
    }
    if (lx_gc_mt_load()) lx_gc_safepoint();
}
void lx_gc_keep_slow(void *payload) {
    lx_gc_tls_init();
    if (lx_gc_t.keep_n == lx_gc_t.keep_cap) lx_gc_keep_grow(&lx_gc_t);
    lx_gc_keep_put(&lx_gc_t, payload);
    /* 出口安全点：写完再停车。alloc→keep 之间没有安全点，本函数若在
       写入前停车，回收者会把刚分配、还没进任何根集合的对象收走。 */
    if (lx_gc_mt_load()) lx_gc_safepoint();
}
size_t lx_gc_hash(const void *payload) {
    size_t x = (size_t)payload;
    x = (x >> 4) * (size_t)0x9e3779b97f4a7c15ULL;
    return x ^ (x >> 29);
}
lx_gc_hdr **lx_gc_tab_slot(lx_gc_hdr **tab, size_t cap, const void *payload) {
    size_t mask = cap - 1;
    size_t i = lx_gc_hash(payload) & mask;
    while (tab[i] && LX_GC_PAYLOAD(tab[i]) != payload)
        i = (i + 1) & mask;
    return &tab[i];
}
lx_gc_hdr *lx_gc_slot(const void *payload) {
    if (lx_gc_tab_cap) {
        lx_gc_hdr **s = lx_gc_tab_slot(lx_gc_tab, lx_gc_tab_cap, payload);
        if (*s) return *s;
    }
    if (lx_gc_oldtab_cap) {
        lx_gc_hdr **s = lx_gc_tab_slot(lx_gc_oldtab, lx_gc_oldtab_cap, payload);
        if (*s) return *s;
    }
    return 0;
}
int lx_gc_obj_reserve(void) {
    if (lx_gc_objs_n + 1 <= lx_gc_objs_cap) return 1;
    size_t nc = lx_gc_objs_cap ? lx_gc_objs_cap * 2 : 64;
    lx_gc_hdr **nx = (lx_gc_hdr **)realloc(lx_gc_objs, nc * sizeof(lx_gc_hdr *));
    if (!nx) return 0;
    lx_gc_objs = nx;
    lx_gc_objs_cap = nc;
    return 1;
}
void lx_gc_rebuild(void) {
    size_t n = 1024;
    while (n / 2 < lx_gc_objs_n * 2 + 8) n *= 2;
    free(lx_gc_tab);
    lx_gc_tab = (lx_gc_hdr **)calloc(n, sizeof(lx_gc_hdr *));
    lx_gc_tab_cap = n;
    for (size_t k = 0; k < lx_gc_objs_n; k += 1) {
        lx_gc_hdr *h = lx_gc_objs[k];
        *lx_gc_tab_slot(lx_gc_tab, lx_gc_tab_cap, LX_GC_PAYLOAD(h)) = h;
    }
}
void lx_gc_oldtab_rebuild(void) {
    size_t total = lx_gc_old_n + lx_gc_old_new_n;
    size_t n = 1024;
    while (n * 7 < total * 10 + 8) n *= 2;
    free(lx_gc_oldtab);
    lx_gc_oldtab = (lx_gc_hdr **)calloc(n, sizeof(lx_gc_hdr *));
    lx_gc_oldtab_cap = n;
    for (size_t k = 0; k < lx_gc_old_n; k += 1)
        *lx_gc_tab_slot(lx_gc_oldtab, n, LX_GC_PAYLOAD(lx_gc_old[k])) = lx_gc_old[k];
    for (size_t k = 0; k < lx_gc_old_new_n; k += 1)
        *lx_gc_tab_slot(lx_gc_oldtab, n, LX_GC_PAYLOAD(lx_gc_old_new[k])) = lx_gc_old_new[k];
}
void lx_gc_oldtab_sync(void) {
    size_t total = lx_gc_old_n + lx_gc_old_new_n;
    if (!lx_gc_oldtab_cap || total * 10 > lx_gc_oldtab_cap * 7) {
        lx_gc_oldtab_rebuild();
        return;
    }
    for (size_t k = 0; k < lx_gc_old_new_n; k += 1)
        *lx_gc_tab_slot(lx_gc_oldtab, lx_gc_oldtab_cap, LX_GC_PAYLOAD(lx_gc_old_new[k])) = lx_gc_old_new[k];
}
int lx_gc_cmp_start(const void *a, const void *b) {
    const void *pa = LX_GC_PAYLOAD(*(lx_gc_hdr *const *)a);
    const void *pb = LX_GC_PAYLOAD(*(lx_gc_hdr *const *)b);
    if (pa == pb) return 0;
    return pa < pb ? -1 : 1;
}
lx_gc_hdr **lx_gc_starts;
size_t lx_gc_starts_n;
size_t lx_gc_starts_cap;
void lx_gc_sort_by_start(lx_gc_hdr **arr, size_t n) {
    if (n <= 1) return;
    uintptr_t mn = (uintptr_t)LX_GC_PAYLOAD(arr[0]);
    uintptr_t mx = mn;
    for (size_t i = 1; i < n; i += 1) {
        uintptr_t v = (uintptr_t)LX_GC_PAYLOAD(arr[i]);
        if (v < mn) mn = v;
        if (v > mx) mx = v;
    }
    uintptr_t diff = mn ^ mx;
    int passes = 0;
    while (diff) { passes += 1; diff >>= 8; }
    if (!passes) return;
    static lx_gc_hdr **tmp;
    static size_t tmpcap;
    if (tmpcap < n) {
        size_t nc = tmpcap ? tmpcap : 256;
        while (nc < n) nc *= 2;
        lx_gc_hdr **nt = (lx_gc_hdr **)realloc(tmp, nc * sizeof(lx_gc_hdr *));
        if (!nt) { qsort(arr, n, sizeof(lx_gc_hdr *), lx_gc_cmp_start); return; }
        tmp = nt;
        tmpcap = nc;
    }
    lx_gc_hdr **a = arr;
    lx_gc_hdr **b = tmp;
    for (int pass = 0; pass < passes; pass += 1) {
        int shift = pass * 8;
        size_t cnt[256] = {0};
        for (size_t i = 0; i < n; i += 1) {
            size_t key = (size_t)(((uintptr_t)LX_GC_PAYLOAD(a[i]) >> shift) & 0xff);
            cnt[key] += 1;
        }
        size_t pos[256];
        size_t acc = 0;
        for (int k = 0; k < 256; k += 1) { pos[k] = acc; acc += cnt[k]; }
        for (size_t i = 0; i < n; i += 1) {
            size_t key = (size_t)(((uintptr_t)LX_GC_PAYLOAD(a[i]) >> shift) & 0xff);
            b[pos[key]++] = a[i];
        }
        lx_gc_hdr **sw = a; a = b; b = sw;
    }
    if (a != arr) memcpy(arr, a, n * sizeof(lx_gc_hdr *));
}
void lx_gc_build_starts(void) {
    size_t n = lx_gc_objs_n;
    if (!lx_gc_minor_mode) n += lx_gc_old_n + lx_gc_old_new_n;
    if (n > lx_gc_starts_cap) {
        size_t nc = lx_gc_starts_cap ? lx_gc_starts_cap : 256;
        while (nc < n) nc *= 2;
        lx_gc_hdr **ns = (lx_gc_hdr **)realloc(lx_gc_starts, nc * sizeof(lx_gc_hdr *));
        if (!ns) { lx_gc_starts_n = 0; return; }
        lx_gc_starts = ns;
        lx_gc_starts_cap = nc;
    }
    size_t k = 0;
    for (size_t i = 0; i < lx_gc_objs_n; i += 1) lx_gc_starts[k++] = lx_gc_objs[i];
    if (!lx_gc_minor_mode) {
        for (size_t i = 0; i < lx_gc_old_n; i += 1) lx_gc_starts[k++] = lx_gc_old[i];
        for (size_t i = 0; i < lx_gc_old_new_n; i += 1) lx_gc_starts[k++] = lx_gc_old_new[i];
    }
    lx_gc_starts_n = k;
    lx_gc_sort_by_start(lx_gc_starts, k);
}
int lx_gc_starts_ready;
int lx_gc_fc_queries;
lx_gc_hdr *lx_gc_find_containing(void *w) {
    if (!lx_gc_starts_ready) {
        if (lx_gc_fc_queries < 8) {
            lx_gc_fc_queries += 1;
            unsigned char *p = (unsigned char *)w;
            for (size_t i = 0; i < lx_gc_objs_n; i += 1) {
                lx_gc_hdr *h = lx_gc_objs[i];
                unsigned char *base = (unsigned char *)LX_GC_PAYLOAD(h);
                if (p >= base && p < base + LX_GC_BYTES(h)) return h;
            }
            if (!lx_gc_minor_mode) {
                for (size_t i = 0; i < lx_gc_old_n; i += 1) {
                    lx_gc_hdr *h = lx_gc_old[i];
                    unsigned char *base = (unsigned char *)LX_GC_PAYLOAD(h);
                    if (p >= base && p < base + LX_GC_BYTES(h)) return h;
                }
                for (size_t i = 0; i < lx_gc_old_new_n; i += 1) {
                    lx_gc_hdr *h = lx_gc_old_new[i];
                    unsigned char *base = (unsigned char *)LX_GC_PAYLOAD(h);
                    if (p >= base && p < base + LX_GC_BYTES(h)) return h;
                }
            }
            return 0;
        }
        lx_gc_build_starts();
        lx_gc_starts_ready = 1;
    }
    size_t lo = 0;
    size_t hi = lx_gc_starts_n;
    while (lo < hi) {
        size_t mid = (lo + hi) / 2;
        if (LX_GC_PAYLOAD(lx_gc_starts[mid]) <= w) lo = mid + 1; else hi = mid;
    }
    if (lo == 0) return 0;
    lx_gc_hdr *h = lx_gc_starts[lo - 1];
    unsigned char *base = (unsigned char *)LX_GC_PAYLOAD(h);
    unsigned char *p = (unsigned char *)w;
    if (p >= base && p < base + LX_GC_BYTES(h)) return h;
    return 0;
}
lx_gc_hdr *lx_gc_old_owner_in(lx_gc_hdr **tab, size_t n, const void *slot) {
    size_t lo = 0;
    size_t hi = n;
    uintptr_t u = (uintptr_t)slot;
    while (lo < hi) {
        size_t mid = (lo + hi) / 2;
        if (u >= (uintptr_t)LX_GC_PAYLOAD(tab[mid])) lo = mid + 1; else hi = mid;
    }
    if (lo == 0) return 0;
    lx_gc_hdr *h = tab[lo - 1];
    unsigned char *base = (unsigned char *)LX_GC_PAYLOAD(h);
    const unsigned char *sp = (const unsigned char *)slot;
    if (sp >= base && sp < base + LX_GC_BYTES(h)) return h;
    return 0;
}
lx_gc_hdr *lx_gc_old_owner(const void *slot) {
    lx_gc_hdr *h = lx_gc_old_owner_in(lx_gc_old, lx_gc_old_n, slot);
    if (!h) h = lx_gc_old_owner_in(lx_gc_old_new, lx_gc_old_new_n, slot);
    return h;
}
void lx_gc_wb_add(lx_gc_hdr *h) {
    if (!LX_GC_ON || !h) return;
    if (!lx_gc_tls_ready) lx_gc_tls_init();
    lx_gc_tls *t = &lx_gc_t;
    if (t->wb_cap == 0) {
        t->wb_cap = 64;
        t->wb_keys = (lx_gc_hdr **)calloc(t->wb_cap, sizeof(lx_gc_hdr *));
    }
    if (2 * (t->wb_n + 1) >= t->wb_cap) {
        size_t nc = t->wb_cap * 2;
        lx_gc_hdr **nk = (lx_gc_hdr **)calloc(nc, sizeof(lx_gc_hdr *));
        size_t mask = nc - 1;
        for (size_t i = 0; i < t->wb_cap; i += 1) {
            lx_gc_hdr *k = t->wb_keys[i];
            if (!k) continue;
            size_t j = lx_gc_hash(k) & mask;
            while (nk[j]) j = (j + 1) & mask;
            nk[j] = k;
        }
        free(t->wb_keys);
        t->wb_keys = nk;
        t->wb_cap = nc;
    }
    size_t mask = t->wb_cap - 1;
    size_t i = lx_gc_hash(h) & mask;
    while (t->wb_keys[i]) {
        if (t->wb_keys[i] == h) return;
        i = (i + 1) & mask;
    }
    t->wb_keys[i] = h;
    t->wb_n += 1;
}
void lx_gc_old_reserve(lx_gc_hdr ***arr, size_t *cap, size_t need) {
    if (need <= *cap) return;
    size_t nc = *cap ? *cap : 64;
    while (nc < need) nc *= 2;
    lx_gc_hdr **no = (lx_gc_hdr **)realloc(*arr, nc * sizeof(lx_gc_hdr *));
    if (!no) { fprintf(stderr, "panic: out of memory\n"); exit(1); }
    *arr = no;
    *cap = nc;
}
void lx_gc_old_merge(void) {
    if (lx_gc_old_new_n == 0) return;
    if (lx_gc_old_n == 0) {
        free(lx_gc_old);
        lx_gc_old = lx_gc_old_new;
        lx_gc_old_n = lx_gc_old_new_n;
        lx_gc_old_cap = lx_gc_old_new_cap;
        lx_gc_old_new = 0;
        lx_gc_old_new_n = 0;
        lx_gc_old_new_cap = 0;
        return;
    }
    size_t total = lx_gc_old_n + lx_gc_old_new_n;
    lx_gc_hdr **m = (lx_gc_hdr **)malloc(total * sizeof(lx_gc_hdr *));
    if (!m) { fprintf(stderr, "panic: out of memory\n"); exit(1); }
    size_t i = 0, j = 0, k = 0;
    while (i < lx_gc_old_n && j < lx_gc_old_new_n) {
        if (LX_GC_PAYLOAD(lx_gc_old[i]) <= LX_GC_PAYLOAD(lx_gc_old_new[j]))
            m[k++] = lx_gc_old[i++];
        else
            m[k++] = lx_gc_old_new[j++];
    }
    while (i < lx_gc_old_n) m[k++] = lx_gc_old[i++];
    while (j < lx_gc_old_new_n) m[k++] = lx_gc_old_new[j++];
    free(lx_gc_old);
    lx_gc_old = m;
    lx_gc_old_n = total;
    lx_gc_old_cap = total;
    lx_gc_old_new_n = 0;
}
void lx_gc_clear_wb(void) {
    for (lx_gc_tls *t = lx_gc_threads; t; t = t->next) {
        if (t->wb_cap) memset(t->wb_keys, 0, t->wb_cap * sizeof(lx_gc_hdr *));
        t->wb_n = 0;
    }
}
int lx_gc_mark_word(void *w) {
    if (!w) return 1;
    uintptr_t u = (uintptr_t)w;
    if (u < lx_gc_heap_lo || u >= lx_gc_heap_hi) return 1;
    lx_gc_hdr *h = lx_gc_slot(w);
    if (!h) h = lx_gc_find_containing(w);
    if (!h) return 1;
    /* minor 只标新生代：老对象不扫（除非在写屏障记忆集里单独扫），也不压栈 */
    if (lx_gc_minor_mode && LX_GC_OLD_P(h)) return 1;
    if (LX_GC_MARKED(h)) return 0;
    LX_GC_SET_MARKED(h);
    if (LX_GC_NOPTR_P(h)) return 0;
    if (lx_gc_wl_n == lx_gc_wl_cap) {
        lx_gc_wl_cap *= 2;
        lx_gc_wl = (lx_gc_hdr **)realloc(lx_gc_wl, lx_gc_wl_cap * sizeof(lx_gc_hdr *));
    }
    lx_gc_wl[lx_gc_wl_n++] = h;
    return 0;
}
void lx_gc_scan(const void *base, size_t words) {
    const unsigned char *p = (const unsigned char *)base;
    size_t w = sizeof(void *);
    for (size_t i = 0; i + w <= words * w; i += w) {
        void *v;
        memcpy(&v, p + i, w);
        lx_gc_mark_word(v);
    }
}
void **lx_gc_proots;
size_t lx_gc_proots_n, lx_gc_proots_cap;
pthread_mutex_t lx_gc_proots_mtx = PTHREAD_MUTEX_INITIALIZER;
lx_gc_gslot lx_gc_gslots[4096];
size_t lx_gc_gslots_n;
void lx_gc_register_global_slot(void *base, size_t bytes) {
    if (!base || bytes == 0) return;
    pthread_mutex_lock(&lx_gc_proots_mtx);
    if (lx_gc_gslots_n < sizeof(lx_gc_gslots) / sizeof(lx_gc_gslots[0])) {
        lx_gc_gslots[lx_gc_gslots_n].base = base;
        lx_gc_gslots[lx_gc_gslots_n].words = bytes / sizeof(void *);
        lx_gc_gslots_n += 1;
    }
    pthread_mutex_unlock(&lx_gc_proots_mtx);
}
void lx_gc_scan_keeps(lx_gc_tls *t) {
    size_t n = t->keep_n;
    if (!n) return;
    size_t nw = (n + 63) >> 6;
    for (size_t wi = 0; wi < nw; wi += 1) {
        uint64_t mask = t->keep_old[wi];
        if (mask == ~(uint64_t)0) continue;
        size_t base = wi << 6;
        size_t lim = base + 64;
        if (lim > n) lim = n;
        uint64_t bit = (uint64_t)1;
        for (size_t i = base; i < lim; i += 1, bit <<= 1) {
            if (mask & bit) continue;
            if (lx_gc_mark_word(t->keepbuf[i])) {
                t->keep_old[wi] |= bit;
                mask |= bit;
            }
        }
    }
}
lx_sync_keep_node *lx_sync_keep_head;
pthread_mutex_t lx_sync_keep_mtx = PTHREAD_MUTEX_INITIALIZER;
void lx_gc_mark_all(void) {
    /* 回收在 lx_gc_alloc_mtx 内进行：注册表此刻不会增删，各线程缓冲静止。
       每个线程各自的 keepbuf 与根栈都要扫——对象由哪个线程分配、根登记在
       哪个线程，与"它现在被谁引用"无关。 */
    for (lx_gc_tls *t = lx_gc_threads; t; t = t->next) {
        if (lx_gc_minor_mode) lx_gc_scan_keeps(t);
        else lx_gc_scan(t->keepbuf, t->keep_n);
        for (size_t i = 0; i < t->top; i += 1)
            lx_gc_scan(t->rb[i], t->rw[i]);
        if (t->ret_base && t->ret_bytes >= sizeof(void *))
            lx_gc_scan(t->ret_base, t->ret_bytes / sizeof(void *));
    }
    /* 同步原语控制块常驻根表：v1 不提供同步对象析构，控制块及其 T 负载
       在进程生命周期内保持存活，避免句柄被保守扫描漏掉时悬垂。 */
    pthread_mutex_lock(&lx_sync_keep_mtx);
    for (lx_sync_keep_node *n = lx_sync_keep_head; n; n = n->next)
        lx_gc_mark_word(n->ptr);
    pthread_mutex_unlock(&lx_sync_keep_mtx);
    /* M7：挂起任务的持久根（定义与 API 在任务运行时区，这里只扫） */
    pthread_mutex_lock(&lx_gc_proots_mtx);
    if (lx_gc_proots_n) lx_gc_scan(lx_gc_proots, lx_gc_proots_n);
    for (size_t gi = 0; gi < lx_gc_gslots_n; gi += 1)
        lx_gc_scan(lx_gc_gslots[gi].base, lx_gc_gslots[gi].words);
    pthread_mutex_unlock(&lx_gc_proots_mtx);
    while (lx_gc_wl_n) {
        lx_gc_hdr *h = lx_gc_wl[--lx_gc_wl_n];
        lx_gc_scan(LX_GC_PAYLOAD(h), LX_GC_BYTES(h) / sizeof(void *));
    }
}
void lx_gc_free_dead(lx_gc_hdr *h) {
    size_t bs = LX_GC_BYTES(h);
    int c;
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
void lx_gc_collect_minor_locked(void) {
    lx_gc_runs += 1;
    lx_gc_minors += 1;
    int64_t t0 = lx_now_ns();
    /* 起点索引按需构建：标记期间有新对象追加，所以每轮在这里作废。 */
    lx_gc_starts_ready = 0;
    lx_gc_fc_queries = 0;
    for (size_t i = 0; i < lx_gc_objs_n; i += 1) LX_GC_CLR_MARKED(lx_gc_objs[i]);
    lx_gc_wl_n = 0;
    lx_gc_minor_mode = 1;
    lx_gc_mark_all();
    /* 记忆集里的老对象：只扫这些，不扫整个老年代 */
    for (lx_gc_tls *t = lx_gc_threads; t; t = t->next) {
        for (size_t i = 0; i < t->wb_cap; i += 1) {
            lx_gc_hdr *h = t->wb_keys[i];
            if (!h || LX_GC_NOPTR_P(h)) continue;
            lx_gc_scan(LX_GC_PAYLOAD(h), LX_GC_BYTES(h) / sizeof(void *));
        }
    }
    while (lx_gc_wl_n) {
        lx_gc_hdr *h = lx_gc_wl[--lx_gc_wl_n];
        lx_gc_scan(LX_GC_PAYLOAD(h), LX_GC_BYTES(h) / sizeof(void *));
    }
    lx_gc_minor_mode = 0;
    size_t dead = 0;
    size_t promoted = 0;
    /* 只清扫新生代：存活者晋升并追加到老年代增量表，死对象释放；老年代不动 */
    for (size_t i = 0; i < lx_gc_objs_n; i += 1) {
        lx_gc_hdr *h = lx_gc_objs[i];
        if (LX_GC_MARKED(h)) {
            LX_GC_CLR_MARKED(h);
            LX_GC_SET_OLD(h);
            lx_gc_old_reserve(&lx_gc_old_new, &lx_gc_old_new_cap, lx_gc_old_new_n + 1);
            lx_gc_old_new[lx_gc_old_new_n++] = h;
            promoted += 1;
        } else {
            dead += LX_GC_BYTES(h) + sizeof(lx_gc_hdr);
            lx_gc_free_dead(h);
        }
    }
    lx_gc_objs_n = 0;
    if (lx_gc_tab_cap) memset(lx_gc_tab, 0, lx_gc_tab_cap * sizeof(lx_gc_hdr *));
    if (promoted) {
        if (lx_gc_old_new_n > 1)
            qsort(lx_gc_old_new, lx_gc_old_new_n, sizeof(lx_gc_hdr *), lx_gc_cmp_start);
        /* 先把增量并入老年代精确哈希（满载才整表重建，摊还 O(1)），再决定是否
           与基准有序表归并；顺序不能反——归并会把增量清空。 */
        lx_gc_oldtab_sync();
        if (lx_gc_old_n == 0 || lx_gc_old_new_n * 2 >= lx_gc_old_n) lx_gc_old_merge();
    }
    lx_gc_live = lx_gc_old_n + lx_gc_old_new_n;
    lx_gc_committed -= dead;
    lx_gc_freed += dead;
    lx_gc_promoted += promoted;
    lx_gc_young_alloc = 0;
    lx_gc_clear_wb();
    lx_gc_minor_ns += (size_t)(lx_now_ns() - t0);
}
void lx_gc_collect_locked(void) {
    lx_gc_runs += 1;
    lx_gc_majors += 1;
    int64_t t0 = lx_now_ns();
    lx_gc_starts_ready = 0;
    lx_gc_fc_queries = 0;
    for (size_t i = 0; i < lx_gc_objs_n; i += 1) LX_GC_CLR_MARKED(lx_gc_objs[i]);
    for (size_t i = 0; i < lx_gc_old_n; i += 1) LX_GC_CLR_MARKED(lx_gc_old[i]);
    for (size_t i = 0; i < lx_gc_old_new_n; i += 1) LX_GC_CLR_MARKED(lx_gc_old_new[i]);
    lx_gc_wl_n = 0;
    lx_gc_minor_mode = 0;
    lx_gc_mark_all();
    size_t dead = 0;
    size_t promoted = 0;
    /* 存活对象统一收进 lx_gc_old：基准表就地前向压实（k <= i 恒成立），
       增量与新生代存活者依次追加在后，最后整体排序。 */
    lx_gc_old_reserve(&lx_gc_old, &lx_gc_old_cap, lx_gc_old_n + lx_gc_old_new_n + lx_gc_objs_n);
    size_t k = 0;
    for (size_t i = 0; i < lx_gc_old_n; i += 1) {
        lx_gc_hdr *h = lx_gc_old[i];
        if (LX_GC_MARKED(h)) {
            LX_GC_CLR_MARKED(h);
            lx_gc_old[k++] = h;
        } else {
            dead += LX_GC_BYTES(h) + sizeof(lx_gc_hdr);
            lx_gc_free_dead(h);
        }
    }
    for (size_t i = 0; i < lx_gc_old_new_n; i += 1) {
        lx_gc_hdr *h = lx_gc_old_new[i];
        if (LX_GC_MARKED(h)) {
            LX_GC_CLR_MARKED(h);
            lx_gc_old[k++] = h;
        } else {
            dead += LX_GC_BYTES(h) + sizeof(lx_gc_hdr);
            lx_gc_free_dead(h);
        }
    }
    for (size_t i = 0; i < lx_gc_objs_n; i += 1) {
        lx_gc_hdr *h = lx_gc_objs[i];
        if (LX_GC_MARKED(h)) {
            LX_GC_CLR_MARKED(h);
            if (!LX_GC_OLD_P(h)) { LX_GC_SET_OLD(h); promoted += 1; }
            lx_gc_old[k++] = h;
        } else {
            dead += LX_GC_BYTES(h) + sizeof(lx_gc_hdr);
            lx_gc_free_dead(h);
        }
    }
    lx_gc_objs_n = 0;
    lx_gc_old_new_n = 0;
    lx_gc_sort_by_start(lx_gc_old, k);
    lx_gc_old_n = k;
    if (lx_gc_tab_cap) memset(lx_gc_tab, 0, lx_gc_tab_cap * sizeof(lx_gc_hdr *));
    lx_gc_oldtab_rebuild();
    lx_gc_live = k;
    lx_gc_committed -= dead;
    lx_gc_freed += dead;
    lx_gc_promoted += promoted;
    lx_gc_young_alloc = 0;
    lx_gc_clear_wb();
    /* §19.2：下一轮的触发线抬到"当前已提交 + 按比例的增长量" */
    size_t grow = (lx_gc_committed * (size_t)LX_GC_GROWTH_PCT) / 100;
    if (grow < (size_t)LX_GC_MIN_GROWTH) grow = (size_t)LX_GC_MIN_GROWTH;
    lx_gc_threshold = lx_gc_committed + grow;
    lx_gc_major_ns += (size_t)(lx_now_ns() - t0);
}
int lx_gc_stop_requested(void) {
    pthread_mutex_lock(&lx_gc_park_mtx);
    int w = lx_gc_want_stop;
    pthread_mutex_unlock(&lx_gc_park_mtx);
    return w;
}
void lx_gc_collect_stw(int minor) {
    lx_gc_lock();
    int empty = !LX_GC_ON || lx_gc_live == 0 || (minor && lx_gc_young_alloc == 0);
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
    if (minor) lx_gc_collect_minor_locked();
    else lx_gc_collect_locked();
    lx_gc_unlock();

    pthread_mutex_lock(&lx_gc_park_mtx);
    lx_gc_want_stop = 0;
    lx_gc_collect_busy = 0;
    pthread_cond_broadcast(&lx_gc_resume_cv);
    pthread_mutex_unlock(&lx_gc_park_mtx);
}
void lx_gc_collect(void) {
    lx_gc_tls_init();
    lx_gc_collect_stw(0);
}
void lx_gc_report(void) {
    if (lx_inspect_active()) {
        fprintf(stderr, "lx inspect: allocs=%lld bytes=%lld gc_live=%zu gc_committed=%zu gc_peak=%zu gc_runs=%zu\n",
                __atomic_load_n(&lx_inspect_allocs, __ATOMIC_RELAXED),
                __atomic_load_n(&lx_inspect_bytes, __ATOMIC_RELAXED),
                lx_gc_live_count(), lx_gc_committed, lx_gc_peak, lx_gc_runs);
    }
    if (!getenv("LX_GC_STATS")) return;
    fprintf(stderr, "lx gc: runs=%zu live=%zu committed=%zu freed=%zu peak=%zu threshold=%zu reused=%zu pool=%zu blocked=%zu minor=%zu major=%zu promoted=%zu minor_ns=%zu major_ns=%zu\n",
            lx_gc_runs, lx_gc_live_count(), lx_gc_committed, lx_gc_freed, lx_gc_peak, lx_gc_threshold, lx_gc_reused, lx_gc_pool_bytes, lx_gc_blocked,
            lx_gc_minors, lx_gc_majors, lx_gc_promoted, lx_gc_minor_ns, lx_gc_major_ns);
}
void lx_gc_free_all(void) {
    lx_gc_lock();
    for (size_t i = 0; i < lx_gc_objs_n; i += 1) free(lx_gc_objs[i]);
    for (size_t i = 0; i < lx_gc_old_n; i += 1) free(lx_gc_old[i]);
    for (size_t i = 0; i < lx_gc_old_new_n; i += 1) free(lx_gc_old_new[i]);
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
    free(lx_gc_old);
    lx_gc_old = 0;
    lx_gc_old_n = 0;
    lx_gc_old_cap = 0;
    free(lx_gc_old_new);
    lx_gc_old_new = 0;
    lx_gc_old_new_n = 0;
    lx_gc_old_new_cap = 0;
    free(lx_gc_oldtab);
    lx_gc_oldtab = 0;
    lx_gc_oldtab_cap = 0;
    if (lx_gc_main_state.wb_keys) {
        free(lx_gc_main_state.wb_keys);
        lx_gc_main_state.wb_keys = 0;
        lx_gc_main_state.wb_cap = 0;
        lx_gc_main_state.wb_n = 0;
    }
    lx_gc_live = 0;
    lx_gc_committed = 0;
    lx_gc_objs_n = 0;
    lx_gc_young_alloc = 0;
    lx_gc_unlock();
}
size_t lx_gc_live_count(void) { return lx_gc_live; }
size_t lx_gc_push_slow(void *base, size_t words) {
    lx_gc_tls_init();
    lx_gc_tls *t = &lx_gc_t;
    if (!LX_GC_ON || words == 0) return t->top;
    if (t->top == t->rcap) {
        t->rcap *= 2;
        t->rb = (void **)realloc(t->rb, t->rcap * sizeof(void *));
        t->rw = (size_t *)realloc(t->rw, t->rcap * sizeof(size_t));
    }
    t->rb[t->top] = base;
    t->rw[t->top] = words;
    t->top += 1;
    /* 同 keep：根区间登记完成之后才允许停车 */
    if (lx_gc_mt_load()) lx_gc_safepoint();
    return t->top;
}
void lx_gc_root_release(void *slot) {
    if (!LX_GC_ON || !slot) return;
    lx_gc_tls *t = lx_gc_cur();
    if (!t->ready) return;
    size_t i = t->top;
    while (i > 0) {
        i -= 1;
        if (t->rb[i] == slot) break;
    }
    if (i >= t->top || t->rb[i] != slot) return;
    void *base = t->rb[i];
    size_t words = t->rw[i];
    t->rb[i] = NULL;
    t->rw[i] = 0;
    if (base && words > 0) lx_gc_keep_drop_words(t, base, words);
}
int32_t lx_ffi_last_error(void) {
#if defined(_WIN32)
    return (int32_t)(*_errno());
#elif defined(__APPLE__)
    return (int32_t)(*__error());
#else
    return (int32_t)(*__errno_location());
#endif
}
void lx_gc_blocking_enter(void) {
    lx_gc_t.blocking += 1;
    lx_gc_mark_waiter();
}
void lx_gc_blocking_exit(void) {
    if (lx_gc_t.blocking == 0) return;
    /* 先撤销阻塞标记：若停世请求在途，unmark_waiter 内部会先停车等放行，
       之后才能安全地碰分配锁/触发回收。 */
    lx_gc_unmark_waiter();
    lx_gc_lock();
    lx_gc_t.blocking -= 1;
    int major_trigger = lx_gc_t.blocking == 0 && LX_GC_ON
        && lx_gc_committed >= lx_gc_threshold;
    int minor_trigger = lx_gc_t.blocking == 0 && LX_GC_ON
        && lx_gc_young_alloc > 0 && lx_gc_young_alloc >= lx_gc_nursery_threshold;
    lx_gc_unlock();
    /* 回收必须放掉分配锁再停世：其它线程在 alloc_mtx 上排队停不了车 */
    if (major_trigger) lx_gc_collect_stw(0);
    else if (minor_trigger) lx_gc_collect_stw(1);
}
void *lx_gc_alloc_slow(size_t size, int raw) {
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
        if (LX_GC_ON && !lx_gc_t.blocking && !collected) {
            int major_need = lx_gc_committed + total >= lx_gc_threshold
                || (lx_gc_max_heap && lx_gc_committed + total > lx_gc_max_heap);
            int minor_need = lx_gc_young_alloc > 0
                && lx_gc_young_alloc + total >= lx_gc_nursery_threshold;
            if (major_need || minor_need) {
                collected = 1;
                lx_gc_unlock();
                lx_gc_collect_stw(major_need ? 0 : 1);
                continue;
            }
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
                void *r = lx_gc_finish(f, raw);
                lx_gc_unlock();
                return r;
            }
        } else if (LX_GC_REUSE && big >= 0 && lx_gc_free_big[big]) {
            lx_gc_hdr *f = lx_gc_free_big[big];
            lx_gc_free_big[big] = *(lx_gc_hdr **)LX_GC_PAYLOAD(f);
            f->size = size;
            lx_gc_reused += 1;
            void *r = lx_gc_finish(f, raw);
            lx_gc_unlock();
            return r;
        }
        h = (lx_gc_hdr *)lx_alloc_real_malloc(total);
        if (!h && LX_GC_ON && !lx_gc_t.blocking && !oom_retry) {
            oom_retry = 1;
            lx_gc_unlock();
            lx_gc_collect_stw(0);
            continue;
        }
        break;
    }
    if (!h) { fprintf(stderr, "panic: out of memory\n"); exit(1); }
    h->size = size;
    lx_gc_pool_bytes += total;
    void *r = lx_gc_finish(h, raw);
    lx_gc_unlock();
    return r;
}
void *lx_gc_alloc_raw_growable(size_t size) {
    if (size >= (size_t)4096 && size <= LX_GC_BIG_MAX / 2 && size <= SIZE_MAX / 2) size *= 2;
    return lx_gc_alloc_impl(size, 1);
}
void *lx_gc_new(size_t n) {
    void *p = lx_gc_alloc(n);
    lx_gc_keep(p);
    return p;
}
void *lx_gc_new_raw(size_t n) {
    void *p = lx_gc_alloc_raw(n);
    lx_gc_keep(p);
    return p;
}
void lx_sync_panic(const char *m) {
    lx_panic_raise((lx_str){ m, (int64_t)strlen(m) });
}
void lx_sync_keep_root(void *p) {
    lx_sync_keep_node *n = (lx_sync_keep_node *)malloc(sizeof(lx_sync_keep_node));
    if (!n) { fprintf(stderr, "panic: out of memory\n"); exit(1); }
    n->ptr = p;
    pthread_mutex_lock(&lx_sync_keep_mtx);
    n->next = lx_sync_keep_head;
    lx_sync_keep_head = n;
    pthread_mutex_unlock(&lx_sync_keep_mtx);
}
lx_sync_obj *lx_sync_obj_new(size_t sz, int kind) {
    size_t off = (sizeof(lx_sync_obj) + 15u) & ~(size_t)15u;
    size_t total = off + 16u + sz;
    lx_sync_obj *o = (lx_sync_obj *)lx_gc_new(total);
    memset(o, 0, total);
    pthread_mutex_init(&o->mtx, (const pthread_mutexattr_t *)0);
    o->kind = kind;
    o->payload = (char *)o + off + 16u;
    lx_sync_keep_root(o);
    return o;
}
void *lx_sync_payload(lx_sync_obj *o) {
    return o->payload;
}
void *lx_sync_lock(void *h) {
    lx_sync_obj *o = (lx_sync_obj *)(intptr_t)h;
    if (!o) lx_sync_panic("lock: 无效的同步对象");
    if (o->kind == 1) {
        /* RwLock：写锁。先检查递归（同线程已持有读/写都拒绝） */
        if ((o->locked && pthread_equal(o->writer_owner, pthread_self()))
            || (o->readers > 0 && o->write_locked && pthread_equal(o->writer_owner, pthread_self())))
            lx_sync_panic("RwLock 不支持递归/升级加锁");
        if (pthread_mutex_trylock(&o->mtx) != 0) {
            lx_gc_blocking_enter();
            pthread_mutex_lock(&o->mtx);
            lx_gc_blocking_exit();
        }
        while (o->readers > 0 || o->write_locked) {
            lx_gc_blocking_enter();
            pthread_mutex_unlock(&o->mtx);
            /* 无独立条件变量时用短等待轮询；正确性由互斥量保护 */
            struct timespec ts; ts.tv_sec = 0; ts.tv_nsec = 1000000;
            nanosleep(&ts, (struct timespec *)0);
            lx_gc_blocking_exit();
            lx_gc_blocking_enter();
            pthread_mutex_lock(&o->mtx);
            lx_gc_blocking_exit();
        }
        o->write_locked = 1;
        o->locked = 1;
        o->writer_owner = pthread_self();
        lx_sync_guard_hdr *gh = (lx_sync_guard_hdr *)((char *)o->payload - 16);
        gh->obj = o; gh->write = 1;
        pthread_mutex_unlock(&o->mtx);
        return o->payload;
    }
    if (o->locked && pthread_equal(o->owner, pthread_self()))
        lx_sync_panic("Mutex 不支持同一线程重复加锁");
    if (pthread_mutex_trylock(&o->mtx) != 0) {
        lx_gc_blocking_enter();
        pthread_mutex_lock(&o->mtx);
        lx_gc_blocking_exit();
    }
    /* 已有其他线程持锁：释放内部锁短睡重试，等到 o->locked 清零再进入临界区。
     * 缺这段等待会让两个线程同时通过双检锁（OnceLock::with_or_init 会初始化两次）。 */
    while (o->locked) {
        lx_gc_blocking_enter();
        pthread_mutex_unlock(&o->mtx);
        struct timespec ts; ts.tv_sec = 0; ts.tv_nsec = 1000000;
        nanosleep(&ts, (struct timespec *)0);
        lx_gc_blocking_exit();
        lx_gc_blocking_enter();
        pthread_mutex_lock(&o->mtx);
        lx_gc_blocking_exit();
    }
    o->locked = 1;
    o->owner = pthread_self();
    lx_sync_guard_hdr *gh = (lx_sync_guard_hdr *)((char *)o->payload - 16);
    gh->obj = o; gh->write = 1;
    pthread_mutex_unlock(&o->mtx);
    return o->payload;
}
void *lx_sync_read(void *h) {
    lx_sync_obj *o = (lx_sync_obj *)(intptr_t)h;
    if (!o) lx_sync_panic("read: 无效的同步对象");
    if (o->write_locked && pthread_equal(o->writer_owner, pthread_self()))
        lx_sync_panic("RwLock 不支持同一线程在写锁内再加读锁");
    lx_gc_blocking_enter();
    pthread_mutex_lock(&o->mtx);
    while (o->write_locked) {
        pthread_mutex_unlock(&o->mtx);
        struct timespec ts; ts.tv_sec = 0; ts.tv_nsec = 1000000;
        nanosleep(&ts, (struct timespec *)0);
        pthread_mutex_lock(&o->mtx);
    }
    o->readers += 1;
    lx_sync_guard_hdr *gh = (lx_sync_guard_hdr *)((char *)o->payload - 16);
    gh->obj = o; gh->write = 0;
    pthread_mutex_unlock(&o->mtx);
    lx_gc_blocking_exit();
    return o->payload;
}
void *lx_sync_try_lock(void *h, int write) {
    lx_sync_obj *o = (lx_sync_obj *)(intptr_t)h;
    if (!o) return (void *)0;
    if (o->kind == 1) {
        if (!write) {
            if (pthread_mutex_trylock(&o->mtx) != 0) return (void *)0;
            void *r = (void *)0;
            if (!o->write_locked) {
                if (o->write_locked && pthread_equal(o->writer_owner, pthread_self())) r = (void *)0;
                else {
                    o->readers += 1;
                    lx_sync_guard_hdr *gh = (lx_sync_guard_hdr *)((char *)o->payload - 16);
                    gh->obj = o; gh->write = 0;
                    r = o->payload;
                }
            }
            pthread_mutex_unlock(&o->mtx);
            return r;
        }
        if (pthread_mutex_trylock(&o->mtx) != 0) return (void *)0;
        void *r = (void *)0;
        if (!o->write_locked && o->readers == 0) {
            o->write_locked = 1; o->locked = 1; o->writer_owner = pthread_self();
            lx_sync_guard_hdr *gh = (lx_sync_guard_hdr *)((char *)o->payload - 16);
            gh->obj = o; gh->write = 1;
            r = o->payload;
        }
        pthread_mutex_unlock(&o->mtx);
        return r;
    }
    if (o->locked && pthread_equal(o->owner, pthread_self())) return (void *)0;
    if (pthread_mutex_trylock(&o->mtx) != 0) return (void *)0;
    void *r = (void *)0;
    if (!o->locked) {
        o->locked = 1; o->owner = pthread_self();
        lx_sync_guard_hdr *gh = (lx_sync_guard_hdr *)((char *)o->payload - 16);
        gh->obj = o; gh->write = 1;
        r = o->payload;
    }
    pthread_mutex_unlock(&o->mtx);
    return r;
}
void lx_sync_unlock(void *p) {
    if (!p) return;
    lx_sync_guard_hdr *gh = (lx_sync_guard_hdr *)((char *)p - 16);
    lx_sync_obj *o = gh->obj;
    if (!o) return;
    gh->obj = (lx_sync_obj *)0;
    pthread_mutex_lock(&o->mtx);
    if (o->kind == 1) {
        if (gh->write) {
            o->write_locked = 0; o->locked = 0;
        } else if (o->readers > 0) {
            o->readers -= 1;
        }
    } else {
        o->locked = 0;
    }
    pthread_mutex_unlock(&o->mtx);
}
int lx_sync_is_locked(void *h) {
    lx_sync_obj *o = (lx_sync_obj *)(intptr_t)h;
    if (!o) return 0;
    pthread_mutex_lock(&o->mtx);
    int r = o->kind == 1 ? (o->write_locked || o->readers > 0) : o->locked;
    pthread_mutex_unlock(&o->mtx);
    return r;
}
void *lx_sync_cond_new(void) {
    lx_sync_cond *c = (lx_sync_cond *)lx_gc_new(sizeof(lx_sync_cond));
    memset(c, 0, sizeof(*c));
    pthread_mutex_init(&c->m, (const pthread_mutexattr_t *)0);
    pthread_cond_init(&c->cv, (const pthread_condattr_t *)0);
    lx_sync_keep_root(c);
    return c;
}
void *lx_sync_cond_wait(void *ch, void *p) {
    lx_sync_cond *c = (lx_sync_cond *)(intptr_t)ch;
    if (!c || !p) lx_sync_panic("Condvar::wait: 无效参数");
    lx_sync_guard_hdr *gh = (lx_sync_guard_hdr *)((char *)p - 16);
    lx_sync_obj *o = gh->obj;
    if (!o) lx_sync_panic("Condvar::wait: guard 已失效");
    pthread_mutex_lock(&c->m);
    pthread_mutex_lock(&o->mtx);
    if (o->kind == 1) {
        if (gh->write) { o->write_locked = 0; o->locked = 0; }
        else if (o->readers > 0) o->readers -= 1;
    } else {
        if (!o->locked) { pthread_mutex_unlock(&o->mtx); pthread_mutex_unlock(&c->m); lx_sync_panic("Condvar::wait: 未持有锁"); }
        o->locked = 0;
    }
    pthread_mutex_unlock(&o->mtx);
    pthread_cond_wait(&c->cv, &c->m);
    pthread_mutex_unlock(&c->m);
    /* 重新取得用户锁 */
    lx_gc_blocking_enter();
    pthread_mutex_lock(&o->mtx);
    if (o->kind == 1) {
        while (o->write_locked || o->readers > 0) {
            pthread_mutex_unlock(&o->mtx);
            struct timespec ts; ts.tv_sec = 0; ts.tv_nsec = 1000000;
            nanosleep(&ts, (struct timespec *)0);
            pthread_mutex_lock(&o->mtx);
        }
        if (gh->write) { o->write_locked = 1; o->locked = 1; o->writer_owner = pthread_self(); }
        else o->readers += 1;
    } else {
        while (o->locked) {
            pthread_mutex_unlock(&o->mtx);
            struct timespec ts; ts.tv_sec = 0; ts.tv_nsec = 1000000;
            nanosleep(&ts, (struct timespec *)0);
            pthread_mutex_lock(&o->mtx);
        }
        o->locked = 1; o->owner = pthread_self();
    }
    gh->obj = o;
    pthread_mutex_unlock(&o->mtx);
    lx_gc_blocking_exit();
    return p;
}
int64_t lx_sync_now_ms(void) {
    struct timespec ts;
    clock_gettime(CLOCK_REALTIME, &ts);
    return (int64_t)ts.tv_sec * 1000 + (int64_t)(ts.tv_nsec / 1000000);
}
void *lx_sync_cond_wait_timeout(void *ch, void *p, int64_t ms) {
    lx_sync_cond *c = (lx_sync_cond *)(intptr_t)ch;
    if (!c || !p) lx_sync_panic("Condvar::wait_timeout: 无效参数");
    lx_sync_guard_hdr *gh = (lx_sync_guard_hdr *)((char *)p - 16);
    lx_sync_obj *o = gh->obj;
    if (!o) lx_sync_panic("Condvar::wait_timeout: guard 已失效");
    if (ms < 0) ms = 0;
    struct timespec deadline;
    clock_gettime(CLOCK_REALTIME, &deadline);
    deadline.tv_sec += (time_t)(ms / 1000);
    deadline.tv_nsec += (long)((ms % 1000) * 1000000);
    if (deadline.tv_nsec >= 1000000000L) {
        deadline.tv_sec += 1;
        deadline.tv_nsec -= 1000000000L;
    }
    pthread_mutex_lock(&c->m);
    pthread_mutex_lock(&o->mtx);
    if (o->kind == 1) {
        if (gh->write) { o->write_locked = 0; o->locked = 0; }
        else if (o->readers > 0) o->readers -= 1;
    } else {
        if (!o->locked) { pthread_mutex_unlock(&o->mtx); pthread_mutex_unlock(&c->m); lx_sync_panic("Condvar::wait_timeout: 未持有锁"); }
        o->locked = 0;
    }
    pthread_mutex_unlock(&o->mtx);
    pthread_cond_timedwait(&c->cv, &c->m, &deadline);
    pthread_mutex_unlock(&c->m);
    /* 重新取得用户锁（无论条件成立还是超时，返回时都必须持有锁） */
    lx_gc_blocking_enter();
    pthread_mutex_lock(&o->mtx);
    if (o->kind == 1) {
        while (o->write_locked || o->readers > 0) {
            pthread_mutex_unlock(&o->mtx);
            struct timespec ts; ts.tv_sec = 0; ts.tv_nsec = 1000000;
            nanosleep(&ts, (struct timespec *)0);
            pthread_mutex_lock(&o->mtx);
        }
        if (gh->write) { o->write_locked = 1; o->locked = 1; o->writer_owner = pthread_self(); }
        else o->readers += 1;
    } else {
        while (o->locked) {
            pthread_mutex_unlock(&o->mtx);
            struct timespec ts; ts.tv_sec = 0; ts.tv_nsec = 1000000;
            nanosleep(&ts, (struct timespec *)0);
            pthread_mutex_lock(&o->mtx);
        }
        o->locked = 1; o->owner = pthread_self();
    }
    gh->obj = o;
    pthread_mutex_unlock(&o->mtx);
    lx_gc_blocking_exit();
    return p;
}
void lx_sync_cond_notify_one(void *ch) {
    lx_sync_cond *c = (lx_sync_cond *)(intptr_t)ch;
    if (!c) return;
    pthread_mutex_lock(&c->m);
    pthread_cond_signal(&c->cv);
    pthread_mutex_unlock(&c->m);
}
void lx_sync_cond_notify_all(void *ch) {
    lx_sync_cond *c = (lx_sync_cond *)(intptr_t)ch;
    if (!c) return;
    pthread_mutex_lock(&c->m);
    pthread_cond_broadcast(&c->cv);
    pthread_mutex_unlock(&c->m);
}
void *lx_sync_oncelock_new(size_t sz) {
    lx_sync_obj *o = lx_sync_obj_new(sz, 2);
    return o;
}
int lx_sync_oncelock_set(void *h, const void *src, size_t sz) {
    lx_sync_obj *o = (lx_sync_obj *)(intptr_t)h;
    if (!o) return 0;
    pthread_mutex_lock(&o->mtx);
    if (o->once_set) { pthread_mutex_unlock(&o->mtx); return 0; }
    memcpy(o->payload, src, sz);
    o->once_set = 1;
    pthread_mutex_unlock(&o->mtx);
    return 1;
}
int lx_sync_oncelock_is_set(void *h) {
    lx_sync_obj *o = (lx_sync_obj *)(intptr_t)h;
    if (!o) return 0;
    pthread_mutex_lock(&o->mtx);
    int r = o->once_set;
    pthread_mutex_unlock(&o->mtx);
    return r;
}
void *lx_sync_oncelock_get(void *h) {
    lx_sync_obj *o = (lx_sync_obj *)(intptr_t)h;
    if (!o || !o->once_set) lx_sync_panic("OnceLock::get: 尚未初始化");
    return o->payload;
}
int lx_sync_memorder(int o) {
    switch (o) {
        case 0: return __ATOMIC_RELAXED;
        case 1: return __ATOMIC_ACQUIRE;
        case 2: return __ATOMIC_RELEASE;
        case 3: return __ATOMIC_ACQ_REL;
        case 4: return __ATOMIC_SEQ_CST;
        default: lx_sync_panic("非法内存序 MemOrder"); return __ATOMIC_SEQ_CST;
    }
}
void *lx_sync_atomic_new(const void *src, size_t sz) {
    void *p = lx_gc_new(sz);
    memcpy(p, src, sz);
    lx_sync_keep_root(p);
    return p;
}
uint64_t lx_sync_atomic_load(void *p, size_t sz, int ord) {
    int mo = lx_sync_memorder(ord);
    if (sz == 1) return (uint64_t)__atomic_load_n((uint8_t *)p, mo);
    if (sz == 2) return (uint64_t)__atomic_load_n((uint16_t *)p, mo);
    if (sz == 4) return (uint64_t)__atomic_load_n((uint32_t *)p, mo);
    return (uint64_t)__atomic_load_n((uint64_t *)p, mo);
}
void lx_sync_atomic_store(void *p, uint64_t v, size_t sz, int ord) {
    int mo = lx_sync_memorder(ord);
    if (sz == 1) __atomic_store_n((uint8_t *)p, (uint8_t)v, mo);
    else if (sz == 2) __atomic_store_n((uint16_t *)p, (uint16_t)v, mo);
    else if (sz == 4) __atomic_store_n((uint32_t *)p, (uint32_t)v, mo);
    else __atomic_store_n((uint64_t *)p, v, mo);
}
uint64_t lx_sync_atomic_cmpxchg(void *p, uint64_t expect, uint64_t nw, size_t sz, int soff, int foff) {
    int so = lx_sync_memorder(soff), fo = lx_sync_memorder(foff);
    uint64_t exp = expect;
    int ok;
    if (sz == 1) { uint8_t e = (uint8_t)exp; ok = __atomic_compare_exchange_n((uint8_t *)p, &e, (uint8_t)nw, 0, so, fo); exp = e; }
    else if (sz == 2) { uint16_t e = (uint16_t)exp; ok = __atomic_compare_exchange_n((uint16_t *)p, &e, (uint16_t)nw, 0, so, fo); exp = e; }
    else if (sz == 4) { uint32_t e = (uint32_t)exp; ok = __atomic_compare_exchange_n((uint32_t *)p, &e, (uint32_t)nw, 0, so, fo); exp = e; }
    else { uint64_t e = exp; ok = __atomic_compare_exchange_n((uint64_t *)p, &e, nw, 0, so, fo); exp = e; }
    return ok ? expect : exp;
}
uint64_t lx_sync_atomic_rmw(void *p, uint64_t v, size_t sz, int op, int ord) {
    int mo = lx_sync_memorder(ord);
#define LX_RMW(T) do { T *q = (T *)p; T vv = (T)v; \
    if (op == 0) return (uint64_t)__atomic_exchange_n(q, vv, mo); \
    if (op == 1) return (uint64_t)__atomic_fetch_add(q, vv, mo); \
    if (op == 2) return (uint64_t)__atomic_fetch_sub(q, vv, mo); \
    if (op == 3) return (uint64_t)__atomic_fetch_and(q, vv, mo); \
    if (op == 4) return (uint64_t)__atomic_fetch_or(q, vv, mo); \
    return (uint64_t)__atomic_fetch_xor(q, vv, mo); } while (0)
    if (sz == 1) LX_RMW(uint8_t);
    if (sz == 2) LX_RMW(uint16_t);
    if (sz == 4) LX_RMW(uint32_t);
    LX_RMW(uint64_t);
#undef LX_RMW
}
lx_rt_deque *lx_rt_qs;                  /* 每工作线程一条本地队列 */
lx_rt_task *lx_rt_inject_head, *lx_rt_inject_tail;
pthread_mutex_t lx_rt_inject_mtx = PTHREAD_MUTEX_INITIALIZER;
pthread_cond_t lx_rt_idle_cv = PTHREAD_COND_INITIALIZER;  /* 配合 inject_mtx：有活或收工 */
int lx_rt_stopping;
int lx_rt_registered;
pthread_t *lx_rt_tids;
int lx_rt_nworkers;
int lx_rt_started;
__thread lx_rt_deque *lx_rt_local;      /* NULL = 非工作线程 */
void lx_rt_task_free(lx_rt_task *t);
lx_rt_task *lx_rt_submit_ex(void (*fn)(void *, lx_rt_task *), void *env, int managed);
void lx_rt_deque_push(lx_rt_deque *q, lx_rt_task *t) {
    t->next = NULL;
    pthread_mutex_lock(&q->mtx);
    if (q->tail) q->tail->next = t; else q->head = t;
    q->tail = t;
    pthread_mutex_unlock(&q->mtx);
}
lx_rt_task *lx_rt_deque_pop(lx_rt_deque *q) {
    pthread_mutex_lock(&q->mtx);
    lx_rt_task *t = q->head;
    if (t) {
        q->head = t->next;
        if (!q->head) q->tail = NULL;
    }
    pthread_mutex_unlock(&q->mtx);
    return t;
}
lx_rt_task *lx_rt_steal(void) {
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
void lx_rt_inject(lx_rt_task *t) {
    t->next = NULL;
    pthread_mutex_lock(&lx_rt_inject_mtx);
    if (lx_rt_inject_tail) lx_rt_inject_tail->next = t; else lx_rt_inject_head = t;
    lx_rt_inject_tail = t;
    pthread_cond_broadcast(&lx_rt_idle_cv);
    pthread_mutex_unlock(&lx_rt_inject_mtx);
}
lx_rt_task *lx_rt_inject_pop(void) {
    pthread_mutex_lock(&lx_rt_inject_mtx);
    lx_rt_task *t = lx_rt_inject_head;
    if (t) {
        lx_rt_inject_head = t->next;
        if (!lx_rt_inject_head) lx_rt_inject_tail = NULL;
    }
    pthread_mutex_unlock(&lx_rt_inject_mtx);
    return t;
}
__thread int lx_rt_in_blocking_worker;
int lx_on_blocking_pool(void) { return lx_rt_in_blocking_worker; }
void lx_rt_run(lx_rt_task *t) {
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
void *lx_rt_worker_main(void *arg) {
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
lx_rt_task *lx_rt_bq_head, *lx_rt_bq_tail;
pthread_mutex_t lx_rt_bq_mtx = PTHREAD_MUTEX_INITIALIZER;
pthread_cond_t lx_rt_bq_cv = PTHREAD_COND_INITIALIZER;
int lx_rt_bstopping;
pthread_t *lx_rt_btids;
int lx_rt_bn;
int lx_rt_bstarted;
pthread_mutex_t lx_rt_bstart_mtx = PTHREAD_MUTEX_INITIALIZER;
void *lx_rt_blocking_main(void *arg) {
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
void lx_rt_blocking_kickoff(void) {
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
void lx_rt_submit_blocking(void (*fn)(void *, lx_rt_task *), void *env, int managed) {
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
void lx_future_cancel(lx_future *f) {
    if (!f || f->cancelled) return;
    f->cancelled = 1;
    if (f->cancel) f->cancel(f->env);
}
void lx_waker_wake(void *w);
void lx_gc_root_add(void *p) {
    pthread_mutex_lock(&lx_gc_proots_mtx);
    if (lx_gc_proots_n == lx_gc_proots_cap) {
        lx_gc_proots_cap = lx_gc_proots_cap * 2 + 16;
        lx_gc_proots = (void **)realloc(lx_gc_proots, lx_gc_proots_cap * sizeof(void *));
    }
    lx_gc_proots[lx_gc_proots_n++] = p;
    pthread_mutex_unlock(&lx_gc_proots_mtx);
}
void lx_gc_root_remove(void *p) {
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
lx_closure lx_ffi_keep_cb_slots[LX_FFI_KEEP_CB_MAX];
void *lx_ffi_keep_cb_adapters[LX_FFI_KEEP_CB_MAX];
int lx_ffi_keep_cb_used[LX_FFI_KEEP_CB_MAX];
pthread_mutex_t lx_ffi_keep_cb_mtx = PTHREAD_MUTEX_INITIALIZER;
int64_t lx_ffi_keep_cb_reserve(lx_closure c) {
    int found = -1;
    pthread_mutex_lock(&lx_ffi_keep_cb_mtx);
    for (int i = 0; i < LX_FFI_KEEP_CB_MAX; i += 1) {
        if (!lx_ffi_keep_cb_used[i]) {
            found = i;
            lx_ffi_keep_cb_used[i] = 1;
            lx_ffi_keep_cb_slots[i] = c;
            lx_ffi_keep_cb_adapters[i] = NULL;
            break;
        }
    }
    pthread_mutex_unlock(&lx_ffi_keep_cb_mtx);
    if (found < 0) {
        fprintf(stderr, "panic: FFI 回调保活池已满（最多 %d 个，请先释放不再使用的 ffi_cb_release 句柄）\n", LX_FFI_KEEP_CB_MAX);
        abort();
    }
    if (c.env) lx_gc_root_add(c.env);
    return (int64_t)(found + 1);
}
void lx_ffi_keep_cb_bind(int64_t id, void *adapter) {
    if (id <= 0 || id > LX_FFI_KEEP_CB_MAX) return;
    pthread_mutex_lock(&lx_ffi_keep_cb_mtx);
    lx_ffi_keep_cb_adapters[id - 1] = adapter;
    pthread_mutex_unlock(&lx_ffi_keep_cb_mtx);
}
void *lx_ffi_keep_cb_ptr(int64_t id) {
    if (id <= 0 || id > LX_FFI_KEEP_CB_MAX) return NULL;
    pthread_mutex_lock(&lx_ffi_keep_cb_mtx);
    void *a = lx_ffi_keep_cb_adapters[id - 1];
    pthread_mutex_unlock(&lx_ffi_keep_cb_mtx);
    return a;
}
lx_closure lx_ffi_keep_cb_load(int64_t id) {
    lx_closure c = {0};
    if (id <= 0 || id > LX_FFI_KEEP_CB_MAX) return c;
    pthread_mutex_lock(&lx_ffi_keep_cb_mtx);
    if (lx_ffi_keep_cb_used[id - 1]) c = lx_ffi_keep_cb_slots[id - 1];
    pthread_mutex_unlock(&lx_ffi_keep_cb_mtx);
    return c;
}
void lx_ffi_keep_cb_release(int64_t id) {
    lx_closure c = {0};
    if (id <= 0 || id > LX_FFI_KEEP_CB_MAX) return;
    pthread_mutex_lock(&lx_ffi_keep_cb_mtx);
    if (lx_ffi_keep_cb_used[id - 1]) {
        lx_ffi_keep_cb_used[id - 1] = 0;
        c = lx_ffi_keep_cb_slots[id - 1];
        lx_ffi_keep_cb_slots[id - 1] = (lx_closure){0};
        lx_ffi_keep_cb_adapters[id - 1] = NULL;
    }
    pthread_mutex_unlock(&lx_ffi_keep_cb_mtx);
    if (c.env) lx_gc_root_remove(c.env);
}
unsigned char lx_ffi_keep_cb_tokens[LX_FFI_KEEP_CB_MAX];
void *lx_ffi_keep_cb_userdata(int64_t id) {
    if (id <= 0 || id > LX_FFI_KEEP_CB_MAX) return NULL;
    pthread_mutex_lock(&lx_ffi_keep_cb_mtx);
    void *tok = lx_ffi_keep_cb_used[id - 1] ? (void *)&lx_ffi_keep_cb_tokens[id - 1] : NULL;
    pthread_mutex_unlock(&lx_ffi_keep_cb_mtx);
    return tok;
}
void lx_panic_note(lx_cleanup_report *r) {
    if (!r->has_panic) {
        r->has_panic = 1;
        r->panic_msg = lx_panic_msg;
    }
}
void *lx_thread_ret(lx_thread_handle *h) {
    return (void *)((char *)h + sizeof(lx_thread_handle));
}
lx_thread_handle *lx_thread_spawn(lx_closure *task, size_t ret_size, void *(*body)(void *)) {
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
        lx_panic_raise_at(h->panic_msg, h->panic_file, h->panic_line);
    }
    return lx_thread_ret(h);
}
void lx_thread_ensure_join(lx_thread_handle *h) {
    if (h && h->started && !h->joined) lx_thread_wait(h);
}
__thread lx_task_handle *lx_task_cur;
__thread lx_task_group *lx_task_group_cur;
void *lx_task_ret(lx_task_handle *h) {
    return (void *)((char *)h + sizeof(lx_task_handle));
}
void lx_task_resubmit(lx_task_handle *h) {
    if (h->blocking) (void)lx_rt_submit_blocking((void (*)(void *, lx_rt_task *))h->body_fn, h, 1);
    else (void)lx_rt_submit_ex((void (*)(void *, lx_rt_task *))h->body_fn, h, 1);
}
lx_task_group *lx_task_group_new(void) {
    lx_task_group *g = (lx_task_group *)calloc(1, sizeof(lx_task_group));
    if (!g) { fprintf(stderr, "panic: out of memory\n"); exit(1); }
    pthread_mutex_init(&g->mtx, NULL);
    pthread_cond_init(&g->cv, NULL);
    g->refs = 1;
    return g;
}
void lx_task_group_free(lx_task_group *g) {
    pthread_mutex_destroy(&g->mtx);
    pthread_cond_destroy(&g->cv);
    free(g);
}
void lx_task_group_enter(lx_task_group *g) {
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
void lx_task_group_suspend(lx_task_group *g) {
    if (lx_task_group_cur == g) lx_task_group_cur = g->parent;
}
void lx_task_group_resume(lx_task_group *g) { lx_task_group_cur = g; }
int lx_task_group_chain_cancelled(lx_task_group *g) {
    while (g) {
        pthread_mutex_lock(&g->mtx);
        int c = g->cancelled;
        pthread_mutex_unlock(&g->mtx);
        if (c) return 1;
        g = g->parent;
    }
    return 0;
}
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
void lx_task_handle_free(lx_task_handle *h);
void lx_task_finalize_handle(lx_task_handle *h);
void lx_task_group_abort(lx_task_group *g) {
    lx_task_group_cancel(g);
    lx_task_group_end(g);
}
lx_task_handle *lx_task_spawn(lx_closure *task, size_t ret_size,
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
lx_task_handle *lx_task_spawn_blocking(lx_closure *task, size_t ret_size,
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
void lx_waker_wake(void *w) {
    lx_task_handle *h = (lx_task_handle *)w;
    if (!h) return;
    pthread_mutex_lock(&h->mtx);
    if (h->main_waker) {
        /* `async fn main` 的同步主线程：不投递队列，只置位并叫醒等待它的
           condvar（计时器线程/子任务完成路径都可从任意线程调用）。 */
        h->wake_pending = 1;
        pthread_cond_broadcast(&h->cv);
        pthread_mutex_unlock(&h->mtx);
        return;
    }
    if (!h->body_fn) {
        pthread_mutex_unlock(&h->mtx);
        return;
    }
    h->wake_pending = 1;
    if (h->suspended && !h->queued) {
        h->suspended = 0;
        h->queued = 1;
        h->wake_pending = 0;
        lx_task_resubmit(h);
    }
    pthread_mutex_unlock(&h->mtx);
}
int lx_task_await_poll(lx_task_handle *h, void *w) {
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
void lx_task_await_cancel(lx_task_handle *h, void *w) {
    lx_hwait **pp;
    if (!h || !w) return;
    pthread_mutex_lock(&h->mtx);
    pp = &h->waiters;
    while (*pp) {
        lx_hwait *n = *pp;
        if (n->waker == w) {
            *pp = n->next;
            pthread_mutex_unlock(&h->mtx);
            free(n);
            return;
        }
        pp = &n->next;
    }
    pthread_mutex_unlock(&h->mtx);
}
void lx_task_finish(lx_task_handle *h) {
    lx_hwait *w;
    int fin;
    pthread_mutex_lock(&h->mtx);
    h->done = 1;
    pthread_cond_broadcast(&h->cv);
    w = h->waiters;
    h->waiters = (lx_hwait *)0;
    fin = (h->detached && h->owner_released && h->watch_refs == 0);
    pthread_mutex_unlock(&h->mtx);
    while (w) {
        lx_hwait *nx = w->next;
        lx_waker_wake(w->waker);
        free(w);
        w = nx;
    }
    if (fin) lx_task_finalize_handle(h);
}
void *lx_task_await_done(lx_task_handle *h) {
    pthread_mutex_lock(&h->mtx);
    h->joined = 1;
    pthread_mutex_unlock(&h->mtx);
    if (h->has_panic) {
        lx_panicking = 0;
        lx_panic_raise_at(h->panic_msg, h->panic_file, h->panic_line);
    }
    return lx_task_ret(h);
}
int lx_yieldnow_poll(void *envv, void *ret, void *w) {
    int *st = (int *)envv;
    (void)ret;
    if (*st == 0) {
        *st = 1;
        lx_waker_wake(w);
        return 1;
    }
    return 0;
}
bool lx_env_get(lx_str name, lx_str *out) {
    size_t _kn = (size_t)name.len;
    char *_k = (char *)malloc(_kn + 1);
    if (_k == NULL) return false;
    memcpy(_k, name.data, _kn);
    _k[_kn] = '\0';
    const char *_v = getenv(_k);
    free(_k);
    if (_v == NULL) return false;
    int64_t _n = (int64_t)strlen(_v);
    char *_b = (char *)lx_gc_new_raw((size_t)_n + 1);
    memcpy(_b, _v, (size_t)_n);
    _b[_n] = '\0';
    out->data = _b;
    out->len = _n;
    return true;
}
bool lx_env_set(lx_str name, lx_str val) {
    size_t _kn = (size_t)name.len;
    size_t _vn = (size_t)val.len;
    char *_k = (char *)malloc(_kn + 1);
    char *_v = (char *)malloc(_vn + 1);
    if (_k == NULL || _v == NULL) {
        free(_k);
        free(_v);
        return false;
    }
    memcpy(_k, name.data, _kn);
    _k[_kn] = '\0';
    memcpy(_v, val.data, _vn);
    _v[_vn] = '\0';
#ifdef _WIN32
    bool _ok = _putenv_s(_k, _v) == 0;
#else
    bool _ok = setenv(_k, _v, 1) == 0;
#endif
    free(_k);
    free(_v);
    return _ok;
}
int64_t lx_now_ms(void) {
#ifdef _WIN32
    return (int64_t)GetTickCount64();
#else
    struct timespec _ts;
    clock_gettime(CLOCK_MONOTONIC, &_ts);
    return (int64_t)_ts.tv_sec * INT64_C(1000) + (int64_t)(_ts.tv_nsec / 1000000);
#endif
}
int64_t lx_now_ns(void) {
#ifdef _WIN32
    static int64_t lx_qpc_freq = 0;
    LARGE_INTEGER _c;
    if (lx_qpc_freq == 0) {
        LARGE_INTEGER _f;
        QueryPerformanceFrequency(&_f);
        lx_qpc_freq = (int64_t)_f.QuadPart;
        if (lx_qpc_freq <= 0) lx_qpc_freq = 1;
    }
    QueryPerformanceCounter(&_c);
    {
        int64_t _ticks = (int64_t)_c.QuadPart;
        int64_t _sec = _ticks / lx_qpc_freq;
        int64_t _rem = _ticks % lx_qpc_freq;
        return _sec * INT64_C(1000000000) + (_rem * INT64_C(1000000000)) / lx_qpc_freq;
    }
#else
    struct timespec _ts;
    clock_gettime(CLOCK_MONOTONIC, &_ts);
    return (int64_t)_ts.tv_sec * INT64_C(1000000000) + (int64_t)_ts.tv_nsec;
#endif
}
int64_t lx_deadline_in(int64_t ms) {
    return lx_now_ms() + (ms > 0 ? ms : 0);
}
void lx_bundle_autodetect_package_root(void) {
    const char *_cur = getenv("LX_PACKAGE_ROOT");
    if (_cur != NULL && _cur[0] != '\0') return;
    char _exe[4096];
    char _root[4096];
#if defined(__APPLE__)
    uint32_t _sz = (uint32_t)sizeof(_exe);
    if (_NSGetExecutablePath(_exe, &_sz) != 0) return;
    char _real[4096];
    if (realpath(_exe, _real) == NULL) return;
    char *_slash = strrchr(_real, '/');
    if (_slash == NULL) return;
    *_slash = '\0';
    _slash = strrchr(_real, '/');
    if (_slash == NULL) return;
    *_slash = '\0';
    if (snprintf(_root, sizeof(_root), "%s/Resources", _real) >= (int)sizeof(_root)) return;
    struct stat _st;
    if (stat(_root, &_st) != 0 || !S_ISDIR(_st.st_mode)) return;
    setenv("LX_PACKAGE_ROOT", _root, 1);
#elif defined(_WIN32)
    WCHAR _wexe[4096];
    DWORD _wn = GetModuleFileNameW(NULL, _wexe, (DWORD)(sizeof(_wexe) / sizeof(_wexe[0])));
    if (_wn == 0 || _wn >= (DWORD)(sizeof(_wexe) / sizeof(_wexe[0]))) return;
    if (WideCharToMultiByte(CP_UTF8, 0, _wexe, -1, _exe, (int)sizeof(_exe), NULL, NULL) <= 0) return;
    char *_slash = strrchr(_exe, '\\');
    if (_slash == NULL) _slash = strrchr(_exe, '/');
    if (_slash == NULL) return;
    *_slash = '\0';
    if (snprintf(_root, sizeof(_root), "%s\\resources", _exe) >= (int)sizeof(_root)) return;
    DWORD _attr = GetFileAttributesA(_root);
    if (_attr == INVALID_FILE_ATTRIBUTES || !(_attr & FILE_ATTRIBUTE_DIRECTORY)) return;
    _putenv_s("LX_PACKAGE_ROOT", _root);
#elif defined(__linux__)
    ssize_t _n = readlink("/proc/self/exe", _exe, sizeof(_exe) - 1);
    if (_n <= 0) return;
    _exe[_n] = '\0';
    char *_slash = strrchr(_exe, '/');
    if (_slash == NULL) return;
    char *_base = _slash + 1;
    *_slash = '\0';
    _slash = strrchr(_exe, '/');
    if (_slash == NULL) return;
    *_slash = '\0';
    if (snprintf(_root, sizeof(_root), "%s/share/%s", _exe, _base) >= (int)sizeof(_root)) return;
    struct stat _st;
    if (stat(_root, &_st) != 0 || !S_ISDIR(_st.st_mode)) return;
    setenv("LX_PACKAGE_ROOT", _root, 1);
#else
    (void)_exe;
    (void)_root;
#endif
}
void lx_runtime_init(void) {
    lx_bundle_autodetect_package_root();
#ifndef _WIN32
    signal(SIGPIPE, SIG_IGN);
#endif
}
int lx_argc;
char **lx_argv;
void lx_args_capture(int argc, char **argv) {
#ifdef _WIN32
    (void)argc;
    (void)argv;
    lx_argc = 0;
    lx_argv = (char **)0;
    int _wargc = 0;
    LPWSTR *_wargv = CommandLineToArgvW(GetCommandLineW(), &_wargc);
    if (!_wargv || _wargc <= 0) {
        if (_wargv) LocalFree(_wargv);
        return;
    }
    int _n = _wargc - 1;
    if (_n <= 0) {
        LocalFree(_wargv);
        return;
    }
    char **_out = (char **)malloc((size_t)_n * sizeof(char *));
    if (!_out) {
        LocalFree(_wargv);
        return;
    }
    for (int _i = 0; _i < _n; _i += 1) {
        const WCHAR *_ws = _wargv[_i + 1];
        int _need = WideCharToMultiByte(CP_UTF8, 0, _ws, -1, NULL, 0, NULL, NULL);
        if (_need <= 0) {
            _out[_i] = (char *)malloc(1);
            if (_out[_i]) _out[_i][0] = '\0';
            continue;
        }
        char *_s = (char *)malloc((size_t)_need);
        if (!_s) {
            _out[_i] = (char *)malloc(1);
            if (_out[_i]) _out[_i][0] = '\0';
            continue;
        }
        WideCharToMultiByte(CP_UTF8, 0, _ws, -1, _s, _need, NULL, NULL);
        _out[_i] = _s;
    }
    LocalFree(_wargv);
    lx_argc = _n;
    lx_argv = _out;
#else
    /* argc 至少是 1（argv[0] 是程序名，可空串）；0 说明调用方自己传了个假的 */
    lx_argc = argc > 0 ? argc - 1 : 0;
    lx_argv = argc > 0 ? argv + 1 : (char **)0;
#endif
}
int64_t lx_arg_len(void) {
    return (int64_t)lx_argc;
}
lx_str lx_arg_at(int64_t i) {
    lx_str _s;
    if (i < 0 || i >= (int64_t)lx_argc) {
        _s.data = "";
        _s.len = 0;
        return _s;
    }
    _s.data = (const char *)lx_argv[i];
    _s.len = (int64_t)strlen(_s.data);
    return _s;
}
int64_t lx_wall_ms(void) {
#ifdef _WIN32
    FILETIME _ft;
    ULARGE_INTEGER _u;
    GetSystemTimeAsFileTime(&_ft);
    _u.LowPart = _ft.dwLowDateTime;
    _u.HighPart = _ft.dwHighDateTime;
    /* FILETIME 是 1601-01-01 起的 100ns；减掉到 1970 的偏移再降到毫秒 */
    return (int64_t)((_u.QuadPart - UINT64_C(116444736000000000)) / UINT64_C(10000));
#else
    struct timespec _ts;
    clock_gettime(CLOCK_REALTIME, &_ts);
    return (int64_t)_ts.tv_sec * INT64_C(1000) + (int64_t)(_ts.tv_nsec / 1000000);
#endif
}
int64_t lx_wall_sec(void) {
    return (int64_t)time((time_t *)0);
}
lx_str lx_utc_iso(int64_t sec) {
    /* 四位年域外直接 panic：夹到 9999 会输出一个看似合法、其实错的日期，
       比报错更难查。边界就是 0000-01-01T00:00:00Z 与 9999-12-31T23:59:59Z。 */
    if (sec < -INT64_C(62167219200) || sec > INT64_C(253402300799)) {
        lx_panic_raise((lx_str){ "utc_iso: 超出 0000-9999 年范围",
                                 (int64_t)(sizeof("utc_iso: 超出 0000-9999 年范围") - 1) });
    }
    int64_t _days = sec / INT64_C(86400);
    int64_t _rem = sec % INT64_C(86400);
    if (_rem < 0) {
        _rem += INT64_C(86400);
        _days -= 1;
    }
    int64_t _z = _days + INT64_C(719468);
    int64_t _era = (_z >= 0 ? _z : _z - INT64_C(146096)) / INT64_C(146097);
    int64_t _doe = _z - _era * INT64_C(146097); /* [0, 146096] */
    int64_t _yoe = (_doe - _doe / INT64_C(1460) + _doe / INT64_C(36524)
                    - _doe / INT64_C(146096)) / INT64_C(365); /* [0, 399] */
    int64_t _y = _yoe + _era * INT64_C(400);
    int64_t _doy = _doe - (INT64_C(365) * _yoe + _yoe / INT64_C(4) - _yoe / INT64_C(100));
    int64_t _mp = (INT64_C(5) * _doy + INT64_C(2)) / INT64_C(153); /* [0, 11] */
    int64_t _d = _doy - (INT64_C(153) * _mp + INT64_C(2)) / INT64_C(5) + 1;
    int64_t _m = _mp + (_mp < 10 ? 3 : -9); /* [1, 12] */
    if (_m <= 2) _y += 1;
    int64_t _h = _rem / INT64_C(3600);
    int64_t _mi = (_rem % INT64_C(3600)) / INT64_C(60);
    int64_t _s = _rem % INT64_C(60);
    char *_b = (char *)lx_gc_new_raw(21);
    _b[0] = (char)('0' + (int)((_y / INT64_C(1000)) % 10));
    _b[1] = (char)('0' + (int)((_y / INT64_C(100)) % 10));
    _b[2] = (char)('0' + (int)((_y / INT64_C(10)) % 10));
    _b[3] = (char)('0' + (int)(_y % 10));
    _b[4] = '-';
    _b[5] = (char)('0' + (int)(_m / 10));
    _b[6] = (char)('0' + (int)(_m % 10));
    _b[7] = '-';
    _b[8] = (char)('0' + (int)(_d / 10));
    _b[9] = (char)('0' + (int)(_d % 10));
    _b[10] = 'T';
    _b[11] = (char)('0' + (int)(_h / 10));
    _b[12] = (char)('0' + (int)(_h % 10));
    _b[13] = ':';
    _b[14] = (char)('0' + (int)(_mi / 10));
    _b[15] = (char)('0' + (int)(_mi % 10));
    _b[16] = ':';
    _b[17] = (char)('0' + (int)(_s / 10));
    _b[18] = (char)('0' + (int)(_s % 10));
    _b[19] = 'Z';
    _b[20] = '\0';
    lx_str _out;
    _out.data = _b;
    _out.len = 20;
    return _out;
}
__thread uint64_t lx_rand_state;
uint64_t lx_rand_next(void) {
    uint64_t _x = lx_rand_state;
    if (_x == 0) {
        _x = (uint64_t)lx_now_ms() ^ (uint64_t)(uintptr_t)&_x ^ UINT64_C(0x9E3779B97F4A7C15);
        if (_x == 0) _x = UINT64_C(0x9E3779B97F4A7C15);
        lx_rand_state = _x;
    }
    _x ^= _x >> 12;
    _x ^= _x << 25;
    _x ^= _x >> 27;
    lx_rand_state = _x;
    return _x * UINT64_C(2685821657736338717);
}
int64_t lx_random(void) {
    return (int64_t)(lx_rand_next() >> 1);
}
int64_t lx_rand_range(int64_t lo, int64_t hi) {
    uint64_t _span = (uint64_t)hi - (uint64_t)lo;
    uint64_t _tail = (UINT64_C(0) - _span) % _span;
    uint64_t _r = lx_rand_next();
    while (_r < _tail) _r = lx_rand_next();
    return (int64_t)((uint64_t)lo + _r % _span);
}
void lx_rand_seed(int64_t n) {
    uint64_t _s = (uint64_t)n;
    lx_rand_state = (_s == 0 ? UINT64_C(0x9E3779B97F4A7C15) : _s);
}
void lx_sleep_blocking(int64_t left_ms) {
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
void lx_task_handle_free(lx_task_handle *h) {
    /* ② 不释放 panic_msg.data（借用的 `lx_panic_msg`，归 GC 根管） */
    pthread_mutex_destroy(&h->mtx);
    pthread_cond_destroy(&h->cv);
    free(h);
}
lx_task_handle *lx_main_waker_new(void) {
    lx_task_handle *h = (lx_task_handle *)calloc(1, sizeof(lx_task_handle));
    if (!h) { fprintf(stderr, "panic: out of memory\n"); exit(1); }
    pthread_mutex_init(&h->mtx, NULL);
    pthread_cond_init(&h->cv, NULL);
    h->main_waker = 1;
    return h;
}
void lx_main_waker_wait(lx_task_handle *h) {
    /* 等待期间按安全阻塞登记，允许别的线程触发 GC 回收主线程堆外无根垃圾；
       主状态机 env 已由 lx_gc_keep 长期保活。 */
    lx_gc_mark_waiter();
    pthread_mutex_lock(&h->mtx);
    while (!h->wake_pending) pthread_cond_wait(&h->cv, &h->mtx);
    h->wake_pending = 0;
    pthread_mutex_unlock(&h->mtx);
    lx_gc_unmark_waiter();
}
void lx_main_waker_release(lx_task_handle *h) {
    if (!h) return;
    pthread_mutex_lock(&h->mtx);
    h->released = 1;
    int can_free = (h->timer_refs == 0);
    pthread_mutex_unlock(&h->mtx);
    if (can_free) lx_task_handle_free(h);
}
void lx_task_handle_timer_ref(void *w) {
    lx_task_handle *h = (lx_task_handle *)w;
    pthread_mutex_lock(&h->mtx);
    h->timer_refs += 1;
    pthread_mutex_unlock(&h->mtx);
}
void lx_task_handle_timer_unref(void *w) {
    lx_task_handle *h = (lx_task_handle *)w;
    pthread_mutex_lock(&h->mtx);
    h->timer_refs -= 1;
    int last = (h->timer_refs == 0 && h->released);
    pthread_mutex_unlock(&h->mtx);
    if (last) lx_task_handle_free(h);
}
lx_timer_ent **lx_tim_heap;
int64_t lx_tim_len, lx_tim_cap;
pthread_mutex_t lx_tim_mtx = PTHREAD_MUTEX_INITIALIZER;
pthread_cond_t lx_tim_cv = PTHREAD_COND_INITIALIZER;
pthread_t lx_tim_thread;
int lx_tim_started;
uint64_t lx_tim_next_id = 1;
int lx_tim_less(const lx_timer_ent *a, const lx_timer_ent *b) {
    if (a->deadline != b->deadline) return a->deadline < b->deadline;
    return a->id < b->id;
}
void lx_tim_sift_up(int64_t i) {
    while (i > 0) {
        int64_t up = (i - 1) / 2;
        if (!lx_tim_less(lx_tim_heap[i], lx_tim_heap[up])) break;
        lx_timer_ent *t = lx_tim_heap[i];
        lx_tim_heap[i] = lx_tim_heap[up];
        lx_tim_heap[up] = t;
        i = up;
    }
}
void lx_tim_sift_down(int64_t i) {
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
void lx_tim_push(lx_timer_ent *e) {
    if (lx_tim_len == lx_tim_cap) {
        int64_t cap = lx_tim_cap ? lx_tim_cap * 2 : 8;
        lx_timer_ent **p = (lx_timer_ent **)realloc(lx_tim_heap, (size_t)cap * sizeof(*p));
        if (!p) { fprintf(stderr, "panic: out of memory\n"); exit(1); }
        lx_tim_heap = p;
        lx_tim_cap = cap;
    }
    lx_tim_heap[lx_tim_len] = e;
    lx_tim_len += 1;
    lx_tim_sift_up(lx_tim_len - 1);
}
void lx_tim_remove_at(int64_t i) {
    lx_tim_len -= 1;
    if (i != lx_tim_len) {
        lx_tim_heap[i] = lx_tim_heap[lx_tim_len];
        lx_tim_sift_down(i);
        lx_tim_sift_up(i);
    }
}
lx_timer_ent *lx_tim_pop(void) {
    if (lx_tim_len == 0) return (lx_timer_ent *)0;
    lx_timer_ent *e = lx_tim_heap[0];
    lx_tim_remove_at(0);
    return e;
}
void *lx_tim_main(void *arg) {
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
int64_t lx_timer_register(int64_t deadline, void *waker) {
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
void lx_timer_cancel(int64_t tok) __attribute__((unused));
void lx_timer_cancel(int64_t tok) {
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
int64_t lx_timer_pending(void) __attribute__((unused));
int64_t lx_timer_pending(void) {
    pthread_mutex_lock(&lx_tim_mtx);
    int64_t n = lx_tim_len;
    pthread_mutex_unlock(&lx_tim_mtx);
    return n;
}
int lx_sleep_poll(void *envv, void *ret, void *w) {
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
void lx_sleep_cancel(void *envv) {
    lx_sleep_env *e = (lx_sleep_env *)envv;
    if (e->tok) { lx_timer_cancel(e->tok); e->tok = 0; }
    e->st = 2;
}
void lx_wt_cancel(void *envv) {
    lx_wt_env *e = (lx_wt_env *)envv;
    lx_future_cancel(e->inner);
    if (e->tok) { lx_timer_cancel(e->tok); e->tok = 0; }
}
void lx_race_cancel(void *envv) {
    lx_race_env *e = (lx_race_env *)envv;
    lx_future_cancel(e->a);
    lx_future_cancel(e->b);
}
void lx_task_group_task_done(lx_task_handle *h) {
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
        lx_panic_raise_at(h->panic_msg, h->panic_file, h->panic_line);
    }
    return lx_task_ret(h);
}
void lx_task_finalize_handle(lx_task_handle *h) {
    if (!h) return;
    pthread_mutex_lock(&h->mtx);
    if (h->finalized || !h->done || !h->owner_released || h->watch_refs > 0) {
        pthread_mutex_unlock(&h->mtx);
        return;
    }
    h->finalized = 1;
    int can_free = (h->timer_refs == 0);
    if (!can_free) h->released = 1;
    pthread_mutex_unlock(&h->mtx);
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
    if (can_free) lx_task_handle_free(h);
    if (dead) lx_task_group_free(g);
}
void lx_task_handle_release(lx_task_handle *h) {
    if (!h) return;
    pthread_mutex_lock(&h->mtx);
    int detached = h->detached;
    int done = h->done;
    if (detached) {
        h->owner_released = 1;
        pthread_mutex_unlock(&h->mtx);
        if (done) lx_task_finalize_handle(h);
        return;
    }
    pthread_mutex_unlock(&h->mtx);
    if (!done) (void)lx_task_wait(h);
    pthread_mutex_lock(&h->mtx);
    h->owner_released = 1;
    pthread_mutex_unlock(&h->mtx);
    lx_task_finalize_handle(h);
}
void *lx_task_try_take(lx_task_handle *h) {
    if (!h) return (void *)0;
    pthread_mutex_lock(&h->mtx);
    int ok = h->done && !h->has_panic && !h->cancelled;
    if (ok) h->joined = 1;
    void *p = ok ? lx_task_ret(h) : (void *)0;
    pthread_mutex_unlock(&h->mtx);
    return p;
}
int lx_task_is_finished(lx_task_handle *h) {
    if (!h) return 1;
    pthread_mutex_lock(&h->mtx);
    int d = h->done;
    pthread_mutex_unlock(&h->mtx);
    return d;
}
int lx_task_has_failed(lx_task_handle *h) {
    if (!h) return 0;
    pthread_mutex_lock(&h->mtx);
    int f = h->has_panic;
    pthread_mutex_unlock(&h->mtx);
    return f;
}
int lx_task_was_cancelled(lx_task_handle *h) {
    if (!h) return 0;
    pthread_mutex_lock(&h->mtx);
    int c = h->cancelled || h->cleanup.cancelled;
    pthread_mutex_unlock(&h->mtx);
    return c;
}
lx_str lx_task_failure_message(lx_task_handle *h) {
    lx_str empty = { "", 0 };
    if (!h) return empty;
    pthread_mutex_lock(&h->mtx);
    lx_str msg = h->has_panic ? h->panic_msg : empty;
    pthread_mutex_unlock(&h->mtx);
    return msg;
}
void lx_task_detach(lx_task_handle *h) {
    if (!h) return;
    pthread_mutex_lock(&h->mtx);
    h->detached = 1;
    h->joined = 1;
    pthread_mutex_unlock(&h->mtx);
}
void lx_task_retain_watch(lx_task_handle *h) {
    if (!h) return;
    pthread_mutex_lock(&h->mtx);
    h->watch_refs += 1;
    pthread_mutex_unlock(&h->mtx);
}
void lx_task_release_watch(lx_task_handle *h) {
    if (!h) return;
    pthread_mutex_lock(&h->mtx);
    if (h->watch_refs > 0) h->watch_refs -= 1;
    pthread_mutex_unlock(&h->mtx);
    lx_task_finalize_handle(h);
}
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
lx_fdw_ent *lx_fdw_head;
pthread_mutex_t lx_fdw_mtx = PTHREAD_MUTEX_INITIALIZER;
pthread_t lx_fdw_thread;
int lx_fdw_started;
int lx_fdw_wake_ok;
int64_t lx_fdw_next_id = 1;
int64_t lx_fdw_wake_r = -1;
int64_t lx_fdw_wake_w = -1;
int lx_fdw_wake_init(void) {
#ifdef _WIN32
    if (lx_net_wsa() != 0) return 0;
    SOCKET a = socket(AF_INET, SOCK_DGRAM, 0);
    SOCKET b = socket(AF_INET, SOCK_DGRAM, 0);
    if (a == INVALID_SOCKET || b == INVALID_SOCKET) {
        if (a != INVALID_SOCKET) closesocket(a);
        if (b != INVALID_SOCKET) closesocket(b);
        return 0;
    }
    struct sockaddr_in sa;
    struct sockaddr_in sb;
    memset(&sa, 0, sizeof sa);
    memset(&sb, 0, sizeof sb);
    sa.sin_family = AF_INET;
    sa.sin_addr.s_addr = htonl(INADDR_LOOPBACK);
    sa.sin_port = 0;
    sb.sin_family = AF_INET;
    sb.sin_addr.s_addr = htonl(INADDR_LOOPBACK);
    sb.sin_port = 0;
    if (bind(a, (struct sockaddr *)&sa, (int)sizeof sa) != 0) { closesocket(a); closesocket(b); return 0; }
    if (bind(b, (struct sockaddr *)&sb, (int)sizeof sb) != 0) { closesocket(a); closesocket(b); return 0; }
    int sl = (int)sizeof sa;
    if (getsockname(a, (struct sockaddr *)&sa, &sl) != 0) { closesocket(a); closesocket(b); return 0; }
    sl = (int)sizeof sb;
    if (getsockname(b, (struct sockaddr *)&sb, &sl) != 0) { closesocket(a); closesocket(b); return 0; }
    if (connect(b, (struct sockaddr *)&sa, (int)sizeof sa) != 0) { closesocket(a); closesocket(b); return 0; }
    if (connect(a, (struct sockaddr *)&sb, (int)sizeof sb) != 0) { closesocket(a); closesocket(b); return 0; }
    u_long nb = 1;
    if (ioctlsocket(a, FIONBIO, &nb) != 0 || ioctlsocket(b, FIONBIO, &nb) != 0) { closesocket(a); closesocket(b); return 0; }
    lx_fdw_wake_r = (int64_t)(uintptr_t)a;
    lx_fdw_wake_w = (int64_t)(uintptr_t)b;
    return 1;
#else
    int p[2];
    if (pipe(p) != 0) return 0;
    int rfl = fcntl(p[0], F_GETFL, 0);
    int wfl = fcntl(p[1], F_GETFL, 0);
    if (rfl < 0 || wfl < 0 || fcntl(p[0], F_SETFL, rfl | O_NONBLOCK) < 0 || fcntl(p[1], F_SETFL, wfl | O_NONBLOCK) < 0) {
        close(p[0]);
        close(p[1]);
        return 0;
    }
    lx_fdw_wake_r = (int64_t)p[0];
    lx_fdw_wake_w = (int64_t)p[1];
    return 1;
#endif
}
void lx_fdw_wake_notify(void) {
#ifdef _WIN32
    if (!lx_fdw_wake_ok || lx_fdw_wake_w < 0) return;
    char one = 1;
    SOCKET s = (SOCKET)(uintptr_t)lx_fdw_wake_w;
    (void)send(s, &one, 1, 0);
#else
    if (!lx_fdw_wake_ok || lx_fdw_wake_w < 0) return;
    char one = 1;
    ssize_t r = write((int)lx_fdw_wake_w, &one, 1);
    (void)r;
#endif
}
void lx_fdw_wake_drain(void) {
#ifdef _WIN32
    if (!lx_fdw_wake_ok || lx_fdw_wake_r < 0) return;
    char buf[64];
    SOCKET s = (SOCKET)(uintptr_t)lx_fdw_wake_r;
    while (recv(s, buf, (int)sizeof buf, 0) > 0) {}
#else
    if (!lx_fdw_wake_ok || lx_fdw_wake_r < 0) return;
    char buf[64];
    while (read((int)lx_fdw_wake_r, buf, sizeof buf) > 0) {}
#endif
}
void *lx_fdw_main(void *arg) {
    (void)arg;
    for (;;) {
        pthread_mutex_lock(&lx_fdw_mtx);
        int n = 0;
        for (lx_fdw_ent *e = lx_fdw_head; e; e = e->next) if (!e->ready) n += 1;
        if (n == 0 && !lx_fdw_wake_ok) {
            pthread_mutex_unlock(&lx_fdw_mtx);
            lx_sleep_blocking(10);
            continue;
        }
        int total = n + (lx_fdw_wake_ok ? 1 : 0);
        int32_t *ids = NULL;
        void **wakers = NULL;
        if (n > 0) {
            ids = (int32_t *)malloc((size_t)n * sizeof(int32_t));
            wakers = (void **)malloc((size_t)n * sizeof(void *));
        }
#ifdef _WIN32
        WSAPOLLFD *pfds = (WSAPOLLFD *)calloc((size_t)total, sizeof(WSAPOLLFD));
#else
        struct pollfd *pfds = (struct pollfd *)calloc((size_t)total, sizeof(struct pollfd));
#endif
        int alloc_bad = (n > 0 && (!ids || !wakers)) || !pfds;
        if (alloc_bad) {
            free(ids);
            free(wakers);
            free(pfds);
            pthread_mutex_unlock(&lx_fdw_mtx);
            lx_sleep_blocking(1);
            continue;
        }
        int off = 0;
        if (lx_fdw_wake_ok) {
#ifdef _WIN32
            pfds[0].fd = (SOCKET)(uintptr_t)lx_fdw_wake_r;
#else
            pfds[0].fd = (int)lx_fdw_wake_r;
#endif
            pfds[0].events = LX_FDW_IN;
            pfds[0].revents = 0;
            off = 1;
        }
        int k = 0;
        for (lx_fdw_ent *e = lx_fdw_head; e && k < n; e = e->next) {
            if (e->ready) continue;
            ids[k] = (int32_t)e->id;
#ifdef _WIN32
            pfds[off + k].fd = (SOCKET)(uintptr_t)e->fd;
#else
            pfds[off + k].fd = (int)e->fd;
#endif
            pfds[off + k].events = (short)(((e->events & 1) ? LX_FDW_IN : 0) | ((e->events & 2) ? LX_FDW_OUT : 0));
            pfds[off + k].revents = 0;
            k += 1;
        }
        pthread_mutex_unlock(&lx_fdw_mtx);
        int timeout = lx_fdw_wake_ok ? -1 : 10;
#ifdef _WIN32
        int rc = WSAPoll(pfds, (ULONG)total, timeout);
#else
        int rc = poll(pfds, (nfds_t)total, timeout);
#endif
        if (rc > 0) {
            if (lx_fdw_wake_ok && pfds[0].revents) lx_fdw_wake_drain();
            int wc = 0;
            pthread_mutex_lock(&lx_fdw_mtx);
            for (int i = 0; i < k; i++) {
                short rev = pfds[off + i].revents;
                if (!rev) continue;
                int64_t id = (int64_t)ids[i];
                lx_fdw_ent *e = lx_fdw_head;
                while (e && e->id != id) e = e->next;
                if (!e || e->ready) continue;
                e->ready = 1;
                if (e->waker) {
                    wakers[wc++] = e->waker;
                    e->waker = NULL;
                }
            }
            pthread_mutex_unlock(&lx_fdw_mtx);
            for (int i = 0; i < wc; i++) {
                lx_waker_wake(wakers[i]);
                lx_task_handle_timer_unref(wakers[i]);
            }
        }
        free(pfds);
        free(ids);
        free(wakers);
    }
    return NULL;
}
int64_t lx_fdw_register(int64_t fd, int32_t events, void *waker) {
    lx_fdw_ent *e = (lx_fdw_ent *)calloc(1, sizeof(lx_fdw_ent));
    if (!e) { fprintf(stderr, "panic: out of memory\n"); exit(1); }
    e->fd = fd;
    e->events = events;
    e->waker = waker;
    if (waker) lx_task_handle_timer_ref(waker);
    pthread_mutex_lock(&lx_fdw_mtx);
    int64_t id = lx_fdw_next_id++;
    e->id = id;
    e->next = lx_fdw_head;
    lx_fdw_head = e;
    if (!lx_fdw_started) {
        lx_fdw_wake_ok = lx_fdw_wake_init();
        lx_fdw_started = 1;
        if (pthread_create(&lx_fdw_thread, (const pthread_attr_t *)0, lx_fdw_main, (void *)0) == 0) {
            pthread_detach(lx_fdw_thread);
        } else {
            lx_fdw_started = 0;
        }
    }
    int notify = lx_fdw_started && lx_fdw_wake_ok;
    pthread_mutex_unlock(&lx_fdw_mtx);
    if (notify) lx_fdw_wake_notify();
    return id;
}
void lx_fdw_cancel(int64_t id) {
    if (!id) return;
    lx_fdw_ent *hit = NULL;
    void *w = NULL;
    pthread_mutex_lock(&lx_fdw_mtx);
    lx_fdw_ent **pp = &lx_fdw_head;
    while (*pp && (*pp)->id != id) pp = &(*pp)->next;
    if (*pp) {
        hit = *pp;
        *pp = hit->next;
        w = hit->waker;
    }
    pthread_mutex_unlock(&lx_fdw_mtx);
    if (hit) {
        free(hit);
        if (lx_fdw_wake_ok) lx_fdw_wake_notify();
    }
    if (w) lx_task_handle_timer_unref(w);
}
int lx_fdw_consume(int64_t id) {
    if (!id) return 1;
    lx_fdw_ent *hit = NULL;
    void *w = NULL;
    pthread_mutex_lock(&lx_fdw_mtx);
    lx_fdw_ent **pp = &lx_fdw_head;
    while (*pp && (*pp)->id != id) pp = &(*pp)->next;
    if (*pp) {
        lx_fdw_ent *e = *pp;
        if (!e->ready) {
            pthread_mutex_unlock(&lx_fdw_mtx);
            return 0;
        }
        *pp = e->next;
        hit = e;
        w = e->waker;
    }
    pthread_mutex_unlock(&lx_fdw_mtx);
    if (hit) {
        free(hit);
        if (lx_fdw_wake_ok) lx_fdw_wake_notify();
    }
    if (w) lx_task_handle_timer_unref(w);
    return 1;
}
void lx_fdw_wake_fd(int64_t fd) {
    void *wakers[16];
    int wc = 0;
    pthread_mutex_lock(&lx_fdw_mtx);
    for (lx_fdw_ent *e = lx_fdw_head; e; e = e->next) {
        if (e->fd != fd || e->ready) continue;
        if (e->waker) {
            if (wc >= 16) continue;  /* 容量不足就留给 poller，保持 waker 与 ready 一致 */
            wakers[wc++] = e->waker;
            e->waker = NULL;
        }
        e->ready = 1;
    }
    pthread_mutex_unlock(&lx_fdw_mtx);
    for (int i = 0; i < wc; i++) {
        lx_waker_wake(wakers[i]);
        lx_task_handle_timer_unref(wakers[i]);
    }
}
void lx_fdw_block(int64_t fd, int32_t events) {
#ifdef _WIN32
    WSAPOLLFD pfd;
    pfd.fd = (SOCKET)(uintptr_t)fd;
    pfd.events = (short)(((events & 1) ? LX_FDW_IN : 0) | ((events & 2) ? LX_FDW_OUT : 0));
    pfd.revents = 0;
    for (;;) {
        lx_gc_wait_block_begin();
        int pr = WSAPoll(&pfd, (ULONG)1, -1);
        int pe = WSAGetLastError();
        lx_gc_wait_block_end();
        if (pr != SOCKET_ERROR) return;
        if (pe != WSAEINTR) return;
    }
#else
    struct pollfd pfd;
    pfd.fd = (int)fd;
    pfd.events = (short)(((events & 1) ? LX_FDW_IN : 0) | ((events & 2) ? LX_FDW_OUT : 0));
    pfd.revents = 0;
    for (;;) {
        lx_gc_wait_block_begin();
        int pr = poll(&pfd, (nfds_t)1, -1);
        int pe = errno;
        lx_gc_wait_block_end();
        if (pr >= 0) return;
        if (pe != EINTR) return;
    }
#endif
}
void lx_fdw_block_ms(int64_t fd, int32_t events, int32_t timeout_ms) {
#ifdef _WIN32
    WSAPOLLFD pfd;
    pfd.fd = (SOCKET)(uintptr_t)fd;
    pfd.events = (short)(((events & 1) ? LX_FDW_IN : 0) | ((events & 2) ? LX_FDW_OUT : 0));
    pfd.revents = 0;
    lx_gc_wait_block_begin();
    (void)WSAPoll(&pfd, (ULONG)1, timeout_ms);
    lx_gc_wait_block_end();
#else
    struct pollfd pfd;
    pfd.fd = (int)fd;
    pfd.events = (short)(((events & 1) ? LX_FDW_IN : 0) | ((events & 2) ? LX_FDW_OUT : 0));
    pfd.revents = 0;
    lx_gc_wait_block_begin();
    (void)poll(&pfd, (nfds_t)1, timeout_ms);
    lx_gc_wait_block_end();
#endif
}
pthread_mutex_t lx_dns_mtx = PTHREAD_MUTEX_INITIALIZER;
pthread_cond_t lx_dns_cv = PTHREAD_COND_INITIALIZER;
lx_dns_job *lx_dns_head;
lx_dns_job *lx_dns_tail;
int lx_dns_started;
int32_t lx_dns_threads = 4;
int32_t lx_dns_workers = 0;
char *lx_dns_cstr(lx_str host) {
    char *h = (char *)malloc((size_t)host.len + 1);
    if (!h) return NULL;
    if (host.len > 0) memcpy(h, host.data, (size_t)host.len);
    h[host.len] = '\0';
    return h;
}
int32_t lx_dns_copy_addrs(struct addrinfo *res, lx_dns_addr **out, int32_t *out_n, int32_t *oom) {
    *out = NULL; *out_n = 0; *oom = 0;
    int32_t n = 0;
    for (struct addrinfo *ai = res; ai; ai = ai->ai_next) n += 1;
    if (n <= 0) return 1;
    lx_dns_addr *arr = (lx_dns_addr *)calloc((size_t)n, sizeof(lx_dns_addr));
    if (!arr) { *oom = 1; return 0; }
    int32_t i = 0;
    for (struct addrinfo *ai = res; ai && i < n; ai = ai->ai_next) {
        if (ai->ai_addrlen > sizeof(struct sockaddr_storage)) continue;
        memcpy(&arr[i].ss, ai->ai_addr, (size_t)ai->ai_addrlen);
        arr[i].len = (int32_t)ai->ai_addrlen;
        arr[i].family = (int32_t)ai->ai_family;
        arr[i].socktype = (int32_t)ai->ai_socktype;
        arr[i].protocol = (int32_t)ai->ai_protocol;
        i += 1;
    }
    *out = arr; *out_n = i;
    return 1;
}
int32_t lx_dns_resolve_cstr(const char *h, const char *portbuf, lx_dns_addr **out, int32_t *out_n, int32_t *gai_out, int32_t *oom) {
    *out = NULL; *out_n = 0; *gai_out = 0; *oom = 0;
#ifdef _WIN32
    /* Windows 的 getaddrinfo 依赖 WSAStartup；异步 HTTP/2 等路径可能在第一次
       建 socket 之前解析域名，必须先初始化 Winsock。 */
    if (lx_net_wsa() != 0) { return 1; }
#endif
    struct addrinfo hints;
    memset(&hints, 0, sizeof hints);
    hints.ai_family = AF_UNSPEC;
    hints.ai_socktype = SOCK_STREAM;
    hints.ai_protocol = IPPROTO_TCP;
    struct addrinfo *res = NULL;
    int gai = getaddrinfo(h, portbuf, &hints, &res);
    if (gai != 0) { *gai_out = gai; return 1; }
    int32_t ok = lx_dns_copy_addrs(res, out, out_n, oom);
    freeaddrinfo(res);
    return ok ? 0 : 2;
}
int32_t lx_dns_literal(lx_str host, int32_t port, lx_dns_addr **out, int32_t *out_n) {
#ifdef _WIN32
    if (lx_net_wsa() != 0) return 1;
#endif
    char *h = lx_dns_cstr(host);
    if (!h) return 2;
    char portbuf[16];
    snprintf(portbuf, sizeof portbuf, "%d", (int)port);
    struct addrinfo hints;
    memset(&hints, 0, sizeof hints);
    hints.ai_family = AF_UNSPEC;
    hints.ai_socktype = SOCK_STREAM;
    hints.ai_protocol = IPPROTO_TCP;
    hints.ai_flags = AI_NUMERICHOST;
    struct addrinfo *res = NULL;
    int gai = getaddrinfo(h, portbuf, &hints, &res);
    free(h);
    if (gai != 0) return 1;
    int32_t oom = 0;
    int32_t ok = lx_dns_copy_addrs(res, out, out_n, &oom);
    freeaddrinfo(res);
    if (!ok && oom) return 2;
    if (!ok || *out_n <= 0) return 1;
    return 0;
}
void *lx_dns_worker(void *arg) {
    (void)arg;
    for (;;) {
        pthread_mutex_lock(&lx_dns_mtx);
        while (!lx_dns_head) pthread_cond_wait(&lx_dns_cv, &lx_dns_mtx);
        lx_dns_job *job = lx_dns_head;
        lx_dns_head = job->next;
        if (!lx_dns_head) lx_dns_tail = NULL;
        int skip = job->abandoned;
        pthread_mutex_unlock(&lx_dns_mtx);
        if (skip) {
            free(job->host);
            free(job);
            continue;
        }
        /* 测试钩子：放大解析耗时，确定性验证异步等待/超时/取消（不改变正常路径）。 */
        const char *td = getenv("LX_DNS_TEST_DELAY_MS");
        if (td && *td) {
            int dms = atoi(td);
            if (dms > 0 && dms <= 60000) lx_sleep_blocking(dms);
        }
        lx_dns_addr *addrs = NULL;
        int32_t naddrs = 0;
        int32_t gai = 0, oom = 0;
        int32_t rr = lx_dns_resolve_cstr(job->host, job->portbuf, &addrs, &naddrs, &gai, &oom);
        free(job->host);
        job->host = NULL;
        if (rr == 2) { oom = 1; addrs = NULL; naddrs = 0; }
        void *w = NULL;
        int abandoned = 0;
        pthread_mutex_lock(&lx_dns_mtx);
        job->gai = gai;
        job->oom = oom;
        job->addrs = addrs;
        job->naddrs = naddrs;
        job->done = 1;
        if (job->has_waker) { w = job->waker; job->has_waker = 0; job->waker = NULL; }
        abandoned = job->abandoned;
        pthread_cond_broadcast(&lx_dns_cv);
        pthread_mutex_unlock(&lx_dns_mtx);
        if (w) { lx_waker_wake(w); lx_task_handle_timer_unref(w); }
        if (abandoned) {
            free(job->addrs);
            free(job);
        }
    }
    return NULL;
}
void lx_dns_pool_init_locked(void) {
    lx_dns_started = 1;
    const char *env = getenv("LX_DNS_THREADS");
    if (env && *env) {
        char *end = NULL;
        long v = strtol(env, &end, 10);
        if (end && *end == '\0' && v >= 1 && v <= 32) lx_dns_threads = (int32_t)v;
    }
    lx_dns_workers = 0;
    for (int32_t i = 0; i < lx_dns_threads; i++) {
        pthread_t th;
        if (pthread_create(&th, (const pthread_attr_t *)0, lx_dns_worker, (void *)0) == 0) {
            pthread_detach(th);
            lx_dns_workers += 1;
        }
    }
}
lx_dns_job *lx_dns_submit(lx_str host, int32_t port) {
    char *h = lx_dns_cstr(host);
    if (!h) return NULL;
    lx_dns_job *job = (lx_dns_job *)calloc(1, sizeof(lx_dns_job));
    if (!job) { free(h); return NULL; }
    job->host = h;
    snprintf(job->portbuf, sizeof job->portbuf, "%d", (int)port);
    pthread_mutex_lock(&lx_dns_mtx);
    if (!lx_dns_started) lx_dns_pool_init_locked();
    if (lx_dns_workers <= 0) {
        pthread_mutex_unlock(&lx_dns_mtx);
        free(h);
        free(job);
        return NULL;
    }
    job->next = NULL;
    if (lx_dns_tail) lx_dns_tail->next = job; else lx_dns_head = job;
    lx_dns_tail = job;
    pthread_cond_broadcast(&lx_dns_cv);
    pthread_mutex_unlock(&lx_dns_mtx);
    return job;
}
int lx_dns_job_attach(lx_dns_job *job, void *w) {
    if (!job) return 0;
    if (w) lx_task_handle_timer_ref(w);
    int attached = 0;
    int used = 0;
    pthread_mutex_lock(&lx_dns_mtx);
    if (!job->done) {
        if (w && !job->has_waker) { job->waker = w; job->has_waker = 1; used = 1; }
        attached = 1;
    }
    pthread_mutex_unlock(&lx_dns_mtx);
    if (w && !used) lx_task_handle_timer_unref(w);
    return attached ? 1 : 0;
}
void lx_dns_job_wait(lx_dns_job *job) {
    if (!job) return;
    pthread_mutex_lock(&lx_dns_mtx);
    while (!job->done) pthread_cond_wait(&lx_dns_cv, &lx_dns_mtx);
    pthread_mutex_unlock(&lx_dns_mtx);
}
int lx_dns_job_take(lx_dns_job *job, lx_dns_addr **out_addrs, int32_t *out_n, int32_t *out_gai, int32_t *out_oom) {
    if (!job) return 0;
    pthread_mutex_lock(&lx_dns_mtx);
    if (!job->done) { pthread_mutex_unlock(&lx_dns_mtx); return 0; }
    *out_addrs = job->addrs;
    *out_n = job->naddrs;
    *out_gai = job->gai;
    *out_oom = job->oom;
    job->addrs = NULL;
    pthread_mutex_unlock(&lx_dns_mtx);
    return 1;
}
void lx_dns_job_detach(lx_dns_job *job) {
    if (!job) return;
    void *w = NULL;
    int free_now = 0;
    pthread_mutex_lock(&lx_dns_mtx);
    if (!job->done) {
        job->abandoned = 1;
        if (job->has_waker) { w = job->waker; job->has_waker = 0; job->waker = NULL; }
    } else {
        free_now = 1;
    }
    pthread_mutex_unlock(&lx_dns_mtx);
    if (w) lx_task_handle_timer_unref(w);
    if (free_now) { free(job->addrs); free(job->host); free(job); }
}
int32_t lx_anet_connect_begin(lx_dns_addr *addrs, int32_t naddrs, int32_t start, int32_t *next_idx, int64_t *out_fd, lx_str *msg) {
    *out_fd = -1;
    *next_idx = start;
    int64_t got = -1;
    int last = 0;
    int pending = 0;
    for (int32_t i = start; i < naddrs; i++) {
        lx_dns_addr *a = &addrs[i];
        struct sockaddr *sa = (struct sockaddr *)&a->ss;
#ifdef _WIN32
        SOCKET s = socket(a->family, a->socktype, a->protocol);
        if (s == INVALID_SOCKET) { last = WSAGetLastError(); continue; }
        u_long nb = 1;
        if (ioctlsocket(s, FIONBIO, &nb) != 0) { last = WSAGetLastError(); closesocket(s); continue; }
        int r = connect(s, sa, (int)a->len);
        if (r == 0) { got = (int64_t)(uintptr_t)s; *next_idx = i + 1; break; }
        last = WSAGetLastError();
        if (last == WSAEWOULDBLOCK || last == WSAEINPROGRESS) {
            got = (int64_t)(uintptr_t)s;
            pending = 1;
            *next_idx = i + 1;
            break;
        }
        closesocket(s);
#else
        int s = socket(a->family, a->socktype, a->protocol);
        if (s < 0) { last = errno; continue; }
#ifdef SO_NOSIGPIPE
        { int _one = 1; setsockopt(s, SOL_SOCKET, SO_NOSIGPIPE, &_one, (socklen_t)sizeof _one); }
#endif
        int fl = fcntl(s, F_GETFL, 0);
        if (fl < 0 || fcntl(s, F_SETFL, fl | O_NONBLOCK) != 0) { last = errno; close(s); continue; }
        int r = connect(s, sa, (socklen_t)a->len);
        if (r == 0) { got = (int64_t)s; *next_idx = i + 1; break; }
        last = errno;
        if (last == EINPROGRESS) {
            got = (int64_t)s;
            pending = 1;
            *next_idx = i + 1;
            break;
        }
        close(s);
#endif
    }
    if (got < 0) {
        *next_idx = naddrs;
#ifdef _WIN32
        *msg = lx_net_err_win("connect", last ? last : WSAECONNREFUSED);
#else
        *msg = lx_net_err("connect", last ? last : ECONNREFUSED);
#endif
        return 2;
    }
    *out_fd = got;
    return pending ? 1 : 0;
}
int32_t lx_anet_connect_finish(int64_t fd, lx_str *msg) {
    int err = 0;
#ifdef _WIN32
    int len = (int)sizeof err;
    if (getsockopt((SOCKET)(uintptr_t)fd, SOL_SOCKET, SO_ERROR, (char *)&err, &len) != 0) {
        err = WSAGetLastError();
        *msg = lx_net_err_win("connect", err);
        return 2;
    }
    if (err != 0) { *msg = lx_net_err_win("connect", err); return 2; }
#else
    socklen_t len = (socklen_t)sizeof err;
    if (getsockopt((int)fd, SOL_SOCKET, SO_ERROR, &err, &len) != 0) {
        *msg = lx_net_err("connect", errno);
        return 2;
    }
    if (err != 0) { *msg = lx_net_err("connect", err); return 2; }
#endif
    return 0;
}
int32_t lx_tls_write_step(int64_t handle, const char *data, int64_t len, int64_t *out_n, int32_t *out_evt, lx_str *msg);
int32_t lx_tls_read_step(int64_t handle, int64_t max, char **out, int64_t *out_len, int32_t *out_evt, lx_str *msg);
int32_t lx_anet_send_once(int64_t fd, int64_t tls, const char *data, int64_t rem, int64_t *out_n, int32_t *out_evt, lx_str *msg) {
    *out_n = 0;
    *out_evt = 2;
    if (tls != 0) return lx_tls_write_step(tls, data, rem, out_n, out_evt, msg);
    if (fd < 0) { *msg = lx_net_lit("send: 无效句柄"); return 2; }
    if (rem < 0 || (rem > 0 && !data)) { *msg = lx_net_lit("send: 参数非法"); return 2; }
    for (;;) {
#ifdef _WIN32
        int chunk = rem > 1073741824 ? 1073741824 : (int)rem;
        int n = send((SOCKET)(uintptr_t)fd, data, chunk, 0);
        if (n == SOCKET_ERROR) {
            int e = WSAGetLastError();
            if (e == WSAEWOULDBLOCK || e == WSAEINPROGRESS) return 1;
            if (e == WSAEINTR) continue;
            if (e == WSAECONNRESET) { *msg = lx_net_lit("send: 连接已关闭"); return 2; }
            *msg = lx_net_err_win("send", e);
            return 2;
        }
        if (n == 0) { *msg = lx_net_lit("send: 连接已关闭"); return 2; }
        *out_n = (int64_t)n;
        return 0;
#else
        ssize_t n = send((int)fd, data, (size_t)rem, 0);
        if (n < 0) {
            int e = errno;
            if (e == EINTR) continue;
            if (e == EAGAIN || e == EWOULDBLOCK) return 1;
            if (e == EPIPE) { *msg = lx_net_lit("send: 连接已关闭"); return 2; }
            *msg = lx_net_err("send", e);
            return 2;
        }
        if (n == 0) { *msg = lx_net_lit("send: 连接已关闭"); return 2; }
        *out_n = (int64_t)n;
        return 0;
#endif
    }
}
int32_t lx_anet_recv_once(int64_t fd, int64_t tls, int64_t max, char **out, int64_t *out_len, int32_t *out_evt, lx_str *msg) {
    *out = NULL;
    *out_len = 0;
    *out_evt = 1;
    if (tls != 0) return lx_tls_read_step(tls, max, out, out_len, out_evt, msg);
    if (fd < 0) { *msg = lx_net_lit("recv: 无效句柄"); return 2; }
    if (max < 0) { *msg = lx_net_lit("recv: max 不能为负"); return 2; }
    if (max == 0) return 0;
    if (max > 67108864) { *msg = lx_net_lit("recv: max 超过 64 MiB 上限"); return 2; }
    for (;;) {
#ifdef _WIN32
        char *buf = (char *)malloc((size_t)max);
        if (!buf) { *msg = lx_net_lit("recv: 内存不足"); return 2; }
        int n = recv((SOCKET)(uintptr_t)fd, buf, (int)max, 0);
        if (n == SOCKET_ERROR) {
            int e = WSAGetLastError();
            if (e == WSAEINTR) { free(buf); continue; }
            free(buf);
            if (e == WSAEWOULDBLOCK || e == WSAEINPROGRESS) return 1;
            if (e == WSAECONNRESET) return 0;
            *msg = lx_net_err_win("recv", e);
            return 2;
        }
        if (n == 0) { free(buf); return 0; }
        *out = buf;
        *out_len = (int64_t)n;
        return 0;
#else
        char *buf = (char *)malloc((size_t)max);
        if (!buf) { *msg = lx_net_lit("recv: 内存不足"); return 2; }
        ssize_t n = recv((int)fd, buf, (size_t)max, 0);
        if (n < 0) {
            int e = errno;
            if (e == EINTR) { free(buf); continue; }
            free(buf);
            if (e == EAGAIN || e == EWOULDBLOCK) return 1;
            *msg = lx_net_err("recv", e);
            return 2;
        }
        if (n == 0) { free(buf); return 0; }
        *out = buf;
        *out_len = (int64_t)n;
        return 0;
#endif
    }
}
void lx_anet_connect_cancel(void *envv) {
    lx_anet_connect_env *e = (lx_anet_connect_env *)envv;
    if (e->wid) { lx_fdw_cancel(e->wid); e->wid = 0; }
    if (e->dns_job) { lx_dns_job_detach(e->dns_job); e->dns_job = NULL; }
    if (e->addrs) { free(e->addrs); e->addrs = NULL; e->naddrs = 0; }
    if (e->st == 1 && e->fd >= 0) {
        lx_str m = (lx_str){ NULL, 0 };
        lx_net_close(e->fd, &m);
        e->fd = -1;
    }
    if (e->st != 2) { e->st = 2; e->have_result = 0; }
}
int lx_anet_connect_poll(void *envv, void *ret, void *w) {
    lx_anet_connect_env *e = (lx_anet_connect_env *)envv;
    if (e->st == 2) {
        if (!e->have_result) {
            lx_anet_res_i64 *r = (lx_anet_res_i64 *)ret;
            if (r) { r->tag = 1; r->u.Err.f0 = lx_net_lit("cancelled"); lx_gc_wb_region(r, sizeof(*r)); }
            e->have_result = 1;
        }
        return 0;
    }
    if (lx_check_cancelled()) {
        if (e->wid) { lx_fdw_cancel(e->wid); e->wid = 0; }
        if (e->dns_job) { lx_dns_job_detach(e->dns_job); e->dns_job = NULL; }
        if (e->addrs) { free(e->addrs); e->addrs = NULL; e->naddrs = 0; }
        if (e->st == 1 && e->fd >= 0) {
            lx_str m = (lx_str){ NULL, 0 };
            lx_net_close(e->fd, &m);
            e->fd = -1;
        }
        e->st = 2;
        e->have_result = 1;
        lx_anet_res_i64 *r = (lx_anet_res_i64 *)ret;
        if (r) { r->tag = 1; r->u.Err.f0 = lx_net_lit("cancelled"); lx_gc_wb_region(r, sizeof(*r)); }
        return 0;
    }
    for (;;) {
        if (e->st == 0) {
            lx_anet_res_i64 *r = (lx_anet_res_i64 *)ret;
#ifdef _WIN32
            if (lx_net_wsa() != 0) {
                e->st = 2; e->have_result = 1;
                if (r) { r->tag = 1; r->u.Err.f0 = lx_net_lit("connect: 网络初始化失败"); lx_gc_wb_region(r, sizeof(*r)); }
                return 0;
            }
#endif
            if (e->port <= 0 || e->port > 65535) {
                e->st = 2; e->have_result = 1;
                if (r) { r->tag = 1; r->u.Err.f0 = lx_net_lit("connect: 端口必须在 1..65535"); lx_gc_wb_region(r, sizeof(*r)); }
                return 0;
            }
            if (e->host.len <= 0) {
                e->st = 2; e->have_result = 1;
                if (r) { r->tag = 1; r->u.Err.f0 = lx_net_lit("connect: 主机为空"); lx_gc_wb_region(r, sizeof(*r)); }
                return 0;
            }
            lx_dns_addr *addrs = NULL;
            int32_t naddrs = 0;
            int32_t lit = lx_dns_literal(e->host, e->port, &addrs, &naddrs);
            if (lit == 2) {
                e->st = 2; e->have_result = 1;
                if (r) { r->tag = 1; r->u.Err.f0 = lx_net_lit("connect 地址解析: 内存不足"); lx_gc_wb_region(r, sizeof(*r)); }
                return 0;
            }
            if (lit == 0) {
                e->addrs = addrs;
                e->naddrs = naddrs;
                e->next_idx = 0;
                e->st = 4;
                continue;
            }
            if (!w) {
                char *h = lx_dns_cstr(e->host);
                if (!h) {
                    e->st = 2; e->have_result = 1;
                    if (r) { r->tag = 1; r->u.Err.f0 = lx_net_lit("connect 地址解析: 内存不足"); lx_gc_wb_region(r, sizeof(*r)); }
                    return 0;
                }
                char portbuf[16];
                snprintf(portbuf, sizeof portbuf, "%d", (int)e->port);
                int32_t gai = 0, oom = 0;
                int32_t rr = lx_dns_resolve_cstr(h, portbuf, &addrs, &naddrs, &gai, &oom);
                free(h);
                if (rr == 2 || oom) {
                    e->st = 2; e->have_result = 1;
                    if (r) { r->tag = 1; r->u.Err.f0 = lx_net_lit("connect 地址解析: 内存不足"); lx_gc_wb_region(r, sizeof(*r)); }
                    return 0;
                }
                if (rr != 0) {
                    e->st = 2; e->have_result = 1;
                    lx_str msg;
#ifdef _WIN32
                    msg = lx_net_err_win("connect 地址解析", gai);
#else
                    msg = lx_net_detail("connect 地址解析", gai_strerror(gai));
#endif
                    if (r) { r->tag = 1; r->u.Err.f0 = msg; lx_gc_wb_region(r, sizeof(*r)); }
                    return 0;
                }
                e->addrs = addrs;
                e->naddrs = naddrs;
                e->next_idx = 0;
                e->st = 4;
                continue;
            }
            lx_dns_job *job = lx_dns_submit(e->host, e->port);
            if (job) {
                e->dns_job = job;
                e->st = 3;
                if (lx_dns_job_attach(job, w)) return 1;
                continue;
            }
            /* 线程池不可用：回退为同步解析，结果语义不变 */
            char *h = lx_dns_cstr(e->host);
            if (!h) {
                e->st = 2; e->have_result = 1;
                if (r) { r->tag = 1; r->u.Err.f0 = lx_net_lit("connect 地址解析: 内存不足"); lx_gc_wb_region(r, sizeof(*r)); }
                return 0;
            }
            char portbuf[16];
            snprintf(portbuf, sizeof portbuf, "%d", (int)e->port);
            int32_t gai = 0, oom = 0;
            int32_t rr = lx_dns_resolve_cstr(h, portbuf, &addrs, &naddrs, &gai, &oom);
            free(h);
            if (rr == 2 || oom) {
                e->st = 2; e->have_result = 1;
                if (r) { r->tag = 1; r->u.Err.f0 = lx_net_lit("connect 地址解析: 内存不足"); lx_gc_wb_region(r, sizeof(*r)); }
                return 0;
            }
            if (rr != 0) {
                e->st = 2; e->have_result = 1;
                lx_str msg;
#ifdef _WIN32
                msg = lx_net_err_win("connect 地址解析", gai);
#else
                msg = lx_net_detail("connect 地址解析", gai_strerror(gai));
#endif
                if (r) { r->tag = 1; r->u.Err.f0 = msg; lx_gc_wb_region(r, sizeof(*r)); }
                return 0;
            }
            e->addrs = addrs;
            e->naddrs = naddrs;
            e->next_idx = 0;
            e->st = 4;
            continue;
        }
        if (e->st == 3) {
            lx_dns_job *job = e->dns_job;
            lx_dns_addr *addrs = NULL;
            int32_t naddrs = 0, gai = 0, oom = 0;
            if (!job) {
                e->st = 2; e->have_result = 1;
                lx_anet_res_i64 *r = (lx_anet_res_i64 *)ret;
                if (r) { r->tag = 1; r->u.Err.f0 = lx_net_lit("connect 地址解析: 内部状态错误"); lx_gc_wb_region(r, sizeof(*r)); }
                return 0;
            }
            if (!lx_dns_job_take(job, &addrs, &naddrs, &gai, &oom)) {
                if (w) {
                    if (lx_dns_job_attach(job, w)) return 1;
                } else {
                    lx_dns_job_wait(job);
                }
                continue;
            }
            e->dns_job = NULL;
            free(job);
            if (oom) {
                e->st = 2; e->have_result = 1;
                lx_anet_res_i64 *r = (lx_anet_res_i64 *)ret;
                if (r) { r->tag = 1; r->u.Err.f0 = lx_net_lit("connect 地址解析: 内存不足"); lx_gc_wb_region(r, sizeof(*r)); }
                return 0;
            }
            if (gai != 0) {
                e->st = 2; e->have_result = 1;
                lx_str msg;
#ifdef _WIN32
                msg = lx_net_err_win("connect 地址解析", gai);
#else
                msg = lx_net_detail("connect 地址解析", gai_strerror(gai));
#endif
                lx_anet_res_i64 *r = (lx_anet_res_i64 *)ret;
                if (r) { r->tag = 1; r->u.Err.f0 = msg; lx_gc_wb_region(r, sizeof(*r)); }
                return 0;
            }
            e->addrs = addrs;
            e->naddrs = naddrs;
            e->next_idx = 0;
            e->st = 4;
            continue;
        }
        if (e->st == 4) {
            int64_t fd = -1;
            int32_t next = e->next_idx;
            lx_str msg = (lx_str){ NULL, 0 };
            int32_t rc = lx_anet_connect_begin(e->addrs, e->naddrs, e->next_idx, &next, &fd, &msg);
            e->next_idx = next;
            if (rc == 0) {
                free(e->addrs); e->addrs = NULL; e->naddrs = 0;
                e->st = 2; e->have_result = 1;
                lx_anet_res_i64 *r = (lx_anet_res_i64 *)ret;
                if (r) { r->tag = 0; r->u.Ok.f0 = fd; lx_gc_wb_region(r, sizeof(*r)); }
                return 0;
            }
            if (rc != 1) {
                free(e->addrs); e->addrs = NULL; e->naddrs = 0;
                e->st = 2; e->have_result = 1;
                lx_anet_res_i64 *r = (lx_anet_res_i64 *)ret;
                if (r) { r->tag = 1; r->u.Err.f0 = msg; lx_gc_wb_region(r, sizeof(*r)); }
                return 0;
            }
            e->fd = fd;
            if (!w) {
                lx_fdw_block(fd, 2);
                lx_str m2 = (lx_str){ NULL, 0 };
                int32_t rc2 = lx_anet_connect_finish(fd, &m2);
                if (rc2 == 0) {
                    free(e->addrs); e->addrs = NULL; e->naddrs = 0;
                    e->st = 2; e->have_result = 1;
                    lx_anet_res_i64 *r = (lx_anet_res_i64 *)ret;
                    if (r) { r->tag = 0; r->u.Ok.f0 = fd; lx_gc_wb_region(r, sizeof(*r)); }
                    return 0;
                }
                lx_str cm = (lx_str){ NULL, 0 };
                lx_net_close(fd, &cm);
                e->fd = -1;
                if (e->next_idx < e->naddrs) { e->st = 4; continue; }
                free(e->addrs); e->addrs = NULL; e->naddrs = 0;
                e->st = 2; e->have_result = 1;
                lx_anet_res_i64 *r = (lx_anet_res_i64 *)ret;
                if (r) { r->tag = 1; r->u.Err.f0 = m2; lx_gc_wb_region(r, sizeof(*r)); }
                return 0;
            }
            e->wid = lx_fdw_register(fd, 2, w);
            e->st = 1;
            return 1;
        }
        if (e->st == 1) {
            if (e->wid) {
                if (!lx_fdw_consume(e->wid)) return 1;
                e->wid = 0;
            }
            lx_str msg = (lx_str){ NULL, 0 };
            int32_t rc = lx_anet_connect_finish(e->fd, &msg);
            if (rc == 0) {
                free(e->addrs); e->addrs = NULL; e->naddrs = 0;
                e->st = 2; e->have_result = 1;
                lx_anet_res_i64 *r = (lx_anet_res_i64 *)ret;
                if (r) { r->tag = 0; r->u.Ok.f0 = e->fd; lx_gc_wb_region(r, sizeof(*r)); }
                return 0;
            }
            lx_str cm = (lx_str){ NULL, 0 };
            if (e->fd >= 0) { lx_net_close(e->fd, &cm); e->fd = -1; }
            if (e->next_idx < e->naddrs) { e->st = 4; continue; }
            free(e->addrs); e->addrs = NULL; e->naddrs = 0;
            e->st = 2; e->have_result = 1;
            lx_anet_res_i64 *r = (lx_anet_res_i64 *)ret;
            if (r) { r->tag = 1; r->u.Err.f0 = msg; lx_gc_wb_region(r, sizeof(*r)); }
            return 0;
        }
        return 0;
    }
}
void lx_anet_send_cancel(void *envv) {
    lx_anet_send_env *e = (lx_anet_send_env *)envv;
    if (e->wid) { lx_fdw_cancel(e->wid); e->wid = 0; }
    if (e->st != 2) { e->st = 2; e->have_result = 0; }
}
int lx_anet_send_poll(void *envv, void *ret, void *w) {
    lx_anet_send_env *e = (lx_anet_send_env *)envv;
    if (e->st == 2) {
        if (!e->have_result) {
            lx_anet_res_unit *r = (lx_anet_res_unit *)ret;
            if (r) { r->tag = 1; r->u.Err.f0 = lx_net_lit("cancelled"); lx_gc_wb_region(r, sizeof(*r)); }
            e->have_result = 1;
        }
        return 0;
    }
    if (lx_check_cancelled()) {
        if (e->wid) { lx_fdw_cancel(e->wid); e->wid = 0; }
        e->st = 2; e->have_result = 1;
        lx_anet_res_unit *r = (lx_anet_res_unit *)ret;
        if (r) { r->tag = 1; r->u.Err.f0 = lx_net_lit("cancelled"); lx_gc_wb_region(r, sizeof(*r)); }
        return 0;
    }
    if (e->fd < 0) {
        e->st = 2; e->have_result = 1;
        lx_anet_res_unit *r = (lx_anet_res_unit *)ret;
        if (r) { r->tag = 1; r->u.Err.f0 = lx_net_lit("send: 无效句柄"); lx_gc_wb_region(r, sizeof(*r)); }
        return 0;
    }
    for (;;) {
        if (e->st == 1) {
            if (e->wid) {
                if (!lx_fdw_consume(e->wid)) return 1;
                e->wid = 0;
            }
            e->st = 0;
        }
        if (e->off >= e->len) {
            e->st = 2; e->have_result = 1;
            lx_anet_res_unit *r = (lx_anet_res_unit *)ret;
            if (r) { r->tag = 0; r->u.Ok.f0 = 1; lx_gc_wb_region(r, sizeof(*r)); }
            return 0;
        }
        int64_t n = 0;
        int32_t evt = 2;
        lx_str msg = (lx_str){ NULL, 0 };
        int32_t rc = lx_anet_send_once(e->fd, e->tls, e->data + e->off, e->len - e->off, &n, &evt, &msg);
        if (rc == 0) { e->off += n; continue; }
        if (rc == 2) {
            e->st = 2; e->have_result = 1;
            lx_anet_res_unit *r = (lx_anet_res_unit *)ret;
            if (r) { r->tag = 1; r->u.Err.f0 = msg; lx_gc_wb_region(r, sizeof(*r)); }
            return 0;
        }
        if (!w) { lx_fdw_block(e->fd, evt); continue; }
        e->st = 1;
        e->wid = lx_fdw_register(e->fd, evt, w);
        return 1;
    }
}
void lx_anet_recv_cancel(void *envv) {
    lx_anet_recv_env *e = (lx_anet_recv_env *)envv;
    if (e->wid) { lx_fdw_cancel(e->wid); e->wid = 0; }
    if (e->st != 2) { e->st = 2; e->have_result = 0; }
}
int lx_anet_recv_poll(void *envv, void *ret, void *w) {
    lx_anet_recv_env *e = (lx_anet_recv_env *)envv;
    if (e->st == 2) {
        if (!e->have_result) {
            lx_anet_res_vec *r = (lx_anet_res_vec *)ret;
            if (r) { r->tag = 1; r->u.Err.f0 = lx_net_lit("cancelled"); lx_gc_wb_region(r, sizeof(*r)); }
            e->have_result = 1;
        }
        return 0;
    }
    if (lx_check_cancelled()) {
        if (e->wid) { lx_fdw_cancel(e->wid); e->wid = 0; }
        e->st = 2; e->have_result = 1;
        lx_anet_res_vec *r = (lx_anet_res_vec *)ret;
        if (r) { r->tag = 1; r->u.Err.f0 = lx_net_lit("cancelled"); lx_gc_wb_region(r, sizeof(*r)); }
        return 0;
    }
    for (;;) {
        if (e->st == 1) {
            if (e->wid) {
                if (!lx_fdw_consume(e->wid)) return 1;
                e->wid = 0;
            }
            e->st = 0;
        }
        char *buf = NULL;
        int64_t n = 0;
        int32_t evt = 1;
        lx_str msg = (lx_str){ NULL, 0 };
        int32_t rc = lx_anet_recv_once(e->fd, e->tls, e->max, &buf, &n, &evt, &msg);
        if (rc == 0) {
            e->st = 2; e->have_result = 1;
            lx_anet_res_vec *r = (lx_anet_res_vec *)ret;
            if (r) {
                r->tag = 0;
                r->u.Ok.f0.data = buf;
                r->u.Ok.f0.len = n;
                r->u.Ok.f0.cap = n;
                lx_gc_wb_region(r, sizeof(*r));
            }
            return 0;
        }
        if (rc == 2) {
            e->st = 2; e->have_result = 1;
            lx_anet_res_vec *r = (lx_anet_res_vec *)ret;
            if (r) { r->tag = 1; r->u.Err.f0 = msg; lx_gc_wb_region(r, sizeof(*r)); }
            return 0;
        }
        if (!w) { lx_fdw_block(e->fd, evt); continue; }
        e->st = 1;
        e->wid = lx_fdw_register(e->fd, evt, w);
        return 1;
    }
}
int32_t lx_anet_accept_once(int64_t fd, int64_t *out_fd, lx_str *msg) {
    *out_fd = -1;
    if (fd < 0) { *msg = lx_net_lit("accept: 无效句柄"); return 2; }
#ifdef _WIN32
    if (lx_net_wsa() != 0) { *msg = lx_net_lit("accept: 网络初始化失败"); return 2; }
    u_long nb = 1;
    if (ioctlsocket((SOCKET)(uintptr_t)fd, FIONBIO, &nb) != 0) {
        *msg = lx_net_err_win("accept", WSAGetLastError());
        return 2;
    }
    for (;;) {
        SOCKET c = accept((SOCKET)(uintptr_t)fd, NULL, NULL);
        if (c != INVALID_SOCKET) {
            u_long cnb = 1;
            if (ioctlsocket(c, FIONBIO, &cnb) != 0) {
                *msg = lx_net_err_win("accept", WSAGetLastError());
                closesocket(c);
                return 2;
            }
            *out_fd = (int64_t)(uintptr_t)c;
            return 0;
        }
        int e = WSAGetLastError();
        if (e == WSAEINTR) continue;
        if (e == WSAEWOULDBLOCK) return 1;
        *msg = lx_net_err_win("accept", e);
        return 2;
    }
#else
    int fl = fcntl((int)fd, F_GETFL, 0);
    if (fl < 0) { *msg = lx_net_err("accept", errno); return 2; }
    if (!(fl & O_NONBLOCK) && fcntl((int)fd, F_SETFL, fl | O_NONBLOCK) != 0) {
        *msg = lx_net_err("accept", errno);
        return 2;
    }
    for (;;) {
        int c = accept((int)fd, NULL, NULL);
        if (c >= 0) {
            int cfl = fcntl(c, F_GETFL, 0);
            if (cfl < 0 || fcntl(c, F_SETFL, cfl | O_NONBLOCK) != 0) {
                *msg = lx_net_err("accept", errno);
                close(c);
                return 2;
            }
            *out_fd = (int64_t)c;
            return 0;
        }
        int e = errno;
        if (e == EINTR) continue;
        if (e == EAGAIN || e == EWOULDBLOCK) return 1;
        *msg = lx_net_err("accept", e);
        return 2;
    }
#endif
}
void lx_anet_accept_cancel(void *envv) {
    lx_anet_accept_env *e = (lx_anet_accept_env *)envv;
    if (e->wid) { lx_fdw_cancel(e->wid); e->wid = 0; }
    /* 监听 socket 不因 accept 取消而关闭：只摘 waiter，fd 仍归 AsyncTcpListener */
    if (e->st != 2) { e->st = 2; e->have_result = 0; }
}
int lx_anet_accept_poll(void *envv, void *ret, void *w) {
    lx_anet_accept_env *e = (lx_anet_accept_env *)envv;
    if (e->st == 2) {
        if (!e->have_result) {
            lx_anet_res_i64 *r = (lx_anet_res_i64 *)ret;
            if (r) { r->tag = 1; r->u.Err.f0 = lx_net_lit("cancelled"); lx_gc_wb_region(r, sizeof(*r)); }
            e->have_result = 1;
        }
        return 0;
    }
    if (lx_check_cancelled()) {
        if (e->wid) { lx_fdw_cancel(e->wid); e->wid = 0; }
        e->st = 2; e->have_result = 1;
        lx_anet_res_i64 *r = (lx_anet_res_i64 *)ret;
        if (r) { r->tag = 1; r->u.Err.f0 = lx_net_lit("cancelled"); lx_gc_wb_region(r, sizeof(*r)); }
        return 0;
    }
    for (;;) {
        if (e->st == 1) {
            if (e->wid) {
                if (!lx_fdw_consume(e->wid)) return 1;
                e->wid = 0;
            }
            e->st = 0;
        }
        int64_t cfd = -1;
        lx_str msg = (lx_str){ NULL, 0 };
        int32_t rc = lx_anet_accept_once(e->fd, &cfd, &msg);
        if (rc == 0) {
            e->st = 2; e->have_result = 1;
            lx_anet_res_i64 *r = (lx_anet_res_i64 *)ret;
            if (r) { r->tag = 0; r->u.Ok.f0 = cfd; lx_gc_wb_region(r, sizeof(*r)); }
            return 0;
        }
        if (rc == 2) {
            e->st = 2; e->have_result = 1;
            lx_anet_res_i64 *r = (lx_anet_res_i64 *)ret;
            if (r) { r->tag = 1; r->u.Err.f0 = msg; lx_gc_wb_region(r, sizeof(*r)); }
            return 0;
        }
        if (!w) { lx_fdw_block(e->fd, 1); continue; }

        e->st = 1;
        e->wid = lx_fdw_register(e->fd, 1, w);
        return 1;
    }
}
void lx_anet_unix_connect_cancel(void *envv) {
    lx_anet_unix_connect_env *e = (lx_anet_unix_connect_env *)envv;
    if (e->wid) { lx_fdw_cancel(e->wid); e->wid = 0; }
    if (e->st == 1 && e->fd >= 0) {
        lx_str m = (lx_str){ NULL, 0 };
        lx_net_close(e->fd, &m);
        e->fd = -1;
    }
    if (e->st != 2) { e->st = 2; e->have_result = 0; }
}
int32_t lx_anet_unix_connect_begin(lx_str path, int64_t *out_fd, lx_str *msg) {
    *out_fd = -1;
#ifdef _WIN32
    (void)path;
    *msg = lx_net_lit("UnixSocket: 当前平台不支持");
    return 2;
#else
    struct sockaddr_un su;
    socklen_t sulen = 0;
    if (lx_net_unix_path(path, &su, &sulen, msg) != 0) return 2;
    int s = socket(AF_UNIX, SOCK_STREAM, 0);
    if (s < 0) { *msg = lx_net_err("UnixSocket connect", errno); return 2; }
#ifdef SO_NOSIGPIPE
    { int _one = 1; setsockopt(s, SOL_SOCKET, SO_NOSIGPIPE, &_one, (socklen_t)sizeof _one); }
#endif
    int fl = fcntl(s, F_GETFL, 0);
    if (fl < 0 || fcntl(s, F_SETFL, fl | O_NONBLOCK) != 0) {
        int e = errno;
        close(s);
        *msg = lx_net_err("UnixSocket connect", e);
        return 2;
    }
    if (connect(s, (struct sockaddr *)&su, sulen) == 0) {
        *out_fd = (int64_t)s;
        return 0;
    }
    int e = errno;
    if (e == EINPROGRESS || e == EWOULDBLOCK || e == EAGAIN) {
        *out_fd = (int64_t)s;
        return 1;
    }
    close(s);
    *msg = lx_net_err("UnixSocket connect", e);
    return 2;
#endif
}
int32_t lx_anet_unix_connect_finish(int64_t fd, lx_str *msg) {
#ifdef _WIN32
    (void)fd;
    *msg = lx_net_lit("UnixSocket: 当前平台不支持");
    return 2;
#else
    int err = 0;
    socklen_t len = (socklen_t)sizeof err;
    if (getsockopt((int)fd, SOL_SOCKET, SO_ERROR, &err, &len) != 0) {
        *msg = lx_net_err("UnixSocket connect", errno);
        return 2;
    }
    if (err != 0) { *msg = lx_net_err("UnixSocket connect", err); return 2; }
    return 0;
#endif
}
int lx_anet_unix_connect_poll(void *envv, void *ret, void *w) {
    lx_anet_unix_connect_env *e = (lx_anet_unix_connect_env *)envv;
    if (e->st == 2) {
        if (!e->have_result) {
            lx_anet_res_i64 *r = (lx_anet_res_i64 *)ret;
            if (r) { r->tag = 1; r->u.Err.f0 = lx_net_lit("cancelled"); lx_gc_wb_region(r, sizeof(*r)); }
            e->have_result = 1;
        }
        return 0;
    }
    if (lx_check_cancelled()) {
        if (e->wid) { lx_fdw_cancel(e->wid); e->wid = 0; }
        if (e->st == 1 && e->fd >= 0) {
            lx_str m = (lx_str){ NULL, 0 };
            lx_net_close(e->fd, &m);
            e->fd = -1;
        }
        e->st = 2; e->have_result = 1;
        lx_anet_res_i64 *r = (lx_anet_res_i64 *)ret;
        if (r) { r->tag = 1; r->u.Err.f0 = lx_net_lit("cancelled"); lx_gc_wb_region(r, sizeof(*r)); }
        return 0;
    }
    for (;;) {
        if (e->st == 0) {
            int64_t fd = -1;
            lx_str msg = (lx_str){ NULL, 0 };
            int32_t rc = lx_anet_unix_connect_begin(e->path, &fd, &msg);
            if (rc == 0) {
                e->st = 2; e->have_result = 1;
                lx_anet_res_i64 *r = (lx_anet_res_i64 *)ret;
                if (r) { r->tag = 0; r->u.Ok.f0 = fd; lx_gc_wb_region(r, sizeof(*r)); }
                return 0;
            }
            if (rc != 1) {
                e->st = 2; e->have_result = 1;
                lx_anet_res_i64 *r = (lx_anet_res_i64 *)ret;
                if (r) { r->tag = 1; r->u.Err.f0 = msg; lx_gc_wb_region(r, sizeof(*r)); }
                return 0;
            }
            e->fd = fd;
            if (!w) {
                lx_fdw_block(fd, 2);
                lx_str m2 = (lx_str){ NULL, 0 };
                int32_t rc2 = lx_anet_unix_connect_finish(fd, &m2);
                if (rc2 == 0) {
                    e->st = 2; e->have_result = 1;
                    lx_anet_res_i64 *r = (lx_anet_res_i64 *)ret;
                    if (r) { r->tag = 0; r->u.Ok.f0 = fd; lx_gc_wb_region(r, sizeof(*r)); }
                    return 0;
                }
                lx_str cm = (lx_str){ NULL, 0 };
                lx_net_close(fd, &cm);
                e->fd = -1;
                e->st = 2; e->have_result = 1;
                lx_anet_res_i64 *r = (lx_anet_res_i64 *)ret;
                if (r) { r->tag = 1; r->u.Err.f0 = m2; lx_gc_wb_region(r, sizeof(*r)); }
                return 0;
            }
            e->st = 1;
            e->wid = lx_fdw_register(fd, 2, w);
            return 1;
        }
        if (e->st == 1) {
            if (e->wid) {
                if (!lx_fdw_consume(e->wid)) return 1;
                e->wid = 0;
            }
            lx_str msg = (lx_str){ NULL, 0 };
            int32_t rc = lx_anet_unix_connect_finish(e->fd, &msg);
            e->st = 2; e->have_result = 1;
            if (rc == 0) {
                lx_anet_res_i64 *r = (lx_anet_res_i64 *)ret;
                if (r) { r->tag = 0; r->u.Ok.f0 = e->fd; lx_gc_wb_region(r, sizeof(*r)); }
                return 0;
            }
            lx_str cm = (lx_str){ NULL, 0 };
            if (e->fd >= 0) { lx_net_close(e->fd, &cm); e->fd = -1; }
            lx_anet_res_i64 *r = (lx_anet_res_i64 *)ret;
            if (r) { r->tag = 1; r->u.Err.f0 = msg; lx_gc_wb_region(r, sizeof(*r)); }
            return 0;
        }
        return 0;
    }
}
void lx_anet_udg_fill_err(void *ret, int32_t with_from, lx_str msg) {
    if (with_from) {
        lx_anet_res_tup2 *r = (lx_anet_res_tup2 *)ret;
        if (r) { r->tag = 1; r->u.Err.f0 = msg; lx_gc_wb_region(r, sizeof(*r)); }
    } else {
        lx_anet_res_vec *r = (lx_anet_res_vec *)ret;
        if (r) { r->tag = 1; r->u.Err.f0 = msg; lx_gc_wb_region(r, sizeof(*r)); }
    }
}
void lx_anet_unix_dgram_send_cancel(void *envv) {
    lx_anet_unix_dgram_send_env *e = (lx_anet_unix_dgram_send_env *)envv;
    if (e->wid) { lx_fdw_cancel(e->wid); e->wid = 0; }
    if (e->st != 2) { e->st = 2; e->have_result = 0; }
}
int lx_anet_unix_dgram_send_poll(void *envv, void *ret, void *w) {
    lx_anet_unix_dgram_send_env *e = (lx_anet_unix_dgram_send_env *)envv;
    lx_anet_res_unit *r = (lx_anet_res_unit *)ret;
    if (e->st == 2) {
        if (!e->have_result) {
            if (r) { r->tag = 1; r->u.Err.f0 = lx_net_lit("cancelled"); lx_gc_wb_region(r, sizeof(*r)); }
            e->have_result = 1;
        }
        return 0;
    }
    if (lx_check_cancelled()) {
        if (e->wid) { lx_fdw_cancel(e->wid); e->wid = 0; }
        e->st = 2; e->have_result = 1;
        if (r) { r->tag = 1; r->u.Err.f0 = lx_net_lit("cancelled"); lx_gc_wb_region(r, sizeof(*r)); }
        return 0;
    }
    if (e->fd < 0) {
        e->st = 2; e->have_result = 1;
        if (r) { r->tag = 1; r->u.Err.f0 = lx_net_lit("UnixDatagram: 无效句柄"); lx_gc_wb_region(r, sizeof(*r)); }
        return 0;
    }
    if (e->len < 0 || (e->len > 0 && !e->data)) {
        e->st = 2; e->have_result = 1;
        if (r) { r->tag = 1; r->u.Err.f0 = lx_net_lit("UnixDatagram: 参数非法"); lx_gc_wb_region(r, sizeof(*r)); }
        return 0;
    }
#ifdef _WIN32
    e->st = 2; e->have_result = 1;
    if (r) { r->tag = 1; r->u.Err.f0 = lx_net_lit("UnixSocket: 当前平台不支持"); lx_gc_wb_region(r, sizeof(*r)); }
    return 0;
#else
    for (;;) {
        if (e->st == 1) {
            if (e->wid) {
                if (!lx_fdw_consume(e->wid)) return 1;
                e->wid = 0;
            }
            e->st = 0;
        }
        const char *p = e->data ? e->data : "";
        ssize_t n = send((int)e->fd, p, (size_t)e->len, 0);
        if (n < 0) {
            int err = errno;
            if (err == EINTR) continue;
            if (err == EAGAIN || err == EWOULDBLOCK) {
                if (!w) { lx_fdw_block(e->fd, 2); continue; }
                e->wid = lx_fdw_register(e->fd, 2, w);
                e->st = 1;
                return 1;
            }
            e->st = 2; e->have_result = 1;
            if (r) { r->tag = 1; r->u.Err.f0 = lx_net_err("UnixDatagram send", err); lx_gc_wb_region(r, sizeof(*r)); }
            return 0;
        }
        e->st = 2; e->have_result = 1;
        if (n != e->len) {
            if (r) { r->tag = 1; r->u.Err.f0 = lx_net_lit("UnixDatagram: 数据报发送不完整"); lx_gc_wb_region(r, sizeof(*r)); }
            return 0;
        }
        if (r) { r->tag = 0; lx_gc_wb_region(r, sizeof(*r)); }
        return 0;
    }
#endif
}
void lx_anet_unix_dgram_send_to_cancel(void *envv) {
    lx_anet_unix_dgram_send_to_env *e = (lx_anet_unix_dgram_send_to_env *)envv;
    if (e->wid) { lx_fdw_cancel(e->wid); e->wid = 0; }
    if (e->st != 2) { e->st = 2; e->have_result = 0; }
}
int lx_anet_unix_dgram_send_to_poll(void *envv, void *ret, void *w) {
    lx_anet_unix_dgram_send_to_env *e = (lx_anet_unix_dgram_send_to_env *)envv;
    lx_anet_res_unit *r = (lx_anet_res_unit *)ret;
    if (e->st == 2) {
        if (!e->have_result) {
            if (r) { r->tag = 1; r->u.Err.f0 = lx_net_lit("cancelled"); lx_gc_wb_region(r, sizeof(*r)); }
            e->have_result = 1;
        }
        return 0;
    }
    if (lx_check_cancelled()) {
        if (e->wid) { lx_fdw_cancel(e->wid); e->wid = 0; }
        e->st = 2; e->have_result = 1;
        if (r) { r->tag = 1; r->u.Err.f0 = lx_net_lit("cancelled"); lx_gc_wb_region(r, sizeof(*r)); }
        return 0;
    }
    if (e->fd < 0) {
        e->st = 2; e->have_result = 1;
        if (r) { r->tag = 1; r->u.Err.f0 = lx_net_lit("UnixDatagram: 无效句柄"); lx_gc_wb_region(r, sizeof(*r)); }
        return 0;
    }
    if (e->len < 0 || (e->len > 0 && !e->data)) {
        e->st = 2; e->have_result = 1;
        if (r) { r->tag = 1; r->u.Err.f0 = lx_net_lit("UnixDatagram: 参数非法"); lx_gc_wb_region(r, sizeof(*r)); }
        return 0;
    }
#ifdef _WIN32
    e->st = 2; e->have_result = 1;
    if (r) { r->tag = 1; r->u.Err.f0 = lx_net_lit("UnixSocket: 当前平台不支持"); lx_gc_wb_region(r, sizeof(*r)); }
    return 0;
#else
    struct sockaddr_un su;
    socklen_t sulen = 0;
    lx_str pm = (lx_str){ NULL, 0 };
    if (lx_net_unix_path(e->path, &su, &sulen, &pm) != 0) {
        e->st = 2; e->have_result = 1;
        if (r) { r->tag = 1; r->u.Err.f0 = pm; lx_gc_wb_region(r, sizeof(*r)); }
        return 0;
    }
    for (;;) {
        if (e->st == 1) {
            if (e->wid) {
                if (!lx_fdw_consume(e->wid)) return 1;
                e->wid = 0;
            }
            e->st = 0;
        }
        const char *p = e->data ? e->data : "";
        ssize_t n = sendto((int)e->fd, p, (size_t)e->len, 0, (struct sockaddr *)&su, sulen);
        if (n < 0) {
            int err = errno;
            if (err == EINTR) continue;
            if (err == EAGAIN || err == EWOULDBLOCK) {
                if (!w) { lx_fdw_block(e->fd, 2); continue; }
                e->wid = lx_fdw_register(e->fd, 2, w);
                e->st = 1;
                return 1;
            }
            e->st = 2; e->have_result = 1;
            if (r) { r->tag = 1; r->u.Err.f0 = lx_net_err("UnixDatagram send", err); lx_gc_wb_region(r, sizeof(*r)); }
            return 0;
        }
        e->st = 2; e->have_result = 1;
        if (n != e->len) {
            if (r) { r->tag = 1; r->u.Err.f0 = lx_net_lit("UnixDatagram: 数据报发送不完整"); lx_gc_wb_region(r, sizeof(*r)); }
            return 0;
        }
        if (r) { r->tag = 0; lx_gc_wb_region(r, sizeof(*r)); }
        return 0;
    }
#endif
}
void lx_anet_unix_dgram_recv_cancel(void *envv) {
    lx_anet_unix_dgram_recv_env *e = (lx_anet_unix_dgram_recv_env *)envv;
    if (e->wid) { lx_fdw_cancel(e->wid); e->wid = 0; }
    if (e->st != 2) { e->st = 2; e->have_result = 0; }
}
int lx_anet_unix_dgram_recv_poll(void *envv, void *ret, void *w) {
    lx_anet_unix_dgram_recv_env *e = (lx_anet_unix_dgram_recv_env *)envv;
    if (e->st == 2) {
        if (!e->have_result) {
            lx_anet_udg_fill_err(ret, e->with_from, lx_net_lit("cancelled"));
            e->have_result = 1;
        }
        return 0;
    }
    if (lx_check_cancelled()) {
        if (e->wid) { lx_fdw_cancel(e->wid); e->wid = 0; }
        e->st = 2; e->have_result = 1;
        lx_anet_udg_fill_err(ret, e->with_from, lx_net_lit("cancelled"));
        return 0;
    }
    if (e->fd < 0) {
        e->st = 2; e->have_result = 1;
        lx_anet_udg_fill_err(ret, e->with_from, lx_net_lit("UnixDatagram: 无效句柄"));
        return 0;
    }
    if (e->max <= 0) {
        e->st = 2; e->have_result = 1;
        lx_anet_udg_fill_err(ret, e->with_from, lx_net_lit("UnixDatagram: max 必须大于 0"));
        return 0;
    }
#ifdef _WIN32
    e->st = 2; e->have_result = 1;
    lx_anet_udg_fill_err(ret, e->with_from, lx_net_lit("UnixSocket: 当前平台不支持"));
    return 0;
#else
    if (e->max < 0 || (uint64_t)e->max > (uint64_t)((size_t)-1) - 1) {
        e->st = 2; e->have_result = 1;
        lx_anet_udg_fill_err(ret, e->with_from, lx_net_lit("UnixDatagram: 内存不足"));
        return 0;
    }
    for (;;) {
        if (e->st == 1) {
            if (e->wid) {
                if (!lx_fdw_consume(e->wid)) return 1;
                e->wid = 0;
            }
            e->st = 0;
        }
        char *tmp = (char *)malloc((size_t)e->max + 1);
        if (!tmp) {
            e->st = 2; e->have_result = 1;
            lx_anet_udg_fill_err(ret, e->with_from, lx_net_lit("UnixDatagram: 内存不足"));
            return 0;
        }
        struct sockaddr_un from;
        socklen_t fromlen = (socklen_t)sizeof from;
        memset(&from, 0, sizeof from);
        ssize_t n;
        if (e->with_from) n = recvfrom((int)e->fd, tmp, (size_t)e->max + 1, 0, (struct sockaddr *)&from, &fromlen);
        else n = recv((int)e->fd, tmp, (size_t)e->max + 1, 0);
        if (n < 0) {
            int err = errno;
            if (err == EINTR) { free(tmp); continue; }
            free(tmp);
            if (err == EAGAIN || err == EWOULDBLOCK) {
                if (!w) { lx_fdw_block(e->fd, 1); continue; }
                e->wid = lx_fdw_register(e->fd, 1, w);
                e->st = 1;
                return 1;
            }
            e->st = 2; e->have_result = 1;
            lx_anet_udg_fill_err(ret, e->with_from, lx_net_err("UnixDatagram recv", err));
            return 0;
        }
        if (n > e->max) {
            free(tmp);
            e->st = 2; e->have_result = 1;
            lx_anet_udg_fill_err(ret, e->with_from, lx_net_lit("UnixDatagram: 数据报超过 max 字节"));
            return 0;
        }
        char *buf = NULL;
        if (n > 0) {
            buf = (char *)malloc((size_t)n);
            if (!buf) {
                free(tmp);
                e->st = 2; e->have_result = 1;
                lx_anet_udg_fill_err(ret, e->with_from, lx_net_lit("UnixDatagram: 内存不足"));
                return 0;
            }
            memcpy(buf, tmp, (size_t)n);
        }
        free(tmp);
        lx_str peer = (lx_str){ NULL, 0 };
        if (e->with_from) {
            size_t off = (size_t)offsetof(struct sockaddr_un, sun_path);
            if (from.sun_family == AF_UNIX && (size_t)fromlen > off) {
                size_t avail = (size_t)fromlen - off;
                if (avail > sizeof(from.sun_path)) avail = sizeof(from.sun_path);
#ifdef __linux__
                if (avail > 0 && from.sun_path[0] == '\0') {
                    size_t nlen = avail > 1 ? avail - 1 : 0;
                    char pb[sizeof(from.sun_path) + 1];
                    pb[0] = '@';
                    if (nlen > 0) memcpy(pb + 1, from.sun_path + 1, nlen);
                    peer = lx_net_strdup(pb, (int64_t)(nlen + 1));
                } else
#endif
                {
                    size_t plen = 0;
                    while (plen < avail && from.sun_path[plen] != '\0') plen++;
                    if (plen > 0) peer = lx_net_strdup(from.sun_path, (int64_t)plen);
                }
            }
        }
        e->st = 2; e->have_result = 1;
        if (e->with_from) {
            lx_anet_res_tup2 *r = (lx_anet_res_tup2 *)ret;
            if (r) {
                r->tag = 0;
                r->u.Ok.f0.f0 = (lx_anet_vec_u8){ buf, n, n };
                r->u.Ok.f0.f1 = peer;
                lx_gc_wb_region(r, sizeof(*r));
            }
        } else {
            lx_anet_res_vec *r = (lx_anet_res_vec *)ret;
            if (r) {
                r->tag = 0;
                r->u.Ok.f0 = (lx_anet_vec_u8){ buf, n, n };
                lx_gc_wb_region(r, sizeof(*r));
            }
        }
        return 0;
    }
#endif
}
void lx_anet_cred_stream_fill_err(void *ret, lx_str msg) {
    lx_anet_res_vec_cred *r = (lx_anet_res_vec_cred *)ret;
    if (r) { r->tag = 1; r->u.Err.f0 = msg; lx_gc_wb_region(r, sizeof(*r)); }
}
void lx_anet_cred_dgram_fill_err(void *ret, lx_str msg) {
    lx_anet_res_tup2_cred *r = (lx_anet_res_tup2_cred *)ret;
    if (r) { r->tag = 1; r->u.Err.f0 = msg; lx_gc_wb_region(r, sizeof(*r)); }
}
int32_t lx_anet_msghdr_ucred(void *mh_raw, int32_t *out_pid, int64_t *out_uid, int64_t *out_gid) {
#ifdef __linux__
    struct msghdr *mh = (struct msghdr *)mh_raw;
    struct cmsghdr *cm;
    for (cm = CMSG_FIRSTHDR(mh); cm != NULL; cm = CMSG_NXTHDR(mh, cm)) {
        if (cm->cmsg_level == SOL_SOCKET && cm->cmsg_type == SCM_CREDENTIALS &&
            cm->cmsg_len >= CMSG_LEN(sizeof(struct ucred))) {
            struct ucred cr;
            memcpy(&cr, CMSG_DATA(cm), sizeof cr);
            *out_pid = (int32_t)cr.pid;
            *out_uid = (int64_t)cr.uid;
            *out_gid = (int64_t)cr.gid;
            return 1;
        }
    }
#else
    (void)mh_raw; (void)out_pid; (void)out_uid; (void)out_gid;
#endif
    return 0;
}
void lx_anet_unix_recv_cred_cancel(void *envv) {
    lx_anet_unix_recv_cred_env *e = (lx_anet_unix_recv_cred_env *)envv;
    if (e->wid) { lx_fdw_cancel(e->wid); e->wid = 0; }
    if (e->st != 2) { e->st = 2; e->have_result = 0; }
}
int lx_anet_unix_recv_cred_poll(void *envv, void *ret, void *w) {
    lx_anet_unix_recv_cred_env *e = (lx_anet_unix_recv_cred_env *)envv;
    if (e->st == 2) {
        if (!e->have_result) {
            lx_anet_cred_stream_fill_err(ret, lx_net_lit("cancelled"));
            e->have_result = 1;
        }
        return 0;
    }
    if (lx_check_cancelled()) {
        if (e->wid) { lx_fdw_cancel(e->wid); e->wid = 0; }
        e->st = 2; e->have_result = 1;
        lx_anet_cred_stream_fill_err(ret, lx_net_lit("cancelled"));
        return 0;
    }
    if (e->fd < 0) {
        e->st = 2; e->have_result = 1;
        lx_anet_cred_stream_fill_err(ret, lx_net_lit("UnixSocket: 无效句柄"));
        return 0;
    }
    if (e->max <= 0) {
        e->st = 2; e->have_result = 1;
        lx_anet_cred_stream_fill_err(ret, lx_net_lit("UnixSocket: max 必须大于 0"));
        return 0;
    }
    if (e->max > 67108864) {
        e->st = 2; e->have_result = 1;
        lx_anet_cred_stream_fill_err(ret, lx_net_lit("UnixSocket: max 超过 64 MiB 上限"));
        return 0;
    }
#ifdef _WIN32
    e->st = 2; e->have_result = 1;
    lx_anet_cred_stream_fill_err(ret, lx_net_lit("UnixSocket: 当前平台不支持"));
    return 0;
#elif !defined(__linux__)
    e->st = 2; e->have_result = 1;
    lx_anet_cred_stream_fill_err(ret, lx_net_lit("UnixSocket: 当前平台不支持 SCM_CREDENTIALS"));
    return 0;
#else
    for (;;) {
        if (e->st == 1) {
            if (e->wid) {
                if (!lx_fdw_consume(e->wid)) return 1;
                e->wid = 0;
            }
            e->st = 0;
        }
        char *buf = (char *)malloc((size_t)e->max);
        if (!buf) {
            e->st = 2; e->have_result = 1;
            lx_anet_cred_stream_fill_err(ret, lx_net_lit("UnixSocket: 内存不足"));
            return 0;
        }
        ssize_t n;
        struct msghdr mh;
        char ctrl[CMSG_SPACE(sizeof(struct ucred))];
        for (;;) {
            struct iovec iov;
            iov.iov_base = buf;
            iov.iov_len = (size_t)e->max;
            memset(ctrl, 0, sizeof ctrl);
            memset(&mh, 0, sizeof mh);
            mh.msg_iov = &iov;
            mh.msg_iovlen = 1;
            mh.msg_control = ctrl;
            mh.msg_controllen = sizeof ctrl;
            n = recvmsg((int)e->fd, &mh, MSG_DONTWAIT);
            if (n < 0 && errno == EINTR) continue;
            break;
        }
        if (n < 0) {
            int err = errno;
            free(buf);
            if (err == EAGAIN || err == EWOULDBLOCK) {
                if (!w) { lx_fdw_block(e->fd, 1); continue; }
                e->wid = lx_fdw_register(e->fd, 1, w);
                e->st = 1;
                return 1;
            }
            e->st = 2; e->have_result = 1;
            lx_anet_cred_stream_fill_err(ret, lx_net_err("UnixSocket recv_with_credentials", err));
            return 0;
        }
        if (n == 0) {
            free(buf);
            e->st = 2; e->have_result = 1;
            lx_anet_res_vec_cred *r = (lx_anet_res_vec_cred *)ret;
            if (r) {
                r->tag = 0;
                r->u.Ok.f0.f0 = (lx_anet_vec_u8){ NULL, 0, 0 };
                r->u.Ok.f0.f1 = 0;
                r->u.Ok.f0.f2 = 0;
                r->u.Ok.f0.f3 = 0;
                lx_gc_wb_region(r, sizeof(*r));
            }
            return 0;
        }
        if (mh.msg_flags & MSG_CTRUNC) {
            free(buf);
            e->st = 2; e->have_result = 1;
            lx_anet_cred_stream_fill_err(ret, lx_net_lit("UnixSocket: 凭据控制消息被截断"));
            return 0;
        }
        int32_t pid = 0;
        int64_t uid = 0;
        int64_t gid = 0;
        if (!lx_anet_msghdr_ucred(&mh, &pid, &uid, &gid)) {
            free(buf);
            e->st = 2; e->have_result = 1;
            lx_anet_cred_stream_fill_err(ret, lx_net_lit("UnixSocket: 未收到凭据"));
            return 0;
        }
        e->st = 2; e->have_result = 1;
        lx_anet_res_vec_cred *r = (lx_anet_res_vec_cred *)ret;
        if (r) {
            r->tag = 0;
            r->u.Ok.f0.f0 = (lx_anet_vec_u8){ buf, (int64_t)n, (int64_t)n };
            r->u.Ok.f0.f1 = pid;
            r->u.Ok.f0.f2 = uid;
            r->u.Ok.f0.f3 = gid;
            lx_gc_wb_region(r, sizeof(*r));
        } else {
            free(buf);
        }
        return 0;
    }
#endif
}
void lx_anet_unix_dgram_recv_cred_cancel(void *envv) {
    lx_anet_unix_dgram_recv_cred_env *e = (lx_anet_unix_dgram_recv_cred_env *)envv;
    if (e->wid) { lx_fdw_cancel(e->wid); e->wid = 0; }
    if (e->st != 2) { e->st = 2; e->have_result = 0; }
}
int lx_anet_unix_dgram_recv_cred_poll(void *envv, void *ret, void *w) {
    lx_anet_unix_dgram_recv_cred_env *e = (lx_anet_unix_dgram_recv_cred_env *)envv;
    if (e->st == 2) {
        if (!e->have_result) {
            lx_anet_cred_dgram_fill_err(ret, lx_net_lit("cancelled"));
            e->have_result = 1;
        }
        return 0;
    }
    if (lx_check_cancelled()) {
        if (e->wid) { lx_fdw_cancel(e->wid); e->wid = 0; }
        e->st = 2; e->have_result = 1;
        lx_anet_cred_dgram_fill_err(ret, lx_net_lit("cancelled"));
        return 0;
    }
    if (e->fd < 0) {
        e->st = 2; e->have_result = 1;
        lx_anet_cred_dgram_fill_err(ret, lx_net_lit("UnixDatagram: 无效句柄"));
        return 0;
    }
    if (e->max <= 0) {
        e->st = 2; e->have_result = 1;
        lx_anet_cred_dgram_fill_err(ret, lx_net_lit("UnixDatagram: max 必须大于 0"));
        return 0;
    }
#ifdef _WIN32
    e->st = 2; e->have_result = 1;
    lx_anet_cred_dgram_fill_err(ret, lx_net_lit("UnixSocket: 当前平台不支持"));
    return 0;
#elif !defined(__linux__)
    e->st = 2; e->have_result = 1;
    lx_anet_cred_dgram_fill_err(ret, lx_net_lit("UnixSocket: 当前平台不支持 SCM_CREDENTIALS"));
    return 0;
#else
    if (e->max < 0 || (uint64_t)e->max > (uint64_t)((size_t)-1) - 1) {
        e->st = 2; e->have_result = 1;
        lx_anet_cred_dgram_fill_err(ret, lx_net_lit("UnixDatagram: 内存不足"));
        return 0;
    }
    for (;;) {
        if (e->st == 1) {
            if (e->wid) {
                if (!lx_fdw_consume(e->wid)) return 1;
                e->wid = 0;
            }
            e->st = 0;
        }
        char *tmp = (char *)malloc((size_t)e->max + 1);
        if (!tmp) {
            e->st = 2; e->have_result = 1;
            lx_anet_cred_dgram_fill_err(ret, lx_net_lit("UnixDatagram: 内存不足"));
            return 0;
        }
        ssize_t n;
        struct sockaddr_un from;
        socklen_t fromlen = (socklen_t)sizeof from;
        struct msghdr mh;
        char ctrl[CMSG_SPACE(sizeof(struct ucred))];
        for (;;) {
            memset(&from, 0, sizeof from);
            fromlen = (socklen_t)sizeof from;
            struct iovec iov;
            iov.iov_base = tmp;
            iov.iov_len = (size_t)e->max + 1;
            memset(ctrl, 0, sizeof ctrl);
            memset(&mh, 0, sizeof mh);
            mh.msg_iov = &iov;
            mh.msg_iovlen = 1;
            mh.msg_control = ctrl;
            mh.msg_controllen = sizeof ctrl;
            mh.msg_name = e->with_from ? (void *)&from : NULL;
            mh.msg_namelen = e->with_from ? fromlen : 0;
            n = recvmsg((int)e->fd, &mh, MSG_DONTWAIT);
            if (n < 0 && errno == EINTR) continue;
            break;
        }
        if (n < 0) {
            int err = errno;
            free(tmp);
            if (err == EAGAIN || err == EWOULDBLOCK) {
                if (!w) { lx_fdw_block(e->fd, 1); continue; }
                e->wid = lx_fdw_register(e->fd, 1, w);
                e->st = 1;
                return 1;
            }
            e->st = 2; e->have_result = 1;
            lx_anet_cred_dgram_fill_err(ret, lx_net_err("UnixDatagram recv_with_credentials", err));
            return 0;
        }
        if (n > e->max) {
            free(tmp);
            e->st = 2; e->have_result = 1;
            lx_anet_cred_dgram_fill_err(ret, lx_net_lit("UnixDatagram: 数据报超过 max 字节"));
            return 0;
        }
        if (mh.msg_flags & MSG_CTRUNC) {
            free(tmp);
            e->st = 2; e->have_result = 1;
            lx_anet_cred_dgram_fill_err(ret, lx_net_lit("UnixSocket: 凭据控制消息被截断"));
            return 0;
        }
        int32_t pid = 0;
        int64_t uid = 0;
        int64_t gid = 0;
        if (!lx_anet_msghdr_ucred(&mh, &pid, &uid, &gid)) {
            free(tmp);
            e->st = 2; e->have_result = 1;
            lx_anet_cred_dgram_fill_err(ret, lx_net_lit("UnixSocket: 未收到凭据"));
            return 0;
        }
        char *buf = NULL;
        if (n > 0) {
            buf = (char *)malloc((size_t)n);
            if (!buf) {
                free(tmp);
                e->st = 2; e->have_result = 1;
                lx_anet_cred_dgram_fill_err(ret, lx_net_lit("UnixDatagram: 内存不足"));
                return 0;
            }
            memcpy(buf, tmp, (size_t)n);
        }
        free(tmp);
        lx_str peer = (lx_str){ NULL, 0 };
        if (e->with_from) {
            fromlen = mh.msg_namelen;
            size_t off = (size_t)offsetof(struct sockaddr_un, sun_path);
            if (from.sun_family == AF_UNIX && (size_t)fromlen > off) {
                size_t avail = (size_t)fromlen - off;
                if (avail > sizeof(from.sun_path)) avail = sizeof(from.sun_path);
                if (avail > 0 && from.sun_path[0] == '\0') {
                    size_t nlen = avail > 1 ? avail - 1 : 0;
                    char pb[sizeof(from.sun_path) + 1];
                    pb[0] = '@';
                    if (nlen > 0) memcpy(pb + 1, from.sun_path + 1, nlen);
                    peer = lx_net_strdup(pb, (int64_t)(nlen + 1));
                } else {
                    size_t plen = 0;
                    while (plen < avail && from.sun_path[plen] != '\0') plen++;
                    if (plen > 0) peer = lx_net_strdup(from.sun_path, (int64_t)plen);
                }
            }
        }
        e->st = 2; e->have_result = 1;
        lx_anet_res_tup2_cred *r = (lx_anet_res_tup2_cred *)ret;
        if (r) {
            r->tag = 0;
            r->u.Ok.f0.f0 = (lx_anet_vec_u8){ buf, (int64_t)n, (int64_t)n };
            r->u.Ok.f0.f1 = peer;
            r->u.Ok.f0.f2 = pid;
            r->u.Ok.f0.f3 = uid;
            r->u.Ok.f0.f4 = gid;
            lx_gc_wb_region(r, sizeof(*r));
        } else {
            free(buf);
        }
        return 0;
    }
#endif
}
void lx_anet_unix_send_fd_cancel(void *envv) {
    lx_anet_unix_send_fd_env *e = (lx_anet_unix_send_fd_env *)envv;
    if (e->wid) { lx_fdw_cancel(e->wid); e->wid = 0; }
    if (e->st != 2) { e->st = 2; e->have_result = 0; }
}
int lx_anet_unix_send_fd_poll(void *envv, void *ret, void *w) {
    lx_anet_unix_send_fd_env *e = (lx_anet_unix_send_fd_env *)envv;
    lx_anet_res_unit *r = (lx_anet_res_unit *)ret;
    if (e->st == 2) {
        if (!e->have_result) {
            if (r) { r->tag = 1; r->u.Err.f0 = lx_net_lit("cancelled"); lx_gc_wb_region(r, sizeof(*r)); }
            e->have_result = 1;
        }
        return 0;
    }
    if (lx_check_cancelled()) {
        if (e->wid) { lx_fdw_cancel(e->wid); e->wid = 0; }
        e->st = 2; e->have_result = 1;
        if (r) { r->tag = 1; r->u.Err.f0 = lx_net_lit("cancelled"); lx_gc_wb_region(r, sizeof(*r)); }
        return 0;
    }
    if (e->fd < 0) {
        e->st = 2; e->have_result = 1;
        if (r) { r->tag = 1; r->u.Err.f0 = lx_net_lit("UnixSocket: 无效句柄"); lx_gc_wb_region(r, sizeof(*r)); }
        return 0;
    }
#ifdef _WIN32
    e->st = 2; e->have_result = 1;
    if (r) { r->tag = 1; r->u.Err.f0 = lx_net_lit("UnixSocket: 当前平台不支持"); lx_gc_wb_region(r, sizeof(*r)); }
    return 0;
#else
    if (e->pass_fd < 0) {
        e->st = 2; e->have_result = 1;
        if (r) { r->tag = 1; r->u.Err.f0 = lx_net_lit("UnixSocket: 文件描述符已关闭"); lx_gc_wb_region(r, sizeof(*r)); }
        return 0;
    }
    if (e->len <= 0 || !e->data) {
        e->st = 2; e->have_result = 1;
        if (r) { r->tag = 1; r->u.Err.f0 = lx_net_lit("UnixSocket: 发送文件描述符时数据不能为空"); lx_gc_wb_region(r, sizeof(*r)); }
        return 0;
    }
    int sflags = MSG_DONTWAIT;
#ifdef MSG_NOSIGNAL
    sflags |= MSG_NOSIGNAL;
#endif
    for (;;) {
        if (e->st == 1) {
            if (e->wid) {
                if (!lx_fdw_consume(e->wid)) return 1;
                e->wid = 0;
            }
            e->st = 0;
        }
        if (e->off >= e->len) { e->st = 2; e->have_result = 1; if (r) { r->tag = 0; lx_gc_wb_region(r, sizeof(*r)); } return 0; }
        ssize_t n;
        if (!e->fd_sent) {
            struct iovec iov;
            iov.iov_base = (void *)(e->data + e->off);
            iov.iov_len = (size_t)(e->len - e->off);
            union { struct cmsghdr align; char buf[CMSG_SPACE(sizeof(int))]; } ctrl;
            memset(&ctrl, 0, sizeof ctrl);
            struct msghdr mh;
            memset(&mh, 0, sizeof mh);
            mh.msg_iov = &iov;
            mh.msg_iovlen = 1;
            mh.msg_control = ctrl.buf;
            mh.msg_controllen = sizeof ctrl.buf;
            struct cmsghdr *cm = CMSG_FIRSTHDR(&mh);
            cm->cmsg_level = SOL_SOCKET;
            cm->cmsg_type = SCM_RIGHTS;
            cm->cmsg_len = CMSG_LEN(sizeof(int));
            int rawf = (int)e->pass_fd;
            memcpy(CMSG_DATA(cm), &rawf, sizeof rawf);
            do { n = sendmsg((int)e->fd, &mh, sflags); } while (n < 0 && errno == EINTR);
        } else {
            int64_t rem = e->len - e->off;
            if (rem > 1073741824) rem = 1073741824;
            do { n = send((int)e->fd, e->data + e->off, (size_t)rem, sflags); } while (n < 0 && errno == EINTR);
        }
        if (n < 0) {
            int err = errno;
            if (err == EAGAIN || err == EWOULDBLOCK) {
                if (!w) { lx_fdw_block(e->fd, 2); continue; }
                e->wid = lx_fdw_register(e->fd, 2, w);
                e->st = 1;
                return 1;
            }
            e->st = 2; e->have_result = 1;
            if (r) { r->tag = 1; r->u.Err.f0 = lx_net_err("UnixSocket send_with_fd", err); lx_gc_wb_region(r, sizeof(*r)); }
            return 0;
        }
        if (n == 0) {
            e->st = 2; e->have_result = 1;
            if (r) { r->tag = 1; r->u.Err.f0 = lx_net_lit("UnixSocket: 对端已关闭"); lx_gc_wb_region(r, sizeof(*r)); }
            return 0;
        }
        if (!e->fd_sent) e->fd_sent = 1;
        e->off += (int64_t)n;
    }
#endif
}
void lx_anet_unix_dgram_send_fd_cancel(void *envv) {
    lx_anet_unix_dgram_send_fd_env *e = (lx_anet_unix_dgram_send_fd_env *)envv;
    if (e->wid) { lx_fdw_cancel(e->wid); e->wid = 0; }
    if (e->st != 2) { e->st = 2; e->have_result = 0; }
}
int lx_anet_unix_dgram_send_fd_poll(void *envv, void *ret, void *w) {
    lx_anet_unix_dgram_send_fd_env *e = (lx_anet_unix_dgram_send_fd_env *)envv;
    lx_anet_res_unit *r = (lx_anet_res_unit *)ret;
    if (e->st == 2) {
        if (!e->have_result) {
            if (r) { r->tag = 1; r->u.Err.f0 = lx_net_lit("cancelled"); lx_gc_wb_region(r, sizeof(*r)); }
            e->have_result = 1;
        }
        return 0;
    }
    if (lx_check_cancelled()) {
        if (e->wid) { lx_fdw_cancel(e->wid); e->wid = 0; }
        e->st = 2; e->have_result = 1;
        if (r) { r->tag = 1; r->u.Err.f0 = lx_net_lit("cancelled"); lx_gc_wb_region(r, sizeof(*r)); }
        return 0;
    }
    if (e->fd < 0) {
        e->st = 2; e->have_result = 1;
        if (r) { r->tag = 1; r->u.Err.f0 = lx_net_lit("UnixDatagram: 无效句柄"); lx_gc_wb_region(r, sizeof(*r)); }
        return 0;
    }
#ifdef _WIN32
    e->st = 2; e->have_result = 1;
    if (r) { r->tag = 1; r->u.Err.f0 = lx_net_lit("UnixSocket: 当前平台不支持"); lx_gc_wb_region(r, sizeof(*r)); }
    return 0;
#else
    if (e->pass_fd < 0) {
        e->st = 2; e->have_result = 1;
        if (r) { r->tag = 1; r->u.Err.f0 = lx_net_lit("UnixSocket: 文件描述符已关闭"); lx_gc_wb_region(r, sizeof(*r)); }
        return 0;
    }
    if (e->len <= 0 || !e->data) {
        e->st = 2; e->have_result = 1;
        if (r) { r->tag = 1; r->u.Err.f0 = lx_net_lit("UnixSocket: 发送文件描述符时数据不能为空"); lx_gc_wb_region(r, sizeof(*r)); }
        return 0;
    }
    int sflags = MSG_DONTWAIT;
#ifdef MSG_NOSIGNAL
    sflags |= MSG_NOSIGNAL;
#endif
    struct sockaddr_un su;
    socklen_t sulen = 0;
    lx_str em = (lx_str){ NULL, 0 };
    if (e->path.len > 0 || (e->path.len == 0 && e->path.data != NULL)) {
        if (lx_net_unix_path(e->path, &su, &sulen, &em) != 0) {
            e->st = 2; e->have_result = 1;
            if (r) { r->tag = 1; r->u.Err.f0 = em; lx_gc_wb_region(r, sizeof(*r)); }
            return 0;
        }
    }
    for (;;) {
        if (e->st == 1) {
            if (e->wid) {
                if (!lx_fdw_consume(e->wid)) return 1;
                e->wid = 0;
            }
            e->st = 0;
        }
        struct iovec iov;
        iov.iov_base = (void *)e->data;
        iov.iov_len = (size_t)e->len;
        union { struct cmsghdr align; char buf[CMSG_SPACE(sizeof(int))]; } ctrl;
        memset(&ctrl, 0, sizeof ctrl);
        struct msghdr mh;
        memset(&mh, 0, sizeof mh);
        mh.msg_iov = &iov;
        mh.msg_iovlen = 1;
        mh.msg_control = ctrl.buf;
        mh.msg_controllen = sizeof ctrl.buf;
        mh.msg_name = (sulen > 0) ? (void *)&su : NULL;
        mh.msg_namelen = (sulen > 0) ? sulen : 0;
        struct cmsghdr *cm = CMSG_FIRSTHDR(&mh);
        cm->cmsg_level = SOL_SOCKET;
        cm->cmsg_type = SCM_RIGHTS;
        cm->cmsg_len = CMSG_LEN(sizeof(int));
        int rawf = (int)e->pass_fd;
        memcpy(CMSG_DATA(cm), &rawf, sizeof rawf);
        ssize_t n;
        do { n = sendmsg((int)e->fd, &mh, sflags); } while (n < 0 && errno == EINTR);
        if (n < 0) {
            int err = errno;
            if (err == EAGAIN || err == EWOULDBLOCK) {
                if (!w) { lx_fdw_block(e->fd, 2); continue; }
                e->wid = lx_fdw_register(e->fd, 2, w);
                e->st = 1;
                return 1;
            }
            e->st = 2; e->have_result = 1;
            if (r) { r->tag = 1; r->u.Err.f0 = lx_net_err("UnixDatagram send_with_fd", err); lx_gc_wb_region(r, sizeof(*r)); }
            return 0;
        }
        e->st = 2; e->have_result = 1;
        if (n != e->len) {
            if (r) { r->tag = 1; r->u.Err.f0 = lx_net_lit("UnixDatagram: 数据报发送不完整"); lx_gc_wb_region(r, sizeof(*r)); }
            return 0;
        }
        if (r) { r->tag = 0; lx_gc_wb_region(r, sizeof(*r)); }
        return 0;
    }
#endif
}
void lx_anet_unix_recv_fd_cancel(void *envv) {
    lx_anet_unix_recv_fd_env *e = (lx_anet_unix_recv_fd_env *)envv;
    if (e->wid) { lx_fdw_cancel(e->wid); e->wid = 0; }
    if (e->st != 2) { e->st = 2; e->have_result = 0; }
}
int lx_anet_unix_recv_fd_poll(void *envv, void *ret, void *w) {
    lx_anet_unix_recv_fd_env *e = (lx_anet_unix_recv_fd_env *)envv;
    lx_anet_res_vec_fd *r = (lx_anet_res_vec_fd *)ret;
    if (e->st == 2) {
        if (!e->have_result) {
            if (r) { r->tag = 1; r->u.Err.f0 = lx_net_lit("cancelled"); lx_gc_wb_region(r, sizeof(*r)); }
            e->have_result = 1;
        }
        return 0;
    }
    if (lx_check_cancelled()) {
        if (e->wid) { lx_fdw_cancel(e->wid); e->wid = 0; }
        e->st = 2; e->have_result = 1;
        if (r) { r->tag = 1; r->u.Err.f0 = lx_net_lit("cancelled"); lx_gc_wb_region(r, sizeof(*r)); }
        return 0;
    }
    if (e->fd < 0) {
        e->st = 2; e->have_result = 1;
        if (r) { r->tag = 1; r->u.Err.f0 = lx_net_lit("UnixSocket: 无效句柄"); lx_gc_wb_region(r, sizeof(*r)); }
        return 0;
    }
    if (e->max <= 0) {
        e->st = 2; e->have_result = 1;
        if (r) { r->tag = 1; r->u.Err.f0 = lx_net_lit("UnixSocket: max 必须大于 0"); lx_gc_wb_region(r, sizeof(*r)); }
        return 0;
    }
    if (e->max > 67108864) {
        e->st = 2; e->have_result = 1;
        if (r) { r->tag = 1; r->u.Err.f0 = lx_net_lit("UnixSocket: max 超过 64 MiB 上限"); lx_gc_wb_region(r, sizeof(*r)); }
        return 0;
    }
#ifdef _WIN32
    e->st = 2; e->have_result = 1;
    if (r) { r->tag = 1; r->u.Err.f0 = lx_net_lit("UnixSocket: 当前平台不支持"); lx_gc_wb_region(r, sizeof(*r)); }
    return 0;
#else
    for (;;) {
        if (e->st == 1) {
            if (e->wid) {
                if (!lx_fdw_consume(e->wid)) return 1;
                e->wid = 0;
            }
            e->st = 0;
        }
        char *buf = (char *)malloc((size_t)e->max);
        if (!buf) {
            e->st = 2; e->have_result = 1;
            if (r) { r->tag = 1; r->u.Err.f0 = lx_net_lit("UnixSocket: 内存不足"); lx_gc_wb_region(r, sizeof(*r)); }
            return 0;
        }
        ssize_t n;
        struct msghdr mh;
        union { struct cmsghdr align; char buf[CMSG_SPACE(sizeof(int) * 4)]; } ctrl;
        for (;;) {
            struct iovec iov;
            iov.iov_base = buf;
            iov.iov_len = (size_t)e->max;
            memset(&ctrl, 0, sizeof ctrl);
            memset(&mh, 0, sizeof mh);
            mh.msg_iov = &iov;
            mh.msg_iovlen = 1;
            mh.msg_control = ctrl.buf;
            mh.msg_controllen = sizeof ctrl.buf;
            n = recvmsg((int)e->fd, &mh, MSG_DONTWAIT);
            if (n < 0 && errno == EINTR) continue;
            break;
        }
        if (n < 0) {
            int err = errno;
            free(buf);
            if (err == EAGAIN || err == EWOULDBLOCK) {
                if (!w) { lx_fdw_block(e->fd, 1); continue; }
                e->wid = lx_fdw_register(e->fd, 1, w);
                e->st = 1;
                return 1;
            }
            e->st = 2; e->have_result = 1;
            if (r) { r->tag = 1; r->u.Err.f0 = lx_net_err("UnixSocket recv_with_fd", err); lx_gc_wb_region(r, sizeof(*r)); }
            return 0;
        }
        int got_fd = -1;
        lx_str em = (lx_str){ NULL, 0 };
        if (lx_net_unix_take_fd(&mh, &got_fd, &em) != 0) {
            free(buf);
            e->st = 2; e->have_result = 1;
            if (r) { r->tag = 1; r->u.Err.f0 = em; lx_gc_wb_region(r, sizeof(*r)); }
            return 0;
        }
        e->st = 2; e->have_result = 1;
        if (r) {
            r->tag = 0;
            r->u.Ok.f0.f0 = (lx_anet_vec_u8){ buf, (int64_t)n, e->max };
            r->u.Ok.f0.f1 = (int64_t)got_fd;
            lx_gc_wb_region(r, sizeof(*r));
        } else {
            close(got_fd);
            free(buf);
        }
        return 0;
    }
#endif
}
void lx_anet_unix_dgram_recv_fd_cancel(void *envv) {
    lx_anet_unix_dgram_recv_fd_env *e = (lx_anet_unix_dgram_recv_fd_env *)envv;
    if (e->wid) { lx_fdw_cancel(e->wid); e->wid = 0; }
    if (e->st != 2) { e->st = 2; e->have_result = 0; }
}
int lx_anet_unix_dgram_recv_fd_poll(void *envv, void *ret, void *w) {
    lx_anet_unix_dgram_recv_fd_env *e = (lx_anet_unix_dgram_recv_fd_env *)envv;
    lx_anet_res_tup2_fd *r = (lx_anet_res_tup2_fd *)ret;
    if (e->st == 2) {
        if (!e->have_result) {
            if (r) { r->tag = 1; r->u.Err.f0 = lx_net_lit("cancelled"); lx_gc_wb_region(r, sizeof(*r)); }
            e->have_result = 1;
        }
        return 0;
    }
    if (lx_check_cancelled()) {
        if (e->wid) { lx_fdw_cancel(e->wid); e->wid = 0; }
        e->st = 2; e->have_result = 1;
        if (r) { r->tag = 1; r->u.Err.f0 = lx_net_lit("cancelled"); lx_gc_wb_region(r, sizeof(*r)); }
        return 0;
    }
    if (e->fd < 0) {
        e->st = 2; e->have_result = 1;
        if (r) { r->tag = 1; r->u.Err.f0 = lx_net_lit("UnixDatagram: 无效句柄"); lx_gc_wb_region(r, sizeof(*r)); }
        return 0;
    }
    if (e->max <= 0) {
        e->st = 2; e->have_result = 1;
        if (r) { r->tag = 1; r->u.Err.f0 = lx_net_lit("UnixDatagram: max 必须大于 0"); lx_gc_wb_region(r, sizeof(*r)); }
        return 0;
    }
#ifdef _WIN32
    e->st = 2; e->have_result = 1;
    if (r) { r->tag = 1; r->u.Err.f0 = lx_net_lit("UnixSocket: 当前平台不支持"); lx_gc_wb_region(r, sizeof(*r)); }
    return 0;
#else
    if (e->max < 0 || (uint64_t)e->max > (uint64_t)((size_t)-1) - 1) {
        e->st = 2; e->have_result = 1;
        if (r) { r->tag = 1; r->u.Err.f0 = lx_net_lit("UnixDatagram: 内存不足"); lx_gc_wb_region(r, sizeof(*r)); }
        return 0;
    }
    for (;;) {
        if (e->st == 1) {
            if (e->wid) {
                if (!lx_fdw_consume(e->wid)) return 1;
                e->wid = 0;
            }
            e->st = 0;
        }
        char *tmp = (char *)malloc((size_t)e->max + 1);
        if (!tmp) {
            e->st = 2; e->have_result = 1;
            if (r) { r->tag = 1; r->u.Err.f0 = lx_net_lit("UnixDatagram: 内存不足"); lx_gc_wb_region(r, sizeof(*r)); }
            return 0;
        }
        ssize_t n;
        struct sockaddr_un from;
        socklen_t fromlen = (socklen_t)sizeof from;
        struct msghdr mh;
        union { struct cmsghdr align; char buf[CMSG_SPACE(sizeof(int) * 4)]; } ctrl;
        for (;;) {
            memset(&from, 0, sizeof from);
            fromlen = (socklen_t)sizeof from;
            struct iovec iov;
            iov.iov_base = tmp;
            iov.iov_len = (size_t)e->max + 1;
            memset(&ctrl, 0, sizeof ctrl);
            memset(&mh, 0, sizeof mh);
            mh.msg_iov = &iov;
            mh.msg_iovlen = 1;
            mh.msg_control = ctrl.buf;
            mh.msg_controllen = sizeof ctrl.buf;
            mh.msg_name = e->with_from ? (void *)&from : NULL;
            mh.msg_namelen = e->with_from ? fromlen : 0;
            n = recvmsg((int)e->fd, &mh, MSG_DONTWAIT);
            if (n < 0 && errno == EINTR) continue;
            break;
        }
        if (n < 0) {
            int err = errno;
            free(tmp);
            if (err == EAGAIN || err == EWOULDBLOCK) {
                if (!w) { lx_fdw_block(e->fd, 1); continue; }
                e->wid = lx_fdw_register(e->fd, 1, w);
                e->st = 1;
                return 1;
            }
            e->st = 2; e->have_result = 1;
            if (r) { r->tag = 1; r->u.Err.f0 = lx_net_err("UnixDatagram recv_with_fd", err); lx_gc_wb_region(r, sizeof(*r)); }
            return 0;
        }
        if (n > e->max) {
            int got_fd = -1;
            lx_str ignored = (lx_str){ NULL, 0 };
            if (lx_net_unix_take_fd(&mh, &got_fd, &ignored) == 0 && got_fd >= 0) close(got_fd);
            free(tmp);
            e->st = 2; e->have_result = 1;
            if (r) { r->tag = 1; r->u.Err.f0 = lx_net_lit("UnixDatagram: 数据报超过 max 字节"); lx_gc_wb_region(r, sizeof(*r)); }
            return 0;
        }
        int got_fd = -1;
        lx_str em = (lx_str){ NULL, 0 };
        if (lx_net_unix_take_fd(&mh, &got_fd, &em) != 0) {
            free(tmp);
            e->st = 2; e->have_result = 1;
            if (r) { r->tag = 1; r->u.Err.f0 = em; lx_gc_wb_region(r, sizeof(*r)); }
            return 0;
        }
        char *buf = NULL;
        if (n > 0) {
            buf = (char *)malloc((size_t)n);
            if (!buf) {
                close(got_fd);
                free(tmp);
                e->st = 2; e->have_result = 1;
                if (r) { r->tag = 1; r->u.Err.f0 = lx_net_lit("UnixDatagram: 内存不足"); lx_gc_wb_region(r, sizeof(*r)); }
                return 0;
            }
            memcpy(buf, tmp, (size_t)n);
        }
        free(tmp);
        lx_str peer = (lx_str){ NULL, 0 };
        if (e->with_from) {
            fromlen = mh.msg_namelen;
            size_t off = (size_t)offsetof(struct sockaddr_un, sun_path);
            if (from.sun_family == AF_UNIX && (size_t)fromlen > off) {
                size_t avail = (size_t)fromlen - off;
                if (avail > sizeof(from.sun_path)) avail = sizeof(from.sun_path);
                if (avail > 0 && from.sun_path[0] == '\0') {
                    size_t nlen = avail > 1 ? avail - 1 : 0;
                    char pb[sizeof(from.sun_path) + 1];
                    pb[0] = '@';
                    if (nlen > 0) memcpy(pb + 1, from.sun_path + 1, nlen);
                    peer = lx_net_strdup(pb, (int64_t)(nlen + 1));
                } else {
                    size_t plen = 0;
                    while (plen < avail && from.sun_path[plen] != '\0') plen++;
                    if (plen > 0) peer = lx_net_strdup(from.sun_path, (int64_t)plen);
                }
            }
        }
        e->st = 2; e->have_result = 1;
        if (r) {
            r->tag = 0;
            r->u.Ok.f0.f0 = (lx_anet_vec_u8){ buf, (int64_t)n, (int64_t)n };
            r->u.Ok.f0.f1 = peer;
            r->u.Ok.f0.f2 = (int64_t)got_fd;
            lx_gc_wb_region(r, sizeof(*r));
        } else {
            close(got_fd);
            free(buf);
        }
        return 0;
    }
#endif
}
void lx_anet_res_cancel(lx_anet_res_env *r) {
    if (r->job) { lx_dns_job_detach(r->job); r->job = NULL; }
    if (r->addrs) { free(r->addrs); r->addrs = NULL; r->naddrs = 0; }
}
void lx_anet_res_fail(lx_anet_res_env *r, lx_str msg) {
    r->err = msg;
    lx_gc_wb_region((void *)&r->err, sizeof(r->err));
    r->resolved = 3;
}
int32_t lx_anet_res_step(lx_anet_res_env *r, void *w, int32_t *waiting) {
    *waiting = 0;
    for (;;) {
        if (r->resolved == 3) return 0;
        if (r->resolved == 2) return 0;
        if (r->resolved == 0) {
            if (r->host.len <= 0) { lx_anet_res_fail(r, lx_net_lit("地址解析: 主机为空")); return 0; }
            lx_dns_addr *addrs = NULL;
            int32_t n = 0;
            int32_t lit = lx_dns_literal(r->host, r->port, &addrs, &n);
            if (lit == 2) { lx_anet_res_fail(r, lx_net_lit("地址解析: 内存不足")); return 0; }
            if (lit == 0) { r->addrs = addrs; r->naddrs = n; r->resolved = 2; return 0; }
            if (w) {
                lx_dns_job *job = lx_dns_submit(r->host, r->port);
                if (job) {
                    r->job = job;
                    r->resolved = 1;
                    if (lx_dns_job_attach(job, w)) { *waiting = 1; return 1; }
                    continue;
                }
            }
            char *h = lx_dns_cstr(r->host);
            if (!h) { lx_anet_res_fail(r, lx_net_lit("地址解析: 内存不足")); return 0; }
            char portbuf[16];
            snprintf(portbuf, sizeof portbuf, "%d", (int)r->port);
            int32_t gai = 0, oom = 0;
            int32_t rr = lx_dns_resolve_cstr(h, portbuf, &addrs, &n, &gai, &oom);
            free(h);
            if (rr == 2 || oom) { lx_anet_res_fail(r, lx_net_lit("地址解析: 内存不足")); return 0; }
            if (rr != 0) {
                lx_str msg;
#ifdef _WIN32
                msg = lx_net_err_win("地址解析", gai);
#else
                msg = lx_net_detail("地址解析", gai_strerror(gai));
#endif
                lx_anet_res_fail(r, msg);
                return 0;
            }
            r->addrs = addrs;
            r->naddrs = n;
            r->resolved = 2;
            return 0;
        }
        /* resolved == 1：等待 DNS job 完成 */
        lx_dns_job *job = r->job;
        if (!job) { lx_anet_res_fail(r, lx_net_lit("地址解析: 内部状态错误")); return 0; }
        lx_dns_addr *addrs = NULL;
        int32_t n = 0, gai = 0, oom = 0;
        if (!lx_dns_job_take(job, &addrs, &n, &gai, &oom)) {
            if (w) {
                if (lx_dns_job_attach(job, w)) { *waiting = 1; return 1; }
            } else {
                lx_dns_job_wait(job);
            }
            continue;
        }
        r->job = NULL;
        free(job);
        if (oom) { lx_anet_res_fail(r, lx_net_lit("地址解析: 内存不足")); return 0; }
        if (gai != 0) {
            lx_str msg;
#ifdef _WIN32
            msg = lx_net_err_win("地址解析", gai);
#else
            msg = lx_net_detail("地址解析", gai_strerror(gai));
#endif
            lx_anet_res_fail(r, msg);
            return 0;
        }
        r->addrs = addrs;
        r->naddrs = n;
        r->resolved = 2;
        return 0;
    }
}
int32_t lx_anet_udp_setnb(int64_t fd, lx_str *msg) {
#ifdef _WIN32
    u_long nb = 1;
    if (ioctlsocket((SOCKET)(uintptr_t)fd, FIONBIO, &nb) != 0) {
        *msg = lx_net_err_win("set_nonblocking", WSAGetLastError());
        return 2;
    }
#else
    int fl = fcntl((int)fd, F_GETFL, 0);
    if (fl < 0 || fcntl((int)fd, F_SETFL, fl | O_NONBLOCK) != 0) {
        *msg = lx_net_err("set_nonblocking", errno);
        return 2;
    }
#endif
    return 0;
}
void lx_anet_udp_close_fd(int64_t fd) {
#ifdef _WIN32
    closesocket((SOCKET)(uintptr_t)fd);
#else
    close((int)fd);
#endif
}
int32_t lx_anet_udp_socket(lx_dns_addr *a, int64_t *out_fd, lx_str *msg) {
    int64_t fd = -1;
#ifdef _WIN32
    SOCKET s = socket(a->family, SOCK_DGRAM, IPPROTO_UDP);
    if (s == INVALID_SOCKET) { *msg = lx_net_err_win("udp socket", WSAGetLastError()); return 2; }
    fd = (int64_t)(uintptr_t)s;
#else
    int s = socket(a->family, SOCK_DGRAM, IPPROTO_UDP);
    if (s < 0) { *msg = lx_net_err("udp socket", errno); return 2; }
    fd = (int64_t)s;
#endif
    if (lx_anet_udp_setnb(fd, msg) != 0) { lx_anet_udp_close_fd(fd); return 2; }
    *out_fd = fd;
    return 0;
}
int32_t lx_anet_udp_send_once(int64_t fd, const char *data, int64_t len, lx_str *msg) {
    const char *p = data ? data : "";
#ifdef _WIN32
    for (;;) {
        int n = send((SOCKET)(uintptr_t)fd, p, (int)len, 0);
        if (n == SOCKET_ERROR) {
            int e = WSAGetLastError();
            if (e == WSAEINTR) continue;
            if (e == WSAEWOULDBLOCK || e == WSAEINPROGRESS) return 1;
            *msg = lx_net_err_win("udp_send", e);
            return 2;
        }
        if (n != len) { *msg = lx_net_lit("udp_send: 数据报发送不完整"); return 2; }
        return 0;
    }
#else
    for (;;) {
        ssize_t n = send((int)fd, p, (size_t)len, 0);
        if (n < 0) {
            int e = errno;
            if (e == EINTR) continue;
            if (e == EAGAIN || e == EWOULDBLOCK) return 1;
            if (e == EPIPE) { *msg = lx_net_lit("udp_send: 连接已关闭"); return 2; }
            *msg = lx_net_err("udp_send", e);
            return 2;
        }
        if (n != len) { *msg = lx_net_lit("udp_send: 数据报发送不完整"); return 2; }
        return 0;
    }
#endif
}
int32_t lx_anet_udp_sendto_once(int64_t fd, const char *data, int64_t len, const struct sockaddr *sa, int32_t salen, lx_str *msg) {
    const char *p = data ? data : "";
#ifdef _WIN32
    for (;;) {
        int n = sendto((SOCKET)(uintptr_t)fd, p, (int)len, 0, sa, salen);
        if (n == SOCKET_ERROR) {
            int e = WSAGetLastError();
            if (e == WSAEINTR) continue;
            if (e == WSAEWOULDBLOCK || e == WSAEINPROGRESS) return 1;
            *msg = lx_net_err_win("udp_send", e);
            return 2;
        }
        if (n != len) { *msg = lx_net_lit("udp_send: 数据报发送不完整"); return 2; }
        return 0;
    }
#else
    for (;;) {
        ssize_t n = sendto((int)fd, p, (size_t)len, 0, sa, (socklen_t)salen);
        if (n < 0) {
            int e = errno;
            if (e == EINTR) continue;
            if (e == EAGAIN || e == EWOULDBLOCK) return 1;
            *msg = lx_net_err("udp_send", e);
            return 2;
        }
        if (n != len) { *msg = lx_net_lit("udp_send: 数据报发送不完整"); return 2; }
        return 0;
    }
#endif
}
int32_t lx_anet_udp_recv_once(int64_t fd, int64_t max, char **out, int64_t *out_len, lx_str *out_host, int32_t *out_port, int32_t with_from, lx_str *msg) {
    *out = NULL; *out_len = 0;
    if (fd < 0) { *msg = lx_net_lit("UdpSocket: 无效句柄"); return 2; }
    if (max <= 0) { *msg = lx_net_lit("UdpSocket: max 必须大于 0"); return 2; }
    int64_t lim = max > 65535 ? 65535 : max;
    char *tmp = (char *)malloc(65536);
    if (!tmp) { *msg = lx_net_lit("udp_recv: 内存不足"); return 2; }
    for (;;) {
        struct sockaddr_storage from;
#ifdef _WIN32
        int fromlen = (int)sizeof from;
        int n;
#else
        socklen_t fromlen = (socklen_t)sizeof from;
        ssize_t n;
#endif
        memset(&from, 0, sizeof from);
#ifdef _WIN32
        if (with_from) n = recvfrom((SOCKET)(uintptr_t)fd, tmp, 65536, 0, (struct sockaddr *)&from, &fromlen);
        else n = recv((SOCKET)(uintptr_t)fd, tmp, 65536, 0);
        if (n == SOCKET_ERROR) {
            int e = WSAGetLastError();
            if (e == WSAEINTR) continue;
            free(tmp);
            if (e == WSAEWOULDBLOCK || e == WSAEINPROGRESS) return 1;
            *msg = lx_net_err_win("udp_recv", e);
            return 2;
        }
#else
        if (with_from) n = recvfrom((int)fd, tmp, 65536, 0, (struct sockaddr *)&from, &fromlen);
        else n = recv((int)fd, tmp, 65536, 0);
        if (n < 0) {
            int e = errno;
            if (e == EINTR) continue;
            free(tmp);
            if (e == EAGAIN || e == EWOULDBLOCK) return 1;
            *msg = lx_net_err("udp_recv", e);
            return 2;
        }
#endif
        if (n > lim) {
            free(tmp);
            *msg = lx_net_lit("UdpSocket: 数据报超过 max 字节");
            return 2;
        }
        if (with_from) {
            char hbuf[128];
            hbuf[0] = '\0';
            int ok = 0;
            if (from.ss_family == AF_INET) {
                if (inet_ntop(AF_INET, &((struct sockaddr_in *)&from)->sin_addr, hbuf, (socklen_t)sizeof hbuf)) {
                    *out_port = (int32_t)ntohs(((struct sockaddr_in *)&from)->sin_port);
                    ok = 1;
                }
            } else if (from.ss_family == AF_INET6) {
                if (inet_ntop(AF_INET6, &((struct sockaddr_in6 *)&from)->sin6_addr, hbuf, (socklen_t)sizeof hbuf)) {
                    *out_port = (int32_t)ntohs(((struct sockaddr_in6 *)&from)->sin6_port);
                    ok = 1;
                }
            }
            if (!ok) { free(tmp); *msg = lx_net_lit("udp_recv_from: 不支持的地址族"); return 2; }
            *out_host = lx_net_strdup(hbuf, (int64_t)strlen(hbuf));
        }
        if (n > 0) {
            char *buf = (char *)malloc((size_t)n);
            if (!buf) { free(tmp); *msg = lx_net_lit("udp_recv: 内存不足"); return 2; }
            memcpy(buf, tmp, (size_t)n);
            *out = buf;
            *out_len = (int64_t)n;
        }
        free(tmp);
        return 0;
    }
}
void lx_anet_udp_fill_recv_err(void *ret, int32_t with_from, lx_str msg) {
    if (with_from) {
        lx_anet_res_tup *r = (lx_anet_res_tup *)ret;
        if (r) { r->tag = 1; r->u.Err.f0 = msg; lx_gc_wb_region(r, sizeof(*r)); }
    } else {
        lx_anet_res_vec *r = (lx_anet_res_vec *)ret;
        if (r) { r->tag = 1; r->u.Err.f0 = msg; lx_gc_wb_region(r, sizeof(*r)); }
    }
}
int lx_anet_apply_reuse_opts(int64_t fd, int32_t reuse_addr, int32_t reuse_port, lx_str *msg) {
#ifdef _WIN32
    if (reuse_port) { *msg = lx_net_lit("reuse_port: 当前平台不支持"); return 0; }
    if (reuse_addr) {
        int one = 1;
        if (setsockopt((SOCKET)(uintptr_t)fd, SOL_SOCKET, SO_REUSEADDR, (const char *)&one, (int)sizeof one) != 0) {
            *msg = lx_net_err_win("socket option", WSAGetLastError());
            return 0;
        }
    }
#else
    if (reuse_addr) {
        int one = 1;
        if (setsockopt((int)fd, SOL_SOCKET, SO_REUSEADDR, &one, (socklen_t)sizeof one) != 0) {
            *msg = lx_net_err("socket option", errno);
            return 0;
        }
    }
    if (reuse_port) {
#ifdef SO_REUSEPORT
        int one = 1;
        if (setsockopt((int)fd, SOL_SOCKET, SO_REUSEPORT, &one, (socklen_t)sizeof one) != 0) {
            *msg = lx_net_err("socket option", errno);
            return 0;
        }
#else
        *msg = lx_net_lit("reuse_port: 当前平台不支持");
        return 0;
#endif
    }
#endif
    return 1;
}
void lx_anet_udp_bind_cancel(void *envv) {
    lx_anet_udp_bind_env *e = (lx_anet_udp_bind_env *)envv;
    lx_anet_res_cancel(&e->res);
    if (e->st != 2) { e->st = 2; e->have_result = 0; }
}
int lx_anet_udp_bind_poll(void *envv, void *ret, void *w) {
    lx_anet_udp_bind_env *e = (lx_anet_udp_bind_env *)envv;
    lx_anet_res_i64 *r = (lx_anet_res_i64 *)ret;
    if (e->st == 2) {
        if (!e->have_result) {
            if (r) { r->tag = 1; r->u.Err.f0 = lx_net_lit("cancelled"); lx_gc_wb_region(r, sizeof(*r)); }
            e->have_result = 1;
        }
        return 0;
    }
    if (lx_check_cancelled()) {
        lx_anet_res_cancel(&e->res);
        e->st = 2; e->have_result = 1;
        if (r) { r->tag = 1; r->u.Err.f0 = lx_net_lit("cancelled"); lx_gc_wb_region(r, sizeof(*r)); }
        return 0;
    }
    if (e->res.resolved == 0) {
        if (e->res.port < 0 || e->res.port > 65535) {
            lx_anet_res_fail(&e->res, lx_net_lit("udp_bind: 端口必须在 0..65535"));
        } else if (e->res.host.len <= 0) {
            e->res.host = lx_net_lit("0.0.0.0");
            lx_gc_wb_region((void *)&e->res.host, sizeof(e->res.host));
        }
    }
    int32_t waiting = 0;
    lx_anet_res_step(&e->res, w, &waiting);
    if (waiting) return 1;
    if (e->res.resolved == 3) {
        e->st = 2; e->have_result = 1;
        if (r) { r->tag = 1; r->u.Err.f0 = e->res.err; lx_gc_wb_region(r, sizeof(*r)); }
        lx_anet_res_cancel(&e->res);
        return 0;
    }
    lx_str last = lx_net_lit("udp_bind: 绑定失败");
    for (int32_t i = 0; i < e->res.naddrs; i++) {
        lx_dns_addr *a = &e->res.addrs[i];
        int64_t fd = -1;
        lx_str msg = (lx_str){ NULL, 0 };
        if (lx_anet_udp_socket(a, &fd, &msg) != 0) { last = msg; continue; }
        lx_str omsg = (lx_str){ NULL, 0 };
        if (!lx_anet_apply_reuse_opts(fd, e->reuse_addr, e->reuse_port, &omsg)) {
            last = omsg;
            lx_anet_udp_close_fd(fd);
            break;
        }
        int br;
#ifdef _WIN32
        br = bind((SOCKET)(uintptr_t)fd, (struct sockaddr *)&a->ss, (int)a->len);
        if (br != 0) last = lx_net_err_win("udp_bind", WSAGetLastError());
#else
        br = bind((int)fd, (struct sockaddr *)&a->ss, a->len);
        if (br != 0) last = lx_net_err("udp_bind", errno);
#endif
        if (br == 0) {
            lx_anet_res_cancel(&e->res);
            e->st = 2; e->have_result = 1;
            if (r) { r->tag = 0; r->u.Ok.f0 = fd; lx_gc_wb_region(r, sizeof(*r)); }
            return 0;
        }
        lx_anet_udp_close_fd(fd);
    }
    lx_anet_res_cancel(&e->res);
    e->st = 2; e->have_result = 1;
    if (r) { r->tag = 1; r->u.Err.f0 = last; lx_gc_wb_region(r, sizeof(*r)); }
    return 0;
}
void lx_anet_udp_connect_cancel(void *envv) {
    lx_anet_udp_connect_env *e = (lx_anet_udp_connect_env *)envv;
    lx_anet_res_cancel(&e->res);
    if (e->wid) { lx_fdw_cancel(e->wid); e->wid = 0; }
    if (e->st == 1 && e->fd >= 0) { lx_anet_udp_close_fd(e->fd); e->fd = -1; }
    if (e->st != 2) { e->st = 2; e->have_result = 0; }
}
int lx_anet_udp_connect_poll(void *envv, void *ret, void *w) {
    lx_anet_udp_connect_env *e = (lx_anet_udp_connect_env *)envv;
    lx_anet_res_i64 *r = (lx_anet_res_i64 *)ret;
    if (e->st == 2) {
        if (!e->have_result) {
            if (r) { r->tag = 1; r->u.Err.f0 = lx_net_lit("cancelled"); lx_gc_wb_region(r, sizeof(*r)); }
            e->have_result = 1;
        }
        return 0;
    }
    if (lx_check_cancelled()) {
        lx_anet_res_cancel(&e->res);
        if (e->wid) { lx_fdw_cancel(e->wid); e->wid = 0; }
        if (e->st == 1 && e->fd >= 0) { lx_anet_udp_close_fd(e->fd); e->fd = -1; }
        e->st = 2; e->have_result = 1;
        if (r) { r->tag = 1; r->u.Err.f0 = lx_net_lit("cancelled"); lx_gc_wb_region(r, sizeof(*r)); }
        return 0;
    }
    if (e->res.resolved == 0) {
        if (e->res.port <= 0 || e->res.port > 65535) {
            lx_anet_res_fail(&e->res, lx_net_lit("udp_connect: 端口必须在 1..65535"));
        }
    }
    for (;;) {
        if (e->st == 0) {
            int32_t waiting = 0;
            lx_anet_res_step(&e->res, w, &waiting);
            if (waiting) return 1;
            if (e->res.resolved == 3) {
                e->st = 2; e->have_result = 1;
                if (r) { r->tag = 1; r->u.Err.f0 = e->res.err; lx_gc_wb_region(r, sizeof(*r)); }
                lx_anet_res_cancel(&e->res);
                return 0;
            }
            e->next_idx = 0;
            e->st = 4;
        }
        if (e->st == 1) {
            if (e->wid) {
                if (!lx_fdw_consume(e->wid)) return 1;
                e->wid = 0;
            }
            lx_str msg = (lx_str){ NULL, 0 };
            int32_t fr = lx_anet_connect_finish(e->fd, &msg);
            if (fr == 0) {
                int64_t fd = e->fd;
                e->fd = -1;
                lx_anet_res_cancel(&e->res);
                e->st = 2; e->have_result = 1;
                if (r) { r->tag = 0; r->u.Ok.f0 = fd; lx_gc_wb_region(r, sizeof(*r)); }
                return 0;
            }
            lx_anet_udp_close_fd(e->fd);
            e->fd = -1;
            e->next_idx++;
            e->st = 4;
        }
        if (e->st == 4) {
            lx_str last = lx_net_lit("udp_connect: 连接失败");
            int32_t pending = 0;
            while (e->next_idx < e->res.naddrs) {
                lx_dns_addr *a = &e->res.addrs[e->next_idx];
                int64_t fd = -1;
                lx_str msg = (lx_str){ NULL, 0 };
                if (lx_anet_udp_socket(a, &fd, &msg) != 0) { last = msg; e->next_idx++; continue; }
                int cr;
#ifdef _WIN32
                cr = connect((SOCKET)(uintptr_t)fd, (struct sockaddr *)&a->ss, (int)a->len);
                if (cr == 0) {
                    lx_anet_res_cancel(&e->res);
                    e->st = 2; e->have_result = 1;
                    if (r) { r->tag = 0; r->u.Ok.f0 = fd; lx_gc_wb_region(r, sizeof(*r)); }
                    return 0;
                }
                {
                    int ce = WSAGetLastError();
                    if (ce == WSAEWOULDBLOCK || ce == WSAEINPROGRESS) pending = 1;
                    else { last = lx_net_err_win("udp_connect", ce); lx_anet_udp_close_fd(fd); e->next_idx++; continue; }
                }
#else
                cr = connect((int)fd, (struct sockaddr *)&a->ss, a->len);
                if (cr == 0) {
                    lx_anet_res_cancel(&e->res);
                    e->st = 2; e->have_result = 1;
                    if (r) { r->tag = 0; r->u.Ok.f0 = fd; lx_gc_wb_region(r, sizeof(*r)); }
                    return 0;
                }
                {
                    int ce = errno;
                    if (ce == EINPROGRESS || ce == EWOULDBLOCK) pending = 1;
                    else { last = lx_net_err("udp_connect", ce); lx_anet_udp_close_fd(fd); e->next_idx++; continue; }
                }
#endif
                e->fd = fd;
                if (!w) {
                    lx_fdw_block(fd, 2);
                    lx_str fmsg = (lx_str){ NULL, 0 };
                    if (lx_anet_connect_finish(fd, &fmsg) == 0) {
                        int64_t ofd = e->fd;
                        e->fd = -1;
                        lx_anet_res_cancel(&e->res);
                        e->st = 2; e->have_result = 1;
                        if (r) { r->tag = 0; r->u.Ok.f0 = ofd; lx_gc_wb_region(r, sizeof(*r)); }
                        return 0;
                    }
                    last = fmsg;
                    lx_anet_udp_close_fd(fd);
                    e->fd = -1;
                    e->next_idx++;
                    pending = 0;
                    continue;
                }
                e->wid = lx_fdw_register(fd, 2, w);
                e->st = 1;
                return 1;
            }
            (void)pending;
            lx_anet_res_cancel(&e->res);
            e->st = 2; e->have_result = 1;
            if (r) { r->tag = 1; r->u.Err.f0 = last; lx_gc_wb_region(r, sizeof(*r)); }
            return 0;
        }
    }
}
void lx_anet_udp_send_cancel(void *envv) {
    lx_anet_udp_send_env *e = (lx_anet_udp_send_env *)envv;
    if (e->wid) { lx_fdw_cancel(e->wid); e->wid = 0; }
    if (e->st != 2) { e->st = 2; e->have_result = 0; }
}
int lx_anet_udp_send_poll(void *envv, void *ret, void *w) {
    lx_anet_udp_send_env *e = (lx_anet_udp_send_env *)envv;
    lx_anet_res_unit *r = (lx_anet_res_unit *)ret;
    if (e->st == 2) {
        if (!e->have_result) {
            if (r) { r->tag = 1; r->u.Err.f0 = lx_net_lit("cancelled"); lx_gc_wb_region(r, sizeof(*r)); }
            e->have_result = 1;
        }
        return 0;
    }
    if (lx_check_cancelled()) {
        if (e->wid) { lx_fdw_cancel(e->wid); e->wid = 0; }
        e->st = 2; e->have_result = 1;
        if (r) { r->tag = 1; r->u.Err.f0 = lx_net_lit("cancelled"); lx_gc_wb_region(r, sizeof(*r)); }
        return 0;
    }
    if (e->len < 0 || e->len > 65507) {
        e->st = 2; e->have_result = 1;
        if (r) { r->tag = 1; r->u.Err.f0 = lx_net_lit("UdpSocket: 数据报超过 65507 字节"); lx_gc_wb_region(r, sizeof(*r)); }
        return 0;
    }
    for (;;) {
        if (e->st == 1) {
            if (e->wid) {
                if (!lx_fdw_consume(e->wid)) return 1;
                e->wid = 0;
            }
            e->st = 0;
        }
        lx_str msg = (lx_str){ NULL, 0 };
        int32_t rc = lx_anet_udp_send_once(e->fd, e->data, e->len, &msg);
        if (rc == 0) {
            e->st = 2; e->have_result = 1;
            if (r) { r->tag = 0; lx_gc_wb_region(r, sizeof(*r)); }
            return 0;
        }
        if (rc == 2) {
            e->st = 2; e->have_result = 1;
            if (r) { r->tag = 1; r->u.Err.f0 = msg; lx_gc_wb_region(r, sizeof(*r)); }
            return 0;
        }
        if (!w) { lx_fdw_block(e->fd, 2); continue; }
        e->wid = lx_fdw_register(e->fd, 2, w);
        e->st = 1;
        return 1;
    }
}
void lx_anet_udp_send_to_cancel(void *envv) {
    lx_anet_udp_send_to_env *e = (lx_anet_udp_send_to_env *)envv;
    lx_anet_res_cancel(&e->res);
    if (e->wid) { lx_fdw_cancel(e->wid); e->wid = 0; }
    if (e->st != 2) { e->st = 2; e->have_result = 0; }
}
int lx_anet_udp_send_to_poll(void *envv, void *ret, void *w) {
    lx_anet_udp_send_to_env *e = (lx_anet_udp_send_to_env *)envv;
    lx_anet_res_unit *r = (lx_anet_res_unit *)ret;
    if (e->st == 2) {
        if (!e->have_result) {
            if (r) { r->tag = 1; r->u.Err.f0 = lx_net_lit("cancelled"); lx_gc_wb_region(r, sizeof(*r)); }
            e->have_result = 1;
        }
        return 0;
    }
    if (lx_check_cancelled()) {
        lx_anet_res_cancel(&e->res);
        if (e->wid) { lx_fdw_cancel(e->wid); e->wid = 0; }
        e->st = 2; e->have_result = 1;
        if (r) { r->tag = 1; r->u.Err.f0 = lx_net_lit("cancelled"); lx_gc_wb_region(r, sizeof(*r)); }
        return 0;
    }
    if (e->len < 0 || e->len > 65507) {
        e->st = 2; e->have_result = 1;
        if (r) { r->tag = 1; r->u.Err.f0 = lx_net_lit("UdpSocket: 数据报超过 65507 字节"); lx_gc_wb_region(r, sizeof(*r)); }
        return 0;
    }
    if (e->st == 0 && e->res.resolved == 0) {
        if (e->res.port <= 0 || e->res.port > 65535) {
            lx_anet_res_fail(&e->res, lx_net_lit("udp_send: 端口必须在 1..65535"));
        }
    }
    for (;;) {
        if (e->st == 0 && e->res.resolved != 2) {
            int32_t waiting = 0;
            lx_anet_res_step(&e->res, w, &waiting);
            if (waiting) return 1;
            if (e->res.resolved == 3) {
                e->st = 2; e->have_result = 1;
                if (r) { r->tag = 1; r->u.Err.f0 = e->res.err; lx_gc_wb_region(r, sizeof(*r)); }
                lx_anet_res_cancel(&e->res);
                return 0;
            }
        }
        if (e->st == 1) {
            if (e->wid) {
                if (!lx_fdw_consume(e->wid)) return 1;
                e->wid = 0;
            }
            e->st = 0;
        }
        lx_str last = lx_net_lit("udp_send: 发送失败");
        while (e->next_idx < e->res.naddrs) {
            lx_dns_addr *a = &e->res.addrs[e->next_idx];
            lx_str msg = (lx_str){ NULL, 0 };
            int32_t rc = lx_anet_udp_sendto_once(e->fd, e->data, e->len, (struct sockaddr *)&a->ss, a->len, &msg);
            if (rc == 0) {
                lx_anet_res_cancel(&e->res);
                e->st = 2; e->have_result = 1;
                if (r) { r->tag = 0; lx_gc_wb_region(r, sizeof(*r)); }
                return 0;
            }
            if (rc == 2) {
                last = msg;
                e->next_idx++;
                continue;
            }
            if (!w) { lx_fdw_block(e->fd, 2); continue; }
            e->wid = lx_fdw_register(e->fd, 2, w);
            e->st = 1;
            return 1;
        }
        lx_anet_res_cancel(&e->res);
        e->st = 2; e->have_result = 1;
        if (r) { r->tag = 1; r->u.Err.f0 = last; lx_gc_wb_region(r, sizeof(*r)); }
        return 0;
    }
}
void lx_anet_udp_recv_cancel(void *envv) {
    lx_anet_udp_recv_env *e = (lx_anet_udp_recv_env *)envv;
    if (e->wid) { lx_fdw_cancel(e->wid); e->wid = 0; }
    if (e->st != 2) { e->st = 2; e->have_result = 0; }
}
int lx_anet_udp_recv_poll(void *envv, void *ret, void *w) {
    lx_anet_udp_recv_env *e = (lx_anet_udp_recv_env *)envv;
    if (e->st == 2) {
        if (!e->have_result) {
            lx_anet_udp_fill_recv_err(ret, e->with_from, lx_net_lit("cancelled"));
            e->have_result = 1;
        }
        return 0;
    }
    if (lx_check_cancelled()) {
        if (e->wid) { lx_fdw_cancel(e->wid); e->wid = 0; }
        e->st = 2; e->have_result = 1;
        lx_anet_udp_fill_recv_err(ret, e->with_from, lx_net_lit("cancelled"));
        return 0;
    }
    if (e->max <= 0) {
        e->st = 2; e->have_result = 1;
        lx_anet_udp_fill_recv_err(ret, e->with_from, lx_net_lit("UdpSocket: max 必须大于 0"));
        return 0;
    }
    for (;;) {
        if (e->st == 1) {
            if (e->wid) {
                if (!lx_fdw_consume(e->wid)) return 1;
                e->wid = 0;
            }
            e->st = 0;
        }
        char *buf = NULL;
        int64_t n = 0;
        lx_str host = (lx_str){ NULL, 0 };
        int32_t port = 0;
        lx_str msg = (lx_str){ NULL, 0 };
        int32_t rc = lx_anet_udp_recv_once(e->fd, e->max, &buf, &n, &host, &port, e->with_from, &msg);
        if (rc == 0) {
            e->st = 2; e->have_result = 1;
            if (e->with_from) {
                lx_anet_res_tup *r = (lx_anet_res_tup *)ret;
                if (r) {
                    r->tag = 0;
                    r->u.Ok.f0.f0 = (lx_anet_vec_u8){ buf, n, n };
                    r->u.Ok.f0.f1 = host;
                    r->u.Ok.f0.f2 = port;
                    lx_gc_wb_region(r, sizeof(*r));
                }
            } else {
                lx_anet_res_vec *r = (lx_anet_res_vec *)ret;
                if (r) {
                    r->tag = 0;
                    r->u.Ok.f0 = (lx_anet_vec_u8){ buf, n, n };
                    lx_gc_wb_region(r, sizeof(*r));
                }
            }
            return 0;
        }
        if (rc == 2) {
            e->st = 2; e->have_result = 1;
            lx_anet_udp_fill_recv_err(ret, e->with_from, msg);
            return 0;
        }
        if (!w) { lx_fdw_block(e->fd, 1); continue; }
        e->wid = lx_fdw_register(e->fd, 1, w);
        e->st = 1;
        return 1;
    }
}
int64_t lx_anet_chunked_end(const char *buf, int64_t len) {
    int64_t pos = 0;
    for (;;) {
        int64_t line_end = -1;
        for (int64_t i = pos; i + 1 < len; i++) {
            if (buf[i] == '\r' && buf[i + 1] == '\n') { line_end = i; break; }
        }
        if (line_end < 0) return -1;
        int64_t lt = pos, rt = line_end;
        while (lt < rt && (buf[lt] == ' ' || buf[lt] == '\t')) lt++;
        while (rt > lt && (buf[rt - 1] == ' ' || buf[rt - 1] == '\t')) rt--;
        int64_t size = 0;
        int digits = 0;
        for (int64_t k = lt; k < rt; k++) {
            char c = buf[k];
            if (c == ';') break;
            int d;
            if (c >= '0' && c <= '9') d = c - '0';
            else if (c >= 'a' && c <= 'f') d = c - 'a' + 10;
            else if (c >= 'A' && c <= 'F') d = c - 'A' + 10;
            else if (c == ' ' || c == '\t') {
                /* 大小后有空白：其后只允许 ; 扩展或到行尾 */
                for (int64_t q = k; q < rt; q++) {
                    if (buf[q] == ';') break;
                    if (buf[q] != ' ' && buf[q] != '\t') return -2;
                }
                break;
            } else return -2;
            size = size * 16 + d;
            if (size > 67108864) return -2;
            digits++;
        }
        if (digits == 0) return -2;
        pos = line_end + 2;
        if (size == 0) {
            for (;;) {
                int64_t te = -1;
                for (int64_t j = pos; j + 1 < len; j++) {
                    if (buf[j] == '\r' && buf[j + 1] == '\n') { te = j; break; }
                }
                if (te < 0) return -1;
                if (te == pos) return te + 2;
                pos = te + 2;
            }
        }
        if (pos + size + 2 > len) return -1;
        if (buf[pos + size] != '\r' || buf[pos + size + 1] != '\n') return -2;
        pos += size + 2;
    }
}
int lx_anet_read_append(lx_anet_read_env *e, const char *data, int64_t n) {
    if (n <= 0) return 1;
    if (e->len + n > e->cap) {
        int64_t nc = e->cap > 0 ? e->cap : 64;
        while (nc < e->len + n) nc *= 2;
        char *grown = (char *)malloc((size_t)nc);
        if (!grown) return 0;
        if (e->len > 0) memcpy(grown, e->buf, (size_t)e->len);
        free(e->buf);
        e->buf = grown;
        e->cap = nc;
    }
    memcpy(e->buf + e->len, data, (size_t)n);
    e->len += n;
    return 1;
}
int lx_anet_read_prefix(lx_anet_read_env *e, const char *data, int64_t len) {
    e->buf = NULL; e->len = 0; e->cap = 0;
    if (len <= 0) return 1;
    return lx_anet_read_append(e, data, len);
}
int lx_anet_read_has_needle(const char *buf, int64_t len, lx_str needle) {
    if (needle.len <= 0 || len < needle.len) return 0;
    int64_t last = len - needle.len;
    for (int64_t i = 0; i <= last; i++) {
        if (buf[i] == needle.data[0] && memcmp(buf + i, needle.data, (size_t)needle.len) == 0) return 1;
    }
    return 0;
}
void lx_anet_read_fail(lx_anet_read_env *e, void *ret, lx_str msg) {
    free(e->buf);
    e->buf = NULL; e->len = 0; e->cap = 0;
    e->st = 2; e->have_result = 1;
    lx_anet_res_vec *r = (lx_anet_res_vec *)ret;
    if (r) { r->tag = 1; r->u.Err.f0 = msg; lx_gc_wb_region(r, sizeof(*r)); }
}
void lx_anet_read_ok(lx_anet_read_env *e, void *ret) {
    lx_anet_res_vec *r = (lx_anet_res_vec *)ret;
    if (r) {
        r->tag = 0;
        r->u.Ok.f0.data = e->buf;
        r->u.Ok.f0.len = e->len;
        r->u.Ok.f0.cap = e->cap;
        lx_gc_wb_region(r, sizeof(*r));
    }
    e->buf = NULL; e->len = 0; e->cap = 0;
    e->st = 2; e->have_result = 1;
}
void lx_anet_read_cancel(void *envv) {
    lx_anet_read_env *e = (lx_anet_read_env *)envv;
    if (e->wid) { lx_fdw_cancel(e->wid); e->wid = 0; }
    free(e->buf);
    e->buf = NULL; e->len = 0; e->cap = 0;
    if (e->st != 2) { e->st = 2; e->have_result = 0; }
}
int lx_anet_read_poll(void *envv, void *ret, void *w) {
    lx_anet_read_env *e = (lx_anet_read_env *)envv;
    if (e->st == 2) {
        if (!e->have_result) {
            lx_anet_res_vec *r = (lx_anet_res_vec *)ret;
            if (r) { r->tag = 1; r->u.Err.f0 = lx_net_lit("cancelled"); lx_gc_wb_region(r, sizeof(*r)); }
            e->have_result = 1;
        }
        return 0;
    }
    if (lx_check_cancelled()) {
        if (e->wid) { lx_fdw_cancel(e->wid); e->wid = 0; }
        lx_anet_read_fail(e, ret, lx_net_lit("cancelled"));
        return 0;
    }
    if (e->fd < 0) {
        lx_anet_read_fail(e, ret, lx_net_lit("recv: 无效句柄"));
        return 0;
    }
    for (;;) {
        if (e->st == 1) {
            if (e->wid) {
                if (!lx_fdw_consume(e->wid)) return 1;
                e->wid = 0;
            }
            e->st = 0;
        }
        if (e->mode == 4 && e->len > 0) {
            if (e->len > e->want) { lx_anet_read_fail(e, ret, lx_net_lit("recv_chunked: 超过上限")); return 0; }
            int64_t cend0 = lx_anet_chunked_end(e->buf, e->len);
            if (cend0 >= 0 || cend0 == -2) { lx_anet_read_ok(e, ret); return 0; }
        }
        int64_t chunk = 8192;
        if (e->mode == 3) {
            if (e->want >= 0) {
                int64_t rem = e->want - e->len;
                if (rem <= 0) { lx_anet_read_ok(e, ret); return 0; }
                if (rem < chunk) chunk = rem;
            } else {
                if (e->limit < 0) { lx_anet_read_fail(e, ret, lx_net_lit("recv_body: 上限不能为负")); return 0; }
                if (e->len > e->limit) { lx_anet_read_fail(e, ret, lx_net_lit("recv_body: 超过上限")); return 0; }
                if (e->len >= e->limit) chunk = 1;
                else {
                    int64_t rem = e->limit - e->len;
                    if (rem < chunk) chunk = rem;
                }
            }
        } else if (e->mode == 1) {
            if (e->want < 0) { lx_anet_read_fail(e, ret, lx_net_lit("recv_exact: 长度不能为负")); return 0; }
            int64_t rem = e->want - e->len;
            if (rem <= 0) { lx_anet_read_ok(e, ret); return 0; }
            if (rem < chunk) chunk = rem;
        } else if (e->mode == 2) {
            if (e->want < 0) { lx_anet_read_fail(e, ret, lx_net_lit("recv_all: 上限不能为负")); return 0; }
            if (e->len >= e->want) chunk = 1; /* 到上限后再读 1 字节判断 EOF */
            else {
                int64_t rem = e->want - e->len;
                if (rem < chunk) chunk = rem;
            }
        } else if (e->mode == 4) {
            if (e->want < 0) { lx_anet_read_fail(e, ret, lx_net_lit("recv_chunked: 上限不能为负")); return 0; }
            if (e->len > e->want) { lx_anet_read_fail(e, ret, lx_net_lit("recv_chunked: 超过上限")); return 0; }
            if (e->len >= e->want) chunk = 1; /* 到上限后再读 1 字节判断是否还有数据 */
            else {
                int64_t rem = e->want - e->len;
                if (rem < chunk) chunk = rem;
            }
        } else {
            if (e->needle.len <= 0) { lx_anet_read_fail(e, ret, lx_net_lit("recv_until: 分隔符为空")); return 0; }
            if (e->want < 0) { lx_anet_read_fail(e, ret, lx_net_lit("recv_until: 上限不能为负")); return 0; }
            if (e->len > e->want) { lx_anet_read_fail(e, ret, lx_net_lit("recv_until: 超过上限")); return 0; }
            int64_t rem = e->want - e->len + 1;
            if (rem < chunk) chunk = rem;
        }
        char *tmp = NULL;
        int64_t n = 0;
        int32_t evt = 1;
        lx_str msg = (lx_str){ NULL, 0 };
        int32_t rc = lx_anet_recv_once(e->fd, e->tls, chunk, &tmp, &n, &evt, &msg);
        if (rc == 1) {
            if (!w) { lx_fdw_block(e->fd, evt); continue; }
            e->st = 1;
            e->wid = lx_fdw_register(e->fd, evt, w);
            return 1;
        }
        if (rc == 2) { free(tmp); lx_anet_read_fail(e, ret, msg); return 0; }
        if (n <= 0) {
            /* EOF：exact 返回已读部分（核心层负责报“响应体不完整”），其它模式返回已读全部 */
            free(tmp);
            lx_anet_read_ok(e, ret);
            return 0;
        }
        if (e->mode == 2 && e->len + n > e->want) {
            free(tmp); lx_anet_read_fail(e, ret, lx_net_lit("recv_all: 超过上限")); return 0;
        }
        if (e->mode == 0 && e->len + n > e->want) {
            free(tmp); lx_anet_read_fail(e, ret, lx_net_lit("recv_until: 超过上限")); return 0;
        }
        if (!lx_anet_read_append(e, tmp, n)) {
            free(tmp); lx_anet_read_fail(e, ret, lx_net_lit("recv: 内存不足")); return 0;
        }
        free(tmp);
        if (e->mode == 3) {
            if (e->want >= 0) {
                if (e->len >= e->want) {
                    e->len = e->want;
                    lx_anet_read_ok(e, ret); return 0;
                }
            } else if (e->len > e->limit) {
                lx_anet_read_fail(e, ret, lx_net_lit("recv_body: 超过上限")); return 0;
            }
        }
        if (e->mode == 1 && e->len >= e->want) { lx_anet_read_ok(e, ret); return 0; }
        if (e->mode == 4) {
            if (e->len > e->want) { lx_anet_read_fail(e, ret, lx_net_lit("recv_chunked: 超过上限")); return 0; }
            int64_t cend = lx_anet_chunked_end(e->buf, e->len);
            if (cend >= 0 || cend == -2) { lx_anet_read_ok(e, ret); return 0; }
        }
        if (e->mode == 0 && lx_anet_read_has_needle(e->buf, e->len, e->needle)) {
            lx_anet_read_ok(e, ret); return 0;
        }
    }
}
lx_tls_api lx_tls;
pthread_mutex_t lx_tls_mtx = PTHREAD_MUTEX_INITIALIZER;
int lx_tls_ok = 0;
int lx_tls_ca_env_bad = 0;
const char *lx_tls_init_err = NULL;
void lx_tls_missing_panic(void) {
    lx_panic_raise(lx_net_lit(
        "TLS 依赖缺失：未找到 OpenSSL 运行时库（libssl/libcrypto）。\n"
        "https:// 与 TLS 功能需要 OpenSSL 1.1/3.x/4.x，请先安装：\n"
        "  macOS (Homebrew): brew install openssl@3（或 openssl@4）\n"
        "  Ubuntu/Debian:    sudo apt-get install -y libssl3（旧版可用 libssl1.1 或 libssl-dev）\n"
        "  Fedora/RHEL:      sudo dnf install -y openssl-libs\n"
        "  Windows:          winget install ShiningLight.OpenSSL.Light\n"
        "                    （或 MSYS2: pacman -S mingw-w64-x86_64-openssl）\n"
        "也可设置 LX_TLS_LIB_PATH 指向 libssl/libcrypto 所在目录。"));
}
void *lx_tls_open_one(const char *path) {
#ifdef _WIN32
    return (void *)LoadLibraryA(path);
#else
    return dlopen(path, RTLD_NOW | RTLD_LOCAL);
#endif
}
void lx_tls_close_one(void *h) {
    if (!h) return;
#ifdef _WIN32
    FreeLibrary((HMODULE)h);
#else
    dlclose(h);
#endif
}
void *lx_tls_sym_one(void *h, const char *name) {
    if (!h) return NULL;
#ifdef _WIN32
    return (void *)GetProcAddress((HMODULE)h, name);
#else
    return dlsym(h, name);
#endif
}
void *lx_tls_open_any(const char *const *names, int n) {
    const char *dir = getenv("LX_TLS_LIB_PATH");
    int only_dir = dir && dir[0] != '\0';
    if (only_dir) {
        char buf[1024];
        int i = 0;
        for (; i < n; i++) {
            const char *nm = names[i];
            if (nm[0] == '/') continue;
            size_t dn = strlen(dir);
            size_t nn = strlen(nm);
            if (dn + nn + 2 > sizeof buf) continue;
            memcpy(buf, dir + 0, dn);
            buf[dn] = '/';
            memcpy(buf + dn + 1, nm, nn + 1);
            void *h = lx_tls_open_one(buf);
            if (h) return h;
        }
        return NULL;
    }
    int i = 0;
    for (; i < n; i++) {
        void *h = lx_tls_open_one(names[i]);
        if (h) return h;
    }
    return NULL;
}
void *lx_tls_open_ssl_lib(void) {
#ifdef _WIN32
    static const char *const names[] = {
        "libssl-3-x64.dll", "libssl-3.dll", "libssl-1_1-x64.dll", "libssl-1_1.dll", "libssl.dll"
    };
#elif defined(__APPLE__)
    static const char *const names[] = {
        "/opt/homebrew/opt/openssl@3/lib/libssl.3.dylib",
        "/usr/local/opt/openssl@3/lib/libssl.3.dylib",
        "/opt/homebrew/opt/openssl@4/lib/libssl.4.dylib",
        "/usr/local/opt/openssl@4/lib/libssl.4.dylib",
        "/opt/homebrew/lib/libssl.3.dylib",
        "/usr/local/lib/libssl.3.dylib",
        "/opt/homebrew/lib/libssl.4.dylib",
        "/usr/local/lib/libssl.4.dylib",
        "libssl.3.dylib", "libssl.4.dylib", "libssl.1.1.dylib", "libssl.dylib"
    };
#else
    static const char *const names[] = {"libssl.so.3", "libssl.so.1.1", "libssl.so"};
#endif
    return lx_tls_open_any(names, (int)(sizeof names / sizeof names[0]));
}
void *lx_tls_open_crypto_lib(void) {
#ifdef _WIN32
    static const char *const names[] = {
        "libcrypto-3-x64.dll", "libcrypto-3.dll", "libcrypto-1_1-x64.dll", "libcrypto-1_1.dll", "libcrypto.dll"
    };
#elif defined(__APPLE__)
    static const char *const names[] = {
        "/opt/homebrew/opt/openssl@3/lib/libcrypto.3.dylib",
        "/usr/local/opt/openssl@3/lib/libcrypto.3.dylib",
        "/opt/homebrew/opt/openssl@4/lib/libcrypto.4.dylib",
        "/usr/local/opt/openssl@4/lib/libcrypto.4.dylib",
        "/opt/homebrew/lib/libcrypto.3.dylib",
        "/usr/local/lib/libcrypto.3.dylib",
        "/opt/homebrew/lib/libcrypto.4.dylib",
        "/usr/local/lib/libcrypto.4.dylib",
        "libcrypto.3.dylib", "libcrypto.4.dylib", "libcrypto.1.1.dylib", "libcrypto.dylib"
    };
#else
    static const char *const names[] = {"libcrypto.so.3", "libcrypto.so.1.1", "libcrypto.so"};
#endif
    return lx_tls_open_any(names, (int)(sizeof names / sizeof names[0]));
}
int lx_tls_take_sym(void *sslh, void *cryh, const char *name, void *dst, size_t n) {
    void *p = lx_tls_sym_one(sslh, name);
    if (!p) p = lx_tls_sym_one(cryh, name);
    if (!p) return 0;
    memcpy(dst, &p, n);
    return 1;
}
int lx_tls_take_sym2(void *sslh, void *cryh, const char *n1, const char *n2, void *dst, size_t n) {
    void *p = lx_tls_sym_one(sslh, n1);
    if (!p) p = lx_tls_sym_one(cryh, n1);
    if (!p) p = lx_tls_sym_one(sslh, n2);
    if (!p) p = lx_tls_sym_one(cryh, n2);
    if (!p) return 0;
    memcpy(dst, &p, n);
    return 1;
}
int lx_tls_resolve_all(void *sslh, void *cryh) {
    LX_TLS_TAKE(TLS_client_method, "TLS_client_method");
    LX_TLS_TAKE(TLS_server_method, "TLS_server_method");
    LX_TLS_TAKE(SSL_CTX_new, "SSL_CTX_new");
    LX_TLS_TAKE(SSL_CTX_free, "SSL_CTX_free");
    LX_TLS_TAKE(SSL_CTX_set_verify, "SSL_CTX_set_verify");
    LX_TLS_TAKE(SSL_CTX_set_default_verify_paths, "SSL_CTX_set_default_verify_paths");
    LX_TLS_TAKE(SSL_CTX_load_verify_locations, "SSL_CTX_load_verify_locations");
    LX_TLS_TAKE(SSL_CTX_ctrl, "SSL_CTX_ctrl");
    LX_TLS_TAKE(SSL_CTX_use_certificate_chain_file, "SSL_CTX_use_certificate_chain_file");
    LX_TLS_TAKE(SSL_CTX_use_PrivateKey_file, "SSL_CTX_use_PrivateKey_file");
    LX_TLS_TAKE(SSL_CTX_check_private_key, "SSL_CTX_check_private_key");
    LX_TLS_TAKE(SSL_new, "SSL_new");
    LX_TLS_TAKE(SSL_free, "SSL_free");
    LX_TLS_TAKE(SSL_set_fd, "SSL_set_fd");
    LX_TLS_TAKE(SSL_use_certificate_chain_file, "SSL_use_certificate_chain_file");
    LX_TLS_TAKE(SSL_use_PrivateKey_file, "SSL_use_PrivateKey_file");
    LX_TLS_TAKE(SSL_check_private_key, "SSL_check_private_key");
    LX_TLS_TAKE(SSL_ctrl, "SSL_ctrl");
    LX_TLS_TAKE(SSL_connect, "SSL_connect");
    LX_TLS_TAKE(SSL_accept, "SSL_accept");
    LX_TLS_TAKE(SSL_read, "SSL_read");
    LX_TLS_TAKE(SSL_write, "SSL_write");
    LX_TLS_TAKE(SSL_shutdown, "SSL_shutdown");
    LX_TLS_TAKE(SSL_get_error, "SSL_get_error");
    LX_TLS_TAKE(SSL_get_verify_result, "SSL_get_verify_result");
    LX_TLS_TAKE(SSL_get0_param, "SSL_get0_param");
    LX_TLS_TAKE(SSL_set1_host, "SSL_set1_host");
    LX_TLS_TAKE(SSL_set_alpn_protos, "SSL_set_alpn_protos");
    LX_TLS_TAKE(SSL_get0_alpn_selected, "SSL_get0_alpn_selected");
    LX_TLS_TAKE(SSL_CTX_set_alpn_select_cb, "SSL_CTX_set_alpn_select_cb");
    LX_TLS_TAKE2(SSL_get1_peer_certificate, "SSL_get1_peer_certificate", "SSL_get_peer_certificate");
    LX_TLS_TAKE(X509_get_subject_name, "X509_get_subject_name");
    LX_TLS_TAKE(X509_NAME_oneline, "X509_NAME_oneline");
    LX_TLS_TAKE(X509_free, "X509_free");
    LX_TLS_TAKE(CRYPTO_free, "CRYPTO_free");
    LX_TLS_TAKE(X509_VERIFY_PARAM_set1_ip_asc, "X509_VERIFY_PARAM_set1_ip_asc");
    LX_TLS_TAKE(ERR_get_error, "ERR_get_error");
    LX_TLS_TAKE(ERR_peek_error, "ERR_peek_error");
    LX_TLS_TAKE(ERR_clear_error, "ERR_clear_error");
    LX_TLS_TAKE(ERR_error_string_n, "ERR_error_string_n");
    LX_TLS_TAKE(X509_verify_cert_error_string, "X509_verify_cert_error_string");
    return 1;
}
int lx_tls_ensure(void) {
    pthread_mutex_lock(&lx_tls_mtx);
    if (lx_tls_ok != 0) {
        int st = lx_tls_ok;
        pthread_mutex_unlock(&lx_tls_mtx);
        return st > 0;
    }
    void *sslh = lx_tls_open_ssl_lib();
    void *cryh = sslh ? lx_tls_open_crypto_lib() : NULL;
    if (!sslh || !cryh) {
        lx_tls_close_one(sslh);
        lx_tls_close_one(cryh);
        lx_tls_ok = -1;
        pthread_mutex_unlock(&lx_tls_mtx);
        lx_tls_missing_panic();
        return 0;
    }
    lx_tls.ssl_handle = sslh;
    lx_tls.crypto_handle = cryh;
    if (!lx_tls_resolve_all(sslh, cryh)) {
        lx_tls_close_one(sslh);
        lx_tls_close_one(cryh);
        lx_tls.ssl_handle = NULL;
        lx_tls.crypto_handle = NULL;
        lx_tls_ok = -1;
        pthread_mutex_unlock(&lx_tls_mtx);
        lx_tls_missing_panic();
        return 0;
    }
    lx_tls_ok = 1;
    lx_tls_init_err = NULL;
    void *ctx = lx_tls.SSL_CTX_new(lx_tls.TLS_client_method());
    if (!ctx) {
        lx_tls_ok = -2;
        lx_tls_init_err = "TLS 初始化失败：无法创建 SSL_CTX";
        pthread_mutex_unlock(&lx_tls_mtx);
        return 0;
    }
    lx_tls.ctx = ctx;
    lx_tls.SSL_CTX_ctrl(ctx, 123, 0x0303, NULL);
    lx_tls.SSL_CTX_set_verify(ctx, 1, NULL);
    lx_tls.SSL_CTX_set_default_verify_paths(ctx);
    static const char *const ca_paths[] = {
        "/etc/ssl/cert.pem",
        "/etc/ssl/certs/ca-certificates.crt",
        "/etc/pki/tls/certs/ca-bundle.crt",
        "/opt/homebrew/etc/openssl@3/cert.pem",
        "/opt/homebrew/etc/openssl@4/cert.pem",
        "/opt/homebrew/etc/ca-certificates/cert.pem",
        "/usr/local/etc/openssl@3/cert.pem",
        "/usr/local/etc/openssl@4/cert.pem"
    };
    int ci = 0;
    for (; ci < (int)(sizeof ca_paths / sizeof ca_paths[0]); ci++) {
        lx_tls.SSL_CTX_load_verify_locations(ctx, ca_paths[ci], NULL);
    }
    const char *caf = getenv("LX_TLS_CA_FILE");
    if (caf && caf[0] != '\0') {
        if (lx_tls.SSL_CTX_load_verify_locations(ctx, caf, NULL) != 1) lx_tls_ca_env_bad = 1;
    }
    pthread_mutex_unlock(&lx_tls_mtx);
    return 1;
}
int lx_tls_last_timeout(void) {
#ifdef _WIN32
    int e = WSAGetLastError();
    return e == WSAETIMEDOUT || e == WSAEWOULDBLOCK;
#else
    int e = errno;
    return e == EAGAIN || e == EWOULDBLOCK || e == ETIMEDOUT;
#endif
}
int lx_tls_fd_has_timeout(int64_t fd) {
#ifdef _WIN32
    DWORD tv = 0;
    int len = (int)sizeof tv;
    if (getsockopt((SOCKET)(uintptr_t)fd, SOL_SOCKET, SO_RCVTIMEO, (char *)&tv, &len) == 0) return tv > 0;
    return 0;
#else
    struct timeval tv;
    socklen_t len = (socklen_t)sizeof tv;
    if (getsockopt((int)fd, SOL_SOCKET, SO_RCVTIMEO, &tv, &len) == 0) return tv.tv_sec > 0 || tv.tv_usec > 0;
    return 0;
#endif
}
lx_str lx_tls_ssl_err(const char *what) {
    unsigned long e = lx_tls.ERR_get_error ? lx_tls.ERR_get_error() : 0;
    if (e) {
        char buf[256];
        buf[0] = '\0';
        lx_tls.ERR_error_string_n(e, buf, sizeof buf);
        return lx_net_detail(what, buf);
    }
    return lx_net_lit(what);
}
lx_tls_sess *lx_tls_sess_of(int64_t handle) {
    if (handle == 0) return NULL;
    return (lx_tls_sess *)(uintptr_t)handle;
}
char *lx_tls_dup_cstr(lx_str s) {
    char *p = (char *)malloc((size_t)s.len + 1);
    if (!p) return NULL;
    if (s.len > 0 && s.data) memcpy(p, s.data, (size_t)s.len);
    p[s.len] = '\0';
    return p;
}
int lx_tls_err_has(const char *needle) {
    unsigned long e = lx_tls.ERR_peek_error();
    if (!e) return 0;
    char buf[256];
    buf[0] = '\0';
    lx_tls.ERR_error_string_n(e, buf, sizeof buf);
    return strstr(buf, needle) != NULL;
}
int lx_tls_key_mismatch_err(void) {
    return lx_tls_err_has("key values mismatch") || lx_tls_err_has("KEY_VALUES_MISMATCH");
}
int64_t lx_tls_session_open_ex2(int64_t fd, lx_str host, int32_t want_h2, lx_str cert, lx_str key, lx_str *msg) {
    if (fd < 0) { *msg = lx_net_lit("tls: 无效连接句柄"); return 0; }
    if (host.len <= 0) { *msg = lx_net_lit("tls: 主机名为空"); return 0; }
    if (!lx_tls_ensure()) {
        if (lx_tls_ca_env_bad) {
            *msg = lx_net_lit("TLS 初始化失败：无法加载 LX_TLS_CA_FILE 指定的 CA 文件");
        } else if (lx_tls_init_err) {
            *msg = lx_net_lit(lx_tls_init_err);
        } else {
            *msg = lx_net_lit("TLS 初始化失败");
        }
        return 0;
    }
    if (lx_tls_ca_env_bad) {
        *msg = lx_net_lit("TLS 初始化失败：无法加载 LX_TLS_CA_FILE 指定的 CA 文件");
        return 0;
    }
    int32_t use_cert = (cert.len > 0 || key.len > 0);
    if (use_cert) {
        if (cert.len <= 0) { *msg = lx_net_lit("TLS 客户端证书路径为空"); return 0; }
        if (key.len <= 0) { *msg = lx_net_lit("TLS 客户端私钥路径为空"); return 0; }
    }
    char *hc = lx_tls_dup_cstr(host);
    if (!hc) { *msg = lx_net_lit("tls: 内存不足"); return 0; }
    char *cc = use_cert ? lx_tls_dup_cstr(cert) : NULL;
    char *kc = use_cert ? lx_tls_dup_cstr(key) : NULL;
    if (use_cert && (!cc || !kc)) {
        free(hc); free(cc); free(kc);
        *msg = lx_net_lit("tls: 内存不足");
        return 0;
    }
    void *ssl = lx_tls.SSL_new(lx_tls.ctx);
    if (!ssl) {
        free(hc); free(cc); free(kc);
        *msg = lx_net_lit("tls: 无法创建 SSL 会话");
        return 0;
    }
    if (use_cert) {
        lx_tls.ERR_clear_error();
        if (lx_tls.SSL_use_certificate_chain_file(ssl, cc) != 1) {
            lx_str em = lx_tls_ssl_err("TLS 客户端证书加载失败");
            lx_tls.SSL_free(ssl); free(hc); free(cc); free(kc);
            *msg = em; return 0;
        }
        lx_tls.ERR_clear_error();
        if (lx_tls.SSL_use_PrivateKey_file(ssl, kc, 1) != 1) {
            lx_str em = lx_tls_key_mismatch_err() ? lx_net_lit("TLS 客户端私钥与证书不匹配") : lx_tls_ssl_err("TLS 客户端私钥加载失败");
            lx_tls.SSL_free(ssl); free(hc); free(cc); free(kc);
            *msg = em; return 0;
        }
        lx_tls.ERR_clear_error();
        if (lx_tls.SSL_check_private_key(ssl) != 1) {
            lx_str em = lx_net_lit("TLS 客户端私钥与证书不匹配");
            lx_tls.SSL_free(ssl); free(hc); free(cc); free(kc);
            *msg = em; return 0;
        }
    }
    int is_ip = 0;
    void *param = lx_tls.SSL_get0_param(ssl);
    if (param) is_ip = lx_tls.X509_VERIFY_PARAM_set1_ip_asc(param, hc);
    if (!is_ip) {
        if (lx_tls.SSL_set1_host(ssl, hc) != 1) {
            lx_tls.SSL_free(ssl); free(hc); free(cc); free(kc);
            *msg = lx_net_lit("tls: 无法设置主机名校验");
            return 0;
        }
        lx_tls.SSL_ctrl(ssl, 55, 0, hc);
    }
    if (lx_tls.SSL_set_fd(ssl, (int)fd) != 1) {
        lx_tls.SSL_free(ssl); free(hc); free(cc); free(kc);
        *msg = lx_net_lit("tls: 绑定连接失败");
        return 0;
    }
    if (want_h2) {
        static const unsigned char alpn_h2[3] = { 2, 'h', '2' };
        if (lx_tls.SSL_set_alpn_protos(ssl, alpn_h2, 3) != 0) {
            lx_tls.SSL_free(ssl); free(hc); free(cc); free(kc);
            *msg = lx_net_lit("HTTP/2: 无法设置 ALPN h2");
            return 0;
        }
    }
    lx_tls_sess *s = (lx_tls_sess *)malloc(sizeof(lx_tls_sess));
    if (!s) {
        lx_tls.SSL_free(ssl); free(hc); free(cc); free(kc);
        *msg = lx_net_lit("tls: 内存不足");
        return 0;
    }
    s->ssl = ssl;
    s->fd = fd;
    s->handshaken = 0;
    s->shut = 0;
    s->want_h2 = want_h2;
    s->server = 0;
    lx_tls.ERR_clear_error();
    free(hc); free(cc); free(kc);
    return (int64_t)(uintptr_t)s;
}
int64_t lx_tls_session_open_ex(int64_t fd, lx_str host, int32_t want_h2, lx_str *msg) {
    lx_str empty = (lx_str){ NULL, 0 };
    return lx_tls_session_open_ex2(fd, host, want_h2, empty, empty, msg);
}
int64_t lx_tls_session_open(int64_t fd, lx_str host, lx_str *msg) {
    return lx_tls_session_open_ex(fd, host, 0, msg);
}
lx_tls_sctx *lx_tls_sctx_of(int64_t handle) {
    if (handle == 0) return NULL;
    return (lx_tls_sctx *)(uintptr_t)handle;
}
int lx_tls_alpn_select_cb(void *ssl, const unsigned char **out, unsigned char *outlen,
                                 const unsigned char *in, unsigned int inlen, void *arg) {
    (void)ssl;
    lx_tls_sctx *c = (lx_tls_sctx *)arg;
    if (!c || !c->alpn || c->alpn_len == 0 || !in || inlen == 0) return 3;
    const unsigned char *sp = c->alpn;
    const unsigned char *se = c->alpn + c->alpn_len;
    while (sp < se) {
        unsigned int sl = *sp++;
        if (sp + sl > se) break;
        const unsigned char *cp = in;
        const unsigned char *ce = in + inlen;
        while (cp < ce) {
            unsigned int cl = *cp++;
            if (cp + cl > ce) break;
            if (cl == sl && memcmp(cp, sp, sl) == 0) {
                *out = sp;
                *outlen = (unsigned char)sl;
                return 0;
            }
            cp += cl;
        }
        sp += sl;
    }
    return 3;
}
int32_t lx_tls_sctx_add_alpn(int64_t handle, lx_str proto, lx_str *msg) {
    lx_tls_sctx *c = lx_tls_sctx_of(handle);
    if (!c || !c->ctx) { *msg = lx_net_lit("tls: 无效服务端配置"); return 2; }
    if (proto.len <= 0) { *msg = lx_net_lit("TLS ALPN 协议不能为空"); return 2; }
    if (proto.len > 255) { *msg = lx_net_lit("TLS ALPN 协议过长"); return 2; }
    unsigned int old = c->alpn_len;
    if (old > 65535u - 1u - (unsigned int)proto.len) { *msg = lx_net_lit("TLS ALPN 协议列表过长"); return 2; }
    unsigned char *nb = (unsigned char *)realloc(c->alpn, (size_t)old + 1 + (size_t)proto.len);
    if (!nb) { *msg = lx_net_lit("tls: 内存不足"); return 2; }
    nb[old] = (unsigned char)proto.len;
    if (proto.data && proto.len > 0) memcpy(nb + old + 1, proto.data, (size_t)proto.len);
    c->alpn = nb;
    c->alpn_len = old + 1 + (unsigned int)proto.len;
    if (old == 0) lx_tls.SSL_CTX_set_alpn_select_cb(c->ctx, lx_tls_alpn_select_cb, c);
    return 0;
}
int64_t lx_tls_sctx_new(lx_str cert, lx_str key, int32_t client_auth, lx_str ca, lx_str *msg) {
    if (cert.len <= 0) { *msg = lx_net_lit("TLS 服务端证书路径为空"); return 0; }
    if (key.len <= 0) { *msg = lx_net_lit("TLS 服务端私钥路径为空"); return 0; }
    if (client_auth != 1 && client_auth != 2) client_auth = 0;
    if (client_auth != 0 && ca.len <= 0) { *msg = lx_net_lit("TLS 服务端 CA 路径为空"); return 0; }
    if (!lx_tls_ensure()) {
        if (lx_tls_init_err) *msg = lx_net_lit(lx_tls_init_err);
        else *msg = lx_net_lit("TLS 初始化失败");
        return 0;
    }
    char *cc = lx_tls_dup_cstr(cert);
    char *kc = lx_tls_dup_cstr(key);
    char *ac = client_auth != 0 ? lx_tls_dup_cstr(ca) : NULL;
    if (!cc || !kc || (client_auth != 0 && !ac)) {
        free(cc); free(kc); free(ac);
        *msg = lx_net_lit("tls: 内存不足");
        return 0;
    }
    void *ctx = lx_tls.SSL_CTX_new(lx_tls.TLS_server_method());
    if (!ctx) {
        lx_str em = lx_tls_ssl_err("TLS 服务端上下文创建失败");
        free(cc); free(kc); free(ac);
        *msg = em; return 0;
    }
    lx_tls.SSL_CTX_ctrl(ctx, 123, 0x0303, NULL);
    lx_tls.ERR_clear_error();
    if (lx_tls.SSL_CTX_use_certificate_chain_file(ctx, cc) != 1) {
        lx_str em = lx_tls_ssl_err("TLS 服务端证书加载失败");
        lx_tls.SSL_CTX_free(ctx); free(cc); free(kc); free(ac);
        *msg = em; return 0;
    }
    lx_tls.ERR_clear_error();
    if (lx_tls.SSL_CTX_use_PrivateKey_file(ctx, kc, 1) != 1) {
        lx_str em = lx_tls_key_mismatch_err() ? lx_net_lit("TLS 服务端私钥与证书不匹配") : lx_tls_ssl_err("TLS 服务端私钥加载失败");
        lx_tls.SSL_CTX_free(ctx); free(cc); free(kc); free(ac);
        *msg = em; return 0;
    }
    lx_tls.ERR_clear_error();
    if (lx_tls.SSL_CTX_check_private_key(ctx) != 1) {
        lx_str em = lx_net_lit("TLS 服务端私钥与证书不匹配");
        lx_tls.SSL_CTX_free(ctx); free(cc); free(kc); free(ac);
        *msg = em; return 0;
    }
    if (client_auth != 0) {
        lx_tls.ERR_clear_error();
        if (lx_tls.SSL_CTX_load_verify_locations(ctx, ac, NULL) != 1) {
            lx_str em = lx_tls_ssl_err("TLS 服务端 CA 加载失败");
            lx_tls.SSL_CTX_free(ctx); free(cc); free(kc); free(ac);
            *msg = em; return 0;
        }
        lx_tls.SSL_CTX_set_verify(ctx, client_auth == 2 ? 3 : 1, NULL);
    } else {
        lx_tls.SSL_CTX_set_verify(ctx, 0, NULL);
    }
    lx_tls_sctx *c = (lx_tls_sctx *)malloc(sizeof(lx_tls_sctx));
    if (!c) {
        lx_tls.SSL_CTX_free(ctx); free(cc); free(kc); free(ac);
        *msg = lx_net_lit("tls: 内存不足");
        return 0;
    }
    c->ctx = ctx;
    c->client_auth = client_auth;
    c->alpn = NULL;
    c->alpn_len = 0;
    lx_tls.ERR_clear_error();
    free(cc); free(kc); free(ac);
    return (int64_t)(uintptr_t)c;
}
int32_t lx_tls_sctx_close(int64_t handle, lx_str *msg) {
    (void)msg;
    lx_tls_sctx *c = lx_tls_sctx_of(handle);
    if (!c) return 0;
    if (c->ctx) lx_tls.SSL_CTX_free(c->ctx);
    free(c->alpn);
    free(c);
    return 0;
}
int64_t lx_tls_server_session_open(int64_t sctx_handle, int64_t fd, lx_str *msg) {
    lx_tls_sctx *c = lx_tls_sctx_of(sctx_handle);
    if (!c || !c->ctx) { *msg = lx_net_lit("tls: 无效服务端配置"); return 0; }
    if (fd < 0) { *msg = lx_net_lit("tls: 无效连接句柄"); return 0; }
    void *ssl = lx_tls.SSL_new(c->ctx);
    if (!ssl) { *msg = lx_net_lit("tls: 无法创建 SSL 会话"); return 0; }
    if (lx_tls.SSL_set_fd(ssl, (int)fd) != 1) {
        lx_tls.SSL_free(ssl);
        *msg = lx_net_lit("tls: 绑定连接失败");
        return 0;
    }
    lx_tls_sess *s = (lx_tls_sess *)malloc(sizeof(lx_tls_sess));
    if (!s) {
        lx_tls.SSL_free(ssl);
        *msg = lx_net_lit("tls: 内存不足");
        return 0;
    }
    s->ssl = ssl;
    s->fd = fd;
    s->handshaken = 0;
    s->shut = 0;
    s->want_h2 = 0;
    s->server = 1;
    lx_tls.ERR_clear_error();
    return (int64_t)(uintptr_t)s;
}
void lx_tls_session_free(int64_t handle);
int32_t lx_tls_connect_block(int64_t handle, lx_str *msg);
int32_t lx_tls_accept_block(int64_t sctx_handle, int64_t fd, int64_t timeout_ms, int64_t *out_handle, lx_str *msg) {
    *out_handle = 0;
    if (timeout_ms > 0) {
        int32_t trc = lx_net_set_timeout(fd, timeout_ms, msg);
        if (trc != 0) return trc;
    }
    int64_t h = lx_tls_server_session_open(sctx_handle, fd, msg);
    if (h == 0) return 2;
    int32_t rc = lx_tls_connect_block(h, msg);
    if (rc != 0) {
        lx_tls_session_free(h);
        return rc;
    }
    *out_handle = h;
    return 0;
}
void lx_tls_session_free(int64_t handle) {
    lx_tls_sess *s = lx_tls_sess_of(handle);
    if (!s) return;
    if (s->ssl) lx_tls.SSL_free(s->ssl);
    free(s);
}
int32_t lx_tls_handshake_step(int64_t handle, int32_t *out_evt, lx_str *msg) {
    *out_evt = 0;
    lx_tls_sess *s = lx_tls_sess_of(handle);
    if (!s || !s->ssl) { *msg = lx_net_lit("tls: 无效会话"); return 2; }
    lx_tls.ERR_clear_error();
    lx_gc_wait_block_begin();
    int rc = s->server ? lx_tls.SSL_accept(s->ssl) : lx_tls.SSL_connect(s->ssl);
    lx_gc_wait_block_end();
    if (rc == 1) {
        if (s->want_h2) {
            const unsigned char *sel = NULL;
            unsigned int sl = 0;
            lx_tls.SSL_get0_alpn_selected(s->ssl, &sel, &sl);
            if (!(sl == 2 && sel && sel[0] == 'h' && sel[1] == '2')) {
                *msg = lx_net_lit("HTTP/2: 服务器未通过 ALPN 协商 h2");
                return 2;
            }
        }
        s->handshaken = 1;
        return 0;
    }
    int err = lx_tls.SSL_get_error(s->ssl, rc);
    if (err == 2 || err == 3) {
        if (lx_tls_fd_has_timeout(s->fd)) { *msg = lx_net_lit("timeout"); return 2; }
        *out_evt = err == 2 ? 1 : 2;
        return 1;
    }
    if (err == 5 && lx_tls_last_timeout()) { *msg = lx_net_lit("timeout"); return 2; }
    long vr = lx_tls.SSL_get_verify_result(s->ssl);
    if (s->server) {
        if (vr != 0) {
            const char *d = lx_tls.X509_verify_cert_error_string(vr);
            *msg = lx_net_detail("TLS 客户端证书校验失败", d ? d : "verify failed");
            return 2;
        }
        unsigned long e = lx_tls.ERR_get_error();
        if (e) {
            char ebuf[256];
            ebuf[0] = '\0';
            lx_tls.ERR_error_string_n(e, ebuf, sizeof ebuf);
            if (strstr(ebuf, "did not return a certificate")) {
                *msg = lx_net_lit("TLS 客户端未提供证书");
                return 2;
            }
            *msg = lx_net_detail("TLS 握手失败", ebuf);
            return 2;
        }
        *msg = lx_net_lit("TLS 握手失败");
        return 2;
    }
    if (vr != 0) {
        const char *d = lx_tls.X509_verify_cert_error_string(vr);
        *msg = lx_net_detail("TLS 证书校验失败", d ? d : "verify failed");
        return 2;
    }
    *msg = lx_tls_ssl_err("TLS 握手失败");
    return 2;
}
int32_t lx_tls_write_step(int64_t handle, const char *data, int64_t len, int64_t *out_n, int32_t *out_evt, lx_str *msg) {
    *out_n = 0;
    *out_evt = 2;
    lx_tls_sess *s = lx_tls_sess_of(handle);
    if (!s || !s->ssl) { *msg = lx_net_lit("send: 无效 TLS 会话"); return 2; }
    if (!s->handshaken) { *msg = lx_net_lit("send: TLS 尚未完成握手"); return 2; }
    if (len < 0 || (len > 0 && !data)) { *msg = lx_net_lit("send: 参数非法"); return 2; }
    if (len == 0) return 0;
    int chunk = len > 1073741824 ? 1073741824 : (int)len;
    lx_tls.ERR_clear_error();
    lx_gc_wait_block_begin();
    int rc = lx_tls.SSL_write(s->ssl, data, chunk);
    lx_gc_wait_block_end();
    if (rc > 0) { *out_n = (int64_t)rc; return 0; }
    int err = lx_tls.SSL_get_error(s->ssl, rc);
    if (err == 2 || err == 3) {
        if (lx_tls_fd_has_timeout(s->fd)) { *msg = lx_net_lit("timeout"); return 2; }
        *out_evt = err == 2 ? 1 : 2;
        return 1;
    }
    if (err == 5 && lx_tls_last_timeout()) { *msg = lx_net_lit("timeout"); return 2; }
    if (err == 6) { *msg = lx_net_lit("send: 连接已关闭"); return 2; }
    *msg = lx_tls_ssl_err("send");
    return 2;
}
int32_t lx_tls_read_step(int64_t handle, int64_t max, char **out, int64_t *out_len, int32_t *out_evt, lx_str *msg) {
    *out = NULL;
    *out_len = 0;
    *out_evt = 1;
    lx_tls_sess *s = lx_tls_sess_of(handle);
    if (!s || !s->ssl) { *msg = lx_net_lit("recv: 无效 TLS 会话"); return 2; }
    if (!s->handshaken) { *msg = lx_net_lit("recv: TLS 尚未完成握手"); return 2; }
    if (max < 0) { *msg = lx_net_lit("recv: max 不能为负"); return 2; }
    if (max == 0) return 0;
    if (max > 67108864) { *msg = lx_net_lit("recv: max 超过 64 MiB 上限"); return 2; }
    char *buf = (char *)malloc((size_t)max);
    if (!buf) { *msg = lx_net_lit("recv: 内存不足"); return 2; }
    lx_tls.ERR_clear_error();
    lx_gc_wait_block_begin();
    int rc = lx_tls.SSL_read(s->ssl, buf, (int)max);
    lx_gc_wait_block_end();
    if (rc > 0) { *out = buf; *out_len = (int64_t)rc; return 0; }
    int err = lx_tls.SSL_get_error(s->ssl, rc);
    if (err == 2 || err == 3) {
        if (lx_tls_fd_has_timeout(s->fd)) { free(buf); *msg = lx_net_lit("timeout"); return 2; }
        free(buf);
        *out_evt = err == 2 ? 1 : 2;
        return 1;
    }
    if (err == 6) { free(buf); return 0; }
    if (err == 5 && rc == 0) { free(buf); return 0; }
    if (err == 5 && lx_tls_last_timeout()) { free(buf); *msg = lx_net_lit("timeout"); return 2; }
    free(buf);
    *msg = lx_tls_ssl_err("recv");
    return 2;
}
int32_t lx_tls_connect_block(int64_t handle, lx_str *msg) {
    lx_tls_sess *s = lx_tls_sess_of(handle);
    if (!s) { *msg = lx_net_lit("tls: 无效会话"); return 1; }
    for (;;) {
        int32_t evt = 0;
        int32_t rc = lx_tls_handshake_step(handle, &evt, msg);
        if (rc == 0) return 0;
        if (rc == 2) return 2;
        lx_fdw_block(s->fd, evt);
    }
}
int32_t lx_tls_write_block(int64_t handle, const char *data, int64_t len, lx_str *msg) {
    lx_tls_sess *s = lx_tls_sess_of(handle);
    if (!s) { *msg = lx_net_lit("send: 无效 TLS 会话"); return 1; }
    int64_t off = 0;
    while (off < len) {
        int64_t n = 0;
        int32_t evt = 0;
        int32_t rc = lx_tls_write_step(handle, data + off, len - off, &n, &evt, msg);
        if (rc == 0) { off += n; continue; }
        if (rc == 2) return 2;
        lx_fdw_block(s->fd, evt);
    }
    return 0;
}
int32_t lx_tls_read_block(int64_t handle, int64_t max, char **out, int64_t *out_len, lx_str *msg) {
    lx_tls_sess *s = lx_tls_sess_of(handle);
    if (!s) { *msg = lx_net_lit("recv: 无效 TLS 会话"); return 1; }
    for (;;) {
        int32_t evt = 0;
        int32_t rc = lx_tls_read_step(handle, max, out, out_len, &evt, msg);
        if (rc == 0) return 0;
        if (rc == 2) return 2;
        lx_fdw_block(s->fd, evt);
    }
}
int32_t lx_tls_peer_subject(int64_t handle, lx_str *out, lx_str *msg) {
    *out = (lx_str){ NULL, 0 };
    lx_tls_sess *s = lx_tls_sess_of(handle);
    if (!s || !s->ssl) { *msg = lx_net_lit("tls: 无效会话"); return 2; }
    if (!s->handshaken) { *msg = lx_net_lit("TLS 握手尚未完成"); return 2; }
    void *cert = lx_tls.SSL_get1_peer_certificate(s->ssl);
    if (!cert) { *msg = lx_net_lit("TLS 对端未提供证书"); return 2; }
    void *name = lx_tls.X509_get_subject_name(cert);
    if (!name) {
        lx_tls.X509_free(cert);
        *msg = lx_net_lit("TLS 对端证书主题读取失败");
        return 2;
    }
    char *line = lx_tls.X509_NAME_oneline(name, NULL, 0);
    if (!line) {
        lx_tls.X509_free(cert);
        *msg = lx_net_lit("TLS 对端证书主题读取失败");
        return 2;
    }
    lx_str res = lx_net_strdup(line, (int64_t)strlen(line));
    lx_tls.CRYPTO_free(line, "lx", 0);
    lx_tls.X509_free(cert);
    *out = res;
    return 0;
}
lx_str lx_tls_alpn_selected(int64_t handle) {
    lx_tls_sess *s = lx_tls_sess_of(handle);
    if (!s || !s->ssl || !s->handshaken) return lx_net_lit("");
    const unsigned char *sel = NULL;
    unsigned int sl = 0;
    lx_tls.SSL_get0_alpn_selected(s->ssl, &sel, &sl);
    if (!sel || sl == 0) return lx_net_lit("");
    return lx_net_strdup((const char *)sel, (int64_t)sl);
}
int32_t lx_tls_shutdown(int64_t handle, lx_str *msg) {
    (void)msg;
    lx_tls_sess *s = lx_tls_sess_of(handle);
    if (!s || !s->ssl) return 0;
    if (s->handshaken && !s->shut) {
        lx_tls.ERR_clear_error();
        lx_gc_wait_block_begin();
        lx_tls.SSL_shutdown(s->ssl);
        lx_gc_wait_block_end();
        s->shut = 1;
    }
    return 0;
}
int32_t lx_tls_close(int64_t handle, lx_str *msg) {
    lx_tls_shutdown(handle, msg);
    lx_tls_session_free(handle);
    return 0;
}
int32_t lx_tls_connect(int64_t fd, lx_str host, int64_t *out_handle, lx_str *msg) {
    *out_handle = 0;
    lx_str open_msg = (lx_str){ NULL, 0 };
    int64_t h = lx_tls_session_open(fd, host, &open_msg);
    if (h == 0) { *msg = open_msg; return 2; }
    int32_t rc = lx_tls_connect_block(h, msg);
    if (rc != 0) {
        lx_tls_session_free(h);
        return rc;
    }
    *out_handle = h;
    return 0;
}
int32_t lx_tls_connect_with(int64_t fd, lx_str host, lx_str cert, lx_str key, int64_t *out_handle, lx_str *msg) {
    *out_handle = 0;
    lx_str open_msg = (lx_str){ NULL, 0 };
    int64_t h = lx_tls_session_open_ex2(fd, host, 0, cert, key, &open_msg);
    if (h == 0) { *msg = open_msg; return 2; }
    int32_t rc = lx_tls_connect_block(h, msg);
    if (rc != 0) {
        lx_tls_session_free(h);
        return rc;
    }
    *out_handle = h;
    return 0;
}
int32_t lx_tls_send(int64_t handle, const char *data, int64_t len, lx_str *msg) {
    return lx_tls_write_block(handle, data, len, msg);
}
int32_t lx_tls_recv(int64_t handle, int64_t max, char **out, int64_t *outlen, lx_str *msg) {
    return lx_tls_read_block(handle, max, out, outlen, msg);
}
void lx_anet_tls_cancel(void *envv) {
    lx_anet_tls_env *e = (lx_anet_tls_env *)envv;
    if (e->wid) { lx_fdw_cancel(e->wid); e->wid = 0; }
    if (e->sess) { lx_tls_session_free(e->sess); e->sess = 0; }
    if (e->st != 2) { e->st = 2; e->have_result = 0; }
}
int lx_anet_tls_poll(void *envv, void *ret, void *w) {
    lx_anet_tls_env *e = (lx_anet_tls_env *)envv;
    if (e->st == 2) {
        if (!e->have_result) {
            lx_anet_res_i64 *r = (lx_anet_res_i64 *)ret;
            if (r) { r->tag = 1; r->u.Err.f0 = lx_net_lit("cancelled"); lx_gc_wb_region(r, sizeof(*r)); }
            e->have_result = 1;
        }
        return 0;
    }
    if (lx_check_cancelled()) {
        if (e->wid) { lx_fdw_cancel(e->wid); e->wid = 0; }
        if (e->sess) { lx_tls_session_free(e->sess); e->sess = 0; }
        e->st = 2; e->have_result = 1;
        lx_anet_res_i64 *r = (lx_anet_res_i64 *)ret;
        if (r) { r->tag = 1; r->u.Err.f0 = lx_net_lit("cancelled"); lx_gc_wb_region(r, sizeof(*r)); }
        return 0;
    }
    if (!e->enable) {
        e->st = 2; e->have_result = 1;
        lx_anet_res_i64 *r = (lx_anet_res_i64 *)ret;
        if (r) { r->tag = 0; r->u.Ok.f0 = 0; lx_gc_wb_region(r, sizeof(*r)); }
        return 0;
    }
    if (e->sess == 0) {
        lx_str msg = (lx_str){ NULL, 0 };
        e->sess = lx_tls_session_open_ex2(e->fd, e->host, 0, e->cert, e->key, &msg);
        if (e->sess == 0) {
            e->st = 2; e->have_result = 1;
            lx_anet_res_i64 *r = (lx_anet_res_i64 *)ret;
            if (r) { r->tag = 1; r->u.Err.f0 = msg; lx_gc_wb_region(r, sizeof(*r)); }
            return 0;
        }
    }
    for (;;) {
        if (e->st == 1) {
            if (e->wid) {
                if (!lx_fdw_consume(e->wid)) return 1;
                e->wid = 0;
            }
            e->st = 0;
        }
        int32_t evt = 0;
        lx_str msg = (lx_str){ NULL, 0 };
        int32_t rc = lx_tls_handshake_step(e->sess, &evt, &msg);
        if (rc == 0) {
            int64_t h = e->sess;
            e->sess = 0;
            e->st = 2; e->have_result = 1;
            lx_anet_res_i64 *r = (lx_anet_res_i64 *)ret;
            if (r) { r->tag = 0; r->u.Ok.f0 = h; lx_gc_wb_region(r, sizeof(*r)); }
            return 0;
        }
        if (rc == 2) {
            lx_tls_session_free(e->sess);
            e->sess = 0;
            e->st = 2; e->have_result = 1;
            lx_anet_res_i64 *r = (lx_anet_res_i64 *)ret;
            if (r) { r->tag = 1; r->u.Err.f0 = msg; lx_gc_wb_region(r, sizeof(*r)); }
            return 0;
        }
        if (!w) { lx_fdw_block(e->fd, evt); continue; }
        e->st = 1;
        e->wid = lx_fdw_register(e->fd, evt, w);
        return 1;
    }
}
void lx_anet_tls_accept_release(lx_anet_tls_accept_env *e) {
    if (e->wid) { lx_fdw_cancel(e->wid); e->wid = 0; }
    if (e->sess) { lx_tls_session_free(e->sess); e->sess = 0; }
    if (e->fd >= 0) { lx_str m = (lx_str){ NULL, 0 }; lx_net_close(e->fd, &m); e->fd = -1; }
}
void lx_anet_tls_accept_cancel(void *envv) {
    lx_anet_tls_accept_env *e = (lx_anet_tls_accept_env *)envv;
    if (e->st != 2) {
        lx_anet_tls_accept_release(e);
        e->st = 2;
        e->have_result = 0;
    }
}
int lx_anet_tls_accept_poll(void *envv, void *ret, void *w) {
    lx_anet_tls_accept_env *e = (lx_anet_tls_accept_env *)envv;
    if (e->st == 2) {
        if (!e->have_result) {
            lx_anet_res_i64 *r = (lx_anet_res_i64 *)ret;
            if (r) { r->tag = 1; r->u.Err.f0 = lx_net_lit("cancelled"); lx_gc_wb_region(r, sizeof(*r)); }
            e->have_result = 1;
        }
        return 0;
    }
    if (lx_check_cancelled()) {
        lx_anet_tls_accept_release(e);
        e->st = 2; e->have_result = 1;
        lx_anet_res_i64 *r = (lx_anet_res_i64 *)ret;
        if (r) { r->tag = 1; r->u.Err.f0 = lx_net_lit("cancelled"); lx_gc_wb_region(r, sizeof(*r)); }
        return 0;
    }
    if (e->sess == 0) {
        lx_str msg = (lx_str){ NULL, 0 };
        e->sess = lx_tls_server_session_open(e->sctx, e->fd, &msg);
        if (e->sess == 0) {
            lx_anet_tls_accept_release(e);
            e->st = 2; e->have_result = 1;
            lx_anet_res_i64 *r = (lx_anet_res_i64 *)ret;
            if (r) { r->tag = 1; r->u.Err.f0 = msg; lx_gc_wb_region(r, sizeof(*r)); }
            return 0;
        }
    }
    for (;;) {
        if (e->st == 1) {
            if (e->wid) {
                if (!lx_fdw_consume(e->wid)) return 1;
                e->wid = 0;
            }
            e->st = 0;
        }
        int32_t evt = 0;
        lx_str msg = (lx_str){ NULL, 0 };
        int32_t rc = lx_tls_handshake_step(e->sess, &evt, &msg);
        if (rc == 0) {
            int64_t h = e->sess;
            e->sess = 0;
            e->fd = -1; /* fd 所有权转交给返回的 AsyncTcpStream */
            e->st = 2; e->have_result = 1;
            lx_anet_res_i64 *r = (lx_anet_res_i64 *)ret;
            if (r) { r->tag = 0; r->u.Ok.f0 = h; lx_gc_wb_region(r, sizeof(*r)); }
            return 0;
        }
        if (rc == 2) {
            lx_anet_tls_accept_release(e);
            e->st = 2; e->have_result = 1;
            lx_anet_res_i64 *r = (lx_anet_res_i64 *)ret;
            if (r) { r->tag = 1; r->u.Err.f0 = msg; lx_gc_wb_region(r, sizeof(*r)); }
            return 0;
        }
        if (!w) { lx_fdw_block(e->fd, evt); continue; }
        e->st = 1;
        e->wid = lx_fdw_register(e->fd, evt, w);
        return 1;
    }
}
pthread_mutex_t lx_http_pool_mtx = PTHREAD_MUTEX_INITIALIZER;
lx_http_pool_ent *lx_http_pool = NULL;
int64_t lx_http_pool_idle_ms(void) {
    const char *e = getenv("LX_HTTP_IDLE_MS");
    if (!e || !*e) return 60000;
    char *end = NULL;
    long long v = strtoll(e, &end, 10);
    if (end == e || v < 0) return 60000;
    return (int64_t)v;
}
void lx_http_pool_close_ent(lx_http_pool_ent *e) {
    if (e->sess) { lx_tls_session_free(e->sess); e->sess = 0; }
    if (e->fd >= 0) { lx_str m = (lx_str){ NULL, 0 }; lx_net_close(e->fd, &m); e->fd = -1; }
    if (e->host.data) free((void *)e->host.data);
    free(e);
}
int lx_http_pool_alive(int64_t fd, int32_t kind) {
#ifdef _WIN32
    u_long nb = 1;
    if (ioctlsocket((SOCKET)(uintptr_t)fd, FIONBIO, &nb) != 0) return 0;
    char b = 0;
    int n = recv((SOCKET)(uintptr_t)fd, &b, 1, MSG_PEEK);
    int e = WSAGetLastError();
    if (kind == 0) { u_long z = 0; ioctlsocket((SOCKET)(uintptr_t)fd, FIONBIO, &z); }
    if (n > 0) return 1;
    if (n == 0) return 0;
    if (e == WSAEWOULDBLOCK || e == WSAEINTR) return 1;
    return 0;
#else
    int fl = fcntl((int)fd, F_GETFL, 0);
    if (fl < 0) return 0;
    if (!(fl & O_NONBLOCK) && fcntl((int)fd, F_SETFL, fl | O_NONBLOCK) != 0) return 0;
    char b = 0;
    ssize_t n = recv((int)fd, &b, 1, MSG_PEEK);
    int e = errno;
    if (!(fl & O_NONBLOCK)) fcntl((int)fd, F_SETFL, fl);
    if (n > 0) return 1;
    if (n == 0) return 0;
    if (e == EAGAIN || e == EWOULDBLOCK || e == EINTR) return 1;
    return 0;
#endif
}
void lx_http_pool_sweep_locked(int64_t now, int32_t kind_only) {
    lx_http_pool_ent **pp = &lx_http_pool;
    int64_t idle = lx_http_pool_idle_ms();
    while (*pp) {
        lx_http_pool_ent *e = *pp;
        int drop = 0;
        if (kind_only < 0 || e->kind == kind_only) {
            if (idle == 0 || now - e->idle_since >= idle) drop = 1;
        }
        if (drop) { *pp = e->next; lx_http_pool_close_ent(e); }
        else pp = &e->next;
    }
}
int lx_http_pool_key_eq(lx_http_pool_ent *e, int32_t kind, int32_t tls, lx_str host, int32_t port) {
    return e->kind == kind && e->tls == tls && e->port == port && e->host.len == host.len
        && (host.len == 0 || memcmp(e->host.data, host.data, (size_t)host.len) == 0);
}
int64_t lx_net_http_pool_take(int64_t kind, int64_t tls, lx_str host, int64_t port) {
    int64_t now = lx_now_ms();
    pthread_mutex_lock(&lx_http_pool_mtx);
    lx_http_pool_sweep_locked(now, (int32_t)kind);
    lx_http_pool_ent **pp = &lx_http_pool;
    int64_t ret = 0;
    while (*pp) {
        lx_http_pool_ent *e = *pp;
        if (lx_http_pool_key_eq(e, (int32_t)kind, (int32_t)tls, host, (int32_t)port)) {
            *pp = e->next;
            if (e->tls || lx_http_pool_alive(e->fd, e->kind)) {
                e->next = NULL;
                ret = (int64_t)(uintptr_t)e;
                break;
            }
            lx_http_pool_close_ent(e);
            continue;
        }
        pp = &e->next;
    }
    pthread_mutex_unlock(&lx_http_pool_mtx);
    return ret;
}
int64_t lx_net_http_pool_fd(int64_t h) {
    lx_http_pool_ent *e = (lx_http_pool_ent *)(uintptr_t)h;
    return e ? e->fd : -1;
}
int64_t lx_net_http_pool_tls(int64_t h) {
    lx_http_pool_ent *e = (lx_http_pool_ent *)(uintptr_t)h;
    return e ? e->sess : 0;
}
void lx_net_http_pool_untrack(int64_t h) {
    lx_http_pool_ent *e = (lx_http_pool_ent *)(uintptr_t)h;
    if (!e) return;
    if (e->host.data) free((void *)e->host.data);
    free(e);
}
int64_t lx_net_http_pool_put(int64_t kind, int64_t tls, lx_str host, int64_t port, int64_t fd, int64_t sess) {
    if (fd < 0) return 0;
    int64_t now = lx_now_ms();
    pthread_mutex_lock(&lx_http_pool_mtx);
    lx_http_pool_sweep_locked(now, (int32_t)kind);
    if (lx_http_pool_idle_ms() == 0) { pthread_mutex_unlock(&lx_http_pool_mtx); return 0; }
    int32_t total = 0, same = 0;
    for (lx_http_pool_ent *p = lx_http_pool; p; p = p->next) {
        total++;
        if (lx_http_pool_key_eq(p, (int32_t)kind, (int32_t)tls, host, (int32_t)port)) same++;
    }
    if (same >= 4 || total >= 32) { pthread_mutex_unlock(&lx_http_pool_mtx); return 0; }
    lx_http_pool_ent *e = (lx_http_pool_ent *)calloc(1, sizeof(lx_http_pool_ent));
    if (!e) { pthread_mutex_unlock(&lx_http_pool_mtx); return 0; }
    e->kind = (int32_t)kind;
    e->tls = (int32_t)tls;
    e->port = (int32_t)port;
    e->fd = fd;
    e->sess = sess;
    e->idle_since = now;
    e->host = (lx_str){ NULL, 0 };
    if (host.len > 0) {
        char *hc = (char *)malloc((size_t)host.len);
        if (!hc) { free(e); pthread_mutex_unlock(&lx_http_pool_mtx); return 0; }
        memcpy(hc, host.data, (size_t)host.len);
        e->host = (lx_str){ hc, host.len };
    }
    e->next = lx_http_pool;
    lx_http_pool = e;
    pthread_mutex_unlock(&lx_http_pool_mtx);
    return 1;
}
int32_t lx_net_http_pool_close_all(int64_t kind) {
    pthread_mutex_lock(&lx_http_pool_mtx);
    int32_t n = 0;
    lx_http_pool_ent **pp = &lx_http_pool;
    while (*pp) {
        lx_http_pool_ent *e = *pp;
        if (kind < 0 || e->kind == (int32_t)kind) {
            *pp = e->next;
            lx_http_pool_close_ent(e);
            n++;
        } else {
            pp = &e->next;
        }
    }
    pthread_mutex_unlock(&lx_http_pool_mtx);
    return n;
}
int lx_h2_buf_reserve(lx_h2_buf *b, int64_t extra) {
    if (b->n + extra <= b->cap) return 1;
    int64_t nc = b->cap ? b->cap * 2 : 256;
    while (nc < b->n + extra) nc *= 2;
    char *np = (char *)realloc(b->p, (size_t)nc);
    if (!np) return 0;
    b->p = np; b->cap = nc;
    return 1;
}
int lx_h2_buf_add(lx_h2_buf *b, const void *data, int64_t len) {
    if (len < 0) return 0;
    if (len == 0) return 1;
    if (!lx_h2_buf_reserve(b, len)) return 0;
    memcpy(b->p + b->n, data, (size_t)len);
    b->n += len;
    return 1;
}
int lx_h2_buf_addc(lx_h2_buf *b, char c) { return lx_h2_buf_add(b, &c, 1); }
int lx_h2_buf_adds(lx_h2_buf *b, const char *s) { return lx_h2_buf_add(b, s, (int64_t)strlen(s)); }
void lx_h2_buf_free(lx_h2_buf *b) { free(b->p); b->p = NULL; b->n = 0; b->cap = 0; }
int64_t lx_h2_min64(int64_t a, int64_t b) { return a < b ? a : b; }
const char *const lx_h2_st_names[61] = {
    ":authority", ":method", ":method", ":path", ":path", ":scheme", ":scheme", ":status",
    ":status", ":status", ":status", ":status", ":status", ":status", "accept-charset",
    "accept-encoding", "accept-language", "accept-ranges", "accept", "access-control-allow-origin",
    "age", "allow", "authorization", "cache-control", "content-disposition", "content-encoding",
    "content-language", "content-length", "content-location", "content-range", "content-type",
    "cookie", "date", "etag", "expect", "expires", "from", "host", "if-match",
    "if-modified-since", "if-none-match", "if-range", "if-unmodified-since", "last-modified", "link", "location",
    "max-forwards", "proxy-authenticate", "proxy-authorization", "range", "referer", "refresh",
    "retry-after", "server", "set-cookie", "strict-transport-security", "transfer-encoding", "user-agent",
    "vary", "via", "www-authenticate"
};
const char *const lx_h2_st_vals[61] = {
    "", "GET", "POST", "/", "/index.html", "http", "https", "200",
    "204", "206", "304", "400", "404", "500", "accept-charset",
    "gzip, deflate", "accept-language", "accept-ranges", "accept", "access-control-allow-origin",
    "age", "allow", "authorization", "cache-control", "content-disposition", "content-encoding",
    "content-language", "content-length", "content-location", "content-range", "content-type",
    "cookie", "date", "etag", "expect", "expires", "from", "host", "if-match",
    "if-modified-since", "if-none-match", "if-range", "if-unmodified-since", "last-modified", "link", "location",
    "max-forwards", "proxy-authenticate", "proxy-authorization", "range", "referer", "refresh",
    "retry-after", "server", "set-cookie", "strict-transport-security", "transfer-encoding", "user-agent",
    "vary", "via", "www-authenticate"
};
pthread_mutex_t lx_h2_mtx = PTHREAD_MUTEX_INITIALIZER;
lx_h2_conn *lx_h2_pool = NULL;
uint64_t lx_h2_gen = 0;
const uint32_t lx_h2_huff_first_code[31] = {
    0, 0, 0, 0, 0, 0, 20, 92, 248, 0, 1016, 2042, 4090, 8184, 16380, 32764,
    0, 0, 0, 524272, 1048550, 2097116, 4194258, 8388568, 16777194, 33554412, 67108832, 134217694, 268435426, 0, 1073741820,
};
const int16_t lx_h2_huff_first_sym[31] = {
    0, 0, 0, 0, 0, 0, 10, 36, 68, 0, 74, 79, 82, 84, 90, 92,
    0, 0, 0, 95, 98, 106, 119, 145, 174, 186, 190, 205, 224, 0, 253,
};
const uint8_t lx_h2_huff_count[31] = {
    0, 0, 0, 0, 0, 10, 26, 32, 6, 0, 5, 3, 2, 6, 2, 3,
    0, 0, 0, 3, 8, 13, 26, 29, 12, 4, 15, 19, 29, 0, 4,
};
const uint16_t lx_h2_huff_syms[257] = {
    48, 49, 50, 97, 99, 101, 105, 111, 115, 116, 32, 37, 45, 46, 47, 51,
    52, 53, 54, 55, 56, 57, 61, 65, 95, 98, 100, 102, 103, 104, 108, 109,
    110, 112, 114, 117, 58, 66, 67, 68, 69, 70, 71, 72, 73, 74, 75, 76,
    77, 78, 79, 80, 81, 82, 83, 84, 85, 86, 87, 89, 106, 107, 113, 118,
    119, 120, 121, 122, 38, 42, 44, 59, 88, 90, 33, 34, 40, 41, 63, 39,
    43, 124, 35, 62, 0, 36, 64, 91, 93, 126, 94, 125, 60, 96, 123, 92,
    195, 208, 128, 130, 131, 162, 184, 194, 224, 226, 153, 161, 167, 172, 176, 177,
    179, 209, 216, 217, 227, 229, 230, 129, 132, 133, 134, 136, 146, 154, 156, 160,
    163, 164, 169, 170, 173, 178, 181, 185, 186, 187, 189, 190, 196, 198, 228, 232,
    233, 1, 135, 137, 138, 139, 140, 141, 143, 147, 149, 150, 151, 152, 155, 157,
    158, 165, 166, 168, 174, 175, 180, 182, 183, 188, 191, 197, 231, 239, 9, 142,
    144, 145, 148, 159, 171, 206, 215, 225, 236, 237, 199, 207, 234, 235, 192, 193,
    200, 201, 202, 205, 210, 213, 218, 219, 238, 240, 242, 243, 255, 203, 204, 211,
    212, 214, 221, 222, 223, 241, 244, 245, 246, 247, 248, 250, 251, 252, 253, 254,
    2, 3, 4, 5, 6, 7, 8, 11, 12, 14, 15, 16, 17, 18, 19, 20,
    21, 23, 24, 25, 26, 27, 28, 29, 30, 31, 127, 220, 249, 10, 13, 22,
    256,
};
int lx_h2_huff_decode(const unsigned char *in, int64_t len, char **out, int64_t *outlen) {
    lx_h2_buf b = { NULL, 0, 0 };
    uint64_t acc = 0;
    int32_t nbits = 0;
    int64_t i = 0;
    for (; i < len; i++) {
        int32_t bit = 7;
        for (; bit >= 0; bit--) {
            acc = (acc << 1) | (uint64_t)((in[i] >> bit) & 1);
            nbits++;
            if (nbits >= 5) {
                int32_t l = 5;
                for (; l <= 30 && l <= nbits; l++) {
                    if (lx_h2_huff_count[l] == 0) continue;
                    uint64_t code = (acc >> (nbits - l)) & ((1ULL << l) - 1);
                    if (code >= (uint64_t)lx_h2_huff_first_code[l] && code - (uint64_t)lx_h2_huff_first_code[l] < (uint64_t)lx_h2_huff_count[l]) {
                        uint16_t sym = lx_h2_huff_syms[lx_h2_huff_first_sym[l] + (int32_t)(code - (uint64_t)lx_h2_huff_first_code[l])];
                        if (sym == 256) { lx_h2_buf_free(&b); return 0; }
                        if (!lx_h2_buf_addc(&b, (char)(sym & 0xFF))) { lx_h2_buf_free(&b); return 0; }
                        nbits -= l;
                        acc = (nbits == 0) ? 0 : (acc & ((1ULL << nbits) - 1));
                        break;
                    }
                }
            }
            if (nbits > 30) { lx_h2_buf_free(&b); return 0; }
        }
    }
    if (nbits > 7) { lx_h2_buf_free(&b); return 0; }
    if (nbits > 0) {
        uint64_t want = (1ULL << nbits) - 1;
        if (acc != want) { lx_h2_buf_free(&b); return 0; }
    }
    *out = b.p;
    *outlen = b.n;
    return 1;
}
int lx_h2_hpack_int(const unsigned char *buf, int64_t len, int64_t *pos, int32_t prefix, uint64_t *out) {
    if (*pos >= len) return 0;
    uint64_t mask = (1ULL << prefix) - 1;
    uint64_t val = (uint64_t)(unsigned char)buf[*pos] & mask;
    (*pos)++;
    if (val < mask) { *out = val; return 1; }
    int32_t shift = 0;
    for (;;) {
        if (*pos >= len || shift > 56) return 0;
        unsigned char c = (unsigned char)buf[*pos];
        (*pos)++;
        val += (uint64_t)(c & 0x7F) << shift;
        shift += 7;
        if (!(c & 0x80)) break;
    }
    *out = val;
    return 1;
}
int lx_h2_hpack_string(const unsigned char *buf, int64_t len, int64_t *pos, char **out, int64_t *outlen) {
    if (*pos >= len) return 0;
    int32_t huff = (buf[*pos] & 0x80) ? 1 : 0;
    uint64_t sl = 0;
    if (!lx_h2_hpack_int(buf, len, pos, 7, &sl)) return 0;
    if (sl > (uint64_t)(len - *pos)) return 0;
    const unsigned char *src = (const unsigned char *)buf + *pos;
    *pos += (int64_t)sl;
    if (huff) {
        char *dec = NULL; int64_t dlen = 0;
        if (!lx_h2_huff_decode(src, (int64_t)sl, &dec, &dlen)) return 0;
        *out = dec; *outlen = dlen;
        return 1;
    }
    char *cp = (char *)malloc((size_t)sl + 1);
    if (!cp) return 0;
    if (sl > 0) memcpy(cp, src, (size_t)sl);
    cp[sl] = '\0';
    *out = cp; *outlen = (int64_t)sl;
    return 1;
}
void lx_h2_dyn_clear(lx_h2_conn *c) {
    int32_t i = 0;
    for (; i < c->dyn_len; i++) { free(c->dyn[i].name); free(c->dyn[i].val); }
    c->dyn_len = 0; c->dyn_size = 0;
}
void lx_h2_dyn_add(lx_h2_conn *c, const char *name, int64_t nlen, const char *val, int64_t vlen) {
    int64_t ent_size = nlen + vlen + 32;
    while (c->dyn_len > 0) {
        int64_t total = 0;
        int32_t i = 0;
        for (; i < c->dyn_len; i++) total += c->dyn[i].nlen + c->dyn[i].vlen + 32;
        if (total + ent_size <= c->dyn_max) break;
        free(c->dyn[0].name); free(c->dyn[0].val);
        int32_t j = 1;
        for (; j < c->dyn_len; j++) c->dyn[j - 1] = c->dyn[j];
        c->dyn_len -= 1;
    }
    if (ent_size > c->dyn_max) { c->dyn_len = 0; c->dyn_size = 0; return; }
    if (c->dyn_len >= c->dyn_cap) {
        int32_t nc = c->dyn_cap ? c->dyn_cap * 2 : 16;
        lx_h2_tbl_ent *nd = (lx_h2_tbl_ent *)realloc(c->dyn, (size_t)nc * sizeof(lx_h2_tbl_ent));
        if (!nd) return;
        c->dyn = nd; c->dyn_cap = nc;
    }
    char *nn = (char *)malloc((size_t)nlen + 1);
    char *nv = (char *)malloc((size_t)vlen + 1);
    if (!nn || !nv) { free(nn); free(nv); return; }
    if (nlen > 0) memcpy(nn, name, (size_t)nlen);
    nn[nlen] = '\0';
    if (vlen > 0) memcpy(nv, val, (size_t)vlen);
    nv[vlen] = '\0';
    lx_h2_tbl_ent *e = &c->dyn[c->dyn_len];
    e->name = nn; e->nlen = nlen; e->val = nv; e->vlen = vlen;
    c->dyn_len += 1;
    int64_t total = 0;
    int32_t i = 0;
    for (; i < c->dyn_len; i++) total += c->dyn[i].nlen + c->dyn[i].vlen + 32;
    c->dyn_size = total;
}
int lx_h2_tbl_get(lx_h2_conn *c, uint64_t idx, char **name, int64_t *nlen, char **val, int64_t *vlen) {
    if (idx == 0) return 0;
    const char *sn = NULL; int64_t snl = 0;
    const char *sv = NULL; int64_t svl = 0;
    if (idx <= 61) {
        sn = lx_h2_st_names[idx - 1]; snl = (int64_t)strlen(sn);
        sv = lx_h2_st_vals[idx - 1]; svl = (int64_t)strlen(sv);
    } else {
        uint64_t di = idx - 62;
        if (di >= (uint64_t)c->dyn_len) return 0;
        lx_h2_tbl_ent *e = &c->dyn[c->dyn_len - 1 - (int32_t)di];
        sn = e->name; snl = e->nlen; sv = e->val; svl = e->vlen;
    }
    char *cn = (char *)malloc((size_t)snl + 1);
    char *cv = (char *)malloc((size_t)svl + 1);
    if (!cn || !cv) { free(cn); free(cv); return 0; }
    if (snl > 0) memcpy(cn, sn, (size_t)snl);
    cn[snl] = '\0';
    if (svl > 0) memcpy(cv, sv, (size_t)svl);
    cv[svl] = '\0';
    *name = cn; *nlen = snl; *val = cv; *vlen = svl;
    return 1;
}
int lx_h2_enc_int(lx_h2_buf *b, uint64_t val, int32_t prefix, uint8_t first) {
    uint64_t max = (1ULL << prefix) - 1;
    if (val < max) return lx_h2_buf_addc(b, (char)(first | (uint8_t)val));
    if (!lx_h2_buf_addc(b, (char)(first | (uint8_t)max))) return 0;
    val -= max;
    while (val >= 128) {
        if (!lx_h2_buf_addc(b, (char)((val & 0x7F) | 0x80))) return 0;
        val >>= 7;
    }
    return lx_h2_buf_addc(b, (char)(val & 0x7F));
}
int lx_h2_enc_str(lx_h2_buf *b, const char *s, int64_t len) {
    if (!lx_h2_enc_int(b, (uint64_t)len, 7, 0)) return 0;
    return lx_h2_buf_add(b, s, len);
}
int lx_h2_enc_hdr(lx_h2_buf *b, const char *name, int64_t nlen, const char *val, int64_t vlen) {
    if (!lx_h2_buf_addc(b, 0)) return 0;
    if (!lx_h2_enc_str(b, name, nlen)) return 0;
    return lx_h2_enc_str(b, val, vlen);
}
int lx_h2_is_forbidden_req_hdr(const char *n, int64_t len) {
    static const char *const bad[] = { "connection", "keep-alive", "proxy-connection", "transfer-encoding", "upgrade" };
    int32_t i = 0;
    for (; i < (int32_t)(sizeof bad / sizeof bad[0]); i++) {
        if (len == (int64_t)strlen(bad[i]) && memcmp(bad[i], n, (size_t)len) == 0) return 1;
    }
    if (len == 2 && memcmp(n, "te", 2) == 0) return 1;
    return 0;
}
int lx_h2_encode_request(lx_h2_conn *c, lx_h2_stream *s, lx_h2_buf *b, lx_str *msg) {
    if (!lx_h2_enc_hdr(b, ":method", 7, s->method, s->method_len)) { *msg = lx_net_lit("HTTP/2: 内存不足"); return 0; }
    if (!lx_h2_enc_hdr(b, ":scheme", 7, c->tls ? "https" : "http", c->tls ? 5 : 4)) { *msg = lx_net_lit("HTTP/2: 内存不足"); return 0; }
    if (!lx_h2_enc_hdr(b, ":authority", 10, s->authority, s->authority_len)) { *msg = lx_net_lit("HTTP/2: 内存不足"); return 0; }
    if (!lx_h2_enc_hdr(b, ":path", 5, s->path, s->path_len)) { *msg = lx_net_lit("HTTP/2: 内存不足"); return 0; }
    int64_t pos = 0;
    char nbuf[256];
    while (pos < s->headers_len) {
        int64_t nl_start = pos;
        while (pos < s->headers_len && s->headers_blob[pos] != '\n') pos++;
        if (pos >= s->headers_len) { *msg = lx_net_lit("HTTP/2: 请求头编码非法"); return 0; }
        int64_t nl_len = pos - nl_start;
        pos++;
        int64_t vl_start = pos;
        while (pos < s->headers_len && s->headers_blob[pos] != '\n') pos++;
        if (pos >= s->headers_len) { *msg = lx_net_lit("HTTP/2: 请求头编码非法"); return 0; }
        int64_t vl_len = pos - vl_start;
        pos++;
        if (nl_len <= 0 || nl_len >= (int64_t)sizeof nbuf) { *msg = lx_net_lit("HTTP/2: 请求头名称非法"); return 0; }
        int64_t i = 0;
        for (; i < nl_len; i++) {
            char ch = s->headers_blob[nl_start + i];
            if (ch >= 'A' && ch <= 'Z') ch = (char)(ch - 'A' + 'a');
            if (ch == '\r' || ch == ':' || ch == ' ' || ch == '\t') { *msg = lx_net_lit("HTTP/2: 请求头名称非法"); return 0; }
            nbuf[i] = ch;
        }
        nbuf[nl_len] = '\0';
        if (lx_h2_is_forbidden_req_hdr(nbuf, nl_len)) { *msg = lx_net_lit("HTTP/2: 不允许使用 HTTP/1 连接专有请求头"); return 0; }
        i = 0;
        for (; i < vl_len; i++) {
            char ch = s->headers_blob[vl_start + i];
            if (ch == '\r') { *msg = lx_net_lit("HTTP/2: 请求头值非法"); return 0; }
        }
        if (!lx_h2_enc_hdr(b, nbuf, nl_len, s->headers_blob + vl_start, vl_len)) { *msg = lx_net_lit("HTTP/2: 内存不足"); return 0; }
    }
    return 1;
}
int lx_h2_put_frame(lx_h2_conn *c, uint8_t type, uint8_t flags, uint32_t sid, const char *payload, int64_t len) {
    unsigned char hdr[9];
    uint32_t l = (uint32_t)len;
    hdr[0] = (unsigned char)((l >> 16) & 0xFF);
    hdr[1] = (unsigned char)((l >> 8) & 0xFF);
    hdr[2] = (unsigned char)(l & 0xFF);
    hdr[3] = type;
    hdr[4] = flags;
    hdr[5] = (unsigned char)((sid >> 24) & 0x7F);
    hdr[6] = (unsigned char)((sid >> 16) & 0xFF);
    hdr[7] = (unsigned char)((sid >> 8) & 0xFF);
    hdr[8] = (unsigned char)(sid & 0xFF);
    if (!lx_h2_buf_add(&c->wbuf, hdr, 9)) return 0;
    if (len > 0 && !lx_h2_buf_add(&c->wbuf, payload, len)) return 0;
    return 1;
}
void lx_h2_dyn_trim(lx_h2_conn *c) {
    for (;;) {
        int64_t total = 0;
        int32_t i = 0;
        for (; i < c->dyn_len; i++) total += c->dyn[i].nlen + c->dyn[i].vlen + 32;
        c->dyn_size = total;
        if (c->dyn_len == 0 || total <= c->dyn_max) break;
        free(c->dyn[0].name); free(c->dyn[0].val);
        int32_t j = 1;
        for (; j < c->dyn_len; j++) c->dyn[j - 1] = c->dyn[j];
        c->dyn_len -= 1;
    }
}
int lx_h2_stream_process_hdr(lx_h2_stream *s, const char *name, int64_t nlen, const char *val, int64_t vlen, lx_str *msg) {
    if (s->headers_done) return 1; /* trailers：忽略 */
    if (nlen > 0 && name[0] == ':') {
        if (nlen == 7 && memcmp(name, ":status", 7) == 0) {
            if (vlen != 3 || val[0] < '0' || val[0] > '9' || val[1] < '0' || val[1] > '9' || val[2] < '0' || val[2] > '9') {
                *msg = lx_net_lit("HTTP/2: 响应 :status 非法");
                return 0;
            }
            if (!lx_h2_buf_adds(&s->resp, "HTTP/2 ") || !lx_h2_buf_add(&s->resp, val, 3) || !lx_h2_buf_adds(&s->resp, "\r\n")) {
                *msg = lx_net_lit("HTTP/2: 内存不足");
                return 0;
            }
            s->have_status = 1;
        }
        return 1;
    }
    int64_t i = 0;
    for (; i < nlen; i++) {
        if (name[i] >= 'A' && name[i] <= 'Z') {
            *msg = lx_net_lit("HTTP/2: 响应头名称必须小写");
            return 0;
        }
    }
    if (!lx_h2_buf_add(&s->resp, name, nlen) || !lx_h2_buf_adds(&s->resp, ": ") || !lx_h2_buf_add(&s->resp, val, vlen) || !lx_h2_buf_adds(&s->resp, "\r\n")) {
        *msg = lx_net_lit("HTTP/2: 内存不足");
        return 0;
    }
    if (s->resp.n > 1048576) {
        *msg = lx_net_lit("HTTP/2: 响应头超过上限");
        return 0;
    }
    return 1;
}
int lx_h2_decode_hblock(lx_h2_conn *c, lx_h2_stream *s, lx_str *msg) {
    const unsigned char *buf = (const unsigned char *)s->hblock.p;
    int64_t len = s->hblock.n;
    int64_t pos = 0;
    while (pos < len) {
        unsigned char b = buf[pos];
        char *name = NULL; int64_t nlen = 0;
        char *val = NULL; int64_t vlen = 0;
        if (b & 0x80) {
            uint64_t idx = 0;
            if (!lx_h2_hpack_int(buf, len, &pos, 7, &idx)) { *msg = lx_net_lit("HTTP/2: HPACK 索引头损坏"); return 0; }
            if (!lx_h2_tbl_get(c, idx, &name, &nlen, &val, &vlen)) { *msg = lx_net_lit("HTTP/2: HPACK 索引越界"); return 0; }
            if (!lx_h2_stream_process_hdr(s, name, nlen, val, vlen, msg)) { free(name); free(val); return 0; }
            free(name); free(val);
        } else if (0x40 == (b & 0xC0)) {
            uint64_t idx = 0;
            if (!lx_h2_hpack_int(buf, len, &pos, 6, &idx)) { *msg = lx_net_lit("HTTP/2: HPACK 字面量头损坏"); return 0; }
            if (idx != 0) {
                char *dummy_v = NULL; int64_t dummy_vl = 0;
                if (!lx_h2_tbl_get(c, idx, &name, &nlen, &dummy_v, &dummy_vl)) { *msg = lx_net_lit("HTTP/2: HPACK 索引越界"); return 0; }
                free(dummy_v);
            } else if (!lx_h2_hpack_string(buf, len, &pos, &name, &nlen)) {
                *msg = lx_net_lit("HTTP/2: HPACK 头名称损坏"); return 0;
            }
            if (!lx_h2_hpack_string(buf, len, &pos, &val, &vlen)) { free(name); *msg = lx_net_lit("HTTP/2: HPACK 头值损坏"); return 0; }
            lx_h2_dyn_add(c, name, nlen, val, vlen);
            lx_h2_dyn_trim(c);
            if (!lx_h2_stream_process_hdr(s, name, nlen, val, vlen, msg)) { free(name); free(val); return 0; }
            free(name); free(val);
        } else if (0x20 == (b & 0xE0)) {
            uint64_t ns = 0;
            if (!lx_h2_hpack_int(buf, len, &pos, 5, &ns)) { *msg = lx_net_lit("HTTP/2: HPACK 动态表更新损坏"); return 0; }
            if (ns > 4096) { *msg = lx_net_lit("HTTP/2: HPACK 动态表超过上限"); return 0; }
            c->dyn_max = (int64_t)ns;
            lx_h2_dyn_trim(c);
        } else if (0x00 == (b & 0xF0) || 0x10 == (b & 0xF0)) {
            uint64_t idx = 0;
            if (!lx_h2_hpack_int(buf, len, &pos, 4, &idx)) { *msg = lx_net_lit("HTTP/2: HPACK 字面量头损坏"); return 0; }
            if (idx != 0) {
                char *dummy_v = NULL; int64_t dummy_vl = 0;
                if (!lx_h2_tbl_get(c, idx, &name, &nlen, &dummy_v, &dummy_vl)) { *msg = lx_net_lit("HTTP/2: HPACK 索引越界"); return 0; }
                free(dummy_v);
            } else if (!lx_h2_hpack_string(buf, len, &pos, &name, &nlen)) {
                *msg = lx_net_lit("HTTP/2: HPACK 头名称损坏"); return 0;
            }
            if (!lx_h2_hpack_string(buf, len, &pos, &val, &vlen)) { free(name); *msg = lx_net_lit("HTTP/2: HPACK 头值损坏"); return 0; }
            if (!lx_h2_stream_process_hdr(s, name, nlen, val, vlen, msg)) { free(name); free(val); return 0; }
            free(name); free(val);
        } else {
            *msg = lx_net_lit("HTTP/2: HPACK 头块非法");
            return 0;
        }
    }
    if (!s->headers_done) {
        if (!s->have_status) { *msg = lx_net_lit("HTTP/2: 响应缺少 :status"); return 0; }
        if (!lx_h2_buf_adds(&s->resp, "\r\n")) { *msg = lx_net_lit("HTTP/2: 内存不足"); return 0; }
        s->headers_done = 1;
    }
    s->hblock.n = 0;
    return 1;
}
void lx_h2_conn_destroy(lx_h2_conn *c) {
    int32_t i = 0;
    for (; i < c->dyn_len; i++) { free(c->dyn[i].name); free(c->dyn[i].val); }
    free(c->dyn);
    free(c->host);
    free(c->unix_path);
    free(c->addrs);
    free(c->wbuf.p);
    free(c->rbuf.p);
    free(c);
}
void lx_h2_conn_release(lx_h2_conn *c) {
    if (!c) return;
    c->refs -= 1;
    if (c->refs <= 0) lx_h2_conn_destroy(c);
}
void lx_h2_stream_destroy(lx_h2_stream *s) {
    if (!s) return;
    free(s->req_body);
    free(s->method);
    free(s->path);
    free(s->authority);
    free(s->headers_blob);
    free(s->hblock.p);
    free(s->resp.p);
    free(s);
}
void lx_h2_stream_detach(lx_h2_conn *c, lx_h2_stream *s) {
    if (!s->in_list || !c) return;
    lx_h2_stream **pp = &c->streams;
    while (*pp) {
        if (*pp == s) { *pp = s->next; break; }
        pp = &(*pp)->next;
    }
    s->next = NULL;
    s->in_list = 0;
    s->conn = NULL;
    if (c->streams == NULL) c->idle_since = lx_now_ms();
    lx_h2_conn_release(c);
}
int32_t lx_h2_active_streams(lx_h2_conn *c) {
    int32_t n = 0;
    lx_h2_stream *s = c->streams;
    while (s) {
        if (s->st == 0) n++;
        s = s->next;
    }
    return n;
}
int32_t lx_h2_has_capacity(lx_h2_conn *c) {
    if (!c || c->dead || c->closing) return 0;
    /* 建连/握手/读初始 SETTINGS 期间只让「第一个流」推进这条连接：
       否则并发请求会在不知道对端 SETTINGS_MAX_CONCURRENT_STREAMS 的情况下
       抢先开流，被服务端按超限拒绝。 */
    if (!c->peer_settings_seen && c->streams != NULL) return 0;
    if (c->peer_max_streams > 0 && (int64_t)lx_h2_active_streams(c) >= c->peer_max_streams) return 0;
    return 1;
}
int32_t lx_h2_idempotent_method(lx_str m) {
    static const char *names[4] = { "GET", "HEAD", "OPTIONS", "TRACE" };
    for (int32_t i = 0; i < 4; i++) {
        int64_t l = (int64_t)strlen(names[i]);
        if (m.len == l && memcmp(m.data, names[i], (size_t)l) == 0) return 1;
    }
    return 0;
}
void lx_h2_stream_finish_ok(lx_h2_conn *c, lx_h2_stream *s) {
    if (s->st != 0) return;
    if (!s->headers_done) {
        s->st = 2;
        s->err = lx_net_lit("HTTP/2: 响应不完整");
    } else {
        s->st = 1;
    }
    lx_h2_stream_detach(c, s);
    lx_h2_gen++;
    lx_fdw_wake_fd(c->fd);
}
void lx_h2_stream_fail(lx_h2_conn *c, lx_h2_stream *s, lx_str msg) {
    if (s->st != 0) return;
    s->st = 2;
    s->err = msg;
    lx_h2_stream_detach(c, s);
    lx_h2_gen++;
    lx_fdw_wake_fd(c->fd);
}
void lx_h2_conn_fail(lx_h2_conn *c, lx_str msg) {
    if (!c || c->dead) return;
    c->dead = 1;
    c->state = LX_H2_DEAD;
    c->err = msg;
    int64_t dying_fd = c->fd;
    if (c->tls_sess) { lx_tls_session_free(c->tls_sess); c->tls_sess = 0; }
    if (c->fd >= 0) {
        lx_str tmp = (lx_str){ NULL, 0 };
        lx_net_close(c->fd, &tmp);
        c->fd = -1;
    }
    /* fd 已关闭：等它的请求再也收不到事件，这里主动唤醒（关 fd 之前记下号，
       避免 fd 复用后误唤醒别的连接） */
    lx_h2_gen++;
    if (dying_fd >= 0) lx_fdw_wake_fd(dying_fd);
    if (c->in_pool) {
        lx_h2_conn **pp = &lx_h2_pool;
        while (*pp) {
            if (*pp == c) { *pp = c->pool_next; break; }
            pp = &(*pp)->pool_next;
        }
        c->pool_next = NULL;
        c->in_pool = 0;
        c->refs -= 1;
    }
    lx_h2_stream *s = c->streams;
    c->streams = NULL;
    if (c->refs <= 0) { lx_h2_conn_destroy(c); return; }
    while (s) {
        lx_h2_stream *nx = s->next;
        s->next = NULL;
        s->in_list = 0;
        s->conn = NULL;
        if (s->st == 0) { s->st = 2; s->err = msg; }
        c->refs -= 1;
        if (c->refs <= 0) { lx_h2_conn_destroy(c); return; }
        s = nx;
    }
    if (c->refs <= 0) lx_h2_conn_destroy(c);
}
void lx_h2_pool_gc(void) {
    static int64_t limit = -1;
    if (limit < 0) {
        limit = 60000;
        const char *env = getenv("LX_H2_IDLE_MS");
        if (env && *env) {
            int64_t v = (int64_t)atoll(env);
            if (v >= 0) limit = v;
        }
    }
    int64_t now = lx_now_ms();
    lx_h2_conn *c = lx_h2_pool;
    while (c) {
        lx_h2_conn *nx = c->pool_next;
        if (!c->dead && c->streams == NULL
            && (c->closing || (c->idle_since > 0 && now - c->idle_since >= limit))) {
            lx_h2_conn_fail(c, lx_net_lit("HTTP/2: 空闲连接已关闭"));
        }
        c = nx;
    }
}
int32_t lx_h2_pool_close_all(void) {
    int32_t n = 0;
    pthread_mutex_lock(&lx_h2_mtx);
    lx_h2_conn *c = lx_h2_pool;
    while (c) {
        lx_h2_conn *nx = c->pool_next;
        c->closing = 1;
        if (!c->dead && c->streams == NULL) {
            lx_h2_conn_fail(c, lx_net_lit("HTTP/2: 连接池已关闭"));
            n++;
        }
        c = nx;
    }
    pthread_mutex_unlock(&lx_h2_mtx);
    return n;
}
int32_t lx_net_h2_close_all(void) {
    return lx_h2_pool_close_all();
}
void lx_h2_yield_ms(int32_t ms) {
#ifdef _WIN32
    Sleep((DWORD)ms);
#else
    struct timespec ts;
    ts.tv_sec = (time_t)(ms / 1000);
    ts.tv_nsec = (long)(ms % 1000) * 1000000L;
    nanosleep(&ts, NULL);
#endif
}
lx_h2_conn *lx_h2_get_conn(lx_anet_h2_env *e) {
    lx_h2_conn *c = lx_h2_pool;
    while (c) {
        if (!c->dead && !c->closing && c->in_pool && c->tls == e->tls && c->port == e->port
            && c->unix_path_len == e->unix_path.len
            && (c->unix_path_len == 0 || memcmp(c->unix_path, e->unix_path.data, (size_t)e->unix_path.len) == 0)
            && c->host_len == e->host.len && memcmp(c->host, e->host.data, (size_t)e->host.len) == 0) {
            c->reused = 1;
            c->refs += 1;
            return c;
        }
        c = c->pool_next;
    }
    char *hc = (char *)malloc((size_t)e->host.len + 1);
    if (!hc) return NULL;
    if (e->host.len > 0) memcpy(hc, e->host.data, (size_t)e->host.len);
    hc[e->host.len] = '\0';
    c = (lx_h2_conn *)calloc(1, sizeof(lx_h2_conn));
    if (!c) { free(hc); return NULL; }
    c->host = hc;
    c->host_len = e->host.len;
    if (e->unix_path.len > 0) {
        c->unix_path = (char *)malloc((size_t)e->unix_path.len + 1);
        if (!c->unix_path) { free(hc); free(c); return NULL; }
        memcpy(c->unix_path, e->unix_path.data, (size_t)e->unix_path.len);
        c->unix_path[e->unix_path.len] = '\0';
        c->unix_path_len = e->unix_path.len;
    }
    c->port = e->port;
    c->tls = e->tls;
    c->fd = -1;
    c->state = LX_H2_NEW;
    c->peer_max_frame = 16384;
    c->peer_initial_win = 65535;
    c->conn_send_win = 65535;
    c->next_sid = 1;
    c->dyn_max = 4096;
    c->refs = 1; /* 连接池持有 */
    c->in_pool = 1;
    c->pool_next = lx_h2_pool;
    lx_h2_pool = c;
    c->refs += 1; /* 本次流持有 */
    return c;
}
char *lx_h2_dup_str(lx_str s, int64_t *outlen) {
    char *p = (char *)malloc((size_t)s.len + 1);
    if (!p) return NULL;
    if (s.len > 0) memcpy(p, s.data, (size_t)s.len);
    p[s.len] = '\0';
    *outlen = s.len;
    return p;
}
lx_h2_stream *lx_h2_stream_create(lx_h2_conn *c, lx_anet_h2_env *e) {
    lx_h2_stream *s = (lx_h2_stream *)calloc(1, sizeof(lx_h2_stream));
    if (!s) return NULL;
    s->conn = c;
    s->reused = c->reused;
    s->send_win = (int32_t)c->peer_initial_win;
    s->method = lx_h2_dup_str(e->method, &s->method_len);
    s->path = lx_h2_dup_str(e->path, &s->path_len);
    s->authority = lx_h2_dup_str(e->authority, &s->authority_len);
    s->headers_blob = lx_h2_dup_str(e->headers, &s->headers_len);
    s->req_body_len = e->body_len;
    if (e->body_len > 0) {
        s->req_body = (char *)malloc((size_t)e->body_len);
        if (s->req_body) memcpy(s->req_body, e->body_data, (size_t)e->body_len);
    }
    if (!s->method || !s->path || !s->authority || !s->headers_blob || (e->body_len > 0 && !s->req_body)) {
        lx_h2_stream_destroy(s);
        lx_h2_conn_release(c);
        return NULL;
    }
    s->next = c->streams;
    c->streams = s;
    s->in_list = 1;
    return s;
}
void lx_h2_conn_init_ready(lx_h2_conn *c) {
    lx_h2_buf_adds(&c->wbuf, "PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n");
    static const unsigned char set_enable_push[6] = { 0, 2, 0, 0, 0, 0 };
    lx_h2_put_frame(c, 4, 0, 0, (const char *)set_enable_push, 6);
}
int32_t lx_h2_conn_step(lx_h2_conn *c, int32_t *evt, lx_str *msg) {
    (void)evt;
    if (c->state == LX_H2_DEAD) { *msg = c->err.len ? c->err : lx_net_lit("HTTP/2: 连接已关闭"); return 2; }
    if (c->state == LX_H2_READY) return 0;
    if (c->host_len <= 0) { *msg = lx_net_lit("HTTP/2: 主机名为空"); return 2; }
    if (c->port <= 0 || c->port > 65535) { *msg = lx_net_lit("HTTP/2: 端口必须在 1..65535"); return 2; }
    if (!c->addrs) {
        lx_dns_addr *addrs = NULL; int32_t n = 0;
        lx_str hs = (lx_str){ c->host, c->host_len };
        int32_t lit = lx_dns_literal(hs, c->port, &addrs, &n);
        if (lit == 2) { *msg = lx_net_lit("HTTP/2: 内存不足"); return 2; }
        if (lit == 1) {
            char *h = lx_dns_cstr(hs);
            if (!h) { *msg = lx_net_lit("HTTP/2: 内存不足"); return 2; }
            char portbuf[16];
            snprintf(portbuf, sizeof portbuf, "%d", (int)c->port);
            int32_t gai = 0, oom = 0;
            int32_t rr = lx_dns_resolve_cstr(h, portbuf, &addrs, &n, &gai, &oom);
            free(h);
            if (rr != 0 || oom || n <= 0) { *msg = lx_net_lit("HTTP/2: 域名解析失败"); return 2; }
        }
        c->addrs = addrs; c->naddrs = n; c->next_idx = 0;
        if (n <= 0) { *msg = lx_net_lit("HTTP/2: 域名解析失败"); return 2; }
    }
    /* 建连与 TLS 握手在 lx_h2_mtx 保护下阻塞推进：多路复用共享同一连接的
       多个任务不会并发重入握手，也不会在 connect 完成前提前 SSL_connect。 */
    if (c->state == LX_H2_NEW || c->state == LX_H2_CONNECTING) {
        if (c->unix_path_len > 0) {
            if (c->fd < 0) {
                int64_t fd = -1;
                lx_str um = (lx_str){ NULL, 0 };
                lx_str up = (lx_str){ c->unix_path, c->unix_path_len };
                int32_t ur = lx_net_unix_connect(up, &fd, &um);
                if (ur != 0) { *msg = um.len ? um : lx_net_lit("HTTP/2: 连接失败"); return 2; }
#ifndef _WIN32
                { int fl = fcntl((int)fd, F_GETFL, 0); if (fl >= 0) fcntl((int)fd, F_SETFL, fl | O_NONBLOCK); }
#endif
                c->fd = fd;
            }
            c->state = LX_H2_CONNECTING;
        }
        while (c->unix_path_len <= 0) {
            if (c->fd < 0) {
                int64_t fd = -1; int32_t ni = 0; lx_str m = (lx_str){ NULL, 0 };
                int32_t rc = lx_anet_connect_begin(c->addrs, c->naddrs, c->next_idx, &ni, &fd, &m);
                c->next_idx = ni;
                c->fd = fd;
                if (rc == 2) { *msg = m.len ? m : lx_net_lit("HTTP/2: 连接失败"); return 2; }
                c->state = LX_H2_CONNECTING;
            }
            if (c->state == LX_H2_CONNECTING) {
                lx_fdw_block(c->fd, 2);
                lx_str m = (lx_str){ NULL, 0 };
                if (lx_anet_connect_finish(c->fd, &m) != 0) {
                    lx_str tmp = (lx_str){ NULL, 0 };
                    lx_net_close(c->fd, &tmp);
                    c->fd = -1;
                    if (c->next_idx < c->naddrs) continue;
                    *msg = m.len ? m : lx_net_lit("HTTP/2: 连接失败");
                    return 2;
                }
            }
            break;
        }
        if (c->tls) {
            lx_str hs = (lx_str){ c->host, c->host_len };
            lx_str m2 = (lx_str){ NULL, 0 };
            int64_t sess = lx_tls_session_open_ex(c->fd, hs, 1, &m2);
            if (!sess) { *msg = m2.len ? m2 : lx_net_lit("TLS 初始化失败"); return 2; }
            c->tls_sess = sess;
            c->state = LX_H2_TLS;
        } else {
            c->state = LX_H2_READY;
            lx_h2_conn_init_ready(c);
            return 0;
        }
    }
    if (c->state == LX_H2_TLS) {
        for (;;) {
            int32_t ev = 0; lx_str m = (lx_str){ NULL, 0 };
            int32_t rc = lx_tls_handshake_step(c->tls_sess, &ev, &m);
            if (rc == 2) { *msg = m.len ? m : lx_net_lit("TLS 握手失败"); return 2; }
            if (rc == 1) { lx_fdw_block(c->fd, ev ? ev : 1); continue; }
            break;
        }
        c->state = LX_H2_READY;
        lx_h2_conn_init_ready(c);
        return 0;
    }
    return 0;
}
int32_t lx_h2_flush(lx_h2_conn *c, int32_t *evt, lx_str *msg) {
    while (c->woff < c->wbuf.n) {
        int64_t n = 0; int32_t ev = 0; lx_str m = (lx_str){ NULL, 0 };
        int32_t rc = lx_anet_send_once(c->fd, c->tls_sess, c->wbuf.p + c->woff, c->wbuf.n - c->woff, &n, &ev, &m);
        if (rc == 0) { c->woff += n; continue; }
        if (rc == 1) { *evt = ev ? ev : 2; return 1; }
        *msg = m.len ? m : lx_net_lit("HTTP/2: 发送失败");
        return 2;
    }
    c->wbuf.n = 0;
    c->woff = 0;
    return 0;
}
lx_h2_stream *lx_h2_find_stream(lx_h2_conn *c, uint32_t sid) {
    lx_h2_stream *s = c->streams;
    while (s) {
        if (s->id == (int32_t)sid) return s;
        s = s->next;
    }
    return NULL;
}
int lx_h2_send_window_update(lx_h2_conn *c, uint32_t sid, uint32_t inc) {
    unsigned char p[4];
    p[0] = (unsigned char)((inc >> 24) & 0x7F);
    p[1] = (unsigned char)((inc >> 16) & 0xFF);
    p[2] = (unsigned char)((inc >> 8) & 0xFF);
    p[3] = (unsigned char)(inc & 0xFF);
    return lx_h2_put_frame(c, 8, 0, sid, (const char *)p, 4);
}
void lx_h2_stream_send_body(lx_h2_conn *c, lx_h2_stream *s) {
    if (s->end_sent) return;
    while (s->body_off < s->req_body_len) {
        if (c->conn_send_win <= 0 || s->send_win <= 0) return;
        int64_t chunk = s->req_body_len - s->body_off;
        chunk = lx_h2_min64(chunk, c->peer_max_frame);
        chunk = lx_h2_min64(chunk, c->conn_send_win);
        chunk = lx_h2_min64(chunk, (int64_t)s->send_win);
        if (chunk <= 0) return;
        int last = (s->body_off + chunk >= s->req_body_len);
        if (!lx_h2_put_frame(c, 0, last ? 0x1 : 0, (uint32_t)s->id, s->req_body + s->body_off, chunk)) return;
        s->body_off += chunk;
        c->conn_send_win -= chunk;
        s->send_win -= (int32_t)chunk;
        s->sent_any = 1;
        if (last) s->end_sent = 1;
    }
}
int lx_h2_stream_send_head(lx_h2_conn *c, lx_h2_stream *s, lx_str *msg) {
    if (s->headers_sent) return 1;
    if (s->path_len <= 0 || s->path[0] != '/') { *msg = lx_net_lit("HTTP/2: :path 必须以 / 开头"); return 0; }
    lx_h2_buf hb = { NULL, 0, 0 };
    if (!lx_h2_encode_request(c, s, &hb, msg)) { lx_h2_buf_free(&hb); return 0; }
    s->id = (int32_t)c->next_sid;
    c->next_sid += 2;
    int64_t maxf = c->peer_max_frame > 0 ? c->peer_max_frame : 16384;
    int64_t off = 0;
    int first = 1;
    while (off < hb.n) {
        int64_t chunk = lx_h2_min64(maxf, hb.n - off);
        int last = (off + chunk >= hb.n);
        uint8_t flags = 0;
        if (last) flags |= 0x4;
        if (first && s->req_body_len == 0) flags |= 0x1;
        uint8_t type = first ? 1 : 9;
        if (!lx_h2_put_frame(c, type, flags, (uint32_t)s->id, hb.p + off, chunk)) {
            lx_h2_buf_free(&hb);
            *msg = lx_net_lit("HTTP/2: 内存不足");
            return 0;
        }
        off += chunk;
        first = 0;
    }
    lx_h2_buf_free(&hb);
    s->headers_sent = 1;
    s->sent_any = 1;
    if (s->req_body_len == 0) s->end_sent = 1;
    return 1;
}
void lx_h2_stream_proto_fail(lx_h2_conn *c, lx_h2_stream *s, lx_str msg) {
    if (s->st != 0) return;
    if (s->headers_sent && s->id > 0) {
        unsigned char p[4] = { 0, 0, 0, 1 };
        lx_h2_put_frame(c, 3, 0, (uint32_t)s->id, (const char *)p, 4);
    }
    lx_h2_stream_fail(c, s, msg);
}
int32_t lx_h2_process_frame(lx_h2_conn *c, uint8_t type, uint8_t flags, uint32_t sid, const char *payload, int64_t flen, lx_str *msg) {
    const unsigned char *p = (const unsigned char *)payload;
    if (type == 4) { /* SETTINGS */
        if (sid != 0) { *msg = lx_net_lit("HTTP/2: SETTINGS 帧 stream 必须为 0"); return 2; }
        if (flen % 6 != 0) { *msg = lx_net_lit("HTTP/2: SETTINGS 帧长度非法"); return 2; }
        if (!(flags & 0x1)) {
            int64_t i = 0;
            for (; i < flen; i += 6) {
                uint16_t id = (uint16_t)((p[i] << 8) | p[i + 1]);
                uint32_t val = ((uint32_t)p[i + 2] << 24) | ((uint32_t)p[i + 3] << 16) | ((uint32_t)p[i + 4] << 8) | (uint32_t)p[i + 5];
                if (id == 4) {
                    if (val > 0x7FFFFFFFU) { *msg = lx_net_lit("HTTP/2: SETTINGS 初始窗口非法"); return 2; }
                    int64_t delta = (int64_t)val - c->peer_initial_win;
                    c->peer_initial_win = (int64_t)val;
                    lx_h2_stream *s = c->streams;
                    while (s) {
                        int64_t nw = (int64_t)s->send_win + delta;
                        if (nw > 0x7FFFFFFFLL) nw = 0x7FFFFFFFLL;
                        if (nw < -0x7FFFFFFFLL) nw = -0x7FFFFFFFLL;
                        s->send_win = (int32_t)nw;
                        s = s->next;
                    }
                } else if (id == 3) {
                    /* MAX_CONCURRENT_STREAMS：此后在这条连接上开新流前先看空位 */
                    c->peer_max_streams = (int64_t)val;
                } else if (id == 5) {
                    if (val < 16384 || val > 16777215U) { *msg = lx_net_lit("HTTP/2: SETTINGS 最大帧长非法"); return 2; }
                    c->peer_max_frame = (int64_t)val;
                }
            }
            if (!lx_h2_put_frame(c, 4, 0x1, 0, NULL, 0)) { *msg = lx_net_lit("HTTP/2: 内存不足"); return 2; }
            c->peer_settings_seen = 1;
        }
        return 0;
    }
    if (type == 6) { /* PING */
        if (flen != 8 || sid != 0) { *msg = lx_net_lit("HTTP/2: PING 帧非法"); return 2; }
        if (!(flags & 0x1)) {
            if (!lx_h2_put_frame(c, 6, 0x1, 0, payload, 8)) { *msg = lx_net_lit("HTTP/2: 内存不足"); return 2; }
        }
        return 0;
    }
    if (type == 8) { /* WINDOW_UPDATE */
        if (flen != 4) { *msg = lx_net_lit("HTTP/2: WINDOW_UPDATE 帧长度非法"); return 2; }
        uint32_t inc = (((uint32_t)p[0] << 24) | ((uint32_t)p[1] << 16) | ((uint32_t)p[2] << 8) | (uint32_t)p[3]) & 0x7FFFFFFFU;
        if (inc == 0) { *msg = lx_net_lit("HTTP/2: WINDOW_UPDATE 增量不能为 0"); return 2; }
        if (sid == 0) {
            c->conn_send_win += (int64_t)inc;
            if (c->conn_send_win > 0x7FFFFFFFLL) c->conn_send_win = 0x7FFFFFFFLL;
        } else {
            lx_h2_stream *s = lx_h2_find_stream(c, sid);
            if (s) {
                int64_t nw = (int64_t)s->send_win + (int64_t)inc;
                if (nw > 0x7FFFFFFFLL) nw = 0x7FFFFFFFLL;
                s->send_win = (int32_t)nw;
            }
        }
        return 0;
    }
    if (type == 3) { /* RST_STREAM */
        if (flen != 4 || sid == 0) { *msg = lx_net_lit("HTTP/2: RST_STREAM 帧非法"); return 2; }
        lx_h2_stream *s = lx_h2_find_stream(c, sid);
        if (s) lx_h2_stream_fail(c, s, lx_net_lit("HTTP/2: 流被对端重置"));
        return 0;
    }
    if (type == 7) { /* GOAWAY */
        *msg = lx_net_lit("HTTP/2: 连接收到 GOAWAY");
        return 2;
    }
    if (type == 5) { /* PUSH_PROMISE（客户端已禁用推送） */
        *msg = lx_net_lit("HTTP/2: 服务器不应发送 PUSH_PROMISE");
        return 2;
    }
    if (type == 2 || type == 10 || type == 11) return 0; /* PRIORITY / ALTSVC / ORIGIN：忽略 */
    if (type == 0) { /* DATA */
        if (sid == 0) { *msg = lx_net_lit("HTTP/2: DATA 帧 stream 不能为 0"); return 2; }
        if (flen > 0) lx_h2_send_window_update(c, 0, (uint32_t)flen);
        lx_h2_stream *s = lx_h2_find_stream(c, sid);
        if (!s || s->st != 0) return 0;
        if (flen > 0) lx_h2_send_window_update(c, sid, (uint32_t)flen);
        int64_t off = 0, pad = 0;
        if (flags & 0x8) {
            if (flen < 1) { lx_h2_stream_proto_fail(c, s, lx_net_lit("HTTP/2: DATA 填充非法")); return 0; }
            pad = (int64_t)p[0];
            off = 1;
        }
        if (pad > flen - off) { lx_h2_stream_proto_fail(c, s, lx_net_lit("HTTP/2: DATA 填充超过帧长")); return 0; }
        int64_t dlen = flen - off - pad;
        if (!s->headers_done) {
            lx_h2_stream_proto_fail(c, s, lx_net_lit("HTTP/2: 响应顺序非法"));
            return 0;
        }
        if (dlen > 0) {
            if (s->resp.n + dlen > 68157440) {
                lx_h2_stream_proto_fail(c, s, lx_net_lit("HTTP/2: 响应体超过 64 MiB 上限"));
                return 0;
            }
            if (!lx_h2_buf_add(&s->resp, payload + off, dlen)) {
                lx_h2_stream_fail(c, s, lx_net_lit("HTTP/2: 内存不足"));
                return 0;
            }
        }
        if (flags & 0x1) {
            s->end_recv = 1;
            lx_h2_stream_finish_ok(c, s);
        }
        return 0;
    }
    if (type == 1) { /* HEADERS */
        if (sid == 0) { *msg = lx_net_lit("HTTP/2: HEADERS 帧 stream 不能为 0"); return 2; }
        lx_h2_stream *s = lx_h2_find_stream(c, sid);
        if (!s || s->st != 0) return 0;
        if (s->waiting_cont) { lx_h2_stream_proto_fail(c, s, lx_net_lit("HTTP/2: HEADERS 与 CONTINUATION 交错")); return 0; }
        int64_t off = 0, pad = 0;
        if (flags & 0x8) {
            if (flen < 1) { lx_h2_stream_proto_fail(c, s, lx_net_lit("HTTP/2: HEADERS 填充非法")); return 0; }
            pad = (int64_t)p[0];
            off = 1;
        }
        if (flags & 0x20) {
            if (flen < off + 5) { lx_h2_stream_proto_fail(c, s, lx_net_lit("HTTP/2: HEADERS 优先级字段非法")); return 0; }
            off += 5;
        }
        if (pad > flen - off) { lx_h2_stream_proto_fail(c, s, lx_net_lit("HTTP/2: HEADERS 填充超过帧长")); return 0; }
        s->hblock.n = 0;
        if (!lx_h2_buf_add(&s->hblock, payload + off, flen - off - pad)) {
            lx_h2_stream_fail(c, s, lx_net_lit("HTTP/2: 内存不足"));
            return 0;
        }
        s->pending_end = (flags & 0x1) ? 1 : 0;
        if (flags & 0x4) {
            lx_str dm = (lx_str){ NULL, 0 };
            if (!lx_h2_decode_hblock(c, s, &dm)) {
                lx_h2_stream_proto_fail(c, s, dm.len ? dm : lx_net_lit("HTTP/2: 响应头解码失败"));
                return 0;
            }
            if (s->st == 0 && s->pending_end) {
                s->end_recv = 1;
                lx_h2_stream_finish_ok(c, s);
            }
        } else {
            s->waiting_cont = 1;
        }
        return 0;
    }
    if (type == 9) { /* CONTINUATION */
        if (sid == 0) { *msg = lx_net_lit("HTTP/2: CONTINUATION 帧 stream 不能为 0"); return 2; }
        lx_h2_stream *s = lx_h2_find_stream(c, sid);
        if (!s || s->st != 0) return 0;
        if (!s->waiting_cont) { lx_h2_stream_proto_fail(c, s, lx_net_lit("HTTP/2: 意外的 CONTINUATION")); return 0; }
        if (!lx_h2_buf_add(&s->hblock, payload, flen)) {
            lx_h2_stream_fail(c, s, lx_net_lit("HTTP/2: 内存不足"));
            return 0;
        }
        if (flags & 0x4) {
            s->waiting_cont = 0;
            lx_str dm = (lx_str){ NULL, 0 };
            if (!lx_h2_decode_hblock(c, s, &dm)) {
                lx_h2_stream_proto_fail(c, s, dm.len ? dm : lx_net_lit("HTTP/2: 响应头解码失败"));
                return 0;
            }
            if (s->st == 0 && s->pending_end) {
                s->end_recv = 1;
                lx_h2_stream_finish_ok(c, s);
            }
        }
        return 0;
    }
    return 0; /* 未知帧类型忽略 */
}
int32_t lx_h2_parse_buffered(lx_h2_conn *c, lx_str *msg) {
    while (c->rbuf.n - c->roff >= 9) {
        const unsigned char *h = (const unsigned char *)c->rbuf.p + c->roff;
        int64_t flen = ((int64_t)h[0] << 16) | ((int64_t)h[1] << 8) | (int64_t)h[2];
        uint8_t type = h[3];
        uint8_t flags = h[4];
        uint32_t sid = ((uint32_t)(h[5] & 0x7F) << 24) | ((uint32_t)h[6] << 16) | ((uint32_t)h[7] << 8) | (uint32_t)h[8];
        if (flen > 16384) { *msg = lx_net_lit("HTTP/2: 帧超过最大长度"); return 2; }
        if (c->rbuf.n - c->roff < 9 + flen) break;
        int32_t pr = lx_h2_process_frame(c, type, flags, sid, c->rbuf.p + c->roff + 9, flen, msg);
        c->roff += 9 + flen;
        if (pr == 2) return 2;
    }
    if (c->roff == c->rbuf.n) {
        c->rbuf.n = 0;
        c->roff = 0;
    } else if (c->roff > 0) {
        memmove(c->rbuf.p, c->rbuf.p + c->roff, (size_t)(c->rbuf.n - c->roff));
        c->rbuf.n -= c->roff;
        c->roff = 0;
    }
    return 0;
}
int32_t lx_h2_conn_read(lx_h2_conn *c, int32_t *evt, lx_str *msg) {
    int32_t loops = 0;
    for (;;) {
        int32_t pr = lx_h2_parse_buffered(c, msg);
        if (pr == 2) { lx_h2_conn_fail(c, *msg); return 2; }
        if (loops >= 64) { *evt = 1; return 1; }
        char *chunk = NULL; int64_t clen = 0; int32_t ev = 0; lx_str m = (lx_str){ NULL, 0 };
        int32_t rc = lx_anet_recv_once(c->fd, c->tls_sess, 65536, &chunk, &clen, &ev, &m);
        if (rc == 2) {
            free(chunk);
            *msg = m.len ? m : lx_net_lit("HTTP/2: 接收失败");
            lx_h2_conn_fail(c, *msg);
            return 2;
        }
        if (rc == 1) { *evt = ev ? ev : 1; return 1; }
        if (clen == 0) {
            free(chunk);
            *msg = lx_net_lit("HTTP/2: 连接提前关闭");
            lx_h2_conn_fail(c, *msg);
            return 2;
        }
        int ok = lx_h2_buf_add(&c->rbuf, chunk, clen);
        free(chunk);
        if (!ok) {
            *msg = lx_net_lit("HTTP/2: 内存不足");
            lx_h2_conn_fail(c, *msg);
            return 2;
        }
        loops++;
    }
}
int32_t lx_h2_drive_stream(lx_h2_stream *s, int64_t *wait_fd, int32_t *wait_evt, lx_str *msg) {
    lx_h2_conn *c = s->conn;
    int32_t ev = 0;
    int32_t cr = lx_h2_conn_step(c, &ev, msg);
    if (cr == 2) { lx_h2_conn_fail(c, *msg); return 2; }
    if (cr == 1) { *wait_fd = c->fd; *wait_evt = ev ? ev : 2; return 1; }
    /* 一轮 = 发头 + 发体 + flush + 读。读到 WINDOW_UPDATE 后发送窗口可能刚解锁，
       本轮如果再挂起就永远等不到可读事件（对端在等 body），所以有空档就再转一圈。 */
    for (int32_t round = 0; round < 8; round++) {
        if (!s->headers_sent) {
            if (!lx_h2_stream_send_head(c, s, msg)) {
                lx_h2_stream_fail(c, s, *msg);
                return 2;
            }
        }
        lx_h2_stream_send_body(c, s);
        int32_t fe = 0;
        int32_t fr = lx_h2_flush(c, &fe, msg);
        if (fr == 2) { lx_h2_conn_fail(c, *msg); return 2; }
        int32_t re = 1;
        int32_t rr = lx_h2_conn_read(c, &re, msg);
        /* 初始 SETTINGS 已读入（并发上限等生效）：叫醒等在同一条连接上抢空位的任务 */
        if (c->peer_settings_seen && !c->ready_announced) {
            c->ready_announced = 1;
            lx_h2_gen++;
            lx_fdw_wake_fd(c->fd);
        }
        if (s->st == 1) return 0;
        if (s->st == 2) { *msg = s->err.len ? s->err : lx_net_lit("HTTP/2: 请求失败"); return 2; }
        if (rr == 2) return 2;
        if (fr == 0 && !s->end_sent && s->body_off < s->req_body_len
            && c->conn_send_win > 0 && s->send_win > 0) {
            continue;
        }
        int32_t evs = 0;
        if (fr == 1) evs |= (fe ? fe : 2);
        if (rr == 1) evs |= (re ? re : 1);
        if (evs == 0) evs = 1;
        *wait_fd = c->fd;
        *wait_evt = evs;
        return 1;
    }
    *wait_fd = c->fd;
    *wait_evt = 1;
    return 1;
}
void lx_h2_env_drop_stream(lx_anet_h2_env *e, int send_rst) {
    lx_h2_stream *s = e->stream;
    if (!s) return;
    if (s->in_list && s->conn) {
        lx_h2_conn *c = s->conn;
        if (send_rst && s->headers_sent && s->id > 0 && !s->end_sent) {
            unsigned char p[4] = { 0, 0, 0, 8 };
            if (lx_h2_put_frame(c, 3, 0, (uint32_t)s->id, (const char *)p, 4)) {
                int32_t ev = 0; lx_str m = (lx_str){ NULL, 0 };
                int32_t fr = lx_h2_flush(c, &ev, &m);
                if (fr == 2) lx_h2_conn_fail(c, m.len ? m : lx_net_lit("HTTP/2: 发送失败"));
            }
        }
        if (s->in_list) lx_h2_stream_detach(c, s);
        s->st = 2;
        s->err = lx_net_lit("cancelled");
    }
    lx_h2_stream_destroy(s);
    e->stream = NULL;
}
void lx_anet_h2_cancel(void *envv) {
    lx_anet_h2_env *e = (lx_anet_h2_env *)envv;
    if (e->wid) { lx_fdw_cancel(e->wid); e->wid = 0; }
    pthread_mutex_lock(&lx_h2_mtx);
    lx_h2_env_drop_stream(e, 1);
    pthread_mutex_unlock(&lx_h2_mtx);
    if (e->st != 2) { e->st = 2; e->have_result = 0; }
}
int lx_anet_h2_poll(void *envv, void *ret, void *w) {
    lx_anet_h2_env *e = (lx_anet_h2_env *)envv;
    lx_anet_res_vec *r = (lx_anet_res_vec *)ret;
    if (e->st == 2) {
        if (!e->have_result) {
            if (r) { r->tag = 1; r->u.Err.f0 = lx_net_lit("cancelled"); lx_gc_wb_region(r, sizeof(*r)); }
            e->have_result = 1;
        }
        return 0;
    }
    if (lx_check_cancelled()) {
        if (e->wid) { lx_fdw_cancel(e->wid); e->wid = 0; }
        pthread_mutex_lock(&lx_h2_mtx);
        lx_h2_env_drop_stream(e, 1);
        pthread_mutex_unlock(&lx_h2_mtx);
        e->st = 2; e->have_result = 1;
        if (r) { r->tag = 1; r->u.Err.f0 = lx_net_lit("cancelled"); lx_gc_wb_region(r, sizeof(*r)); }
        return 0;
    }
    for (;;) {
        if (e->st == 1) {
            if (e->wid) {
                if (!lx_fdw_consume(e->wid)) return 1;
                e->wid = 0;
            }
            e->st = 0;
        }
        int64_t wait_fd = -1;
        int32_t wait_evt = 0;
        int32_t again = 0;
        int32_t spin_ms = 0;
        int32_t outcome = 1;
        int32_t err_tag = 0;
        lx_str err_msg = (lx_str){ NULL, 0 };
        int32_t got_ok = 0;
        lx_anet_vec_u8 ok_val = { NULL, 0, 0 };
        pthread_mutex_lock(&lx_h2_mtx);
        lx_h2_stream *s = e->stream;
        if (s && s->st == 1) {
            outcome = 0;
        } else if (s && s->st == 2) {
            outcome = 2;
            err_msg = s->err.len ? s->err : lx_net_lit("HTTP/2: 请求失败");
        } else {
            if (!s) {
                lx_h2_pool_gc();
                lx_h2_conn *c = lx_h2_get_conn(e);
                if (!c) { outcome = 2; err_msg = lx_net_lit("HTTP/2: 内存不足"); }
                else if (!lx_h2_has_capacity(c)) {
                    /* 对端 SETTINGS_MAX_CONCURRENT_STREAMS 已占满：先把这一轮到达的帧读掉
                       （服务器可能刚提高上限，也可能发了 GOAWAY），再看有没有空位。
                       仍没有就挂在这条连接上等某个流结束时按 fd 唤醒——不另开连接，
                       否则服务端的并发上限就形同虚设。 */
                    int32_t pump_ev = 0;
                    if (c->state == LX_H2_READY) {
                        lx_str pm = (lx_str){ NULL, 0 };
                        int32_t pr = lx_h2_flush(c, &pump_ev, &pm);
                        if (pr == 2) lx_h2_conn_fail(c, pm.len ? pm : lx_net_lit("HTTP/2: 发送失败"));
                        if (!c->dead) {
                            pm = (lx_str){ NULL, 0 };
                            lx_h2_conn_read(c, &pump_ev, &pm);
                        }
                    }
                    int32_t ok_now = lx_h2_has_capacity(c);
                    int32_t dead_now = c->dead;
                    int64_t cap_fd = c->fd;
                    if (ok_now) {
                        s = lx_h2_stream_create(c, e);
                        if (!s) { outcome = 2; err_msg = lx_net_lit("HTTP/2: 内存不足"); }
                        else e->stream = s;
                    } else {
                        lx_h2_conn_release(c);
                        if (dead_now) {
                            again = 1; /* 连接已死：不等待，直接换一条新连接 */
                        } else if (cap_fd < 0) {
                            spin_ms = 1; /* 还在建连、没有 fd 可等：让出 1ms 再看 */
                        } else {
                            wait_fd = cap_fd;
                            wait_evt = pump_ev ? pump_ev : 1;
                            outcome = 1;
                        }
                    }
                }
                else {
                    s = lx_h2_stream_create(c, e);
                    if (!s) { outcome = 2; err_msg = lx_net_lit("HTTP/2: 内存不足"); }
                    else e->stream = s;
                }
            }
            if (s && outcome == 1) {
                int32_t dr = lx_h2_drive_stream(s, &wait_fd, &wait_evt, &err_msg);
                if (dr == 0) outcome = 0;
                else if (dr == 2) { outcome = 2; if (!err_msg.len) err_msg = s->err.len ? s->err : lx_net_lit("HTTP/2: 请求失败"); }
                else outcome = 1;
            }
        }
        if (outcome == 0 && s) {
            if (s->st == 1) {
                got_ok = 1;
                ok_val.data = s->resp.p;
                ok_val.len = s->resp.n;
                ok_val.cap = s->resp.cap;
                s->resp.p = NULL; s->resp.n = 0; s->resp.cap = 0;
            } else {
                outcome = 2;
                err_tag = 1;
                err_msg = s->err.len ? s->err : lx_net_lit("HTTP/2: 请求失败");
            }
        }
        if (outcome == 2 && !e->retried && s && s->reused && !s->headers_done
            && (!s->sent_any || lx_h2_idempotent_method(e->method))) {
            /* 陈旧连接重试：从池里复用的空闲连接被对端关掉时，请求常常写进了黑洞，
               一个响应字节都没收到。只对「没装配过任何帧」或幂等方法重放一次，
               避免非幂等请求在服务器上被跑两遍。坏连接已由 conn_fail 移出连接池，
               下一轮 lx_h2_get_conn 会新建连接。 */
            e->retried = 1;
            lx_h2_env_drop_stream(e, 0);
            pthread_mutex_unlock(&lx_h2_mtx);
            continue;
        }
        if (outcome == 0 || outcome == 2) {
            if (e->stream) { lx_h2_stream_destroy(e->stream); e->stream = NULL; }
            e->st = 2;
            e->have_result = 1;
            lx_h2_pool_gc();
            pthread_mutex_unlock(&lx_h2_mtx);
            if (r) {
                if (outcome == 0 && got_ok) {
                    r->tag = 0;
                    r->u.Ok.f0.data = ok_val.data;
                    r->u.Ok.f0.len = ok_val.len;
                    r->u.Ok.f0.cap = ok_val.cap;
                } else {
                    r->tag = 1;
                    r->u.Err.f0 = err_msg.len ? err_msg : lx_net_lit("HTTP/2: 请求失败");
                }
                lx_gc_wb_region(r, sizeof(*r));
            } else {
                free(ok_val.data);
            }
            return 0;
        }
        /* 记录等待代：判断完无空位/未完成后先解锁再注册 fd 等待项，中间存在
           「另一线程拿锁处理 SETTINGS/完成流并 wake_fd → 本线程才注册」的窗口，
           直接睡过去会一直等到对端 30s 超时关闭连接。注册后用等待代校验一次：
           期间状态变过就取消刚注册的等待项、回到循环顶部重新检查。 */
        uint64_t wait_gen = lx_h2_gen;
        int will_wait = (outcome == 1 && !spin_ms && !again && w);
        pthread_mutex_unlock(&lx_h2_mtx);
        if (spin_ms) { lx_h2_yield_ms(spin_ms); continue; }
        if (again) continue;
        if (wait_fd < 0) wait_fd = 0;
        if (wait_evt == 0) wait_evt = 1;
        if (!w) {
            /* 阻塞式任务（spawn 的工作线程、同步入口）没有 waker 可注册，只能直接
               睡在共享 fd 上；同连接的其他线程可能刚消费掉可读事件并改了状态，
               睡过去就再也收不到唤醒。先复查等待代，再用有界 poll 兜底竞争窗口。 */
            pthread_mutex_lock(&lx_h2_mtx);
            int changed_now = (lx_h2_gen != wait_gen);
            pthread_mutex_unlock(&lx_h2_mtx);
            if (changed_now) continue;
            lx_fdw_block_ms(wait_fd, wait_evt, 20);
            continue;
        }
        e->st = 1;
        e->wait_evt = wait_evt;
        e->wid = lx_fdw_register(wait_fd, wait_evt, w);
        if (will_wait) {
            pthread_mutex_lock(&lx_h2_mtx);
            int changed = (lx_h2_gen != wait_gen);
            pthread_mutex_unlock(&lx_h2_mtx);
            if (changed) {
                lx_fdw_cancel(e->wid);
                e->wid = 0;
                e->st = 0;
                continue;
            }
        }
        return 1;
    }
}
const lx_case_rec lx_case_upper_tbl[] = {
    {0x61,0x7A,-32}, {0xB5,0xB5,743}, {0xE0,0xF6,-32},
    {0xF8,0xFE,-32}, {0xFF,0xFF,121}, {0x101,0x101,-1},
    {0x103,0x103,-1}, {0x105,0x105,-1}, {0x107,0x107,-1},
    {0x109,0x109,-1}, {0x10B,0x10B,-1}, {0x10D,0x10D,-1},
    {0x10F,0x10F,-1}, {0x111,0x111,-1}, {0x113,0x113,-1},
    {0x115,0x115,-1}, {0x117,0x117,-1}, {0x119,0x119,-1},
    {0x11B,0x11B,-1}, {0x11D,0x11D,-1}, {0x11F,0x11F,-1},
    {0x121,0x121,-1}, {0x123,0x123,-1}, {0x125,0x125,-1},
    {0x127,0x127,-1}, {0x129,0x129,-1}, {0x12B,0x12B,-1},
    {0x12D,0x12D,-1}, {0x12F,0x12F,-1}, {0x131,0x131,-232},
    {0x133,0x133,-1}, {0x135,0x135,-1}, {0x137,0x137,-1},
    {0x13A,0x13A,-1}, {0x13C,0x13C,-1}, {0x13E,0x13E,-1},
    {0x140,0x140,-1}, {0x142,0x142,-1}, {0x144,0x144,-1},
    {0x146,0x146,-1}, {0x148,0x148,-1}, {0x14B,0x14B,-1},
    {0x14D,0x14D,-1}, {0x14F,0x14F,-1}, {0x151,0x151,-1},
    {0x153,0x153,-1}, {0x155,0x155,-1}, {0x157,0x157,-1},
    {0x159,0x159,-1}, {0x15B,0x15B,-1}, {0x15D,0x15D,-1},
    {0x15F,0x15F,-1}, {0x161,0x161,-1}, {0x163,0x163,-1},
    {0x165,0x165,-1}, {0x167,0x167,-1}, {0x169,0x169,-1},
    {0x16B,0x16B,-1}, {0x16D,0x16D,-1}, {0x16F,0x16F,-1},
    {0x171,0x171,-1}, {0x173,0x173,-1}, {0x175,0x175,-1},
    {0x177,0x177,-1}, {0x17A,0x17A,-1}, {0x17C,0x17C,-1},
    {0x17E,0x17E,-1}, {0x17F,0x17F,-300}, {0x180,0x180,195},
    {0x183,0x183,-1}, {0x185,0x185,-1}, {0x188,0x188,-1},
    {0x18C,0x18C,-1}, {0x192,0x192,-1}, {0x195,0x195,97},
    {0x199,0x199,-1}, {0x19A,0x19A,163}, {0x19E,0x19E,130},
    {0x1A1,0x1A1,-1}, {0x1A3,0x1A3,-1}, {0x1A5,0x1A5,-1},
    {0x1A8,0x1A8,-1}, {0x1AD,0x1AD,-1}, {0x1B0,0x1B0,-1},
    {0x1B4,0x1B4,-1}, {0x1B6,0x1B6,-1}, {0x1B9,0x1B9,-1},
    {0x1BD,0x1BD,-1}, {0x1BF,0x1BF,56}, {0x1C5,0x1C5,-1},
    {0x1C6,0x1C6,-2}, {0x1C8,0x1C8,-1}, {0x1C9,0x1C9,-2},
    {0x1CB,0x1CB,-1}, {0x1CC,0x1CC,-2}, {0x1CE,0x1CE,-1},
    {0x1D0,0x1D0,-1}, {0x1D2,0x1D2,-1}, {0x1D4,0x1D4,-1},
    {0x1D6,0x1D6,-1}, {0x1D8,0x1D8,-1}, {0x1DA,0x1DA,-1},
    {0x1DC,0x1DC,-1}, {0x1DD,0x1DD,-79}, {0x1DF,0x1DF,-1},
    {0x1E1,0x1E1,-1}, {0x1E3,0x1E3,-1}, {0x1E5,0x1E5,-1},
    {0x1E7,0x1E7,-1}, {0x1E9,0x1E9,-1}, {0x1EB,0x1EB,-1},
    {0x1ED,0x1ED,-1}, {0x1EF,0x1EF,-1}, {0x1F2,0x1F2,-1},
    {0x1F3,0x1F3,-2}, {0x1F5,0x1F5,-1}, {0x1F9,0x1F9,-1},
    {0x1FB,0x1FB,-1}, {0x1FD,0x1FD,-1}, {0x1FF,0x1FF,-1},
    {0x201,0x201,-1}, {0x203,0x203,-1}, {0x205,0x205,-1},
    {0x207,0x207,-1}, {0x209,0x209,-1}, {0x20B,0x20B,-1},
    {0x20D,0x20D,-1}, {0x20F,0x20F,-1}, {0x211,0x211,-1},
    {0x213,0x213,-1}, {0x215,0x215,-1}, {0x217,0x217,-1},
    {0x219,0x219,-1}, {0x21B,0x21B,-1}, {0x21D,0x21D,-1},
    {0x21F,0x21F,-1}, {0x223,0x223,-1}, {0x225,0x225,-1},
    {0x227,0x227,-1}, {0x229,0x229,-1}, {0x22B,0x22B,-1},
    {0x22D,0x22D,-1}, {0x22F,0x22F,-1}, {0x231,0x231,-1},
    {0x233,0x233,-1}, {0x23C,0x23C,-1}, {0x23F,0x240,10815},
    {0x242,0x242,-1}, {0x247,0x247,-1}, {0x249,0x249,-1},
    {0x24B,0x24B,-1}, {0x24D,0x24D,-1}, {0x24F,0x24F,-1},
    {0x250,0x250,10783}, {0x251,0x251,10780}, {0x252,0x252,10782},
    {0x253,0x253,-210}, {0x254,0x254,-206}, {0x256,0x257,-205},
    {0x259,0x259,-202}, {0x25B,0x25B,-203}, {0x25C,0x25C,42319},
    {0x260,0x260,-205}, {0x261,0x261,42315}, {0x263,0x263,-207},
    {0x265,0x265,42280}, {0x266,0x266,42308}, {0x268,0x268,-209},
    {0x269,0x269,-211}, {0x26A,0x26A,42308}, {0x26B,0x26B,10743},
    {0x26C,0x26C,42305}, {0x26F,0x26F,-211}, {0x271,0x271,10749},
    {0x272,0x272,-213}, {0x275,0x275,-214}, {0x27D,0x27D,10727},
    {0x280,0x280,-218}, {0x282,0x282,42307}, {0x283,0x283,-218},
    {0x287,0x287,42282}, {0x288,0x288,-218}, {0x289,0x289,-69},
    {0x28A,0x28B,-217}, {0x28C,0x28C,-71}, {0x292,0x292,-219},
    {0x29D,0x29D,42261}, {0x29E,0x29E,42258}, {0x345,0x345,84},
    {0x371,0x371,-1}, {0x373,0x373,-1}, {0x377,0x377,-1},
    {0x37B,0x37D,130}, {0x3AC,0x3AC,-38}, {0x3AD,0x3AF,-37},
    {0x3B1,0x3C1,-32}, {0x3C2,0x3C2,-31}, {0x3C3,0x3CB,-32},
    {0x3CC,0x3CC,-64}, {0x3CD,0x3CE,-63}, {0x3D0,0x3D0,-62},
    {0x3D1,0x3D1,-57}, {0x3D5,0x3D5,-47}, {0x3D6,0x3D6,-54},
    {0x3D7,0x3D7,-8}, {0x3D9,0x3D9,-1}, {0x3DB,0x3DB,-1},
    {0x3DD,0x3DD,-1}, {0x3DF,0x3DF,-1}, {0x3E1,0x3E1,-1},
    {0x3E3,0x3E3,-1}, {0x3E5,0x3E5,-1}, {0x3E7,0x3E7,-1},
    {0x3E9,0x3E9,-1}, {0x3EB,0x3EB,-1}, {0x3ED,0x3ED,-1},
    {0x3EF,0x3EF,-1}, {0x3F0,0x3F0,-86}, {0x3F1,0x3F1,-80},
    {0x3F2,0x3F2,7}, {0x3F3,0x3F3,-116}, {0x3F5,0x3F5,-96},
    {0x3F8,0x3F8,-1}, {0x3FB,0x3FB,-1}, {0x430,0x44F,-32},
    {0x450,0x45F,-80}, {0x461,0x461,-1}, {0x463,0x463,-1},
    {0x465,0x465,-1}, {0x467,0x467,-1}, {0x469,0x469,-1},
    {0x46B,0x46B,-1}, {0x46D,0x46D,-1}, {0x46F,0x46F,-1},
    {0x471,0x471,-1}, {0x473,0x473,-1}, {0x475,0x475,-1},
    {0x477,0x477,-1}, {0x479,0x479,-1}, {0x47B,0x47B,-1},
    {0x47D,0x47D,-1}, {0x47F,0x47F,-1}, {0x481,0x481,-1},
    {0x48B,0x48B,-1}, {0x48D,0x48D,-1}, {0x48F,0x48F,-1},
    {0x491,0x491,-1}, {0x493,0x493,-1}, {0x495,0x495,-1},
    {0x497,0x497,-1}, {0x499,0x499,-1}, {0x49B,0x49B,-1},
    {0x49D,0x49D,-1}, {0x49F,0x49F,-1}, {0x4A1,0x4A1,-1},
    {0x4A3,0x4A3,-1}, {0x4A5,0x4A5,-1}, {0x4A7,0x4A7,-1},
    {0x4A9,0x4A9,-1}, {0x4AB,0x4AB,-1}, {0x4AD,0x4AD,-1},
    {0x4AF,0x4AF,-1}, {0x4B1,0x4B1,-1}, {0x4B3,0x4B3,-1},
    {0x4B5,0x4B5,-1}, {0x4B7,0x4B7,-1}, {0x4B9,0x4B9,-1},
    {0x4BB,0x4BB,-1}, {0x4BD,0x4BD,-1}, {0x4BF,0x4BF,-1},
    {0x4C2,0x4C2,-1}, {0x4C4,0x4C4,-1}, {0x4C6,0x4C6,-1},
    {0x4C8,0x4C8,-1}, {0x4CA,0x4CA,-1}, {0x4CC,0x4CC,-1},
    {0x4CE,0x4CE,-1}, {0x4CF,0x4CF,-15}, {0x4D1,0x4D1,-1},
    {0x4D3,0x4D3,-1}, {0x4D5,0x4D5,-1}, {0x4D7,0x4D7,-1},
    {0x4D9,0x4D9,-1}, {0x4DB,0x4DB,-1}, {0x4DD,0x4DD,-1},
    {0x4DF,0x4DF,-1}, {0x4E1,0x4E1,-1}, {0x4E3,0x4E3,-1},
    {0x4E5,0x4E5,-1}, {0x4E7,0x4E7,-1}, {0x4E9,0x4E9,-1},
    {0x4EB,0x4EB,-1}, {0x4ED,0x4ED,-1}, {0x4EF,0x4EF,-1},
    {0x4F1,0x4F1,-1}, {0x4F3,0x4F3,-1}, {0x4F5,0x4F5,-1},
    {0x4F7,0x4F7,-1}, {0x4F9,0x4F9,-1}, {0x4FB,0x4FB,-1},
    {0x4FD,0x4FD,-1}, {0x4FF,0x4FF,-1}, {0x501,0x501,-1},
    {0x503,0x503,-1}, {0x505,0x505,-1}, {0x507,0x507,-1},
    {0x509,0x509,-1}, {0x50B,0x50B,-1}, {0x50D,0x50D,-1},
    {0x50F,0x50F,-1}, {0x511,0x511,-1}, {0x513,0x513,-1},
    {0x515,0x515,-1}, {0x517,0x517,-1}, {0x519,0x519,-1},
    {0x51B,0x51B,-1}, {0x51D,0x51D,-1}, {0x51F,0x51F,-1},
    {0x521,0x521,-1}, {0x523,0x523,-1}, {0x525,0x525,-1},
    {0x527,0x527,-1}, {0x529,0x529,-1}, {0x52B,0x52B,-1},
    {0x52D,0x52D,-1}, {0x52F,0x52F,-1}, {0x561,0x586,-48},
    {0x10D0,0x10FA,3008}, {0x10FD,0x10FF,3008}, {0x13F8,0x13FD,-8},
    {0x1C80,0x1C80,-6254}, {0x1C81,0x1C81,-6253}, {0x1C82,0x1C82,-6244},
    {0x1C83,0x1C84,-6242}, {0x1C85,0x1C85,-6243}, {0x1C86,0x1C86,-6236},
    {0x1C87,0x1C87,-6181}, {0x1C88,0x1C88,35266}, {0x1D79,0x1D79,35332},
    {0x1D7D,0x1D7D,3814}, {0x1D8E,0x1D8E,35384}, {0x1E01,0x1E01,-1},
    {0x1E03,0x1E03,-1}, {0x1E05,0x1E05,-1}, {0x1E07,0x1E07,-1},
    {0x1E09,0x1E09,-1}, {0x1E0B,0x1E0B,-1}, {0x1E0D,0x1E0D,-1},
    {0x1E0F,0x1E0F,-1}, {0x1E11,0x1E11,-1}, {0x1E13,0x1E13,-1},
    {0x1E15,0x1E15,-1}, {0x1E17,0x1E17,-1}, {0x1E19,0x1E19,-1},
    {0x1E1B,0x1E1B,-1}, {0x1E1D,0x1E1D,-1}, {0x1E1F,0x1E1F,-1},
    {0x1E21,0x1E21,-1}, {0x1E23,0x1E23,-1}, {0x1E25,0x1E25,-1},
    {0x1E27,0x1E27,-1}, {0x1E29,0x1E29,-1}, {0x1E2B,0x1E2B,-1},
    {0x1E2D,0x1E2D,-1}, {0x1E2F,0x1E2F,-1}, {0x1E31,0x1E31,-1},
    {0x1E33,0x1E33,-1}, {0x1E35,0x1E35,-1}, {0x1E37,0x1E37,-1},
    {0x1E39,0x1E39,-1}, {0x1E3B,0x1E3B,-1}, {0x1E3D,0x1E3D,-1},
    {0x1E3F,0x1E3F,-1}, {0x1E41,0x1E41,-1}, {0x1E43,0x1E43,-1},
    {0x1E45,0x1E45,-1}, {0x1E47,0x1E47,-1}, {0x1E49,0x1E49,-1},
    {0x1E4B,0x1E4B,-1}, {0x1E4D,0x1E4D,-1}, {0x1E4F,0x1E4F,-1},
    {0x1E51,0x1E51,-1}, {0x1E53,0x1E53,-1}, {0x1E55,0x1E55,-1},
    {0x1E57,0x1E57,-1}, {0x1E59,0x1E59,-1}, {0x1E5B,0x1E5B,-1},
    {0x1E5D,0x1E5D,-1}, {0x1E5F,0x1E5F,-1}, {0x1E61,0x1E61,-1},
    {0x1E63,0x1E63,-1}, {0x1E65,0x1E65,-1}, {0x1E67,0x1E67,-1},
    {0x1E69,0x1E69,-1}, {0x1E6B,0x1E6B,-1}, {0x1E6D,0x1E6D,-1},
    {0x1E6F,0x1E6F,-1}, {0x1E71,0x1E71,-1}, {0x1E73,0x1E73,-1},
    {0x1E75,0x1E75,-1}, {0x1E77,0x1E77,-1}, {0x1E79,0x1E79,-1},
    {0x1E7B,0x1E7B,-1}, {0x1E7D,0x1E7D,-1}, {0x1E7F,0x1E7F,-1},
    {0x1E81,0x1E81,-1}, {0x1E83,0x1E83,-1}, {0x1E85,0x1E85,-1},
    {0x1E87,0x1E87,-1}, {0x1E89,0x1E89,-1}, {0x1E8B,0x1E8B,-1},
    {0x1E8D,0x1E8D,-1}, {0x1E8F,0x1E8F,-1}, {0x1E91,0x1E91,-1},
    {0x1E93,0x1E93,-1}, {0x1E95,0x1E95,-1}, {0x1E9B,0x1E9B,-59},
    {0x1EA1,0x1EA1,-1}, {0x1EA3,0x1EA3,-1}, {0x1EA5,0x1EA5,-1},
    {0x1EA7,0x1EA7,-1}, {0x1EA9,0x1EA9,-1}, {0x1EAB,0x1EAB,-1},
    {0x1EAD,0x1EAD,-1}, {0x1EAF,0x1EAF,-1}, {0x1EB1,0x1EB1,-1},
    {0x1EB3,0x1EB3,-1}, {0x1EB5,0x1EB5,-1}, {0x1EB7,0x1EB7,-1},
    {0x1EB9,0x1EB9,-1}, {0x1EBB,0x1EBB,-1}, {0x1EBD,0x1EBD,-1},
    {0x1EBF,0x1EBF,-1}, {0x1EC1,0x1EC1,-1}, {0x1EC3,0x1EC3,-1},
    {0x1EC5,0x1EC5,-1}, {0x1EC7,0x1EC7,-1}, {0x1EC9,0x1EC9,-1},
    {0x1ECB,0x1ECB,-1}, {0x1ECD,0x1ECD,-1}, {0x1ECF,0x1ECF,-1},
    {0x1ED1,0x1ED1,-1}, {0x1ED3,0x1ED3,-1}, {0x1ED5,0x1ED5,-1},
    {0x1ED7,0x1ED7,-1}, {0x1ED9,0x1ED9,-1}, {0x1EDB,0x1EDB,-1},
    {0x1EDD,0x1EDD,-1}, {0x1EDF,0x1EDF,-1}, {0x1EE1,0x1EE1,-1},
    {0x1EE3,0x1EE3,-1}, {0x1EE5,0x1EE5,-1}, {0x1EE7,0x1EE7,-1},
    {0x1EE9,0x1EE9,-1}, {0x1EEB,0x1EEB,-1}, {0x1EED,0x1EED,-1},
    {0x1EEF,0x1EEF,-1}, {0x1EF1,0x1EF1,-1}, {0x1EF3,0x1EF3,-1},
    {0x1EF5,0x1EF5,-1}, {0x1EF7,0x1EF7,-1}, {0x1EF9,0x1EF9,-1},
    {0x1EFB,0x1EFB,-1}, {0x1EFD,0x1EFD,-1}, {0x1EFF,0x1EFF,-1},
    {0x1F00,0x1F07,8}, {0x1F10,0x1F15,8}, {0x1F20,0x1F27,8},
    {0x1F30,0x1F37,8}, {0x1F40,0x1F45,8}, {0x1F51,0x1F51,8},
    {0x1F53,0x1F53,8}, {0x1F55,0x1F55,8}, {0x1F57,0x1F57,8},
    {0x1F60,0x1F67,8}, {0x1F70,0x1F71,74}, {0x1F72,0x1F75,86},
    {0x1F76,0x1F77,100}, {0x1F78,0x1F79,128}, {0x1F7A,0x1F7B,112},
    {0x1F7C,0x1F7D,126}, {0x1FB0,0x1FB1,8}, {0x1FBE,0x1FBE,-7205},
    {0x1FD0,0x1FD1,8}, {0x1FE0,0x1FE1,8}, {0x1FE5,0x1FE5,7},
    {0x214E,0x214E,-28}, {0x2170,0x217F,-16}, {0x2184,0x2184,-1},
    {0x24D0,0x24E9,-26}, {0x2C30,0x2C5E,-48}, {0x2C61,0x2C61,-1},
    {0x2C65,0x2C65,-10795}, {0x2C66,0x2C66,-10792}, {0x2C68,0x2C68,-1},
    {0x2C6A,0x2C6A,-1}, {0x2C6C,0x2C6C,-1}, {0x2C73,0x2C73,-1},
    {0x2C76,0x2C76,-1}, {0x2C81,0x2C81,-1}, {0x2C83,0x2C83,-1},
    {0x2C85,0x2C85,-1}, {0x2C87,0x2C87,-1}, {0x2C89,0x2C89,-1},
    {0x2C8B,0x2C8B,-1}, {0x2C8D,0x2C8D,-1}, {0x2C8F,0x2C8F,-1},
    {0x2C91,0x2C91,-1}, {0x2C93,0x2C93,-1}, {0x2C95,0x2C95,-1},
    {0x2C97,0x2C97,-1}, {0x2C99,0x2C99,-1}, {0x2C9B,0x2C9B,-1},
    {0x2C9D,0x2C9D,-1}, {0x2C9F,0x2C9F,-1}, {0x2CA1,0x2CA1,-1},
    {0x2CA3,0x2CA3,-1}, {0x2CA5,0x2CA5,-1}, {0x2CA7,0x2CA7,-1},
    {0x2CA9,0x2CA9,-1}, {0x2CAB,0x2CAB,-1}, {0x2CAD,0x2CAD,-1},
    {0x2CAF,0x2CAF,-1}, {0x2CB1,0x2CB1,-1}, {0x2CB3,0x2CB3,-1},
    {0x2CB5,0x2CB5,-1}, {0x2CB7,0x2CB7,-1}, {0x2CB9,0x2CB9,-1},
    {0x2CBB,0x2CBB,-1}, {0x2CBD,0x2CBD,-1}, {0x2CBF,0x2CBF,-1},
    {0x2CC1,0x2CC1,-1}, {0x2CC3,0x2CC3,-1}, {0x2CC5,0x2CC5,-1},
    {0x2CC7,0x2CC7,-1}, {0x2CC9,0x2CC9,-1}, {0x2CCB,0x2CCB,-1},
    {0x2CCD,0x2CCD,-1}, {0x2CCF,0x2CCF,-1}, {0x2CD1,0x2CD1,-1},
    {0x2CD3,0x2CD3,-1}, {0x2CD5,0x2CD5,-1}, {0x2CD7,0x2CD7,-1},
    {0x2CD9,0x2CD9,-1}, {0x2CDB,0x2CDB,-1}, {0x2CDD,0x2CDD,-1},
    {0x2CDF,0x2CDF,-1}, {0x2CE1,0x2CE1,-1}, {0x2CE3,0x2CE3,-1},
    {0x2CEC,0x2CEC,-1}, {0x2CEE,0x2CEE,-1}, {0x2CF3,0x2CF3,-1},
    {0x2D00,0x2D25,-7264}, {0x2D27,0x2D27,-7264}, {0x2D2D,0x2D2D,-7264},
    {0xA641,0xA641,-1}, {0xA643,0xA643,-1}, {0xA645,0xA645,-1},
    {0xA647,0xA647,-1}, {0xA649,0xA649,-1}, {0xA64B,0xA64B,-1},
    {0xA64D,0xA64D,-1}, {0xA64F,0xA64F,-1}, {0xA651,0xA651,-1},
    {0xA653,0xA653,-1}, {0xA655,0xA655,-1}, {0xA657,0xA657,-1},
    {0xA659,0xA659,-1}, {0xA65B,0xA65B,-1}, {0xA65D,0xA65D,-1},
    {0xA65F,0xA65F,-1}, {0xA661,0xA661,-1}, {0xA663,0xA663,-1},
    {0xA665,0xA665,-1}, {0xA667,0xA667,-1}, {0xA669,0xA669,-1},
    {0xA66B,0xA66B,-1}, {0xA66D,0xA66D,-1}, {0xA681,0xA681,-1},
    {0xA683,0xA683,-1}, {0xA685,0xA685,-1}, {0xA687,0xA687,-1},
    {0xA689,0xA689,-1}, {0xA68B,0xA68B,-1}, {0xA68D,0xA68D,-1},
    {0xA68F,0xA68F,-1}, {0xA691,0xA691,-1}, {0xA693,0xA693,-1},
    {0xA695,0xA695,-1}, {0xA697,0xA697,-1}, {0xA699,0xA699,-1},
    {0xA69B,0xA69B,-1}, {0xA723,0xA723,-1}, {0xA725,0xA725,-1},
    {0xA727,0xA727,-1}, {0xA729,0xA729,-1}, {0xA72B,0xA72B,-1},
    {0xA72D,0xA72D,-1}, {0xA72F,0xA72F,-1}, {0xA733,0xA733,-1},
    {0xA735,0xA735,-1}, {0xA737,0xA737,-1}, {0xA739,0xA739,-1},
    {0xA73B,0xA73B,-1}, {0xA73D,0xA73D,-1}, {0xA73F,0xA73F,-1},
    {0xA741,0xA741,-1}, {0xA743,0xA743,-1}, {0xA745,0xA745,-1},
    {0xA747,0xA747,-1}, {0xA749,0xA749,-1}, {0xA74B,0xA74B,-1},
    {0xA74D,0xA74D,-1}, {0xA74F,0xA74F,-1}, {0xA751,0xA751,-1},
    {0xA753,0xA753,-1}, {0xA755,0xA755,-1}, {0xA757,0xA757,-1},
    {0xA759,0xA759,-1}, {0xA75B,0xA75B,-1}, {0xA75D,0xA75D,-1},
    {0xA75F,0xA75F,-1}, {0xA761,0xA761,-1}, {0xA763,0xA763,-1},
    {0xA765,0xA765,-1}, {0xA767,0xA767,-1}, {0xA769,0xA769,-1},
    {0xA76B,0xA76B,-1}, {0xA76D,0xA76D,-1}, {0xA76F,0xA76F,-1},
    {0xA77A,0xA77A,-1}, {0xA77C,0xA77C,-1}, {0xA77F,0xA77F,-1},
    {0xA781,0xA781,-1}, {0xA783,0xA783,-1}, {0xA785,0xA785,-1},
    {0xA787,0xA787,-1}, {0xA78C,0xA78C,-1}, {0xA791,0xA791,-1},
    {0xA793,0xA793,-1}, {0xA794,0xA794,48}, {0xA797,0xA797,-1},
    {0xA799,0xA799,-1}, {0xA79B,0xA79B,-1}, {0xA79D,0xA79D,-1},
    {0xA79F,0xA79F,-1}, {0xA7A1,0xA7A1,-1}, {0xA7A3,0xA7A3,-1},
    {0xA7A5,0xA7A5,-1}, {0xA7A7,0xA7A7,-1}, {0xA7A9,0xA7A9,-1},
    {0xA7B5,0xA7B5,-1}, {0xA7B7,0xA7B7,-1}, {0xA7B9,0xA7B9,-1},
    {0xA7BB,0xA7BB,-1}, {0xA7BD,0xA7BD,-1}, {0xA7BF,0xA7BF,-1},
    {0xA7C3,0xA7C3,-1}, {0xA7C8,0xA7C8,-1}, {0xA7CA,0xA7CA,-1},
    {0xA7F6,0xA7F6,-1}, {0xAB53,0xAB53,-928}, {0xAB70,0xABBF,-38864},
    {0xFF41,0xFF5A,-32}, {0x10428,0x1044F,-40}, {0x104D8,0x104FB,-40},
    {0x10CC0,0x10CF2,-64}, {0x118C0,0x118DF,-32}, {0x16E60,0x16E7F,-32},
    {0x1E922,0x1E943,-34},
};
const lx_case_rec lx_case_lower_tbl[] = {
    {0x41,0x5A,32}, {0xC0,0xD6,32}, {0xD8,0xDE,32},
    {0x100,0x100,1}, {0x102,0x102,1}, {0x104,0x104,1},
    {0x106,0x106,1}, {0x108,0x108,1}, {0x10A,0x10A,1},
    {0x10C,0x10C,1}, {0x10E,0x10E,1}, {0x110,0x110,1},
    {0x112,0x112,1}, {0x114,0x114,1}, {0x116,0x116,1},
    {0x118,0x118,1}, {0x11A,0x11A,1}, {0x11C,0x11C,1},
    {0x11E,0x11E,1}, {0x120,0x120,1}, {0x122,0x122,1},
    {0x124,0x124,1}, {0x126,0x126,1}, {0x128,0x128,1},
    {0x12A,0x12A,1}, {0x12C,0x12C,1}, {0x12E,0x12E,1},
    {0x132,0x132,1}, {0x134,0x134,1}, {0x136,0x136,1},
    {0x139,0x139,1}, {0x13B,0x13B,1}, {0x13D,0x13D,1},
    {0x13F,0x13F,1}, {0x141,0x141,1}, {0x143,0x143,1},
    {0x145,0x145,1}, {0x147,0x147,1}, {0x14A,0x14A,1},
    {0x14C,0x14C,1}, {0x14E,0x14E,1}, {0x150,0x150,1},
    {0x152,0x152,1}, {0x154,0x154,1}, {0x156,0x156,1},
    {0x158,0x158,1}, {0x15A,0x15A,1}, {0x15C,0x15C,1},
    {0x15E,0x15E,1}, {0x160,0x160,1}, {0x162,0x162,1},
    {0x164,0x164,1}, {0x166,0x166,1}, {0x168,0x168,1},
    {0x16A,0x16A,1}, {0x16C,0x16C,1}, {0x16E,0x16E,1},
    {0x170,0x170,1}, {0x172,0x172,1}, {0x174,0x174,1},
    {0x176,0x176,1}, {0x178,0x178,-121}, {0x179,0x179,1},
    {0x17B,0x17B,1}, {0x17D,0x17D,1}, {0x181,0x181,210},
    {0x182,0x182,1}, {0x184,0x184,1}, {0x186,0x186,206},
    {0x187,0x187,1}, {0x189,0x18A,205}, {0x18B,0x18B,1},
    {0x18E,0x18E,79}, {0x18F,0x18F,202}, {0x190,0x190,203},
    {0x191,0x191,1}, {0x193,0x193,205}, {0x194,0x194,207},
    {0x196,0x196,211}, {0x197,0x197,209}, {0x198,0x198,1},
    {0x19C,0x19C,211}, {0x19D,0x19D,213}, {0x19F,0x19F,214},
    {0x1A0,0x1A0,1}, {0x1A2,0x1A2,1}, {0x1A4,0x1A4,1},
    {0x1A6,0x1A6,218}, {0x1A7,0x1A7,1}, {0x1A9,0x1A9,218},
    {0x1AC,0x1AC,1}, {0x1AE,0x1AE,218}, {0x1AF,0x1AF,1},
    {0x1B1,0x1B2,217}, {0x1B3,0x1B3,1}, {0x1B5,0x1B5,1},
    {0x1B7,0x1B7,219}, {0x1B8,0x1B8,1}, {0x1BC,0x1BC,1},
    {0x1C4,0x1C4,2}, {0x1C5,0x1C5,1}, {0x1C7,0x1C7,2},
    {0x1C8,0x1C8,1}, {0x1CA,0x1CA,2}, {0x1CB,0x1CB,1},
    {0x1CD,0x1CD,1}, {0x1CF,0x1CF,1}, {0x1D1,0x1D1,1},
    {0x1D3,0x1D3,1}, {0x1D5,0x1D5,1}, {0x1D7,0x1D7,1},
    {0x1D9,0x1D9,1}, {0x1DB,0x1DB,1}, {0x1DE,0x1DE,1},
    {0x1E0,0x1E0,1}, {0x1E2,0x1E2,1}, {0x1E4,0x1E4,1},
    {0x1E6,0x1E6,1}, {0x1E8,0x1E8,1}, {0x1EA,0x1EA,1},
    {0x1EC,0x1EC,1}, {0x1EE,0x1EE,1}, {0x1F1,0x1F1,2},
    {0x1F2,0x1F2,1}, {0x1F4,0x1F4,1}, {0x1F6,0x1F6,-97},
    {0x1F7,0x1F7,-56}, {0x1F8,0x1F8,1}, {0x1FA,0x1FA,1},
    {0x1FC,0x1FC,1}, {0x1FE,0x1FE,1}, {0x200,0x200,1},
    {0x202,0x202,1}, {0x204,0x204,1}, {0x206,0x206,1},
    {0x208,0x208,1}, {0x20A,0x20A,1}, {0x20C,0x20C,1},
    {0x20E,0x20E,1}, {0x210,0x210,1}, {0x212,0x212,1},
    {0x214,0x214,1}, {0x216,0x216,1}, {0x218,0x218,1},
    {0x21A,0x21A,1}, {0x21C,0x21C,1}, {0x21E,0x21E,1},
    {0x220,0x220,-130}, {0x222,0x222,1}, {0x224,0x224,1},
    {0x226,0x226,1}, {0x228,0x228,1}, {0x22A,0x22A,1},
    {0x22C,0x22C,1}, {0x22E,0x22E,1}, {0x230,0x230,1},
    {0x232,0x232,1}, {0x23A,0x23A,10795}, {0x23B,0x23B,1},
    {0x23D,0x23D,-163}, {0x23E,0x23E,10792}, {0x241,0x241,1},
    {0x243,0x243,-195}, {0x244,0x244,69}, {0x245,0x245,71},
    {0x246,0x246,1}, {0x248,0x248,1}, {0x24A,0x24A,1},
    {0x24C,0x24C,1}, {0x24E,0x24E,1}, {0x370,0x370,1},
    {0x372,0x372,1}, {0x376,0x376,1}, {0x37F,0x37F,116},
    {0x386,0x386,38}, {0x388,0x38A,37}, {0x38C,0x38C,64},
    {0x38E,0x38F,63}, {0x391,0x3A1,32}, {0x3A3,0x3AB,32},
    {0x3CF,0x3CF,8}, {0x3D8,0x3D8,1}, {0x3DA,0x3DA,1},
    {0x3DC,0x3DC,1}, {0x3DE,0x3DE,1}, {0x3E0,0x3E0,1},
    {0x3E2,0x3E2,1}, {0x3E4,0x3E4,1}, {0x3E6,0x3E6,1},
    {0x3E8,0x3E8,1}, {0x3EA,0x3EA,1}, {0x3EC,0x3EC,1},
    {0x3EE,0x3EE,1}, {0x3F4,0x3F4,-60}, {0x3F7,0x3F7,1},
    {0x3F9,0x3F9,-7}, {0x3FA,0x3FA,1}, {0x3FD,0x3FF,-130},
    {0x400,0x40F,80}, {0x410,0x42F,32}, {0x460,0x460,1},
    {0x462,0x462,1}, {0x464,0x464,1}, {0x466,0x466,1},
    {0x468,0x468,1}, {0x46A,0x46A,1}, {0x46C,0x46C,1},
    {0x46E,0x46E,1}, {0x470,0x470,1}, {0x472,0x472,1},
    {0x474,0x474,1}, {0x476,0x476,1}, {0x478,0x478,1},
    {0x47A,0x47A,1}, {0x47C,0x47C,1}, {0x47E,0x47E,1},
    {0x480,0x480,1}, {0x48A,0x48A,1}, {0x48C,0x48C,1},
    {0x48E,0x48E,1}, {0x490,0x490,1}, {0x492,0x492,1},
    {0x494,0x494,1}, {0x496,0x496,1}, {0x498,0x498,1},
    {0x49A,0x49A,1}, {0x49C,0x49C,1}, {0x49E,0x49E,1},
    {0x4A0,0x4A0,1}, {0x4A2,0x4A2,1}, {0x4A4,0x4A4,1},
    {0x4A6,0x4A6,1}, {0x4A8,0x4A8,1}, {0x4AA,0x4AA,1},
    {0x4AC,0x4AC,1}, {0x4AE,0x4AE,1}, {0x4B0,0x4B0,1},
    {0x4B2,0x4B2,1}, {0x4B4,0x4B4,1}, {0x4B6,0x4B6,1},
    {0x4B8,0x4B8,1}, {0x4BA,0x4BA,1}, {0x4BC,0x4BC,1},
    {0x4BE,0x4BE,1}, {0x4C0,0x4C0,15}, {0x4C1,0x4C1,1},
    {0x4C3,0x4C3,1}, {0x4C5,0x4C5,1}, {0x4C7,0x4C7,1},
    {0x4C9,0x4C9,1}, {0x4CB,0x4CB,1}, {0x4CD,0x4CD,1},
    {0x4D0,0x4D0,1}, {0x4D2,0x4D2,1}, {0x4D4,0x4D4,1},
    {0x4D6,0x4D6,1}, {0x4D8,0x4D8,1}, {0x4DA,0x4DA,1},
    {0x4DC,0x4DC,1}, {0x4DE,0x4DE,1}, {0x4E0,0x4E0,1},
    {0x4E2,0x4E2,1}, {0x4E4,0x4E4,1}, {0x4E6,0x4E6,1},
    {0x4E8,0x4E8,1}, {0x4EA,0x4EA,1}, {0x4EC,0x4EC,1},
    {0x4EE,0x4EE,1}, {0x4F0,0x4F0,1}, {0x4F2,0x4F2,1},
    {0x4F4,0x4F4,1}, {0x4F6,0x4F6,1}, {0x4F8,0x4F8,1},
    {0x4FA,0x4FA,1}, {0x4FC,0x4FC,1}, {0x4FE,0x4FE,1},
    {0x500,0x500,1}, {0x502,0x502,1}, {0x504,0x504,1},
    {0x506,0x506,1}, {0x508,0x508,1}, {0x50A,0x50A,1},
    {0x50C,0x50C,1}, {0x50E,0x50E,1}, {0x510,0x510,1},
    {0x512,0x512,1}, {0x514,0x514,1}, {0x516,0x516,1},
    {0x518,0x518,1}, {0x51A,0x51A,1}, {0x51C,0x51C,1},
    {0x51E,0x51E,1}, {0x520,0x520,1}, {0x522,0x522,1},
    {0x524,0x524,1}, {0x526,0x526,1}, {0x528,0x528,1},
    {0x52A,0x52A,1}, {0x52C,0x52C,1}, {0x52E,0x52E,1},
    {0x531,0x556,48}, {0x10A0,0x10C5,7264}, {0x10C7,0x10C7,7264},
    {0x10CD,0x10CD,7264}, {0x13A0,0x13EF,38864}, {0x13F0,0x13F5,8},
    {0x1C90,0x1CBA,-3008}, {0x1CBD,0x1CBF,-3008}, {0x1E00,0x1E00,1},
    {0x1E02,0x1E02,1}, {0x1E04,0x1E04,1}, {0x1E06,0x1E06,1},
    {0x1E08,0x1E08,1}, {0x1E0A,0x1E0A,1}, {0x1E0C,0x1E0C,1},
    {0x1E0E,0x1E0E,1}, {0x1E10,0x1E10,1}, {0x1E12,0x1E12,1},
    {0x1E14,0x1E14,1}, {0x1E16,0x1E16,1}, {0x1E18,0x1E18,1},
    {0x1E1A,0x1E1A,1}, {0x1E1C,0x1E1C,1}, {0x1E1E,0x1E1E,1},
    {0x1E20,0x1E20,1}, {0x1E22,0x1E22,1}, {0x1E24,0x1E24,1},
    {0x1E26,0x1E26,1}, {0x1E28,0x1E28,1}, {0x1E2A,0x1E2A,1},
    {0x1E2C,0x1E2C,1}, {0x1E2E,0x1E2E,1}, {0x1E30,0x1E30,1},
    {0x1E32,0x1E32,1}, {0x1E34,0x1E34,1}, {0x1E36,0x1E36,1},
    {0x1E38,0x1E38,1}, {0x1E3A,0x1E3A,1}, {0x1E3C,0x1E3C,1},
    {0x1E3E,0x1E3E,1}, {0x1E40,0x1E40,1}, {0x1E42,0x1E42,1},
    {0x1E44,0x1E44,1}, {0x1E46,0x1E46,1}, {0x1E48,0x1E48,1},
    {0x1E4A,0x1E4A,1}, {0x1E4C,0x1E4C,1}, {0x1E4E,0x1E4E,1},
    {0x1E50,0x1E50,1}, {0x1E52,0x1E52,1}, {0x1E54,0x1E54,1},
    {0x1E56,0x1E56,1}, {0x1E58,0x1E58,1}, {0x1E5A,0x1E5A,1},
    {0x1E5C,0x1E5C,1}, {0x1E5E,0x1E5E,1}, {0x1E60,0x1E60,1},
    {0x1E62,0x1E62,1}, {0x1E64,0x1E64,1}, {0x1E66,0x1E66,1},
    {0x1E68,0x1E68,1}, {0x1E6A,0x1E6A,1}, {0x1E6C,0x1E6C,1},
    {0x1E6E,0x1E6E,1}, {0x1E70,0x1E70,1}, {0x1E72,0x1E72,1},
    {0x1E74,0x1E74,1}, {0x1E76,0x1E76,1}, {0x1E78,0x1E78,1},
    {0x1E7A,0x1E7A,1}, {0x1E7C,0x1E7C,1}, {0x1E7E,0x1E7E,1},
    {0x1E80,0x1E80,1}, {0x1E82,0x1E82,1}, {0x1E84,0x1E84,1},
    {0x1E86,0x1E86,1}, {0x1E88,0x1E88,1}, {0x1E8A,0x1E8A,1},
    {0x1E8C,0x1E8C,1}, {0x1E8E,0x1E8E,1}, {0x1E90,0x1E90,1},
    {0x1E92,0x1E92,1}, {0x1E94,0x1E94,1}, {0x1E9E,0x1E9E,-7615},
    {0x1EA0,0x1EA0,1}, {0x1EA2,0x1EA2,1}, {0x1EA4,0x1EA4,1},
    {0x1EA6,0x1EA6,1}, {0x1EA8,0x1EA8,1}, {0x1EAA,0x1EAA,1},
    {0x1EAC,0x1EAC,1}, {0x1EAE,0x1EAE,1}, {0x1EB0,0x1EB0,1},
    {0x1EB2,0x1EB2,1}, {0x1EB4,0x1EB4,1}, {0x1EB6,0x1EB6,1},
    {0x1EB8,0x1EB8,1}, {0x1EBA,0x1EBA,1}, {0x1EBC,0x1EBC,1},
    {0x1EBE,0x1EBE,1}, {0x1EC0,0x1EC0,1}, {0x1EC2,0x1EC2,1},
    {0x1EC4,0x1EC4,1}, {0x1EC6,0x1EC6,1}, {0x1EC8,0x1EC8,1},
    {0x1ECA,0x1ECA,1}, {0x1ECC,0x1ECC,1}, {0x1ECE,0x1ECE,1},
    {0x1ED0,0x1ED0,1}, {0x1ED2,0x1ED2,1}, {0x1ED4,0x1ED4,1},
    {0x1ED6,0x1ED6,1}, {0x1ED8,0x1ED8,1}, {0x1EDA,0x1EDA,1},
    {0x1EDC,0x1EDC,1}, {0x1EDE,0x1EDE,1}, {0x1EE0,0x1EE0,1},
    {0x1EE2,0x1EE2,1}, {0x1EE4,0x1EE4,1}, {0x1EE6,0x1EE6,1},
    {0x1EE8,0x1EE8,1}, {0x1EEA,0x1EEA,1}, {0x1EEC,0x1EEC,1},
    {0x1EEE,0x1EEE,1}, {0x1EF0,0x1EF0,1}, {0x1EF2,0x1EF2,1},
    {0x1EF4,0x1EF4,1}, {0x1EF6,0x1EF6,1}, {0x1EF8,0x1EF8,1},
    {0x1EFA,0x1EFA,1}, {0x1EFC,0x1EFC,1}, {0x1EFE,0x1EFE,1},
    {0x1F08,0x1F0F,-8}, {0x1F18,0x1F1D,-8}, {0x1F28,0x1F2F,-8},
    {0x1F38,0x1F3F,-8}, {0x1F48,0x1F4D,-8}, {0x1F59,0x1F59,-8},
    {0x1F5B,0x1F5B,-8}, {0x1F5D,0x1F5D,-8}, {0x1F5F,0x1F5F,-8},
    {0x1F68,0x1F6F,-8}, {0x1F88,0x1F8F,-8}, {0x1F98,0x1F9F,-8},
    {0x1FA8,0x1FAF,-8}, {0x1FB8,0x1FB9,-8}, {0x1FBA,0x1FBB,-74},
    {0x1FBC,0x1FBC,-9}, {0x1FC8,0x1FCB,-86}, {0x1FCC,0x1FCC,-9},
    {0x1FD8,0x1FD9,-8}, {0x1FDA,0x1FDB,-100}, {0x1FE8,0x1FE9,-8},
    {0x1FEA,0x1FEB,-112}, {0x1FEC,0x1FEC,-7}, {0x1FF8,0x1FF9,-128},
    {0x1FFA,0x1FFB,-126}, {0x1FFC,0x1FFC,-9}, {0x2126,0x2126,-7517},
    {0x212A,0x212A,-8383}, {0x212B,0x212B,-8262}, {0x2132,0x2132,28},
    {0x2160,0x216F,16}, {0x2183,0x2183,1}, {0x24B6,0x24CF,26},
    {0x2C00,0x2C2E,48}, {0x2C60,0x2C60,1}, {0x2C62,0x2C62,-10743},
    {0x2C63,0x2C63,-3814}, {0x2C64,0x2C64,-10727}, {0x2C67,0x2C67,1},
    {0x2C69,0x2C69,1}, {0x2C6B,0x2C6B,1}, {0x2C6D,0x2C6D,-10780},
    {0x2C6E,0x2C6E,-10749}, {0x2C6F,0x2C6F,-10783}, {0x2C70,0x2C70,-10782},
    {0x2C72,0x2C72,1}, {0x2C75,0x2C75,1}, {0x2C7E,0x2C7F,-10815},
    {0x2C80,0x2C80,1}, {0x2C82,0x2C82,1}, {0x2C84,0x2C84,1},
    {0x2C86,0x2C86,1}, {0x2C88,0x2C88,1}, {0x2C8A,0x2C8A,1},
    {0x2C8C,0x2C8C,1}, {0x2C8E,0x2C8E,1}, {0x2C90,0x2C90,1},
    {0x2C92,0x2C92,1}, {0x2C94,0x2C94,1}, {0x2C96,0x2C96,1},
    {0x2C98,0x2C98,1}, {0x2C9A,0x2C9A,1}, {0x2C9C,0x2C9C,1},
    {0x2C9E,0x2C9E,1}, {0x2CA0,0x2CA0,1}, {0x2CA2,0x2CA2,1},
    {0x2CA4,0x2CA4,1}, {0x2CA6,0x2CA6,1}, {0x2CA8,0x2CA8,1},
    {0x2CAA,0x2CAA,1}, {0x2CAC,0x2CAC,1}, {0x2CAE,0x2CAE,1},
    {0x2CB0,0x2CB0,1}, {0x2CB2,0x2CB2,1}, {0x2CB4,0x2CB4,1},
    {0x2CB6,0x2CB6,1}, {0x2CB8,0x2CB8,1}, {0x2CBA,0x2CBA,1},
    {0x2CBC,0x2CBC,1}, {0x2CBE,0x2CBE,1}, {0x2CC0,0x2CC0,1},
    {0x2CC2,0x2CC2,1}, {0x2CC4,0x2CC4,1}, {0x2CC6,0x2CC6,1},
    {0x2CC8,0x2CC8,1}, {0x2CCA,0x2CCA,1}, {0x2CCC,0x2CCC,1},
    {0x2CCE,0x2CCE,1}, {0x2CD0,0x2CD0,1}, {0x2CD2,0x2CD2,1},
    {0x2CD4,0x2CD4,1}, {0x2CD6,0x2CD6,1}, {0x2CD8,0x2CD8,1},
    {0x2CDA,0x2CDA,1}, {0x2CDC,0x2CDC,1}, {0x2CDE,0x2CDE,1},
    {0x2CE0,0x2CE0,1}, {0x2CE2,0x2CE2,1}, {0x2CEB,0x2CEB,1},
    {0x2CED,0x2CED,1}, {0x2CF2,0x2CF2,1}, {0xA640,0xA640,1},
    {0xA642,0xA642,1}, {0xA644,0xA644,1}, {0xA646,0xA646,1},
    {0xA648,0xA648,1}, {0xA64A,0xA64A,1}, {0xA64C,0xA64C,1},
    {0xA64E,0xA64E,1}, {0xA650,0xA650,1}, {0xA652,0xA652,1},
    {0xA654,0xA654,1}, {0xA656,0xA656,1}, {0xA658,0xA658,1},
    {0xA65A,0xA65A,1}, {0xA65C,0xA65C,1}, {0xA65E,0xA65E,1},
    {0xA660,0xA660,1}, {0xA662,0xA662,1}, {0xA664,0xA664,1},
    {0xA666,0xA666,1}, {0xA668,0xA668,1}, {0xA66A,0xA66A,1},
    {0xA66C,0xA66C,1}, {0xA680,0xA680,1}, {0xA682,0xA682,1},
    {0xA684,0xA684,1}, {0xA686,0xA686,1}, {0xA688,0xA688,1},
    {0xA68A,0xA68A,1}, {0xA68C,0xA68C,1}, {0xA68E,0xA68E,1},
    {0xA690,0xA690,1}, {0xA692,0xA692,1}, {0xA694,0xA694,1},
    {0xA696,0xA696,1}, {0xA698,0xA698,1}, {0xA69A,0xA69A,1},
    {0xA722,0xA722,1}, {0xA724,0xA724,1}, {0xA726,0xA726,1},
    {0xA728,0xA728,1}, {0xA72A,0xA72A,1}, {0xA72C,0xA72C,1},
    {0xA72E,0xA72E,1}, {0xA732,0xA732,1}, {0xA734,0xA734,1},
    {0xA736,0xA736,1}, {0xA738,0xA738,1}, {0xA73A,0xA73A,1},
    {0xA73C,0xA73C,1}, {0xA73E,0xA73E,1}, {0xA740,0xA740,1},
    {0xA742,0xA742,1}, {0xA744,0xA744,1}, {0xA746,0xA746,1},
    {0xA748,0xA748,1}, {0xA74A,0xA74A,1}, {0xA74C,0xA74C,1},
    {0xA74E,0xA74E,1}, {0xA750,0xA750,1}, {0xA752,0xA752,1},
    {0xA754,0xA754,1}, {0xA756,0xA756,1}, {0xA758,0xA758,1},
    {0xA75A,0xA75A,1}, {0xA75C,0xA75C,1}, {0xA75E,0xA75E,1},
    {0xA760,0xA760,1}, {0xA762,0xA762,1}, {0xA764,0xA764,1},
    {0xA766,0xA766,1}, {0xA768,0xA768,1}, {0xA76A,0xA76A,1},
    {0xA76C,0xA76C,1}, {0xA76E,0xA76E,1}, {0xA779,0xA779,1},
    {0xA77B,0xA77B,1}, {0xA77D,0xA77D,-35332}, {0xA77E,0xA77E,1},
    {0xA780,0xA780,1}, {0xA782,0xA782,1}, {0xA784,0xA784,1},
    {0xA786,0xA786,1}, {0xA78B,0xA78B,1}, {0xA78D,0xA78D,-42280},
    {0xA790,0xA790,1}, {0xA792,0xA792,1}, {0xA796,0xA796,1},
    {0xA798,0xA798,1}, {0xA79A,0xA79A,1}, {0xA79C,0xA79C,1},
    {0xA79E,0xA79E,1}, {0xA7A0,0xA7A0,1}, {0xA7A2,0xA7A2,1},
    {0xA7A4,0xA7A4,1}, {0xA7A6,0xA7A6,1}, {0xA7A8,0xA7A8,1},
    {0xA7AA,0xA7AA,-42308}, {0xA7AB,0xA7AB,-42319}, {0xA7AC,0xA7AC,-42315},
    {0xA7AD,0xA7AD,-42305}, {0xA7AE,0xA7AE,-42308}, {0xA7B0,0xA7B0,-42258},
    {0xA7B1,0xA7B1,-42282}, {0xA7B2,0xA7B2,-42261}, {0xA7B3,0xA7B3,928},
    {0xA7B4,0xA7B4,1}, {0xA7B6,0xA7B6,1}, {0xA7B8,0xA7B8,1},
    {0xA7BA,0xA7BA,1}, {0xA7BC,0xA7BC,1}, {0xA7BE,0xA7BE,1},
    {0xA7C2,0xA7C2,1}, {0xA7C4,0xA7C4,-48}, {0xA7C5,0xA7C5,-42307},
    {0xA7C6,0xA7C6,-35384}, {0xA7C7,0xA7C7,1}, {0xA7C9,0xA7C9,1},
    {0xA7F5,0xA7F5,1}, {0xFF21,0xFF3A,32}, {0x10400,0x10427,40},
    {0x104B0,0x104D3,40}, {0x10C80,0x10CB2,64}, {0x118A0,0x118BF,32},
    {0x16E40,0x16E5F,32}, {0x1E900,0x1E921,34},
};
int64_t lx_utf8_decode(lx_str s, int64_t i, int64_t *n);
bool lx_ws_cp(uint32_t cp) {
    return cp == 0x20 || (cp >= 0x09 && cp <= 0x0D) || cp == 0x85 || cp == 0xA0
        || cp == 0x1680 || (cp >= 0x2000 && cp <= 0x200A)
        || cp == 0x2028 || cp == 0x2029 || cp == 0x202F || cp == 0x205F || cp == 0x3000;
}
int lx_str_is_ws(char c) { return c==' '||c=='\t'||c=='\n'||c=='\r'; }
lx_str lx_str_trim_start(lx_str s) {
    int64_t lo = 0, n = 0;
    while (lo < s.len) {
        uint32_t cp = (uint32_t)lx_utf8_decode(s, lo, &n);
        if (!lx_ws_cp(cp)) break;
        lo += n;
    }
    return (lx_str){ s.data + lo, s.len - lo };
}
lx_str lx_str_trim_end(lx_str s) {
    int64_t hi = 0, i = 0, n = 0;
    while (i < s.len) {
        uint32_t cp = (uint32_t)lx_utf8_decode(s, i, &n);
        if (!lx_ws_cp(cp)) hi = i + n;
        i += n;
    }
    return (lx_str){ s.data, hi };
}
lx_str lx_str_trim(lx_str s) { return lx_str_trim_end(lx_str_trim_start(s)); }
uint32_t lx_case_map(uint32_t cp, const lx_case_rec *t, int n) {
    int lo = 0, hi = n - 1;
    while (lo <= hi) {
        int mid = lo + (hi - lo) / 2;
        if (cp < t[mid].lo) hi = mid - 1;
        else if (cp > t[mid].hi) lo = mid + 1;
        else return (uint32_t)((int64_t)cp + t[mid].delta);
    }
    return cp;
}
uint32_t lx_char_upper(uint32_t cp) {
    return lx_case_map(cp, lx_case_upper_tbl, (int)(sizeof lx_case_upper_tbl / sizeof lx_case_upper_tbl[0]));
}
uint32_t lx_char_lower(uint32_t cp) {
    return lx_case_map(cp, lx_case_lower_tbl, (int)(sizeof lx_case_lower_tbl / sizeof lx_case_lower_tbl[0]));
}
int64_t lx_utf8_put(uint32_t cp, char *p) {
    if (cp > 0x10FFFF || (cp >= 0xD800 && cp <= 0xDFFF)) cp = 0xFFFD;
    if (cp < 0x80) { p[0] = (char)cp; return 1; }
    if (cp < 0x800) {
        p[0] = (char)(0xC0 | (cp >> 6));
        p[1] = (char)(0x80 | (cp & 0x3F));
        return 2;
    }
    if (cp < 0x10000) {
        p[0] = (char)(0xE0 | (cp >> 12));
        p[1] = (char)(0x80 | ((cp >> 6) & 0x3F));
        p[2] = (char)(0x80 | (cp & 0x3F));
        return 3;
    }
    p[0] = (char)(0xF0 | (cp >> 18));
    p[1] = (char)(0x80 | ((cp >> 12) & 0x3F));
    p[2] = (char)(0x80 | ((cp >> 6) & 0x3F));
    p[3] = (char)(0x80 | (cp & 0x3F));
    return 4;
}
lx_str lx_str_case(lx_str s, const lx_case_rec *t, int n) {
    char *p = lx_gc_new_raw((size_t)s.len * 2 + 4);
    if (!p) { fprintf(stderr, "panic: out of memory\n"); exit(1); }
    int64_t out = 0, i = 0, step = 0;
    while (i < s.len) {
        uint32_t cp = (uint32_t)lx_utf8_decode(s, i, &step);
        out += lx_utf8_put(lx_case_map(cp, t, n), p + out);
        i += step;
    }
    p[out] = '\0';
    return (lx_str){ p, out };
}
lx_str lx_str_to_lower(lx_str s) {
    return lx_str_case(s, lx_case_lower_tbl, (int)(sizeof lx_case_lower_tbl / sizeof lx_case_lower_tbl[0]));
}
lx_str lx_str_to_upper(lx_str s) {
    return lx_str_case(s, lx_case_upper_tbl, (int)(sizeof lx_case_upper_tbl / sizeof lx_case_upper_tbl[0]));
}
bool lx_str_starts_with(lx_str s, lx_str pre) {
    return pre.len <= s.len && memcmp(s.data, pre.data, (size_t)pre.len) == 0;
}
bool lx_str_ends_with(lx_str s, lx_str suf) {
    return suf.len <= s.len && memcmp(s.data + (s.len - suf.len), suf.data, (size_t)suf.len) == 0;
}
int64_t lx_str_find_from(lx_str s, lx_str sub, int64_t start) {
    if (sub.len == 0) return start <= s.len ? start : -1;
    if (start < 0) start = 0;
    if (start > s.len || sub.len > s.len - start) return -1;
    const char *p = s.data + start;
    int64_t avail = s.len - sub.len - start + 1;
    if (sub.len == 1) {
        const char *q = (const char *)memchr(p, (unsigned char)sub.data[0], (size_t)avail);
        return q ? (int64_t)(q - s.data) : -1;
    }
    unsigned char first = (unsigned char)sub.data[0];
    while (avail > 0) {
        const char *q = (const char *)memchr(p, first, (size_t)avail);
        if (!q) return -1;
        if (memcmp(q, sub.data, (size_t)sub.len) == 0) return (int64_t)(q - s.data);
        int64_t skip = (int64_t)(q - p) + 1;
        p = q + 1;
        avail -= skip;
    }
    return -1;
}
int64_t lx_str_index_of(lx_str s, lx_str sub) { return lx_str_find_from(s, sub, 0); }
bool lx_str_contains(lx_str s, lx_str sub) { return lx_str_index_of(s, sub) >= 0; }
int64_t lx_str_count(lx_str s, lx_str sub) {
    if (sub.len == 0) return 0;
    int64_t n = 0, pos = 0;
    for (;;) {
        int64_t i = lx_str_find_from(s, sub, pos);
        if (i < 0) break;
        n += 1;
        pos = i + sub.len;
    }
    return n;
}
lx_str lx_str_repeat(lx_str s, int64_t n) {
    if (n < 0) n = 0;
    int64_t total = s.len * n;
    char *p = lx_gc_new_raw((size_t)total + 1);
    if (!p) { fprintf(stderr, "panic: out of memory\n"); exit(1); }
    for (int64_t k = 0; k < n; k += 1) memcpy(p + k * s.len, s.data, (size_t)s.len);
    p[total] = '\0';
    return (lx_str){ p, total };
}
lx_str lx_str_replace(lx_str s, lx_str from, lx_str to) {
    if (from.len == 0) return (lx_str){ s.data, s.len };
    if (to.len <= from.len) {
        /* 替换串不更长时输出不超过原串：单遍扫描直接写，省掉第一遍计数扫描。 */
        char *p = lx_gc_new_raw((size_t)s.len + 1);
        if (!p) { fprintf(stderr, "panic: out of memory\n"); exit(1); }
        int64_t w = 0, pos = 0;
        for (;;) {
            int64_t j = lx_str_find_from(s, from, pos);
            if (j < 0) break;
            if (j > pos) { memcpy(p + w, s.data + pos, (size_t)(j - pos)); w += j - pos; }
            if (to.len > 0) { memcpy(p + w, to.data, (size_t)to.len); w += to.len; }
            pos = j + from.len;
        }
        if (pos < s.len) { memcpy(p + w, s.data + pos, (size_t)(s.len - pos)); w += s.len - pos; }
        p[w] = '\0';
        return (lx_str){ p, w };
    }
    int64_t cnt = lx_str_count(s, from);
    if (cnt == 0) return (lx_str){ s.data, s.len };
    int64_t total = (s.len - cnt * from.len) + cnt * to.len;
    char *p = lx_gc_new_raw((size_t)total + 1);
    if (!p) { fprintf(stderr, "panic: out of memory\n"); exit(1); }
    int64_t w = 0, pos = 0;
    for (;;) {
        int64_t j = lx_str_find_from(s, from, pos);
        if (j < 0) break;
        if (j > pos) { memcpy(p + w, s.data + pos, (size_t)(j - pos)); w += j - pos; }
        if (to.len > 0) { memcpy(p + w, to.data, (size_t)to.len); w += to.len; }
        pos = j + from.len;
    }
    if (pos < s.len) { memcpy(p + w, s.data + pos, (size_t)(s.len - pos)); w += s.len - pos; }
    p[total] = '\0';
    return (lx_str){ p, total };
}
int64_t lx_utf8_decode(lx_str s, int64_t i, int64_t *n) {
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
bool lx_str_parse_i64(lx_str s, int64_t *out) {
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
bool lx_str_parse_i32(lx_str s, int32_t *out) {
    int64_t v = 0;
    if (!lx_str_parse_i64(s, &v)) return false;
    if (v < INT32_MIN || v > INT32_MAX) return false;
    *out = (int32_t)v;
    return true;
}
bool lx_str_parse_f64(lx_str s, double *out) {
    if (s.len == 0) return false;
    /* strtod 会跳过前导空白，这里显式拒绝，口径与 to_i32/to_i64 一致 */
    if (lx_str_is_ws(s.data[0])) return false;
    char stackbuf[128];
    char *buf = stackbuf;
    int heap = 0;
    if (s.len >= (int64_t)sizeof stackbuf) {
        buf = (char *)malloc((size_t)s.len + 1);
        if (!buf) { fprintf(stderr, "panic: out of memory\n"); exit(1); }
        heap = 1;
    }
    memcpy(buf, s.data, (size_t)s.len);
    buf[s.len] = '\0';
    char *end = NULL;
    double v = strtod(buf, &end);
    int ok = end && end == buf + s.len;
    if (heap) free(buf);
    if (!ok) return false;
    *out = v;
    return true;
}
