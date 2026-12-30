//! 具体 `Box<T>` 字段访问、`*b` 解引用与析构回归。
//!
//! 覆盖：
//! - `*b` Copy 读/非 Copy 移出、`*b =` 整体赋值、`b.field` 读写与嵌套字段写
//! - `b.method()` 自动解引用（`&self`/`&mut self`/按值 `self`）、`&*b`/`&mut *b`、`&Box<T>`/`&mut Box<T>`
//! - 部分字段移动与 Box/内层析构不重复
//! - 递归 `Node { next: Box<Node>? }` 构造、按值/按引用遍历、用户 `drop` 恰一次
//! - `--split` 模式一致
//! - 负向：不可变 `b.field =` 报 LX0204、移动后访问报 LX0201、`Box<dyn Trait>` 仍不可普通解引用/字段访问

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
    let path = std::env::temp_dir().join(format!("lx-boxowned-{}-{name}.lx", std::process::id()));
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
5
9
9
10
2
5
6
7
2
boxed
13
7
left
right
moved
9
6
drop node
drop node
9
drop node
drop node
drop node
drop boxed moved
drop leaf left
drop leaf right
drop boxed boxed
";

#[test]
fn box_owned_core_matches_expectation() {
    let entry = repo_root().join("tests/core/box_owned.lx");
    assert!(entry.exists(), "找不到用例：{}", entry.display());
    let out = run_lx(&["run", entry.to_str().unwrap()]);
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert_eq!(stdout, WANT, "stderr:\n{stderr}");
}

#[test]
fn box_owned_split_matches_expectation() {
    let entry = repo_root().join("tests/core/box_owned.lx");
    let out = run_lx(&["run", "--split", entry.to_str().unwrap()]);
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert_eq!(stdout, WANT, "stderr:\n{stderr}");
}

#[test]
fn box_field_write_requires_mutability() {
    let src = "\
struct S { v: i64 }
fn main() {
    let b = Box::new(S { v: 1 })
    b.v = 2
}
";
    let stderr = check_diag("immut-field", src);
    assert!(stderr.contains("LX0204"), "stderr：{stderr}");
}

#[test]
fn box_moved_out_value_cannot_be_used_again() {
    let src = "\
struct S { tag: str }
fn main() {
    let b = Box::new(S { tag: \"x\" })
    let x = *b
    println(b.tag)
    println(x.tag)
}
";
    let stderr = check_diag("moved-deref", src);
    assert!(stderr.contains("LX0201"), "stderr：{stderr}");
}

#[test]
fn box_dyn_still_rejects_plain_deref_and_field() {
    let src = "\
trait Named { fn name(&self): str }
struct S { x: i64 }
impl Named for S { fn name(&self): str { \"s\" } }
fn main() {
    let d: Box<dyn Named> = Box::new(S { x: 1 })
    let x = *d
    println(d.x)
    println(x)
}
";
    let stderr = check_diag("dyn-deref", src);
    assert!(stderr.contains("LX0228"), "stderr：{stderr}");
    assert!(stderr.contains("dyn Named"), "stderr：{stderr}");
}
