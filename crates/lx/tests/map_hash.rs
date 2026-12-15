//! `Map`/`Set` 的结构体键（Map/Set 键设计 v1 §3、§4）端到端回归。
//!
//! 覆盖：
//! - 手写 `impl Hash` + `impl Eq` 的 `copy struct` 能当键：插入 / 查找 /
//!   删除 / 遍历 / `Set` 都对（跑 `tests/core/map_struct_key.lx` 比对输出）
//! - 枚举键、`#[derive(Eq)]` + 手写 `impl Hash`
//! - 键的资格三条件缺哪条都报 `LX0313`：缺 Hash、缺 Eq、不是 `copy`
//! - `hash` 方法签名不对报 `LX0314`
//! - 标量键（整数 / `char` / `bool` / `str` / 浮点）照旧可用

use std::path::PathBuf;
use std::process::Command;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
}

fn run_lx(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_lx"))
        .args(args)
        .output()
        .expect("启动 lx 失败")
}

fn write_temp(name: &str, src: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("lx-maphash-{}", std::process::id()));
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

/// 跑 `lx run`，返回（是否成功，stdout 归一后的文本）
fn run(name: &str, src: &str) -> (bool, String, String) {
    let p = write_temp(name, src);
    let out = run_lx(&["run", p.to_str().unwrap()]);
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr).to_string();
    let _ = std::fs::remove_file(&p);
    (out.status.success(), stdout, stderr)
}

/// `impl Eq` 的定义，夹在别的代码里复用
const EQ_POINT: &str = r#"
impl Eq for Point {
    fn eq(&self, other: &Point): bool {
        self.x == other.x && self.y == other.y
    }
}
"#;

/// `impl Hash` 的定义，夹在别的代码里复用
const HASH_POINT: &str = r#"
impl Hash for Point {
    fn hash(&self, seed: u64): u64 {
        self.x.hash(seed) ^ self.y.hash(seed)
    }
}
"#;

#[test]
fn struct_key_map_roundtrip() {
    let entry = repo_root().join("tests/core/map_struct_key.lx");
    assert!(entry.exists(), "找不到用例：{}", entry.display());

    let out = run_lx(&["run", entry.to_str().unwrap()]);
    // Windows 的 println 输出 CRLF，比较前统一成 LF
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");

    let want = "\
10
20
-1
2
true
30
true
1
false
true
false
1
true
false
1
1
";
    assert_eq!(stdout, want, "结构体键的 Map/Set 行为与预期不符");
}

#[test]
fn derive_eq_with_manual_hash_works() {
    let src = format!(
        r#"#[derive(Eq)]
copy struct Point {{ x: i32, y: i32 }}
{HASH_POINT}
fn main() {{
    let mut m: Map<Point, i32> = Map::new()
    m.insert(Point {{ x: 1, y: 2 }}, 10)
    println(m.get_or(Point {{ x: 1, y: 2 }}, 0))
    println(m.len())
}}
"#
    );
    let (ok, stdout, stderr) = run("derive-eq", &src);
    assert!(ok, "stderr:\n{stderr}");
    assert_eq!(stdout, "10\n1\n", "派生 Eq + 手写 Hash 的结构体键应当可用");
}

#[test]
fn missing_hash_is_rejected() {
    let src = format!(
        r#"copy struct Point {{ x: i32, y: i32 }}
{EQ_POINT}
fn main() {{
    let mut m: Map<Point, i32> = Map::new()
    m.insert(Point {{ x: 1, y: 2 }}, 10)
    ()
}}
"#
    );
    let (ok, err) = check("missing-hash", &src);
    assert!(!ok, "缺 Hash 的结构体键应当报错：\n{err}");
    assert!(err.contains("LX0313"), "应当报 LX0313：\n{err}");
    assert!(err.contains("Hash"), "消息应点明缺 Hash：\n{err}");
}

#[test]
fn missing_eq_is_rejected() {
    let src = format!(
        r#"copy struct Point {{ x: i32, y: i32 }}
{HASH_POINT}
fn main() {{
    let mut m: Map<Point, i32> = Map::new()
    m.insert(Point {{ x: 1, y: 2 }}, 10)
    ()
}}
"#
    );
    let (ok, err) = check("missing-eq", &src);
    assert!(!ok, "缺 Eq 的结构体键应当报错：\n{err}");
    assert!(err.contains("LX0313"), "应当报 LX0313：\n{err}");
    assert!(err.contains("Eq"), "消息应点明缺 Eq：\n{err}");
}

#[test]
fn non_copy_key_is_rejected() {
    let src = format!(
        r#"struct Point {{ x: i32, y: i32 }}
{EQ_POINT}
{HASH_POINT}
fn main() {{
    let mut m: Map<Point, i32> = Map::new()
    m.insert(Point {{ x: 1, y: 2 }}, 10)
    ()
}}
"#
    );
    let (ok, err) = check("non-copy", &src);
    assert!(!ok, "非 copy 的结构体键应当报错：\n{err}");
    assert!(err.contains("LX0313"), "应当报 LX0313：\n{err}");
    assert!(err.contains("copy"), "消息应点明要 copy：\n{err}");
}

#[test]
fn bad_hash_signature_is_rejected() {
    let src = r#"copy struct Point { x: i32, y: i32 }

impl Hash for Point {
    fn hash(&self, seed: i32): i32 {
        seed
    }
}

fn main() {
    let mut m: Map<Point, i32> = Map::new()
    m.insert(Point { x: 1, y: 2 }, 10)
    ()
}
"#;
    let (ok, err) = check("bad-hash-sig", src);
    assert!(!ok, "hash 签名不对应当报错：\n{err}");
    assert!(err.contains("LX0314"), "应当报 LX0314：\n{err}");
}

#[test]
fn scalar_keys_still_work() {
    let src = r#"fn main() {
    let mut m: Map<i32, str> = Map::new()
    m.insert(1, "one")
    let mut c: Map<char, i32> = Map::new()
    c.insert('a', 1)
    let mut b: Map<bool, i32> = Map::new()
    b.insert(true, 1)
    let mut s: Map<str, i32> = Map::new()
    s.insert("k", 1)
    let mut f: Map<f64, i32> = Map::new()
    f.insert(1.5, 1)
    f.insert(1.0, 2)
    println(m.get_or(1, ""))
    println(c.get_or('a', 0))
    println(b.get_or(true, 0))
    println(s.get_or("k", 0))
    println(f.get_or(1.5, 0))
    println(f.get_or(1.0, 0))
    println(f.len())
}
"#;
    let (ok, stdout, stderr) = run("scalar-keys", src);
    assert!(ok, "stderr:\n{stderr}");
    // 浮点键按位混合（设计稿 §12-3）：1.5 与 1.0 是两个不同的键
    assert_eq!(
        stdout, "one\n1\n1\n1\n1\n2\n2\n",
        "标量键行为不应受结构体键支持影响"
    );
}
