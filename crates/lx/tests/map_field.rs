//! `Map` / `Set` 直接作 struct 字段、enum 载荷、嵌套字段、函数返回位置的端到端回归。
//!
//! 覆盖 12-17 修的缺陷：Map 句柄 typedef（`lx_map_K_V`）原本在 struct typedef 之后才发，
//! 于是 `struct S { m: Map<str, i64> }` 生成 `unknown type name 'lx_map_s_i64'`。
//! 修法是把 Map 句柄并入 `TdItem` 的依赖排序（`td_deps` → `TdItem::Map`），
//! 并在 `--emit-c` 输出里核对句柄 typedef 排在使用它的 struct 之前。

use std::path::PathBuf;
use std::process::Command;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
}

#[test]
fn map_field_matches_expectation() {
    let entry = repo_root().join("tests/core/map_field.lx");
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
10
20
true
false
bag
0
0
empty
42
5
2
2
a=1
b=2
";
    assert_eq!(stdout, want);
}

/// 句柄 typedef 必须先于使用它的 struct / enum typedef 出现。
#[test]
fn map_handle_typedef_precedes_users() {
    let entry = repo_root().join("tests/core/map_field.lx");
    let c_path = std::env::temp_dir().join(format!("lx-mapfield-{}.c", std::process::id()));
    let _ = std::fs::remove_file(&c_path);

    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("build")
        .arg(&entry)
        .arg("--emit-c")
        .arg("--c")
        .arg(&c_path)
        .output()
        .expect("启动 lx 失败");
    assert!(
        out.status.success(),
        "stderr:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );

    let c = std::fs::read_to_string(&c_path).expect("读不到 --emit-c 产物");
    let _ = std::fs::remove_file(&c_path);

    let pos = |needle: &str| {
        c.find(needle)
            .unwrap_or_else(|| panic!("C 输出里找不到 `{needle}`"))
    };

    // Set<str> 与 Map<str, i64> 共用 `lx_map_s_b` / `lx_map_s_i64` 两种句柄。
    for (handle, users) in [
        (
            "typedef struct lx_map_s_i64",
            &[
                "typedef struct Bag",
                "typedef struct Payload",
                "typedef struct Inner",
                "typedef struct Outer",
            ][..],
        ),
        ("typedef struct lx_map_s_b", &["typedef struct Bag"][..]),
        (
            "typedef struct lx_map_i32_b",
            &["typedef struct Payload"][..],
        ),
    ] {
        let h = pos(handle);
        for user in users {
            assert!(h < pos(user), "`{handle}` 必须先于 `{user}` 声明");
        }
    }
}
