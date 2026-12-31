//! `lx-dev-host` 的宿主侧热模块加载与 HotApp ABI v1 封装。
//!
//! 宿主拥有窗口、事件循环、帧缓冲与资源表；热模块是 `lx build --dev-module`
//! 产出的共享库，只暴露 `lx_hot_*` 符号。这里用 `dlopen`/`dlsym` 加载并做
//! ABI 版本校验，以及“旧模块导出快照 → 新模块事务恢复 → 旧模块退休”的交接。

use std::ffi::{c_void, CString};
use std::path::{Path, PathBuf};

pub mod platform;
pub mod window_host;
pub use window_host::{window_supported, HotWindowHost};

pub const LX_HOT_ABI_VERSION: u32 = 1;
pub const LX_HOT_OK: i32 = 0;
pub const LX_HOT_ERR_GENERIC: i32 = 1;
pub const LX_HOT_ERR_ABI: i32 = 2;
pub const LX_HOT_ERR_SNAPSHOT: i32 = 3;

pub const LX_HOT_EV_QUIT: u32 = 1;
pub const LX_HOT_EV_RESIZE: u32 = 2;
pub const LX_HOT_EV_POINTER: u32 = 3;
pub const LX_HOT_EV_KEY: u32 = 4;
pub const LX_HOT_EV_TEXT: u32 = 5;
pub const LX_HOT_EV_FOCUS: u32 = 6;
pub const LX_HOT_EV_MENU: u32 = 7;
pub const LX_HOT_EV_IME_PREEDIT: u32 = 8;
pub const LX_HOT_EV_IME_COMMIT: u32 = 9;
pub const LX_HOT_EV_MODIFIER: u32 = 10;

pub const LX_HOT_POINTER_MOVE: u32 = 0;
pub const LX_HOT_POINTER_DOWN: u32 = 1;
pub const LX_HOT_POINTER_UP: u32 = 2;
pub const LX_HOT_POINTER_WHEEL: u32 = 3;

/// 与 `include/lx_hot_abi.h` 的 `lx_hot_config` 逐字段一致。
#[repr(C)]
#[derive(Clone, Copy)]
pub struct LxHotConfig {
    pub abi_version: u32,
    pub width: i32,
    pub height: i32,
    pub scale: f32,
    pub window: *mut c_void,
    pub platform_ctx: *mut c_void,
    pub request_redraw: Option<extern "C" fn(*mut c_void)>,
    pub log: Option<extern "C" fn(*mut c_void, *const u8, usize)>,
}

impl Default for LxHotConfig {
    fn default() -> Self {
        Self {
            abi_version: LX_HOT_ABI_VERSION,
            width: 0,
            height: 0,
            scale: 1.0,
            window: std::ptr::null_mut(),
            platform_ctx: std::ptr::null_mut(),
            request_redraw: None,
            log: None,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct LxHotResult {
    pub code: i32,
    pub reserved: u32,
    pub message: *const u8,
    pub message_len: usize,
}

impl Default for LxHotResult {
    fn default() -> Self {
        Self {
            code: 0,
            reserved: 0,
            message: std::ptr::null(),
            message_len: 0,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct LxHotEvent {
    pub kind: u32,
    pub flags: u32,
    pub x: f32,
    pub y: f32,
    pub key: u32,
    pub modifiers: u32,
    pub width: i32,
    pub height: i32,
    pub text: *const u8,
    pub text_len: usize,
    pub delta: f32,
    pub reserved: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct LxHotFrameDesc {
    pub width: i32,
    pub height: i32,
    pub scale: f32,
    pub clear: u32,
    pub time_ms: u64,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct LxHotFrameInfo {
    pub width: i32,
    pub height: i32,
    pub scale: f32,
    pub dirty: i32,
    pub present_ms: u64,
}

#[derive(Debug)]
pub enum HotHostError {
    /// 平台加载/符号解析失败（缺少文件、不是动态库、缺 `lx_hot_*` 符号）。
    Load { path: PathBuf, message: String },
    /// `lx_hot_abi_version` 与宿主不匹配。
    AbiMismatch { path: PathBuf, got: u32, want: u32 },
    /// 模块调用返回非 0 状态码（恢复/快照失败等）。
    Module { code: i32, message: String },
    /// 传给 ABI 的参数不合法（如帧缓冲太小）。
    Invalid(String),
}

impl std::fmt::Display for HotHostError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            HotHostError::Load { path, message } => {
                write!(f, "无法加载热模块 `{}`: {message}", path.display())
            }
            HotHostError::AbiMismatch { path, got, want } => write!(
                f,
                "热模块 `{}` 的 ABI 版本为 {got}，宿主需要 {want}；已保留旧模块",
                path.display()
            ),
            HotHostError::Module { code, message } => {
                if message.is_empty() {
                    write!(f, "热模块调用失败（code={code}）")
                } else {
                    write!(f, "热模块调用失败（code={code}）：{message}")
                }
            }
            HotHostError::Invalid(msg) => write!(f, "热模块调用参数无效：{msg}"),
        }
    }
}

impl std::error::Error for HotHostError {}

#[cfg(unix)]
mod sys {
    use std::ffi::{c_char, c_int, c_void};

    #[cfg_attr(target_os = "linux", link(name = "dl"))]
    extern "C" {
        pub fn dlopen(filename: *const c_char, flag: c_int) -> *mut c_void;
        pub fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
        pub fn dlclose(handle: *mut c_void) -> c_int;
        pub fn dlerror() -> *mut c_char;
    }

    pub const RTLD_NOW: c_int = 2;
    /// Linux/macOS 都为 4：模块符号不进全局命名空间，避免热模块之间互相覆盖。
    pub const RTLD_LOCAL: c_int = 4;
}

type AbiVersionFn = unsafe extern "C" fn() -> u32;
type InitFn = unsafe extern "C" fn(*const LxHotConfig, *const u8, usize, *mut LxHotResult) -> i32;
type EventFn = unsafe extern "C" fn(*const LxHotEvent);
type FrameFn =
    unsafe extern "C" fn(*const LxHotFrameDesc, *mut u8, usize, *mut LxHotFrameInfo) -> i32;
type SaveStateFn = unsafe extern "C" fn(*mut *mut u8, *mut usize) -> i32;
type FreeSnapshotFn = unsafe extern "C" fn(*mut u8, usize);
type RestoreStateFn = unsafe extern "C" fn(*const u8, usize) -> i32;
type RetireFn = unsafe extern "C" fn(i32);
type WindowDimFn = unsafe extern "C" fn() -> i32;
type WindowTitleFn = unsafe extern "C" fn(*mut u8, usize) -> i32;

#[derive(Clone, Copy)]
struct HotAbi {
    init: InitFn,
    event: EventFn,
    frame: FrameFn,
    save_state: SaveStateFn,
    free_snapshot: FreeSnapshotFn,
    restore_state: RestoreStateFn,
    retire: RetireFn,
    /// 可选窗口偏好导出（新模块由 lxui 导出；旧夹具缺符号时回落宿主默认值）。
    window_width: Option<WindowDimFn>,
    window_height: Option<WindowDimFn>,
    window_x: Option<WindowDimFn>,
    window_y: Option<WindowDimFn>,
    window_title: Option<WindowTitleFn>,
}

/// 已加载并通过 ABI 版本校验的热模块。Drop 时 `dlclose`；调用方必须先 `retire`。
pub struct HotModule {
    path: PathBuf,
    handle: *mut c_void,
    abi: HotAbi,
}

impl HotModule {
    #[cfg(not(unix))]
    pub fn load(path: &Path) -> Result<Self, HotHostError> {
        Err(HotHostError::Load {
            path: path.to_path_buf(),
            message: "当前平台尚未实现热模块加载（v1 先支持 macOS/Linux）".to_string(),
        })
    }

    #[cfg(unix)]
    pub fn load(path: &Path) -> Result<Self, HotHostError> {
        let cpath =
            CString::new(path.to_string_lossy().as_bytes()).map_err(|_| HotHostError::Load {
                path: path.to_path_buf(),
                message: "路径包含 NUL 字节".to_string(),
            })?;
        unsafe {
            // 清掉历史 dlerror，避免误报旧错误。
            let _ = sys::dlerror();
            let handle = sys::dlopen(cpath.as_ptr(), sys::RTLD_NOW | sys::RTLD_LOCAL);
            if handle.is_null() {
                return Err(HotHostError::Load {
                    path: path.to_path_buf(),
                    message: dl_error_string(),
                });
            }
            let loaded = (|| -> Result<Self, HotHostError> {
                let sym = |name: &str| -> Result<*mut c_void, HotHostError> {
                    let cname = CString::new(name).unwrap();
                    let _ = sys::dlerror();
                    let p = sys::dlsym(handle, cname.as_ptr());
                    if p.is_null() {
                        return Err(HotHostError::Load {
                            path: path.to_path_buf(),
                            message: format!("缺少符号 `{name}`：{}", dl_error_string()),
                        });
                    }
                    Ok(p)
                };
                let version_ptr = sym("lx_hot_abi_version")?;
                let version: AbiVersionFn = std::mem::transmute(version_ptr);
                let got = version();
                if got != LX_HOT_ABI_VERSION {
                    return Err(HotHostError::AbiMismatch {
                        path: path.to_path_buf(),
                        got,
                        want: LX_HOT_ABI_VERSION,
                    });
                }
                let opt = |name: &str| -> *mut c_void {
                    let cname = CString::new(name).unwrap();
                    let _ = sys::dlerror();
                    sys::dlsym(handle, cname.as_ptr())
                };
                let opt_dim = |name: &str| -> Option<WindowDimFn> {
                    let p = opt(name);
                    if p.is_null() {
                        None
                    } else {
                        Some(std::mem::transmute(p))
                    }
                };
                let title_ptr = opt("lx_hot_window_title");
                let abi = HotAbi {
                    init: std::mem::transmute(sym("lx_hot_init")?),
                    event: std::mem::transmute(sym("lx_hot_event")?),
                    frame: std::mem::transmute(sym("lx_hot_frame")?),
                    save_state: std::mem::transmute(sym("lx_hot_save_state")?),
                    free_snapshot: std::mem::transmute(sym("lx_hot_free_snapshot")?),
                    restore_state: std::mem::transmute(sym("lx_hot_restore_state")?),
                    retire: std::mem::transmute(sym("lx_hot_retire")?),
                    window_width: opt_dim("lx_hot_window_width"),
                    window_height: opt_dim("lx_hot_window_height"),
                    window_x: opt_dim("lx_hot_window_x"),
                    window_y: opt_dim("lx_hot_window_y"),
                    window_title: if title_ptr.is_null() {
                        None
                    } else {
                        Some(std::mem::transmute(title_ptr))
                    },
                };
                Ok(HotModule {
                    path: path.to_path_buf(),
                    handle,
                    abi,
                })
            })();
            if loaded.is_err() {
                sys::dlclose(handle);
            }
            loaded
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn abi_version(&self) -> u32 {
        LX_HOT_ABI_VERSION
    }

    pub fn window_width_pref(&self) -> Option<i32> {
        self.abi
            .window_width
            .map(|f| unsafe { f() })
            .filter(|v| *v > 0)
    }

    pub fn window_height_pref(&self) -> Option<i32> {
        self.abi
            .window_height
            .map(|f| unsafe { f() })
            .filter(|v| *v > 0)
    }

    fn window_axis_pref(&self, f: Option<WindowDimFn>) -> Option<i32> {
        let v = f.map(|f| unsafe { f() })?;
        if v == i32::MIN {
            None
        } else {
            Some(v)
        }
    }

    pub fn window_x_pref(&self) -> Option<i32> {
        self.window_axis_pref(self.abi.window_x)
    }

    pub fn window_y_pref(&self) -> Option<i32> {
        self.window_axis_pref(self.abi.window_y)
    }

    pub fn window_title_pref(&self) -> Option<String> {
        let f = self.abi.window_title?;
        let mut buf = vec![0u8; 512];
        let n = unsafe { f(buf.as_mut_ptr(), buf.len()) };
        if n <= 0 {
            return None;
        }
        let n = (n as usize).min(buf.len().saturating_sub(1));
        Some(String::from_utf8_lossy(&buf[..n]).into_owned())
    }

    fn result_message(res: &LxHotResult) -> String {
        if res.message.is_null() || res.message_len == 0 {
            return String::new();
        }
        unsafe {
            let bytes = std::slice::from_raw_parts(res.message, res.message_len);
            String::from_utf8_lossy(bytes).into_owned()
        }
    }

    /// 初始化模块；`state` 非空（`Some`）时同时恢复快照。失败时返回模块错误，
    /// 新模块自身应已清理未提交资源，旧模块不受影响。
    pub fn init(&self, cfg: &LxHotConfig, state: Option<&[u8]>) -> Result<(), HotHostError> {
        let mut res = LxHotResult::default();
        let (ptr, len) = match state {
            Some(bytes) => (bytes.as_ptr(), bytes.len()),
            None => (std::ptr::null(), 0),
        };
        let code = unsafe { (self.abi.init)(cfg, ptr, len, &mut res) };
        if code != 0 {
            let message = Self::result_message(&res);
            return Err(HotHostError::Module { code, message });
        }
        Ok(())
    }

    pub fn event(&self, ev: &LxHotEvent) {
        unsafe { (self.abi.event)(ev) };
    }

    /// 渲染一帧到宿主提供的 RGBA 缓冲（`width * height * 4` 字节）。
    pub fn frame(
        &self,
        desc: &LxHotFrameDesc,
        rgba: &mut [u8],
    ) -> Result<LxHotFrameInfo, HotHostError> {
        if desc.width <= 0 || desc.height <= 0 {
            return Err(HotHostError::Invalid(format!(
                "帧尺寸无效：{}x{}",
                desc.width, desc.height
            )));
        }
        let scale = if desc.scale > 0.0 { desc.scale } else { 1.0 };
        let pw = ((desc.width as f32) * scale).ceil() as usize;
        let ph = ((desc.height as f32) * scale).ceil() as usize;
        let need = pw
            .checked_mul(ph)
            .and_then(|n| n.checked_mul(4))
            .ok_or_else(|| HotHostError::Invalid("帧尺寸溢出".to_string()))?;
        if rgba.len() < need {
            return Err(HotHostError::Invalid(format!(
                "帧缓冲太小：需要 {need} 字节，实际 {}",
                rgba.len()
            )));
        }
        let mut info = LxHotFrameInfo::default();
        let code = unsafe { (self.abi.frame)(desc, rgba.as_mut_ptr(), need, &mut info) };
        if code != 0 {
            return Err(HotHostError::Module {
                code,
                message: "帧渲染失败".to_string(),
            });
        }
        Ok(info)
    }

    /// 导出完整状态快照。模块返回的缓冲区会被复制到宿主 `Vec` 后立即释放，
    /// 不把模块私有内存带过卸载点。
    pub fn save_state(&self) -> Result<Vec<u8>, HotHostError> {
        let mut buf: *mut u8 = std::ptr::null_mut();
        let mut len: usize = 0;
        let code = unsafe { (self.abi.save_state)(&mut buf, &mut len) };
        if code != 0 {
            return Err(HotHostError::Module {
                code,
                message: "导出状态快照失败".to_string(),
            });
        }
        if buf.is_null() || len == 0 {
            if !buf.is_null() {
                unsafe { (self.abi.free_snapshot)(buf, len) };
            }
            return Ok(Vec::new());
        }
        let copy = unsafe { std::slice::from_raw_parts(buf, len) }.to_vec();
        unsafe { (self.abi.free_snapshot)(buf, len) };
        Ok(copy)
    }

    pub fn restore_state(&self, bytes: &[u8]) -> Result<(), HotHostError> {
        let code = unsafe { (self.abi.restore_state)(bytes.as_ptr(), bytes.len()) };
        if code != 0 {
            return Err(HotHostError::Module {
                code,
                message: "恢复状态快照失败".to_string(),
            });
        }
        Ok(())
    }

    pub fn retire(&self, resources_transferred: bool) {
        unsafe { (self.abi.retire)(if resources_transferred { 1 } else { 0 }) };
    }
}

#[cfg(unix)]
fn dl_error_string() -> String {
    use std::ffi::CStr;
    unsafe {
        let p = sys::dlerror();
        if p.is_null() {
            "未知 dlopen 错误".to_string()
        } else {
            CStr::from_ptr(p).to_string_lossy().into_owned()
        }
    }
}

impl Drop for HotModule {
    fn drop(&mut self) {
        #[cfg(unix)]
        unsafe {
            let _ = sys::dlclose(self.handle);
        }
    }
}

/// 事务式热切换：旧模块导出快照 → 加载新模块 → 新模块带快照初始化。
/// 任何一步失败都保留旧模块（新模块 `Drop` 时卸载）；成功后旧模块 `retire(1)`，
/// 由调用方在合适的帧边界丢弃旧模块并保留窗口/资源。
pub fn handoff(
    old: &HotModule,
    new_path: &Path,
    cfg: &LxHotConfig,
) -> Result<HotModule, HotHostError> {
    let snapshot = old.save_state()?;
    let new = HotModule::load(new_path)?;
    new.init(cfg, Some(&snapshot))?;
    old.retire(true);
    Ok(new)
}

// ---- 宿主资源表（跨热模块稳定句柄） ----
//
// 资源（PTY、LSP 子进程、插件子进程、SFTP 连接等）由宿主持有，模块只保存
// `lx::hot::ResourceId` 的数值形式；热切换时新模块通过宿主回调查回原始句柄，
// 不依赖旧模块代码是否已卸载。句柄内存本身由进程堆分配，跨 dlclose 仍有效。

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

pub const LX_HOT_HOST_OPS_MAGIC: u32 = 0x4c58_484f; // "LXHO"
pub const LX_HOT_HOST_OPS_VERSION: u32 = 1;

#[repr(C)]
pub struct LxHotHostOps {
    pub magic: u32,
    pub version: u32,
    pub ctx: *mut c_void,
    pub resource_register:
        Option<extern "C" fn(*mut c_void, *const u8, i64, *const u8, i64, *mut c_void) -> u64>,
    pub resource_lookup: Option<extern "C" fn(*mut c_void, u64) -> *mut c_void>,
    pub resource_release: Option<extern "C" fn(*mut c_void, u64)>,
    pub window_begin_drag: Option<extern "C" fn(*mut c_void)>,
    pub ime_cancel: Option<extern "C" fn(*mut c_void)>,
}

unsafe impl Sync for LxHotHostOps {}

struct HostResource {
    #[allow(dead_code)]
    kind: String,
    #[allow(dead_code)]
    name: String,
    ptr: usize,
}

#[derive(Default)]
struct HostResourceTable {
    next_id: u64,
    items: HashMap<u64, HostResource>,
}

static HOST_RESOURCES: OnceLock<Mutex<HostResourceTable>> = OnceLock::new();

fn host_resources() -> &'static Mutex<HostResourceTable> {
    HOST_RESOURCES.get_or_init(|| {
        Mutex::new(HostResourceTable {
            next_id: 1,
            items: HashMap::new(),
        })
    })
}

unsafe fn slice_from_raw<'a>(ptr: *const u8, len: i64) -> &'a [u8] {
    if ptr.is_null() || len <= 0 {
        &[]
    } else {
        std::slice::from_raw_parts(ptr, len as usize)
    }
}

extern "C" fn host_resource_register(
    _ctx: *mut c_void,
    kind: *const u8,
    kind_len: i64,
    name: *const u8,
    name_len: i64,
    ptr: *mut c_void,
) -> u64 {
    if ptr.is_null() {
        return 0;
    }
    let kind_s = String::from_utf8_lossy(unsafe { slice_from_raw(kind, kind_len) }).into_owned();
    let name_s = String::from_utf8_lossy(unsafe { slice_from_raw(name, name_len) }).into_owned();
    let mut table = host_resources().lock().unwrap_or_else(|e| e.into_inner());
    let id = table.next_id.max(1);
    table.next_id = id + 1;
    table.items.insert(
        id,
        HostResource {
            kind: kind_s,
            name: name_s,
            ptr: ptr as usize,
        },
    );
    id
}

extern "C" fn host_resource_lookup(_ctx: *mut c_void, id: u64) -> *mut c_void {
    if id == 0 {
        return std::ptr::null_mut();
    }
    let table = host_resources().lock().unwrap_or_else(|e| e.into_inner());
    match table.items.get(&id) {
        Some(r) => r.ptr as *mut c_void,
        None => std::ptr::null_mut(),
    }
}

extern "C" fn host_resource_release(_ctx: *mut c_void, id: u64) {
    if id == 0 {
        return;
    }
    let mut table = host_resources().lock().unwrap_or_else(|e| e.into_inner());
    table.items.remove(&id);
}

static CURRENT_WINDOW_RAW: std::sync::atomic::AtomicPtr<c_void> =
    std::sync::atomic::AtomicPtr::new(std::ptr::null_mut());

pub fn set_current_window(raw: *mut c_void) {
    CURRENT_WINDOW_RAW.store(raw, std::sync::atomic::Ordering::SeqCst);
}

extern "C" fn host_window_begin_drag(_ctx: *mut c_void) {
    let raw = CURRENT_WINDOW_RAW.load(std::sync::atomic::Ordering::SeqCst);
    if !raw.is_null() {
        unsafe {
            platform::host_window_begin_drag(raw);
        }
    }
}

extern "C" fn host_ime_cancel(_ctx: *mut c_void) {
    let raw = CURRENT_WINDOW_RAW.load(std::sync::atomic::Ordering::SeqCst);
    if !raw.is_null() {
        unsafe {
            platform::host_ime_cancel(raw);
        }
    }
}

static HOST_OPS: LxHotHostOps = LxHotHostOps {
    magic: LX_HOT_HOST_OPS_MAGIC,
    version: LX_HOT_HOST_OPS_VERSION,
    ctx: std::ptr::null_mut(),
    resource_register: Some(host_resource_register),
    resource_lookup: Some(host_resource_lookup),
    resource_release: Some(host_resource_release),
    window_begin_drag: Some(host_window_begin_drag),
    ime_cancel: Some(host_ime_cancel),
};

pub fn hot_host_ops_ptr() -> *mut c_void {
    &HOST_OPS as *const LxHotHostOps as *mut c_void
}

pub fn host_resource_count() -> usize {
    let table = host_resources().lock().unwrap_or_else(|e| e.into_inner());
    table.items.len()
}

/// 测试/退出时释放宿主资源表记录（不负责关闭平台句柄；调用方应先 terminate/close）。
pub fn host_resource_clear() {
    let mut table = host_resources().lock().unwrap_or_else(|e| e.into_inner());
    table.items.clear();
    table.next_id = 1;
}
