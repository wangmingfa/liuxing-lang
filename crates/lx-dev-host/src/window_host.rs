//! 热模块窗口宿主：宿主持有平台窗口、事件循环与帧缓冲，热模块只负责同一状态机
//! 的 build/view/frame 与快照。热切换时窗口与输入状态保持在宿主，模块通过
//! `handoff` 事务切换，失败保留旧模块继续渲染。

#![allow(non_snake_case)]
use crate::platform::{
    PlatformWindow, EVENT_FOCUS, EVENT_IME, EVENT_KEY, EVENT_MENU, EVENT_MODIFIER, EVENT_MOUSE,
    EVENT_NONE, EVENT_QUIT, EVENT_RESIZE, EVENT_SCROLL, MENU_ACTION_QUIT, MOUSE_DOWN, MOUSE_MOVE,
    MOUSE_UP,
};
use crate::{
    handoff, HotHostError, HotModule, LxHotConfig, LxHotEvent, LxHotFrameDesc, LX_HOT_EV_FOCUS,
    LX_HOT_EV_IME_COMMIT, LX_HOT_EV_IME_PREEDIT, LX_HOT_EV_KEY, LX_HOT_EV_MENU, LX_HOT_EV_MODIFIER,
    LX_HOT_EV_POINTER, LX_HOT_EV_QUIT, LX_HOT_EV_RESIZE, LX_HOT_POINTER_DOWN, LX_HOT_POINTER_MOVE,
    LX_HOT_POINTER_UP, LX_HOT_POINTER_WHEEL,
};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

/// 当前平台是否具备真实窗口宿主（目前 macOS）。
pub fn window_supported() -> bool {
    cfg!(target_os = "macos")
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// 把 lxpf 键码/文本转换成 lxui 热 ABI 的 `map_key` 口径（ASCII 控制码/可打印字符）。
fn map_key_code(raw: i32, text: &str) -> u32 {
    if let Some(ch) = text.chars().next() {
        if !ch.is_control() && (ch as u32) <= 0x10ffff {
            return ch as u32;
        }
    }
    match raw {
        36 => 13,
        53 => 27,
        48 => 9,
        51 => 8,
        117 => 127,
        123 => 37,
        126 => 38,
        124 => 39,
        125 => 40,
        n if n >= 0 => n as u32,
        _ => 0,
    }
}

pub struct HotWindowHost {
    module: HotModule,
    window: PlatformWindow,
    width: i32,
    height: i32,
    scale: f32,
    rgba: Vec<u8>,
}

impl HotWindowHost {
    /// 打开热模块窗口：宿主先创建平台窗口并查询真实逻辑尺寸/缩放，再加载模块
    /// 并用当前窗口几何初始化；`run_app` 在热启动期只注册根状态，不会另开窗口。
    pub fn open(path: &Path, title: &str, width: i32, height: i32) -> Result<Self, HotHostError> {
        let window = PlatformWindow::create(title, width, height)
            .ok_or_else(|| HotHostError::Invalid("当前平台无法创建窗口宿主".to_string()))?;
        crate::set_current_window(window.raw());
        let module = HotModule::load(path)?;
        let mut host = Self {
            module,
            window,
            width: width.max(1),
            height: height.max(1),
            scale: 1.0,
            rgba: Vec::new(),
        };
        host.sync_geometry();
        let cfg = host.hot_config();
        if let Err(e) = host.module.init(&cfg, None) {
            return Err(e);
        }
        host.ensure_rgba();
        Ok(host)
    }

    /// 打开热模块窗口，但先让模块注册其 `WindowConfig`（标题/尺寸/位置）偏好：
    /// 模块在热启动初始化时只登记偏好、不自己开窗口；宿主查询 `lx_hot_window_*`
    /// 可选导出后据此创建平台窗口，再以 RESIZE 事件同步真实逻辑尺寸与缩放。
    /// 若模块未导出窗口偏好（旧夹具），回落到传入的默认标题/尺寸。
    pub fn open_preferred(
        path: &Path,
        title: &str,
        width: i32,
        height: i32,
    ) -> Result<Self, HotHostError> {
        let module = HotModule::load(path)?;
        let init_cfg = LxHotConfig {
            abi_version: crate::LX_HOT_ABI_VERSION,
            width: 0,
            height: 0,
            scale: 1.0,
            window: std::ptr::null_mut(),
            platform_ctx: crate::hot_host_ops_ptr(),
            request_redraw: None,
            log: None,
        };
        module.init(&init_cfg, None)?;
        let w = module.window_width_pref().unwrap_or(width);
        let h = module.window_height_pref().unwrap_or(height);
        let title_owned = module
            .window_title_pref()
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| title.to_string());
        let x = module.window_x_pref();
        let y = module.window_y_pref();
        let window = match PlatformWindow::create_at(&title_owned, w, h, x, y) {
            Some(win) => win,
            None => {
                module.retire(false);
                return Err(HotHostError::Invalid(
                    "当前平台无法创建窗口宿主".to_string(),
                ));
            }
        };
        crate::set_current_window(window.raw());
        let mut host = Self {
            module,
            window,
            width: w.max(1),
            height: h.max(1),
            scale: 1.0,
            rgba: Vec::new(),
        };
        host.sync_geometry();
        let he = LxHotEvent {
            kind: LX_HOT_EV_RESIZE,
            width: host.width,
            height: host.height,
            delta: host.scale,
            ..LxHotEvent::default()
        };
        host.module.event(&he);
        host.ensure_rgba();
        Ok(host)
    }

    pub fn module(&self) -> &HotModule {
        &self.module
    }

    pub fn width(&self) -> i32 {
        self.width
    }

    pub fn height(&self) -> i32 {
        self.height
    }

    pub fn scale(&self) -> f32 {
        self.scale
    }

    fn sync_geometry(&mut self) {
        let w = self.window.width();
        let h = self.window.height();
        if w > 0 {
            self.width = w;
        }
        if h > 0 {
            self.height = h;
        }
        let s = self.window.scale();
        if s > 0.0 {
            self.scale = s;
        }
    }

    fn hot_config(&self) -> LxHotConfig {
        LxHotConfig {
            abi_version: crate::LX_HOT_ABI_VERSION,
            width: self.width,
            height: self.height,
            scale: self.scale,
            window: self.window.raw(),
            ..LxHotConfig::default()
        }
    }

    fn ensure_rgba(&mut self) -> (i32, i32) {
        let pw = ((self.width as f32) * self.scale).ceil() as i32;
        let ph = ((self.height as f32) * self.scale).ceil() as i32;
        let need = (pw.max(1) as usize)
            .saturating_mul(ph.max(1) as usize)
            .saturating_mul(4);
        if self.rgba.len() < need {
            self.rgba.resize(need, 0);
        }
        (pw.max(1), ph.max(1))
    }

    fn send_event(&self, ev: &LxHotEvent) {
        self.module.event(ev);
    }

    fn send_text_event(&self, kind: u32, text: &str, key: u32, modifiers: u32) {
        let ev = LxHotEvent {
            kind,
            key,
            modifiers,
            text: text.as_ptr(),
            text_len: text.len(),
            ..LxHotEvent::default()
        };
        self.send_event(&ev);
    }

    /// 立即按当前窗口尺寸/缩放渲染一帧并送显。
    pub fn frame_now(&mut self) -> Result<(), HotHostError> {
        self.sync_geometry();
        let (pw, ph) = self.ensure_rgba();
        let desc = LxHotFrameDesc {
            width: self.width,
            height: self.height,
            scale: self.scale,
            clear: 0,
            time_ms: now_ms(),
        };
        let info = self.module.frame(&desc, &mut self.rgba)?;
        let fw = if info.width > 0 { info.width } else { pw };
        let fh = if info.height > 0 { info.height } else { ph };
        let bytes = (fw as usize).saturating_mul(fh as usize).saturating_mul(4);
        if bytes > 0 && self.rgba.len() >= bytes {
            let _ = self.window.present_rgba(&self.rgba[..bytes], fw, fh);
        }
        Ok(())
    }

    /// 处理一次平台事件并渲染一帧；返回 `true` 表示退出请求（窗口已关闭/菜单退出）。
    pub fn pump_once(&mut self, timeout_ms: i32) -> Result<bool, HotHostError> {
        let ev = self.window.wait_event(timeout_ms);
        let mut quit = false;
        match ev {
            EVENT_NONE => {}
            EVENT_RESIZE => {
                self.sync_geometry();
                self.ensure_rgba();
                let he = LxHotEvent {
                    kind: LX_HOT_EV_RESIZE,
                    width: self.width,
                    height: self.height,
                    delta: self.scale,
                    ..LxHotEvent::default()
                };
                self.send_event(&he);
            }
            EVENT_QUIT => {
                let he = LxHotEvent {
                    kind: LX_HOT_EV_QUIT,
                    ..LxHotEvent::default()
                };
                self.send_event(&he);
                quit = true;
            }
            EVENT_KEY => {
                let text = self.window.event_text();
                let raw_key = self.window.event_key();
                let key = map_key_code(raw_key, &text);
                self.send_text_event(
                    LX_HOT_EV_KEY,
                    &text,
                    key,
                    self.window.event_modifiers() as u32,
                );
            }
            EVENT_IME => {
                let preedit = self.window.event_ime_preedit();
                let commit = self.window.event_ime_commit();
                let cursor = self.window.event_ime_cursor().max(0) as u32;
                let modifiers = self.window.event_modifiers() as u32;
                if preedit.is_empty() && commit.is_empty() {
                    self.send_text_event(LX_HOT_EV_IME_PREEDIT, "", cursor, modifiers);
                } else {
                    if !preedit.is_empty() {
                        self.send_text_event(LX_HOT_EV_IME_PREEDIT, &preedit, cursor, modifiers);
                    }
                    if !commit.is_empty() {
                        self.send_text_event(LX_HOT_EV_IME_COMMIT, &commit, 0, modifiers);
                    }
                }
            }
            EVENT_FOCUS => {
                let he = LxHotEvent {
                    kind: LX_HOT_EV_FOCUS,
                    flags: if self.window.is_active() { 1 } else { 0 },
                    width: self.width,
                    height: self.height,
                    ..LxHotEvent::default()
                };
                self.send_event(&he);
            }
            EVENT_MOUSE => {
                let mk = self.window.event_mouse_kind();
                let action = match mk {
                    MOUSE_DOWN => LX_HOT_POINTER_DOWN,
                    MOUSE_UP => LX_HOT_POINTER_UP,
                    3 => 4u32, // MOUSE_DRAG
                    _ => LX_HOT_POINTER_MOVE,
                };
                let button = self.window.event_mouse_button().max(0) as u32;
                let he = LxHotEvent {
                    kind: LX_HOT_EV_POINTER,
                    flags: action | (button << 8),
                    x: self.window.event_mouse_x() as f32,
                    y: self.window.event_mouse_y() as f32,
                    modifiers: self.window.event_modifiers() as u32,
                    ..LxHotEvent::default()
                };
                self.send_event(&he);
            }
            EVENT_SCROLL => {
                let dx = self.window.event_scroll_dx();
                let dy = self.window.event_scroll_dy();
                let _ = dx;
                let he = LxHotEvent {
                    kind: LX_HOT_EV_POINTER,
                    flags: LX_HOT_POINTER_WHEEL,
                    x: self.window.event_mouse_x() as f32,
                    y: self.window.event_mouse_y() as f32,
                    delta: dy,
                    modifiers: self.window.event_modifiers() as u32,
                    ..LxHotEvent::default()
                };
                self.send_event(&he);
            }
            EVENT_MENU => {
                let action = self.window.event_menu_action();
                let he = LxHotEvent {
                    kind: LX_HOT_EV_MENU,
                    key: action as u32,
                    ..LxHotEvent::default()
                };
                self.send_event(&he);
                if action == MENU_ACTION_QUIT {
                    quit = true;
                }
            }
            EVENT_MODIFIER => {
                let he = LxHotEvent {
                    kind: LX_HOT_EV_MODIFIER,
                    modifiers: self.window.event_modifiers() as u32,
                    ..LxHotEvent::default()
                };
                self.send_event(&he);
            }
            _ => {
                let _ = MOUSE_MOVE;
            }
        }
        self.frame_now()?;
        Ok(quit)
    }

    /// 事务式热切换到新模块：失败保留旧模块与窗口继续工作。
    pub fn handoff(&mut self, new_path: &Path) -> Result<(), HotHostError> {
        let cfg = self.hot_config();
        let next = handoff(&self.module, new_path, &cfg)?;
        self.module = next;
        Ok(())
    }

    /// 运行窗口事件循环，每轮最多等待 `frame_timeout_ms` 毫秒；窗口关闭或退出菜单返回。
    pub fn run_loop(&mut self, frame_timeout_ms: i32) -> Result<(), HotHostError> {
        loop {
            if self.pump_once(frame_timeout_ms)? {
                break;
            }
        }
        Ok(())
    }
}

impl Drop for HotWindowHost {
    fn drop(&mut self) {
        crate::set_current_window(std::ptr::null_mut());
        self.module.retire(false);
    }
}
