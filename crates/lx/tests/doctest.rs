//! `lx test` 顺带跑 `///` 注释里的 ```lx 块（源码文档测试）。
//!
//! 覆盖：
//! - 语句块被包进 `fn main`、能编能跑 → ok
//! - `should-fail` 反过来判：编不过算过，编得过算失败
//! - `no-run` 与「只有项定义」的块跳过（后者归 `lx check`）
//! - 编不过时诊断指向**源文件**的真实行号
//! - 围栏标记写错（`lx warn`）直接报错
//! - `--filter doc@` 只跑文档示例，不跑 `#[test]`

use std::path::PathBuf;
use std::process::{Command, Output};

fn fixture(name: &str, src: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("lx-doc-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("建临时目录失败");
    let path = dir.join("d.lx");
    std::fs::write(&path, src).expect("写临时源文件失败");
    path
}

fn run(path: &PathBuf, extra: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("test")
        .args(extra)
        .arg(path)
        .output()
        .expect("启动 lx 失败")
}

#[test]
fn doc_blocks_run_and_skip() {
    let src = "\
/// 能编能跑。
///
/// ```lx
/// println(1 + 1)
/// ```
fn add(a: i32, b: i32): i32 {
    a + b
}

/// 只有定义，`lx test` 不跑。
///
/// ```lx
/// struct P { x: i32 }
/// ```
struct P {
    x: i32,
}

/// 纯示意。
///
/// ```lx no-run
/// let y: i32 = \"不是整数\"
/// ```
fn skip() {}

/// 期望编不过。
///
/// ```lx should-fail
/// let x = 1 + \"s\"
/// ```
fn bad() {}

#[test]
fn t_ok() {
    assert(true)
}

fn main() {}
";
    let path = fixture("run", src);
    let out = run(&path, &[]);
    let stdout = String::from_utf8_lossy(&out.stdout).to_string();
    let stderr = String::from_utf8_lossy(&out.stderr).to_string();
    assert!(
        out.status.success(),
        "应通过：\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    assert!(stdout.contains("test t_ok ... ok"), "{stdout}");
    // 第 4 行的示例（1 + 1）与第 29 行的 should-fail 示例
    assert!(stdout.contains("test doc@4 ... ok"), "{stdout}");
    assert!(
        stdout.contains("test doc@29 ... ok（期望编不过）"),
        "{stdout}"
    );
    assert!(
        stdout.contains("test result: ok. 3 passed; 0 failed"),
        "{stdout}"
    );
}

#[test]
fn doc_block_failure_reports_source_line() {
    // 代码在第 4 行；行号错位是最容易犯的错，这里钉死它
    let src = "\
/// 引用不存在的函数。
///
/// ```lx
/// println(no_such_fn())
/// ```
fn a() {}

fn main() {}
";
    let path = fixture("line", src);
    let out = run(&path, &[]);
    let stdout = String::from_utf8_lossy(&out.stdout).to_string();
    assert!(!out.status.success(), "应失败：\n{stdout}");
    assert!(stdout.contains("test doc@4 ... FAILED"), "{stdout}");
    assert!(stdout.contains("LX0206"), "应带语义错误码：\n{stdout}");
    assert!(
        stdout.contains(":4:"),
        "诊断应落在源文件第 4 行：\n{stdout}"
    );
}

#[test]
fn should_fail_but_compiles_is_failure() {
    let src = "\
/// 标了 should-fail 但这块其实编得过。
///
/// ```lx should-fail
/// println(1)
/// ```
fn c() {}

fn main() {}
";
    let path = fixture("should-fail", src);
    let out = run(&path, &[]);
    let stdout = String::from_utf8_lossy(&out.stdout).to_string();
    assert!(!out.status.success(), "应失败：\n{stdout}");
    assert!(
        stdout.contains("期望编不过，但这段示例能编译通过"),
        "{stdout}"
    );
}

#[test]
fn panic_in_doc_block_fails() {
    let src = "\
/// 运行期 panic。
///
/// ```lx
/// panic(\"文档示例炸了\")
/// ```
fn b() {}

fn main() {}
";
    let path = fixture("panic", src);
    let out = run(&path, &[]);
    let stdout = String::from_utf8_lossy(&out.stdout).to_string();
    assert!(!out.status.success(), "应失败：\n{stdout}");
    assert!(stdout.contains("test doc@4 ... FAILED"), "{stdout}");
    assert!(
        stdout.contains("文档示例炸了"),
        "应带 panic 文本：\n{stdout}"
    );
}

#[test]
fn unknown_fence_flag_rejected() {
    let src = "\
/// 围栏标记写错。
///
/// ```lx warn
/// println(1)
/// ```
fn d() {}

fn main() {}
";
    let path = fixture("flag", src);
    let out = run(&path, &[]);
    let stderr = String::from_utf8_lossy(&out.stderr).to_string();
    assert!(!out.status.success(), "应失败：\n{stderr}");
    assert!(stderr.contains("围栏标记 `warn` 不认识"), "{stderr}");
    // 指向围栏那一行（第 3 行），不是代码行
    assert!(stderr.contains(":3 "), "应指向围栏行：\n{stderr}");
}

#[test]
fn filter_doc_only() {
    let src = "\
/// ```lx
/// println(1)
/// ```
fn a() {}

#[test]
fn t_real() {
    assert(true)
}

fn main() {}
";
    let path = fixture("filter", src);
    let out = run(&path, &["--filter", "doc@"]);
    let stdout = String::from_utf8_lossy(&out.stdout).to_string();
    assert!(out.status.success(), "{stdout}");
    assert!(stdout.contains("test doc@2 ... ok"), "{stdout}");
    assert!(
        !stdout.contains("t_real"),
        "`--filter doc@` 不该跑普通测试：\n{stdout}"
    );
}
