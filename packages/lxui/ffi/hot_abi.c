/* lxui 热运行时与 HotApp ABI v1 C 结构体之间的只读/写入适配层。
 * lx 语言不能解引用 Ptr<T> 读字段，因此把这些薄访问器作为 lxui 包自带的 FFI
 * 源；应用依赖 lxui 时由 lx build 自动继承编译（见 build_spec_for 的依赖 FFI 收集）。
 * 布局必须与 crates/lx-dev-host/include/lx_hot_abi.h 保持一致。 */
#include <stdint.h>
#include <stddef.h>
#include <stdlib.h>
#include <string.h>

typedef struct {
    uint32_t abi_version;
    int32_t width;
    int32_t height;
    float scale;
    void *window;
    void *platform_ctx;
    void (*request_redraw)(void *);
    void (*log)(void *, const uint8_t *, size_t);
} lxui_hot_cfg;

typedef struct {
    int32_t code;
    uint32_t reserved;
    const uint8_t *message;
    size_t message_len;
} lxui_hot_result;

typedef struct {
    uint32_t kind;
    uint32_t flags;
    float x;
    float y;
    uint32_t key;
    uint32_t modifiers;
    int32_t width;
    int32_t height;
    const uint8_t *text;
    size_t text_len;
    float delta;
    uint32_t reserved;
} lxui_hot_event;

typedef struct {
    int32_t width;
    int32_t height;
    float scale;
    uint32_t clear;
    uint64_t time_ms;
} lxui_hot_frame_desc;

typedef struct {
    int32_t width;
    int32_t height;
    float scale;
    int32_t dirty;
    uint64_t present_ms;
} lxui_hot_frame_info;

typedef struct {
    const void *data;
    int64_t len;
} lxui_hot_u8_view;

/* 宿主平台扩展回调（经 cfg->platform_ctx 传入，布局与 lx-dev-host::LxHotHostOps 一致）。 */
typedef struct {
    uint32_t magic;
    uint32_t version;
    void *ctx;
    uint64_t (*resource_register)(void *ctx, const uint8_t *kind, int64_t kind_len,
                                  const uint8_t *name, int64_t name_len, void *ptr);
    void *(*resource_lookup)(void *ctx, uint64_t id);
    void (*resource_release)(void *ctx, uint64_t id);
    void (*window_begin_drag)(void *ctx);
    void (*ime_cancel)(void *ctx);
} lxui_hot_host_ops;

static const lxui_hot_host_ops *g_host_ops = NULL;

void lxui_hot_bind_ops(const lxui_hot_cfg *cfg) {
    g_host_ops = NULL;
    if (!cfg || !cfg->platform_ctx) return;
    const lxui_hot_host_ops *ops = (const lxui_hot_host_ops *)cfg->platform_ctx;
    if (ops->magic == 0x4c58484fu && ops->version == 1u) {
        g_host_ops = ops;
    }
}

int32_t lxui_hot_res_available(void) { return g_host_ops ? 1 : 0; }

/* 普通运行（无宿主资源表）时的模块内局部表；热模块模式走宿主回调。 */
typedef struct {
    uint64_t id;
    void *ptr;
} lxui_local_res;

static lxui_local_res *g_local_res = NULL;
static size_t g_local_res_len = 0;
static size_t g_local_res_cap = 0;
static uint64_t g_local_res_next = 1;

uint64_t lxui_hot_res_register(const uint8_t *kind, int64_t kind_len,
                               const uint8_t *name, int64_t name_len, void *ptr) {
    (void)kind; (void)kind_len; (void)name; (void)name_len;
    if (!ptr) return 0;
    if (g_host_ops && g_host_ops->resource_register) {
        return g_host_ops->resource_register(g_host_ops->ctx, kind, kind_len, name, name_len, ptr);
    }
    if (g_local_res_len == g_local_res_cap) {
        size_t ncap = g_local_res_cap ? g_local_res_cap * 2 : 16;
        lxui_local_res *nr = (lxui_local_res *)realloc(g_local_res, ncap * sizeof(lxui_local_res));
        if (!nr) return 0;
        g_local_res = nr;
        g_local_res_cap = ncap;
    }
    uint64_t id = g_local_res_next++;
    g_local_res[g_local_res_len].id = id;
    g_local_res[g_local_res_len].ptr = ptr;
    g_local_res_len++;
    return id;
}

void *lxui_hot_res_lookup(uint64_t id) {
    if (id == 0) return NULL;
    if (g_host_ops && g_host_ops->resource_lookup) {
        return g_host_ops->resource_lookup(g_host_ops->ctx, id);
    }
    for (size_t i = 0; i < g_local_res_len; i++) {
        if (g_local_res[i].id == id) return g_local_res[i].ptr;
    }
    return NULL;
}

void lxui_hot_res_release(uint64_t id) {
    if (id == 0) return;
    if (g_host_ops && g_host_ops->resource_release) {
        g_host_ops->resource_release(g_host_ops->ctx, id);
        return;
    }
    for (size_t i = 0; i < g_local_res_len; i++) {
        if (g_local_res[i].id == id) {
            g_local_res[i] = g_local_res[g_local_res_len - 1];
            g_local_res_len--;
            return;
        }
    }
}

void lxui_hot_request_window_drag(void) {
    if (g_host_ops && g_host_ops->window_begin_drag) g_host_ops->window_begin_drag(g_host_ops->ctx);
}

void lxui_hot_request_ime_cancel(void) {
    if (g_host_ops && g_host_ops->ime_cancel) g_host_ops->ime_cancel(g_host_ops->ctx);
}

int32_t lxui_hot_cfg_abi_version(const lxui_hot_cfg *cfg) {
    return cfg ? (int32_t)cfg->abi_version : 0;
}
int32_t lxui_hot_cfg_width(const lxui_hot_cfg *cfg) { return cfg ? cfg->width : 0; }
int32_t lxui_hot_cfg_height(const lxui_hot_cfg *cfg) { return cfg ? cfg->height : 0; }
float lxui_hot_cfg_scale(const lxui_hot_cfg *cfg) { return cfg ? cfg->scale : 1.0f; }

void lxui_hot_result_set(lxui_hot_result *out, int32_t code) {
    if (!out) return;
    out->code = code;
    out->reserved = 0;
    out->message = NULL;
    out->message_len = 0;
}

uint32_t lxui_hot_event_kind(const lxui_hot_event *ev) { return ev ? ev->kind : 0; }
uint32_t lxui_hot_event_flags(const lxui_hot_event *ev) { return ev ? ev->flags : 0; }
float lxui_hot_event_x(const lxui_hot_event *ev) { return ev ? ev->x : 0.0f; }
float lxui_hot_event_y(const lxui_hot_event *ev) { return ev ? ev->y : 0.0f; }
uint32_t lxui_hot_event_key(const lxui_hot_event *ev) { return ev ? ev->key : 0; }
int32_t lxui_hot_event_key_i32(const lxui_hot_event *ev) { return ev ? (int32_t)ev->key : 0; }
uint32_t lxui_hot_event_modifiers(const lxui_hot_event *ev) { return ev ? ev->modifiers : 0; }
int32_t lxui_hot_event_width(const lxui_hot_event *ev) { return ev ? ev->width : 0; }
int32_t lxui_hot_event_height(const lxui_hot_event *ev) { return ev ? ev->height : 0; }
float lxui_hot_event_delta(const lxui_hot_event *ev) { return ev ? ev->delta : 0.0f; }

static char *g_hot_event_text = NULL;
static size_t g_hot_event_text_cap = 0;
const char *lxui_hot_event_text(const lxui_hot_event *ev) {
    size_t len = ev && ev->text ? ev->text_len : 0;
    if (len > (size_t)(1024 * 1024)) len = (size_t)(1024 * 1024);
    if (g_hot_event_text_cap <= len) {
        size_t cap = len + 64;
        char *nb = (char *)realloc(g_hot_event_text, cap);
        if (!nb) return "";
        g_hot_event_text = nb;
        g_hot_event_text_cap = cap;
    }
    if (len > 0) memcpy(g_hot_event_text, ev->text, len);
    g_hot_event_text[len] = '\0';
    return g_hot_event_text;
}

int32_t lxui_hot_desc_width(const lxui_hot_frame_desc *desc) { return desc ? desc->width : 0; }
int32_t lxui_hot_desc_height(const lxui_hot_frame_desc *desc) { return desc ? desc->height : 0; }
float lxui_hot_desc_scale(const lxui_hot_frame_desc *desc) { return desc ? desc->scale : 1.0f; }
uint64_t lxui_hot_desc_time_ms(const lxui_hot_frame_desc *desc) { return desc ? desc->time_ms : 0; }

void lxui_hot_frame_info_set(lxui_hot_frame_info *out, int32_t width, int32_t height,
                             float scale, int32_t dirty, uint64_t present_ms) {
    if (!out) return;
    out->width = width;
    out->height = height;
    out->scale = scale;
    out->dirty = dirty;
    out->present_ms = present_ms;
}

/* 复制宿主传入的字节为 lx Vec<u8>（FFI 返回视图，lx 会立即深拷贝）。 */
static uint8_t *g_hot_read_buf = NULL;
static size_t g_hot_read_cap = 0;
lxui_hot_u8_view lxui_hot_read_bytes(const uint8_t *src, uint64_t len) {
    lxui_hot_u8_view view = { NULL, 0 };
    if (!src || len == 0 || len > (uint64_t)(64 * 1024 * 1024)) return view;
    if (g_hot_read_cap < (size_t)len) {
        uint8_t *nb = (uint8_t *)realloc(g_hot_read_buf, (size_t)len);
        if (!nb) return view;
        g_hot_read_buf = nb;
        g_hot_read_cap = (size_t)len;
    }
    memcpy(g_hot_read_buf, src, (size_t)len);
    view.data = g_hot_read_buf;
    view.len = (int64_t)len;
    return view;
}

/* lx_hot_save_state 的模块侧分配：malloc 一块并写回 buf/len 输出槽。 */
int32_t lxui_hot_save_alloc(void *buf_slot, void *len_slot,
                            const uint8_t *data, int64_t data_len) {
    if (!buf_slot || !len_slot) return 1;
    uint8_t *mem = NULL;
    if (data_len > 0) {
        mem = (uint8_t *)malloc((size_t)data_len);
        if (!mem) return 2;
        memcpy(mem, data, (size_t)data_len);
    }
    *(uint8_t **)buf_slot = mem;
    *(size_t *)len_slot = (size_t)(data_len > 0 ? data_len : 0);
    return 0;
}

void lxui_hot_save_free(void *buf, int64_t len) {
    (void)len;
    free(buf);
}

int32_t lxui_hot_blit_rgba(void *dst, uint64_t dst_bytes,
                           const uint8_t *src, int64_t src_len) {
    if (!dst || !src || src_len < 0) return 1;
    if ((uint64_t)src_len > dst_bytes) return 2;
    memcpy(dst, src, (size_t)src_len);
    return 0;
}

/* 拷贝 lx str 到宿主缓冲区（NUL 结尾），返回写入字符数；cap 为 0 返回 0。 */
int32_t lxui_hot_copy_str(void *dst, uint64_t cap, const char *src, int64_t src_len) {
    if (!dst || cap == 0) return 0;
    size_t max_copy = (size_t)(cap - 1);
    size_t n = src && src_len > 0 ? (size_t)src_len : 0;
    if (n > max_copy) n = max_copy;
    if (n > 0) memcpy(dst, src, n);
    ((char *)dst)[n] = '\0';
    return (int32_t)n;
}


/* 从连续 RGBA 源位图中按窗口矩形裁出一张独立位图（窗口呈现/热 ABI 需要紧密 stride）。 */
void lxui_crop_rgba(uint8_t *dst, int64_t dst_len,
                    int32_t dw, int32_t dh,
                    const uint8_t *src, int64_t src_len,
                    int32_t src_stride,
                    int32_t sx, int32_t sy) {
    if (!dst || !src || dw <= 0 || dh <= 0 || sx < 0 || sy < 0 || src_stride <= 0) return;
    if ((int64_t)dw * (int64_t)dh * 4 > dst_len) return;
    if ((int64_t)src_stride < (int64_t)dw * 4) return;
    int64_t row_bytes = (int64_t)(sx + dw) * 4;
    if ((int64_t)sx * 4 + (int64_t)dw * 4 > (int64_t)src_stride) return;
    int64_t last_row = (int64_t)sy + (int64_t)dh - 1;
    if (last_row < 0 || last_row * (int64_t)src_stride + row_bytes > src_len) return;
    for (int32_t y = 0; y < dh; y++) {
        const uint8_t *srow = src + (size_t)(sy + y) * (size_t)src_stride + (size_t)sx * 4u;
        uint8_t *drow = dst + (size_t)y * (size_t)dw * 4u;
        memcpy(drow, srow, (size_t)dw * 4u);
    }
}

void lxui_copy_bytes(uint8_t *dst, int64_t dst_len, const uint8_t *src, int64_t src_len) {
    if (!dst || !src || dst_len <= 0 || src_len <= 0) return;
    int64_t n = dst_len < src_len ? dst_len : src_len;
    memcpy(dst, src, (size_t)n);
}
