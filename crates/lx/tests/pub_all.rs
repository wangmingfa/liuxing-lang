//! `pub(all)` 端到端回归：struct 全部字段 / enum 全部变体的字段一键公开。
//!
//! 覆盖：
//! - 运行 `tests/core/pub_all.lx`：构造、字段读写、枚举解构行为如常
//! - `lx fmt` 把 `pub ( all )` 规范成 `pub(all)` 且幂等
//! - `pub(crate)` 与 `pub(all)` 用在非 struct/enum 项上报 LX0297
//! - `lx doc` 把展开后的字段可见性写进文档（struct 字段、枚举结构体变体字段、元组结构体匿名字段）
//! - `lx doc --strict` 仍把 `pub(all)` 项当 pub 项查文档（缺注释给 W0120）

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
    let path = std::env::temp_dir().join(format!("lx-puball-{}-{name}.lx", std::process::id()));
    std::fs::write(&path, src).unwrap();
    path
}

#[test]
fn pub_all_runs_like_per_field_pub() {
    let entry = repo_root().join("tests/core/pub_all.lx");
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&entry)
        .output()
        .expect("启动 lx 失败");
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert_eq!(
        stdout, "localhost\n8080\n7\n1\n2\nready\n0\n7\n",
        "stderr:\n{stderr}"
    );
}

#[test]
fn fmt_normalizes_pub_all_spacing() {
    let path = write_temp(
        "fmt",
        "pub ( all )   struct S { x: i32 }\n\
         pub(all) enum E { A { y: i32 } }\n\
         fn main() {}\n",
    );
    let first = run_lx(&["fmt", path.to_str().unwrap()]);
    assert!(
        first.status.success(),
        "fmt 失败：{}",
        String::from_utf8_lossy(&first.stderr)
    );
    let once = std::fs::read_to_string(&path).unwrap();
    assert_eq!(
        once,
        "pub(all) struct S { x: i32 }\n\
         pub(all) enum E { A { y: i32 } }\n\
         fn main() {}\n"
    );
    let second = run_lx(&["fmt", path.to_str().unwrap()]);
    assert!(second.status.success(), "fmt 应幂等成功");
    let twice = std::fs::read_to_string(&path).unwrap();
    let _ = std::fs::remove_file(&path);
    assert_eq!(once, twice, "fmt 应幂等");
}

#[test]
fn other_pub_forms_are_rejected_with_lx0297() {
    // `pub(crate)` 等括号参数 v0 不支持
    let path = write_temp("crate", "pub(crate) struct S { x: i32 }\nfn main() {}\n");
    let out = run_lx(&["check", path.to_str().unwrap()]);
    let _ = std::fs::remove_file(&path);
    assert_eq!(out.status.code(), Some(1), "应报语法错误");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("LX0297") && stderr.contains("只支持 `pub(all)`"),
        "stderr：{stderr}"
    );

    // `pub(all)` 只能用在 struct / enum 前
    for (name, src) in [
        ("fn", "pub(all) fn f() {}\nfn main() {}\n"),
        ("trait", "pub(all) trait T { fn m(); }\nfn main() {}\n"),
        ("const", "pub(all) const C: i32 = 1\nfn main() {}\n"),
        ("let", "pub(all) let g: i32 = 1\nfn main() {}\n"),
        ("mod", "pub(all) mod m {}\nfn main() {}\n"),
    ] {
        let path = write_temp(name, src);
        let out = run_lx(&["check", path.to_str().unwrap()]);
        let _ = std::fs::remove_file(&path);
        assert_eq!(out.status.code(), Some(1), "{name} 应被拒");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            stderr.contains("LX0297") && stderr.contains("只能用在 `struct` 或 `enum` 前"),
            "{name} stderr：{stderr}"
        );
    }
}

#[test]
fn doc_shows_expanded_field_visibility() {
    let path = write_temp(
        "doc",
        "/// 全公开配置。\n\
         pub(all) struct Config { host: str, port: i32 }\n\
         \n\
         /// 只有项公开。\n\
         pub struct Plain { value: i32 }\n\
         \n\
         /// 全公开事件。\n\
         pub(all) enum Event {\n\
             Started,\n\
             Named { name: str, code: i32 },\n\
         }\n\
         \n\
         /// 元组结构体全部字段公开。\n\
         pub(all) struct Point(i32, i32)\n",
    );
    let out = run_lx(&["doc", path.to_str().unwrap()]);
    let _ = std::fs::remove_file(&path);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "stderr：{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        stdout.contains("- pub host: str"),
        "struct 字段要展开：{stdout}"
    );
    assert!(stdout.contains("- pub port: i32"), "{stdout}");
    assert!(
        stdout.contains("- value: i32"),
        "对照项不应多出 pub：{stdout}"
    );
    assert!(
        stdout.contains("Named { pub name: str, pub code: i32 }"),
        "枚举结构体变体字段要展开：{stdout}"
    );
    assert!(
        stdout.contains("- pub 0: i32"),
        "元组结构体字段也要展开：{stdout}"
    );
}

#[test]
fn doc_strict_still_checks_pub_all_items() {
    let path = write_temp(
        "strict",
        "pub(all) struct S { x: i32 }\n\
         pub(all) enum E { A { y: i32 } }\n\
         /// 有文档。\n\
         pub(all) struct Documented { z: i32 }\n",
    );
    let out = run_lx(&["doc", "--strict", path.to_str().unwrap()]);
    let _ = std::fs::remove_file(&path);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(0), "告警不阻断：{stderr}");
    assert_eq!(
        stderr.matches("W0120").count(),
        2,
        "两个缺文档的 pub(all) 项都要告警：{stderr}"
    );
    assert!(stderr.contains("pub struct 缺少文档注释"), "{stderr}");
    assert!(stderr.contains("pub enum 缺少文档注释"), "{stderr}");
    assert!(
        !stderr.contains("Documented"),
        "已写 /// 的不该告警：{stderr}"
    );
}
