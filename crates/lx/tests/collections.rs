//! 集合边角补齐回归：用例本体在 `tests/core/collections_edges.lx`，
//! 覆盖 Vec 的 split_off/splice/partition/resize、Set 的 is_superset/
//! symmetric_difference、Map 的 from_entries/get_key_value/entry。

use std::path::PathBuf;
use std::process::Command;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
}

#[test]
fn core_collections_edges_match_expectation() {
    let entry = repo_root().join("tests/core/collections_edges.lx");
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
2
2
2
3
4
0
2
2
0
2
2
3
4
1
8
9
4
0
5
5
0
5
3
0
4
3
1
5
4
1
9
2
9
0
true
false
true
1
1
1
1
true
false
3
2
3
2
0
7
seven
none
6
6
42
42
0
7
60
8
61
3
b
6
";
    assert_eq!(stdout, want, "stderr:\n{stderr}");
}
