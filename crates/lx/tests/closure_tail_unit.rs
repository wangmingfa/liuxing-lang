//! 闭包表达式尾为 unit 调用时的回归：`(x) => println(x)` 曾生成
//! `return printf(...)` 进返回 `void` 的闭包函数，GCC/Clang 报 -Wreturn-mismatch。
//!
//! 用例本体在 `tests/core/closure_tail_unit.lx`，走 `lx run`（用户日常路径），
//! 覆盖 `fn(&T)` 与 `fn mut(&T)` 两种形参，以及闭包尾分别是 `println` / `print` /
//! 返回 `()` 的用户函数 / 空块 / 捕获可变环境闭包。

use std::path::PathBuf;
use std::process::Command;

#[test]
fn closure_tail_unit_calls_are_emitted_as_statements() {
    let entry = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("tests/core/closure_tail_unit.lx");
    assert!(entry.exists(), "找不到用例：{}", entry.display());

    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&entry)
        .output()
        .expect("启动 lx 失败");
    let stderr = String::from_utf8_lossy(&out.stderr).replace("\r\n", "\n");
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    assert_eq!(out.status.code(), Some(0), "stderr:\n{stderr}");
    assert_eq!(stdout, "7\n7\n8\n8\n9\n1\n", "stderr:\n{stderr}");
    assert!(!stderr.contains("error:"), "stderr:\n{stderr}");
    assert!(!stderr.contains("warning:"), "stderr:\n{stderr}");
}
