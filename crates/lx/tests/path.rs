//! 标准库 `core/path.lx` 回归：用例本体在 `tests/core/path_core.lx`，
//! 覆盖 POSIX/Windows 路径拼接、dirname/basename/extension、clean 归一化与往返。

use std::path::PathBuf;
use std::process::Command;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
}

#[test]
fn core_path_matches_expectation() {
    let entry = repo_root().join("tests/core/path_core.lx");
    assert!(entry.exists(), "找不到用例：{}", entry.display());

    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&entry)
        .output()
        .expect("启动 lx 失败");

    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");

    let want = r#"a/b
a/b
b
b
C:\dir\file
C:\dir\file
/abs
D:\b
true
true
true
true
false
false
false
a/b
a
.
/
/
.
a
C:\a
C:\
C:\
\\server\share
.
c
b
a
/
a
b
C:\
f

txt
gz




lx
.
.
a/c
a
.
../../a
/a
/a/b
a/b
C:\b
C:\a
C:\
\\server\share\x
\\server\share
..
a/b
/
true
true
true
a/b/d
true
"#;
    assert_eq!(stdout, want);
}
