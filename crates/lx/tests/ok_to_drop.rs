//! 行内豁免 `// ok-to-drop: <原因>` 与丢弃审计（错误路径设计稿 §7.3）端到端回归。
//!
//! 覆盖：
//! - 合法标记（cleanup / error-slot-taken / logging / no-channel）压掉 `W0121`
//! - 没有标记仍报 `W0121`
//! - 原因不合法 → `W0123`（`W0121` 保留）
//! - 判据文件（`tests/` 目录、`*_test.lx`）里写标记 → `W0124`（`W0121` 保留）
//! - 单文件豁免数超上限 → `W0125`
//! - `no-channel` 但同文件没有上报调用 → `W0126`
//!
//! 全部是告警：退出码仍是 0。

use std::path::{Path, PathBuf};
use std::process::Command;

fn run_lx(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_lx"))
        .args(args)
        .output()
        .expect("启动 lx 失败")
}

fn tmp_dir() -> PathBuf {
    std::env::temp_dir().join(format!("lx-oktodrop-{}", std::process::id()))
}

fn write_temp(name: &str, src: &str) -> PathBuf {
    let dir = tmp_dir();
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(format!("{name}.lx"));
    std::fs::write(&path, src).unwrap();
    path
}

/// 判据文件：放在 `tests/` 目录里（路径里有一段 `tests`）。
fn write_criterion(name: &str, src: &str) -> PathBuf {
    let dir = tmp_dir().join("tests");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(format!("{name}.lx"));
    std::fs::write(&path, src).unwrap();
    path
}

/// 跑 `lx check`，返回（是否成功，stderr 归一后的文本）
fn check_path(path: &Path) -> (bool, String) {
    let out = run_lx(&["check", path.to_str().unwrap()]);
    let err = String::from_utf8_lossy(&out.stderr).replace("\r\n", "\n");
    (out.status.success(), err)
}

fn check(name: &str, src: &str) -> (bool, String) {
    let p = write_temp(name, src);
    check_path(&p)
}

const RESULT_FN: &str = "fn may_fail(): Result<i32, str> {\n    Result::Ok(1)\n}\n";

#[test]
fn valid_marker_silences_w0121() {
    for kind in ["cleanup", "error-slot-taken", "logging"] {
        let src = format!(
            "{RESULT_FN}fn main() {{\n    may_fail(); // ok-to-drop: {kind}\n    println(\"ok\")\n}}\n"
        );
        let (ok, err) = check(&format!("kind-{kind}"), &src);
        assert!(ok, "告警不该阻断编译：\n{err}");
        assert!(
            !err.contains("W0121"),
            "合法豁免应压掉 W0121（{kind}）：\n{err}"
        );
    }
}

#[test]
fn missing_marker_still_warns() {
    let src = format!("{RESULT_FN}fn main() {{\n    may_fail()\n    println(\"ok\")\n}}\n");
    let (ok, err) = check("no-marker", &src);
    assert!(ok, "告警不该阻断编译：\n{err}");
    assert!(err.contains("W0121"), "没有标记就该报 W0121：\n{err}");
}

#[test]
fn invalid_kind_reports_w0123() {
    let src = format!(
        "{RESULT_FN}fn main() {{\n    may_fail(); // ok-to-drop: whatever\n    println(\"ok\")\n}}\n"
    );
    let (ok, err) = check("bad-kind", &src);
    assert!(ok, "告警不该阻断编译：\n{err}");
    assert!(err.contains("W0121"), "原因非法时 W0121 要保留：\n{err}");
    assert!(err.contains("W0123"), "原因非法应报 W0123：\n{err}");
}

#[test]
fn criterion_file_marker_reports_w0124() {
    let src = format!(
        "{RESULT_FN}fn main() {{\n    may_fail(); // ok-to-drop: cleanup\n    println(\"ok\")\n}}\n"
    );
    let p = write_criterion("criterion", &src);
    let (ok, err) = check_path(&p);
    assert!(ok, "告警不该阻断编译：\n{err}");
    assert!(err.contains("W0121"), "判据文件里 W0121 要保留：\n{err}");
    assert!(err.contains("W0124"), "判据文件写豁免应报 W0124：\n{err}");
}

#[test]
fn too_many_exemptions_reports_w0125() {
    let mut src = String::from(RESULT_FN);
    src.push_str("fn main() {\n");
    for _ in 0..4 {
        src.push_str("    may_fail(); // ok-to-drop: cleanup\n");
    }
    src.push_str("    println(\"ok\")\n}\n");
    let (ok, err) = check("too-many", &src);
    assert!(ok, "告警不该阻断编译：\n{err}");
    assert!(err.contains("W0125"), "豁免成片出现应报 W0125：\n{err}");
}

#[test]
fn no_channel_without_report_call_reports_w0126() {
    let src = format!(
        "{RESULT_FN}fn main() {{\n    may_fail(); // ok-to-drop: no-channel\n    println(\"ok\")\n}}\n"
    );
    let (ok, err) = check("no-channel", &src);
    assert!(ok, "告警不该阻断编译：\n{err}");
    assert!(err.contains("W0121"), "缺上报调用时 W0121 要保留：\n{err}");
    assert!(err.contains("W0126"), "缺上报调用应报 W0126：\n{err}");
}

#[test]
fn no_channel_with_report_call_silences() {
    let src = format!(
        "fn log_error(m: str) {{}}\n{RESULT_FN}fn main() {{\n    log_error(\"x\");\n    may_fail(); // ok-to-drop: no-channel\n    println(\"ok\")\n}}\n"
    );
    let (ok, err) = check("no-channel-ok", &src);
    assert!(ok, "告警不该阻断编译：\n{err}");
    assert!(!err.contains("W0121"), "有上报调用就该豁免：\n{err}");
}
