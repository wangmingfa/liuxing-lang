//! `()` 结果落槽：值表达式是 void，存储侧是 1 字节占位。
//!
//! 原缺陷（包括 `let r = h.await`）：直接照搬初始化表达式文本，
//! 生成 `unsigned char v_r = ((void)lx_task_wait(v_h));` / `void v_v;`，cc 报
//! incompatible type / incomplete type。修法是「先当语句求值（副作用保住）+
//! 占位槽置 0」，覆盖普通 let / 任务句柄 await / spawn 块 / 状态机体 / drop 提升。
//!
//! 用例本体在 `tests/core/unit_*.lx`，走 `lx run`（用户日常路径）。

use std::path::PathBuf;
use std::process::Command;

fn run_case(name: &str) -> (Option<i32>, String, String) {
    let entry = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("tests/core")
        .join(name);
    assert!(entry.exists(), "找不到用例：{}", entry.display());

    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&entry)
        .output()
        .expect("启动 lx 失败");

    // Windows 的 println 输出 CRLF，比较前统一成 LF
    (
        out.status.code(),
        String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n"),
        String::from_utf8_lossy(&out.stderr).replace("\r\n", "\n"),
    )
}

fn assert_case(name: &str, want: &str) {
    let (code, stdout, stderr) = run_case(name);
    assert_eq!(stdout, want, "stderr:\n{stderr}");
    assert_eq!(code, Some(0), "stderr:\n{stderr}");
    // 生成的 C 不能带 cc 级错误/告警（类型不匹配会在这里冒出来）
    assert!(!stderr.contains("error:"), "stderr:\n{stderr}");
    assert!(!stderr.contains("warning:"), "stderr:\n{stderr}");
}

/// 普通 `let r = f()`，`f` 返回 `()`：值当语句求值，副作用 `println(7)` 必须执行
#[test]
fn unit_fn_result_in_let() {
    assert_case("unit_let_call.lx", "7\n1\n");
}

/// `let r = h.await`，`TaskHandle<()>`
#[test]
fn unit_task_await_in_let() {
    assert_case("unit_let_await.lx", "7\n1\n");
}

/// `spawn { … }` 的单元结果
#[test]
fn unit_spawn_block_in_let() {
    assert_case("unit_spawn_block.lx", "7\n1\n");
}

/// 状态机体：unit 局部量提升进 env（原来是 `void v_v;`）
#[test]
fn unit_state_machine_local() {
    assert_case("unit_sm_local.lx", "7\n8\n9\n");
}

/// `drop()` 体顶层的 unit 局部量（hoist 到函数头部声明）
#[test]
fn unit_drop_hoist_local() {
    assert_case("unit_drop_hoist.lx", "1\n7\n5\n");
}

/// 多行兜底体用块表达式：`let x = { 多条语句; 尾表达式 }` 有值，块内 `?` 早退
/// 退出的是外层函数（此处 `work` 返回 `Result<i32, str>`，而 `fail` 的成功值是
/// `()`——只取成败、丢弃成功值，此前误报 LX0211）。
#[test]
fn block_expr_body_discards_unit_try_value() {
    let (code, stdout, stderr) = run_case("block_expr_body.lx");
    let want = "3\n提交前\n回滚\n失败：失败\n";
    assert_eq!(stdout, want, "stderr:\n{stderr}");
    assert_eq!(code, Some(0), "stderr:\n{stderr}");
}
