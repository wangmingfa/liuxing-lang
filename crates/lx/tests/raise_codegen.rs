//! `T raise E` 端到端运行回归（错误路径设计稿 v2 §10 P2/P3/P4）。
use std::path::PathBuf;
use std::process::Command;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
}

fn run_core(name: &str) -> String {
    let entry = repo_root().join("tests/core").join(name);
    let cache = std::env::temp_dir().join(format!(
        "lx-raise-run-{}-{}",
        std::process::id(),
        name.replace('.', "_")
    ));
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(entry.to_str().unwrap())
        .env("LX_NO_CHECK_CACHE", "1")
        .env("LX_CACHE_ROOT", cache)
        .output()
        .expect("启动 lx 失败");
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr).replace("\r\n", "\n");
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    stdout
}

#[test]
fn raise_unit_tail_keeps_side_effect() {
    assert_eq!(run_core("raise_unit_tail.lx"), "a\nb\n");
}

#[test]
fn raise_basic_runs() {
    assert_eq!(run_core("raise_basic.lx"), "10\ncaught:neg\n0\n-1\n");
}

#[test]
fn raise_or_runs() {
    assert_eq!(run_core("raise_or.lx"), "true\n5\nerr:no\n7\nouter:no\n9\n");
}

#[test]
fn raise_errdefer_runs() {
    assert_eq!(
        run_core("raise_errdefer.lx"),
        "defer\n7\ndefer\nerrdefer\ncaught:bad\n0\n"
    );
}

#[test]
fn raise_async_runs() {
    assert_eq!(run_core("raise_async.lx"), "3\n-1\n6\ncaught:neg\n0\n");
}

#[test]
fn raise_poly_runs() {
    assert_eq!(
        run_core("raise_poly.lx"),
        "1\n1\n3\n1\n2\n1\n2\n3\n2\n0\n2\n"
    );
}
