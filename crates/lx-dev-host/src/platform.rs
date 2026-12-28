//! 宿主侧平台窗口/事件/送显最小封装（复用 `packages/lxpf/ffi/platform.c`）。
//! macOS 为真实实现；其他平台当前返回 `None`/空结果，后续按 lxpf 平台补齐。

use std::ffi::{c_char, c_void, CStr};

pub const EVENT_NONE: i32 = 0;
pub const EVENT_QUIT: i32 = 1;
pub const EVENT_KEY: i32 = 2;
pub const EVENT_MOUSE: i32 = 3;
pub const EVENT_FOCUS: i32 = 4;
pub const EVENT_SCROLL: i32 = 5;
pub const EVENT_MODIFIER: i32 = 6;
pub const EVENT_RESIZE: i32 = 7;
pub const EVENT_IME: i32 = 8;
pub const EVENT_MENU: i32 = 9;

pub const MOUSE_DOWN: i32 = 1;
pub const MOUSE_UP: i32 = 2;
pub const MOUSE_DRAG: i32 = 3;
pub const MOUSE_MOVE: i32 = 4;

pub const MENU_ACTION_QUIT: i32 = -5;

#[cfg(target_os = "macos")]
extern "C" {
    fn lxpf_window_create(
        title: *const c_char,
        title_len: i64,
        width: i32,
        height: i32,
        x: i32,
        y: i32,
        has_position: i32,
    ) -> *mut c_void;
    fn lxpf_window_destroy(window: *mut c_void) -> i32;
    fn lxpf_window_begin_drag(window: *mut c_void) -> i32;
    fn lxpf_ime_cancel(window: *mut c_void) -> i32;
    fn lxpf_window_width(window: *mut c_void) -> i32;
    fn lxpf_window_height(window: *mut c_void) -> i32;
    fn lxpf_window_scale(window: *mut c_void) -> f32;
    fn lxpf_window_is_active(window: *mut c_void) -> i32;
    fn lxpf_wait_event(window: *mut c_void, timeout_ms: i32) -> i32;
    fn lxpf_event_key(window: *mut c_void) -> i32;
    fn lxpf_event_text(window: *mut c_void) -> *const c_char;
    fn lxpf_event_modifiers(window: *mut c_void) -> i32;
    fn lxpf_event_mouse_kind(window: *mut c_void) -> i32;
    fn lxpf_event_mouse_button(window: *mut c_void) -> i32;
    fn lxpf_event_mouse_x(window: *mut c_void) -> i32;
    fn lxpf_event_mouse_y(window: *mut c_void) -> i32;
    fn lxpf_event_scroll_dy(window: *mut c_void) -> f32;
    fn lxpf_event_scroll_dx(window: *mut c_void) -> f32;
    fn lxpf_event_ime_commit(window: *mut c_void) -> *const c_char;
    fn lxpf_event_ime_preedit(window: *mut c_void) -> *const c_char;
    fn lxpf_event_ime_cursor(window: *mut c_void) -> i32;
    fn lxpf_event_menu_action(window: *mut c_void) -> i32;
    fn lxpf_present_frame_rgba(
        window: *mut c_void,
        data: *const u8,
        data_len: i64,
        width: i32,
        height: i32,
        stride: i32,
    ) -> i32;
}

pub unsafe fn host_window_begin_drag(window: *mut c_void) {
    let _ = lxpf_window_begin_drag(window);
}

pub unsafe fn host_ime_cancel(window: *mut c_void) {
    let _ = lxpf_ime_cancel(window);
}

pub struct PlatformWindow {
    raw: *mut c_void,
}

impl PlatformWindow {
    pub fn create(title: &str, width: i32, height: i32) -> Option<Self> {
        Self::create_at(title, width, height, None, None)
    }

    pub fn create_at(
        title: &str,
        width: i32,
        height: i32,
        x: Option<i32>,
        y: Option<i32>,
    ) -> Option<Self> {
        #[cfg(target_os = "macos")]
        {
            let (px, py, has_pos) = match (x, y) {
                (Some(xv), Some(yv)) => (xv, yv, 1),
                _ => (0, 0, 0),
            };
            let raw = unsafe {
                lxpf_window_create(
                    title.as_ptr() as *const c_char,
                    title.len() as i64,
                    width,
                    height,
                    px,
                    py,
                    has_pos,
                )
            };
            if raw.is_null() {
                None
            } else {
                Some(Self { raw })
            }
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = (title, width, height, x, y);
            None
        }
    }

    pub fn width(&self) -> i32 {
        #[cfg(target_os = "macos")]
        unsafe {
            lxpf_window_width(self.raw)
        }
        #[cfg(not(target_os = "macos"))]
        0
    }

    pub fn height(&self) -> i32 {
        #[cfg(target_os = "macos")]
        unsafe {
            lxpf_window_height(self.raw)
        }
        #[cfg(not(target_os = "macos"))]
        0
    }

    pub fn scale(&self) -> f32 {
        #[cfg(target_os = "macos")]
        unsafe {
            lxpf_window_scale(self.raw)
        }
        #[cfg(not(target_os = "macos"))]
        1.0
    }

    pub fn is_active(&self) -> bool {
        #[cfg(target_os = "macos")]
        unsafe {
            lxpf_window_is_active(self.raw) != 0
        }
        #[cfg(not(target_os = "macos"))]
        false
    }

    pub fn raw(&self) -> *mut c_void {
        self.raw
    }

    pub fn wait_event(&self, timeout_ms: i32) -> i32 {
        #[cfg(target_os = "macos")]
        unsafe {
            lxpf_wait_event(self.raw, timeout_ms)
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = timeout_ms;
            EVENT_NONE
        }
    }

    pub fn event_key(&self) -> i32 {
        #[cfg(target_os = "macos")]
        unsafe {
            lxpf_event_key(self.raw)
        }
        #[cfg(not(target_os = "macos"))]
        0
    }

    pub fn event_text(&self) -> String {
        #[cfg(target_os = "macos")]
        unsafe {
            let p = lxpf_event_text(self.raw);
            if p.is_null() {
                String::new()
            } else {
                CStr::from_ptr(p).to_string_lossy().into_owned()
            }
        }
        #[cfg(not(target_os = "macos"))]
        String::new()
    }

    pub fn event_modifiers(&self) -> i32 {
        #[cfg(target_os = "macos")]
        unsafe {
            lxpf_event_modifiers(self.raw)
        }
        #[cfg(not(target_os = "macos"))]
        0
    }

    pub fn event_mouse_kind(&self) -> i32 {
        #[cfg(target_os = "macos")]
        unsafe {
            lxpf_event_mouse_kind(self.raw)
        }
        #[cfg(not(target_os = "macos"))]
        0
    }

    pub fn event_mouse_button(&self) -> i32 {
        #[cfg(target_os = "macos")]
        unsafe {
            lxpf_event_mouse_button(self.raw)
        }
        #[cfg(not(target_os = "macos"))]
        0
    }

    pub fn event_mouse_x(&self) -> i32 {
        #[cfg(target_os = "macos")]
        unsafe {
            lxpf_event_mouse_x(self.raw)
        }
        #[cfg(not(target_os = "macos"))]
        0
    }

    pub fn event_mouse_y(&self) -> i32 {
        #[cfg(target_os = "macos")]
        unsafe {
            lxpf_event_mouse_y(self.raw)
        }
        #[cfg(not(target_os = "macos"))]
        0
    }

    pub fn event_scroll_dy(&self) -> f32 {
        #[cfg(target_os = "macos")]
        unsafe {
            lxpf_event_scroll_dy(self.raw)
        }
        #[cfg(not(target_os = "macos"))]
        0.0
    }

    pub fn event_scroll_dx(&self) -> f32 {
        #[cfg(target_os = "macos")]
        unsafe {
            lxpf_event_scroll_dx(self.raw)
        }
        #[cfg(not(target_os = "macos"))]
        0.0
    }

    pub fn event_ime_commit(&self) -> String {
        #[cfg(target_os = "macos")]
        unsafe {
            let p = lxpf_event_ime_commit(self.raw);
            if p.is_null() {
                String::new()
            } else {
                CStr::from_ptr(p).to_string_lossy().into_owned()
            }
        }
        #[cfg(not(target_os = "macos"))]
        String::new()
    }

    pub fn event_ime_preedit(&self) -> String {
        #[cfg(target_os = "macos")]
        unsafe {
            let p = lxpf_event_ime_preedit(self.raw);
            if p.is_null() {
                String::new()
            } else {
                CStr::from_ptr(p).to_string_lossy().into_owned()
            }
        }
        #[cfg(not(target_os = "macos"))]
        String::new()
    }

    pub fn event_ime_cursor(&self) -> i32 {
        #[cfg(target_os = "macos")]
        unsafe {
            lxpf_event_ime_cursor(self.raw)
        }
        #[cfg(not(target_os = "macos"))]
        0
    }

    pub fn event_menu_action(&self) -> i32 {
        #[cfg(target_os = "macos")]
        unsafe {
            lxpf_event_menu_action(self.raw)
        }
        #[cfg(not(target_os = "macos"))]
        0
    }

    pub fn present_rgba(&self, data: &[u8], width: i32, height: i32) -> i32 {
        #[cfg(target_os = "macos")]
        unsafe {
            lxpf_present_frame_rgba(
                self.raw,
                data.as_ptr(),
                data.len() as i64,
                width,
                height,
                width * 4,
            )
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = (data, width, height);
            -1
        }
    }
}

impl Drop for PlatformWindow {
    fn drop(&mut self) {
        #[cfg(target_os = "macos")]
        unsafe {
            let _ = lxpf_window_destroy(self.raw);
        }
    }
}
