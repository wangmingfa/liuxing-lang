//! 单个模板字符串含多处 `${...}` 插值时，展开产物按平衡树构造，深度 O(log n)：
//! 20+ 处插值曾让 `lx build`/`lx run` 在 1MB CLI 工作线程栈上栈溢出。
//! 同时校验插值仍按从左到右求值，结果与顺序一致。

use std::path::PathBuf;
use std::process::Command;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
}

#[test]
fn template_with_many_interps_does_not_overflow_and_keeps_order() {
    let entry = repo_root().join("tests/core/template_many_interps.lx");
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&entry)
        .env("LX_NO_FRONTEND_CACHE", "1")
        .env("LX_NO_CODEGEN_CACHE", "1")
        .env("LX_NO_BUILD_CACHE", "1")
        .output()
        .expect("启动 lx 失败");

    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "单模板 30 处插值运行失败\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    let tags: String = (1..=30).map(|i| format!("{i},")).collect();
    let vals: String = (1..=30).map(|i| format!("[{i}]")).collect();
    let want = format!("{tags}\n{vals}\n");
    assert_eq!(stdout, want, "stderr:\n{stderr}");
}

#[test]
fn template_with_120_interps_does_not_overflow() {
    let dir = std::env::temp_dir().join(format!("lx-tpl-many-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let interps: String = (0..120).map(|_| "${x}").collect();
    let src =
        format!("fn main() {{\n    let x = 7\n    let s = `{interps}`\n    println(s.len())\n}}\n");
    let file = dir.join("main.lx");
    std::fs::write(&file, src).unwrap();

    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&file)
        .env("LX_NO_FRONTEND_CACHE", "1")
        .env("LX_NO_CODEGEN_CACHE", "1")
        .env("LX_NO_BUILD_CACHE", "1")
        .output()
        .expect("启动 lx 失败");
    let _ = std::fs::remove_dir_all(&dir);

    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "单模板 120 处插值运行失败\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    assert_eq!(stdout, "120\n", "stderr:\n{stderr}");
}
