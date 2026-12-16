//! trait 默认方法体（默认实现回落）端到端回归。
//!
//! 覆盖：
//! - impl 缺省带默认体的方法时，调用回落到 trait 默认体
//! - impl 主动覆盖同名方法时，用实现体，不回落
//! - 默认体内部的 `self.other()` 沿 impl / 默认回落链解析
//! - 纯签名（无默认体）的 trait 方法照常由 impl 提供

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

#[test]
fn default_method_falls_back_and_override_wins() {
    let entry = repo_root().join("tests/core/trait_default.lx");
    assert!(entry.exists(), "找不到用例：{}", entry.display());

    let out = run_lx(&["run", entry.to_str().unwrap()]);
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");

    let want = "\
default hello
4
dot hello
3
liu
anon
anon
";
    assert_eq!(stdout, want, "stdout 不匹配：\n{stdout}");
}

#[test]
fn generic_struct_default_method_dispatch() {
    let entry = repo_root().join("tests/core/trait_default_generic.lx");
    assert!(entry.exists(), "找不到用例：{}", entry.display());

    let out = run_lx(&["run", entry.to_str().unwrap()]);
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");

    let want = "\
generic default
generic default
anon
25
";
    assert_eq!(stdout, want, "stdout 不匹配：\n{stdout}");
}

#[test]
fn signature_only_trait_still_requires_impl_method() {
    let src = "trait Spec {\n    fn value(&self): i64\n}\n\nstruct Box { n: i64 }\n\nimpl Spec for Box {\n    fn value(&self): i64 {\n        self.n\n    }\n}\n\nfn main() {\n    let b = Box { n: 9 }\n    println(b.value())\n}\n";
    let dir = std::env::temp_dir().join(format!("lx-traitdef-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("spec-only.lx");
    std::fs::write(&path, src).unwrap();

    let out = run_lx(&["run", path.to_str().unwrap()]);
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert_eq!(stdout, "9\n");
    let _ = std::fs::remove_file(&path);
}
