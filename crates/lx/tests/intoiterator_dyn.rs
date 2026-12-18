//! 内建 `IntoIterator` trait object 端到端回归。
//!
//! 覆盖：
//! - 用户类型 `impl IntoIterator` 的 `for x in f` / `for x in &f` / `into_iter()`
//! - `&dyn IntoIterator<Item = T>` / `&mut dyn` / 拥有式 `dyn` / `Box<dyn>` 迭代与显式 `into_iter()`
//! - 用户类型、Vec、数组、切片、Iter 句柄、泛型 impl、子 trait 向上强转
//! - 负向：缺 `Item` 绑定（LX0253）、impl 缺关联类型/方法（LX0253/LX0256）、强转类型不匹配（LX0211）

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
    let path = std::env::temp_dir().join(format!("lx-intodyn-{}-{name}.lx", std::process::id()));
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
6
6
6
6
6
6
foo
30
15
15
24
15
15
6
2
11
";

#[test]
fn intoiterator_dyn_core_matches_expectation() {
    let entry = repo_root().join("tests/core/intoiterator_dyn.lx");
    assert!(entry.exists(), "找不到用例：{}", entry.display());
    let out = run_lx(&["run", entry.to_str().unwrap()]);
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert_eq!(stdout, WANT, "stderr:\n{stderr}");
}

#[test]
fn intoiterator_dyn_negative_missing_item_binding() {
    let src = "\
fn f(x: &dyn IntoIterator): i64 { 0 }
fn main() {}
";
    let stderr = check_diag("missing-binding", src);
    assert!(stderr.contains("LX0253"), "stderr：{stderr}");
    assert!(stderr.contains("Item"), "stderr：{stderr}");
}

#[test]
fn intoiterator_dyn_negative_impl_missing_item() {
    let src = "\
struct Foo { v: Vec<i32> }
impl IntoIterator for Foo {
    fn into_iter(&self): Iter<i32> { self.v.iter() }
}
fn main() {}
";
    let stderr = check_diag("missing-item", src);
    assert!(stderr.contains("LX0253"), "stderr：{stderr}");
    assert!(stderr.contains("Item"), "stderr：{stderr}");
}

#[test]
fn intoiterator_dyn_negative_impl_missing_method() {
    let src = "\
struct Foo { v: Vec<i32> }
impl IntoIterator for Foo {
    type Item = i32
}
fn main() {}
";
    let stderr = check_diag("missing-method", src);
    assert!(stderr.contains("LX0256"), "stderr：{stderr}");
    assert!(stderr.contains("into_iter"), "stderr：{stderr}");
}

#[test]
fn intoiterator_dyn_negative_binding_mismatch() {
    let src = "\
fn use_it(x: &dyn IntoIterator<Item = str>): i32 { 0 }
fn main() {
    let mut v: Vec<i32> = Vec::new()
    v.push(1)
    println(use_it(&v))
}
";
    let stderr = check_diag("binding-mismatch", src);
    assert!(stderr.contains("LX0211"), "stderr：{stderr}");
    assert!(stderr.contains("IntoIterator"), "stderr：{stderr}");
}

#[test]
fn intoiterator_dyn_mut_and_owned_compile() {
    let src = "\
struct Foo { v: Vec<i32> }
impl IntoIterator for Foo {
    type Item = i32
    fn into_iter(&self): Iter<i32> { self.v.iter() }
}
fn sum(x: &mut dyn IntoIterator<Item = i32>): i32 {
    let mut s = 0
    for e in x {
        s = s + e
    }
    s
}
fn main() {
    let mut f = Foo { v: Vec::new() }
    f.v.push(3)
    println(sum(&mut f))
    let owned: dyn IntoIterator<Item = i32> = f
    let mut t = 0
    for e in owned {
        t = t + e
    }
    println(t)
    let boxed: Box<dyn IntoIterator<Item = i32>> = Box::new(Foo { v: Vec::new() })
    let mut u = 0
    for e in boxed {
        u = u + e
    }
    println(u)
}
";
    let path = write_temp("mut-owned", src);
    let out = run_lx(&["run", path.to_str().unwrap()]);
    let _ = std::fs::remove_file(&path);
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert_eq!(stdout, "3\n3\n0\n", "stderr:\n{stderr}");
}
