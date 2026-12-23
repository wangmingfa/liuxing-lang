//! `match` 臂变体短写（省略枚举名）端到端回归。
//!
//! 覆盖：
//! - 运行 `tests/core/match_short.lx`：元组变体 / 具名变体 / `Option` 短写、
//!   全名与短写混用、`|` 组合、守卫
//! - 被匹配值不是枚举 → `LX0209`（纯类型驱动，不去全局猜名字）
//! - 枚举没有该变体 → `LX0209`
//! - 泛型枚举短写能从被匹配值补齐实参
//! - `lx fmt` 对短写幂等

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
    let path = std::env::temp_dir().join(format!("lx-matchshort-{}-{name}.lx", std::process::id()));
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

/// 跑 `lx run`，返回（是否成功，stdout）
fn run(name: &str, src: &str) -> (bool, String) {
    let p = write_temp(name, src);
    let out = run_lx(&["run", p.to_str().unwrap()]);
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "运行失败\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    let _ = std::fs::remove_file(&p);
    (true, stdout)
}

#[test]
fn short_variant_pattern_runs() {
    let entry = repo_root().join("tests/core/match_short.lx");
    assert!(entry.exists(), "找不到用例：{}", entry.display());

    let out = run_lx(&["run", entry.to_str().unwrap()]);
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");

    let want = "\
row
spacer
text: hi
12
7
0
5
5
yes
no
yes
1
空
5
6
7
";
    assert_eq!(stdout, want, "stderr:\n{stderr}");
}

#[test]
fn non_enum_subject_reports_lx0209() {
    let (ok, err) = check(
        "nonenum",
        "fn main() {\n    match 1 {\n        Row => ()\n        _ => ()\n    }\n}\n",
    );
    assert!(!ok, "非枚举上的短写应当报错");
    assert!(err.contains("LX0209"), "stderr:\n{err}");
    assert!(err.contains("需要被匹配值是枚举"), "stderr:\n{err}");
}

#[test]
fn unknown_variant_reports_lx0209() {
    let src = "\
enum Kind { Row }
fn f(k: Kind) {
    match k {
        Nope => ()
    }
}
fn main() { }
";
    let (ok, err) = check("unknown", src);
    assert!(!ok, "不存在的变体应当报错");
    assert!(err.contains("LX0209"), "stderr:\n{err}");
    assert!(err.contains("没有变体 `Nope`"), "stderr:\n{err}");
}

#[test]
fn generic_enum_short_variant_infers_payload() {
    let src = "\
enum Maybe<T> { Just(T), Nothing }
fn get(m: Maybe<i32>): i32 {
    match m {
        Just(v) => v,
        Nothing => 0
    }
}
fn main() {
    println(get(Maybe::Just(7)))
    println(get(Maybe::Nothing))
}
";
    let (_, stdout) = run("generic", src);
    assert_eq!(stdout, "7\n0\n");
}

#[test]
fn qualified_and_short_can_mix() {
    let src = "\
enum Kind { Row, Spacer }
fn f(k: Kind): i32 {
    match k {
        Kind::Row => 1
        Spacer => 2
    }
}
fn main() {
    println(f(Kind::Row))
    println(f(Kind::Spacer))
}
";
    let (_, stdout) = run("mix", src);
    assert_eq!(stdout, "1\n2\n");
}

#[test]
fn fmt_keeps_short_variant_idempotent() {
    let entry = repo_root().join("tests/core/match_short.lx");
    let out = run_lx(&["fmt", "--check", entry.to_str().unwrap()]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "fmt --check 失败：\n{stderr}");
}
