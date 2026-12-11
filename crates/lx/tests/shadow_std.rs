//! 影子 std 对拍：用 lx 写的 `tests/shadow_std/shadow_str.lx` 与编译器内置实现
//! 跑同一批输入，逐元素比较。这里是全链路回归（lx 源码 → C → cc → 运行）。

use std::path::PathBuf;
use std::process::Command;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
}

#[test]
fn shadow_std_matches_builtin() {
    let entry = repo_root().join("tests/shadow_std/diff.lx");
    assert!(entry.exists(), "找不到对拍入口：{}", entry.display());

    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&entry)
        .output()
        .expect("启动 lx 失败");

    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "对拍程序没跑起来\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    assert!(
        stdout.contains("shadow-std: OK"),
        "内置实现与 lx 影子实现不一致\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
}

/// `impl str` 同名覆盖内置 `chars()`：验证标准库可以完全用 lx 写。
#[test]
fn impl_str_overrides_builtin_chars() {
    let entry = repo_root().join("tests/shadow_std/impl_str.lx");
    assert!(entry.exists(), "找不到 impl 影子入口：{}", entry.display());

    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&entry)
        .output()
        .expect("启动 lx 失败");

    // Windows 的 println 输出 CRLF，比较前统一成 LF
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    let want = "0\n\
                3 97 98 99\n\
                3 27969 26143 65\n\
                1 233\n\
                3 26085 26412 35486\n\
                1 127881\n\
                impl-std: OK\n";
    assert_eq!(stdout, want, "stderr:\n{stderr}");
}
