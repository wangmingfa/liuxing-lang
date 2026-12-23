//! 闭包块体显式 `return` 的返回类型推断回归：`tests/core/closure_block_return.lx`。
//!
//! 期望类型为 `fn(&T, &T): bool` 的块体闭包没有显式返回标注时，曾把返回类型推成
//! unit（生成 `void` 闭包并丢弃 return 值，清理时多弹一次 GC 作用域）。

use std::path::PathBuf;
use std::process::Command;

#[test]
fn closure_block_returns_keep_expected_bool_type() {
    let entry = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("tests/core/closure_block_return.lx");
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&entry)
        .output()
        .expect("启动 lx");
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert_eq!(
        stdout,
        "z:true\na:false\nb:false\na,bb,ccc\ntrue\nfalse\n1\n7\n1\n9\ncb-ok\nf32-ok\n"
    );
    assert!(stderr.is_empty(), "不应有诊断：{stderr}");
}
