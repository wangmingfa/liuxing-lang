//! trait 方法 `async` / `blocking` 支持端到端回归。
//!
//! 覆盖：
//! - `async fn` trait 声明/impl/默认 async 方法体（await 调用其他方法、多目标回落）
//! - 泛型 trait + async 方法、关联类型 `Self::Out`、async 默认方法调用同步默认方法
//! - 泛型约束分派到 async/blocking 方法
//! - `blocking fn` trait 声明/impl/默认体、泛型约束与 trait object 调用
//! - 负向：async/blocking 修饰不一致（LX0257）、同时标 async+blocking（LX0302）、
//!   泛型 async 方法/泛型 impl（LX0301）、异步方法对象安全（LX0264）、
//!   async 上下文调用 blocking trait 方法（E0520）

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
    let path = std::env::temp_dir().join(format!("lx-traitam-{}-{name}.lx", std::process::id()));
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

const WANT_ASYNC: &str = "\
9
3
6
11
21
7
7
8
8
5
m:4
";

const WANT_BLOCKING: &str = "\
12
30
18
21
";

#[test]
fn trait_async_methods_core_matches_expectation() {
    let entry = repo_root().join("tests/core/trait_async_methods.lx");
    assert!(entry.exists(), "找不到用例：{}", entry.display());
    let out = run_lx(&["run", entry.to_str().unwrap()]);
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert_eq!(stdout, WANT_ASYNC, "stderr:\n{stderr}");
}

#[test]
fn trait_blocking_methods_core_matches_expectation() {
    let entry = repo_root().join("tests/core/trait_blocking_methods.lx");
    assert!(entry.exists(), "找不到用例：{}", entry.display());
    let out = run_lx(&["run", entry.to_str().unwrap()]);
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert_eq!(stdout, WANT_BLOCKING, "stderr:\n{stderr}");
}

#[test]
fn trait_async_blocking_modifier_mismatch() {
    let not_async = "\
trait Fetcher { async fn fetch(&self): i64 }
struct F { n: i64 }
impl Fetcher for F { fn fetch(&self): i64 { self.n } }
fn main() {}
";
    let stderr = check_diag("not-async", not_async);
    assert!(stderr.contains("LX0257"), "stderr：{stderr}");
    assert!(stderr.contains("`async` 修饰不一致"), "stderr：{stderr}");

    let extra_async = "\
trait Fetcher { fn fetch(&self): i64 }
struct F { n: i64 }
impl Fetcher for F { async fn fetch(&self): i64 { self.n } }
fn main() {}
";
    let stderr = check_diag("extra-async", extra_async);
    assert!(stderr.contains("LX0257"), "stderr：{stderr}");
    assert!(stderr.contains("`async` 修饰不一致"), "stderr：{stderr}");

    let not_blocking = "\
trait Worker { blocking fn work(&self): i64 }
struct W { k: i64 }
impl Worker for W { fn work(&self): i64 { self.k } }
fn main() {}
";
    let stderr = check_diag("not-blocking", not_blocking);
    assert!(stderr.contains("LX0257"), "stderr：{stderr}");
    assert!(stderr.contains("`blocking` 修饰不一致"), "stderr：{stderr}");
}

#[test]
fn trait_async_blocking_invalid_combinations() {
    let both = "\
trait M { async blocking fn f(&self): i64 }
fn main() {}
";
    let stderr = check_diag("both", both);
    assert!(stderr.contains("LX0302"), "stderr：{stderr}");
    assert!(stderr.contains("不能同时标 `blocking`"), "stderr：{stderr}");

    let generic_async = "\
trait M { async fn f<U>(&self, x: U): U }
fn main() {}
";
    let stderr = check_diag("generic-async", generic_async);
    assert!(stderr.contains("LX0301"), "stderr：{stderr}");
    assert!(stderr.contains("泛型 `async fn f`"), "stderr：{stderr}");

    let generic_impl = "\
trait Fetcher { async fn fetch(&self): i64 }
struct W<T> { v: T }
impl<T> Fetcher for W<T> { async fn fetch(&self): i64 { 1 } }
fn main() {}
";
    let stderr = check_diag("generic-impl", generic_impl);
    assert!(stderr.contains("LX0301"), "stderr：{stderr}");
    assert_eq!(
        stderr.matches("LX0301").count(),
        1,
        "不应重复报错：{stderr}"
    );
}

#[test]
fn trait_async_method_object_safety() {
    // 异步方法已允许用于 trait object；泛型方法仍不满足对象安全。
    let borrow = "\
trait Fetcher { async fn fetch(&self): i64 }
struct F { n: i64 }
impl Fetcher for F { async fn fetch(&self): i64 { self.n } }
fn main() { let f = F { n: 1 }; let d: &dyn Fetcher = &f }
";
    let path = write_temp("dyn-borrow", borrow);
    let out = run_lx(&["check", path.to_str().unwrap()]);
    let _ = std::fs::remove_file(&path);
    assert!(
        out.status.success(),
        "stderr：{}",
        String::from_utf8_lossy(&out.stderr)
    );

    let boxed = "\
trait Fetcher { async fn fetch(&self): i64 }
struct F { n: i64 }
impl Fetcher for F { async fn fetch(&self): i64 { self.n } }
fn main() { let b: Box<dyn Fetcher> = Box::new(F { n: 1 }) }
";
    let path = write_temp("dyn-box", boxed);
    let out = run_lx(&["check", path.to_str().unwrap()]);
    let _ = std::fs::remove_file(&path);
    assert!(
        out.status.success(),
        "stderr：{}",
        String::from_utf8_lossy(&out.stderr)
    );

    let generic = "\
trait Gen { fn tag<T>(&self, x: T): i64 }
struct F { n: i64 }
impl Gen for F { fn tag<T>(&self, x: T): i64 { self.n } }
fn main() { let f = F { n: 1 }; let d: &dyn Gen = &f }
";
    let stderr = check_diag("dyn-generic", generic);
    assert!(stderr.contains("LX0264"), "stderr：{stderr}");
    assert!(
        stderr.contains("泛型方法不能用于 trait object"),
        "stderr：{stderr}"
    );
}

#[test]
fn trait_blocking_method_rejected_in_async_context() {
    let src = "\
trait Worker { blocking fn work(&self): i64 }
struct W { k: i64 }
impl Worker for W { blocking fn work(&self): i64 { self.k } }
async fn main() { let w = W { k: 1 }; let v = w.work(); println(v) }
";
    let stderr = check_diag("blocking-in-async", src);
    assert!(stderr.contains("E0520"), "stderr：{stderr}");
    assert!(stderr.contains("blocking fn `work`"), "stderr：{stderr}");
}
