//! `pub use` 模块重导出回归。
//!
//! 覆盖：
//! - 运行 `tests/core/pub_use*.lx`：跨文件门面、链式重导出、函数/struct/enum/trait/常量/
//!   类型别名、别名与原路径身份一致、重导出模块内短名、`--split` 输出一致
//! - 私有目标 `LX0277`、未解析 `LX0272`、循环重导出 `LX0272`、重名冲突 `LX0231`
//! - `as` 别名不泄漏原名
//! - 类型别名与跨包依赖经重导出导入
//! - `lx doc` 展示 `pub use` 条目

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
}

fn lx(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_lx"))
        .args(args)
        .output()
        .expect("启动 lx 失败")
}

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("lx-pubuse-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("建临时目录失败");
    dir
}

fn std_out(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).replace("\r\n", "\n")
}

fn std_err(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

fn check_diag(tag: &str, src: &str) -> String {
    let dir = temp_dir(tag);
    let main = dir.join("main.lx");
    std::fs::write(&main, src).expect("写临时源文件失败");
    let out = lx(&["check", main.to_str().unwrap()]);
    let err = std_err(&out);
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(out.status.code(), Some(1), "应报错：{src}\n{err}");
    err
}

fn run_src(tag: &str, src: &str) -> String {
    let dir = temp_dir(tag);
    let main = dir.join("main.lx");
    std::fs::write(&main, src).expect("写临时源文件失败");
    let out = lx(&["run", main.to_str().unwrap()]);
    let stdout = std_out(&out);
    let stderr = std_err(&out);
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        out.status.success(),
        "运行失败：\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    stdout
}

fn write_files(dir: &Path, files: &[(&str, &str)]) {
    for (name, content) in files {
        let path = dir.join(name);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("建子目录失败");
        }
        std::fs::write(&path, content).expect("写临时源文件失败");
    }
}

#[test]
fn pub_use_core_runs() {
    let entry = repo_root().join("tests/core/pub_use.lx");
    let want = "2\n3\n5\nblue\npoint\npoint\n6\n6\ntrue\nfalse\n4\n2\n";
    for args in [vec!["run"], vec!["run", "--split"]] {
        let mut argv = args.clone();
        argv.push(entry.to_str().unwrap());
        let out = lx(&argv);
        let stdout = std_out(&out);
        let stderr = std_err(&out);
        assert!(
            out.status.success(),
            "{args:?} 失败：\nstdout:\n{stdout}\nstderr:\n{stderr}"
        );
        assert_eq!(stdout, want, "{args:?} 输出不一致，stderr:\n{stderr}");
    }
}

#[test]
fn pub_use_rejects_private_target() {
    let err = check_diag(
        "private",
        "mod inner {\n\
             fn secret(): i32 { 1 }\n\
             pub fn ok(): i32 { 2 }\n\
         }\n\
         pub use @inner::secret\n\
         fn main() { println(1) }\n",
    );
    assert!(err.contains("LX0277"), "{err}");
    assert!(err.contains("私有"), "{err}");
    assert!(err.contains("inner::secret"), "{err}");
}

#[test]
fn pub_use_reports_unresolved_target() {
    let err = check_diag(
        "unresolved",
        "mod inner {\n\
             pub fn ok(): i32 { 1 }\n\
         }\n\
         pub use @inner::missing\n\
         fn main() { println(1) }\n",
    );
    assert!(err.contains("LX0272"), "{err}");
    assert!(err.contains("无法解析"), "{err}");
    assert!(err.contains("missing"), "{err}");
}

#[test]
fn pub_use_reports_duplicate_names() {
    let err = check_diag(
        "dup",
        "mod inner {\n\
             pub fn a(): i32 { 1 }\n\
             pub fn b(): i32 { 2 }\n\
         }\n\
         pub use @inner::a as X\n\
         pub use @inner::b as X\n\
         fn main() { println(1) }\n",
    );
    assert!(err.contains("LX0231"), "{err}");
    assert!(err.contains("重复定义"), "{err}");

    let err = check_diag(
        "dup-item",
        "pub fn same(): i32 { 1 }\n\
         mod inner {\n\
             pub fn a(): i32 { 2 }\n\
         }\n\
         pub use @inner::a as same\n\
         fn main() { println(1) }\n",
    );
    assert!(err.contains("LX0231"), "{err}");
    assert!(err.contains("同模块已有项"), "{err}");
}

#[test]
fn pub_use_reports_cycles() {
    let err = check_diag(
        "cycle",
        "pub use self::B as A\n\
         pub use self::A as B\n\
         fn main() { println(1) }\n",
    );
    assert!(err.contains("LX0272"), "{err}");
    assert!(err.contains("循环重导出"), "{err}");
    assert!(err.contains(" -> "), "{err}");
}

#[test]
fn pub_use_alias_does_not_leak_original_name() {
    let err = check_diag(
        "leak",
        "mod inner {\n\
             pub struct Point { pub x: i32 }\n\
         }\n\
         mod facade {\n\
             pub use @inner::Point as Pt\n\
         }\n\
         fn main() {\n\
             let p: @facade::Pt = @inner::Point { x: 1 }\n\
             println(p.x)\n\
             let q: @facade::Point = p\n\
             println(q.x)\n\
         }\n",
    );
    assert!(err.contains("LX0207"), "{err}");
    assert!(err.contains("facade::Point"), "{err}");
}

#[test]
fn pub_use_type_alias_to_struct_keeps_identity() {
    let out = run_src(
        "type-alias",
        "mod inner {\n\
             pub struct Point { pub x: i32 }\n\
             pub type P2 = Point\n\
         }\n\
         mod facade {\n\
             pub use @inner::P2 as P3\n\
         }\n\
         fn main() {\n\
             let p: @facade::P3 = @inner::Point { x: 7 }\n\
             let q: @inner::Point = p\n\
             println(q.x)\n\
         }\n",
    );
    assert_eq!(out, "7\n");
}

#[test]
fn pub_use_works_across_packages() {
    let root = temp_dir("pkg");
    let dep = root.join("dep");
    let app = root.join("app");
    std::fs::create_dir_all(&dep).unwrap();
    std::fs::create_dir_all(&app).unwrap();
    std::fs::write(
        dep.join("lx.toml"),
        "[package]\nname = \"dep\"\nversion = \"0.1.0\"\nkind = \"lib\"\n",
    )
    .unwrap();
    write_files(
        &dep,
        &[
            (
                "inner.lx",
                "pub struct Thing { pub v: i32 }\n\
                 pub fn make(v: i32): Thing { Thing { v: v } }\n",
            ),
            (
                "api.lx",
                "pub use @inner::Thing as Item\npub use @inner::make\n",
            ),
            (
                "lib.lx",
                "pub use @api::Item\npub use @api::make as build\n",
            ),
        ],
    );
    std::fs::write(
        app.join("lx.toml"),
        format!(
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[[bin]]\nname = \"app\"\npath = \"main.lx\"\n\n[deps]\ndep = {{ path = \"{}\" }}\n",
            dep.display()
        ),
    )
    .unwrap();
    std::fs::write(
        app.join("main.lx"),
        "use dep::Item\n\
         use dep::build\n\
         fn main() {\n\
             let x: Item = build(42)\n\
             println(x.v)\n\
             let y: dep::inner::Thing = x\n\
             println(y.v)\n\
         }\n",
    )
    .unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg("main.lx")
        .current_dir(&app)
        .output()
        .expect("启动 lx 失败");
    let stdout = std_out(&out);
    let stderr = std_err(&out);
    let _ = std::fs::remove_dir_all(&root);
    assert!(
        out.status.success(),
        "跨包运行失败：\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    assert_eq!(stdout, "42\n42\n", "stderr:\n{stderr}");
}

#[test]
fn pub_use_docgen_lists_reexports() {
    let dir = temp_dir("doc");
    let main = dir.join("main.lx");
    std::fs::write(
        &main,
        "mod inner {\n\
             /// 构造入口。\n\
             pub fn make(): i32 { 1 }\n\
         }\n\
         /// 对外入口。\n\
         pub use @inner::make as build;\n\
         fn main() { println(build()) }\n",
    )
    .expect("写临时源文件失败");
    let out = lx(&["doc", main.to_str().unwrap()]);
    let stdout = std_out(&out);
    let stderr = std_err(&out);
    let _ = std::fs::remove_dir_all(&dir);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert!(
        stdout.contains("### pub use @inner::make as build;"),
        "doc 应展示重导出条目：\n{stdout}"
    );
    assert!(
        stdout.contains("对外入口。"),
        "doc 应保留重导出文档：\n{stdout}"
    );
}
