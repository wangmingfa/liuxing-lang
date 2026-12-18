//! trait 方法自身泛型参数端到端回归。
//!
//! 覆盖：
//! - trait 方法泛型声明/impl/默认泛型方法回落（具体与泛型 impl 目标）
//! - 泛型约束分派调用泛型方法、方法泛型 bounds 引用 trait 参数
//! - 泛型 trait + 方法泛型参数组合、方法泛型参数重命名、多泛型参数、模块路径
//! - 负向：方法泛型个数/约束不一致（LX0257）、约束不满足/未知 trait（LX0249）、
//!   泛型方法对象安全（LX0264）、类型参数重名（LX0231）、缺必需方法（LX0256）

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
    let path = std::env::temp_dir().join(format!("lx-traitmgen-{}-{name}.lx", std::process::id()));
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
5
a:6
7
8
9!
ok
12
12
12
4
5
4:hi
4
m
4:3
9
w
9:ww
12
d
12:13
b
k:11
";

#[test]
fn trait_method_generics_core_matches_expectation() {
    let entry = repo_root().join("tests/core/trait_method_generics.lx");
    assert!(entry.exists(), "找不到用例：{}", entry.display());
    let out = run_lx(&["run", entry.to_str().unwrap()]);
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert_eq!(stdout, WANT, "stderr:\n{stderr}");
}

#[test]
fn trait_method_generics_split_matches_expectation() {
    let entry = repo_root().join("tests/core/trait_method_generics.lx");
    let out = run_lx(&["run", "--split", entry.to_str().unwrap()]);
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert_eq!(stdout, WANT, "stderr:\n{stderr}");
}

#[test]
fn trait_method_generic_arity_and_bounds_mismatch() {
    let missing = "\
trait M { fn id<U>(&self, x: U): U }
struct A {}
impl M for A { fn id(&self, x: i64): i64 { x } }
fn main() {}
";
    let stderr = check_diag("arity-missing", missing);
    assert!(stderr.contains("LX0257"), "stderr：{stderr}");
    assert!(stderr.contains("类型参数个数不一致"), "stderr：{stderr}");

    let extra = "\
trait M { fn id<U>(&self, x: U): U }
struct A {}
impl M for A { fn id<U, V>(&self, x: U): U { x } }
fn main() {}
";
    let stderr = check_diag("arity-extra", extra);
    assert!(stderr.contains("LX0257"), "stderr：{stderr}");
    assert!(stderr.contains("trait 要求 1 个"), "stderr：{stderr}");

    let bound = "\
trait M { fn tag<U: Display>(&self, x: U): str }
struct A {}
impl M for A { fn tag<U>(&self, x: U): str { \"x\" } }
fn main() {}
";
    let stderr = check_diag("bound-missing", bound);
    assert!(stderr.contains("LX0257"), "stderr：{stderr}");
    assert!(stderr.contains("约束不一致"), "stderr：{stderr}");
    assert!(stderr.contains("Display"), "stderr：{stderr}");
}

#[test]
fn trait_method_generic_bound_errors() {
    let unsat = "\
struct NoDisp { x: i64 }
trait M { fn tag<U: Display>(&self, x: U): str }
struct A {}
impl M for A { fn tag<U: Display>(&self, x: U): str { \"x\" } }
fn main() { let a = A {}; println(a.tag(NoDisp { x: 1 })) }
";
    let stderr = check_diag("bound-unsat", unsat);
    assert!(stderr.contains("LX0249"), "stderr：{stderr}");
    assert!(stderr.contains("NoDisp"), "stderr：{stderr}");
    assert!(stderr.contains("Display"), "stderr：{stderr}");

    let unknown = "\
trait M { fn tag<U: Nope>(&self, x: U): str }
fn main() {}
";
    let stderr = check_diag("bound-unknown", unknown);
    assert!(stderr.contains("LX0249"), "stderr：{stderr}");
    assert!(stderr.contains("Nope"), "stderr：{stderr}");
}

#[test]
fn trait_method_generic_object_safety() {
    let borrow = "\
trait M { fn id<U>(&self, x: U): U }
struct A {}
impl M for A { fn id<U>(&self, x: U): U { x } }
fn main() { let a = A {}; let d: &dyn M = &a }
";
    let stderr = check_diag("dyn-borrow", borrow);
    assert!(stderr.contains("LX0264"), "stderr：{stderr}");
    assert!(
        stderr.contains("泛型方法不能用于 trait object"),
        "stderr：{stderr}"
    );

    let boxed = "\
trait M { fn id<U>(&self, x: U): U }
struct A {}
impl M for A { fn id<U>(&self, x: U): U { x } }
fn main() { let b: Box<dyn M> = Box::new(A {}) }
";
    let stderr = check_diag("dyn-box", boxed);
    assert!(stderr.contains("LX0264"), "stderr：{stderr}");
    assert!(
        stderr.contains("泛型方法不能用于 trait object"),
        "stderr：{stderr}"
    );
}

#[test]
fn trait_method_generic_collision_and_missing() {
    let trait_collision = "\
trait M<T> { fn id<T>(&self, x: T): T }
fn main() {}
";
    let stderr = check_diag("trait-collision", trait_collision);
    assert!(stderr.contains("LX0231"), "stderr：{stderr}");
    assert!(stderr.contains("与 trait 泛型参数重名"), "stderr：{stderr}");

    let impl_collision = "\
trait M<T> { fn id<U>(&self, x: U): U }
struct W<V> { v: V }
impl<V> M<V> for W<V> { fn id<V>(&self, x: V): V { x } }
fn main() {}
";
    let stderr = check_diag("impl-collision", impl_collision);
    assert!(stderr.contains("LX0231"), "stderr：{stderr}");
    assert!(
        stderr.contains("与 impl 目标泛型参数重名"),
        "stderr：{stderr}"
    );

    let missing = "\
trait M { fn id<U>(&self, x: U): U }
struct A {}
impl M for A {}
fn main() {}
";
    let stderr = check_diag("missing", missing);
    assert!(stderr.contains("LX0256"), "stderr：{stderr}");
    assert!(stderr.contains("id"), "stderr：{stderr}");
}
