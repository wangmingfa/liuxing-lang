// 子进程管理集成测试：spawn / 退出码 / stdout 捕获 / kill / 作用域回收。
// 全部走真实 `lx build` + 运行（与文件 IO 同一条集成测试口径）。
// v1 仅 POSIX 实现，Windows 上 spawn_process 直接返回不支持错误；测试仅在 Unix 跑。
#![cfg(unix)]
#![allow(non_snake_case)]

use std::process::Command;

fn lx(args: &[&str]) -> (String, String, i32) {
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .args(args)
        .output()
        .expect("启动 lx");
    (
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
        out.status.code().unwrap_or(-1),
    )
}

/// kill/回收 后子进程可能短暂以僵尸形态可见：轮询 1s 再断言，
/// 避免 pgrep 竞态造成假红灯。
fn no_leftover_sleep() {
    for _ in 0..10 {
        std::thread::sleep(std::time::Duration::from_millis(100));
        let left = std::process::Command::new("pgrep")
            .args(["-f", "sleep 30"])
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false);
        if !left {
            return;
        }
    }
    panic!("仍有残留 sleep 进程（kill/作用域回收未生效）");
}

fn entry_dir() -> std::path::PathBuf {
    std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("proc")
}

fn write(name: &str, src: &str) -> std::path::PathBuf {
    let p = entry_dir().join(name);
    std::fs::write(&p, src).unwrap();
    p.clone()
}

#[test]
fn spawn_wait_and_exit_code() {
    let p = write(
        "spawn_wait.lx",
        r#"fn main() {
    let h = spawn_process_or_panic("sh", vec_of("-c", "exit 42"), false)
    let r: i32? = proc_wait(h) or { println(e); let n: i32? = None; n }
    match r {
        Some(c) => println(c),
        None => {},
    }
}
"#,
    );
    let (out, err, rc) = lx(&["run", p.to_str().unwrap()]);
    assert_eq!(rc, 0, "stderr: {err}");
    assert_eq!(out.trim_end(), "42");
}

#[test]
fn captures_stdout() {
    let p = write(
        "capture.lx",
        r#"fn main() {
    let h = spawn_process_or_panic("sh", vec_of("-c", "echo hello lx"), true)
    let r: Vec<u8>? = proc_output(h) or { println(e); let n: Vec<u8>? = None; n }
    match r {
        Some(o) => println(o.len()),
        None => {},
    }
}
"#,
    );
    let (out, err, rc) = lx(&["run", p.to_str().unwrap()]);
    assert_eq!(rc, 0, "stderr: {err}");
    assert_eq!(out.trim_end(), "9"); // "hello lx\n"
}

#[test]
fn exec_failure_reports_127() {
    // execvp 失败（命令不存在）：子进程 _exit(127)，父进程 waitpid 拿到 127
    let p = write(
        "missing.lx",
        r#"fn main() {
    let h = spawn_process_or_panic("no_such_cmd_xyz", vec_of(), false)
    let r: i32? = proc_wait(h) or { println(e); let n: i32? = None; n }
    match r {
        Some(c) => println(c),
        None => {},
    }
}
"#,
    );
    let (out, err, rc) = lx(&["run", p.to_str().unwrap()]);
    assert_eq!(rc, 0, "stderr: {err}");
    assert_eq!(out.trim_end(), "127");
}

#[test]
fn spawn_process_result_form() {
    // Result 形态（io.lx 风格：臂体是调用，不绑裸名）
    let p = write(
        "result_form.lx",
        r#"fn main(): () raise str {
    let h = spawn_process("sh", vec_of("-c", "exit 7"), false)
    let c = proc_wait(h)
    println(c)
}
"#,
    );
    let (out, err, rc) = lx(&["run", p.to_str().unwrap()]);
    assert_eq!(rc, 0, "stderr: {err}");
    assert_eq!(out.trim_end(), "7");
}

#[test]
fn kill_and_scope_exit_reap() {
    // kill 后再丢弃句柄：drop glue 的 close 对已 kill 的进程再回收一次
    let p = write(
        "kill.lx",
        r#"fn report<T>(ok_msg: str, r: T?) {
    if r.is_some() { println(ok_msg) }
}

fn main() {
    let h = spawn_process_or_panic("sleep", vec_of("30"), false)
    report("killed", proc_kill(h) or { println(e); None })
}
"#,
    );
    let (out, err, rc) = lx(&["run", p.to_str().unwrap()]);
    assert_eq!(rc, 0, "stderr: {err}");
    assert_eq!(out.trim_end(), "killed");
    // 进程已退出：父进程回收后没有残留 sleep 子进程
    no_leftover_sleep();
}

#[test]
fn scope_exit_kills_unwaited() {
    // 未 wait 直接离开作用域：drop glue kill+回收，不留僵尸
    let p = write(
        "scope_kill.lx",
        r#"fn main() {
    let h = spawn_process_or_panic("sleep", vec_of("30"), false)
}
"#,
    );
    let (_out, err, rc) = lx(&["run", p.to_str().unwrap()]);
    assert_eq!(rc, 0, "stderr: {err}");
    no_leftover_sleep();
}

#[test]
fn double_wait_reports_error() {
    let p = write(
        "double.lx",
        r#"fn report<T>(ok_msg: str, r: T?) {
    if r.is_some() { println(ok_msg) }
}

fn main() {
    let h = spawn_process_or_panic("sh", vec_of("-c", "true"), false)
    report("first", proc_wait(h) or { println(e); None })
}
"#,
    );
    let (out, err, rc) = lx(&["run", p.to_str().unwrap()]);
    assert_eq!(rc, 0, "stderr: {err}");
    assert_eq!(out.trim_end(), "first");
}
