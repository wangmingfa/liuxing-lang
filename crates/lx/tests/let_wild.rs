//! `let _ = expr` 与 `W0121` 丢弃告警（错误路径设计稿 §7.1）端到端回归。
//!
//! 覆盖：
//! - 运行 `tests/core/let_wild.lx`：`let _ =` 的右侧副作用照常发生、
//!   标量 / 带类型标注 / 聚合值 / 块都能丢，且**不出** `W0121`
//! - 语句位置裸丢弃 `Result` → `W0121`，退出码仍是 0（告警不阻断）
//! - 语句位置裸丢弃 `Option` → `W0121`
//! - `let _ = f()` 把告警压掉（显式丢弃）
//! - 非调用形状（裸变量、`if` 语句）不报 —— 只盯「调用形状」
//! - `lx fmt` 对 `let _` 幂等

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
    let path = std::env::temp_dir().join(format!("lx-letwild-{}-{name}.lx", std::process::id()));
    std::fs::write(&path, src).unwrap();
    path
}

/// 跑 `lx check`，返回（是否成功，stderr 归一后的文本）
fn check(name: &str, src: &str) -> (bool, String) {
    let p = write_temp(name, src);
    let out = run_lx(&["check", p.to_str().unwrap()]);
    let err = String::from_utf8_lossy(&out.stderr).replace("\r\n", "\n");
    let _ = std::fs::remove_file(&p);
    (out.status.success(), err)
}

const RESULT_FN: &str = "fn may_fail(): i32 raise str {\n    1\n}\n";
const OPTION_FN: &str = "fn maybe(): i32? {\n    Some(2)\n}\n";

#[test]
fn let_wild_runs_and_keeps_side_effects() {
    let entry = repo_root().join("tests/core/let_wild.lx");
    let out = run_lx(&["run", entry.to_str().unwrap()]);
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr).replace("\r\n", "\n");
    assert!(out.status.success(), "stderr:\n{stderr}");
    assert_eq!(
        stdout, "调用了 raise 版本\n调用了 Option 版本\n块照常执行\n完成\n",
        "stderr:\n{stderr}"
    );
    // 显式丢弃不告警
    assert!(
        !stderr.contains("W0121"),
        "`let _ =` 不该报 W0121：\n{stderr}"
    );
}

#[test]
fn dropped_result_auto_raises_without_warning() {
    // 错误路径 v2：可恢复错误调用在语句位置自动上抛，不再报 W0121
    let src =
        format!("{RESULT_FN}fn main() raise str {{\n    may_fail()\n    println(\"ok\")\n}}\n");
    let (ok, err) = check("drop-result", &src);
    assert!(ok, "自动上抛的 main 应编译通过：\n{err}");
    assert!(!err.contains("W0121"), "可恢复错误不该再报 W0121：\n{err}");
}

#[test]
fn dropped_option_warns() {
    let src = format!("{OPTION_FN}fn main() {{\n    maybe()\n    println(\"ok\")\n}}\n");
    let (ok, err) = check("drop-option", &src);
    assert!(ok, "告警不该阻断编译：\n{err}");
    assert!(err.contains("W0121"), "期望 W0121，实际：\n{err}");
    assert!(
        err.contains("可选值 `T?`"),
        "消息应点明可选值 `T?`：\n{err}"
    );
}

#[test]
fn let_wild_silences_dropped_result() {
    let src = format!(
        "{RESULT_FN}fn main() raise str {{\n    let _ = may_fail()\n    println(\"ok\")\n}}\n"
    );
    let (ok, err) = check("silence", &src);
    assert!(ok, "应当编译通过：\n{err}");
    assert!(!err.contains("W0121"), "`let _ =` 应当压掉告警：\n{err}");
}

#[test]
fn non_call_shapes_do_not_warn() {
    // 裸变量与 `if` 语句都不在「调用形状」里：值类型是拼出来的，报了只是噪音
    let src = format!(
        "{RESULT_FN}fn main() raise str {{\n    let r = may_fail()\n    r\n    if true {{\n        println(\"ok\")\n    }}\n}}\n"
    );
    let (ok, err) = check("noncall", &src);
    assert!(ok, "应当编译通过：\n{err}");
    assert!(!err.contains("W0121"), "非调用形状不该告警：\n{err}");
}

#[test]
fn fmt_keeps_let_wild_idempotent() {
    let p = write_temp(
        "fmt",
        &format!("{RESULT_FN}fn main() raise str {{\n    let _=may_fail()\n}}\n"),
    );
    let path = p.to_str().unwrap();
    let first = run_lx(&["fmt", path]);
    assert!(first.status.success(), "fmt 失败");
    let once = std::fs::read_to_string(&p).unwrap();
    assert!(once.contains("let _ = may_fail()"), "fmt 结果：\n{once}");
    let second = run_lx(&["fmt", path]);
    assert!(second.status.success(), "fmt 二次失败");
    let twice = std::fs::read_to_string(&p).unwrap();
    let _ = std::fs::remove_file(&p);
    assert_eq!(once, twice, "fmt 不幂等");
}
