//! `lx check <md> --verify-output`：块跑不通算失败。
//!
//! 以前「块本身跑不通」被降级成「跳过」，于是运行期 panic 的示例一直绿着
//! （`docs/tutorial/08.collections.md` 的 drain 越界就是这么漏掉的）。
//!
//! 覆盖：
//! - 运行期 panic 的块：退出码 1，诊断里有「运行时退出码」
//! - 标了 `should-panic`：非零退出算过，退出码 0
//! - 标了 `should-panic` 却正常退出：退出码 1

use std::path::PathBuf;
use std::process::Command;

fn run_lx(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_lx"))
        .args(args)
        .output()
        .expect("启动 lx 失败")
}

fn write_md(name: &str, body: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!("lx-docverify-{}-{name}.md", std::process::id()));
    std::fs::write(&path, body).unwrap();
    path
}

const PANICS: &str =
    "```lx\nfn main() {\n    println(1)   // 输出 1\n    panic(\"boom\")\n}\n```\n";

#[test]
fn panicking_block_fails_the_gate() {
    let path = write_md("panic", PANICS);
    let out = run_lx(&["check", path.to_str().unwrap(), "--verify-output"]);
    let _ = std::fs::remove_file(&path);
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "跑不通必须让门禁红：{stdout}");
    assert!(stdout.contains("失败（代码块没跑通）"), "stdout = {stdout}");
    assert!(stderr.contains("运行时退出码"), "诊断要说明原因：{stderr}");
}

#[test]
fn should_panic_block_passes_when_it_panics() {
    let body = PANICS.replacen("```lx\n", "```lx should-panic\n", 1);
    let path = write_md("should-panic", &body);
    let out = run_lx(&["check", path.to_str().unwrap(), "--verify-output"]);
    let _ = std::fs::remove_file(&path);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(0), "stdout = {stdout}");
    assert!(stdout.contains("如期非零退出"), "stdout = {stdout}");
}

#[test]
fn should_panic_block_fails_when_it_returns_normally() {
    let body = "```lx should-panic\nfn main() {\n    println(1)   // 输出 1\n}\n```\n";
    let path = write_md("should-panic-clean", body);
    let out = run_lx(&["check", path.to_str().unwrap(), "--verify-output"]);
    let _ = std::fs::remove_file(&path);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "stderr = {stderr}");
    assert!(stderr.contains("正常退出"), "stderr = {stderr}");
}
