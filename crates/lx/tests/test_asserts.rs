//! `assert_eq` / `#[should_panic]` 的端到端回归：
//! 直接驱动 `lx test`（一测一进程），比对通过/失败与退出码。
//!
//! 覆盖：
//! - `assert_eq` 相等通过（i32 / str 两种比较路径）
//! - `assert_eq` 不等失败，打印两边实际值
//! - `#[should_panic]` + panic → 通过；正常返回 → 失败
//! - `#[should_panic]` 未配 `#[test]` → LX0288
//! - `assert_eq` 参数个数 / 类型不匹配 → LX0210 / LX0211

use std::process::Command;

/// 把 `src` 写成临时 `.lx`，跑 `lx test <file>`，跑完删临时文件。
/// `name` 用于区分同一进程里并行跑的多个测试的临时文件。
fn run_lx_test(name: &str, src: &str) -> std::process::Output {
    let path = std::env::temp_dir().join(format!("lx-asserts-{}-{name}.lx", std::process::id()));
    std::fs::write(&path, src).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("test")
        .arg(&path)
        .output()
        .expect("启动 lx 失败");
    let _ = std::fs::remove_file(&path);
    out
}

#[test]
fn assert_eq_and_should_panic_drive() {
    let src = "\
#[test]
fn eq_i32_ok() {
    assert_eq(1 + 1, 2)
}
#[test]
fn eq_str_ok() {
    assert_eq(\"he\" + \"llo\", \"hello\")
}
#[test]
fn eq_fail() {
    let x = 3
    assert_eq(x, 4)
}
#[test]
#[should_panic]
fn panics_ok() {
    panic(\"boom\")
}
#[test]
#[should_panic]
fn no_panic_bad() {
    assert(true)
}
";
    let out = run_lx_test("drive", src);
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    // 有失败 → 退出码非零（test_cmd 汇总失败数）
    assert!(
        !out.status.success(),
        "stdout:\n{stdout}\nstderr:\n{stderr}"
    );
    assert!(stdout.contains("test eq_i32_ok ... ok"), "{stdout}");
    assert!(stdout.contains("test eq_str_ok ... ok"), "{stdout}");
    assert!(stdout.contains("test eq_fail ... FAILED"), "{stdout}");
    assert!(
        stdout.contains("assert_eq failed: left = 3, right = 4"),
        "应打印两边实际值：\n{stdout}"
    );
    assert!(stdout.contains("test panics_ok ... ok"), "{stdout}");
    assert!(stdout.contains("test no_panic_bad ... FAILED"), "{stdout}");
    assert!(stdout.contains("期望 panic，但测试正常返回"), "{stdout}");
    assert!(
        stdout.contains("test result: FAILED. 3 passed; 2 failed"),
        "{stdout}"
    );
}

#[test]
fn should_panic_requires_test_attr() {
    let src = "\
#[should_panic]
fn not_a_test() {
    panic(\"x\")
}
";
    let out = run_lx_test("req", src);
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        !out.status.success(),
        "stdout:\n{stdout}\nstderr:\n{stderr}"
    );
    assert!(stderr.contains("LX0288"), "{stderr}");
}

#[test]
fn assert_eq_sema_errors() {
    let src = "\
#[test]
fn arity() {
    assert_eq(1)
}
#[test]
fn mismatch() {
    assert_eq(1, \"x\")
}
";
    let out = run_lx_test("sema", src);
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        !out.status.success(),
        "stdout:\n{stdout}\nstderr:\n{stderr}"
    );
    assert!(stderr.contains("LX0210"), "{stderr}");
    assert!(stderr.contains("LX0211"), "{stderr}");
}
