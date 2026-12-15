// defer 的实参里出现 `&mut 局部量`：取址不算按值读。
//
// 原缺陷：预扫描（`unwind_reads`）把 `&mut x` 的立即操作数记进 `addr`、不记
// `byval`，而出代码时 `Path` 分支一律记 `seen_byval`，于是发射期校验
// （`check_defer_reads`，debug_assert）在 debug 构建里直接 panic：
// 「defer 体按值读了 x，预扫描却没有它」。这挡住了「提交标志 + defer 回滚」
// 这种最常规的写法（错误路径设计稿 §5 的现状痛点示例）。
//
// 修法：`&x` / `&mut x` 发射期间置 `taking_addr`，Path 分支据此不记
// `seen_byval`，与 `unwind_reads` 同口径。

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

    (
        out.status.code(),
        String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n"),
        String::from_utf8_lossy(&out.stderr).replace("\r\n", "\n"),
    )
}

#[test]
fn defer_takes_addr_arg_runs_and_rolls_back_on_question_mark() {
    let (code, stdout, stderr) = run_case("defer_addr_arg.lx");
    // `?` 早退算「没正常产出」：defer 仍要跑，于是先打印回滚再回到调用方
    assert_eq!(stdout, "提交前\n回滚\n失败：失败\n", "stderr:\n{stderr}");
    assert_eq!(code, Some(0), "stderr:\n{stderr}");
    assert!(!stderr.contains("error:"), "stderr:\n{stderr}");
    assert!(!stderr.contains("warning:"), "stderr:\n{stderr}");
}
