/* HotApp ABI v1 —— lx-dev-host 与热模块（使用 lxui 统一运行时的应用）之间的 C 接口。
 * 只允许版本化纯数据与资源 ID；禁止跨边界传递 lx GC 指针、闭包或函数指针（除 cfg 回调）。 */
#ifndef LX_HOT_ABI_H
#define LX_HOT_ABI_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

#define LX_HOT_ABI_VERSION 1u

/* init/frame/restore 返回码 */
#define LX_HOT_OK 0
#define LX_HOT_ERR_GENERIC 1
#define LX_HOT_ERR_ABI 2
#define LX_HOT_ERR_SNAPSHOT 3

/* lx_hot_config：宿主在初始化时提供，模块只读。 */
typedef struct lx_hot_config {
    uint32_t abi_version;
    int32_t  width;
    int32_t  height;
    float    scale;
    void    *window;          /* 宿主原生窗口句柄（仅宿主/平台层解释） */
    void    *platform_ctx;    /* 宿主平台回调上下文 */
    void   (*request_redraw)(void *platform_ctx);
    void   (*log)(void *platform_ctx, const uint8_t *msg, size_t len);
} lx_hot_config;

typedef struct lx_hot_result {
    int32_t     code;
    uint32_t    reserved;
    const uint8_t *message;   /* 可为 NULL；模块私有内存，仅在下一次调用前有效 */
    size_t      message_len;
} lx_hot_result;

/* 事件类型 */
#define LX_HOT_EV_QUIT   1u
#define LX_HOT_EV_RESIZE 2u
#define LX_HOT_EV_POINTER 3u
#define LX_HOT_EV_KEY    4u
#define LX_HOT_EV_TEXT   5u
#define LX_HOT_EV_FOCUS  6u
#define LX_HOT_EV_MENU   7u
#define LX_HOT_EV_IME_PREEDIT 8u
#define LX_HOT_EV_IME_COMMIT 9u
#define LX_HOT_EV_MODIFIER 10u
/* LX_HOT_EV_FOCUS：flags bit0=是否聚焦；LX_HOT_EV_MENU：key 为菜单动作 i32；
 * LX_HOT_EV_IME_PREEDIT：text=预编辑、key=光标字节偏移；LX_HOT_EV_IME_COMMIT：text=提交文本；
 * LX_HOT_EV_MODIFIER：modifiers 为独立修饰键变化后的位图。 */

/* 指针事件动作（放在 flags 低 8 位）；flags 高 8 位可携带 lxpf 鼠标按键码（0=左/1=右/2=其他）。 */
#define LX_HOT_POINTER_MOVE   0u
#define LX_HOT_POINTER_DOWN   1u
#define LX_HOT_POINTER_UP     2u
#define LX_HOT_POINTER_WHEEL  3u

/* 标签与函数名 lx_hot_event 同处不同 C 命名空间：必须写 struct lx_hot_event。 */
struct lx_hot_event {
    uint32_t kind;
    uint32_t flags;
    float    x;
    float    y;
    uint32_t key;
    uint32_t modifiers;
    int32_t  width;
    int32_t  height;
    const uint8_t *text;
    size_t   text_len;
    float    delta;
    uint32_t reserved;
};

typedef struct lx_hot_frame_desc {
    int32_t  width;
    int32_t  height;
    float    scale;
    uint32_t clear;
    uint64_t time_ms;
} lx_hot_frame_desc;

typedef struct lx_hot_frame_info {
    int32_t  width;
    int32_t  height;
    float    scale;
    int32_t  dirty;
    uint64_t present_ms;
} lx_hot_frame_info;

uint32_t lx_hot_abi_version(void);

int32_t lx_hot_init(const lx_hot_config *cfg,
                    const uint8_t *state, size_t state_len,
                    lx_hot_result *out);

void lx_hot_event(const struct lx_hot_event *ev);

int32_t lx_hot_frame(const lx_hot_frame_desc *desc,
                     uint8_t *rgba, size_t bytes,
                     lx_hot_frame_info *out);

int32_t lx_hot_save_state(uint8_t **buf, size_t *len);

/* 释放 lx_hot_save_state 返回的模块私有缓冲区（必须在旧模块卸载前调用）。 */
void lx_hot_free_snapshot(uint8_t *buf, size_t len);

int32_t lx_hot_restore_state(const uint8_t *buf, size_t len);

void lx_hot_retire(int32_t resources_transferred);

#ifdef __cplusplus
}
#endif
#endif /* LX_HOT_ABI_H */
