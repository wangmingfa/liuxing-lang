//! `Vec::filled` / `Vec::from_fn`（core/vec.lx 集合构造器）端到端回归。
//!
//! 覆盖：
//! - 运行 `tests/core/vec_init.lx`：`Vec::filled(n, x)`（整数/bool/str/char/f64/
//!   copy struct/元组、空表、之后照常可改）与 `Vec::from_fn(n, f)`（带/不带
//!   类型标注的闭包、结构体与内层 `Vec` 元素、可捕获可变状态的 `fn mut` 闭包、
//!   传函数名、空表不调用闭包）
//! - `T: Copy` 约束：非 Copy 元素（结构体、`Vec`）走 `filled` 报 `LX0249`
//! - 关联函数参数个数不对报 `LX0210`
//! - `lx fmt` 对这两个调用幂等
//! - `--split` 与整段构建的 stdout、退出码一致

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
    let path = std::env::temp_dir().join(format!("lx-vecinit-{}-{name}.lx", std::process::id()));
    std::fs::write(&path, src).unwrap();
    path
}

fn check(name: &str, src: &str) -> (bool, String) {
    let p = write_temp(name, src);
    let out = run_lx(&["check", p.to_str().unwrap()]);
    let err = String::from_utf8_lossy(&out.stderr).replace("\r\n", "\n");
    let _ = std::fs::remove_file(&p);
    (out.status.success(), err)
}

const CORE_WANT: &str = "\
4
0
false
2
lx
z
1.5
0
2
7
a
3
false
true
false
true
5
8
20
2
4
2
1
1
11
15
13
4
0
4
6
8
";

#[test]
fn vec_init_core_runs() {
    let entry = repo_root().join("tests/core/vec_init.lx");
    let out = run_lx(&["run", entry.to_str().unwrap()]);
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr).replace("\r\n", "\n");
    assert!(out.status.success(), "stderr:\n{stderr}");
    assert_eq!(stdout, CORE_WANT, "stderr:\n{stderr}");
    assert!(!stderr.contains("warning:"), "stderr:\n{stderr}");
    assert!(!stderr.contains("error:"), "stderr:\n{stderr}");
}

#[test]
fn filled_rejects_non_copy_element() {
    let (ok, err) = check(
        "noncopy-struct",
        "struct P { x: i32 }\n\nfn main() {\n    let p = P { x: 1 }\n    let bad = Vec::filled(2, p)\n    println(bad.len())\n}\n",
    );
    assert!(!ok, "非 Copy 结构体应当被拒：\n{err}");
    assert!(err.contains("LX0249"), "期望 LX0249，实际：\n{err}");
    assert!(err.contains("T: Copy"), "约束应写明 Copy：\n{err}");
    assert!(err.contains("P"), "消息应指出类型：\n{err}");

    let (ok, err) = check(
        "noncopy-vec",
        "fn main() {\n    let inner: Vec<i32> = Vec::new()\n    let bad = Vec::filled(2, inner)\n    println(bad.len())\n}\n",
    );
    assert!(!ok, "Vec 元素不满足 Copy 应当被拒：\n{err}");
    assert!(err.contains("LX0249"), "期望 LX0249，实际：\n{err}");
    assert!(err.contains("T: Copy"), "约束应写明 Copy：\n{err}");
}

#[test]
fn vec_init_reports_arg_count_errors() {
    let (ok, err) = check(
        "filled-args",
        "fn main() {\n    let v = Vec::filled(3)\n}\n",
    );
    assert!(!ok, "少给参数应当报错：\n{err}");
    assert!(err.contains("LX0210"), "期望 LX0210，实际：\n{err}");
    assert!(
        err.contains("Vec::filled"),
        "消息应指向 Vec::filled：\n{err}"
    );

    let (ok, err) = check(
        "fromfn-args",
        "fn main() {\n    let v = Vec::from_fn(3)\n}\n",
    );
    assert!(!ok, "少给参数应当报错：\n{err}");
    assert!(err.contains("LX0210"), "期望 LX0210，实际：\n{err}");
    assert!(
        err.contains("Vec::from_fn"),
        "消息应指向 Vec::from_fn：\n{err}"
    );
}

#[test]
fn fmt_keeps_vec_init_idempotent() {
    let p = write_temp(
        "fmt",
        "fn main() {\n    let v = Vec::filled( 3 , false )\n    let w = Vec::from_fn( 2 , (i) => i * 3 )\n    println(v.len())\n    println(w.len())\n}\n",
    );
    let path = p.to_str().unwrap();
    let first = run_lx(&["fmt", path]);
    assert!(
        first.status.success(),
        "fmt 失败：\n{}",
        String::from_utf8_lossy(&first.stderr)
    );
    let once = std::fs::read_to_string(&p).unwrap();
    assert!(once.contains("Vec::filled(3, false)"), "fmt 结果：\n{once}");
    assert!(
        once.contains("Vec::from_fn(2, (i) => i * 3)"),
        "fmt 结果：\n{once}"
    );
    let second = run_lx(&["fmt", path]);
    assert!(second.status.success(), "fmt 二次失败");
    let twice = std::fs::read_to_string(&p).unwrap();
    let _ = std::fs::remove_file(&p);
    assert_eq!(once, twice, "fmt 不幂等");
}

#[test]
fn split_matches_whole_for_vec_init() {
    let src = repo_root().join("tests/core/vec_init.lx");
    let plain = run_lx(&["run", src.to_str().unwrap()]);
    let plain_out = String::from_utf8_lossy(&plain.stdout).replace("\r\n", "\n");
    assert_eq!(plain_out, CORE_WANT);

    let dir = std::env::temp_dir().join(format!("lx-vecinit-split-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("建临时目录失败");
    let exe = dir.join(if cfg!(windows) { "app.exe" } else { "app" });
    let split = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("build")
        .arg(&src)
        .arg("--split")
        .arg("-o")
        .arg(&exe)
        .output()
        .expect("启动 lx 失败");
    assert!(
        split.status.success(),
        "切分编译失败：\n{}",
        String::from_utf8_lossy(&split.stderr)
    );
    let run = Command::new(&exe).output().expect("运行切分产物失败");
    let run_out = String::from_utf8_lossy(&run.stdout).replace("\r\n", "\n");
    assert_eq!(run.status.code(), plain.status.code());
    assert_eq!(run_out, plain_out, "切分产物与整段构建输出不一致");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn from_fn_closure_in_impl_method_captures_self() {
    let src = "\
struct Acc { base: i32 }

impl Acc {
    fn make(&self): Vec<i32> {
        Vec::from_fn(3, (i: usize): i32 => self.base + i as i32)
    }

    fn take(self): Vec<i32> {
        Vec::from_fn(2, (i: usize): i32 => self.base + i as i32)
    }
}

fn main() {
    let acc = Acc { base: 4 }
    let a = acc.make()
    println(a[0])
    println(a[2])
    let b = (Acc { base: 7 }).take()
    println(b[1])
}
";
    let p = write_temp("self-capture", src);
    let out = run_lx(&["run", p.to_str().unwrap()]);
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr).replace("\r\n", "\n");
    let _ = std::fs::remove_file(&p);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert_eq!(stdout, "4\n6\n8\n", "stderr:\n{stderr}");
    assert!(!stderr.contains("warning:"), "stderr:\n{stderr}");
}
