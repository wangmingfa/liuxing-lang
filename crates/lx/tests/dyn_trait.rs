//! `dyn Trait` 借用胖指针（第一批）端到端回归。
//!
//! 覆盖：
//! - `&dyn Trait` / `&mut dyn Trait` 参数、变量、结构体字段、返回值与数组式分发
//! - trait 继承向上强转（`&dyn Child -> &dyn Parent`）与默认方法回落
//! - 泛型 impl 单态化生成 vtable（`impl<T: Shape> Shape for Wrap<T>`）
//! - 负向：裸 `dyn Trait`（LX0225）、未知/内建 trait（LX0263）、对象安全（LX0264）、
//!   不可变胖指针调 `&mut self`（LX0204）、trait 上不存在的方法（LX0246）、
//!   未实现 trait 的类型不能强转（LX0211）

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
    let path = std::env::temp_dir().join(format!("lx-dyntrait-{}-{name}.lx", std::process::id()));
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

const WANT: &str = "\
hello
circle
12
hello
rect
12
false
true
circle
hello
13
13
13
14
14
";

#[test]
fn dyn_trait_core_matches_expectation() {
    let entry = repo_root().join("tests/core/dyn_trait.lx");
    assert!(entry.exists(), "找不到用例：{}", entry.display());
    let out = run_lx(&["run", entry.to_str().unwrap()]);
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert_eq!(stdout, WANT, "stderr:\n{stderr}");
}

#[test]
fn dyn_trait_split_matches_expectation() {
    let entry = repo_root().join("tests/core/dyn_trait.lx");
    let out = run_lx(&["run", "--split", entry.to_str().unwrap()]);
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert_eq!(stdout, WANT, "stderr:\n{stderr}");
}

#[test]
fn bare_dyn_rejected() {
    let src = "trait Shape { fn area(&self): f64 }\nfn main() { let x: dyn Shape = 1 }\n";
    let stderr = check_diag("bare", src);
    assert!(stderr.contains("LX0225"), "stderr：{stderr}");
    assert!(stderr.contains("&dyn"), "stderr：{stderr}");
}

#[test]
fn unknown_and_builtin_trait_rejected() {
    let src = "fn f(a: &dyn NoSuch) {}\nfn g(b: &dyn Display) {}\nfn main() {}\n";
    let stderr = check_diag("unknown", src);
    assert!(stderr.contains("LX0263"), "stderr：{stderr}");
    assert!(stderr.contains("NoSuch"), "stderr：{stderr}");
    assert!(stderr.contains("Display"), "stderr：{stderr}");
}

#[test]
fn object_safety_receiver_and_self_rejected() {
    let src = "\
trait ByValue { fn take(self) }
trait UsesSelf { fn clone_it(&self): Self }
fn f(a: &dyn ByValue, b: &dyn UsesSelf) {}
fn main() {}
";
    let stderr = check_diag("obj", src);
    assert!(stderr.contains("LX0264"), "stderr：{stderr}");
    assert!(stderr.contains("take"), "stderr：{stderr}");
    assert!(stderr.contains("clone_it"), "stderr：{stderr}");
}

#[test]
fn object_safety_assoc_and_parent_rejected() {
    let src = "\
trait HasAssoc { type Item\n fn get(&self): i64 }
trait BadParent { fn take(self) }
trait Child: BadParent { fn ok(&self): i64 }
fn f(a: &dyn HasAssoc, b: &dyn Child) {}
fn main() {}
";
    let stderr = check_diag("assoc", src);
    assert!(stderr.contains("LX0264"), "stderr：{stderr}");
    assert!(stderr.contains("关联类型"), "stderr：{stderr}");
    assert!(stderr.contains("父 trait"), "stderr：{stderr}");
}

#[test]
fn dyn_method_mutability_and_missing_method() {
    let src = "\
trait C { fn inc(&mut self)\n fn get(&self): i64 }
struct S { x: i64 }
impl C for S { fn inc(&mut self) { self.x = self.x + 1 }\n fn get(&self): i64 { self.x } }
fn main() {
    let mut s = S { x: 1 }
    let d: &dyn C = &s
    d.inc()
    d.nope()
}
";
    let stderr = check_diag("methods", src);
    assert!(stderr.contains("LX0204"), "stderr：{stderr}");
    assert!(stderr.contains("inc"), "stderr：{stderr}");
    assert!(stderr.contains("LX0246"), "stderr：{stderr}");
    assert!(stderr.contains("nope"), "stderr：{stderr}");
}

#[test]
fn coercion_requires_trait_impl() {
    let src = "\
trait Shape { fn area(&self): f64 }
struct S { x: i64 }
fn f(s: &dyn Shape) {}
fn main() { let s = S { x: 1 }\n f(&s) }
";
    let stderr = check_diag("noimpl", src);
    assert!(stderr.contains("LX0211"), "stderr：{stderr}");
}

#[test]
fn shared_dyn_cannot_coerce_to_mut_dyn() {
    let src = "\
trait C { fn inc(&mut self) }
struct S { x: i64 }
impl C for S { fn inc(&mut self) { self.x = self.x + 1 } }
fn f(s: &mut dyn C) { s.inc() }
fn main() { let mut s = S { x: 1 }\n let d: &dyn C = &s\n f(d) }
";
    let stderr = check_diag("sharedmut", src);
    assert!(stderr.contains("LX0211"), "stderr：{stderr}");
}
