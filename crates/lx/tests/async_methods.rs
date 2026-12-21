//! `impl` 内 `async fn` 与 `TaskHandle<T>` / `JoinHandle<T>` 类型标注。
//!
//! 用例本体在 `tests/core/`，这里固定走 `lx run`（用户日常路径）。

use std::path::PathBuf;
use std::process::Command;

fn run_case(name: &str) -> (Option<i32>, String, String) {
    let entry = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("tests/core")
        .join(name);
    assert!(entry.exists(), "找不到用例：{}", entry.display());

    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&entry)
        .output()
        .expect("启动 lx 失败");

    (
        out.status.code(),
        String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n"),
        String::from_utf8_lossy(&out.stderr).replace("\r\n", "\n"),
    )
}

#[test]
fn async_methods_run_and_await() {
    let (code, stdout, stderr) = run_case("async_methods.lx");
    assert_eq!(stdout, "15\n30\n14\n", "stderr:\n{stderr}");
    assert_eq!(code, Some(0), "stderr:\n{stderr}");
}

#[test]
fn task_and_join_handle_type_annotations() {
    let (code, stdout, stderr) = run_case("handle_type_annotation.lx");
    assert_eq!(stdout, "0\n42\n20\n", "stderr:\n{stderr}");
    assert_eq!(code, Some(0), "stderr:\n{stderr}");
}

#[test]
fn suspending_async_return_and_try_early_exit() {
    let (code, stdout, stderr) = run_case("async_early_exit.lx");
    assert_eq!(
        stdout, "13\nzero\nneg\ndefer\nerrdefer\ndrop\nboom\nu-defer\nn-defer\nnested\n",
        "stderr:\n{stderr}"
    );
    assert_eq!(code, Some(0), "stderr:\n{stderr}");
}

#[test]
fn async_main_uses_real_waker_for_timers_and_handles() {
    let (code, stdout, stderr) = run_case("async_main_timeout.lx");
    assert_eq!(stdout, "true\n0\n8\n0\n9\n", "stderr:\n{stderr}");
    assert_eq!(code, Some(0), "stderr:\n{stderr}");
    assert!(stderr.is_empty(), "stderr:\n{stderr}");
}

#[test]
fn async_match_arms_reuse_binding_names() {
    let (code, stdout, stderr) = run_case("async_match_bindings.lx");
    assert_eq!(stdout, "a\nb\nok 7\nd\n2\n", "stderr:\n{stderr}");
    assert_eq!(code, Some(0), "stderr:\n{stderr}");
    assert!(stderr.is_empty(), "stderr:\n{stderr}");
}
