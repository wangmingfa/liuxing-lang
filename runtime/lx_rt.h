#ifndef LX_RT_H
#define LX_RT_H

#if defined(__linux__) && !defined(_GNU_SOURCE)
#define _GNU_SOURCE
#endif
#if defined(__linux__) && !defined(_POSIX_C_SOURCE)
#define _POSIX_C_SOURCE 200809L
#endif
#include <stdint.h>
#include <stdbool.h>
#if defined(__clang__)
#define LX_HOT_NOOPT __attribute__((optnone))
#elif defined(__GNUC__)
#define LX_HOT_NOOPT __attribute__((optimize("O0")))
#else
#define LX_HOT_NOOPT
#endif
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <errno.h>
#include <setjmp.h>
#include <pthread.h>
#include <unistd.h>
#include <time.h>
#include <signal.h>
#include <float.h>
#ifndef _WIN32
#include <stddef.h>
#include <sys/wait.h>
#include <sys/types.h>
#include <sys/socket.h>
#include <sys/time.h>
#include <sys/un.h>
#include <arpa/inet.h>
#include <netdb.h>
#include <netinet/tcp.h>
#include <fcntl.h>
#include <poll.h>
#include <dlfcn.h>
#include <dirent.h>
#include <sys/stat.h>
#endif
#ifdef __APPLE__
#include <mach-o/dyld.h>
#endif
#include <math.h>
static inline uint32_t lx_hot_f32_bits(float v) { uint32_t u; memcpy(&u, &v, sizeof u); return u; }
static inline float lx_hot_f32_from_bits(uint32_t u) { float v; memcpy(&v, &u, sizeof v); return v; }
static inline uint64_t lx_hot_f64_bits(double v) { uint64_t u; memcpy(&u, &v, sizeof u); return u; }
static inline double lx_hot_f64_from_bits(uint64_t u) { double v; memcpy(&v, &u, sizeof v); return v; }
#ifdef _WIN32
#define WIN32_LEAN_AND_MEAN
#define NOMINMAX
#include <winsock2.h>
#include <ws2tcpip.h>
#include <windows.h>
#include <shellapi.h>
#include <io.h>
#include <direct.h>
#include <fcntl.h>
#include <sys/stat.h>
#endif
extern long long lx_alloc_stats_total;
extern int lx_alloc_stats_on;
extern pthread_once_t lx_alloc_stats_once;
void lx_alloc_stats_do_init(void);
int lx_alloc_stats_check(void);
void lx_alloc_note(void);
extern int lx_inspect_mode_on;
extern long long lx_inspect_allocs;
extern long long lx_inspect_bytes;
int lx_inspect_enable(void);
int lx_inspect_active(void);
static inline void lx_inspect_note(size_t n) {
if (lx_inspect_mode_on) {
__atomic_fetch_add(&lx_inspect_allocs, 1, __ATOMIC_RELAXED);
__atomic_fetch_add(&lx_inspect_bytes, (long long)n, __ATOMIC_RELAXED);
}
}
extern void *(*lx_alloc_real_malloc)(size_t);
extern void *(*lx_alloc_real_calloc)(size_t, size_t);
extern void *(*lx_alloc_real_realloc)(void *, size_t);
void *lx_alloc_malloc(size_t n);
void *lx_alloc_calloc(size_t n, size_t sz);
void *lx_alloc_realloc(void *p, size_t n);
#define malloc(sz) lx_alloc_malloc(sz)
#define calloc(n, sz) lx_alloc_calloc((n), (sz))
#define realloc(p, sz) lx_alloc_realloc((p), (sz))
long long lx_alloc_count(void);
typedef struct lx_closure { void *fn; void *env; } lx_closure;
typedef struct lx_str { const char *data; int64_t len; } lx_str;
enum { LX_CK_RELEASE = 1, LX_CK_CLOSE = 2, LX_CK_PANIC = 3, LX_CK_STALL = 4 };
typedef struct lx_cleanup_rec { uint32_t site; uint8_t kind; int32_t code; } lx_cleanup_rec;
#define LX_CLEANUP_SLOTS 8
typedef struct lx_cleanup_report {
lx_cleanup_rec slot[LX_CLEANUP_SLOTS];
uint8_t len;
uint32_t overflow;
lx_str panic_msg;   /* §9.2 first_panic：首个清理期 Panic 的载荷 */
uint8_t has_panic;
uint8_t cancelled;  /* §10.1/§10.4：取消不是失败，不计入 total() */
} lx_cleanup_report;
void lx_cleanup_push(lx_cleanup_report *r, uint32_t site, uint8_t kind, int32_t code);
uint32_t lx_cleanup_total(const lx_cleanup_report *r);
typedef struct lx_site { const char *file; uint32_t line; const char *ty; const char *path; const char *note; } lx_site;
extern const lx_site lx_sites[];
extern const uint32_t lx_site_count;
uint32_t lx_cleanup_failures(const lx_cleanup_report *r);
uint32_t lx_cleanup_overflow(const lx_cleanup_report *r);
const char *lx_cleanup_kind_name(uint8_t k);
extern void lx_gc_root_add(void *p);
extern void *lx_gc_new(size_t n);
extern void *lx_gc_new_raw(size_t n);
int lx_cleanup_fmt_rec(const lx_cleanup_rec *rec, char *buf, int cap);
lx_str lx_cleanup_detail(const lx_cleanup_report *r, int32_t i);
lx_str lx_cleanup_panic_msg(const lx_cleanup_report *r);
void lx_cleanup_render(const lx_cleanup_report *r, FILE *f);
extern lx_cleanup_report *lx_spill_reports;
extern uint32_t lx_spill_count;
extern uint32_t lx_spill_overflow;
extern pthread_mutex_t lx_spill_mtx;
int32_t lx_cleanup_spill(lx_cleanup_report *r);
uint32_t lx_cleanup_spilled_total(void);
const lx_cleanup_rec *lx_spill_find(int32_t i);
lx_str lx_cleanup_spilled_detail(int32_t i);
void lx_cleanup_exit_hook(void);
void lx_cleanup_spill_free(void);
typedef struct lx_unwind_frame {
struct lx_unwind_frame *prev;
jmp_buf jb;
void *payload;         /* §9 阶段 1：本帧值槽区起点（无值槽时为 NULL） */
uint32_t water;        /* 进帧时的 arena 水位（回收用） */
unsigned char on_heap; /* 值槽区退化走 malloc 时为 1 */
} lx_unwind_frame;
extern __thread lx_unwind_frame *lx_unwind_top;
#define LX_FRAME_ARENA (64u * 1024u)
extern __thread unsigned char lx_frame_arena[LX_FRAME_ARENA];
extern __thread uint32_t lx_frame_used;
#define LX_FRAME_RETIRE_MAX 64
extern __thread lx_unwind_frame *lx_frame_retire[LX_FRAME_RETIRE_MAX];
extern __thread int lx_frame_retire_n;
void *lx_frame_enter(lx_unwind_frame *f, size_t n);
void *lx_slot_enter(lx_unwind_frame *f, size_t n);
void lx_frame_pop(void);
void lx_frame_release(lx_unwind_frame *f);
void lx_slot_exit(lx_unwind_frame *f);
void lx_frame_exit(void);
void lx_frame_retire_flush(void);
extern __thread int lx_panicking;
extern int lx_any_panicking;
extern __thread lx_str lx_panic_msg;
extern __thread const char *lx_panic_file;
extern __thread int64_t lx_panic_line;
void lx_panic_die_lx_at(lx_str msg, const char *file, int64_t line);
void lx_panic_die_at(const char *msg, const char *file, int64_t line);
void lx_panic_rethrow(void);
void lx_panic_raise_at(lx_str msg, const char *file, int64_t line);
void lx_panic_raise(lx_str msg);
void lx_cleanup_caught(lx_cleanup_report *r, uint32_t site);
#define LX_GUARD(rep, site, call) \
do { \
lx_unwind_frame _lx_g; \
_lx_g.prev = lx_unwind_top; \
lx_unwind_top = &_lx_g; \
if (lx_setjmp(_lx_g.jb) == 0) { call; lx_unwind_top = _lx_g.prev; } \
else { lx_unwind_top = _lx_g.prev; lx_cleanup_caught(&(rep), (site)); } \
} while (0)
#define LX_RETHROW_IF_PANICKING() do { if (__builtin_expect(__atomic_load_n(&lx_any_panicking, __ATOMIC_RELAXED), 0) && lx_panicking) lx_panic_rethrow(); } while (0)
#define lx_unreachable_end() __builtin_unreachable()
             #if defined(_WIN32)
#define lx_setjmp(b) setjmp(b)
#else
#define lx_setjmp(b) _setjmp(b)
#endif
#define LX_RELOAD(v) (*(__typeof__(v) volatile *)&(v))
extern void *lx_gc_new(size_t n);
extern void *lx_gc_new_raw(size_t n);
int64_t lx_str_len(lx_str s);
bool lx_str_eq(lx_str a, lx_str b);
#define LX_HASH_SEED 0x9E3779B97F4A7C15ULL
uint64_t lx_mix64(uint64_t x);
uint64_t lx_f64_bits(double v);
uint64_t lx_str_hash_seeded(lx_str s, uint64_t seed);
int32_t lx_str_cmp(lx_str a, lx_str b);
lx_str lx_ffi_str_copy(const char *data, int64_t len);
lx_str lx_ffi_str_cstr(const char *s);
char *lx_ffi_str_cstr_dup(lx_str s);
lx_str lx_str_concat(lx_str a, lx_str b);
lx_str lx_str_slice(lx_str s, int64_t lo, int64_t hi, const char *file, int64_t line);
lx_str lx_str_from_i64(int64_t v);
lx_str lx_str_from_u64(uint64_t v);
lx_str lx_str_from_f64(double v);
lx_str lx_str_from_cp(uint32_t cp);
lx_str lx_str_from_cps(const void *data, int64_t n);
bool lx_str_from_utf8(const uint8_t *data, int64_t n, lx_str *out);
bool lx_str_parse_u64(lx_str s, uint64_t *out);
bool lx_str_parse_u32(lx_str s, uint32_t *out);
bool lx_str_parse_u16(lx_str s, uint16_t *out);
bool lx_str_parse_u8(lx_str s, uint8_t *out);
bool lx_str_parse_hex_u64(lx_str s, uint64_t *out);
bool lx_str_parse_hex_i64(lx_str s, int64_t *out);
extern bool lx_str_parse_f64(lx_str s, double *out);
bool lx_str_parse_f32(lx_str s, float *out);
bool lx_str_parse_bool(lx_str s, bool *out);
uint8_t lx_str_at(lx_str s, int64_t i, const char *file, int64_t line);
char *lx_io_cstr(lx_str s);
int32_t lx_io_class(int32_t e);
lx_str lx_io_msg(const char *what, lx_str path, int32_t e);
int32_t lx_io_file_kind(lx_str path, int64_t *out_kind, lx_str *msg);
int32_t lx_io_list_dir(lx_str path, lx_str *out, lx_str *msg);
int32_t lx_io_read_file(lx_str path, lx_str *out, lx_str *msg);
int32_t lx_io_write_file(lx_str path, lx_str data, int32_t append, int64_t *nb, lx_str *msg);
int32_t lx_io_read_line(lx_str *out, lx_str *msg);
typedef struct lx_proc_handle {
    int pid;
    int cap;            /* stdout 管道读端（-1 = 未捕获） */
    char *buf;          /* 捕获时收集 stdout 的缓冲（malloc） */
    int64_t len;
    int waited;
} lx_proc_handle;
int32_t lx_proc_spawn(lx_str cmd, lx_str *args, int64_t nargs, int32_t cap, lx_proc_handle **out, lx_str *msg);
void lx_proc_drain(lx_proc_handle *h);
int32_t lx_proc_wait(lx_proc_handle *h, int32_t *code, lx_str *msg);
int32_t lx_proc_output(lx_proc_handle *h, char **buf, int64_t *len, lx_str *msg);
int32_t lx_proc_kill(lx_proc_handle *h, lx_str *msg);
void lx_proc_close(lx_proc_handle *h);
extern void lx_gc_wait_block_begin(void);
extern void lx_gc_wait_block_end(void);
lx_str lx_net_lit(const char *s);
lx_str lx_net_err(const char *what, int32_t e);
lx_str lx_net_detail(const char *what, const char *d);
int32_t lx_file_open(lx_str path, int32_t create, int64_t *out_fd, lx_str *msg);
int32_t lx_file_read(int64_t fd, int64_t max, char **out, int64_t *outlen, lx_str *msg);
int32_t lx_file_write(int64_t fd, const char *data, int64_t len, lx_str *msg);
int32_t lx_file_close(int64_t fd, lx_str *msg);
int32_t lx_io_mkdir(lx_str path, lx_str *msg);
int32_t lx_io_remove_file(lx_str path, lx_str *msg);
int32_t lx_io_remove_dir(lx_str path, lx_str *msg);
int32_t lx_io_rename(lx_str from, lx_str to, lx_str *msg);
int32_t lx_io_metadata(lx_str path, int64_t *out_kind, int64_t *out_len, int64_t *out_mtime, lx_str *msg);
int32_t lx_file_seek(int64_t fd, int64_t offset, int64_t whence, int64_t *out_pos, lx_str *msg);
int32_t lx_file_flush(int64_t fd, lx_str *msg);
int32_t lx_net_connect(lx_str host, int32_t port, int64_t *out_fd, lx_str *msg);
int32_t lx_net_send(int64_t fd, const char *data, int64_t len, lx_str *msg);
int32_t lx_net_recv(int64_t fd, int64_t max, char **out, int64_t *outlen, lx_str *msg);
int32_t lx_net_shutdown(int64_t fd, lx_str *msg);
int32_t lx_net_close(int64_t fd, lx_str *msg);
int32_t lx_net_set_timeout(int64_t fd, int64_t ms, lx_str *msg);
int lx_net_apply_reuse_opts(int64_t fd, int32_t reuse_addr, int32_t reuse_port, lx_str *msg);
int32_t lx_net_listen_options(lx_str host, int32_t port, int32_t reuse_addr, int32_t reuse_port, int64_t *out_fd, lx_str *msg);
int32_t lx_net_listen(lx_str host, int32_t port, int64_t *out_fd, lx_str *msg);
int32_t lx_net_accept(int64_t fd, int64_t *out_fd, lx_str *msg);
int32_t lx_net_local_port(int64_t fd, int32_t *out_port, lx_str *msg);
int32_t lx_net_set_nodelay(int64_t fd, int32_t on, lx_str *msg);
int32_t lx_net_set_keepalive(int64_t fd, int32_t on, lx_str *msg);
int32_t lx_net_udp_option(int64_t fd, int32_t opt, int64_t ival, lx_str s1, lx_str s2, lx_str *msg);
int32_t lx_net_peer_port(int64_t fd, int32_t *out_port, lx_str *msg);
lx_str lx_net_strdup(const char *s, int64_t n);
int32_t lx_net_sock_read_wait(int fd, lx_str *msg);
int32_t lx_net_udp_bind_options(lx_str host, int32_t port, int32_t reuse_addr, int32_t reuse_port, int64_t *out_fd, lx_str *msg);
int32_t lx_net_udp_bind(lx_str host, int32_t port, int64_t *out_fd, lx_str *msg);
int32_t lx_net_udp_connect(lx_str host, int32_t port, int64_t *out_fd, lx_str *msg);
int32_t lx_net_udp_send(int64_t fd, const char *data, int64_t len, lx_str *msg);
int32_t lx_net_udp_send_to(int64_t fd, const char *data, int64_t len, lx_str host, int32_t port, lx_str *msg);
int32_t lx_net_udp_recv(int64_t fd, int64_t max, char **out, int64_t *outlen, lx_str *msg);
int32_t lx_net_udp_recv_from(int64_t fd, int64_t max, char **out, int64_t *outlen, lx_str *out_host, int32_t *out_port, lx_str *msg);
int32_t lx_net_unix_path(lx_str path, struct sockaddr_un *su, socklen_t *out_len, lx_str *msg);
int32_t lx_net_unix_connect(lx_str path, int64_t *out_fd, lx_str *msg);
int32_t lx_net_unix_listen(lx_str path, int64_t *out_fd, lx_str *msg);
int32_t lx_net_unix_accept(int64_t fd, int64_t *out_fd, lx_str *msg);
int32_t lx_net_unix_dgram_open(int32_t nonblock, int64_t *out_fd, lx_str *msg);
int32_t lx_net_unix_dgram_bind(lx_str path, int32_t nonblock, int64_t *out_fd, lx_str *msg);
int32_t lx_net_unix_dgram_connect(lx_str path, int32_t nonblock, int64_t *out_fd, lx_str *msg);
int32_t lx_net_unix_dgram_unbound(int32_t nonblock, int64_t *out_fd, lx_str *msg);
int32_t lx_net_unix_dgram_send(int64_t fd, const char *data, int64_t len, lx_str *msg);
int32_t lx_net_unix_dgram_send_to(int64_t fd, const char *data, int64_t len, lx_str path, lx_str *msg);
int32_t lx_net_unix_dgram_recv_core(int64_t fd, int64_t max, int32_t with_from, char **out, int64_t *outlen, lx_str *out_path, lx_str *msg);
int32_t lx_net_unix_dgram_recv(int64_t fd, int64_t max, char **out, int64_t *outlen, lx_str *msg);
int32_t lx_net_unix_dgram_recv_from(int64_t fd, int64_t max, char **out, int64_t *outlen, lx_str *out_path, lx_str *msg);
int32_t lx_net_unix_peer_credentials(int64_t fd, int32_t *out_pid, int64_t *out_uid, int64_t *out_gid, lx_str *msg);
int32_t lx_net_unix_set_passcred(int64_t fd, int32_t on, lx_str *msg);
int32_t lx_net_unix_recv_cred(int64_t fd, int64_t max, char **out, int64_t *outlen, int32_t *out_pid, int64_t *out_uid, int64_t *out_gid, lx_str *msg);
int32_t lx_net_unix_dgram_recv_cred(int64_t fd, int64_t max, int32_t with_from, char **out, int64_t *outlen, lx_str *out_path, int32_t *out_pid, int64_t *out_uid, int64_t *out_gid, lx_str *msg);
int32_t lx_net_unix_take_fd(struct msghdr *mh, int *out_fd, lx_str *msg);
int32_t lx_net_unix_send_with_fd(int64_t fd, const char *data, int64_t len, int64_t pass_fd, lx_str *msg);
int32_t lx_net_unix_recv_with_fd(int64_t fd, int64_t max, char **out, int64_t *outlen, int64_t *out_pass_fd, lx_str *msg);
int32_t lx_net_unix_dgram_send_with_fd(int64_t fd, const char *data, int64_t len, int64_t pass_fd, lx_str path, int32_t with_path, lx_str *msg);
int32_t lx_net_unix_dgram_recv_with_fd(int64_t fd, int64_t max, int32_t with_from, char **out, int64_t *outlen, lx_str *out_path, int64_t *out_pass_fd, lx_str *msg);
void lx_cleanup_merge(lx_cleanup_report *dst, const lx_cleanup_report *src);
extern __thread lx_cleanup_report *lx_cleanup_sink;
void lx_cleanup_flush(lx_cleanup_report *r);
#define LX_GC_ON 1
#define LX_GC_REUSE 1
#define LX_GC_THRESHOLD 262144
#define LX_GC_MIN_GROWTH (1 << 20)
#define LX_GC_GROWTH_PCT 50
typedef struct lx_gc_hdr {
    size_t size;
} lx_gc_hdr;
#define LX_GC_MARK 1u
#define LX_GC_NOPTR 2u
#define LX_GC_OLD 4u
#define LX_GC_BYTES(h) ((h)->size & ~(size_t)7u)
#define LX_GC_MARKED(h) (((h)->size & (size_t)LX_GC_MARK) != 0)
#define LX_GC_SET_MARKED(h) ((h)->size |= (size_t)LX_GC_MARK)
#define LX_GC_CLR_MARKED(h) ((h)->size &= ~(size_t)LX_GC_MARK)
#define LX_GC_NOPTR_P(h) (((h)->size & (size_t)LX_GC_NOPTR) != 0)
#define LX_GC_OLD_P(h) (((h)->size & (size_t)LX_GC_OLD) != 0)
#define LX_GC_SET_OLD(h) ((h)->size |= (size_t)LX_GC_OLD)
#define LX_GC_CLR_OLD(h) ((h)->size &= ~(size_t)LX_GC_OLD)
#define LX_GC_PAYLOAD(o) ((void *)((unsigned char *)(o) + sizeof(lx_gc_hdr)))
#define LX_GC_NURSERY 0
static inline size_t lx_gc_raw_bytes(const void *payload) {
    if (!payload) return 0;
    const lx_gc_hdr *h = ((const lx_gc_hdr *)payload) - 1;
    return LX_GC_BYTES(h);
}
extern lx_gc_hdr **lx_gc_objs;
extern size_t lx_gc_objs_n;
extern size_t lx_gc_objs_cap;
#define LX_GC_CLASS_MIN 16
#define LX_GC_CLASS_STEP 16
#define LX_GC_CLASS_MAX 512
#define LX_GC_NCLASSES (LX_GC_CLASS_MAX / LX_GC_CLASS_STEP)
extern lx_gc_hdr *lx_gc_free[LX_GC_NCLASSES];
#define LX_GC_BIG_MAX ((size_t)128 * 1024)
extern const size_t lx_gc_big_sizes[];
#define LX_GC_NBIG 16 /* 与上面 lx_gc_big_sizes 的元素个数一致 */
extern lx_gc_hdr *lx_gc_free_big[LX_GC_NBIG];
int lx_gc_big_class(size_t size, size_t *want);
int lx_gc_big_exact(size_t size);
extern size_t lx_gc_reused;
extern size_t lx_gc_pool_bytes;
extern lx_gc_hdr **lx_gc_tab;
extern size_t lx_gc_tab_cap;
extern lx_gc_hdr **lx_gc_oldtab;
extern size_t lx_gc_oldtab_cap;
extern size_t lx_gc_live_count(void);
extern size_t lx_gc_live;
extern size_t lx_gc_committed;
extern size_t lx_gc_threshold;
extern size_t lx_gc_max_heap;
extern size_t lx_gc_blocked;
extern size_t lx_gc_runs;
extern size_t lx_gc_freed;
extern size_t lx_gc_peak;
extern lx_gc_hdr **lx_gc_wl;
extern size_t lx_gc_wl_n;
extern size_t lx_gc_wl_cap;
extern lx_gc_hdr **lx_gc_old;
extern size_t lx_gc_old_n;
extern size_t lx_gc_old_cap;
extern lx_gc_hdr **lx_gc_old_new;
extern size_t lx_gc_old_new_n;
extern size_t lx_gc_old_new_cap;
extern size_t lx_gc_nursery_threshold;
extern size_t lx_gc_young_alloc;
extern int lx_gc_minor_mode;
extern size_t lx_gc_minors;
extern size_t lx_gc_majors;
extern size_t lx_gc_promoted;
extern size_t lx_gc_minor_ns;
extern size_t lx_gc_major_ns;
extern int64_t lx_now_ns(void);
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
    uint64_t *keep_old;      /* 与 keepbuf 同下标：1=该条目已判定为非新生代根（minor 扫描跳过） */
    size_t keep_n;
    size_t keep_cap;
    lx_gc_mark *mstack;      /* 影子标记栈：进入作用域 push、离开 pop */
    size_t msp;
    size_t mcap;
    int blocking;            /* §24.8 阻塞点嵌套计数 */
    const void *ret_base;    /* 正在返回的值：作用域 pop 后仍要按值保活 */
    size_t ret_bytes;
    size_t ret_depth;        /* 全部函数内作用域弹完后的 msp 深度：只在最后一次 pop 时保活 */
    int ret_kept;
    int ready;               /* 本线程已初始化并登记进线程表 */
    lx_gc_hdr **wb_keys;     /* 写屏障记忆集：被写入过的老对象（开地址哈希，0 空） */
    size_t wb_cap;
    size_t wb_n;
    struct lx_gc_tls *next;  /* 线程注册表链 */
} lx_gc_tls;
extern lx_gc_tls lx_gc_main_state;
extern __thread lx_gc_tls lx_gc_thread_state;
extern volatile int lx_gc_mt;
extern int lx_gc_mt_hint;
int lx_gc_mt_load(void);
int lx_gc_mt_fast(void);
extern pthread_t lx_gc_main_pthread;
void __attribute__((constructor)) lx_gc_capture_main_pthread(void);
int lx_gc_thread_is_main(void);
static inline lx_gc_tls *lx_gc_cur(void) {
    if (__builtin_expect(!lx_gc_mt_load(), 1)) return &lx_gc_main_state;
    return lx_gc_thread_is_main() ? &lx_gc_main_state : &lx_gc_thread_state;
}
static inline lx_gc_tls *lx_gc_cur_thread(void) {
    return lx_gc_thread_is_main() ? &lx_gc_main_state : &lx_gc_thread_state;
}
#define lx_gc_t (*lx_gc_cur())
#define lx_gc_tls_ready (lx_gc_cur()->ready)
extern pthread_mutex_t lx_gc_alloc_mtx;
extern pthread_mutex_t lx_gc_park_mtx;
extern pthread_cond_t lx_gc_park_cv;
extern pthread_cond_t lx_gc_resume_cv;
extern int lx_gc_want_stop;
extern int lx_gc_parked;
extern int lx_gc_safe_blocked;
extern int lx_gc_collect_busy;
extern lx_gc_tls *lx_gc_threads;
extern int lx_gc_nthreads;
extern pthread_once_t lx_gc_once;
extern uintptr_t lx_gc_heap_lo;
extern uintptr_t lx_gc_heap_hi;
void lx_gc_lock(void);
void lx_gc_unlock(void);
#if defined(__clang__)
#define LX_SAFEPOINT_ATTR __attribute__((noinline, preserve_all))
#else
#define LX_SAFEPOINT_ATTR __attribute__((noinline))
#endif
#if defined(__clang__) || defined(__GNUC__)
#define LX_NOINLINE_ATTR __attribute__((noinline))
#else
#define LX_NOINLINE_ATTR
#endif
void LX_SAFEPOINT_ATTR lx_gc_safepoint(void);
void lx_gc_mark_waiter(void);
void lx_gc_unmark_waiter(void);
void lx_gc_wait_block_begin(void);
void lx_gc_wait_block_end(void);
void lx_gc_boot_shared(void);
void lx_gc_tls_init(void);
void lx_gc_thread_exit(void);
int lx_ffi_thread_enter(int *saved_blocking);
void lx_ffi_thread_leave(int registered, int saved_blocking);
int lx_ffi_thread_register(void);
void lx_ffi_thread_unregister(int token);
lx_gc_mark lx_gc_enter(void);
void lx_gc_leave(lx_gc_mark m);
void lx_gc_keep_grow(lx_gc_tls *t);
static inline __attribute__((always_inline)) void lx_gc_keep_put(lx_gc_tls *t, void *payload) {
    size_t i = t->keep_n;
    t->keepbuf[i] = payload;
    t->keep_old[i >> 6] &= ~((uint64_t)1 << (i & 63));
    t->keep_n = i + 1;
}
void lx_gc_keep_raw_slow(void *payload);
static inline __attribute__((always_inline)) void lx_gc_keep_raw(void *payload) {
    if (!LX_GC_ON || !payload) return;
    lx_gc_tls *t = &lx_gc_t;
    if (lx_gc_tls_ready && t->keep_n < t->keep_cap) {
        lx_gc_keep_put(t, payload);
        return;
    }
    lx_gc_keep_raw_slow(payload);
}
static inline void lx_gc_keep_region(const void *base, size_t bytes) {
    if (!LX_GC_ON || !base || bytes < sizeof(void *)) return;
    const unsigned char *p = (const unsigned char *)base;
    uintptr_t lo = lx_gc_heap_lo, hi = lx_gc_heap_hi;
    if (!lx_gc_tls_ready) {
        for (size_t i = 0; i + sizeof(void *) <= bytes; i += sizeof(void *)) {
            void *w;
            memcpy(&w, p + i, sizeof(w));
            if (!w) continue;
            uintptr_t u = (uintptr_t)w;
            if (u >= lo && u < hi) lx_gc_keep_raw_slow(w);
        }
        return;
    }
    lx_gc_tls *t = &lx_gc_t;
    for (size_t i = 0; i + sizeof(void *) <= bytes; i += sizeof(void *)) {
        void *w;
        memcpy(&w, p + i, sizeof(w));
        if (!w) continue;
        uintptr_t u = (uintptr_t)w;
        if (u >= lo && u < hi) {
            if (t->keep_n < t->keep_cap) lx_gc_keep_put(t, w);
            else lx_gc_keep_raw_slow(w);
        }
    }
}
void lx_gc_set_ret(const void *base, size_t bytes, size_t pops);
void lx_gc_clear_ret(void);
void lx_gc_scope_push_slow(void);
static inline __attribute__((always_inline)) void lx_gc_scope_push(void) {
    if (!LX_GC_ON) return;
    lx_gc_tls *t = &lx_gc_t;
    if (!lx_gc_tls_ready || t->msp == t->mcap) { lx_gc_scope_push_slow(); return; }
    lx_gc_mark m;
    m.keep = t->keep_n;
    m.top = t->top;
    t->mstack[t->msp++] = m;
    if (lx_gc_mt_load()) lx_gc_safepoint();
}
void lx_gc_scope_pop_extra(void);
static inline __attribute__((always_inline)) void lx_gc_scope_pop(void) {
    if (!LX_GC_ON) return;
    lx_gc_tls *t = &lx_gc_t;
    if (!lx_gc_tls_ready || t->msp == 0) return;
    t->msp -= 1;
    lx_gc_mark m = t->mstack[t->msp];
    if (m.keep < t->keep_n) t->keep_n = m.keep;
    if (m.top < t->top) t->top = m.top;
    if (t->ret_base || lx_gc_mt_load()) lx_gc_scope_pop_extra();
}
void lx_gc_keep_slow(void *payload);
#define LX_IT_NEXT(h, out) \
    ((h).pk_has ? ((h).pk_has = 0, *(out) = (h).pk_buf, true) : (h).nx((h).st, (out)))
#define LX_IT_NEXT_SRC(s, h, out) \
    (LX_IT_NEXT((h), (out)) ? true : \
     (((h).errf && *(h).errf) ? (memcpy(&(s)->err, (h).errv, sizeof((s)->err)), (s)->failed = 1, false) : false))
static inline __attribute__((always_inline)) void lx_gc_keep(void *payload) {
    if (!LX_GC_ON || !payload) return;
    if (lx_gc_tls_ready && lx_gc_t.keep_n < lx_gc_t.keep_cap) {
        lx_gc_keep_put(&lx_gc_t, payload);
        if (lx_gc_mt_load()) lx_gc_safepoint();
        return;
    }
    lx_gc_keep_slow(payload);
}
size_t lx_gc_hash(const void *payload);
lx_gc_hdr **lx_gc_tab_slot(lx_gc_hdr **tab, size_t cap, const void *payload);
lx_gc_hdr *lx_gc_slot(const void *payload);
int lx_gc_obj_reserve(void);
void lx_gc_rebuild(void);
void lx_gc_oldtab_rebuild(void);
void lx_gc_oldtab_sync(void);
int lx_gc_cmp_start(const void *a, const void *b);
extern lx_gc_hdr **lx_gc_starts;
extern size_t lx_gc_starts_n;
extern size_t lx_gc_starts_cap;
void lx_gc_sort_by_start(lx_gc_hdr **arr, size_t n);
void lx_gc_build_starts(void);
extern int lx_gc_starts_ready;
extern int lx_gc_fc_queries;
lx_gc_hdr *lx_gc_find_containing(void *w);
lx_gc_hdr *lx_gc_old_owner_in(lx_gc_hdr **tab, size_t n, const void *slot);
lx_gc_hdr *lx_gc_old_owner(const void *slot);
void lx_gc_wb_add(lx_gc_hdr *h);
static inline void lx_gc_wb_region(void *base, size_t bytes) {
    (void)bytes;
    if (!LX_GC_ON || !base || lx_gc_old_n + lx_gc_old_new_n == 0) return;
    uintptr_t bp = (uintptr_t)base;
    if (bp < lx_gc_heap_lo || bp >= lx_gc_heap_hi) return;
    lx_gc_hdr *h = lx_gc_old_owner(base);
    if (h) lx_gc_wb_add(h);
}
static inline void lx_gc_wb_buf(void *payload) {
    if (!LX_GC_ON || !payload) return;
    lx_gc_hdr *h = ((lx_gc_hdr *)payload) - 1;
    if (LX_GC_OLD_P(h)) lx_gc_wb_add(h);
}
void lx_gc_old_reserve(lx_gc_hdr ***arr, size_t *cap, size_t need);
void lx_gc_old_merge(void);
void lx_gc_clear_wb(void);
int lx_gc_mark_word(void *w);
void lx_gc_scan(const void *base, size_t words);
extern void **lx_gc_proots;
extern size_t lx_gc_proots_n, lx_gc_proots_cap;
extern pthread_mutex_t lx_gc_proots_mtx;
typedef struct lx_gc_gslot { void *base; size_t words; } lx_gc_gslot;
extern lx_gc_gslot lx_gc_gslots[4096];
extern size_t lx_gc_gslots_n;
void lx_gc_register_global_slot(void *base, size_t bytes);
void lx_gc_scan_keeps(lx_gc_tls *t);
typedef struct lx_sync_keep_node { void *ptr; struct lx_sync_keep_node *next; } lx_sync_keep_node;
extern lx_sync_keep_node *lx_sync_keep_head;
extern pthread_mutex_t lx_sync_keep_mtx;
void lx_gc_mark_all(void);
void lx_gc_free_dead(lx_gc_hdr *h);
void lx_gc_collect_minor_locked(void);
void lx_gc_collect_locked(void);
int lx_gc_stop_requested(void);
void lx_gc_collect_stw(int minor);
void lx_gc_collect(void);
void lx_gc_report(void);
void lx_gc_free_all(void);
size_t lx_gc_live_count(void);
size_t lx_gc_push_slow(void *base, size_t words);
static inline __attribute__((always_inline)) size_t lx_gc_push(void *base, size_t words) {
    if (!LX_GC_ON || words == 0) return lx_gc_t.top;
    int mt = lx_gc_mt_load();
    lx_gc_tls *t = mt ? lx_gc_cur() : &lx_gc_main_state;
    if (__builtin_expect(t->ready && t->top < t->rcap, 1)) {
        t->rb[t->top] = base;
        t->rw[t->top] = words;
        t->top += 1;
        if (__builtin_expect(mt != 0, 0)) lx_gc_safepoint();
        return t->top;
    }
    return lx_gc_push_slow(base, words);
}
static inline void lx_gc_pop_to(size_t top) {
    lx_gc_tls *t = &lx_gc_t;
    if (top < t->top) t->top = top;
    if (lx_gc_mt_load()) lx_gc_safepoint();
}
static inline void lx_gc_keep_drop_words(lx_gc_tls *t, const void *base, size_t words) {
    if (!base || words == 0 || t->keep_n == 0) return;
    const void *const *w = (const void *const *)base;
    void **kb = t->keepbuf;
    size_t n = t->keep_n;
    for (size_t r = 0; r < n; r += 1) {
        void *p = kb[r];
        if (!p) continue;
        for (size_t k = 0; k < words; k += 1) {
            if (w[k] == p) { kb[r] = NULL; break; }
        }
    }
}
void lx_gc_root_release(void *slot);
int32_t lx_ffi_last_error(void);
void lx_gc_blocking_enter(void);
void lx_gc_blocking_exit(void);
static inline void *lx_gc_finish(lx_gc_hdr *h, int raw) {
    if (!lx_gc_obj_reserve()) {
        fprintf(stderr, "panic: out of memory\n");
        exit(1);
    }
    size_t size = LX_GC_BYTES(h);
    h->size = size | (raw ? (size_t)LX_GC_NOPTR : 0);
    void *p = LX_GC_PAYLOAD(h);
    uintptr_t hp = (uintptr_t)p;
    if (hp < lx_gc_heap_lo) lx_gc_heap_lo = hp;
    if (hp + size > lx_gc_heap_hi) lx_gc_heap_hi = hp + size;
    if (!raw) memset(p, 0, size);
    lx_gc_objs[lx_gc_objs_n++] = h;
    lx_gc_live += 1;
    if (!LX_GC_ON) return p;
    lx_gc_committed += size + sizeof(lx_gc_hdr);
    lx_gc_young_alloc += size + sizeof(lx_gc_hdr);
    if (lx_gc_committed > lx_gc_peak) lx_gc_peak = lx_gc_committed;
    /* 新生代哈希按新生代规模扩容；老年代对象不在本表（常驻 lx_gc_oldtab） */
    size_t need = (lx_gc_objs_n + 1) * 10;
    if (need > lx_gc_tab_cap * 7) lx_gc_rebuild();
    *lx_gc_tab_slot(lx_gc_tab, lx_gc_tab_cap, p) = h;
    return p;
}
void *lx_gc_alloc_slow(size_t size, int raw);
static inline void *lx_gc_alloc_impl(size_t size, int raw) {
    lx_alloc_note();
    lx_inspect_note(size);
    if (LX_GC_ON) {
        lx_gc_tls *t = &lx_gc_t;
        if (lx_gc_tls_ready && !t->blocking && !lx_gc_mt_load()) {
            size_t sz = (size + 15) & ~(size_t)15;
            if (sz < (size_t)LX_GC_CLASS_MIN) sz = (size_t)LX_GC_CLASS_MIN;
            int big = -1;
            if (sz > (size_t)LX_GC_CLASS_MAX && sz <= LX_GC_BIG_MAX) {
                size_t want = 0;
                big = lx_gc_big_class(sz, &want);
                if (big >= 0) sz = want;
            }
            size_t total = sizeof(lx_gc_hdr) + sz;
            if (lx_gc_committed + total < lx_gc_threshold
                && total * 2 < lx_gc_threshold
                && lx_gc_young_alloc + total < lx_gc_nursery_threshold
                && (!lx_gc_max_heap || lx_gc_committed + total <= lx_gc_max_heap)) {
                if (sz <= (size_t)LX_GC_CLASS_MAX) {
                    int cls = (int)((sz - (size_t)LX_GC_CLASS_MIN) / LX_GC_CLASS_STEP);
                    lx_gc_hdr *f = lx_gc_free[cls];
                    if (f) {
                        lx_gc_free[cls] = *(lx_gc_hdr **)LX_GC_PAYLOAD(f);
                        f->size = sz;
                        lx_gc_reused += 1;
                        return lx_gc_finish(f, raw);
                    }
                } else if (big >= 0) {
                    lx_gc_hdr *f = lx_gc_free_big[big];
                    if (f) {
                        lx_gc_free_big[big] = *(lx_gc_hdr **)LX_GC_PAYLOAD(f);
                        f->size = sz;
                        lx_gc_reused += 1;
                        return lx_gc_finish(f, raw);
                    }
                }
                lx_gc_hdr *h = (lx_gc_hdr *)lx_alloc_real_malloc(total);
                if (h) {
                    h->size = sz;
                    lx_gc_pool_bytes += total;
                    return lx_gc_finish(h, raw);
                }
            }
        }
    }
    return lx_gc_alloc_slow(size, raw);
}
static inline void *lx_gc_alloc(size_t size) { return lx_gc_alloc_impl(size, 0); }
static inline void *lx_gc_alloc_raw(size_t size) { return lx_gc_alloc_impl(size, 1); }
void *lx_gc_alloc_raw_growable(size_t size);
void *lx_gc_new(size_t n);
void *lx_gc_new_raw(size_t n);
typedef struct lx_sync_obj {
    pthread_mutex_t mtx;
    pthread_t owner;
    int locked;
    int kind; /* 0=Mutex, 1=RwLock */
    int write_locked;
    int readers;
    int once_set;
    pthread_t writer_owner;
    void *payload;
} lx_sync_obj;
typedef struct lx_sync_guard_hdr {
    lx_sync_obj *obj;
    int64_t write;
} lx_sync_guard_hdr;
void lx_sync_panic(const char *m);
void lx_sync_keep_root(void *p);
lx_sync_obj *lx_sync_obj_new(size_t sz, int kind);
void *lx_sync_payload(lx_sync_obj *o);
void *lx_sync_lock(void *h);
void *lx_sync_read(void *h);
void *lx_sync_try_lock(void *h, int write);
void lx_sync_unlock(void *p);
int lx_sync_is_locked(void *h);
typedef struct lx_sync_cond {
    pthread_mutex_t m;
    pthread_cond_t cv;
} lx_sync_cond;
void *lx_sync_cond_new(void);
void *lx_sync_cond_wait(void *ch, void *p);
int64_t lx_sync_now_ms(void);
void *lx_sync_cond_wait_timeout(void *ch, void *p, int64_t ms);
void lx_sync_cond_notify_one(void *ch);
void lx_sync_cond_notify_all(void *ch);
void *lx_sync_oncelock_new(size_t sz);
int lx_sync_oncelock_set(void *h, const void *src, size_t sz);
int lx_sync_oncelock_is_set(void *h);
void *lx_sync_oncelock_get(void *h);
int lx_sync_memorder(int o);
void *lx_sync_atomic_new(const void *src, size_t sz);
uint64_t lx_sync_atomic_load(void *p, size_t sz, int ord);
void lx_sync_atomic_store(void *p, uint64_t v, size_t sz, int ord);
uint64_t lx_sync_atomic_cmpxchg(void *p, uint64_t expect, uint64_t nw, size_t sz, int soff, int foff);
uint64_t lx_sync_atomic_rmw(void *p, uint64_t v, size_t sz, int op, int ord);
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
extern lx_rt_deque *lx_rt_qs;
extern lx_rt_task *lx_rt_inject_head, *lx_rt_inject_tail;
extern pthread_mutex_t lx_rt_inject_mtx;
extern pthread_cond_t lx_rt_idle_cv;
extern int lx_rt_stopping;
extern int lx_rt_registered;
extern pthread_t *lx_rt_tids;
extern int lx_rt_nworkers;
extern int lx_rt_started;
extern __thread lx_rt_deque *lx_rt_local;
extern void lx_rt_task_free(lx_rt_task *t);
extern lx_rt_task *lx_rt_submit_ex(void (*fn)(void *, lx_rt_task *), void *env, int managed);
void lx_rt_deque_push(lx_rt_deque *q, lx_rt_task *t);
lx_rt_task *lx_rt_deque_pop(lx_rt_deque *q);
lx_rt_task *lx_rt_steal(void);
void lx_rt_inject(lx_rt_task *t);
lx_rt_task *lx_rt_inject_pop(void);
extern __thread int lx_rt_in_blocking_worker;
int lx_on_blocking_pool(void);
void lx_rt_run(lx_rt_task *t);
void *lx_rt_worker_main(void *arg);
int lx_rt_start(int n);
lx_rt_task *lx_rt_submit(void (*fn)(void *, lx_rt_task *), void *env);
lx_rt_task *lx_rt_submit_ex(void (*fn)(void *, lx_rt_task *), void *env, int managed);
void *lx_rt_wait(lx_rt_task *t);
void lx_rt_task_free(lx_rt_task *t);
extern lx_rt_task *lx_rt_bq_head, *lx_rt_bq_tail;
extern pthread_mutex_t lx_rt_bq_mtx;
extern pthread_cond_t lx_rt_bq_cv;
extern int lx_rt_bstopping;
extern pthread_t *lx_rt_btids;
extern int lx_rt_bn;
extern int lx_rt_bstarted;
extern pthread_mutex_t lx_rt_bstart_mtx;
void *lx_rt_blocking_main(void *arg);
void lx_rt_blocking_kickoff(void);
void lx_rt_submit_blocking(void (*fn)(void *, lx_rt_task *), void *env, int managed);
void lx_rt_shutdown(void);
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
void lx_future_cancel(lx_future *f);
extern void lx_waker_wake(void *w);
void lx_gc_root_add(void *p);
void lx_gc_root_remove(void *p);
#define LX_FFI_KEEP_CB_MAX 64
extern lx_closure lx_ffi_keep_cb_slots[LX_FFI_KEEP_CB_MAX];
extern void *lx_ffi_keep_cb_adapters[LX_FFI_KEEP_CB_MAX];
extern int lx_ffi_keep_cb_used[LX_FFI_KEEP_CB_MAX];
extern pthread_mutex_t lx_ffi_keep_cb_mtx;
int64_t lx_ffi_keep_cb_reserve(lx_closure c);
void lx_ffi_keep_cb_bind(int64_t id, void *adapter);
void *lx_ffi_keep_cb_ptr(int64_t id);
lx_closure lx_ffi_keep_cb_load(int64_t id);
void lx_ffi_keep_cb_release(int64_t id);
extern unsigned char lx_ffi_keep_cb_tokens[LX_FFI_KEEP_CB_MAX];
void *lx_ffi_keep_cb_userdata(int64_t id);
void lx_panic_note(lx_cleanup_report *r);
typedef struct lx_thread_handle {
    pthread_t tid;
    int started, done, joined, has_panic;
    pthread_mutex_t mtx;
    pthread_cond_t cv;
    lx_closure task;
    lx_str panic_msg;
    const char *panic_file;      /* panic 源码位置（编译期静态字符串） */
    int64_t panic_line;
    lx_cleanup_report cleanup;   /* §10.4：本保护边界的清理报告 */
} lx_thread_handle;
void *lx_thread_ret(lx_thread_handle *h);
lx_thread_handle *lx_thread_spawn(lx_closure *task, size_t ret_size, void *(*body)(void *));
void *lx_thread_wait(lx_thread_handle *h);
void lx_thread_ensure_join(lx_thread_handle *h);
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
    /* M?：detach / try_take：非阻塞消费句柄。detached 后任务完成即自清理，
       不再等待；owner_released 表示 lx 变量作用域已离开。 */
    int detached, owner_released, finalized, watch_refs;
    /* `async fn main` 专用：入口线程没有执行器任务，主驱动用一个轻量
       lx_task_handle 当真实 waker（不提交 worker、不设 body_fn），
       计时器/子任务/句柄完成时由 lx_waker_wake 置位并叫醒 condvar。
       与任务句柄共用 timer_refs/released 的释放协议。 */
    int main_waker;
    void *body_fn;          /* 任务体包装：waker 重新提交时用 */
    void *tsm_env;          /* 任务体状态机 env（挂起期间登记持久根） */
    pthread_mutex_t mtx;
    pthread_cond_t cv;
    lx_closure task;        /* 任务闭包；由句柄保持 GC 可达 */
    lx_str panic_msg;
    const char *panic_file;      /* panic 源码位置（编译期静态字符串） */
    int64_t panic_line;
    lx_hwait *waiters;      /* M10：句柄 await 的挂起等待方链 */
    lx_cleanup_report cleanup;   /* §10.4：TaskOutcome 的清理报告 */
    struct lx_task_handle *kprev, *knext;   /* 组的 kids 链（纯 C 链表，不进 GC 堆） */
};
extern __thread lx_task_handle *lx_task_cur;
extern __thread lx_task_group *lx_task_group_cur;
void *lx_task_ret(lx_task_handle *h);
void lx_task_resubmit(lx_task_handle *h);
lx_task_group *lx_task_group_new(void);
void lx_task_group_free(lx_task_group *g);
void lx_task_group_enter(lx_task_group *g);
void lx_task_group_suspend(lx_task_group *g);
void lx_task_group_resume(lx_task_group *g);
int lx_task_group_chain_cancelled(lx_task_group *g);
void lx_task_group_cancel(lx_task_group *g);
extern void lx_task_handle_free(lx_task_handle *h);
extern void lx_task_finalize_handle(lx_task_handle *h);
void lx_task_group_abort(lx_task_group *g);
lx_task_handle *lx_task_spawn(lx_closure *task, size_t ret_size, void (*body)(void *, lx_rt_task *), lx_task_group *g);
lx_task_handle *lx_task_spawn_blocking(lx_closure *task, size_t ret_size, void (*body)(void *, lx_rt_task *), lx_task_group *g);
void lx_waker_wake(void *w);
int lx_task_await_poll(lx_task_handle *h, void *w);
void lx_task_await_cancel(lx_task_handle *h, void *w);
void lx_task_finish(lx_task_handle *h);
void *lx_task_await_done(lx_task_handle *h);
int lx_yieldnow_poll(void *envv, void *ret, void *w);
bool lx_env_get(lx_str name, lx_str *out);
bool lx_env_set(lx_str name, lx_str val);
int64_t lx_now_ms(void);
int64_t lx_now_ns(void);
int64_t lx_deadline_in(int64_t ms);
void lx_bundle_autodetect_package_root(void);
void lx_runtime_init(void);
extern int lx_argc;
extern char **lx_argv;
void lx_args_capture(int argc, char **argv);
int64_t lx_arg_len(void);
lx_str lx_arg_at(int64_t i);
int64_t lx_wall_ms(void);
int64_t lx_wall_sec(void);
lx_str lx_utc_iso(int64_t sec);
extern __thread uint64_t lx_rand_state;
uint64_t lx_rand_next(void);
int64_t lx_random(void);
int64_t lx_rand_range(int64_t lo, int64_t hi);
void lx_rand_seed(int64_t n);
void lx_sleep_blocking(int64_t left_ms);
void lx_task_handle_free(lx_task_handle *h);
lx_task_handle *lx_main_waker_new(void);
void lx_main_waker_wait(lx_task_handle *h);
void lx_main_waker_release(lx_task_handle *h);
void lx_task_handle_timer_ref(void *w);
void lx_task_handle_timer_unref(void *w);
typedef struct lx_timer_ent {
    int64_t deadline;   /* 单调毫秒绝对时刻 */
    uint64_t id;        /* 注册令牌：cancel 只按 id 查，不解引用令牌，避免悬垂 */
    void *waker;        /* 任务句柄；NULL = 无人可唤醒 */
} lx_timer_ent;
extern lx_timer_ent **lx_tim_heap;
extern int64_t lx_tim_len, lx_tim_cap;
extern pthread_mutex_t lx_tim_mtx;
extern pthread_cond_t lx_tim_cv;
extern pthread_t lx_tim_thread;
extern int lx_tim_started;
extern uint64_t lx_tim_next_id;
int lx_tim_less(const lx_timer_ent *a, const lx_timer_ent *b);
void lx_tim_sift_up(int64_t i);
void lx_tim_sift_down(int64_t i);
void lx_tim_push(lx_timer_ent *e);
void lx_tim_remove_at(int64_t i);
lx_timer_ent *lx_tim_pop(void);
void *lx_tim_main(void *arg);
int64_t lx_timer_register(int64_t deadline, void *waker);
extern void lx_timer_cancel(int64_t tok) __attribute__((unused));
void lx_timer_cancel(int64_t tok);
extern int64_t lx_timer_pending(void) __attribute__((unused));
int64_t lx_timer_pending(void);
typedef struct lx_sleep_env {
    int64_t deadline;   /* 单调毫秒绝对时刻 */
    int64_t tok;        /* 注册令牌（0 = 未注册） */
    int st;             /* 0 = 未注册，1 = 已注册，2 = Ready */
} lx_sleep_env;
int lx_sleep_poll(void *envv, void *ret, void *w);
void lx_sleep_cancel(void *envv);
typedef struct lx_wt_env {
    lx_future *inner;   /* 内层 future（包在 GC 对象里，随外壳保活） */
    int64_t deadline;   /* 单调毫秒绝对时刻 */
    int64_t tok;        /* 自己的计时器令牌（0 = 未注册） */
} lx_wt_env;
typedef struct lx_race_env {
    lx_future *a;
    lx_future *b;
} lx_race_env;
void lx_wt_cancel(void *envv);
void lx_race_cancel(void *envv);
void lx_task_group_task_done(lx_task_handle *h);
void lx_task_group_end(lx_task_group *g);
void *lx_task_wait(lx_task_handle *h);
void lx_task_finalize_handle(lx_task_handle *h);
void lx_task_handle_release(lx_task_handle *h);
void *lx_task_try_take(lx_task_handle *h);
int lx_task_is_finished(lx_task_handle *h);
int lx_task_has_failed(lx_task_handle *h);
int lx_task_was_cancelled(lx_task_handle *h);
lx_str lx_task_failure_message(lx_task_handle *h);
void lx_task_detach(lx_task_handle *h);
void lx_task_retain_watch(lx_task_handle *h);
void lx_task_release_watch(lx_task_handle *h);
void lx_task_cancel(lx_task_handle *h);
int lx_check_cancelled(void);
typedef struct lx_fdw_ent {
    int64_t id;
    int64_t fd;
    int32_t events;
    int32_t ready;
    void *waker;
    struct lx_fdw_ent *next;
} lx_fdw_ent;
extern lx_fdw_ent *lx_fdw_head;
extern pthread_mutex_t lx_fdw_mtx;
extern pthread_t lx_fdw_thread;
extern int lx_fdw_started;
extern int lx_fdw_wake_ok;
extern int64_t lx_fdw_next_id;
extern int64_t lx_fdw_wake_r;
extern int64_t lx_fdw_wake_w;
int lx_fdw_wake_init(void);
void lx_fdw_wake_notify(void);
void lx_fdw_wake_drain(void);
#ifdef _WIN32
#define LX_FDW_IN POLLRDNORM
#define LX_FDW_OUT POLLWRNORM
#define LX_FDW_ERR (POLLERR | POLLHUP | POLLNVAL)
#else
#define LX_FDW_IN POLLIN
#define LX_FDW_OUT POLLOUT
#define LX_FDW_ERR (POLLERR | POLLHUP | POLLNVAL)
#endif
void *lx_fdw_main(void *arg);
int64_t lx_fdw_register(int64_t fd, int32_t events, void *waker);
void lx_fdw_cancel(int64_t id);
int lx_fdw_consume(int64_t id);
void lx_fdw_wake_fd(int64_t fd);
void lx_fdw_block(int64_t fd, int32_t events);
void lx_fdw_block_ms(int64_t fd, int32_t events, int32_t timeout_ms);
typedef struct lx_anet_res_i64 {
    int32_t tag;
    union { struct { int64_t f0; } Ok; struct { lx_str f0; } Err; } u;
} lx_anet_res_i64;
typedef struct lx_anet_res_unit {
    int32_t tag;
    union { struct { unsigned char f0; } Ok; struct { lx_str f0; } Err; } u;
} lx_anet_res_unit;
typedef struct lx_anet_vec_u8 {
    void *data;
    int64_t len;
    int64_t cap;
} lx_anet_vec_u8;
typedef struct lx_anet_res_vec {
    int32_t tag;
    union { struct { lx_anet_vec_u8 f0; } Ok; struct { lx_str f0; } Err; } u;
} lx_anet_res_vec;
typedef struct lx_anet_res_tup2 {
    int32_t tag;
    union {
        struct { struct { lx_anet_vec_u8 f0; lx_str f1; } f0; } Ok;
        struct { lx_str f0; } Err;
    } u;
} lx_anet_res_tup2;
typedef struct lx_anet_res_vec_cred {
    int32_t tag;
    union {
        struct { struct { lx_anet_vec_u8 f0; int32_t f1; int64_t f2; int64_t f3; } f0; } Ok;
        struct { lx_str f0; } Err;
    } u;
} lx_anet_res_vec_cred;
typedef struct lx_anet_res_tup2_cred {
    int32_t tag;
    union {
        struct { struct { lx_anet_vec_u8 f0; lx_str f1; int32_t f2; int64_t f3; int64_t f4; } f0; } Ok;
        struct { lx_str f0; } Err;
    } u;
} lx_anet_res_tup2_cred;
typedef struct lx_anet_res_vec_fd {
    int32_t tag;
    union {
        struct { struct { lx_anet_vec_u8 f0; int64_t f1; } f0; } Ok;
        struct { lx_str f0; } Err;
    } u;
} lx_anet_res_vec_fd;
typedef struct lx_anet_res_tup2_fd {
    int32_t tag;
    union {
        struct { struct { lx_anet_vec_u8 f0; lx_str f1; int64_t f2; } f0; } Ok;
        struct { lx_str f0; } Err;
    } u;
} lx_anet_res_tup2_fd;
typedef struct lx_dns_addr {
    struct sockaddr_storage ss;
    int32_t len;
    int32_t family;
    int32_t socktype;
    int32_t protocol;
} lx_dns_addr;
typedef struct lx_dns_job {
    struct lx_dns_job *next;
    char *host;
    char portbuf[16];
    int32_t gai;
    int32_t oom;
    int32_t naddrs;
    lx_dns_addr *addrs;
    int32_t done;
    int32_t abandoned;
    int32_t has_waker;
    void *waker;
} lx_dns_job;
extern pthread_mutex_t lx_dns_mtx;
extern pthread_cond_t lx_dns_cv;
extern lx_dns_job *lx_dns_head;
extern lx_dns_job *lx_dns_tail;
extern int lx_dns_started;
extern int32_t lx_dns_threads;
extern int32_t lx_dns_workers;
char *lx_dns_cstr(lx_str host);
int32_t lx_dns_copy_addrs(struct addrinfo *res, lx_dns_addr **out, int32_t *out_n, int32_t *oom);
int32_t lx_dns_resolve_cstr(const char *h, const char *portbuf, lx_dns_addr **out, int32_t *out_n, int32_t *gai_out, int32_t *oom);
int32_t lx_dns_literal(lx_str host, int32_t port, lx_dns_addr **out, int32_t *out_n);
void *lx_dns_worker(void *arg);
void lx_dns_pool_init_locked(void);
lx_dns_job *lx_dns_submit(lx_str host, int32_t port);
int lx_dns_job_attach(lx_dns_job *job, void *w);
void lx_dns_job_wait(lx_dns_job *job);
int lx_dns_job_take(lx_dns_job *job, lx_dns_addr **out_addrs, int32_t *out_n, int32_t *out_gai, int32_t *out_oom);
void lx_dns_job_detach(lx_dns_job *job);
int32_t lx_anet_connect_begin(lx_dns_addr *addrs, int32_t naddrs, int32_t start, int32_t *next_idx, int64_t *out_fd, lx_str *msg);
int32_t lx_anet_connect_finish(int64_t fd, lx_str *msg);
extern int32_t lx_tls_write_step(int64_t handle, const char *data, int64_t len, int64_t *out_n, int32_t *out_evt, lx_str *msg);
extern int32_t lx_tls_read_step(int64_t handle, int64_t max, char **out, int64_t *out_len, int32_t *out_evt, lx_str *msg);
int32_t lx_anet_send_once(int64_t fd, int64_t tls, const char *data, int64_t rem, int64_t *out_n, int32_t *out_evt, lx_str *msg);
int32_t lx_anet_recv_once(int64_t fd, int64_t tls, int64_t max, char **out, int64_t *out_len, int32_t *out_evt, lx_str *msg);
typedef struct lx_anet_connect_env {
    lx_str host;
    int32_t port;
    int64_t fd;
    int64_t wid;
    int32_t st; /* 0=待解析, 1=等待可写, 2=完成/取消, 3=异步解析中, 4=有地址待 connect */
    int32_t have_result;
    lx_dns_job *dns_job;
    lx_dns_addr *addrs;
    int32_t naddrs;
    int32_t next_idx;
} lx_anet_connect_env;
void lx_anet_connect_cancel(void *envv);
int lx_anet_connect_poll(void *envv, void *ret, void *w);
typedef struct lx_anet_send_env {
    int64_t fd;
    int64_t tls;
    const char *data;
    int64_t len;
    int64_t off;
    int64_t wid;
    int32_t st;
    int32_t have_result;
} lx_anet_send_env;
void lx_anet_send_cancel(void *envv);
int lx_anet_send_poll(void *envv, void *ret, void *w);
typedef struct lx_anet_recv_env {
    int64_t fd;
    int64_t tls;
    int64_t max;
    int64_t wid;
    int32_t st;
    int32_t have_result;
} lx_anet_recv_env;
void lx_anet_recv_cancel(void *envv);
int lx_anet_recv_poll(void *envv, void *ret, void *w);
int32_t lx_anet_accept_once(int64_t fd, int64_t *out_fd, lx_str *msg);
typedef struct lx_anet_accept_env {
    int64_t fd;
    int64_t wid;
    int32_t st; /* 0=尝试 accept, 1=等待可读, 2=完成/取消 */
    int32_t have_result;
} lx_anet_accept_env;
void lx_anet_accept_cancel(void *envv);
int lx_anet_accept_poll(void *envv, void *ret, void *w);
typedef struct lx_anet_unix_connect_env {
    lx_str path;
    int64_t fd;
    int64_t wid;
    int32_t st; /* 0=待 connect, 1=等待可写, 2=完成/取消 */
    int32_t have_result;
} lx_anet_unix_connect_env;
void lx_anet_unix_connect_cancel(void *envv);
int32_t lx_anet_unix_connect_begin(lx_str path, int64_t *out_fd, lx_str *msg);
int32_t lx_anet_unix_connect_finish(int64_t fd, lx_str *msg);
int lx_anet_unix_connect_poll(void *envv, void *ret, void *w);
void lx_anet_udg_fill_err(void *ret, int32_t with_from, lx_str msg);
typedef struct lx_anet_unix_dgram_send_env {
    int64_t fd;
    const char *data;
    int64_t len;
    int64_t wid;
    int32_t st; /* 0=尝试发送 1=等待可写 2=完成/取消 */
    int32_t have_result;
} lx_anet_unix_dgram_send_env;
void lx_anet_unix_dgram_send_cancel(void *envv);
int lx_anet_unix_dgram_send_poll(void *envv, void *ret, void *w);
typedef struct lx_anet_unix_dgram_send_to_env {
    int64_t fd;
    const char *data;
    int64_t len;
    lx_str path;
    int64_t wid;
    int32_t st;
    int32_t have_result;
} lx_anet_unix_dgram_send_to_env;
void lx_anet_unix_dgram_send_to_cancel(void *envv);
int lx_anet_unix_dgram_send_to_poll(void *envv, void *ret, void *w);
typedef struct lx_anet_unix_dgram_recv_env {
    int64_t fd;
    int64_t max;
    int64_t wid;
    int32_t with_from;
    int32_t st;
    int32_t have_result;
} lx_anet_unix_dgram_recv_env;
void lx_anet_unix_dgram_recv_cancel(void *envv);
int lx_anet_unix_dgram_recv_poll(void *envv, void *ret, void *w);
void lx_anet_cred_stream_fill_err(void *ret, lx_str msg);
void lx_anet_cred_dgram_fill_err(void *ret, lx_str msg);
int32_t lx_anet_msghdr_ucred(void *mh_raw, int32_t *out_pid, int64_t *out_uid, int64_t *out_gid);
typedef struct lx_anet_unix_recv_cred_env {
    int64_t fd;
    int64_t max;
    int64_t wid;
    int32_t st;
    int32_t have_result;
} lx_anet_unix_recv_cred_env;
void lx_anet_unix_recv_cred_cancel(void *envv);
int lx_anet_unix_recv_cred_poll(void *envv, void *ret, void *w);
typedef struct lx_anet_unix_dgram_recv_cred_env {
    int64_t fd;
    int64_t max;
    int64_t wid;
    int32_t with_from;
    int32_t st;
    int32_t have_result;
} lx_anet_unix_dgram_recv_cred_env;
void lx_anet_unix_dgram_recv_cred_cancel(void *envv);
int lx_anet_unix_dgram_recv_cred_poll(void *envv, void *ret, void *w);
typedef struct lx_anet_unix_send_fd_env {
    int64_t fd;
    const char *data;
    int64_t len;
    int64_t pass_fd;
    int64_t off;
    int64_t wid;
    int32_t st;
    int32_t have_result;
    int32_t fd_sent;
} lx_anet_unix_send_fd_env;
void lx_anet_unix_send_fd_cancel(void *envv);
int lx_anet_unix_send_fd_poll(void *envv, void *ret, void *w);
typedef struct lx_anet_unix_dgram_send_fd_env {
    int64_t fd;
    const char *data;
    int64_t len;
    int64_t pass_fd;
    lx_str path;
    int64_t wid;
    int32_t st;
    int32_t have_result;
} lx_anet_unix_dgram_send_fd_env;
void lx_anet_unix_dgram_send_fd_cancel(void *envv);
int lx_anet_unix_dgram_send_fd_poll(void *envv, void *ret, void *w);
typedef struct lx_anet_unix_recv_fd_env {
    int64_t fd;
    int64_t max;
    int64_t wid;
    int32_t st;
    int32_t have_result;
} lx_anet_unix_recv_fd_env;
void lx_anet_unix_recv_fd_cancel(void *envv);
int lx_anet_unix_recv_fd_poll(void *envv, void *ret, void *w);
typedef struct lx_anet_unix_dgram_recv_fd_env {
    int64_t fd;
    int64_t max;
    int64_t wid;
    int32_t with_from;
    int32_t st;
    int32_t have_result;
} lx_anet_unix_dgram_recv_fd_env;
void lx_anet_unix_dgram_recv_fd_cancel(void *envv);
int lx_anet_unix_dgram_recv_fd_poll(void *envv, void *ret, void *w);
typedef struct lx_anet_res_tup {
    int32_t tag;
    union {
        struct { struct { lx_anet_vec_u8 f0; lx_str f1; int32_t f2; } f0; } Ok;
        struct { lx_str f0; } Err;
    } u;
} lx_anet_res_tup;
typedef struct lx_anet_res_env {
    lx_str host;
    int32_t port;
    int32_t resolved; /* 0=未开始 1=解析中 2=完成(成功或失败) 3=失败 */
    lx_str err;
    lx_dns_job *job;
    lx_dns_addr *addrs;
    int32_t naddrs;
} lx_anet_res_env;
void lx_anet_res_cancel(lx_anet_res_env *r);
void lx_anet_res_fail(lx_anet_res_env *r, lx_str msg);
int32_t lx_anet_res_step(lx_anet_res_env *r, void *w, int32_t *waiting);
int32_t lx_anet_udp_setnb(int64_t fd, lx_str *msg);
void lx_anet_udp_close_fd(int64_t fd);
int32_t lx_anet_udp_socket(lx_dns_addr *a, int64_t *out_fd, lx_str *msg);
int32_t lx_anet_udp_send_once(int64_t fd, const char *data, int64_t len, lx_str *msg);
int32_t lx_anet_udp_sendto_once(int64_t fd, const char *data, int64_t len, const struct sockaddr *sa, int32_t salen, lx_str *msg);
int32_t lx_anet_udp_recv_once(int64_t fd, int64_t max, char **out, int64_t *out_len, lx_str *out_host, int32_t *out_port, int32_t with_from, lx_str *msg);
void lx_anet_udp_fill_recv_err(void *ret, int32_t with_from, lx_str msg);
int lx_anet_apply_reuse_opts(int64_t fd, int32_t reuse_addr, int32_t reuse_port, lx_str *msg);
typedef struct lx_anet_udp_bind_env {
    lx_anet_res_env res;
    int32_t st; /* 0=进行中 2=完成/取消 */
    int32_t have_result;
    int32_t reuse_addr;
    int32_t reuse_port;
} lx_anet_udp_bind_env;
void lx_anet_udp_bind_cancel(void *envv);
int lx_anet_udp_bind_poll(void *envv, void *ret, void *w);
typedef struct lx_anet_udp_connect_env {
    lx_anet_res_env res;
    int64_t fd;
    int64_t wid;
    int32_t next_idx;
    int32_t st; /* 0=解析 4=尝试连接 1=等待可写 2=完成/取消 */
    int32_t have_result;
} lx_anet_udp_connect_env;
void lx_anet_udp_connect_cancel(void *envv);
int lx_anet_udp_connect_poll(void *envv, void *ret, void *w);
typedef struct lx_anet_udp_send_env {
    int64_t fd;
    const char *data;
    int64_t len;
    int64_t wid;
    int32_t st; /* 0=尝试发送 1=等待可写 2=完成/取消 */
    int32_t have_result;
} lx_anet_udp_send_env;
void lx_anet_udp_send_cancel(void *envv);
int lx_anet_udp_send_poll(void *envv, void *ret, void *w);
typedef struct lx_anet_udp_send_to_env {
    int64_t fd;
    const char *data;
    int64_t len;
    lx_anet_res_env res;
    int32_t next_idx;
    int64_t wid;
    int32_t st; /* 0=解析/尝试发送 1=等待可写 2=完成/取消 */
    int32_t have_result;
} lx_anet_udp_send_to_env;
void lx_anet_udp_send_to_cancel(void *envv);
int lx_anet_udp_send_to_poll(void *envv, void *ret, void *w);
typedef struct lx_anet_udp_recv_env {
    int64_t fd;
    int64_t max;
    int64_t wid;
    int32_t with_from;
    int32_t st; /* 0=尝试读取 1=等待可读 2=完成/取消 */
    int32_t have_result;
} lx_anet_udp_recv_env;
void lx_anet_udp_recv_cancel(void *envv);
int lx_anet_udp_recv_poll(void *envv, void *ret, void *w);
int64_t lx_anet_chunked_end(const char *buf, int64_t len);
typedef struct lx_anet_read_env {
    int64_t fd;
    int64_t tls;
    int32_t mode; /* 0=until, 1=exact, 2=all, 3=body, 4=chunked */
    int64_t want; /* until/all 上限；exact 目标字节数；body: >=0 目标长度，<0 读到 EOF */
    int64_t limit; /* body EOF 模式总字节上限 */
    lx_str needle;
    char *buf;
    int64_t len;
    int64_t cap;
    int64_t wid;
    int32_t st; /* 0=可读尝试, 1=等待可读, 2=完成/取消 */
    int32_t have_result;
} lx_anet_read_env;
int lx_anet_read_append(lx_anet_read_env *e, const char *data, int64_t n);
int lx_anet_read_prefix(lx_anet_read_env *e, const char *data, int64_t len);
int lx_anet_read_has_needle(const char *buf, int64_t len, lx_str needle);
void lx_anet_read_fail(lx_anet_read_env *e, void *ret, lx_str msg);
void lx_anet_read_ok(lx_anet_read_env *e, void *ret);
void lx_anet_read_cancel(void *envv);
int lx_anet_read_poll(void *envv, void *ret, void *w);
typedef void *(*lx_tls_fn_meth)(void);
typedef void *(*lx_tls_fn_ctx_new)(void *);
typedef void (*lx_tls_fn_ctx_free)(void *);
typedef int (*lx_tls_fn_ctx_set_verify)(void *, int, void *);
typedef int (*lx_tls_fn_ctx_set_default_verify_paths)(void *);
typedef int (*lx_tls_fn_ctx_load_verify_locations)(void *, const char *, const char *);
typedef long (*lx_tls_fn_ctx_ctrl)(void *, int, long, void *);
typedef int (*lx_tls_fn_ctx_use_cert_file)(void *, const char *);
typedef int (*lx_tls_fn_ctx_use_key_file)(void *, const char *, int);
typedef int (*lx_tls_fn_ctx_check_key)(const void *);
typedef void *(*lx_tls_fn_ssl_new)(void *);
typedef void (*lx_tls_fn_ssl_free)(void *);
typedef int (*lx_tls_fn_ssl_set_fd)(void *, int);
typedef int (*lx_tls_fn_ssl_use_cert_file)(void *, const char *);
typedef int (*lx_tls_fn_ssl_use_key_file)(void *, const char *, int);
typedef int (*lx_tls_fn_ssl_check_key)(const void *);
typedef long (*lx_tls_fn_ssl_ctrl)(void *, int, long, void *);
typedef int (*lx_tls_fn_ssl_connect)(void *);
typedef int (*lx_tls_fn_ssl_accept)(void *);
typedef int (*lx_tls_fn_ssl_read)(void *, void *, int);
typedef int (*lx_tls_fn_ssl_write)(void *, const void *, int);
typedef int (*lx_tls_fn_ssl_shutdown)(void *);
typedef int (*lx_tls_fn_ssl_get_error)(const void *, int);
typedef long (*lx_tls_fn_ssl_get_verify_result)(const void *);
typedef void *(*lx_tls_fn_ssl_get0_param)(void *);
typedef int (*lx_tls_fn_ssl_set1_host)(void *, const char *);
typedef int (*lx_tls_fn_ssl_set_alpn_protos)(void *, const unsigned char *, unsigned int);
typedef void (*lx_tls_fn_ssl_get0_alpn_selected)(const void *, const unsigned char **, unsigned int *);
typedef int (*lx_tls_fn_x509_param_set1_ip)(void *, const char *);
typedef int (*lx_tls_fn_alpn_select_cb)(void *, const unsigned char **, unsigned char *, const unsigned char *, unsigned int, void *);
typedef void (*lx_tls_fn_ctx_set_alpn_select_cb)(void *, lx_tls_fn_alpn_select_cb, void *);
typedef void *(*lx_tls_fn_ssl_get_peer_cert)(const void *);
typedef void *(*lx_tls_fn_x509_get_subject_name)(const void *);
typedef char *(*lx_tls_fn_x509_name_oneline)(const void *, char *, int);
typedef void (*lx_tls_fn_x509_free)(void *);
typedef void (*lx_tls_fn_crypto_free)(void *, const char *, int);
typedef unsigned long (*lx_tls_fn_err_get_error)(void);
typedef unsigned long (*lx_tls_fn_err_peek_error)(void);
typedef void (*lx_tls_fn_err_clear_error)(void);
typedef void (*lx_tls_fn_err_error_string_n)(unsigned long, char *, size_t);
typedef const char *(*lx_tls_fn_x509_verify_cert_error_string)(long);
typedef struct lx_tls_api {
    lx_tls_fn_meth TLS_client_method;
    lx_tls_fn_meth TLS_server_method;
    lx_tls_fn_ctx_new SSL_CTX_new;
    lx_tls_fn_ctx_free SSL_CTX_free;
    lx_tls_fn_ctx_set_verify SSL_CTX_set_verify;
    lx_tls_fn_ctx_set_default_verify_paths SSL_CTX_set_default_verify_paths;
    lx_tls_fn_ctx_load_verify_locations SSL_CTX_load_verify_locations;
    lx_tls_fn_ctx_ctrl SSL_CTX_ctrl;
    lx_tls_fn_ctx_use_cert_file SSL_CTX_use_certificate_chain_file;
    lx_tls_fn_ctx_use_key_file SSL_CTX_use_PrivateKey_file;
    lx_tls_fn_ctx_check_key SSL_CTX_check_private_key;
    lx_tls_fn_ssl_new SSL_new;
    lx_tls_fn_ssl_free SSL_free;
    lx_tls_fn_ssl_set_fd SSL_set_fd;
    lx_tls_fn_ssl_use_cert_file SSL_use_certificate_chain_file;
    lx_tls_fn_ssl_use_key_file SSL_use_PrivateKey_file;
    lx_tls_fn_ssl_check_key SSL_check_private_key;
    lx_tls_fn_ssl_ctrl SSL_ctrl;
    lx_tls_fn_ssl_connect SSL_connect;
    lx_tls_fn_ssl_accept SSL_accept;
    lx_tls_fn_ssl_read SSL_read;
    lx_tls_fn_ssl_write SSL_write;
    lx_tls_fn_ssl_shutdown SSL_shutdown;
    lx_tls_fn_ssl_get_error SSL_get_error;
    lx_tls_fn_ssl_get_verify_result SSL_get_verify_result;
    lx_tls_fn_ssl_get0_param SSL_get0_param;
    lx_tls_fn_ssl_set1_host SSL_set1_host;
    lx_tls_fn_ssl_set_alpn_protos SSL_set_alpn_protos;
    lx_tls_fn_ssl_get0_alpn_selected SSL_get0_alpn_selected;
    lx_tls_fn_ctx_set_alpn_select_cb SSL_CTX_set_alpn_select_cb;
    lx_tls_fn_ssl_get_peer_cert SSL_get1_peer_certificate;
    lx_tls_fn_x509_get_subject_name X509_get_subject_name;
    lx_tls_fn_x509_name_oneline X509_NAME_oneline;
    lx_tls_fn_x509_free X509_free;
    lx_tls_fn_crypto_free CRYPTO_free;
    lx_tls_fn_x509_param_set1_ip X509_VERIFY_PARAM_set1_ip_asc;
    lx_tls_fn_err_get_error ERR_get_error;
    lx_tls_fn_err_peek_error ERR_peek_error;
    lx_tls_fn_err_clear_error ERR_clear_error;
    lx_tls_fn_err_error_string_n ERR_error_string_n;
    lx_tls_fn_x509_verify_cert_error_string X509_verify_cert_error_string;
    void *ssl_handle;
    void *crypto_handle;
    void *ctx;
} lx_tls_api;
typedef struct lx_tls_sess {
    void *ssl;
    int64_t fd;
    int32_t handshaken;
    int32_t shut;
    int32_t want_h2;
    int32_t server;
} lx_tls_sess;
typedef struct lx_tls_sctx {
    void *ctx;
    int32_t client_auth;
    unsigned char *alpn;
    unsigned int alpn_len;
} lx_tls_sctx;
extern lx_tls_api lx_tls;
extern pthread_mutex_t lx_tls_mtx;
extern int lx_tls_ok;
extern int lx_tls_ca_env_bad;
extern const char *lx_tls_init_err;
void lx_tls_missing_panic(void);
void *lx_tls_open_one(const char *path);
void lx_tls_close_one(void *h);
void *lx_tls_sym_one(void *h, const char *name);
void *lx_tls_open_any(const char *const *names, int n);
void *lx_tls_open_ssl_lib(void);
void *lx_tls_open_crypto_lib(void);
int lx_tls_take_sym(void *sslh, void *cryh, const char *name, void *dst, size_t n);
int lx_tls_take_sym2(void *sslh, void *cryh, const char *n1, const char *n2, void *dst, size_t n);
#define LX_TLS_TAKE(field, name) if (!lx_tls_take_sym(sslh, cryh, name, &lx_tls.field, sizeof lx_tls.field)) return 0
#define LX_TLS_TAKE2(field, name1, name2) if (!lx_tls_take_sym2(sslh, cryh, name1, name2, &lx_tls.field, sizeof lx_tls.field)) return 0
int lx_tls_resolve_all(void *sslh, void *cryh);
int lx_tls_ensure(void);
int lx_tls_last_timeout(void);
int lx_tls_fd_has_timeout(int64_t fd);
lx_str lx_tls_ssl_err(const char *what);
lx_tls_sess *lx_tls_sess_of(int64_t handle);
char *lx_tls_dup_cstr(lx_str s);
int lx_tls_err_has(const char *needle);
int lx_tls_key_mismatch_err(void);
int64_t lx_tls_session_open_ex2(int64_t fd, lx_str host, int32_t want_h2, lx_str cert, lx_str key, lx_str *msg);
int64_t lx_tls_session_open_ex(int64_t fd, lx_str host, int32_t want_h2, lx_str *msg);
int64_t lx_tls_session_open(int64_t fd, lx_str host, lx_str *msg);
lx_tls_sctx *lx_tls_sctx_of(int64_t handle);
int lx_tls_alpn_select_cb(void *ssl, const unsigned char **out, unsigned char *outlen, const unsigned char *in, unsigned int inlen, void *arg);
int32_t lx_tls_sctx_add_alpn(int64_t handle, lx_str proto, lx_str *msg);
int64_t lx_tls_sctx_new(lx_str cert, lx_str key, int32_t client_auth, lx_str ca, lx_str *msg);
int32_t lx_tls_sctx_close(int64_t handle, lx_str *msg);
int64_t lx_tls_server_session_open(int64_t sctx_handle, int64_t fd, lx_str *msg);
extern void lx_tls_session_free(int64_t handle);
extern int32_t lx_tls_connect_block(int64_t handle, lx_str *msg);
int32_t lx_tls_accept_block(int64_t sctx_handle, int64_t fd, int64_t timeout_ms, int64_t *out_handle, lx_str *msg);
void lx_tls_session_free(int64_t handle);
int32_t lx_tls_handshake_step(int64_t handle, int32_t *out_evt, lx_str *msg);
int32_t lx_tls_write_step(int64_t handle, const char *data, int64_t len, int64_t *out_n, int32_t *out_evt, lx_str *msg);
int32_t lx_tls_read_step(int64_t handle, int64_t max, char **out, int64_t *out_len, int32_t *out_evt, lx_str *msg);
int32_t lx_tls_connect_block(int64_t handle, lx_str *msg);
int32_t lx_tls_write_block(int64_t handle, const char *data, int64_t len, lx_str *msg);
int32_t lx_tls_read_block(int64_t handle, int64_t max, char **out, int64_t *out_len, lx_str *msg);
int32_t lx_tls_peer_subject(int64_t handle, lx_str *out, lx_str *msg);
lx_str lx_tls_alpn_selected(int64_t handle);
int32_t lx_tls_shutdown(int64_t handle, lx_str *msg);
int32_t lx_tls_close(int64_t handle, lx_str *msg);
int32_t lx_tls_connect(int64_t fd, lx_str host, int64_t *out_handle, lx_str *msg);
int32_t lx_tls_connect_with(int64_t fd, lx_str host, lx_str cert, lx_str key, int64_t *out_handle, lx_str *msg);
int32_t lx_tls_send(int64_t handle, const char *data, int64_t len, lx_str *msg);
int32_t lx_tls_recv(int64_t handle, int64_t max, char **out, int64_t *outlen, lx_str *msg);
typedef struct lx_anet_tls_env {
    int64_t fd;
    lx_str host;
    lx_str cert;
    lx_str key;
    int64_t sess;
    int64_t wid;
    int32_t st;
    int32_t have_result;
    int32_t enable;
} lx_anet_tls_env;
void lx_anet_tls_cancel(void *envv);
int lx_anet_tls_poll(void *envv, void *ret, void *w);
typedef struct lx_anet_tls_accept_env {
    int64_t fd;
    int64_t sctx;
    int64_t sess;
    int64_t wid;
    int32_t st; /* 0=握手尝试, 1=等待 fd 事件, 2=完成/取消 */
    int32_t have_result;
} lx_anet_tls_accept_env;
void lx_anet_tls_accept_release(lx_anet_tls_accept_env *e);
void lx_anet_tls_accept_cancel(void *envv);
int lx_anet_tls_accept_poll(void *envv, void *ret, void *w);
typedef struct lx_http_pool_ent {
    struct lx_http_pool_ent *next;
    int32_t kind;
    int32_t tls;
    lx_str host;
    int32_t port;
    int64_t fd;
    int64_t sess;
    int64_t idle_since;
} lx_http_pool_ent;
extern pthread_mutex_t lx_http_pool_mtx;
extern lx_http_pool_ent *lx_http_pool;
int64_t lx_http_pool_idle_ms(void);
void lx_http_pool_close_ent(lx_http_pool_ent *e);
int lx_http_pool_alive(int64_t fd, int32_t kind);
void lx_http_pool_sweep_locked(int64_t now, int32_t kind_only);
int lx_http_pool_key_eq(lx_http_pool_ent *e, int32_t kind, int32_t tls, lx_str host, int32_t port);
int64_t lx_net_http_pool_take(int64_t kind, int64_t tls, lx_str host, int64_t port);
int64_t lx_net_http_pool_fd(int64_t h);
int64_t lx_net_http_pool_tls(int64_t h);
void lx_net_http_pool_untrack(int64_t h);
int64_t lx_net_http_pool_put(int64_t kind, int64_t tls, lx_str host, int64_t port, int64_t fd, int64_t sess);
int32_t lx_net_http_pool_close_all(int64_t kind);
typedef struct lx_h2_buf { char *p; int64_t n, cap; } lx_h2_buf;
int lx_h2_buf_reserve(lx_h2_buf *b, int64_t extra);
int lx_h2_buf_add(lx_h2_buf *b, const void *data, int64_t len);
int lx_h2_buf_addc(lx_h2_buf *b, char c);
int lx_h2_buf_adds(lx_h2_buf *b, const char *s);
void lx_h2_buf_free(lx_h2_buf *b);
int64_t lx_h2_min64(int64_t a, int64_t b);
extern const char *const lx_h2_st_names[61];
extern const char *const lx_h2_st_vals[61];
typedef struct lx_h2_tbl_ent { char *name; int64_t nlen; char *val; int64_t vlen; } lx_h2_tbl_ent;
typedef struct lx_h2_stream lx_h2_stream;
typedef struct lx_h2_conn lx_h2_conn;
typedef struct lx_anet_h2_env lx_anet_h2_env;
enum { LX_H2_NEW = 0, LX_H2_CONNECTING = 1, LX_H2_TLS = 2, LX_H2_READY = 3, LX_H2_DEAD = 4 };
struct lx_h2_stream {
    lx_h2_conn *conn;
    lx_h2_stream *next;
    int32_t id;
    int32_t in_list;
    int32_t st; /* 0 活跃 1 成功 2 失败/取消 */
    int32_t headers_sent;
    int32_t headers_done;
    int32_t have_status;
    int32_t end_sent;
    int32_t end_recv;
    int32_t waiting_cont;
    int32_t pending_end;
    int32_t reused;      /* 请求落在从连接池复用的连接上（陈旧连接重试只看这种流） */
    int32_t sent_any;    /* 已把本流的帧装配进发送缓冲（保守估计「可能已上线」） */
    int32_t send_win;
    int64_t body_off;
    char *req_body;
    int64_t req_body_len;
    char *method;
    int64_t method_len;
    char *path;
    int64_t path_len;
    char *authority;
    int64_t authority_len;
    char *headers_blob;
    int64_t headers_len;
    lx_h2_buf hblock;
    lx_h2_buf resp;
    lx_str err;
};
struct lx_h2_conn {
    lx_h2_conn *pool_next;
    lx_h2_stream *streams;
    int32_t state;
    int32_t in_pool;
    int32_t refs;
    int32_t dead;
    int64_t fd;
    int64_t tls_sess;
    int32_t tls;
    int32_t port;
    char *host;
    int64_t host_len;
    char *unix_path;
    int64_t unix_path_len;
    lx_dns_addr *addrs;
    int32_t naddrs;
    int32_t next_idx;
    lx_str err;
    int64_t peer_max_frame;
    int64_t peer_initial_win;
    /* 对端 SETTINGS_MAX_CONCURRENT_STREAMS；0 表示尚未收到该设置项（按不限处理） */
    int64_t peer_max_streams;
    int32_t peer_settings_seen; /* 已读到对端非 ACK 的 SETTINGS（初始设置项生效） */
    int32_t ready_announced;    /* 已按 fd 唤醒等在容量上的任务 */
    int32_t reused;      /* 该连接曾被连接池复用 */
    int32_t closing;     /* close_all 之后不再接新流，空闲即关闭 */
    int64_t idle_since;  /* 变为空闲（无活跃流）的时刻，0 表示非空闲 */
    int64_t conn_send_win;
    int64_t next_sid;
    lx_h2_buf wbuf;
    int64_t woff;
    lx_h2_buf rbuf;
    int64_t roff;
    lx_h2_tbl_ent *dyn;
    int32_t dyn_len;
    int32_t dyn_cap;
    int64_t dyn_size;
    int64_t dyn_max;
};
struct lx_anet_h2_env {
    int32_t st;
    int32_t have_result;
    int32_t retried; /* 陈旧连接重试只做一次 */
    int64_t wid;
    int32_t wait_evt;
    lx_str host;
    lx_str unix_path;
    int32_t port;
    int32_t tls;
    lx_str authority;
    lx_str method;
    lx_str path;
    lx_str headers;
    const unsigned char *body_data;
    int64_t body_len;
    lx_h2_stream *stream;
};
extern pthread_mutex_t lx_h2_mtx;
extern lx_h2_conn *lx_h2_pool;
extern uint64_t lx_h2_gen;
extern const uint32_t lx_h2_huff_first_code[31];
extern const int16_t lx_h2_huff_first_sym[31];
extern const uint8_t lx_h2_huff_count[31];
extern const uint16_t lx_h2_huff_syms[257];
int lx_h2_huff_decode(const unsigned char *in, int64_t len, char **out, int64_t *outlen);
int lx_h2_hpack_int(const unsigned char *buf, int64_t len, int64_t *pos, int32_t prefix, uint64_t *out);
int lx_h2_hpack_string(const unsigned char *buf, int64_t len, int64_t *pos, char **out, int64_t *outlen);
void lx_h2_dyn_clear(lx_h2_conn *c);
void lx_h2_dyn_add(lx_h2_conn *c, const char *name, int64_t nlen, const char *val, int64_t vlen);
int lx_h2_tbl_get(lx_h2_conn *c, uint64_t idx, char **name, int64_t *nlen, char **val, int64_t *vlen);
int lx_h2_enc_int(lx_h2_buf *b, uint64_t val, int32_t prefix, uint8_t first);
int lx_h2_enc_str(lx_h2_buf *b, const char *s, int64_t len);
int lx_h2_enc_hdr(lx_h2_buf *b, const char *name, int64_t nlen, const char *val, int64_t vlen);
int lx_h2_is_forbidden_req_hdr(const char *n, int64_t len);
int lx_h2_encode_request(lx_h2_conn *c, lx_h2_stream *s, lx_h2_buf *b, lx_str *msg);
int lx_h2_put_frame(lx_h2_conn *c, uint8_t type, uint8_t flags, uint32_t sid, const char *payload, int64_t len);
void lx_h2_dyn_trim(lx_h2_conn *c);
int lx_h2_stream_process_hdr(lx_h2_stream *s, const char *name, int64_t nlen, const char *val, int64_t vlen, lx_str *msg);
int lx_h2_decode_hblock(lx_h2_conn *c, lx_h2_stream *s, lx_str *msg);
void lx_h2_conn_destroy(lx_h2_conn *c);
void lx_h2_conn_release(lx_h2_conn *c);
void lx_h2_stream_destroy(lx_h2_stream *s);
void lx_h2_stream_detach(lx_h2_conn *c, lx_h2_stream *s);
int32_t lx_h2_active_streams(lx_h2_conn *c);
int32_t lx_h2_has_capacity(lx_h2_conn *c);
int32_t lx_h2_idempotent_method(lx_str m);
void lx_h2_stream_finish_ok(lx_h2_conn *c, lx_h2_stream *s);
void lx_h2_stream_fail(lx_h2_conn *c, lx_h2_stream *s, lx_str msg);
void lx_h2_conn_fail(lx_h2_conn *c, lx_str msg);
void lx_h2_pool_gc(void);
int32_t lx_h2_pool_close_all(void);
int32_t lx_net_h2_close_all(void);
void lx_h2_yield_ms(int32_t ms);
lx_h2_conn *lx_h2_get_conn(lx_anet_h2_env *e);
char *lx_h2_dup_str(lx_str s, int64_t *outlen);
lx_h2_stream *lx_h2_stream_create(lx_h2_conn *c, lx_anet_h2_env *e);
void lx_h2_conn_init_ready(lx_h2_conn *c);
int32_t lx_h2_conn_step(lx_h2_conn *c, int32_t *evt, lx_str *msg);
int32_t lx_h2_flush(lx_h2_conn *c, int32_t *evt, lx_str *msg);
lx_h2_stream *lx_h2_find_stream(lx_h2_conn *c, uint32_t sid);
int lx_h2_send_window_update(lx_h2_conn *c, uint32_t sid, uint32_t inc);
void lx_h2_stream_send_body(lx_h2_conn *c, lx_h2_stream *s);
int lx_h2_stream_send_head(lx_h2_conn *c, lx_h2_stream *s, lx_str *msg);
void lx_h2_stream_proto_fail(lx_h2_conn *c, lx_h2_stream *s, lx_str msg);
int32_t lx_h2_process_frame(lx_h2_conn *c, uint8_t type, uint8_t flags, uint32_t sid, const char *payload, int64_t flen, lx_str *msg);
int32_t lx_h2_parse_buffered(lx_h2_conn *c, lx_str *msg);
int32_t lx_h2_conn_read(lx_h2_conn *c, int32_t *evt, lx_str *msg);
int32_t lx_h2_drive_stream(lx_h2_stream *s, int64_t *wait_fd, int32_t *wait_evt, lx_str *msg);
void lx_h2_env_drop_stream(lx_anet_h2_env *e, int send_rst);
void lx_anet_h2_cancel(void *envv);
int lx_anet_h2_poll(void *envv, void *ret, void *w);
typedef struct { uint32_t lo, hi; int32_t delta; } lx_case_rec;
extern const lx_case_rec lx_case_upper_tbl[];
extern const lx_case_rec lx_case_lower_tbl[];
extern int64_t lx_utf8_decode(lx_str s, int64_t i, int64_t *n);
bool lx_ws_cp(uint32_t cp);
int lx_str_is_ws(char c);
lx_str lx_str_trim_start(lx_str s);
lx_str lx_str_trim_end(lx_str s);
lx_str lx_str_trim(lx_str s);
uint32_t lx_case_map(uint32_t cp, const lx_case_rec *t, int n);
uint32_t lx_char_upper(uint32_t cp);
uint32_t lx_char_lower(uint32_t cp);
int64_t lx_utf8_put(uint32_t cp, char *p);
lx_str lx_str_case(lx_str s, const lx_case_rec *t, int n);
lx_str lx_str_to_lower(lx_str s);
lx_str lx_str_to_upper(lx_str s);
bool lx_str_starts_with(lx_str s, lx_str pre);
bool lx_str_ends_with(lx_str s, lx_str suf);
int64_t lx_str_find_from(lx_str s, lx_str sub, int64_t start);
int64_t lx_str_index_of(lx_str s, lx_str sub);
bool lx_str_contains(lx_str s, lx_str sub);
int64_t lx_str_count(lx_str s, lx_str sub);
lx_str lx_str_repeat(lx_str s, int64_t n);
lx_str lx_str_replace(lx_str s, lx_str from, lx_str to);
int64_t lx_utf8_decode(lx_str s, int64_t i, int64_t *n);
bool lx_str_parse_i64(lx_str s, int64_t *out);
bool lx_str_parse_i32(lx_str s, int32_t *out);
bool lx_str_parse_f64(lx_str s, double *out);

#endif
