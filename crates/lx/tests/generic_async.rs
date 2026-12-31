//! 泛型 `async fn` 与泛型 impl 的 async 方法端到端回归。
//!
//! 覆盖：
//! - 泛型自由 async fn（无挂起 / yield_now / 多类型参数 / 元组返回 / raise）
//! - 泛型 impl 目标的 async 固有方法、方法自身泛型、静态关联泛型方法
//! - 泛型 impl 目标的 async trait impl 与默认 async 方法回落
//! - 泛型 async fn 里通过泛型约束调用 async 方法
//! - spawn 与 with_timeout 组合；整段与 `--split` 输出一致
//! - 负向：trait 声明的泛型 async 方法仍报 LX0301；泛型 async 直接递归 E0402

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
    let path = std::env::temp_dir().join(format!("lx-ga-{}-{name}.lx", std::process::id()));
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
1
hi
a
7
yes
5
10
20
77
20
z
1
2.5
ok
9:4
12
11
timed
42
";

#[test]
fn generic_async_core_matches_expectation() {
    let entry = repo_root().join("tests/core/generic_async.lx");
    assert!(entry.exists(), "找不到用例：{}", entry.display());
    let out = run_lx(&["run", entry.to_str().unwrap()]);
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert_eq!(stdout, WANT, "stderr:\n{stderr}");
    assert!(stderr.is_empty(), "stderr:\n{stderr}");
}

#[test]
fn generic_async_split_matches_expectation() {
    let entry = repo_root().join("tests/core/generic_async.lx");
    let out = run_lx(&["run", "--split", entry.to_str().unwrap()]);
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert_eq!(stdout, WANT, "stderr:\n{stderr}");
    assert!(stderr.is_empty(), "stderr:\n{stderr}");
}

#[test]
fn trait_decl_generic_async_method_still_rejected() {
    let src = "\
trait M { async fn f<U>(&self, x: U): U }
fn main() {}
";
    let stderr = check_diag("trait-generic", src);
    assert!(stderr.contains("LX0301"), "stderr：{stderr}");
    assert!(stderr.contains("泛型 `async fn f`"), "stderr：{stderr}");
}

#[test]
fn generic_async_direct_recursion_rejected() {
    let src = "\
async fn rec<T>(x: T): T {
    rec(x).await
}
fn main() {}
";
    let stderr = check_diag("recursive", src);
    assert!(stderr.contains("E0402"), "stderr：{stderr}");
}

#[test]
fn builtin_target_async_method_still_rejected() {
    let src = "\
impl<T> Vec<T> {
    async fn wait_len(&self): i64 { 1 }
}
fn main() {}
";
    let stderr = check_diag("builtin", src);
    assert!(stderr.contains("LX0301"), "stderr：{stderr}");
}
