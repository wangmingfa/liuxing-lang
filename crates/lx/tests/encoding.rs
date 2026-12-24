//! 标准库 `core/encoding.lx` 回归：用例本体在 `tests/core/encoding_core.lx`，
//! 覆盖 hex / base64（RFC 4648 向量与错误分支）/ URL percent-encoding（RFC 3986）。

use std::path::PathBuf;
use std::process::Command;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
}

#[test]
fn core_encoding_matches_expectation() {
    let entry = repo_root().join("tests/core/encoding_core.lx");
    assert!(entry.exists(), "找不到用例：{}", entry.display());

    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&entry)
        .output()
        .expect("启动 lx 失败");

    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");

    let want = "\
48656c6c6f
5
48656c6c6f

0
512
true
true
true
10
15
-1
0
f
a

Zg==
Zm8=
Zm9v
Zm9vYg==
Zm9vYmE=
Zm9vYmFy
1
2
3
6
344
true
true
true
true
true
true
AZaz09-_.~
a%20b%2Fc%3Fd%3De%26f
%E6%B5%81
a b/c?d=e&f
流
a+b
true
2
true
true
true
true
";
    assert_eq!(stdout, want);
}
