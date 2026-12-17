//! trait 继承（P2 trait 能力第 2 步）端到端回归。
//!
//! 覆盖：
//! - 正向：单继承 `trait B: A`、多重 `D: L + R`、钻石去重、父 trait 关联类型继承、
//!   子 trait 默认方法调用父方法/引用 `Self::Item`、泛型 impl、父 impl 写在子 impl 之后
//! - 负向：父 trait 未定义 LX0249、继承成环 LX0259、`impl B` 缺少父 impl LX0261、
//!   多重继承缺任一父 impl LX0261、子 trait 自己的必需方法缺失仍报 LX0256
//! - 约束传递：`trait MyOrd: Ord` 让 `T: MyOrd` 泛型体内可直接用 `<`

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
    let path = std::env::temp_dir().join(format!("lx-traitinh-{}-{name}.lx", std::process::id()));
    std::fs::write(&path, src).unwrap();
    path
}

fn check_diag(name: &str, src: &str) -> String {
    let path = write_temp(name, src);
    let out = run_lx(&["check", path.to_str().unwrap()]);
    let _ = std::fs::remove_file(&path);
    assert_eq!(out.status.code(), Some(1), "应报错：{src}");
    String::from_utf8_lossy(&out.stderr).into_owned()
}

#[test]
fn inheritance_scenarios_run() {
    let entry = repo_root().join("tests/core/trait_inheritance.lx");
    assert!(entry.exists(), "找不到用例：{}", entry.display());
    let out = run_lx(&["run", entry.to_str().unwrap()]);
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert_eq!(
        stdout, "10\n11\n12\n33\n4\n4\n4\n9\n3\n",
        "stderr:\n{stderr}"
    );
}

#[test]
fn unknown_parent_trait_rejected() {
    let src = "trait A: Nope {}\nfn main() {}\n";
    let stderr = check_diag("unknown", src);
    assert!(stderr.contains("LX0249"), "stderr：{stderr}");
    assert!(stderr.contains("Nope"), "stderr：{stderr}");
}

#[test]
fn inheritance_cycle_rejected() {
    let src = "trait A: B {}\ntrait B: A {}\nstruct S {}\nimpl A for S {}\nimpl B for S {}\nfn main() {}\n";
    let stderr = check_diag("cycle", src);
    assert!(stderr.contains("LX0259"), "stderr：{stderr}");
}

#[test]
fn impl_child_without_parent_rejected() {
    let src = "trait A { fn a(&self): i32 { 1 } }\ntrait B: A { fn b(&self): i32 { 2 } }\nstruct S {}\nimpl B for S {}\nfn main() {}\n";
    let stderr = check_diag("missing-parent", src);
    assert!(stderr.contains("LX0261"), "stderr：{stderr}");
    assert!(stderr.contains("父 trait `A`"), "stderr：{stderr}");
}

#[test]
fn multiple_parents_all_required() {
    let src = "trait A {}\ntrait B {}\ntrait D: A + B {}\nstruct S {}\nimpl A for S {}\nimpl D for S {}\nfn main() {}\n";
    let stderr = check_diag("missing-second", src);
    assert!(stderr.contains("LX0261"), "stderr：{stderr}");
    assert!(stderr.contains("父 trait `B`"), "stderr：{stderr}");
}

#[test]
fn child_own_required_method_still_checked() {
    let src = "trait A { fn a(&self): i32 }\ntrait B: A { fn b(&self): i32 }\nstruct S {}\nimpl A for S { fn a(&self): i32 { 1 } }\nimpl B for S {}\nfn main() {}\n";
    let stderr = check_diag("child-required", src);
    assert!(stderr.contains("LX0256"), "stderr：{stderr}");
    assert!(stderr.contains("`b`"), "stderr：{stderr}");
}

#[test]
fn inherited_bound_implies_parent_constraint() {
    let src = "trait MyOrd: Ord {}\nstruct N { v: i32 }\nimpl Ord for N {}\nimpl MyOrd for N {}\nfn max_of<T: MyOrd>(a: T, b: T): T { if a < b { b } else { a } }\nfn main() { let x = N { v: 1 }; let y = N { v: 2 }; println(max_of(x, y).v) }\n";
    let path = write_temp("bound", src);
    let out = run_lx(&["run", path.to_str().unwrap()]);
    let _ = std::fs::remove_file(&path);
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert_eq!(stdout, "2\n", "stderr:\n{stderr}");
}
