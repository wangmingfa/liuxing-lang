//! GC 循环回边安全点回归（设计稿 §3 阶段 1）。
//!
//! 多线程下纯计算循环不含任何分配/运行时调用，若回边没有安全点，回收线程请求
//! 停世后会一直等不到该线程停车，STW 卡死。这里用「worker 跑长纯计算循环 +
//! 主线程制造堆压力」在 `LX_RUN_TIMEOUT` 内验证能正常结束。

use std::path::PathBuf;
use std::process::Command;

fn temp_dir(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("lx-gc-safepoint-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).expect("建临时目录失败");
    d
}

fn run_entry(entry: &PathBuf, envs: &[(&str, &str)]) -> (bool, String, String) {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_lx"));
    cmd.arg("run").arg(entry);
    for (k, v) in envs {
        cmd.env(k, v);
    }
    let out = cmd.output().expect("启动 lx 失败");
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n"),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

#[test]
fn pure_compute_loop_responds_to_stw() {
    let dir = temp_dir("compute");
    let p = dir.join("m.lx");
    std::fs::write(
        &p,
        "fn spin(n: i64): i64 {\n\
    let mut s = 0_i64\n\
    let mut i = 0_i64\n\
    while i < n {\n\
        s += i\n\
        i += 1\n\
    }\n\
    s\n\
}\n\
fn main() {\n\
    let h = spawn_thread {\n\
        spin(300_000_000_i64)\n\
    }\n\
    let mut sink = 0_i64\n\
    let mut j = 0_i64\n\
    while j < 80_000 {\n\
        let s = \"gc_\" + to_string(j)\n\
        sink += s.len() as i64\n\
        j += 1\n\
    }\n\
    println(h.await > 0)\n\
    println(sink > 0)\n\
}\n",
    )
    .expect("写临时文件失败");
    let (ok, stdout, stderr) =
        run_entry(&p, &[("LX_GC_THRESHOLD", "8192"), ("LX_RUN_TIMEOUT", "20")]);
    let _ = std::fs::remove_dir_all(&dir);
    assert!(ok, "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert_eq!(stdout, "true\ntrue\n");
}

#[test]
fn vec_push_fast_path_loop_responds_to_stw() {
    let dir = temp_dir("push");
    let p = dir.join("m.lx");
    std::fs::write(
        &p,
        "fn fill(n: i64): i64 {\n\
    let mut v: Vec<i64> = Vec::new()\n\
    let mut i = 0_i64\n\
    while i < n {\n\
        v.push(i)\n\
        i += 1\n\
    }\n\
    v.len() as i64\n\
}\n\
fn main() {\n\
    let h = spawn_thread {\n\
        fill(200_000_000_i64)\n\
    }\n\
    let mut sink = 0_i64\n\
    let mut j = 0_i64\n\
    while j < 80_000 {\n\
        let s = \"gc_\" + to_string(j)\n\
        sink += s.len() as i64\n\
        j += 1\n\
    }\n\
    println(h.await > 0)\n\
    println(sink > 0)\n\
}\n",
    )
    .expect("写临时文件失败");
    let (ok, stdout, stderr) =
        run_entry(&p, &[("LX_GC_THRESHOLD", "8192"), ("LX_RUN_TIMEOUT", "20")]);
    let _ = std::fs::remove_dir_all(&dir);
    assert!(ok, "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert_eq!(stdout, "true\ntrue\n");
}

#[test]
fn loop_safepoint_preserves_single_thread_gc() {
    let dir = temp_dir("single");
    let p = dir.join("s.lx");
    std::fs::write(
        &p,
        "fn main() {\n\
    let mut keep: Vec<str> = Vec::new()\n\
    let mut i = 0_i64\n\
    while i < 200 {\n\
        keep.push(\"k_\" + to_string(i))\n\
        i += 1\n\
    }\n\
    let mut bad = 0_i64\n\
    let mut j: usize = 0\n\
    while j < keep.len() {\n\
        if keep[j] != \"k_\" + to_string(j as i64) { bad += 1 }\n\
        j += 1\n\
    }\n\
    println(bad)\n\
}\n",
    )
    .expect("写临时文件失败");
    let (ok, stdout, stderr) = run_entry(&p, &[("LX_GC_THRESHOLD", "1")]);
    let _ = std::fs::remove_dir_all(&dir);
    assert!(ok, "stderr:\n{stderr}");
    assert_eq!(stdout, "0\n");
}
