//! 泛型具名结构体模式端到端回归：字段类型按匹配实例实参替换，
//! 覆盖 match/let/if is、嵌套泛型字段、`..`、引用解构、跨模块路径与诊断。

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
    let path = std::env::temp_dir().join(format!(
        "lx-generic-struct-pat-{}-{name}.lx",
        std::process::id()
    ));
    std::fs::write(&path, src).unwrap();
    path
}

fn check(name: &str, src: &str) -> String {
    let p = write_temp(name, src);
    let out = run_lx(&["check", p.to_str().unwrap()]);
    let err = String::from_utf8_lossy(&out.stderr).replace("\r\n", "\n");
    let _ = std::fs::remove_file(&p);
    assert!(!out.status.success(), "预期检查失败，实际通过：{src}");
    err
}

#[test]
fn generic_struct_pattern_file_matches_expectation() {
    let entry = repo_root().join("tests/core/generic_struct_pattern.lx");
    assert!(entry.exists(), "找不到用例：{}", entry.display());
    let out = run_lx(&["run", entry.to_str().unwrap()]);
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "运行失败\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    let want = "\
30
abc
42
hi
3
8
10
8
8
42
15
";
    assert_eq!(stdout, want);
}

#[test]
fn generic_concrete_field_types_drive_diagnostics() {
    let err = check(
        "concrete-types",
        "\
struct Point<T> { x: T, y: T }
fn bad_ret(p: Point<i32>): str {
    match p {
        Point { x, .. } => x,
    }
}
fn bad_lit(p: Point<i32>): i32 {
    match p {
        Point { x: \"s\", .. } => x,
        _ => 0,
    }
}
fn missing(p: Point<i32>): i32 {
    match p {
        Point { x } => x,
    }
}
fn unknown(p: Point<i32>): i32 {
    match p {
        Point { z, .. } => z,
    }
}
struct Other<T> { x: T, y: T }
fn wrong_struct(p: Point<i32>): i32 {
    match p {
        Other { x, .. } => x,
    }
}
fn main() {}
",
    );
    assert!(
        err.contains("LX0211") && err.contains("期望 str，实际 i32"),
        "应报告具体实参替换后的返回类型不符：\n{err}"
    );
    assert!(
        err.contains("字面量模式类型不匹配：期望 i32，实际 str"),
        "字段类型替换后应拒绝 str 字面量模式：\n{err}"
    );
    assert!(
        err.contains("LX0241") && err.contains("缺少字段 `y`"),
        "缺少字段诊断应保留：\n{err}"
    );
    assert!(
        err.contains("LX0208") && err.contains("没有字段 `z`"),
        "未知字段诊断应保留：\n{err}"
    );
    assert!(
        err.contains("结构体模式 `Point` 不能用于") || err.contains("结构体模式 `Other` 不能用于"),
        "错误结构体类型诊断应保留：\n{err}"
    );
}

#[test]
fn cross_module_generic_struct_pattern_resolves() {
    let p = write_temp(
        "cross-module",
        "\
mod geo {
    pub struct Wrapped<T> {
        pub value: T,
    }
}
fn take(w: geo::Wrapped<i32>): i32 {
    let geo::Wrapped { value } = w
    return value + 1
}
fn main() {
    println(take(geo::Wrapped { value: 41 }))
}
",
    );
    let out = run_lx(&["run", p.to_str().unwrap()]);
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    let _ = std::fs::remove_file(&p);
    assert!(
        out.status.success(),
        "跨模块泛型结构体模式运行失败\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    assert_eq!(stdout, "42\n");
}

#[test]
fn qualified_generic_pattern_rejects_same_short_name_struct() {
    let err = check(
        "qualified-collision",
        "\
mod geo {
    pub struct Boxed<T> {
        pub value: T,
    }
}
struct Boxed {
    value: i32,
}
fn f(b: Boxed): i32 {
    match b {
        geo::Boxed { value } => value,
    }
}
fn main() {}
",
    );
    assert!(
        err.contains("LX0241") && err.contains("结构体模式 `geo::Boxed` 不能用于 Boxed"),
        "限定路径模式不能误匹配本地同名结构体：\n{err}"
    );
}
