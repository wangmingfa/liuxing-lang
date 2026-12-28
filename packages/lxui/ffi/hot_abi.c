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
