//! `lx doc --strict`：pub 项缺文档注释只告警不阻断（W0120）。
//!
//! 覆盖：
//! - 不带 `--strict`：stderr 干净，退出码 0（默认行为不变）
//! - 带 `--strict`：缺文档的 pub 项给 W0120，但退出码仍 0、手册照常写到 stdout
//! - 有 `///` 文档、空 `///` 占位都不告警
//! - 与 `-o` 同用：手册落盘、告警走 stderr

use std::path::PathBuf;
use std::process::Command;

fn run_lx(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_lx"))
        .args(args)
        .output()
        .expect("启动 lx 失败")
}

fn write_temp(name: &str, src: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!("lx-docstrict-{}-{name}.lx", std::process::id()));
    std::fs::write(&path, src).unwrap();
    path
}

const MIXED: &str = "\
/// 公开函数有文档。\n\
pub fn documented(): i32 { 1 }\n\
\n\
pub fn undocumented(): i32 { 2 }\n\
\n\
/// 显式空占位。\n\
///\n\
pub struct WithPlaceholder { x: i32 }\n\
\n\
pub trait NoDoc { fn m(); }\n";

#[test]
fn without_strict_stays_silent() {
    let path = write_temp("plain", MIXED);
    let out = run_lx(&["doc", path.to_str().unwrap()]);
    let _ = std::fs::remove_file(&path);
    assert_eq!(out.status.code(), Some(0));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!stderr.contains("W0120"), "默认不该有告警：{stderr}");
    assert!(
        String::from_utf8_lossy(&out.stdout).contains("### pub fn documented()"),
        "手册应照常输出"
    );
}

#[test]
fn strict_warns_but_does_not_block() {
    let path = write_temp("strict", MIXED);
    let out = run_lx(&["doc", "--strict", path.to_str().unwrap()]);
    let _ = std::fs::remove_file(&path);
    assert_eq!(out.status.code(), Some(0), "告警不阻断，退出码应为 0");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(
        stderr.matches("W0120").count(),
        2,
        "只报两个缺文档的 pub 项：{stderr}"
    );
    assert!(
        stderr.contains(":4:1"),
        "诊断指到 undocumented 所在第 4 行：{stderr}"
    );
    assert!(
        stderr.contains(":10:1"),
        "诊断指到 NoDoc 所在第 10 行：{stderr}"
    );
    assert!(
        !stderr.contains(":2:1"),
        "有文档的 documented 在第 2 行，不该报：{stderr}"
    );
    assert!(stderr.contains("不阻断"), "要说明告警不阻断：{stderr}");
    assert!(
        String::from_utf8_lossy(&out.stdout).contains("### pub fn documented()"),
        "手册内容不受告警影响"
    );
}

#[test]
fn strict_with_out_file_writes_manual_and_warns_to_stderr() {
    let path = write_temp("outfile", MIXED);
    let md = std::env::temp_dir().join(format!("lx-docstrict-{}-out.md", std::process::id()));
    let out = run_lx(&[
        "doc",
        "--strict",
        path.to_str().unwrap(),
        "-o",
        md.to_str().unwrap(),
    ]);
    let _ = std::fs::remove_file(&path);
    assert_eq!(out.status.code(), Some(0));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("W0120"),
        "-o 模式下告警仍走 stderr：{stderr}"
    );
    assert!(
        String::from_utf8_lossy(&out.stdout).contains("已写入"),
        "手册落盘提示仍正常"
    );
    let manual = std::fs::read_to_string(&md).unwrap_or_default();
    let _ = std::fs::remove_file(&md);
    assert!(manual.contains("### pub fn documented()"), "手册已写入文件");
}
