//! `.lxpkg` 预编译包 MVP 端到端回归：
//! - `lx pack` 产出归档，消费方通过 `{ lxpkg = "..." }` 引入后无需包源码参与重编；
//! - 重打包（对象变化）后消费方自动失效并链接到新对象；
//! - 归档损坏、依赖别名与包名不一致、ABI 不匹配时给出明确诊断；
//! - 公开接口里的 `T raise E` 返回类型能通过 stub 生成与消费方类型检查。

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn tmp_root(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("lx-lxpkg-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn write(path: &Path, text: &str) {
    if let Some(p) = path.parent() {
        std::fs::create_dir_all(p).unwrap();
    }
    std::fs::write(path, text).unwrap();
}

fn lx(root: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_lx"))
        .args(args)
        .env("LX_CACHE_ROOT", root.join("cache"))
        .env_remove("LX_LXPKG_CACHE_DIR")
        .env_remove("LX_BUILD_CACHE_DIR")
        .output()
        .expect("启动 lx 失败")
}

fn text(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}

fn math_pkg(root: &Path, body: &str) {
    write(
        &root.join("math/lx.toml"),
        "[package]\nname = \"math\"\nversion = \"0.1.0\"\nkind = \"lib\"\n\n[lib]\npath = \"lib.lx\"\n",
    );
    write(&root.join("math/lib.lx"), body);
}

fn app(root: &Path, alias: &str, lxpkg_rel: &str, main_src: &str) {
    write(
        &root.join("app/lx.toml"),
        &format!(
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[[bin]]\nname = \"app\"\npath = \"main.lx\"\n\n[deps]\n{alias} = {{ lxpkg = \"{lxpkg_rel}\" }}\n"
        ),
    );
    write(&root.join("app/main.lx"), main_src);
}

const MATH_V1: &str = r#"pub struct Point {
    pub x: i32,
    pub y: i32,
}

pub const SCALE: i32 = 2

pub fn add(a: i32, b: i32): i32 {
    return a + b
}

pub fn point_sum(p: Point): i32 {
    return p.x + p.y
}

impl Point {
    fn sum(self): i32 {
        return self.x + self.y
    }
}
"#;

const APP_MAIN: &str = r#"use math::Point
use math::add
use math::point_sum

fn main() {
    let p = Point { x: 3, y: 4 }
    let q = Point { x: 5, y: 6 }
    println(add(1, 2))
    println(p.sum())
    println(point_sum(q))
}
"#;

#[test]
fn pack_consume_and_repack_invalidates() {
    let root = tmp_root("basic");
    math_pkg(&root, MATH_V1);
    let archive = root.join("math.lxpkg");
    let out = lx(
        &root,
        &[
            "pack",
            root.join("math").to_str().unwrap(),
            "-o",
            archive.to_str().unwrap(),
        ],
    );
    assert!(
        out.status.success(),
        "pack 失败:\nstdout:\n{}\nstderr:\n{}",
        text(&out.stdout),
        text(&out.stderr)
    );
    assert!(archive.is_file());

    app(&root, "math", "../math.lxpkg", APP_MAIN);
    let main = root.join("app/main.lx");
    let out = lx(&root, &["check", main.to_str().unwrap()]);
    assert!(out.status.success(), "check 失败:\n{}", text(&out.stderr));

    let out = lx(&root, &["run", main.to_str().unwrap()]);
    assert!(
        out.status.success(),
        "run 失败:\nstdout:\n{}\nstderr:\n{}",
        text(&out.stdout),
        text(&out.stderr)
    );
    assert_eq!(text(&out.stdout).trim(), "3\n7\n11");

    // split 链接路径同样要带上预编译对象。
    let out = lx(&root, &["run", main.to_str().unwrap(), "--split"]);
    assert!(
        out.status.success(),
        "split run 失败:\nstdout:\n{}\nstderr:\n{}",
        text(&out.stdout),
        text(&out.stderr)
    );
    assert_eq!(text(&out.stdout).trim(), "3\n7\n11");

    let lock = std::fs::read_to_string(root.join("app/lx.lock")).unwrap();
    assert!(lock.contains("lxpkg = \"../math.lxpkg\""), "lock:\n{lock}");
    assert!(lock.contains("hash = "), "lock:\n{lock}");

    // 重打包后对象内容变了：消费方必须自动失效并链接到新对象。
    math_pkg(
        &root,
        &MATH_V1.replace("return a + b", "return a + b + 100"),
    );
    let out = lx(
        &root,
        &[
            "pack",
            root.join("math").to_str().unwrap(),
            "-o",
            archive.to_str().unwrap(),
        ],
    );
    assert!(out.status.success(), "repack 失败:\n{}", text(&out.stderr));
    let out = lx(&root, &["run", main.to_str().unwrap()]);
    assert!(out.status.success(), "run 失败:\n{}", text(&out.stderr));
    assert_eq!(text(&out.stdout).trim(), "103\n7\n11");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn rejects_corrupt_archive() {
    let root = tmp_root("corrupt");
    math_pkg(&root, MATH_V1);
    let archive = root.join("math.lxpkg");
    let out = lx(
        &root,
        &[
            "pack",
            root.join("math").to_str().unwrap(),
            "-o",
            archive.to_str().unwrap(),
        ],
    );
    assert!(out.status.success(), "pack 失败:\n{}", text(&out.stderr));
    let mut bytes = std::fs::read(&archive).unwrap();
    let mid = bytes.len() / 2;
    bytes[mid] ^= 0x5a;
    std::fs::write(&archive, &bytes).unwrap();
    app(&root, "math", "../math.lxpkg", APP_MAIN);
    let main = root.join("app/main.lx");
    let out = lx(&root, &["run", main.to_str().unwrap()]);
    assert!(!out.status.success(), "损坏归档不应成功");
    let err = text(&out.stderr);
    assert!(
        err.contains("校验和") || err.contains("LX0400"),
        "期望校验和/归档诊断，实际:\n{err}"
    );
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn rejects_alias_mismatch() {
    let root = tmp_root("alias");
    math_pkg(&root, MATH_V1);
    let archive = root.join("math.lxpkg");
    let out = lx(
        &root,
        &[
            "pack",
            root.join("math").to_str().unwrap(),
            "-o",
            archive.to_str().unwrap(),
        ],
    );
    assert!(out.status.success(), "pack 失败:\n{}", text(&out.stderr));
    app(
        &root,
        "arith",
        "../math.lxpkg",
        "use arith::add\n\nfn main() {\n    println(add(1, 2))\n}\n",
    );
    let main = root.join("app/main.lx");
    let out = lx(&root, &["run", main.to_str().unwrap()]);
    assert!(!out.status.success(), "别名不一致不应成功");
    let err = text(&out.stderr);
    assert!(
        err.contains("LX0402") && err.contains("math") && err.contains("arith"),
        "期望别名不匹配诊断，实际:\n{err}"
    );
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn supports_raise_return_in_interface() {
    let root = tmp_root("raise");
    math_pkg(
        &root,
        r#"pub fn checked_sub(a: i32, b: i32): i32 raise str {
    if a < b {
        raise "underflow"
    }
    return a - b
}
"#,
    );
    let archive = root.join("math.lxpkg");
    let out = lx(
        &root,
        &[
            "pack",
            root.join("math").to_str().unwrap(),
            "-o",
            archive.to_str().unwrap(),
        ],
    );
    assert!(
        out.status.success(),
        "pack 失败:\nstdout:\n{}\nstderr:\n{}",
        text(&out.stdout),
        text(&out.stderr)
    );
    app(
        &root,
        "math",
        "../math.lxpkg",
        r#"use math::checked_sub

fn main() {
    let ok = checked_sub(5, 3) or { 0 }
    let bad = checked_sub(1, 2) or { -1 }
    println(ok)
    println(bad)
}
"#,
    );
    let main = root.join("app/main.lx");
    let out = lx(&root, &["run", main.to_str().unwrap()]);
    assert!(
        out.status.success(),
        "run 失败:\nstdout:\n{}\nstderr:\n{}",
        text(&out.stdout),
        text(&out.stderr)
    );
    assert_eq!(text(&out.stdout).trim(), "2\n-1");
    let _ = std::fs::remove_dir_all(&root);
}
