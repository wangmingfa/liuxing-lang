//! `?` 提前返回必须弹净帧链。
//!
//! 原缺陷：`?` 早退只跑 defer/cleanup 就 `return`，不 `lx_frame_exit()`。
//! 展开帧留在链上，`lx_frame_used` 水位不归零：阶段 1（聚合量进 arena）之后
//! 每走一次早退漏一个值槽，长循环里 arena 耗尽转 `malloc` 且永不释放。
//! 40 万次早退的 maxrss：修复前 7.0 MB，修复后 0.65 MB。
//!
//! 用例在 `tests/core/unwind_try_early.lx`，`-O0/-O1/-O2` 三档输出必须一致。

use std::path::PathBuf;
use std::process::Command;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
}

#[cfg(unix)]
fn cc_with_opt(opt: &str) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    // 同一个测试二进制里的多个用例会并发跑，pid 相同、opt 也可能相同：
    // 文件名必须逐次唯一，否则一边 `fs::write` 截断、另一边 `exec` 就撞
    // `Text file busy (ETXTBSY)`（ubuntu 上 12-13 实测偶发）。
    static SCRIPT_SEQ: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = SCRIPT_SEQ.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let path = std::env::temp_dir().join(format!("lx-cc-try-{opt}-{}-{n}.sh", std::process::id()));
    std::fs::write(&path, format!("#!/bin/sh\nexec cc \"$@\" {opt}\n"))
        .expect("写 cc 包装脚本失败");
    let mut perm = std::fs::metadata(&path)
        .expect("stat cc 包装脚本失败")
        .permissions();
    perm.set_mode(0o755);
    std::fs::set_permissions(&path, perm).expect("chmod cc 包装脚本失败");
    path
}

#[cfg(not(unix))]
fn cc_with_opt(_opt: &str) -> PathBuf {
    PathBuf::from("cc")
}

fn run_once(name: &str, opt: &str) -> (Option<i32>, String, String) {
    let entry = repo_root().join("tests/core").join(name);
    assert!(entry.exists(), "找不到用例：{}", entry.display());
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&entry)
        .env("CC", cc_with_opt(opt))
        .output()
        .expect("启动 lx 失败");
    (
        out.status.code(),
        String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n"),
        String::from_utf8_lossy(&out.stderr).replace("\r\n", "\n"),
    )
}

fn check(name: &str, want_out: &str, want_code: i32) {
    let mut seen: Vec<(String, Option<i32>)> = Vec::new();
    for opt in ["-O0", "-O1", "-O2"] {
        let (code, stdout, stderr) = run_once(name, opt);
        assert!(
            !stderr.contains("panicked"),
            "{name} {opt}：codegen 断言 panic\nstderr:\n{stderr}"
        );
        assert_eq!(
            stdout, want_out,
            "{name} {opt} stdout 不符\nstderr:\n{stderr}"
        );
        assert_eq!(
            code,
            Some(want_code),
            "{name} {opt} rc 不符\nstderr:\n{stderr}"
        );
        seen.push((stdout, code));
    }
    assert!(
        seen.iter().all(|x| *x == seen[0]),
        "{name}：三档不一致 {seen:?}"
    );
}

/// `?` 早退时，本块的 defer 仍要读到值槽，并且帧链要弹净
#[test]
fn try_early_return_exits_frame_chain() {
    check("unwind_try_early.lx", "-1\n-1\n4\n8\n", 0);
}
