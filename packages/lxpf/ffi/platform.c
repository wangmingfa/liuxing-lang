/*
 * lxpf platform FFI shim —— L0 系统绑定（设计稿 §6 / L0 薄层）。
 *
 * macOS 实现：Objective-C runtime（objc_msgSend）+ CoreGraphics + CoreText。
 * 窗口用 NSWindow（titled），呈现用 CGImage + CALayer contents，
 * 字体用 CTFont，事件中 nextEventMatchingMask 轮询。
 *
 * 踩坑：x86_64 上 objc_msgSend 调用会覆盖寄存器里的参数——
 * 必须在函数开头把参数存到局部变量。
 */

#include <stdint.h>
#include <stddef.h>
#include <string.h>
#include <stdlib.h>

#ifdef __APPLE__
#include <objc/objc.h>
#include <objc/message.h>
#include <CoreGraphics/CoreGraphics.h>
#include <CoreText/CoreText.h>

#define NSTitledWindowMask         1
#define NSBackingStoreBuffered   2
#define NSAnyEventMask           (~0UL)
#define NSKeyDown                10
#define NSLeftMouseDown          1
#define NSRightMouseDown         2
#define NSOtherMouseDown         3
#define NSWindowBecomingKey     16
#define NSApplicationDefined    14

typedef CGPoint NSPoint;
typedef long NSInteger;
typedef unsigned long NSUInteger;

static void* g_last_event = NULL;
static int32_t g_window_w = 0;
static int32_t g_window_h = 0;

#endif /* __APPLE__ */

typedef struct PlatformWindow PlatformWindow;
struct PlatformWindow { int unused; };
typedef struct PlatformFont PlatformFont;
struct PlatformFont { int unused; };

typedef struct PlatformGlyphInfo {
    uint32_t codepoint;
    int32_t  x_advance;
    int32_t  y_advance;
    int32_t  x_offset;
    int32_t  y_offset;
    uint32_t cluster;
} PlatformGlyphInfo;

#define PLATFORM_EVENT_NONE      0
#define PLATFORM_EVENT_QUIT     1
#define PLATFORM_EVENT_KEY     2
#define PLATFORM_EVENT_MOUSE   3
#define PLATFORM_EVENT_FOCUS   4

/* ========== 窗口 ========== */

void* lxpf_window_create(const char* title, int64_t title_len, int32_t width, int32_t height) {
#ifdef __APPLE__
    int32_t w = width;
    int32_t h = height;
    Class appClass = objc_getClass("NSApplication");
    SEL sel_sharedApp = sel_registerName("sharedApplication");
    id app = ((id(*)(Class, SEL))objc_msgSend)(appClass, sel_sharedApp);

    Class winClass = objc_getClass("NSWindow");
    SEL sel_alloc = sel_registerName("alloc");
    id window = ((id(*)(Class, SEL))objc_msgSend)(winClass, sel_alloc);

    CGRect rect;
    rect.origin.x = 0;
    rect.origin.y = 0;
    rect.size.width = (double)w;
    rect.size.height = (double)h;
    SEL sel_init = sel_registerName("initWithContentRect:styleMask:backing:defer:");
    id windowInit = ((id(*)(id, SEL, CGRect, NSUInteger, NSUInteger, BOOL))objc_msgSend)(
        window, sel_init, rect, NSTitledWindowMask, NSBackingStoreBuffered, 0);

    if (title) {
        Class strClass = objc_getClass("NSString");
        SEL sel_strUTF8 = sel_registerName("stringWithUTF8String:");
        id titleStr = ((id(*)(Class, SEL, const char*))objc_msgSend)(strClass, sel_strUTF8, title);
        SEL sel_setTitle = sel_registerName("setTitle:");
        ((void(*)(id, SEL, id))objc_msgSend)(windowInit, sel_setTitle, titleStr);
    }

    SEL sel_makeKey = sel_registerName("makeKeyAndOrderFront:");
    ((void(*)(id, SEL, id))objc_msgSend)(windowInit, sel_makeKey, app);

    g_window_w = w;
    g_window_h = h;
    return windowInit;
#else
    (void)title; (void)width; (void)height;
    return NULL;
#endif
}

int32_t lxpf_window_destroy(void* window) {
#ifdef __APPLE__
    if (window) {
        SEL sel_release = sel_registerName("release");
        ((void(*)(id, SEL))objc_msgSend)((id)window, sel_release);
    }
    return 0;
#else
    (void)window;
    return -1;
#endif
}

int32_t lxpf_window_width(void* window) {
#ifdef __APPLE__
    (void)window;
    return g_window_w;
#else
    (void)window;
    return 0;
#endif
}

int32_t lxpf_window_height(void* window) {
#ifdef __APPLE__
    (void)window;
    return g_window_h;
#else
    (void)window;
    return 0;
#endif
}

/* ========== 事件 ========== */

int32_t lxpf_poll_event(void* window) {
#ifdef __APPLE__
    (void)window;
    Class appClass = objc_getClass("NSApplication");
    SEL sel_sharedApp = sel_registerName("sharedApplication");
    id app = ((id(*)(Class, SEL))objc_msgSend)(appClass, sel_sharedApp);

    SEL sel_nextEvent = sel_registerName("nextEventMatchingMask:untilDate:inMode:dequeue:");
    NSUInteger mask = NSAnyEventMask;
    Class dateClass = objc_getClass("NSDate");
    SEL sel_distantPast = sel_registerName("distantPast");
    id untilDate = ((id(*)(Class, SEL))objc_msgSend)(dateClass, sel_distantPast);
    Class strClass = objc_getClass("NSString");
    SEL sel_strUTF8 = sel_registerName("stringWithUTF8String:");
    id mode = ((id(*)(Class, SEL, const char*))objc_msgSend)(strClass, sel_strUTF8, "kCFRunLoopDefaultMode");

    id event = ((id(*)(id, SEL, NSUInteger, id, id, BOOL))objc_msgSend)(
        app, sel_nextEvent, mask, untilDate, mode, 1);
    if (!event) return PLATFORM_EVENT_NONE;

    if (g_last_event) {
        SEL sel_release = sel_registerName("release");
        ((void(*)(id, SEL))objc_msgSend)(g_last_event, sel_release);
    }
    g_last_event = event;

    unsigned long type = ((unsigned long(*)(id, SEL))objc_msgSend)(event, sel_registerName("type"));
    if (type == NSKeyDown) return PLATFORM_EVENT_KEY;
    if (type == NSLeftMouseDown || type == NSRightMouseDown || type == NSOtherMouseDown)
        return PLATFORM_EVENT_MOUSE;
    if (type == NSWindowBecomingKey) return PLATFORM_EVENT_FOCUS;
    if (type == NSApplicationDefined) return PLATFORM_EVENT_QUIT;
    return PLATFORM_EVENT_NONE;
#else
    (void)window;
    return PLATFORM_EVENT_NONE;
#endif
}

int32_t lxpf_event_key(void* window) {
#ifdef __APPLE__
    (void)window;
    if (!g_last_event) return 0;
    unsigned long type = ((unsigned long(*)(id, SEL))objc_msgSend)(g_last_event, sel_registerName("type"));
    if (type != NSKeyDown) return 0;
    return (int32_t)((unsigned long(*)(id, SEL))objc_msgSend)(g_last_event, sel_registerName("keyCode"));
#else
    (void)window;
    return 0;
#endif
}

int32_t lxpf_event_mouse_x(void* window) {
#ifdef __APPLE__
    (void)window;
    if (!g_last_event) return 0;
    unsigned long type = ((unsigned long(*)(id, SEL))objc_msgSend)(g_last_event, sel_registerName("type"));
    if (type != NSLeftMouseDown && type != NSRightMouseDown && type != NSOtherMouseDown)
        return 0;
    SEL sel_loc = sel_registerName("locationInWindow");
    NSPoint pt = ((NSPoint(*)(id, SEL))objc_msgSend)(g_last_event, sel_loc);
    return (int32_t)pt.x;
#else
    (void)window;
    return 0;
#endif
}

int32_t lxpf_event_mouse_y(void* window) {
#ifdef __APPLE__
    (void)window;
    if (!g_last_event) return 0;
    unsigned long type = ((unsigned long(*)(id, SEL))objc_msgSend)(g_last_event, sel_registerName("type"));
    if (type != NSLeftMouseDown && type != NSRightMouseDown && type != NSOtherMouseDown)
        return 0;
    SEL sel_loc = sel_registerName("locationInWindow");
    NSPoint pt = ((NSPoint(*)(id, SEL))objc_msgSend)(g_last_event, sel_loc);
    return (int32_t)pt.y;
#else
    (void)window;
    return 0;
#endif
}

/* ========== 呈现 ========== */

int32_t lxpf_present_frame(void* window, const uint8_t* data,
                          int32_t width, int32_t height, int32_t stride) {
#ifdef __APPLE__
    if (!window || !data || width <= 0 || height <= 0) return -1;
    int32_t w = width, h = height, s = stride;
    CGColorSpaceRef colorSpace = CGColorSpaceCreateDeviceRGB();
    CGContextRef ctx = CGBitmapContextCreate(
        (void*)data, w, h, 8, s, colorSpace,
        kCGImageAlphaPremultipliedLast | kCGBitmapByteOrder32Big);
    if (!ctx) { CGColorSpaceRelease(colorSpace); return -1; }
    CGImageRef image = CGBitmapContextCreateImage(ctx);
    CGContextRelease(ctx);
    if (!image) { CGColorSpaceRelease(colorSpace); return -1; }

    SEL sel_contentView = sel_registerName("contentView");
    id contentView = ((id(*)(id, SEL))objc_msgSend)((id)window, sel_contentView);
    SEL sel_setWantsLayer = sel_registerName("setWantsLayer:");
    ((void(*)(id, SEL, BOOL))objc_msgSend)(contentView, sel_setWantsLayer, 1);
    SEL sel_layer = sel_registerName("layer");
    id layer = ((id(*)(id, SEL))objc_msgSend)(contentView, sel_layer);
    if (layer) {
        SEL sel_setContents = sel_registerName("setContents:");
        ((void(*)(id, SEL, CGImageRef))objc_msgSend)(layer, sel_setContents, image);
    }
    SEL sel_setNeedsDisplay = sel_registerName("setNeedsDisplay:");
    ((void(*)(id, SEL, BOOL))objc_msgSend)(contentView, sel_setNeedsDisplay, 1);
    CGImageRelease(image);
    CGColorSpaceRelease(colorSpace);
    return 0;
#else
    (void)window; (void)data; (void)width; (void)height; (void)stride;
    return -1;
#endif
}

int32_t lxpf_clear_frame(void* window, int32_t r, int32_t g, int32_t b) {
#ifdef __APPLE__
    if (!window) return -1;
    int32_t cr = r, cg = g, cb = b;
    SEL sel_contentView = sel_registerName("contentView");
    id contentView = ((id(*)(id, SEL))objc_msgSend)((id)window, sel_contentView);
    Class colorClass = objc_getClass("NSColor");
    SEL sel_colorWithSRGB = sel_registerName("colorWithSRGBRed:green:blue:alpha:");
    id color = ((id(*)(Class, SEL, double, double, double, double))objc_msgSend)(
        colorClass, sel_colorWithSRGB,
        (double)cr / 255.0, (double)cg / 255.0, (double)cb / 255.0, 1.0);
    SEL sel_setBg = sel_registerName("setBackgroundColor:");
    ((void(*)(id, SEL, id))objc_msgSend)(contentView, sel_setBg, color);
    SEL sel_setNeedsDisplay = sel_registerName("setNeedsDisplay:");
    ((void(*)(id, SEL, BOOL))objc_msgSend)(contentView, sel_setNeedsDisplay, 1);
    return 0;
#else
    (void)window; (void)r; (void)g; (void)b;
    return -1;
#endif
}

/* ========== 字体 ========== */

void* lxpf_font_load(const char* path, int64_t path_len) {
#ifdef __APPLE__
    (void)path_len;
    if (!path) return NULL;
    CFStringRef pathStr = CFStringCreateWithCString(NULL, path, kCFStringEncodingUTF8);
    if (!pathStr) return NULL;
    CFURLRef url = CFURLCreateWithFileSystemPath(NULL, pathStr, kCFURLPOSIXPathStyle, 0);
    CFRelease(pathStr);
    if (!url) return NULL;
    CFArrayRef descs = CTFontManagerCreateFontDescriptorsFromURL(url);
    CFRelease(url);
    if (!descs || CFArrayGetCount(descs) == 0) return NULL;
    CTFontDescriptorRef desc = (CTFontDescriptorRef)CFArrayGetValueAtIndex(descs, 0);
    CTFontRef font = CTFontCreateWithFontDescriptor(desc, 12.0, NULL);
    return (void*)font;
#else
    (void)path; (void)path_len;
    return NULL;
#endif
}

int32_t lxpf_font_destroy(void* font) {
#ifdef __APPLE__
    if (font) CFRelease((CTFontRef)font);
    return 0;
#else
    (void)font;
    return -1;
#endif
}

int32_t lxpf_font_text_width(void* font, const char* text, int64_t len) {
#ifdef __APPLE__
    (void)len;
    if (!font || !text) return 0;
    CFStringRef str = CFStringCreateWithCString(NULL, text, kCFStringEncodingUTF8);
    if (!str) return 0;
    CTLineRef line = CTLineCreateWithAttributedString(
        CFAttributedStringCreate(NULL, str, NULL));
    CFRelease(str);
    if (!line) return 0;
    CGFloat ascent, descent, leading;
    CGFloat width = CTLineGetTypographicBounds(line, &ascent, &descent, &leading);
    CFRelease(line);
    return (int32_t)(width * 64);
#else
    (void)font; (void)text; (void)len;
    return 0;
#endif
}

int32_t lxpf_font_text_height(void* font, const char* text, int64_t len) {
#ifdef __APPLE__
    (void)len;
    if (!font || !text) return 0;
    CFStringRef str = CFStringCreateWithCString(NULL, text, kCFStringEncodingUTF8);
    if (!str) return 0;
    CTLineRef line = CTLineCreateWithAttributedString(
        CFAttributedStringCreate(NULL, str, NULL));
    CFRelease(str);
    if (!line) return 0;
    CGFloat ascent, descent, leading;
    CTLineGetTypographicBounds(line, &ascent, &descent, &leading);
    CFRelease(line);
    return (int32_t)((ascent + descent) * 64);
#else
    (void)font; (void)text; (void)len;
    return 0;
#endif
}

int64_t lxpf_font_glyph_count(void* font, const char* text, int64_t len) {
#ifdef __APPLE__
    (void)font; (void)len;
    if (!text) return 0;
    int64_t count = 0;
    for (int64_t i = 0; text[i]; i++) {
        if ((text[i] & 0xC0) != 0x80) count++;
    }
    return count;
#else
    (void)font; (void)text; (void)len;
    return 0;
#endif
}

void lxpf_font_glyph_info(void* font, int64_t index,
                          PlatformGlyphInfo* out) {
    if (!out) return;
    out->codepoint = 0;
    out->x_advance = 0;
    out->y_advance = 0;
    out->x_offset = 0;
    out->y_offset = 0;
    out->cluster = 0;
}

/* ========== 剪贴板 ========== */

const char* lxpf_clipboard_read(void) {
#ifdef __APPLE__
    Class pbClass = objc_getClass("NSPasteboard");
    SEL sel_general = sel_registerName("generalPasteboard");
    id pasteboard = ((id(*)(Class, SEL))objc_msgSend)(pbClass, sel_general);
    Class strClass = objc_getClass("NSString");
    SEL sel_strUTF8 = sel_registerName("stringWithUTF8String:");
    id typeStr = ((id(*)(Class, SEL, const char*))objc_msgSend)(strClass, sel_strUTF8, "NSStringPboardType");
    SEL sel_stringForType = sel_registerName("stringForType:");
    id str = ((id(*)(id, SEL, id))objc_msgSend)(pasteboard, sel_stringForType, typeStr);
    if (!str) return NULL;
    SEL sel_utf8 = sel_registerName("UTF8String");
    const char* result = ((const char*(*)(id, SEL))objc_msgSend)(str, sel_utf8);
    if (result) {
        size_t len = strlen(result) + 1;
        char* copy = (char*)malloc(len);
        memcpy(copy, result, len);
        return copy;
    }
    return NULL;
#else
    return NULL;
#endif
}

int32_t lxpf_clipboard_write(const char* text, int64_t text_len) {
#ifdef __APPLE__
    if (!text) return -1;
    Class pbClass = objc_getClass("NSPasteboard");
    SEL sel_general = sel_registerName("generalPasteboard");
    id pasteboard = ((id(*)(Class, SEL))objc_msgSend)(pbClass, sel_general);
    SEL sel_clear = sel_registerName("clearContents");
    ((id(*)(id, SEL))objc_msgSend)(pasteboard, sel_clear);
    Class strClass = objc_getClass("NSString");
    SEL sel_strUTF8 = sel_registerName("stringWithUTF8String:");
    id str = ((id(*)(Class, SEL, const char*))objc_msgSend)(strClass, sel_strUTF8, text);
    id typeStr = ((id(*)(Class, SEL, const char*))objc_msgSend)(strClass, sel_strUTF8, "NSStringPboardType");
    SEL sel_setForType = sel_registerName("setString:forType:");
    ((BOOL(*)(id, SEL, id, id))objc_msgSend)(
        pasteboard, sel_setForType, str, typeStr);
    return 0;
#else
    (void)text;
    return -1;
#endif
}

/* ========== 文件对话框 ========== */

const char* lxpf_file_dialog_open(void) {
#ifdef __APPLE__
    Class panelClass = objc_getClass("NSOpenPanel");
    SEL sel_openPanel = sel_registerName("openPanel");
    id panel = ((id(*)(Class, SEL))objc_msgSend)(panelClass, sel_openPanel);
    SEL sel_runModal = sel_registerName("runModal");
    NSInteger result = ((NSInteger(*)(id, SEL))objc_msgSend)(panel, sel_runModal);
    if (result != 1) return NULL;
    SEL sel_URL = sel_registerName("URL");
    id url = ((id(*)(id, SEL))objc_msgSend)(panel, sel_URL);
    if (!url) return NULL;
    SEL sel_fileRep = sel_registerName("fileSystemRepresentation");
    const char* path = ((const char*(*)(id, SEL))objc_msgSend)(url, sel_fileRep);
    if (!path) return NULL;
    size_t len = strlen(path) + 1;
    char* copy = (char*)malloc(len);
    memcpy(copy, path, len);
    return copy;
#else
    return NULL;
#endif
}

const char* lxpf_file_dialog_save(void) {
#ifdef __APPLE__
    Class panelClass = objc_getClass("NSSavePanel");
    SEL sel_savePanel = sel_registerName("savePanel");
    id panel = ((id(*)(Class, SEL))objc_msgSend)(panelClass, sel_savePanel);
    SEL sel_runModal = sel_registerName("runModal");
    NSInteger result = ((NSInteger(*)(id, SEL))objc_msgSend)(panel, sel_runModal);
    if (result != 1) return NULL;
    SEL sel_URL = sel_registerName("URL");
    id url = ((id(*)(id, SEL))objc_msgSend)(panel, sel_URL);
    if (!url) return NULL;
    SEL sel_fileRep = sel_registerName("fileSystemRepresentation");
    const char* path = ((const char*(*)(id, SEL))objc_msgSend)(url, sel_fileRep);
    if (!path) return NULL;
    size_t len = strlen(path) + 1;
    char* copy = (char*)malloc(len);
    memcpy(copy, path, len);
    return copy;
#else
    return NULL;
#endif
}

/* ========== 无障碍 ========== */

typedef struct PlatformA11yNode {
    uint32_t role;
    uint32_t states;
} PlatformA11yNode;

int32_t lxpf_a11y_register(const PlatformA11yNode* nodes, int64_t count) {
#ifdef __APPLE__
    (void)nodes; (void)count;
    return 0;
#else
    (void)nodes; (void)count;
    return -1;
#endif
}

int32_t lxpf_a11y_focus(int32_t index) {
#ifdef __APPLE__
    (void)index;
    return 0;
#else
    (void)index;
    return -1;
#endif
}
