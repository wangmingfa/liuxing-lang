#include "lx_hot_abi.h"
#include <stdlib.h>
#include <string.h>

static int counter = 0;

#ifndef FIXTURE_ABI_VERSION
#define FIXTURE_ABI_VERSION LX_HOT_ABI_VERSION
#endif

uint32_t lx_hot_abi_version(void) { return FIXTURE_ABI_VERSION; }

int32_t lx_hot_init(const lx_hot_config *cfg, const uint8_t *state, size_t state_len,
                    lx_hot_result *out) {
    (void)cfg;
    if (out) { out->code = 0; out->message = NULL; out->message_len = 0; }
    if (state_len == 0) { counter = 0; return LX_HOT_OK; }
    if (state_len != sizeof(int)) {
        if (out) {
            out->code = LX_HOT_ERR_SNAPSHOT;
            out->message = (const uint8_t *)"bad snapshot length";
            out->message_len = strlen("bad snapshot length");
        }
        return LX_HOT_ERR_SNAPSHOT;
    }
    memcpy(&counter, state, sizeof(int));
    return LX_HOT_OK;
}

void lx_hot_event(const struct lx_hot_event *ev) {
    if (!ev) return;
    if (ev->kind == LX_HOT_EV_POINTER && (ev->flags & 0xffu) == LX_HOT_POINTER_DOWN) counter += 1;
    if (ev->kind == LX_HOT_EV_KEY) counter += 10;
}

int32_t lx_hot_frame(const lx_hot_frame_desc *desc, uint8_t *rgba, size_t bytes,
                     lx_hot_frame_info *out) {
    if (!desc || !rgba || bytes < (size_t)desc->width * (size_t)desc->height * 4) return 1;
    for (int i = 0; i < desc->width * desc->height * 4; i += 4) {
        rgba[i] = (uint8_t)(counter & 0xff);
        rgba[i + 1] = 0;
        rgba[i + 2] = 0;
        rgba[i + 3] = 255;
    }
    if (out) {
        out->width = desc->width;
        out->height = desc->height;
        out->scale = desc->scale;
        out->dirty = 1;
        out->present_ms = desc->time_ms + 1;
    }
    return LX_HOT_OK;
}

int32_t lx_hot_save_state(uint8_t **buf, size_t *len) {
    if (!buf || !len) return 1;
    uint8_t *p = (uint8_t *)malloc(sizeof(int));
    if (!p) return 1;
    memcpy(p, &counter, sizeof(int));
    *buf = p;
    *len = sizeof(int);
    return LX_HOT_OK;
}

void lx_hot_free_snapshot(uint8_t *buf, size_t len) { (void)len; free(buf); }

int32_t lx_hot_restore_state(const uint8_t *buf, size_t len) {
    if (!buf || len != sizeof(int)) return LX_HOT_ERR_SNAPSHOT;
    memcpy(&counter, buf, sizeof(int));
    return LX_HOT_OK;
}

void lx_hot_retire(int32_t resources_transferred) {
    (void)resources_transferred;
}
