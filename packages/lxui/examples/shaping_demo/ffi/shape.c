/*
 * lxui shaping 示例的 HarfBuzz C shim。
 *
 * 暴露一个符号 lxui_hb_shape 给 lx：
 *   lx_ffi_vec_view lxui_hb_shape(const char *text, int64_t text_len,
 *                                 const char *font_path, int64_t font_path_len,
 *                                 int32_t direction);
 * 其中 lx_ffi_vec_view = { const void *data; int64_t len; }，由编译器生成，
 * 元素类型是 lx 侧 GlyphInfo 的 6 个 32 位字段（布局见下）。
 *
 * 内存：结果存在 static 缓冲里；编译器在 extern 调用返回后立即把视图深拷贝进
 * 托管 Vec，故下一次调用覆盖缓冲是安全的。shim 按单线程调用设计（lxui 的
 * shaping 在 UI 线程做），不跨线程并发调用本函数。
 *
 * 字体：fopen(font_path) 读入内存，hb_blob_create(READONLY, free) 交给 HarfBuzz；
 * 找不到字体 / hb 分配失败时返回空视图（len=0），lx 侧据此降级。
 */

#include <harfbuzz/hb.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

/* 与 lx 侧 GlyphInfo 字段顺序/类型逐字对应：6 个 32 位，24 字节。 */
typedef struct {
    uint32_t codepoint;   /* glyph id */
    uint32_t cluster;     /* UTF-8 byte index */
    int32_t x_advance;
    int32_t y_advance;
    int32_t x_offset;
    int32_t y_offset;
} lxui_glyph;

typedef struct {
    const void *data;
    int64_t len;
} lxui_glyph_view;

/* 单帧缓冲上限：够一段 UI 文本；超出则截断（shaping 结果仍按 cluster 有序）。 */
#define LXUI_MAX_GLYPHS 4096
static lxui_glyph lxui_glyph_buf[LXUI_MAX_GLYPHS];

/* 把 lx 的 (ptr,len) 字符串契约拷成 NUL 结尾的 C 字符串。 */
static char *dup_nul(const char *s, int64_t len) {
    if (len < 0) len = 0;
    char *p = (char *)malloc((size_t)len + 1);
    if (!p) return NULL;
    if (len > 0) memcpy(p, s, (size_t)len);
    p[len] = '\0';
    return p;
}

/* 读整个字体文件到 malloc 缓冲；失败返回 NULL，*out_len = 0。 */
static unsigned char *read_font(const char *path, int64_t *out_len) {
    *out_len = 0;
    FILE *f = fopen(path, "rb");
    if (!f) return NULL;
    if (fseek(f, 0, SEEK_END) != 0) { fclose(f); return NULL; }
    long n = ftell(f);
    if (n <= 0) { fclose(f); return NULL; }
    if (fseek(f, 0, SEEK_SET) != 0) { fclose(f); return NULL; }
    unsigned char *buf = (unsigned char *)malloc((size_t)n);
    if (!buf) { fclose(f); return NULL; }
    size_t got = fread(buf, 1, (size_t)n, f);
    fclose(f);
    if (got != (size_t)n) { free(buf); return NULL; }
    *out_len = (int64_t)n;
    return buf;
}

lxui_glyph_view lxui_hb_shape(const char *text, int64_t text_len,
                              const char *font_path, int64_t font_path_len,
                              int32_t direction) {
    lxui_glyph_view empty = { NULL, 0 };
    if (text_len < 0) text_len = 0;

    char *path = dup_nul(font_path, font_path_len);
    if (!path) return empty;
    int64_t font_len = 0;
    unsigned char *font_data = read_font(path, &font_len);
    free(path);
    if (!font_data) return empty;

    hb_blob_t *blob = hb_blob_create((const char *)font_data, (unsigned int)font_len,
                                     HB_MEMORY_MODE_READONLY, font_data, free);
    hb_face_t *face = hb_face_create(blob, 0);
    hb_blob_destroy(blob);
    hb_font_t *font = hb_font_create(face);
    hb_face_destroy(face);

    hb_buffer_t *buf = hb_buffer_create();
    if (!hb_buffer_allocation_successful(buf)) {
        hb_buffer_destroy(buf);
        hb_font_destroy(font);
        return empty;
    }
    hb_buffer_add_utf8(buf, text, (int)text_len, 0, (int)text_len);
    hb_buffer_set_direction(buf, direction == 1 ? HB_DIRECTION_RTL : HB_DIRECTION_LTR);
    hb_buffer_set_script(buf, HB_SCRIPT_LATIN);
    hb_buffer_set_language(buf, hb_language_from_string("en", -1));
    hb_shape(font, buf, NULL, 0);

    unsigned int count = 0;
    hb_glyph_info_t *infos = hb_buffer_get_glyph_infos(buf, &count);
    hb_glyph_position_t *positions = hb_buffer_get_glyph_positions(buf, &count);
    if (count > LXUI_MAX_GLYPHS) count = LXUI_MAX_GLYPHS;
    for (unsigned int i = 0; i < count; i++) {
        lxui_glyph_buf[i].codepoint = (uint32_t)infos[i].codepoint;
        lxui_glyph_buf[i].cluster = (uint32_t)infos[i].cluster;
        lxui_glyph_buf[i].x_advance = (int32_t)positions[i].x_advance;
        lxui_glyph_buf[i].y_advance = (int32_t)positions[i].y_advance;
        lxui_glyph_buf[i].x_offset = (int32_t)positions[i].x_offset;
        lxui_glyph_buf[i].y_offset = (int32_t)positions[i].y_offset;
    }
    hb_buffer_destroy(buf);
    hb_font_destroy(font);

    lxui_glyph_view view = { lxui_glyph_buf, (int64_t)count };
    return view;
}
