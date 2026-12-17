//! P0：`let` / 表达式语句后跟多余记号必须报 `LX0336`，不能被静默吞掉；
//! 换行与分号两种合法分隔方式不能误伤。
//! 顶层项之间同一口径：`fn f(): i64 { 1 } fn g(): i64 { 2 }` 写成一行且无分隔
//! 也要报 `LX0336`（此前 `parse_program` 的 item 循环没有这项检查）。

use std::path::PathBuf;
use std::process::Command;

fn lx() -> Command {
    Command::new(env!("CARGO_BIN_EXE_lx"))
}

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
}

fn tmp_file(name: &str, src: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("lx-stmt-sep-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("main.lx");
    std::fs::write(&path, src).unwrap();
    path
}

fn assert_lx0336(name: &str, src: &str) {
    let file = tmp_file(name, src);
    let out = lx().arg("check").arg(&file).output().unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        !out.status.success(),
        "应当报 LX0336 却通过了\nsource:\n{src}\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    assert!(
        stderr.contains("error[LX0336]"),
        "期望 LX0336\nsource:\n{src}\nstderr:\n{stderr}"
    );
    if let Some(dir) = file.parent() {
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[test]
fn trailing_tokens_are_rejected() {
    assert_lx0336("let-extra", "fn main() { let s = 1 2 3; println(s) }\n");
    assert_lx0336("expr-extra", "fn main() {\n    1 2 3\n}\n");
    assert_lx0336(
        "var-template",
        "fn main() {\n    let xml = 1\n    let q = xml`<a/>`;\n    println(q)\n}\n",
    );
    assert_lx0336(
        "double-template",
        "fn main() {\n    let x = 1\n    let q = x`a``b`;\n    println(q)\n}\n",
    );
}

#[test]
fn top_level_items_need_separators_too() {
    // 两个项挤在一行、没有换行或 `;`
    assert_lx0336(
        "items-same-line",
        "fn f(): i64 { 1 } fn g(): i64 { 2 }\nfn main() { println(f() + g()) }\n",
    );
    assert_lx0336(
        "struct-same-line",
        "struct A { x: i32 } struct B { y: i32 }\nfn main() { println(1) }\n",
    );
    // 分号分隔合法：不能误报
    let file = tmp_file(
        "items-semicolon",
        "fn f(): i64 { 1 }; fn g(): i64 { 2 }\nfn main() { println(f() + g()) }\n",
    );
    let out = lx().arg("run").arg(&file).output().unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    assert_eq!(out.status.code(), Some(0), "stderr:\n{stderr}");
    assert_eq!(stdout, "3\n", "stderr:\n{stderr}");
    if let Some(dir) = file.parent() {
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[test]
fn item_separator_fixture_runs() {
    let entry = repo_root().join("tests/core/item_sep.lx");
    assert!(entry.exists(), "找不到用例：{}", entry.display());
    let out = lx().arg("run").arg(&entry).output().expect("启动 lx 失败");
    let stderr = String::from_utf8_lossy(&out.stderr).replace("\r\n", "\n");
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    assert_eq!(out.status.code(), Some(0), "stderr:\n{stderr}");
    assert_eq!(stdout, "17\np\n8\n", "stderr:\n{stderr}");
    assert!(!stderr.contains("warning:"), "stderr:\n{stderr}");
}

#[test]
fn newline_and_semicolon_separators_still_work() {
    let entry = repo_root().join("tests/core/statement_sep.lx");
    assert!(entry.exists(), "找不到用例：{}", entry.display());
    let out = lx().arg("run").arg(&entry).output().expect("启动 lx 失败");
    let stderr = String::from_utf8_lossy(&out.stderr).replace("\r\n", "\n");
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    assert_eq!(out.status.code(), Some(0), "stderr:\n{stderr}");
    assert_eq!(stdout, "3\n5\n", "stderr:\n{stderr}");
    assert!(!stderr.contains("warning:"), "stderr:\n{stderr}");
}
