//! 多 trait object `&dyn A + B` 端到端回归。
//!
//! 覆盖：
//! - `&dyn A + B` / `&mut dyn A + B` / 拥有式 `dyn A + B` / `Box<dyn A + B>` / `Vec<dyn A + B>`
//! - 成员顺序与重复规范化、冗余成员消除
//! - `&T` 强转、交集到成员/祖先向上强转、单 trait object 到交集、交集到交集子集
//! - 关联类型绑定、内建 trait 组合、泛型 trait 成员与泛型推断、async trait 方法
//! - 负向：未知 trait（LX0263）、对象安全（LX0264）、关联类型重名（LX0264）、
//!   方法歧义（LX0262）、共享胖指针调 `&mut self`（LX0204）、缺/未知关联绑定（LX0253/LX0254）、
//!   共享交集不能升可变（LX0211）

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
    let path = std::env::temp_dir().join(format!("lx-multidyn-{}-{name}.lx", std::process::id()));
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
circle
9
rect
20
circle
9
circle
9
circle
9
round
circle
9
circle
9
c
6
counter
4
14
rect
10
rect
c
3
Circle
false
true
103
13
23
list
10
8
";

#[test]
fn multi_dyn_trait_core_matches_expectation() {
    let entry = repo_root().join("tests/core/multi_dyn_trait.lx");
    assert!(entry.exists(), "找不到用例：{}", entry.display());
    let out = run_lx(&["run", entry.to_str().unwrap()]);
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert_eq!(stdout, WANT, "stderr:\n{stderr}");
}

#[test]
fn multi_dyn_trait_example_runs() {
    let entry = repo_root().join("examples/types/multi_dyn_trait.lx");
    assert!(entry.exists(), "找不到示例：{}", entry.display());
    let out = run_lx(&["run", entry.to_str().unwrap()]);
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert_eq!(stdout, "circle\n9\nrect\n20\ncircle\nrect\n20\n4\n14\n");
}

#[test]
fn multi_dyn_unknown_trait_rejected() {
    let src = "\
trait A { fn a(&self): i64 }
struct S {}
impl A for S { fn a(&self): i64 { 1 } }
fn main() {
    let s = S {}
    let x: &dyn A + NoSuch = &s
}
";
    let stderr = check_diag("unknown", src);
    assert!(stderr.contains("LX0263"), "stderr：{stderr}");
    assert!(stderr.contains("NoSuch"), "stderr：{stderr}");
}

#[test]
fn multi_dyn_object_safety_rejected() {
    let src = "\
trait A { fn a(&self): i64 }
trait Bad { fn make<T>(&self): T }
fn f(x: &dyn A + Bad) {}
fn main() {}
";
    let stderr = check_diag("object-safety", src);
    assert!(stderr.contains("LX0264"), "stderr：{stderr}");
    assert!(stderr.contains("make"), "stderr：{stderr}");
}

#[test]
fn multi_dyn_assoc_name_conflict_rejected() {
    let src = "\
trait A { type Item; fn get(&self): Self::Item }
trait B { type Item; fn get2(&self): Self::Item }
struct S {}
impl A for S { type Item = i64; fn get(&self): i64 { 1 } }
impl B for S { type Item = str; fn get2(&self): str { \"x\" } }
fn main() {
    let s = S {}
    let d: &dyn A<Item = i64> + B<Item = str> = &s
}
";
    let stderr = check_diag("assoc-conflict", src);
    assert!(stderr.contains("LX0264"), "stderr：{stderr}");
    assert!(stderr.contains("Item"), "stderr：{stderr}");
    assert!(stderr.contains("重名"), "stderr：{stderr}");
}

#[test]
fn multi_dyn_ambiguous_method_rejected() {
    let src = "\
trait A { fn f(&self): i64 }
trait B { fn f(&self): i64 }
struct S {}
impl A for S { fn f(&self): i64 { 1 } }
impl B for S { fn f(&self): i64 { 2 } }
fn main() {
    let s = S {}
    let d: &dyn A + B = &s
    println(d.f())
}
";
    let stderr = check_diag("ambiguous", src);
    assert!(stderr.contains("LX0262"), "stderr：{stderr}");
    assert!(stderr.contains("`&dyn A + B`"), "stderr：{stderr}");
}

#[test]
fn multi_dyn_mut_method_on_shared_rejected() {
    let src = "\
trait A { fn a(&self): i64 }
trait M { fn bump(&mut self): i64 }
struct S {}
impl A for S { fn a(&self): i64 { 1 } }
impl M for S { fn bump(&mut self): i64 { 2 } }
fn main() {
    let s = S {}
    let d: &dyn A + M = &s
    println(d.bump())
}
";
    let stderr = check_diag("mut-shared", src);
    assert!(stderr.contains("LX0204"), "stderr：{stderr}");
    assert!(stderr.contains("&mut dyn A + M"), "stderr：{stderr}");
}

#[test]
fn multi_dyn_missing_and_unknown_assoc_binding_rejected() {
    let missing = "\
trait A { type Item; fn get(&self): Self::Item }
trait B { fn b(&self): i64 }
fn f(x: &dyn A + B) {}
fn main() {}
";
    let stderr = check_diag("assoc-missing", missing);
    assert!(stderr.contains("LX0253"), "stderr：{stderr}");
    assert!(stderr.contains("Item"), "stderr：{stderr}");

    let unknown = "\
trait A { type Item; fn get(&self): Self::Item }
trait B { fn b(&self): i64 }
fn f(x: &dyn A<Item = i64, Nope = i64> + B) {}
fn main() {}
";
    let stderr = check_diag("assoc-unknown", unknown);
    assert!(stderr.contains("LX0254"), "stderr：{stderr}");
    assert!(stderr.contains("Nope"), "stderr：{stderr}");
}

#[test]
fn multi_dyn_shared_cannot_become_mut_rejected() {
    let src = "\
trait A { fn a(&self): i64 }
trait B { fn b(&self): i64 }
struct S {}
impl A for S { fn a(&self): i64 { 1 } }
impl B for S { fn b(&self): i64 { 2 } }
fn main() {
    let mut s = S {}
    let d: &dyn A + B = &s
    let m: &mut dyn A + B = d
}
";
    let stderr = check_diag("shared-to-mut", src);
    assert!(stderr.contains("LX0211"), "stderr：{stderr}");
}

#[test]
fn multi_dyn_missing_member_impl_rejected() {
    let src = "\
trait A { fn a(&self): i64 }
trait B { fn b(&self): i64 }
struct S {}
impl A for S { fn a(&self): i64 { 1 } }
fn main() {
    let s = S {}
    let d: &dyn A + B = &s
}
";
    let stderr = check_diag("missing-member", src);
    assert!(stderr.contains("LX0211"), "stderr：{stderr}");
}

#[test]
fn multi_dyn_redundant_member_canonicalized() {
    // `dyn Child + Parent` 中 Parent 已被 Child 蕴含，退化为 `dyn Child`。
    let src = "\
trait Parent { fn p(&self): i64 }
trait Child: Parent { fn c(&self): i64 }
struct S {}
impl Parent for S { fn p(&self): i64 { 1 } }
impl Child for S { fn c(&self): i64 { 2 } }
fn main() {
    let s = S {}
    let d: &dyn Child + Parent = &s
    println(d.p())
    println(d.c())
}
";
    let path = write_temp("redundant", src);
    let out = run_lx(&["run", path.to_str().unwrap()]);
    let _ = std::fs::remove_file(&path);
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert_eq!(stdout, "1\n2\n");
}
