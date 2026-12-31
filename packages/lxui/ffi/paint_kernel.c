#include <stdint.h>
#include <stddef.h>
#include <string.h>

static inline float pk_clamp01(float v) {
    if (v < 0.0f) return 0.0f;
    if (v > 1.0f) return 1.0f;
    return v;
}

static inline uint8_t pk_unit_to_u8(float v) {
    float t = pk_clamp01(v) * 255.0f + 0.5f;
    int n = (int)t;
    if (n < 0) return 0;
    if (n > 255) return 255;
    return (uint8_t)n;
}

/* 1:1 字形 alpha 蒙版混合：把 alpha 单通道蒙版按预乘 RGBA 源色 source-over 写入 dst。
   与 lxui bitmap.lx 的 blend_pixel/over 使用完全相同的浮点取整口径，保证像素一致。 */
void lxui_blend_glyph_1to1(uint8_t *dst, int64_t dst_len,
                           const uint8_t *alpha, int64_t alpha_len,
                           int32_t dst_w, int32_t dst_h,
                           int32_t clip_x0, int32_t clip_y0,
                           int32_t clip_x1, int32_t clip_y1,
                           int32_t dx, int32_t dy,
                           int32_t gw, int32_t gh,
                           float p0, float p1, float p2, float p3) {
    if (!dst || !alpha || dst_w <= 0 || dst_h <= 0 || gw <= 0 || gh <= 0) return;
    if (clip_x0 < 0) clip_x0 = 0;
    if (clip_y0 < 0) clip_y0 = 0;
    if (clip_x1 > dst_w) clip_x1 = dst_w;
    if (clip_y1 > dst_h) clip_y1 = dst_h;
    int32_t x0 = dx < clip_x0 ? clip_x0 : dx;
    int32_t y0 = dy < clip_y0 ? clip_y0 : dy;
    int32_t x1 = dx + gw > clip_x1 ? clip_x1 : dx + gw;
    int32_t y1 = dy + gh > clip_y1 ? clip_y1 : dy + gh;
    if (x0 >= x1 || y0 >= y1) return;
    if ((int64_t)dst_w * (int64_t)dst_h * 4 > dst_len) return;
    if ((int64_t)gw * (int64_t)gh > alpha_len) return;
    const float inv255 = 1.0f / 255.0f;
    for (int32_t y = y0; y < y1; y++) {
        const uint8_t *arow = alpha + (size_t)(y - dy) * (size_t)gw;
        uint8_t *drow = dst + ((size_t)y * (size_t)dst_w) * 4u;
        for (int32_t x = x0; x < x1; x++) {
            uint8_t cov_a = arow[x - dx];
            if (cov_a == 0) continue;
            float cov = (float)cov_a * inv255;
            float sr = p0 * cov;
            float sg = p1 * cov;
            float sb = p2 * cov;
            float sa = p3 * cov;
            float s_alpha = pk_clamp01(sa);
            float inv = 1.0f - s_alpha;
            size_t o = ((size_t)x) * 4u;
            float dr = (float)drow[o] * inv255;
            float dg = (float)drow[o + 1] * inv255;
            float db = (float)drow[o + 2] * inv255;
            float da = (float)drow[o + 3] * inv255;
            float r = pk_clamp01(sr) + dr * inv;
            float g = pk_clamp01(sg) + dg * inv;
            float b = pk_clamp01(sb) + db * inv;
            float a = s_alpha + da * inv;
            drow[o] = pk_unit_to_u8(r);
            drow[o + 1] = pk_unit_to_u8(g);
            drow[o + 2] = pk_unit_to_u8(b);
            drow[o + 3] = pk_unit_to_u8(a);
        }
    }
}

static inline uint8_t pk_u8_round_norm(float v) {
    int n = (int)(v * 255.0f + 0.5f);
    if (n < 0) return 0;
    if (n > 255) return 255;
    return (uint8_t)n;
}

/* 不透明纯色矩形快填（与 bitmap.lx::fill_solid_rect 字节结果一致）。 */
void lxui_fill_solid_rgba(uint8_t *dst, int64_t dst_len,
                          const uint8_t *rgba, int64_t rgba_len,
                          int32_t dst_w, int32_t dst_h,
                          int32_t clip_x0, int32_t clip_y0,
                          int32_t clip_x1, int32_t clip_y1,
                          int32_t x0, int32_t y0, int32_t x1, int32_t y1) {
    (void)rgba_len;
    if (!dst || !rgba || dst_w <= 0 || dst_h <= 0) return;
    if (x0 < clip_x0) x0 = clip_x0;
    if (y0 < clip_y0) y0 = clip_y0;
    if (x1 > clip_x1) x1 = clip_x1;
    if (y1 > clip_y1) y1 = clip_y1;
    if (x0 < 0) x0 = 0;
    if (y0 < 0) y0 = 0;
    if (x1 > dst_w) x1 = dst_w;
    if (y1 > dst_h) y1 = dst_h;
    if (x0 >= x1 || y0 >= y1) return;
    if ((int64_t)dst_w * (int64_t)dst_h * 4 > dst_len) return;
    uint32_t px = ((uint32_t)rgba[0]) | ((uint32_t)rgba[1] << 8) | ((uint32_t)rgba[2] << 16) | ((uint32_t)rgba[3] << 24);
    for (int32_t y = y0; y < y1; y++) {
        uint32_t *row = (uint32_t *)(dst + ((size_t)y * (size_t)dst_w) * 4u);
        for (int32_t x = x0; x < x1; x++) row[x] = px;
    }
}

/* 半透明纯色矩形 blending（与 bitmap.lx::fill_over_rect f32 运算与取整一致）。 */
void lxui_fill_over_rgba(uint8_t *dst, int64_t dst_len,
                         int32_t dst_w, int32_t dst_h,
                         int32_t clip_x0, int32_t clip_y0,
                         int32_t clip_x1, int32_t clip_y1,
                         int32_t x0, int32_t y0, int32_t x1, int32_t y1,
                         float sr, float sg, float sb, float sa) {
    if (!dst || dst_w <= 0 || dst_h <= 0) return;
    if (x0 < clip_x0) x0 = clip_x0;
    if (y0 < clip_y0) y0 = clip_y0;
    if (x1 > clip_x1) x1 = clip_x1;
    if (y1 > clip_y1) y1 = clip_y1;
    if (x0 < 0) x0 = 0;
    if (y0 < 0) y0 = 0;
    if (x1 > dst_w) x1 = dst_w;
    if (y1 > dst_h) y1 = dst_h;
    if (x0 >= x1 || y0 >= y1) return;
    if ((int64_t)dst_w * (int64_t)dst_h * 4 > dst_len) return;
    float inv = 1.0f - sa;
    const float inv255 = 1.0f / 255.0f;
    for (int32_t y = y0; y < y1; y++) {
        uint8_t *row = dst + ((size_t)y * (size_t)dst_w) * 4u;
        for (int32_t x = x0; x < x1; x++) {
            size_t o = ((size_t)x) * 4u;
            float dr = (float)row[o] * inv255;
            float dg = (float)row[o + 1] * inv255;
            float db = (float)row[o + 2] * inv255;
            float da = (float)row[o + 3] * inv255;
            row[o] = pk_u8_round_norm(sr + dr * inv);
            row[o + 1] = pk_u8_round_norm(sg + dg * inv);
            row[o + 2] = pk_u8_round_norm(sb + db * inv);
            row[o + 3] = pk_u8_round_norm(sa + da * inv);
        }
    }
}

/* 位图区域复制：把 src 全图按 1:1 拷贝到 dst 的 (dx, dy)，遵守 dst 裁剪与边界。 */
void lxui_bitmap_blit_rgba(uint8_t *dst, int64_t dst_len,
                           const uint8_t *src, int64_t src_len,
                           int32_t dst_w, int32_t dst_h,
                           int32_t clip_x0, int32_t clip_y0,
                           int32_t clip_x1, int32_t clip_y1,
                           int32_t src_w, int32_t src_h,
                           int32_t dx, int32_t dy) {
    if (!dst || !src || dst_w <= 0 || dst_h <= 0 || src_w <= 0 || src_h <= 0) return;
    if ((int64_t)dst_w * (int64_t)dst_h * 4 > dst_len) return;
    if ((int64_t)src_w * (int64_t)src_h * 4 > src_len) return;
    if (clip_x0 < 0) clip_x0 = 0;
    if (clip_y0 < 0) clip_y0 = 0;
    if (clip_x1 > dst_w) clip_x1 = dst_w;
    if (clip_y1 > dst_h) clip_y1 = dst_h;
    int32_t x0 = dx < clip_x0 ? clip_x0 : dx;
    int32_t y0 = dy < clip_y0 ? clip_y0 : dy;
    int32_t x1 = dx + src_w > clip_x1 ? clip_x1 : dx + src_w;
    int32_t y1 = dy + src_h > clip_y1 ? clip_y1 : dy + src_h;
    if (x0 >= x1 || y0 >= y1) return;
    size_t row_bytes = (size_t)(x1 - x0) * 4u;
    for (int32_t y = y0; y < y1; y++) {
        const uint8_t *srow = src + ((size_t)(y - dy) * (size_t)src_w + (size_t)(x0 - dx)) * 4u;
        uint8_t *drow = dst + ((size_t)y * (size_t)dst_w + (size_t)x0) * 4u;
        for (size_t k = 0; k < row_bytes; k++) drow[k] = srow[k];
    }
}

/* 位图内指定矩形垂直平移（不填充空出条带）：dy>0 内容下移，dy<0 内容上移。 */
void lxui_bitmap_scroll_rect(uint8_t *pixels, int64_t pixels_len,
                             int32_t w, int32_t h,
                             int32_t x0, int32_t y0, int32_t x1, int32_t y1,
                             int32_t dy) {
    if (!pixels || w <= 0 || h <= 0 || dy == 0) return;
    if ((int64_t)w * (int64_t)h * 4 > pixels_len) return;
    if (x0 < 0) x0 = 0;
    if (y0 < 0) y0 = 0;
    if (x1 > w) x1 = w;
    if (y1 > h) y1 = h;
    if (x0 >= x1 || y0 >= y1) return;
    size_t stride = (size_t)w * 4u;
    size_t row_bytes = (size_t)(x1 - x0) * 4u;
    if (dy > 0) {
        if (dy >= y1 - y0) return;
        if (x0 == 0 && x1 == w) {
            size_t bytes = (size_t)(y1 - y0 - dy) * stride;
            memmove(pixels + ((size_t)(y0 + dy) * (size_t)w) * 4u,
                    pixels + ((size_t)y0 * (size_t)w) * 4u, bytes);
            return;
        }
        for (int32_t y = y1 - 1; y >= y0 + dy; y--) {
            uint8_t *drow = pixels + ((size_t)y * (size_t)w + (size_t)x0) * 4u;
            const uint8_t *srow = pixels + ((size_t)(y - dy) * (size_t)w + (size_t)x0) * 4u;
            memmove(drow, srow, row_bytes);
        }
    } else {
        int32_t s = -dy;
        if (s >= y1 - y0) return;
        if (x0 == 0 && x1 == w) {
            size_t bytes = (size_t)(y1 - y0 - s) * stride;
            memmove(pixels + ((size_t)y0 * (size_t)w) * 4u,
                    pixels + ((size_t)(y0 + s) * (size_t)w) * 4u, bytes);
            return;
        }
        for (int32_t y = y0; y < y1 - s; y++) {
            uint8_t *drow = pixels + ((size_t)y * (size_t)w + (size_t)x0) * 4u;
            const uint8_t *srow = pixels + ((size_t)(y + s) * (size_t)w + (size_t)x0) * 4u;
            memmove(drow, srow, row_bytes);
        }
    }
}

/* 位图垂直平移（像素行移动，不填充空出条带）：dy>0 内容下移，dy<0 内容上移。 */
void lxui_bitmap_shift_vertical(uint8_t *pixels, int64_t pixels_len,
                                int32_t w, int32_t h, int32_t dy) {
    if (!pixels || w <= 0 || h <= 0 || dy == 0) return;
    if ((int64_t)w * (int64_t)h * 4 > pixels_len) return;
    if (dy > 0) {
        if (dy >= h) return;
        size_t bytes = (size_t)(h - dy) * (size_t)w * 4u;
        memmove(pixels + (size_t)dy * (size_t)w * 4u, pixels, bytes);
    } else {
        int32_t s = -dy;
        if (s >= h) return;
        size_t bytes = (size_t)(h - s) * (size_t)w * 4u;
        memmove(pixels, pixels + (size_t)s * (size_t)w * 4u, bytes);
    }
}
