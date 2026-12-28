//! `lx dev`：开发模式文件监视 + 增量构建 + 进程级热重启（M1）。
//!
//! 监视目标包及本地依赖源码，变化后防抖并增量构建：
//! - 依赖 `lxui` 的统一运行时应用：产出带版本号的热模块，由 lx-dev-host 窗口宿主持有
//!   窗口/事件循环/帧缓冲，构建成功事务式热切换并保留应用内存状态；构建失败保留旧实例；
//! - 普通程序：构建可执行文件并进程级重启；构建失败保留旧进程。

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime};

static INTERRUPTED: AtomicBool = AtomicBool::new(false);

#[cfg(unix)]
mod unix_sig {
    use super::INTERRUPTED;
    use std::sync::atomic::Ordering;

    const SIGINT: i32 = 2;
    const SIGTERM: i32 = 15;
    #[cfg(target_os = "macos")]
    type SigSet = u32;
    #[cfg(not(target_os = "macos"))]
    type SigSet = u64;
    #[cfg(target_os = "macos")]
    const SIG_UNBLOCK: i32 = 2;
    #[cfg(not(target_os = "macos"))]
    const SIG_UNBLOCK: i32 = 1;

    unsafe extern "C" {
        fn signal(sig: i32, handler: usize) -> usize;
        fn sigprocmask(how: i32, set: *const SigSet, old: *mut SigSet) -> i32;
    }
    extern "C" fn on_interrupt(_: i32) {
        INTERRUPTED.store(true, Ordering::SeqCst);
    }
    pub fn install() {
        unsafe {
            let h = on_interrupt as *const () as usize;
            signal(SIGINT, h);
            signal(SIGTERM, h);
            // 某些非交互 shell/任务环境会继承屏蔽掩码；解除后 SIGINT/SIGTERM 才能送达 handler。
            let mask: SigSet = (1 << (SIGINT - 1)) | (1 << (SIGTERM - 1));
            sigprocmask(SIG_UNBLOCK, &mask, std::ptr::null_mut());
        }
    }
}

#[cfg(not(unix))]
mod unix_sig {
    pub fn install() {}
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct DevSpec {
    entry: String,
    split: bool,
    locked: bool,
    target: Option<String>,
    sysroot: Option<String>,
    cc: Option<String>,
    prog_args: Vec<String>,
}

fn usage() -> &'static str {
    "\
lx dev [<文件|包目录>] [--split] [--locked] [--bin <名字>] [--target <os-arch>] [--sysroot <路径>] [--cc <编译器>] [-- <程序参数...>]

开发模式：监视目标与本地依赖源码，变化后增量构建。
依赖 lxui 统一运行时的应用走窗口热模块模式（状态保持、窗口不重建）；普通程序构建成功后重启运行中的进程。
构建失败只打印诊断并保留旧实例；Ctrl-C 统一回收。
选项与 `lx build`/`lx run` 同名参数一致；`--` 之后全部透传给被运行程序。
环境变量：LX_DEV_POLL_MS（轮询间隔，默认 80）、LX_DEV_DEBOUNCE_MS（防抖，默认 100）。
"
}

fn env_ms(name: &str, default: u64) -> Duration {
    let raw = std::env::var(name).unwrap_or_default();
    let ms = raw.trim().parse::<u64>().unwrap_or(default).clamp(5, 5000);
    Duration::from_millis(ms)
}

fn flush_out() {
    let _ = std::io::stdout().flush();
    let _ = std::io::stderr().flush();
}

fn log(msg: &str) {
    println!("[lx dev] {msg}");
    flush_out();
}

fn log_err(msg: &str) {
    eprintln!("[lx dev] {msg}");
    flush_out();
}

fn parse_dev_args(args: &[String]) -> Result<DevSpec, String> {
    let mut files: Vec<String> = Vec::new();
    let mut split = false;
    let mut locked = false;
    let mut bin: Option<String> = None;
    let mut target: Option<String> = None;
    let mut sysroot: Option<String> = None;
    let mut cc: Option<String> = None;
    let mut prog_args: Vec<String> = Vec::new();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--" => {
                prog_args.extend(args[i + 1..].iter().cloned());
                break;
            }
            "--split" => split = true,
            "--locked" => locked = true,
            "--target" | "--sysroot" | "--cc" => {
                let flag = args[i].as_str();
                i += 1;
                let Some(p) = args.get(i) else {
                    return Err(format!("`{flag}` 需要一个值"));
                };
                match flag {
                    "--target" => target = Some(p.clone()),
                    "--sysroot" => sysroot = Some(p.clone()),
                    _ => cc = Some(p.clone()),
                }
            }
            "--bin" => {
                i += 1;
                let Some(p) = args.get(i) else {
                    return Err("`--bin` 需要一个 [[bin]] 的名字".to_string());
                };
                bin = Some(p.clone());
            }
            other if other.starts_with('-') => {
                return Err(format!("未知选项 `{other}`"));
            }
            other
                if !files.is_empty()
                    && !crate::is_markdown(other)
                    && !other.ends_with(".lx")
                    && !Path::new(other).exists() =>
            {
                return Err(format!(
                    "`{other}` 既不是源文件也不是选项——要传给程序的参数请写在 `--` 之后（如 `lx dev x.lx -- {other}`）"
                ));
            }
            other => files.push(other.to_string()),
        }
        i += 1;
    }
    if files.len() > 1 {
        return Err("`lx dev` 一次只接受一个目标文件或包目录".to_string());
    }
    let entry = if let Some(p) = files.pop() {
        if bin.is_some() {
            return Err("`--bin` 只能在不给源文件时用；给了文件就以文件为准".to_string());
        }
        if Path::new(&p).is_dir() {
            let want = bin.take();
            let (entry, _) = crate::pick_entry_bin_in(&p, want.as_deref())?;
            entry
        } else {
            p
        }
    } else {
        let (p, _) = crate::pick_entry_bin(bin.as_deref())?;
        p
    };
    if crate::is_markdown(&entry) {
        return Err("`lx dev` 只接受 .lx 文件或包目录，不接受 Markdown 代码块".to_string());
    }
    Ok(DevSpec {
        entry,
        split,
        locked,
        target,
        sysroot,
        cc,
        prog_args,
    })
}

/// 适合触发开发重编的文件：源码、清单/锁文件、FFI C 源与头文件。
fn is_watched_file(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower == "lx.toml"
        || lower == "lx.lock"
        || lower == "lx.dsl.toml"
        || lower.ends_with(".lx")
        || lower.ends_with(".c")
        || lower.ends_with(".h")
        || lower.ends_with(".toml")
}

fn skip_watch_dir(name: &str) -> bool {
    name.starts_with('.') || matches!(name, "target" | "node_modules" | "build" | "dist")
}

fn collect_snapshot(
    dir: &Path,
    out: &mut BTreeMap<PathBuf, (u64, Option<SystemTime>)>,
    depth: usize,
) {
    if depth > 24 {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for ent in entries.flatten() {
        let path = ent.path();
        let Ok(ft) = ent.file_type() else { continue };
        if ft.is_symlink() {
            continue;
        }
        if ft.is_dir() {
            let name = ent.file_name().to_string_lossy().to_string();
            if !skip_watch_dir(&name) {
                collect_snapshot(&path, out, depth + 1);
            }
        } else if ft.is_file() {
            let name = ent.file_name().to_string_lossy().to_string();
            if !is_watched_file(&name) {
                continue;
            }
            if let Ok(meta) = ent.metadata() {
                out.insert(path, (meta.len(), meta.modified().ok()));
            }
        }
    }
}

fn canonical_dir(p: &Path) -> Option<PathBuf> {
    std::fs::canonicalize(p)
        .ok()
        .or_else(|| std::env::current_dir().ok().map(|cwd| cwd.join(p)))
}

/// 监视根目录：入口所在包 + 清单解析出的所有依赖包目录（含本地 path 依赖）。
/// 清单解析失败（正在编辑 lx.toml）时退回入口所在目录，确保下一次保存仍能触发重试。
fn watch_roots(entry: &str) -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = Vec::new();
    let mut push_root = |p: PathBuf| {
        if !roots.iter().any(|r| *r == p) {
            roots.push(p);
        }
    };
    let entry_path = Path::new(entry);
    if let Ok(graph) = crate::manifest::load_graph_with(entry, false) {
        for pkg in &graph.pkgs {
            if let Some(dir) = canonical_dir(Path::new(&pkg.dir)) {
                push_root(dir);
            }
        }
    }
    if let Some((root, _)) = crate::package_context(entry) {
        if let Some(dir) = canonical_dir(Path::new(&root)) {
            push_root(dir);
        }
    }
    if let Some(parent) = entry_path.parent() {
        let dir = if parent.as_os_str().is_empty() {
            Path::new(".")
        } else {
            parent
        };
        if let Some(dir) = canonical_dir(dir) {
            push_root(dir);
        }
    }
    roots
}

fn snapshot_roots(roots: &[PathBuf]) -> BTreeMap<PathBuf, (u64, Option<SystemTime>)> {
    let mut snap = BTreeMap::new();
    for root in roots {
        collect_snapshot(root, &mut snap, 0);
    }
    snap
}

fn build_dev_exe(spec: &DevSpec, exe: &Path) -> bool {
    let mut args: Vec<String> = vec![
        "build".to_string(),
        spec.entry.clone(),
        "-o".to_string(),
        exe.to_string_lossy().to_string(),
    ];
    if spec.split {
        args.push("--split".to_string());
    }
    if spec.locked {
        args.push("--locked".to_string());
    }
    if let Some(t) = &spec.target {
        args.push("--target".to_string());
        args.push(t.clone());
    }
    if let Some(s) = &spec.sysroot {
        args.push("--sysroot".to_string());
        args.push(s.clone());
    }
    if let Some(c) = &spec.cc {
        args.push("--cc".to_string());
        args.push(c.clone());
    }
    let exe_path = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("lx"));
    match Command::new(exe_path)
        .args(&args)
        .stdin(Stdio::null())
        .status()
    {
        Ok(status) => status.success(),
        Err(e) => {
            log_err(&format!("无法启动构建子进程: {e}"));
            false
        }
    }
}

/// 目标包（含本地 path 依赖）是否使用 lxui 统一运行时：用于自动选择热模块窗口宿主模式。
fn uses_lxui(entry: &str) -> bool {
    if let Ok(graph) = crate::manifest::load_graph_with(entry, false) {
        for pkg in &graph.pkgs {
            if pkg.name == "lxui" {
                return true;
            }
        }
    }
    false
}

fn build_dev_module(spec: &DevSpec, out: &Path) -> bool {
    let mut args: Vec<String> = vec![
        "build".to_string(),
        spec.entry.clone(),
        "--dev-module".to_string(),
        "-o".to_string(),
        out.to_string_lossy().to_string(),
    ];
    if spec.split {
        args.push("--split".to_string());
    }
    if spec.locked {
        args.push("--locked".to_string());
    }
    if let Some(t) = &spec.target {
        args.push("--target".to_string());
        args.push(t.clone());
    }
    if let Some(s) = &spec.sysroot {
        args.push("--sysroot".to_string());
        args.push(s.clone());
    }
    if let Some(c) = &spec.cc {
        args.push("--cc".to_string());
        args.push(c.clone());
    }
    let exe_path = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("lx"));
    // 热模块构建暂关闭前端缓存：当前前端缓存复用 `#[derive(Hot)]` 根状态所在文件时，
    // 改动后二次构建会在派生代码上误报 LX0308；关闭后每次按源码重解析，保证热切换可靠。
    match Command::new(exe_path)
        .args(&args)
        .env("LX_NO_FRONTEND_CACHE", "1")
        .stdin(Stdio::null())
        .status()
    {
        Ok(status) => status.success(),
        Err(e) => {
            log_err(&format!("无法启动热模块构建子进程: {e}"));
            false
        }
    }
}

/// 热模块窗口模式：后台线程监视并构建带版本号的热模块，主线程运行窗口宿主；
/// 每次构建成功通过通道把新模块路径交给宿主事务式 `handoff`，窗口与内存状态保持。
fn run_hot(spec: &DevSpec, poll: Duration, debounce: Duration, temp_dir: &Path) -> u8 {
    use std::sync::mpsc;
    let (tx, rx) = mpsc::channel::<PathBuf>();
    let spec_bg = spec.clone();
    let temp_bg = temp_dir.to_path_buf();
    let roots = watch_roots(&spec.entry);
    let snap = snapshot_roots(&roots);
    let title = Path::new(&spec.entry)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("lxui")
        .to_string();
    log(&format!(
        "hot module mode (lxui unified runtime): watching {} ({} files)",
        spec.entry,
        snap.len()
    ));
    let builder = std::thread::Builder::new()
        .name("lx-dev-watch".to_string())
        .spawn(move || {
            let mut roots = roots;
            let mut snap = snap;
            let mut need_build = true;
            let mut pending_change: Option<Instant> = None;
            let mut build_ok_once = false;
            let mut seq: u32 = 0;
            loop {
                if INTERRUPTED.load(Ordering::SeqCst) {
                    break;
                }
                let current = snapshot_roots(&roots);
                if current != snap {
                    snap = current;
                    pending_change = Some(Instant::now());
                }
                let should_build = need_build
                    || pending_change
                        .map(|t| t.elapsed() >= debounce)
                        .unwrap_or(false);
                if should_build {
                    need_build = false;
                    pending_change = None;
                    log("change detected, rebuilding hot module");
                    let t0 = Instant::now();
                    seq += 1;
                    let out =
                        temp_bg.join(format!("hot-{seq}.{}", std::env::consts::DLL_EXTENSION));
                    let ok = build_dev_module(&spec_bg, &out);
                    roots = watch_roots(&spec_bg.entry);
                    snap = snapshot_roots(&roots);
                    if ok {
                        log(&format!(
                            "built hot module in {} ms",
                            t0.elapsed().as_millis()
                        ));
                        if tx.send(out).is_err() {
                            break;
                        }
                        build_ok_once = true;
                    } else if build_ok_once {
                        log_err("build failed, keeping previous instance");
                    } else {
                        log_err("build failed, waiting for changes");
                    }
                }
                std::thread::sleep(poll);
            }
        })
        .expect("无法启动 lx-dev 监视线程");

    let mut host: Option<lx_dev_host::HotWindowHost> = None;
    let mut next_path: Option<PathBuf> = None;
    loop {
        if INTERRUPTED.load(Ordering::SeqCst) {
            break;
        }
        loop {
            match rx.try_recv() {
                Ok(p) => next_path = Some(p),
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => break,
            }
        }
        if host.is_none() {
            if next_path.is_none() {
                match rx.recv_timeout(Duration::from_millis(50)) {
                    Ok(p) => next_path = Some(p),
                    Err(mpsc::RecvTimeoutError::Timeout) => continue,
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                }
            }
            if let Some(p) = next_path.take() {
                log("opening window host");
                match lx_dev_host::HotWindowHost::open_preferred(&p, &title, 800, 600) {
                    Ok(h) => {
                        log(&format!(
                            "window host started ({}, {}x{})",
                            p.display(),
                            h.width(),
                            h.height()
                        ));
                        host = Some(h);
                    }
                    Err(e) => {
                        log_err(&format!("热模块窗口宿主启动失败: {e}"));
                    }
                }
            }
        } else {
            if let Some(p) = next_path.take() {
                if let Some(h) = host.as_mut() {
                    match h.handoff(&p) {
                        Ok(()) => log(&format!("reloaded ({})", p.display())),
                        Err(e) => log_err(&format!("热切换失败，保留旧模块: {e}")),
                    }
                }
            }
            if let Some(h) = host.as_mut() {
                match h.pump_once(16) {
                    Ok(true) => break,
                    Ok(false) => {}
                    Err(e) => {
                        log_err(&format!("窗口宿主运行失败: {e}"));
                        break;
                    }
                }
            }
        }
    }
    drop(host);
    INTERRUPTED.store(true, Ordering::SeqCst);
    let _ = builder.join();
    log("stopped");
    0
}

fn spawn_child(exe: &Path, spec: &DevSpec) -> Result<Child, String> {
    let mut cmd = Command::new(exe);
    cmd.args(&spec.prog_args);
    if let Some(root) = crate::package_context(&spec.entry).map(|(r, _)| r) {
        cmd.env("LX_PACKAGE_ROOT", root);
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    cmd.spawn()
        .map_err(|e| format!("无法启动 `{}`: {e}", exe.display()))
}

fn wait_child_timeout(child: &mut Child, timeout: Duration) -> bool {
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => return true,
            Ok(None) => {
                if start.elapsed() >= timeout {
                    return false;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(_) => return true,
        }
    }
}

fn stop_child(child: &mut Child) {
    #[cfg(unix)]
    {
        const SIGTERM: i32 = 15;
        const SIGKILL: i32 = 9;
        unsafe extern "C" {
            fn kill(pid: i32, sig: i32) -> i32;
        }
        let pid = child.id() as i32;
        // 独立进程组（pgid = child pid）：先 SIGTERM 整个组，让子进程也能优雅收尾，
        // 超时后 SIGKILL 兜底，避免 Linc 的终端/LSP 子进程变成孤儿。
        unsafe {
            kill(-pid, SIGTERM);
        }
        if !wait_child_timeout(child, Duration::from_millis(1200)) {
            unsafe {
                kill(-pid, SIGKILL);
            }
            let _ = child.wait();
        } else {
            // 组长已退出时组内可能还有孙进程，再补一次 SIGKILL 清理整组（ESRCH 无害）。
            unsafe {
                kill(-pid, SIGKILL);
            }
        }
    }
    #[cfg(not(unix))]
    {
        let _ = child.kill();
        let _ = child.wait();
    }
}

struct TempDevDir(PathBuf);
impl Drop for TempDevDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn describe_status(status: &std::process::ExitStatus) -> String {
    match status.code() {
        Some(c) => format!("退出码 {c}"),
        None => "被信号终止".to_string(),
    }
}

pub fn run(args: &[String]) -> u8 {
    if args.iter().any(|a| a == "--help" || a == "-h") {
        print!("{}", usage());
        return 0;
    }
    let spec = match parse_dev_args(args) {
        Ok(s) => s,
        Err(msg) => {
            eprintln!("error: {msg}");
            return 2;
        }
    };
    crate::sweep_stale_temp_exes();
    unix_sig::install();
    let poll = env_ms("LX_DEV_POLL_MS", 80);
    let debounce = env_ms("LX_DEV_DEBOUNCE_MS", 100);

    let temp_dir = std::env::temp_dir().join(format!("lx-dev-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&temp_dir);
    if let Err(e) = std::fs::create_dir_all(&temp_dir) {
        eprintln!("error: 无法创建开发产物目录 `{}`: {e}", temp_dir.display());
        return 1;
    }
    let _temp_guard = TempDevDir(temp_dir.clone());
    if uses_lxui(&spec.entry) && lx_dev_host::window_supported() {
        return run_hot(&spec, poll, debounce, &temp_dir);
    }
    let stem = Path::new(&spec.entry)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("dev");
    let exe = temp_dir.join(format!("dev-{stem}{}", std::env::consts::EXE_SUFFIX));

    let mut roots = watch_roots(&spec.entry);
    let mut snap = snapshot_roots(&roots);
    log(&format!("watching {} ({} files)", spec.entry, snap.len()));

    let mut child: Option<Child> = None;
    let mut need_build = true;
    let mut pending_change: Option<Instant> = None;
    let mut build_ok_once = false;
    let mut restarts: u32 = 0;

    loop {
        if INTERRUPTED.load(Ordering::SeqCst) {
            break;
        }
        // 监视快照变化，进入防抖窗口。
        let current = snapshot_roots(&roots);
        if current != snap {
            snap = current;
            pending_change = Some(Instant::now());
        }

        let should_build = need_build
            || pending_change
                .map(|t| t.elapsed() >= debounce)
                .unwrap_or(false);

        if should_build {
            need_build = false;
            pending_change = None;
            log("change detected, rebuilding");
            let t0 = Instant::now();
            let ok = build_dev_exe(&spec, &exe);
            // 构建可能更新 lx.lock 或改变依赖；重建后刷新监视根与基线，避免构建副作用自触发。
            roots = watch_roots(&spec.entry);
            snap = snapshot_roots(&roots);
            if ok {
                log(&format!("built in {} ms", t0.elapsed().as_millis()));
                if let Some(mut c) = child.take() {
                    stop_child(&mut c);
                    restarts += 1;
                    log(&format!("restart #{restarts}"));
                }
                match spawn_child(&exe, &spec) {
                    Ok(c) => {
                        log(&format!("started pid {}", c.id()));
                        child = Some(c);
                        build_ok_once = true;
                    }
                    Err(msg) => {
                        log_err(&msg);
                    }
                }
            } else if build_ok_once || child.is_some() {
                log_err("build failed, keeping previous instance");
            } else {
                log_err("build failed, waiting for changes");
            }
        }

        if let Some(c) = child.as_mut() {
            match c.try_wait() {
                Ok(Some(status)) => {
                    log(&format!("process exited ({})", describe_status(&status)));
                    child = None;
                }
                Ok(None) => {}
                Err(e) => {
                    log_err(&format!("等待子进程失败: {e}"));
                    let _ = c.kill();
                    let _ = c.wait();
                    child = None;
                }
            }
        }

        std::thread::sleep(poll);
    }

    if let Some(mut c) = child.take() {
        stop_child(&mut c);
    }
    log("stopped");
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn watched_file_filter_matches_sources_and_configs() {
        assert!(is_watched_file("main.lx"));
        assert!(is_watched_file("lx.toml"));
        assert!(is_watched_file("lx.lock"));
        assert!(is_watched_file("lx.dsl.toml"));
        assert!(is_watched_file("platform.c"));
        assert!(is_watched_file("runtime.h"));
        assert!(!is_watched_file("README.md"));
        assert!(!is_watched_file("app.png"));
    }

    #[test]
    fn skip_watch_dir_ignores_build_and_hidden_dirs() {
        assert!(skip_watch_dir(".git"));
        assert!(skip_watch_dir("target"));
        assert!(skip_watch_dir("node_modules"));
        assert!(!skip_watch_dir("src"));
        assert!(!skip_watch_dir("packages"));
    }

    #[test]
    fn parse_dev_args_rejects_multiple_files() {
        let args = vec!["a.lx".to_string(), "b.lx".to_string()];
        assert!(parse_dev_args(&args).is_err());
    }
}
