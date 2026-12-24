//! 标准库 `Option`/`Result` 组合子回归：用例本体在 `tests/core/opt_res_core.lx`，
//! 覆盖 `core/option.lx`、`core/result.lx` 与 `flatten` 内建分支。

use std::path::PathBuf;
use std::process::Command;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
}

#[test]
fn core_option_result_combinators_match_expectation() {
    let entry = repo_root().join("tests/core/opt_res_core.lx");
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
4
0
6
7
4
7
4
0
3
9
8
3
0
0
true
false
false
false
true
7
0
0
11
0
0
10
20
0
3
10
20
0
3
10
true
false
false
false
true
false
11
inner
outer
";
    assert_eq!(stdout, want);
}
