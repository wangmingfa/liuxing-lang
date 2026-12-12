//! §5.1：`defer` 体在展开路径上按值读的局部量，codegen 要给标量槽位加 `volatile`。
//!
//! 回归用例本身在 `tests/core/unwind_byval_volatile.lx`：循环把 `k` 写到 12，
//! `panic` 触发展开，`defer println(k)` 必须打到 12。没有 `volatile` 时
//! `lx run` 默认的 `-O1` 就会把它优化成寄存器残值（原缺陷：打印 4.3e9 级别的垃圾值）。
//! 这里固定用 `lx run`，也就是用户日常的那条路径。

use std::path::PathBuf;
use std::process::Command;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
}

#[test]
fn defer_byval_read_survives_unwind() {
    let entry = repo_root().join("tests/core/unwind_byval_volatile.lx");
    assert!(entry.exists(), "找不到用例：{}", entry.display());

    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&entry)
        .output()
        .expect("启动 lx 失败");

    // Windows 的 println 输出 CRLF，比较前统一成 LF
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr).replace("\r\n", "\n");

    assert_eq!(stdout, "2584\n12\n", "stderr:\n{stderr}");
    assert_eq!(
        out.status.code(),
        Some(101),
        "stdout:\n{stdout}\nstderr:\n{stderr}"
    );
    assert!(stderr.contains("boom"), "stderr:\n{stderr}");
}
