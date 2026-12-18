//! trait 异步方法支持 trait object 端到端回归。
//!
//! 覆盖：
//! - `&dyn Trait` / `&mut dyn Trait` / 拥有式 `dyn Trait` / `Box<dyn Trait>` 调用 async 方法并 `.await`
//! - 多实现类型、同步/异步/blocking 混用、默认 async 方法、`yield_now()` 真挂起
//! - trait 泛型参数、关联类型绑定、父 trait 向上强转、`with_timeout`
//! - 负向：泛型方法对象安全（LX0264）、`&mut self` 需 `&mut dyn`（LX0204）、
//!   嵌套 await（E0408）、非 async 上下文 await（E0404）、泛型 async 方法（LX0301）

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
    let path = std::env::temp_dir().join(format!("lx-traitdyn-{}-{name}.lx", std::process::id()));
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

fn check_ok(name: &str, src: &str) {
    let path = write_temp(name, src);
    let out = run_lx(&["check", path.to_str().unwrap()]);
    let _ = std::fs::remove_file(&path);
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
}

const WANT: &str = "\
25
48
5
11
6
14
ok
18
ls
w:7:hi w
5
";

#[test]
fn trait_async_dyn_core_matches_expectation() {
    let entry = repo_root().join("tests/core/trait_async_dyn.lx");
    assert!(entry.exists(), "找不到用例：{}", entry.display());
    let out = run_lx(&["run", entry.to_str().unwrap()]);
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert_eq!(stdout, WANT, "stderr:\n{stderr}");
}

#[test]
fn trait_async_dyn_with_timeout_and_task_group() {
    let src = "\
trait Fetcher { async fn fetch(&self, x: i64): i64 }
struct S { n: i64 }
impl Fetcher for S {
    async fn fetch(&self, x: i64): i64 { sleep(1).await; x + self.n }
}
struct F { n: i64 }
impl Fetcher for F {
    async fn fetch(&self, x: i64): i64 { x + self.n }
}
async fn run(f: &dyn Fetcher): i64 {
    let a = with_timeout(monotonic_ms() + 1000, f.fetch(3)).await
    match a {
        Ok(v) => v,
        Err(_) => -1
    }
}
async fn main() {
    let s = S { n: 2 }
    let r1 = run(&s).await
    println(r1)
    let f = F { n: 9 }
    let r2 = run(&f).await
    println(r2)
}
";
    let path = write_temp("timeout", src);
    let out = run_lx(&["run", path.to_str().unwrap()]);
    let _ = std::fs::remove_file(&path);
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert_eq!(stdout, "5\n12\n", "stderr:\n{stderr}");
}

#[test]
fn trait_async_dyn_negative_generic_method() {
    let src = "\
trait Gen { fn tag<T>(&self, x: T): i64 }
struct S { n: i64 }
impl Gen for S { fn tag<T>(&self, x: T): i64 { self.n } }
fn f(x: &dyn Gen): i64 { x.tag(1) }
fn main() { let s = S { n: 1 }; println(f(&s)) }
";
    let stderr = check_diag("generic-method", src);
    assert!(stderr.contains("LX0264"), "stderr：{stderr}");
    assert!(
        stderr.contains("泛型方法不能用于 trait object"),
        "stderr：{stderr}"
    );
}

#[test]
fn trait_async_dyn_negative_mut_receiver() {
    let src = "\
trait BadMut { async fn bump(&mut self): i64 }
struct S { n: i64 }
impl BadMut for S { async fn bump(&mut self): i64 { self.n } }
async fn f(x: &dyn BadMut): i64 { x.bump().await }
async fn main() {
    let s = S { n: 1 }
    let r = f(&s).await
    println(r)
}
";
    let stderr = check_diag("mut-receiver", src);
    assert!(stderr.contains("LX0204"), "stderr：{stderr}");
    assert!(stderr.contains("&mut dyn BadMut"), "stderr：{stderr}");
}

#[test]
fn trait_async_dyn_negative_await_positions() {
    let nested = "\
trait Fetcher { async fn fetch(&self, x: i64): i64 }
struct S { n: i64 }
impl Fetcher for S { async fn fetch(&self, x: i64): i64 { x + self.n } }
async fn f(x: &dyn Fetcher): i64 {
    println(x.fetch(1).await)
    0
}
async fn main() {
    let s = S { n: 1 }
    let r = f(&s).await
    println(r)
}
";
    let stderr = check_diag("nested-await", nested);
    assert!(stderr.contains("E0408"), "stderr：{stderr}");

    let non_async = "\
trait Fetcher { async fn fetch(&self, x: i64): i64 }
struct S { n: i64 }
impl Fetcher for S { async fn fetch(&self, x: i64): i64 { x + self.n } }
fn f(x: &dyn Fetcher): i64 {
    let a = x.fetch(1).await
    a
}
fn main() { let s = S { n: 1 }; println(f(&s)) }
";
    let stderr = check_diag("non-async-await", non_async);
    assert!(stderr.contains("E0404"), "stderr：{stderr}");
}

#[test]
fn trait_async_dyn_negative_generic_async_method() {
    let src = "\
trait M { async fn f<U>(&self, x: U): U }
fn main() {}
";
    let stderr = check_diag("generic-async", src);
    assert!(stderr.contains("LX0301"), "stderr：{stderr}");
}

#[test]
fn trait_async_dyn_object_safety_compiles() {
    let borrow = "\
trait Fetcher { async fn fetch(&self): i64 }
struct F { n: i64 }
impl Fetcher for F { async fn fetch(&self): i64 { self.n } }
fn main() { let f = F { n: 1 }; let d: &dyn Fetcher = &f }
";
    check_ok("dyn-borrow", borrow);

    let boxed = "\
trait Fetcher { async fn fetch(&self): i64 }
struct F { n: i64 }
impl Fetcher for F { async fn fetch(&self): i64 { self.n } }
fn main() { let b: Box<dyn Fetcher> = Box::new(F { n: 1 }) }
";
    check_ok("dyn-box", boxed);
}
