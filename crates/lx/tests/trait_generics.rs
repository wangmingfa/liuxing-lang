//! 泛型 trait（`trait Trait<T>`）端到端回归。
//!
//! 覆盖：
//! - 具体/泛型 impl、默认方法回落、泛型约束静态分派
//! - `&dyn Trait<T>` / `&mut dyn` / 拥有式 `dyn Trait<T>` / `Box<dyn Trait<T>>`
//! - 泛型函数形参 `&dyn Show<T>` 的实参推断（具体类型与已有 dyn 值）
//! - 泛型父 trait 向上强转（含父 trait 实参变换）、关联类型默认绑定与 dyn 绑定
//! - 模块内泛型 trait、trait 参数约束、嵌套泛型实参、`Vec<dyn Trait<T>>`
//! - 负向：trait 实参个数（LX0238）、未知 trait（LX0249）、泛型约束不满足
//!   （LX0249 / LX0255）、impl 签名不一致（LX0257）、缺关联类型/方法（LX0253 / LX0256）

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
    let path = std::env::temp_dir().join(format!("lx-traitgen-{}-{name}.lx", std::process::id()));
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
7
8
9
hi-lx
8
9
7
7
15
3
15
14
15
6
12
1
7
11
12
13
n:14
1
18
3
";

#[test]
fn trait_generics_core_matches_expectation() {
    let entry = repo_root().join("tests/core/trait_generics.lx");
    assert!(entry.exists(), "找不到用例：{}", entry.display());
    let out = run_lx(&["run", entry.to_str().unwrap()]);
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert_eq!(stdout, WANT, "stderr:\n{stderr}");
}

#[test]
fn trait_generics_split_matches_expectation() {
    let entry = repo_root().join("tests/core/trait_generics.lx");
    let out = run_lx(&["run", "--split", entry.to_str().unwrap()]);
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert_eq!(stdout, WANT, "stderr:\n{stderr}");
}

#[test]
fn generic_trait_arity_errors() {
    let missing = "\
trait Convert<T> { fn conv(&self, x: T): T }
struct X { v: i64 }
impl Convert for X { fn conv(&self, x: i64): i64 { x } }
fn main() {}
";
    let stderr = check_diag("arity-missing", missing);
    assert!(stderr.contains("LX0238"), "stderr：{stderr}");
    assert!(stderr.contains("Convert"), "stderr：{stderr}");
    assert!(!stderr.contains("LX0249"), "不应重复报未定义：{stderr}");

    let extra = "\
trait Named { fn name(&self): str }
fn f<T: Named<i64>>(x: T) {}
fn main() {}
";
    let stderr = check_diag("arity-extra", extra);
    assert!(stderr.contains("LX0238"), "stderr：{stderr}");
    assert!(stderr.contains("不是泛型 trait"), "stderr：{stderr}");

    let two = "\
trait Pair<K, V> { fn first(&self): K }
struct X { v: i64 }
impl Pair<i64> for X { fn first(&self): i64 { self.v } }
fn main() {}
";
    let stderr = check_diag("arity-two", two);
    assert!(stderr.contains("LX0238"), "stderr：{stderr}");
    assert!(stderr.contains("需要 2 个类型实参"), "stderr：{stderr}");
}

#[test]
fn generic_trait_bound_unsatisfied_and_param_bound() {
    let src = "\
trait Convert<T> { fn conv(&self, x: T): T }
struct X { v: i64 }
impl Convert<i64> for X { fn conv(&self, x: i64): i64 { x } }
fn f<T: Convert<str>>(x: T) {}
fn main() { let x = X { v: 1 }; f(x) }
";
    let stderr = check_diag("bound-unsat", src);
    assert!(stderr.contains("LX0249"), "stderr：{stderr}");
    assert!(stderr.contains("Convert<str>"), "stderr：{stderr}");

    let param = "\
struct NoDisp { x: i64 }
trait Boxed<T: Display> { fn show(&self, x: T): str }
struct Q {}
impl Boxed<NoDisp> for Q { fn show(&self, x: NoDisp): str { \"x\" } }
fn main() {}
";
    let stderr = check_diag("param-bound", param);
    assert!(stderr.contains("LX0255"), "stderr：{stderr}");
    assert!(stderr.contains("Display"), "stderr：{stderr}");
}

#[test]
fn generic_trait_unknown_and_impl_errors() {
    let unknown = "\
struct X { v: i64 }
impl Nope<i64> for X {}
fn main() {}
";
    let stderr = check_diag("unknown", unknown);
    assert!(stderr.contains("LX0249"), "stderr：{stderr}");
    assert!(stderr.contains("Nope<i64>"), "stderr：{stderr}");

    let sig = "\
trait Convert<T> { fn conv(&self, x: T): T }
struct X { v: i64 }
impl Convert<i64> for X { fn conv(&self, x: str): str { \"x\" } }
fn main() {}
";
    let stderr = check_diag("sig", sig);
    assert!(stderr.contains("LX0257"), "stderr：{stderr}");
    assert!(stderr.contains("Convert<i64>"), "stderr：{stderr}");

    let assoc = "\
trait Batch<T> { type Out; fn get(&self): Self::Out }
struct X { v: i64 }
impl Batch<i64> for X {}
fn main() {}
";
    let stderr = check_diag("assoc", assoc);
    assert!(stderr.contains("LX0253"), "stderr：{stderr}");
    assert!(stderr.contains("LX0256"), "stderr：{stderr}");
    assert!(stderr.contains("Batch<i64>"), "stderr：{stderr}");
}
