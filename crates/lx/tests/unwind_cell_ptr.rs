//! §5.1（④）：defer 体里建的闭包读外层局部量——捕获单元指针要 `volatile`。
//!
//! 原缺陷：`unwind_reads` 把闭包体按 `in_defer = false` 走查，defer 体里
//! 「按值读」的名字就没进 `unwind_byval`，捕获单元指针按普通局部量声明。
//! panic 走 setjmp/longjmp，C11 7.13.2.1p3 让这类自动存储期局部量的值变成
//! 「不确定」：`-O1/-O2` 下闭包体读到寄存器里的陈旧指针（SIGSEGV，rc 139），
//! `-O0` 侥幸正确。修法是闭包体继承 `in_defer`，单元指针声明成
//! `T *volatile cell`（限定符必须夹在 `*` 与名字之间）。
//!
//! 用例本体在 `tests/core/unwind_cell_defer.lx`（panic 后输出 `12`），
//! 这里按 `-O0/-O1/-O2` 三档各跑一遍：三档输出一致、无 SIGSEGV。

use std::path::PathBuf;
use std::process::Command;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
}

/// `-O` 只认命令行最后一个：包一层 `cc "$@" -O<n>`，让 `lx` 自己那条
/// `-std=c99 -O1 -pthread` 被后面的旗标盖掉。
#[cfg(unix)]
fn cc_with_opt(opt: &str) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    // 同一个测试二进制里的多个用例会并发跑，pid 相同、opt 也可能相同：
    // 文件名必须逐次唯一，否则一边 `fs::write` 截断、另一边 `exec` 就撞
    // `Text file busy (ETXTBSY)`（ubuntu 上 12-13 实测偶发）。
    static SCRIPT_SEQ: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = SCRIPT_SEQ.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let path = std::env::temp_dir().join(format!("lx-cc-cell-{opt}-{}-{n}.sh", std::process::id()));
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

/// 展开路径上的闭包读到的必须是最后一次写入的值（`12`），而不是崩掉或缺值
#[test]
fn defer_closure_reads_captured_cell() {
    for opt in ["-O0", "-O1", "-O2"] {
        let (code, stdout, stderr) = run_once("unwind_cell_defer.lx", opt);
        assert!(
            !stderr.contains("panicked"),
            "{opt}：codegen 断言 panic\nstderr:\n{stderr}"
        );
        assert_eq!(stdout, "12\n", "{opt} stdout 不符\nstderr:\n{stderr}");
        // 用户 `panic("boom")` 走展开后退出码 101（与 unwind_volatile.rs 一致）
        assert_eq!(code, Some(101), "{opt} rc 不符\nstderr:\n{stderr}");
        assert!(stderr.contains("boom"), "{opt} stderr:\n{stderr}");
    }
}
