//! `lx dev`（M1 通用开发循环）集成回归。
//!
//! 覆盖：
//! - 用法/参数错误（`--help`、多目标、未知选项、Markdown 拒绝）
//! - 修改源码触发防抖重建并替换旧进程
//! - 编译失败保留旧进程，修复后恢复重启
//! - 快速退出程序不循环重启，等下一次文件变化
//! - 本地 path 依赖变化同样触发重编
//! - SIGINT 回收开发进程和其启动的程序
#![cfg(unix)]

use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

unsafe extern "C" {
    fn kill(pid: i32, sig: i32) -> i32;
}
const SIGINT: i32 = 2;
const SIGKILL: i32 = 9;

fn lx_bin() -> &'static str {
    env!("CARGO_BIN_EXE_lx")
}

fn run_lx(args: &[&str]) -> std::process::Output {
    Command::new(lx_bin())
        .args(args)
        .output()
        .expect("启动 lx 失败")
}

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
}

fn unique_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("lx-dev-cli-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn pid_alive(pid: u32) -> bool {
    unsafe { kill(pid as i32, 0) == 0 }
}

fn sleeper_src(marker: &Path, value_expr: &str) -> String {
    format!(
        "use core::file::File\n\nasync fn main() raise str {{\n    let mut f = File::create(\"{}\")\n    let data = {value_expr}.to_bytes()\n    f.write(&data[..])\n    let _ = f.close()\n    let _ = sleep(60000).await\n}}\n",
        marker.display()
    )
}

fn read_log(path: &Path) -> String {
    let mut s = String::new();
    if let Ok(mut f) = std::fs::File::open(path) {
        let _ = f.read_to_string(&mut s);
    }
    s
}

fn started_pids(log: &str) -> Vec<u32> {
    log.lines()
        .filter_map(|line| line.strip_prefix("[lx dev] started pid "))
        .filter_map(|s| s.trim().parse::<u32>().ok())
        .collect()
}

fn wait_for_log(path: &Path, what: &str, pred: impl Fn(&str) -> bool, timeout: Duration) -> String {
    let start = Instant::now();
    loop {
        let log = read_log(path);
        if pred(&log) {
            return log;
        }
        if start.elapsed() >= timeout {
            panic!("等待 `{what}` 超时，日志：\n{log}");
        }
        std::thread::sleep(Duration::from_millis(25));
    }
}

fn wait_for_marker(path: &Path, expected: &str, timeout: Duration) {
    let start = Instant::now();
    loop {
        if let Ok(got) = std::fs::read_to_string(path) {
            if got == expected {
                return;
            }
        }
        if start.elapsed() >= timeout {
            let got = std::fs::read_to_string(path).unwrap_or_else(|_| "<缺失>".to_string());
            panic!("等待标记文件为 `{expected}` 超时，实际 `{got}`");
        }
        std::thread::sleep(Duration::from_millis(25));
    }
}

struct DevRun {
    child: Child,
    log_path: PathBuf,
    root: PathBuf,
    exited: Option<std::process::ExitStatus>,
    pids: Vec<u32>,
}

impl DevRun {
    fn start(root: PathBuf, target: &Path) -> DevRun {
        let log_path = root.join("dev.log");
        let out = std::fs::File::create(&log_path).unwrap();
        let err = out.try_clone().unwrap();
        let child = Command::new(lx_bin())
            .arg("dev")
            .arg(target)
            .current_dir(&root)
            .env("LX_DEV_POLL_MS", "20")
            .env("LX_DEV_DEBOUNCE_MS", "30")
            .stdin(Stdio::null())
            .stdout(Stdio::from(out))
            .stderr(Stdio::from(err))
            .spawn()
            .expect("启动 lx dev 失败");
        DevRun {
            child,
            log_path,
            root,
            exited: None,
            pids: Vec::new(),
        }
    }

    fn log(&self) -> String {
        read_log(&self.log_path)
    }

    fn wait_log(&self, what: &str, pred: impl Fn(&str) -> bool, timeout: Duration) -> String {
        wait_for_log(&self.log_path, what, pred, timeout)
    }

    fn stop(mut self) -> (std::process::ExitStatus, String) {
        if self.exited.is_none() {
            unsafe {
                kill(self.child.id() as i32, SIGINT);
            }
            let start = Instant::now();
            loop {
                match self.child.try_wait() {
                    Ok(Some(st)) => {
                        self.exited = Some(st);
                        break;
                    }
                    Ok(None) if start.elapsed() < Duration::from_secs(4) => {
                        std::thread::sleep(Duration::from_millis(25));
                    }
                    _ => {
                        let _ = self.child.kill();
                        let _ = self.child.wait();
                        panic!("lx dev 未在 SIGINT 后及时退出，日志：\n{}", self.log());
                    }
                }
            }
        }
        let log = self.log();
        (self.exited.take().unwrap(), log)
    }
}

impl Drop for DevRun {
    fn drop(&mut self) {
        if self.exited.is_none() {
            unsafe {
                kill(self.child.id() as i32, SIGINT);
            }
            let start = Instant::now();
            while start.elapsed() < Duration::from_secs(2) {
                if let Ok(Some(st)) = self.child.try_wait() {
                    self.exited = Some(st);
                    break;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            if self.exited.is_none() {
                let _ = self.child.kill();
                let _ = self.child.wait();
            }
        }
        for pid in &self.pids {
            unsafe {
                kill(*pid as i32, SIGKILL);
            }
        }
        if let Ok(rest) = read_tail(&self.log_path) {
            for pid in started_pids(&rest) {
                unsafe {
                    kill(pid as i32, SIGKILL);
                }
            }
        }
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn read_tail(path: &Path) -> std::io::Result<String> {
    let mut f = std::fs::File::open(path)?;
    f.seek(SeekFrom::Start(0))?;
    let mut s = String::new();
    f.read_to_string(&mut s)?;
    Ok(s)
}

#[test]
fn dev_help_and_usage_errors() {
    let out = run_lx(&["dev", "--help"]);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "stdout:\n{stdout}");
    assert!(
        stdout.contains("lx dev [<文件|包目录>]"),
        "help 缺少用法：{stdout}"
    );
    assert!(
        stdout.contains("LX_DEV_POLL_MS"),
        "help 缺少轮询说明：{stdout}"
    );

    let out = run_lx(&["dev", "a.lx", "b.lx"]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(2), "stderr:\n{stderr}");
    assert!(stderr.contains("一次只接受一个目标"), "诊断不对：{stderr}");

    let out = run_lx(&["dev", "--bogus"]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(2), "stderr:\n{stderr}");
    assert!(stderr.contains("未知选项"), "诊断不对：{stderr}");

    let md = repo_root().join("docs/tutorial/01.introduce.md");
    let out = run_lx(&["dev", md.to_str().unwrap()]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(2), "stderr:\n{stderr}");
    assert!(stderr.contains("不接受 Markdown"), "诊断不对：{stderr}");
}

#[test]
fn dev_reloads_on_change_and_keeps_old_on_build_failure() {
    let root = unique_dir("reload");
    let marker = root.join("marker");
    let src = root.join("main.lx");
    std::fs::write(&src, sleeper_src(&marker, "\"v1\"")).unwrap();

    let dev = DevRun::start(root.clone(), &src);
    let log = dev.wait_log(
        "首次启动",
        |l| started_pids(l).len() == 1,
        Duration::from_secs(15),
    );
    let pid1 = started_pids(&log)[0];
    wait_for_marker(&marker, "v1", Duration::from_secs(5));

    // 故意写坏：构建失败，旧实例继续运行。
    std::fs::write(&src, "fn main( {\n").unwrap();
    let log = dev.wait_log(
        "编译失败保留旧实例",
        |l| l.contains("[lx dev] build failed, keeping previous instance"),
        Duration::from_secs(10),
    );
    assert_eq!(started_pids(&log).len(), 1, "失败构建不应重启：\n{log}");
    assert!(pid_alive(pid1), "旧进程不应被停掉：\n{log}");
    assert_eq!(std::fs::read_to_string(&marker).unwrap(), "v1");

    // 修复为 v2：应停掉旧实例并启动新实例。
    std::fs::write(&src, sleeper_src(&marker, "\"v2\"")).unwrap();
    let log = dev.wait_log(
        "修复后重启",
        |l| started_pids(l).len() == 2,
        Duration::from_secs(15),
    );
    let pids = started_pids(&log);
    let pid2 = pids[1];
    assert_ne!(pid1, pid2, "重启后 PID 应变化：\n{log}");
    wait_for_marker(&marker, "v2", Duration::from_secs(5));
    assert!(!pid_alive(pid1), "旧进程应在重启前被回收：\n{log}");
    assert!(pid_alive(pid2), "新进程应存活：\n{log}");

    let (status, log) = dev.stop();
    assert!(status.success(), "Ctrl-C 后应正常退出：\n{log}");
    assert!(
        log.contains("[lx dev] stopped"),
        "日志缺少 stopped：\n{log}"
    );
    assert!(!pid_alive(pid2), "退出后子进程应被回收：\n{log}");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn dev_fast_exit_waits_for_next_change() {
    let root = unique_dir("fastexit");
    let src = root.join("main.lx");
    std::fs::write(&src, "fn main() {\n    println(\"once\")\n}\n").unwrap();

    let dev = DevRun::start(root.clone(), &src);
    let log = dev.wait_log(
        "快速退出",
        |l| l.contains("[lx dev] process exited"),
        Duration::from_secs(15),
    );
    std::thread::sleep(Duration::from_millis(500));
    let log2 = dev.log();
    assert_eq!(
        started_pids(&log2).len(),
        1,
        "快速退出后不应自动循环重启：\n{log2}\n首次日志：\n{log}"
    );
    let (status, log) = dev.stop();
    assert!(status.success(), "Ctrl-C 后应正常退出：\n{log}");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn dev_watches_local_path_dependency() {
    let root = unique_dir("pathdep");
    let helper = root.join("devhelper");
    let app = root.join("devapp");
    std::fs::create_dir_all(&helper).unwrap();
    std::fs::create_dir_all(&app).unwrap();
    std::fs::write(
        helper.join("lx.toml"),
        "[package]\nname = \"devhelper\"\nversion = \"0.1.0\"\nkind = \"lib\"\n\n[lib]\npath = \"lib.lx\"\n",
    )
    .unwrap();
    let helper_lib = helper.join("lib.lx");
    std::fs::write(&helper_lib, "pub fn label(): str {\n    \"dep-v1\"\n}\n").unwrap();
    std::fs::write(
        app.join("lx.toml"),
        "[package]\nname = \"devapp\"\nversion = \"0.1.0\"\n\n[[bin]]\nname = \"devapp\"\npath = \"main.lx\"\n\n[deps]\ndevhelper = { path = \"../devhelper\" }\n",
    )
    .unwrap();
    let marker = root.join("marker");
    let main_src = format!(
        "use core::file::File\nuse devhelper::label\n\nasync fn main() raise str {{\n    let mut f = File::create(\"{}\")\n    let data = label().to_bytes()\n    f.write(&data[..])\n    let _ = f.close()\n    let _ = sleep(60000).await\n}}\n",
        marker.display()
    );
    std::fs::write(app.join("main.lx"), main_src).unwrap();

    // 传包目录，同时覆盖目录入口解析与路径依赖监视。
    let dev = DevRun::start(root.clone(), &app);
    let log = dev.wait_log(
        "首次启动",
        |l| started_pids(l).len() == 1,
        Duration::from_secs(20),
    );
    let pid1 = started_pids(&log)[0];
    wait_for_marker(&marker, "dep-v1", Duration::from_secs(5));

    std::fs::write(&helper_lib, "pub fn label(): str {\n    \"dep-v2\"\n}\n").unwrap();
    let log = dev.wait_log(
        "依赖修改重启",
        |l| started_pids(l).len() == 2,
        Duration::from_secs(20),
    );
    let pid2 = started_pids(&log)[1];
    assert_ne!(pid1, pid2);
    wait_for_marker(&marker, "dep-v2", Duration::from_secs(5));
    assert!(!pid_alive(pid1), "旧进程应被回收：\n{log}");

    let (status, log) = dev.stop();
    assert!(status.success(), "Ctrl-C 后应正常退出：\n{log}");
    assert!(!pid_alive(pid2), "退出后子进程应被回收：\n{log}");
    let _ = std::fs::remove_dir_all(&root);
}
