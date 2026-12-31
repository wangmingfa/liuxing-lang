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

#[test]
fn frontend_cache_replays_raise_effects() {
    // 回归：`raise_sites`/`async_call_effects` 必须随前端 sema 单元缓存落盘并回放，
    // 否则暖缓存重放（代码生成缓存冷）时 raise 调用不会被降级成内部 Result，
    // 导致 `let x = raising_call()` 的 x 被当成 Result 而后续切片等代码生成失败。
    let entry = repo_root().join("tests/core/raise_basic.lx");
    let cache =
        std::env::temp_dir().join(format!("lx-raise-frontend-cache-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache);
    let exe = env!("CARGO_BIN_EXE_lx");
    let run = |no_codegen: bool| {
        let mut cmd = Command::new(exe);
        cmd.arg("run")
            .arg(&entry)
            .env("LX_NO_CHECK_CACHE", "1")
            .env("LX_CACHE_ROOT", &cache)
            .env("LX_OPT_LEVEL", "0");
        if no_codegen {
            cmd.env("LX_NO_CODEGEN_CACHE", "1")
                .env("LX_NO_BUILD_CACHE", "1");
        }
        let out = cmd.output().expect("启动 lx 失败");
        let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
        let stderr = String::from_utf8_lossy(&out.stderr).replace("\r\n", "\n");
        assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
        stdout
    };
    let first = run(false);
    let second = run(true);
    assert_eq!(first, second);
    let _ = std::fs::remove_dir_all(&cache);
}

#[test]
fn raise_or_compound_runs() {
    assert_eq!(
        run_core("raise_or_compound.lx"),
        "call L\ncall R\na err=R\n100\ncall L2\nb err=L2\n-1\ncall L3\ncall N\n3\ncall L4\ncall N2\nd err=inner2\n8\ncall P1\ncall P2\nq err=P2\ntrue\nr err=direct\n42\n"
    );
}

#[test]
fn raise_pure_adapter_runs() {
    assert_eq!(run_core("raise_adapter.lx"), "4\n12\n6\n12\n8\n-2\n12\n");
}

#[test]
fn raise_iter_consumers_run() {
    assert_eq!(
        run_core("raise_iter_consumers.lx"),
        "12\ntrue\ntrue\n3\n2\n30\n2\n1\n11\n-1\nerr_fe\ntrue\nfalse\n1\n0\n-1\n0\n0\n-1\n"
    );
}

#[test]
fn raise_iter_lazy_run() {
    assert_eq!(
        run_core("raise_iter_lazy.lx"),
        "2\n4\n6\n12\n5\n2\n2\n3\n6\n6\n3\n3\n9\n6\n3\ncaught\n0\n-9\n0\n0\n0\n99\n"
    );
}

#[test]
fn raise_poly_tail_run() {
    assert_eq!(run_core("raise_poly_tail.lx"), "4\n4\n8\nneg\n-1\n");
}

#[test]
fn raise_remaining_run() {
    assert_eq!(
        run_core("raise_remaining.lx"),
        "5\n8\n-1\n10\n18\n3\n10\n-4\n4\n-6\n3\n-1\n101\n-12\n6\n-2\n9\n-14\n7\n7\n"
    );
}

#[test]
fn async_timeout_inner_run() {
    assert_eq!(
        run_core("async_timeout_inner.lx"),
        "7\ninner\n-2\nexpired\n-3\nrace:boom\n-4\nrace2:boom\n-5\n"
    );
}

#[test]
fn raise_for_iter_run() {
    assert_eq!(
        run_core("raise_for_iter.lx"),
        "6\n2\n7\n6\n6\n0\nberr:neg\n-6\n6\nferr:neg\n-2\n2\ndefer\nerrdefer\ncaught:neg\n-3\nferr:neg\n-4\nierr:neg\n-5\ncerr:neg\n-7\naerr:neg\n-8\n"
    );
}
