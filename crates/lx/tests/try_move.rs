//! `?` 消耗源 `Result`/`Option` 的所有权（载荷只析构一次）回归。
//!
//! 根因：`mark_moves_in_expr` 漏掉 `ExprKind::Try`，且 `gen_try_expr` 生成早退
//! 清理时源局部量还没被记为已移出——`let t = r?` / `let v = r?`（Err 早退）都会
//! 让源副本的 drop 再析构一次载荷。带 fd 的 `MustClose` 句柄被 close 两次会误关
//! 刚复用的 fd 号，这是 `async_tcp_listener_accept_timeout_keeps_listener_and_retries`
//! 并发下偶发 `accept: Bad file descriptor` 的根因。
//!
//! 用例在 `tests/core/try_move.lx`，输出逐行断言。

use std::path::PathBuf;
use std::process::Command;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
}

#[test]
fn try_moves_source_without_double_drop() {
    let entry = repo_root().join("tests/core/try_move.lx");
    assert!(entry.exists(), "找不到用例：{}", entry.display());
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&entry)
        .output()
        .expect("启动 lx 失败");
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    let want = "tuple got 4\ndrop 4\ngot 1\ndrop 1\nok\nerr 2\ndrop 2\ngot 3\ndrop 3\n3\n";
    assert_eq!(stdout, want, "stderr:\n{stderr}");
}
