//! 同一类型实现同一泛型 trait 的多个实参实例。
//!
//! 覆盖：具体调用按实参消歧、无参方法按期望返回类型消歧、泛型约束多实例、
//! 默认方法绑定当前实例、dyn trait object 按完整实参区分、泛型 impl 模板、
//! 泛型 trait 泛型方法共存，以及歧义 `LX0262` / 重复实例 `LX0231` 诊断。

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
    let path = std::env::temp_dir().join(format!("lx-multitrait-{}-{name}.lx", std::process::id()));
    std::fs::write(&path, src).unwrap();
    path
}

fn check_ok(name: &str, src: &str) {
    let path = write_temp(name, src);
    let out = run_lx(&["check", path.to_str().unwrap()]);
    let _ = std::fs::remove_file(&path);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "应通过：{name}\nstderr:\n{stderr}");
}

fn check_diag(name: &str, src: &str) -> String {
    let path = write_temp(name, src);
    let out = run_lx(&["check", path.to_str().unwrap()]);
    let _ = std::fs::remove_file(&path);
    assert_eq!(out.status.code(), Some(1), "应报错：{name}");
    String::from_utf8_lossy(&out.stderr).into_owned()
}

const WANT: &str = "\
8
x:ok
12
x:x:a
9
yo
8/x:ok
9
x:dyn
11
x:x:b
4
z
13
os
13
i7:k:v
st:k:w
";

#[test]
fn trait_multi_instance_core_matches_expectation() {
    let entry = repo_root().join("tests/core/trait_multi_instance.lx");
    assert!(entry.exists(), "找不到用例：{}", entry.display());
    let out = run_lx(&["run", entry.to_str().unwrap()]);
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert_eq!(stdout, WANT, "stderr:\n{stderr}");
}

#[test]
fn trait_multi_instance_split_matches_expectation() {
    let entry = repo_root().join("tests/core/trait_multi_instance.lx");
    let out = run_lx(&["run", "--split", entry.to_str().unwrap()]);
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert_eq!(stdout, WANT, "stderr:\n{stderr}");
}

#[test]
fn ambiguous_no_arg_call_rejected() {
    let src = "\
trait Pick<T> { fn pick(&self): T }
struct P {}
impl Pick<i64> for P { fn pick(&self): i64 { 1 } }
impl Pick<str> for P { fn pick(&self): str { \"a\" } }
fn main() { let p = P {}; let x = p.pick() }
";
    let stderr = check_diag("ambiguous-no-arg", src);
    assert!(stderr.contains("LX0262"), "stderr：{stderr}");
    assert!(stderr.contains("Pick<i64>"), "stderr：{stderr}");
    assert!(stderr.contains("Pick<str>"), "stderr：{stderr}");
}

#[test]
fn expected_return_type_disambiguates_no_arg_call() {
    let src = "\
trait Pick<T> { fn pick(&self): T }
struct P {}
impl Pick<i64> for P { fn pick(&self): i64 { 1 } }
impl Pick<str> for P { fn pick(&self): str { \"a\" } }
fn pick_both(p: &P): str {
    let a: i64 = p.pick()
    let b: str = p.pick()
    `${a}${b}`
}
fn main() { let p = P {}; println(pick_both(&p)) }
";
    check_ok("expected-ret", src);
}

#[test]
fn duplicate_same_trait_instance_rejected() {
    let src = "\
trait Convert<T> { fn convert(&self, x: T): T }
struct X {}
impl Convert<i64> for X { fn convert(&self, x: i64): i64 { x } }
impl Convert<i64> for X { fn convert(&self, x: i64): i64 { x + 1 } }
fn main() {}
";
    let stderr = check_diag("duplicate-instance", src);
    assert!(stderr.contains("LX0231"), "stderr：{stderr}");
    assert!(stderr.contains("Convert<i64>"), "stderr：{stderr}");
}

#[test]
fn wrong_argument_type_uses_candidate_error() {
    let src = "\
trait Convert<T> { fn convert(&self, x: T): T }
struct X {}
impl Convert<i64> for X { fn convert(&self, x: i64): i64 { x } }
impl Convert<str> for X { fn convert(&self, x: str): str { x } }
fn main() { let x = X {}; println(x.convert(true)) }
";
    let stderr = check_diag("wrong-arg", src);
    assert!(
        stderr.contains("LX0211") || stderr.contains("LX0220"),
        "stderr：{stderr}"
    );
}

#[test]
fn dyn_object_uses_full_trait_args() {
    let src = "\
trait Name<T> { fn name(&self): T }
struct N {}
impl Name<i64> for N { fn name(&self): i64 { 7 } }
impl Name<str> for N { fn name(&self): str { \"n\" } }
fn a(x: &dyn Name<i64>): i64 { x.name() }
fn b(x: &dyn Name<str>): str { x.name() }
fn main() { let n = N {}; println(a(&n)); println(b(&n)) }
";
    check_ok("dyn-args", src);
}
