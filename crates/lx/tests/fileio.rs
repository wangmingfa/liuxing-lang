//! 标准库 `core/file.lx` 文件 I/O 扩展回归：用例本体在 `tests/core/fileio_core.lx`，
//! 覆盖目录创建/删除、字节读写、metadata、copy_file/rename 与 File::seek/flush。

use std::path::PathBuf;
use std::process::Command;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
}

#[test]
fn core_fileio_matches_expectation() {
    let entry = repo_root().join("tests/core/fileio_core.lx");
    assert!(entry.exists(), "找不到用例：{}", entry.display());

    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&entry)
        .output()
        .expect("启动 lx 失败");

    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");

    let want = r#"true
true
true
true
true
false
true
3
0
1
255
true
true
hello 文件
true
false
3
true
true
false
true
3
3
255
true
false
true
3
true
true
true
true
2
2
2
5
1
4
2
true
true
true
true
true
true
true
true
true
true
true
true
true
"#;
    assert_eq!(stdout, want);
}
