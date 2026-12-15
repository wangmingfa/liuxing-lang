//! `Map` 直接作 `for` 的迭代对象——端到端回归。
//!
//! 覆盖：
//! - `for k, v in m` 与 `for (k, v) in m.pairs()` 输出逐字节相同（同一条生成路径）
//! - 循环体内 `insert` 改表 → `LX0217`（贯穿循环体的共享借用）
//! - `Set` 仍不能直接 `for`（C 侧同为 `lx_map_K_bool`，元素是裸键不是对）→ `LX0227`
//! - `lx fmt` 保持 `for k, v in m` 且幂等
//!
//! 运行输出的逐行断言在 `core_std.rs` 的 `map_for_matches_expectation`。

use std::path::PathBuf;
use std::process::Command;

fn run_lx(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_lx"))
        .args(args)
        .output()
        .expect("启动 lx 失败")
}

fn write_temp(name: &str, src: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!("lx-mapfor-{}-{name}.lx", std::process::id()));
    std::fs::write(&path, src).unwrap();
    path
}

/// 跑 `lx run`，返回（是否成功，stdout，stderr）
fn run(name: &str, src: &str) -> (bool, String, String) {
    let p = write_temp(name, src);
    let out = run_lx(&["run", p.to_str().unwrap()]);
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr).replace("\r\n", "\n");
    let _ = std::fs::remove_file(&p);
    (out.status.success(), stdout, stderr)
}

/// 跑 `lx check`，返回（是否成功，stderr）
fn check(name: &str, src: &str) -> (bool, String) {
    let p = write_temp(name, src);
    let out = run_lx(&["check", p.to_str().unwrap()]);
    let err = String::from_utf8_lossy(&out.stderr).replace("\r\n", "\n");
    let _ = std::fs::remove_file(&p);
    (out.status.success(), err)
}

/// `for k, v in m` 与显式 `m.pairs()` 是同一份生成结果：遍历顺序、键值都对得上。
#[test]
fn map_for_matches_explicit_pairs() {
    let src = r#"
fn main() {
    let mut m: Map<str, i32> = Map::new()
    m.insert("a", 1)
    m.insert("b", 2)
    m.insert("c", 3)
    for k, v in m {
        println(k)
        println(v)
    }
    println("---")
    for (k, v) in m.pairs() {
        println(k)
        println(v)
    }
}
"#;
    let (ok, stdout, stderr) = run("same", src);
    assert!(ok, "stderr:\n{stderr}");
    let (head, tail) = stdout.split_once("---\n").expect("缺少分隔行");
    assert_eq!(head, tail, "两条路径的输出必须一致：\n{stdout}");
    assert_eq!(head.lines().count(), 6, "3 个键值对应有 6 行：\n{stdout}");
}

/// 循环体内 `insert` 会重排桶数组——遍历期间按共享借用拦下。
#[test]
fn insert_inside_loop_body_is_borrow_error() {
    let src = r#"
fn main() {
    let mut m: Map<str, i32> = Map::new()
    m.insert("a", 1)
    for k, v in m {
        m.insert("z", 9)
    }
}
"#;
    let (ok, err) = check("insert", src);
    assert!(!ok, "循环体内 insert 必须报错");
    assert!(err.contains("LX0217"), "期望 LX0217，实际：\n{err}");
}

/// `Set` 仍不能直接 `for`：元素是裸键而不是 `(K, V)` 对，用 `s.iter()`。
#[test]
fn set_is_still_not_iterable() {
    let src = r#"
fn main() {
    let mut s: Set<i32> = Set::new()
    s.insert(1)
    for x in s {
        println(x)
    }
}
"#;
    let (ok, err) = check("set", src);
    assert!(!ok, "Set 直接 for 仍应报错");
    assert!(err.contains("LX0227"), "期望 LX0227，实际：\n{err}");
}

/// `lx fmt` 保持三种循环头写法，且幂等。
#[test]
fn fmt_keeps_map_for_bindings() {
    let src = r#"fn main() {
    let mut m: Map<str, i32> = Map::new()
    m.insert("a", 1)
    for k, v in m {
        println(k)
    }
    for (k, v) in m {
        println(v)
    }
    for pair in m {
        println(pair.0)
    }
}
"#;
    let p = write_temp("fmt", src);
    let first = run_lx(&["fmt", p.to_str().unwrap()]);
    assert!(
        first.status.success(),
        "fmt 失败：{}",
        String::from_utf8_lossy(&first.stderr)
    );
    let once = std::fs::read_to_string(&p).unwrap();
    for want in ["for k, v in m {", "for (k, v) in m {", "for pair in m {"] {
        assert!(once.contains(want), "fmt 改坏了循环头 `{want}`：\n{once}");
    }
    // 幂等：再 fmt 一次不再变
    let second = run_lx(&["fmt", p.to_str().unwrap()]);
    assert!(second.status.success());
    let twice = std::fs::read_to_string(&p).unwrap();
    let _ = std::fs::remove_file(&p);
    assert_eq!(once, twice, "fmt 不幂等");
}
