//! 拥有式 trait object（`dyn Trait` / `Box<dyn Trait>`）与 `Box<T>` 端到端回归。
//!
//! 覆盖：
//! - `Box::new` 装箱、`Box<dyn Trait>`/`dyn Trait` 等价互转、具体值隐式装箱
//! - 拥有式 trait object 方法调用（`&self`/`&mut self`）、`&owning_dyn` 借出
//! - `dyn Child` → `dyn Parent` 向上强转、关联类型绑定
//! - 内建 trait object（Display/Eq/Ord/Hash）拥有式形式与 `println` 后仍析构
//! - 用户 `drop` 对 `Box<T>` / 拥有式 trait object 恰好调用一次（含结构体字段、`Vec<dyn Trait>`）
//! - 负向：`Box::new(dyn)` / `Box<Box<T>>` / 非法 `Box<T>` 实参（LX0211）、
//!   `Box::new` 参数个数（LX0210）、拥有式 trait object 作全局（LX0372）、
//!   不可变拥有式对象调 `&mut self`（LX0204）、未知 trait（LX0263）、对象安全（LX0264）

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
    let path = std::env::temp_dir().join(format!("lx-dynowned-{}-{name}.lx", std::process::id()));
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
4
rect
12
1
25
25
circle
4
rect
circle
circle
2
12
9
drop tally 12
drop tally 2
Tally(3)
Tally(3)
true
false
true
false
true
14
drop tally 4
drop tally 2
drop tally 1
drop tally 2
drop tally 1
drop tally 1
drop tally 3
box
field
leaf(print)
2
direct
drop leaf direct
drop leaf print
drop leaf field
drop leaf box
16
7
";

#[test]
fn dyn_owned_core_matches_expectation() {
    let entry = repo_root().join("tests/core/dyn_owned.lx");
    assert!(entry.exists(), "找不到用例：{}", entry.display());
    let out = run_lx(&["run", entry.to_str().unwrap()]);
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert_eq!(stdout, WANT, "stderr:\n{stderr}");
}

#[test]
fn dyn_owned_split_matches_expectation() {
    let entry = repo_root().join("tests/core/dyn_owned.lx");
    let out = run_lx(&["run", "--split", entry.to_str().unwrap()]);
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert_eq!(stdout, WANT, "stderr:\n{stderr}");
}

#[test]
fn box_new_rejects_dyn_and_nested_box() {
    let src = "\
trait Named { fn name(&self): str }
struct S { x: i64 }
impl Named for S { fn name(&self): str { \"s\" } }
fn main() {
    let d: dyn Named = S { x: 1 }
    let a: dyn Named = Box::new(d)
    let b: Box<Box<i64>> = Box::new(Box::new(1))
}
";
    let stderr = check_diag("box-nested", src);
    assert!(stderr.contains("LX0211"), "stderr：{stderr}");
    assert!(stderr.contains("Box::new"), "stderr：{stderr}");
    assert!(stderr.contains("Box<Box"), "stderr：{stderr}");
}

#[test]
fn box_rejects_ref_slice_array_and_wrong_arity() {
    let src = "\
struct S { x: i64 }
fn main() {
    let r: Box<&S> = Box::new(&S { x: 1 })
    let sl: Box<[i64]> = Box::new([1, 2])
    let n: Box<i64> = Box::new()
}
";
    let stderr = check_diag("box-types", src);
    assert!(stderr.contains("LX0211"), "stderr：{stderr}");
    assert!(stderr.contains("Box<T>"), "stderr：{stderr}");
    assert!(stderr.contains("LX0210"), "stderr：{stderr}");
}

#[test]
fn owning_dyn_requires_impl_and_object_safety() {
    let src = "\
trait Shape { fn area(&self): f64 }
struct S { x: i64 }
fn main() {
    let a: dyn Shape = 1
    let b: dyn NoSuch = S { x: 1 }
}
";
    let stderr = check_diag("owning-bad", src);
    assert!(stderr.contains("LX0211"), "stderr：{stderr}");
    assert!(stderr.contains("LX0263"), "stderr：{stderr}");
    assert!(stderr.contains("NoSuch"), "stderr：{stderr}");

    let src = "\
trait ByValue { fn take(self) }
fn main() { let d: dyn ByValue = 1 }
";
    let stderr = check_diag("owning-obj", src);
    assert!(stderr.contains("LX0264"), "stderr：{stderr}");
    assert!(stderr.contains("take"), "stderr：{stderr}");
}

#[test]
fn owning_dyn_global_and_immutable_mut_receiver_rejected() {
    let src = "\
trait C { fn inc(&mut self) }
struct S { x: i64 }
impl C for S { fn inc(&mut self) { self.x = self.x + 1 } }
let g: dyn C = S { x: 1 }
fn main() {
    let d: dyn C = S { x: 2 }
    d.inc()
}
";
    let stderr = check_diag("owning-global", src);
    assert!(stderr.contains("LX0372"), "stderr：{stderr}");
    assert!(stderr.contains("拥有式 trait object"), "stderr：{stderr}");
    assert!(stderr.contains("LX0204"), "stderr：{stderr}");
    assert!(stderr.contains("inc"), "stderr：{stderr}");
}

#[test]
fn owning_dyn_assoc_binding_missing_rejected() {
    let src = "\
trait Seq { type Item; fn first(&self): Self::Item }
struct S { x: i64 }
impl Seq for S { type Item = i64; fn first(&self): i64 { self.x } }
fn main() {
    let s = S { x: 1 }
    let d: dyn Seq = s
}
";
    let stderr = check_diag("owning-assoc", src);
    assert!(stderr.contains("LX0253"), "stderr：{stderr}");
    assert!(stderr.contains("Item"), "stderr：{stderr}");
}
