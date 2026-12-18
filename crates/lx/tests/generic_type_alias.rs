//! 泛型类型别名 `type Name<T> = Target<T>` 端到端回归（纯书写别名）。
//!
//! 覆盖：
//! - 运行 `tests/core/generic_type_alias.lx`：结构体字段的泛型别名标注、
//!   非泛型全实例化别名（`type Numbers = Vec<i32>`）、别名嵌套别名、
//!   别名实参替换（`Text<str>` 的目标是 `Widget<str>`）
//! - 负向：RHS 非路径/函数报 LX0298、实参数量不符报 LX0238、
//!   `impl` 挂别名报 LX0251（写目标类型）、别名直接构造报 LX0381（写目标类型）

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
    let path = std::env::temp_dir().join(format!("lx-gtypealias-{}-{name}.lx", std::process::id()));
    std::fs::write(&path, src).unwrap();
    path
}

#[test]
fn generic_alias_end_to_end() {
    let p = repo_root()
        .join("tests")
        .join("core")
        .join("generic_type_alias.lx");
    let out = run_lx(&["run", p.to_str().unwrap()]);
    assert_eq!(
        out.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn wrong_arity_reported() {
    let src = r#"struct Widget<T> {
    data: Vec<T>,
}
type Text<T> = Widget<T>
fn main() {
    let x: Text<i32, str> = Widget { data: vec_of(1) }
}
"#;
    let p = write_temp("arity.lx", src);
    let out = run_lx(&["check", p.to_str().unwrap()]);
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("LX0238"), "实参数量错误应报 LX0238：{err}");
    assert!(err.contains("需要 1 个类型实参，实际给了 2"), "{err}");
}

#[test]
fn impl_on_alias_rejected() {
    let src = r#"struct Widget<T> {
    data: Vec<T>,
}
type Text<T> = Widget<T>
impl Text {
    fn bad(&self) {}
}
"#;
    let p = write_temp("impl.lx", src);
    let out = run_lx(&["check", p.to_str().unwrap()]);
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("LX0251"), "impl 挂别名应报 LX0251：{err}");
}

#[test]
fn alias_struct_literal_rejected() {
    let src = r#"struct Widget<T> {
    data: Vec<T>,
}
type Text<T> = Widget<T>
fn main() {
    let x = Text { data: vec_of(1) }
}
"#;
    let p = write_temp("lit.lx", src);
    let out = run_lx(&["check", p.to_str().unwrap()]);
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("LX0381"), "别名直接构造应报 LX0381：{err}");
}

#[test]
fn non_path_rhs_rejected() {
    let src = r#"type Bad = Vec<i32>
type Worse<T> = &T
"#;
    let p = write_temp("rhs.lx", src);
    let out = run_lx(&["check", p.to_str().unwrap()]);
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("LX0298"), "RHS 非函数/路径应报 LX0298：{err}");
}
