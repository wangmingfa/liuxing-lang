//! §5.1：状态机路径（`async fn` 体 / 状态机化的 `spawn` 任务体）也要预扫描
//! `defer` 的按值读。
//!
//! 原缺陷：`prescan_unwind` 只在 `gen_fn` / `gen_method` / 闭包体三处调用，
//! `gen_async_poll` 与 `gen_spawn_taskified` 都跳过了。发射 `defer` 语句时
//! `check_defer_reads` 要拿 `seen_byval` 与 `unwind_byval` 对账，缺了预扫描
//! 整段对账是对着上一函数的陈旧集合做的：debug 二进制直接断言 panic
//! （一个 C 字都不生成），release 二进制静默漏标记。
//!
//! 用例本体在 `tests/core/unwind_async_defer.lx` 与
//! `tests/core/unwind_task_defer.lx`，这里按 `-O0/-O1/-O2` 三档各跑一遍：
//! 展开路径上的读必须拿到最后一次写入的值，三档输出一致、无 panic。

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
    let path = std::env::temp_dir().join(format!("lx-cc-{opt}-{}-{n}.sh", std::process::id()));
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

fn assert_three_opts(name: &str, want: &str) {
    for opt in ["-O0", "-O1", "-O2"] {
        let (code, stdout, stderr) = run_once(name, opt);
        assert!(
            !stderr.contains("panicked"),
            "{name} {opt}：codegen 断言 panic\nstderr:\n{stderr}"
        );
        assert!(!stderr.contains("error:"), "{name} {opt} stderr:\n{stderr}");
        assert_eq!(stdout, want, "{name} {opt} stdout 不符\nstderr:\n{stderr}");
        assert_eq!(code, Some(0), "{name} {opt} rc 不符\nstderr:\n{stderr}");
    }
}

/// `async fn` 体里的 `defer println(k)`：状态机路径，`k` 提升进 env 字段
#[test]
fn async_fn_defer_byval() {
    assert_three_opts("unwind_async_defer.lx", "7\n7\n9\n");
}

/// 状态机化的 `spawn` 任务体里的 `defer println(k)`（外层是 `async fn`）
#[test]
fn taskified_spawn_defer_byval() {
    assert_three_opts("unwind_task_defer.lx", "5\n7\n");
}
