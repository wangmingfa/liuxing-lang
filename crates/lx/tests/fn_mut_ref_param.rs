//! 函数类型形参里的 `&mut T`：`fn(&mut T)` / `fn mut(&mut T)` 曾被
//! sema 的 LX0303 嵌套规则一律拒绝，导致 `fn visit(cb: fn(&mut Ui))`
//! 这类回调无法声明（lxui P-03 阻塞项）。
//!
//! 用例本体在 `tests/core/fn_mut_ref_param.lx`，走 `lx run`（用户日常路径），
//! 覆盖回调里写回形参、闭包捕获环境可变、普通函数作 `fn(&mut i32)` 实参。

use std::path::PathBuf;
use std::process::Command;

#[test]
fn fn_type_mut_ref_params_work() {
    let entry = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("tests/core/fn_mut_ref_param.lx");
    assert!(entry.exists(), "找不到用例：{}", entry.display());

    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&entry)
        .output()
        .expect("启动 lx 失败");
    let stderr = String::from_utf8_lossy(&out.stderr).replace("\r\n", "\n");
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    assert_eq!(out.status.code(), Some(0), "stderr:\n{stderr}");
    assert_eq!(stdout, "7\n15\n11\n6\n7\n", "stderr:\n{stderr}");
    assert!(!stderr.contains("error:"), "stderr:\n{stderr}");
    assert!(!stderr.contains("warning:"), "stderr:\n{stderr}");
}
