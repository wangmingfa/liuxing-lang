/*
 * lxpf platform FFI shim —— L0 系统绑定骨架（设计稿 §6 / L0 薄层）。
 *
 * 四类原语：拿 surface（窗口）、收事件、送帧（呈现）、解码字形/度量（字体引擎）。
 * 外加：剪贴板、文件对话框、无障碍树注册。
 *
 * 本文件是骨架：函数签名 + TODO 注释，不实调平台 API。
 * 后续按平台逐类填实现：
 *   - macOS：Cocoa（NSWindow/NSView）+ CoreText + CoreGraphics
 *   - Linux：GTK/X11 + Cairo + Pango/HarfBuzz
 *   - Windows：Win32 + DirectWrite + GDI
 *
 * 所有权约定：C 侧分配的句柄用 Ptr<()> 传给 lx，lx 侧不释放（平台资源生命周期由平台管理）。
 * 返回值视图（如字符串）按 FFI 阶段 10 口径：C 返回 {data, len}，编译器立即深拷贝。
 */

#include <stdint.h>
#include <stddef.h>

/* ---- 窗口句柄（不透明）---- */
typedef struct PlatformWindow PlatformWindow;
struct PlatformWindow { int unused; };

/* ---- 字体句柄（不透明）---- */
typedef struct PlatformFont PlatformFont;
struct PlatformFont { int unused; };

/* ---- 字形信息（纯标量 struct，对齐 FFI 阶段 12）---- */
typedef struct PlatformGlyphInfo {
    uint32_t codepoint;   /* 字形 ID（字体私有） */
    int32_t  x_advance;   /* 26.6 定点 advance */
    int32_t  y_advance;
    int32_t  x_offset;
    int32_t  y_offset;
    uint32_t cluster;     /* 字节下标 */
} PlatformGlyphInfo;

/* ---- 事件类型码 ---- */
#define PLATFORM_EVENT_NONE      0
#define PLATFORM_EVENT_QUIT     1
#define PLATFORM_EVENT_KEY     2
#define PLATFORM_EVENT_MOUSE   3
#define PLATFORM_EVENT_FOCUS   4

/* ========== 窗口（拿 surface）========== */

/* 创建窗口：返回不透明句柄，失败返回 NULL。
 * TODO(macos): NSApplication + NSWindow + NSView
 * TODO(linux): gtk_window_new + gtk_widget_show
 * TODO(windows): CreateWindowEx + ShowWindow
 */
void* lxpf_window_create(const char* title, int32_t width, int32_t height) {
    (void)title; (void)width; (void)height;
    /* TODO: 平台实现 */
    return NULL;
}

/* 销毁窗口。
 * TODO(macos): [window release]
 * TODO(linux): gtk_widget_destroy
 * TODO(windows): DestroyWindow
 */
int32_t lxpf_window_destroy(void* window) {
    (void)window;
    /* TODO: 平台实现 */
    return -1;  /* 未实现 */
}

/* 查询窗口尺寸（width, height）。
 * TODO(macos): [window frame]
 * TODO(linux): gtk_widget_get_allocated_width
 * TODO(windows): GetClientRect
 */
int32_t lxpf_window_width(void* window) {
    (void)window;
    return 0;  /* TODO */
}

int32_t lxpf_window_height(void* window) {
    (void)window;
    return 0;  /* TODO */
}

/* ========== 事件（收事件）========== */

/* 轮询下一事件：返回事件类型码（PLATFORM_EVENT_*），无事件返回 NONE。
 * TODO(macos): NSEvent nextEventMatchingMask
 * TODO(linux): g_main_context_iteration
 * TODO(windows): PeekMessage + TranslateMessage
 */
int32_t lxpf_poll_event(void* window) {
    (void)window;
    return PLATFORM_EVENT_NONE;  /* TODO */
}

/* 键盘事件：返回键码（0=无键事件）。
 * TODO(macos): [event keyCode]
 * TODO(linux): gdk_event_key
 * TODO(windows): wParam
 */
int32_t lxpf_event_key(void* window) {
    (void)window;
    return 0;  /* TODO */
}

/* 鼠标事件：返回 X 坐标（0=无鼠标事件）。
 * TODO(macos): [event locationInWindow]
 * TODO(linux): gdk_event_button
 * TODO(windows): lParam
 */
int32_t lxpf_event_mouse_x(void* window) {
    (void)window;
    return 0;  /* TODO */
}

int32_t lxpf_event_mouse_y(void* window) {
    (void)window;
    return 0;  /* TODO */
}

/* ========== 呈现（送帧）========== */

/* 送一帧 RGBA8 像素到窗口。stride = width * 4。返回 0 成功。
 * TODO(macos): NSBitmapImageRep + CALayer contents
 * TODO(linux): cairo_image_surface_create_for_data
 * TODO(windows): StretchDIBits
 */
int32_t lxpf_present_frame(void* window, const uint8_t* data,
                          int32_t width, int32_t height, int32_t stride) {
    (void)window; (void)data; (void)width; (void)height; (void)stride;
    return -1;  /* TODO */
}

/* 清除窗口到纯色（r/g/b 各 0-255）。返回 0 成功。
 * TODO(macos): NSColor + fillRect
 * TODO(linux): cairo_set_source_rgb + cairo_paint
 * TODO(windows): FillRect + HBRUSH
 */
int32_t lxpf_clear_frame(void* window, int32_t r, int32_t g, int32_t b) {
    (void)window; (void)r; (void)g; (void)b;
    return -1;  /* TODO */
}

/* ========== 字体引擎（解码字形/度量）========== */

/* 加载字体文件：返回不透明句柄，失败返回 NULL。
 * TODO(macos): CTFontManagerCreateFontDescriptorsFromURL + CTFontCreateWithFontDescriptor
 * TODO(linux): FT_New_Face (FreeType)
 * TODO(windows): DWriteCreateFactory + CreateFontFileReference
 */
void* lxpf_font_load(const char* path, int64_t len) {
    (void)path; (void)len;
    return NULL;  /* TODO */
}

/* 销毁字体句柄。
 * TODO(macos): CFRelease
 * TODO(linux): FT_Done_Face
 * TODO(windows): Release
 */
int32_t lxpf_font_destroy(void* font) {
    (void)font;
    return -1;  /* TODO */
}

/* 测量文本：返回 (width, height)（26.6 定点像素）。
 * TODO(macos): CTFontGetAdvances + CTLineGetBounds
 * TODO(linux): FT_Load_Glyph + FT_Get_Advance
 * TODO(windows): MeasureCharacterRanges
 */
int32_t lxpf_font_text_width(void* font, const char* text, int64_t len) {
    (void)font; (void)text; (void)len;
    return 0;  /* TODO */
}

int32_t lxpf_font_text_height(void* font, const char* text, int64_t len) {
    (void)font; (void)text; (void)len;
    return 0;  /* TODO */
}

/* 取字形信息：返回 PlatformGlyphInfo 视图（C 侧静态缓冲，调用后立即深拷贝）。
 * TODO(macos): CTFontGetGlyphsForCharacters + CTFontGetGlyphAdvances
 * TODO(linux): FT_Load_Glyph + FT_Get_Glyph
 * TODO(windows): GetGlyphIndices + GetGlyphOutline
 */
int64_t lxpf_font_glyph_count(void* font, const char* text, int64_t len) {
    (void)font; (void)text; (void)len;
    return 0;  /* TODO */
}

/* 取第 index 个字形信息（codepoint=字形 ID, x_advance 等）。
 * 调用前先 lxpf_font_glyph_count 获取数量。
 */
void lxpf_font_glyph_info(void* font, int64_t index,
                          PlatformGlyphInfo* out) {
    (void)font; (void)index;
    if (out) {
        out->codepoint = 0;
        out->x_advance = 0;
        out->y_advance = 0;
        out->x_offset = 0;
        out->y_offset = 0;
        out->cluster = 0;
    }
    /* TODO */
}

/* ========== 剪贴板 ========== */

/* 读剪贴板：返回 NUL 终止字符串（C 侧 malloc，调用方 free）。
 * TODO(macos): NSPasteboard stringForType
 * TODO(linux): gtk_clipboard_get_text
 * TODO(windows): GetClipboardData CF_TEXT
 */
const char* lxpf_clipboard_read(void) {
    return NULL;  /* TODO */
}

/* 写剪贴板：返回 0 成功。
 * TODO(macos): NSPasteboard setString
 * TODO(linux): gtk_clipboard_set_text
 * TODO(windows): SetClipboardData
 */
int32_t lxpf_clipboard_write(const char* text) {
    (void)text;
    return -1;  /* TODO */
}

/* ========== 文件对话框 ========== */

/* 打开文件对话框：返回选中文件路径（NUL 终止，C 侧 malloc，调用方 free）。
 * 取消返回 NULL。
 * TODO(macos): NSOpenPanel runModal
 * TODO(linux): GtkFileChooserNative
 * TODO(windows): GetOpenFileName
 */
const char* lxpf_file_dialog_open(void) {
    return NULL;  /* TODO */
}

/* 保存文件对话框。
 * TODO(macos): NSSavePanel runModal
 * TODO(linux): GtkFileChooserNative
 * TODO(windows): GetSaveFileName
 */
const char* lxpf_file_dialog_save(void) {
    return NULL;  /* TODO */
}

/* ========== 无障碍 ========== */

/* 注册无障碍树：nodes 指向 PlatformA11yNode 数组，count 为节点数。
 * TODO(macos): NSAccessibility protocol
 * TODO(linux): AT-SPI
 * TODO(windows): UIA
 */
typedef struct PlatformA11yNode {
    uint32_t role;
    uint32_t states;
} PlatformA11yNode;

int32_t lxpf_a11y_register(const PlatformA11yNode* nodes, int64_t count) {
    (void)nodes; (void)count;
    return -1;  /* TODO */
}

/* 设置焦点节点索引。返回 0 成功。
 * TODO(macos): NSAccessibility setFocusedUIElement
 * TODO(linux): AT-SPI
 * TODO(windows): UIA set_focus
 */
int32_t lxpf_a11y_focus(int32_t index) {
    (void)index;
    return -1;  /* TODO */
}
