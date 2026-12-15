//! `Map`/`Set` 的键类型资格（Map/Set 键设计 v1 §3、§10 步骤 1）端到端回归。
//!
//! 覆盖：
//! - 结构体键在**语义层**报 `LX0313`（此前漏到 cc 阶段才炸：生成 `(uint64_t)(struct)`）
//! - 枚举键同样报 `LX0313`
//! - 标量键（整数 / `char` / `bool` / `str`）照常可用

use std::path::PathBuf;
use std::process::Command;

fn run_lx(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_lx"))
        .args(args)
        .output()
        .expect("启动 lx 失败")
}

fn write_temp(name: &str, src: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("lx-mapkey-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(format!("{name}.lx"));
    std::fs::write(&path, src).unwrap();
    path
}

/// 跑 `lx check`，返回（是否成功，stderr 归一后的文本）
fn check(name: &str, src: &str) -> (bool, String) {
    let p = write_temp(name, src);
    let out = run_lx(&["check", p.to_str().unwrap()]);
    let err = String::from_utf8_lossy(&out.stderr).replace("\r\n", "\n");
    let _ = std::fs::remove_file(&p);
    (out.status.success(), err)
}

const STRUCT_KEY: &str = "struct Point { x: i32, y: i32 }\n\nfn main() {\n    let mut m: Map<Point, i32> = Map::new()\n    m.insert(Point { x: 1, y: 2 }, 10)\n}\n";

#[test]
fn struct_key_is_rejected_in_sema() {
    let (ok, err) = check("struct-key", STRUCT_KEY);
    assert!(!ok, "结构体键应当报错：\n{err}");
    assert!(
        err.contains("LX0313"),
        "结构体键应报 LX0313（不该漏到 cc 阶段）：\n{err}"
    );
    assert!(err.contains("Point"), "消息应点明键类型：\n{err}");
}

#[test]
fn enum_key_is_rejected_in_sema() {
    let src = "enum E { A, B }\n\nfn main() {\n    let mut m: Map<E, i32> = Map::new()\n    m.insert(E::A, 10)\n}\n";
    let (ok, err) = check("enum-key", src);
    assert!(!ok, "枚举键应当报错：\n{err}");
    assert!(err.contains("LX0313"), "枚举键应报 LX0313：\n{err}");
}

#[test]
fn set_key_is_rejected_in_sema() {
    let src = "struct Point { x: i32, y: i32 }\n\nfn main() {\n    let mut s: Set<Point> = Set::new()\n    s.insert(Point { x: 1, y: 2 })\n}\n";
    let (ok, err) = check("set-key", src);
    assert!(!ok, "Set 的结构体键也应当报错：\n{err}");
    assert!(err.contains("LX0313"), "Set 的结构体键应报 LX0313：\n{err}");
}

#[test]
fn scalar_keys_still_work() {
    let src = "fn main() {\n    let mut m: Map<i32, str> = Map::new()\n    m.insert(1, \"one\")\n    m.insert(2, \"two\")\n    let mut c: Map<char, i32> = Map::new()\n    c.insert('a', 1)\n    let mut b: Map<bool, i32> = Map::new()\n    b.insert(true, 1)\n    let mut s: Map<str, i32> = Map::new()\n    s.insert(\"k\", 1)\n    println(m.get_or(1, \"\"))\n}\n";
    let (ok, err) = check("scalar-keys", src);
    assert!(ok, "标量键不该报错：\n{err}");
    assert!(!err.contains("LX0313"), "标量键不该报 LX0313：\n{err}");
}
