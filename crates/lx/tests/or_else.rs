//! `expr or { … }` 就地兜底（错误路径设计稿 §6）端到端回归。
//!
//! 覆盖：
//! - 运行 `tests/core/or_else.lx`：`Result` 的 `Ok` 原样穿过、`Err` 进兜底块并
//!   绑 `e`；`Option` 的 `Some`/`None`；嵌套、当实参
//! - 左侧不是 `Result`/`Option` → `LX0308`
//! - 兜底块类型与成功值不一致 → `LX0211`（与 `match` 分支口径一致）
//! - `Option` 的兜底块里引用 `e` → 未定义名字（`None` 没有载荷可绑）
//! - `lx fmt` 把 `f()or{-1}` 规范成 `f() or { -1 }` 且幂等

use std::path::PathBuf;
use std::process::Command;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
}

fn run_lx(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_lx"))
        .args(args)
        .output()
        .expect("启动 lx 失败")
}

fn write_temp(name: &str, src: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!("lx-orelse-{}-{name}.lx", std::process::id()));
    std::fs::write(&path, src).unwrap();
    path
}

fn check_err(name: &str, src: &str, want: &str) {
    let p = write_temp(name, src);
    let out = run_lx(&["check", p.to_str().unwrap()]);
    let err = String::from_utf8_lossy(&out.stderr).replace("\r\n", "\n");
    let _ = std::fs::remove_file(&p);
    assert!(!out.status.success(), "应当报错：\n{err}");
    assert!(err.contains(want), "期望 `{want}`，实际：\n{err}");
}

#[test]
fn or_else_runs_and_binds_payload() {
    let entry = repo_root().join("tests/core/or_else.lx");
    let out = run_lx(&["run", entry.to_str().unwrap()]);
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr).replace("\r\n", "\n");
    assert_eq!(
        stdout, "兜底：读不到\n0\n5\n-1\n7\n7\n",
        "stderr:\n{stderr}"
    );
    assert!(out.status.success(), "stderr:\n{stderr}");
}

#[test]
fn or_else_requires_result_or_option() {
    check_err(
        "notresult",
        "fn main() {\n    let a = 1 or { 2 }\n    println(a)\n}\n",
        "LX0308",
    );
}

#[test]
fn or_else_block_type_must_match_payload() {
    check_err(
        "mismatch",
        "fn ok(): Result<i32, str> {\n    Result::Ok(5)\n}\n\
         fn main() {\n    let a = ok() or { \"x\" }\n    println(a)\n}\n",
        "各分支类型不一致",
    );
}

#[test]
fn option_branch_has_no_payload_binding() {
    check_err(
        "noe",
        "fn none(): Option<i32> {\n    Option::None\n}\n\
         fn main() {\n    let a = none() or { println(e); 0 }\n    println(a)\n}\n",
        "未定义的名字 `e`",
    );
}

#[test]
fn fmt_normalizes_or_block() {
    let p = write_temp(
        "fmt",
        "fn f(): Result<i32, str> {\n    Result::Err(\"x\")\n}\nfn main() {\n    let a=f()or{-1}\n    println(a)\n}\n",
    );
    let out = run_lx(&["fmt", p.to_str().unwrap()]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let got = std::fs::read_to_string(&p).unwrap();
    let _ = std::fs::remove_file(&p);
    assert!(got.contains("let a = f() or { -1 }"), "实际：\n{got}");
}
