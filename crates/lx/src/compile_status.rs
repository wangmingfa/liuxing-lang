//! `lx run` 的编译进度行：终端下在 stderr 底部实时替换一行「正在编译 …」，
//! 编译结束（或启动应用前）清掉该行，让后续应用日志/诊断从干净的行开始。
//!
//! 只在 `lx run` 且 stderr 是交互式终端时启用；管道/CI 下完全静默，
//! 不会给脚本输出插入转义序列。真实输出（告警、错误、缓存统计）统一经
//! [`note`] / [`note_raw`] 写 stderr：先清掉当前进度行再输出，随后进度行
//! 会另起一行重画，避免与日志内容互相覆盖。

use std::fmt;
use std::io::{IsTerminal, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

const FRAMES: [&str; 10] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];
const TICK: Duration = Duration::from_millis(80);

struct State {
    label: String,
    stage: Mutex<String>,
    started: Instant,
    stop: AtomicBool,
    worker: Mutex<Option<JoinHandle<()>>>,
}

static ACTIVE: Mutex<Option<Arc<State>>> = Mutex::new(None);
/// 进度行与普通终端输出共用的写锁：保证清行 + 输出是原子的一段。
static STDERR_GATE: Mutex<()> = Mutex::new(());
/// 当前是否有一行进度占据 stderr 末尾（仅在启用时置 true）。
static LINE_ACTIVE: AtomicBool = AtomicBool::new(false);

/// `start` 返回的守卫：离开作用域自动停止并清行，避免错误路径留下残行。
#[must_use = "编译进度守卫在 drop 时停止刷新并清掉进度行"]
pub struct Guard;

impl Drop for Guard {
    fn drop(&mut self) {
        finish_active();
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// 终端是否适合画动态进度行（stderr 是 TTY 且不是 dumb 终端）。
fn terminal_ok() -> bool {
    let term_ok = std::env::var_os("TERM")
        .as_deref()
        .and_then(|t| t.to_str())
        .is_none_or(|t| t != "dumb");
    std::io::stderr().is_terminal() && term_ok
}

fn truncate_label(label: &str, max: usize) -> String {
    let count = label.chars().count();
    if count <= max {
        return label.to_string();
    }
    let keep = max.saturating_sub(1);
    let tail: String = label.chars().skip(count - keep).collect();
    format!("…{tail}")
}

fn render_line(frame: usize, label: &str, stage: &str, elapsed: Duration) -> String {
    let spin = FRAMES[frame % FRAMES.len()];
    format!(
        "{spin} 正在编译 {} · {} · {:.1}s",
        truncate_label(label, 56),
        stage,
        elapsed.as_secs_f64()
    )
}

fn draw(state: &State, frame: usize) {
    let stage = lock(&state.stage).clone();
    let line = render_line(frame, &state.label, &stage, state.started.elapsed());
    let _g = lock(&STDERR_GATE);
    let mut err = std::io::stderr();
    let _ = err.write_all(b"\r\x1b[2K");
    let _ = err.write_all(line.as_bytes());
    let _ = err.flush();
}

fn spinner_loop(state: Arc<State>) {
    let mut frame = 1usize;
    loop {
        std::thread::park_timeout(TICK);
        if state.stop.load(Ordering::Acquire) {
            break;
        }
        draw(&state, frame);
        frame = frame.wrapping_add(1);
    }
}

/// 开始显示编译进度行；`label` 是被编译的入口（源码路径或目标名）。
pub fn start(label: &str) -> Guard {
    finish_active();
    if !terminal_ok() {
        return Guard;
    }
    let state = Arc::new(State {
        label: label.to_string(),
        stage: Mutex::new("读取并展开模块".to_string()),
        started: Instant::now(),
        stop: AtomicBool::new(false),
        worker: Mutex::new(None),
    });
    *lock(&ACTIVE) = Some(state.clone());
    LINE_ACTIVE.store(true, Ordering::Release);
    draw(&state, 0);
    let worker_state = state.clone();
    let handle = std::thread::Builder::new()
        .name("lx-compile-status".to_string())
        .spawn(move || spinner_loop(worker_state));
    if let Ok(h) = handle {
        *lock(&state.worker) = Some(h);
    }
    Guard
}

/// 更新当前阶段文字；无活动进度行（非 TTY / build）时静默忽略。
pub fn stage(text: impl Into<String>) {
    let state = lock(&ACTIVE).clone();
    if let Some(st) = state {
        *lock(&st.stage) = text.into();
    }
}

/// 停止刷新并清掉进度行；可重复调用（`lx run` 在启动应用前会显式调一次）。
pub fn finish_active() {
    let state = {
        let mut active = lock(&ACTIVE);
        active.take()
    };
    let Some(state) = state else {
        return;
    };
    state.stop.store(true, Ordering::Release);
    let worker = {
        let mut w = lock(&state.worker);
        w.take()
    };
    if let Some(h) = worker {
        h.thread().unpark();
        let _ = h.join();
    }
    let _g = lock(&STDERR_GATE);
    let mut err = std::io::stderr();
    let _ = err.write_all(b"\r\x1b[2K");
    let _ = err.flush();
    LINE_ACTIVE.store(false, Ordering::Release);
}

fn write_stderr(args: fmt::Arguments<'_>, newline: bool) {
    if LINE_ACTIVE.load(Ordering::Acquire) {
        let _g = lock(&STDERR_GATE);
        let mut err = std::io::stderr();
        let _ = err.write_all(b"\r\x1b[2K");
        let _ = err.write_fmt(args);
        if newline {
            let _ = err.write_all(b"\n");
        }
        let _ = err.flush();
    } else {
        let mut err = std::io::stderr();
        if newline {
            let _ = err.write_fmt(format_args!("{args}\n"));
        } else {
            let _ = err.write_fmt(args);
        }
        let _ = err.flush();
    }
}

/// 等价于 `eprintln!`，但若编译进度行正在显示，会先清行再打印。
pub fn note(args: fmt::Arguments<'_>) {
    write_stderr(args, true);
}

/// 等价于 `eprint!`（不加换行），进度行保护规则同 [`note`]。
pub fn note_raw(args: fmt::Arguments<'_>) {
    write_stderr(args, false);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn render_line_shows_spinner_target_stage_and_elapsed() {
        let s = render_line(
            1,
            "packages/linc/main.lx",
            "生成 C 代码",
            Duration::from_millis(1234),
        );
        assert!(s.contains('⠙'), "缺少旋转帧：{s}");
        assert!(!s.starts_with(' '), "进度行应顶格输出，不要缩进：{s}");
        assert!(
            s.contains("正在编译 packages/linc/main.lx"),
            "缺少目标：{s}"
        );
        assert!(s.contains("生成 C 代码"), "缺少阶段：{s}");
        assert!(s.contains("1.2s"), "缺少耗时：{s}");
        assert!(!s.contains('\n'), "进度行必须是单行：{s}");
    }

    #[test]
    fn long_label_keeps_tail_with_ellipsis() {
        let long = "/very/long/path/to/some/project/packages/linc/src/bin/linc.lx";
        let t = truncate_label(long, 24);
        assert_eq!(t.chars().count(), 24);
        assert!(t.starts_with('…'), "{t}");
        assert!(t.ends_with("bin/linc.lx"), "{t}");
        assert_eq!(truncate_label("short.lx", 24), "short.lx");
    }

    #[test]
    fn spinner_frames_cycle() {
        let a = render_line(0, "a.lx", "x", Duration::ZERO);
        let b = render_line(FRAMES.len(), "a.lx", "x", Duration::ZERO);
        assert_eq!(a, b, "帧下标应按 FRAMES.len() 循环");
        assert_eq!(
            render_line(0, "a.lx", "x", Duration::ZERO).contains("0.0s"),
            true
        );
    }
}
