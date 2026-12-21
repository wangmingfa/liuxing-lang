//! `lx check` 检查包内子模块：`@` 指向最近的 `lx.toml` 所在包根，文件自身按相对
//! 包根的模块路径展开（如 `packages/lxui/frame/assertions.lx` 的 `use @geom::Rect`）。
//!
//! 覆盖：
//! - 单独检查包内子模块文件能解析 `@` 引用
//! - 目录检查（`lx check <包目录>`）同样通过
//! - 子模块里的错误仍定位回子模块文件自己的行号
//! - 子目录自带 `lx.toml` 时以最近的包根为准

use std::path::PathBuf;
use std::process::{Command, Output};

fn fixture(name: &str, files: &[(&str, &str)]) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("lx-check-pkg-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for (rel, src) in files {
        let p = dir.join(rel);
        if let Some(parent) = p.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(p, src).unwrap();
    }
    dir
}

fn lx(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_lx"))
        .args(args)
        .output()
        .expect("启动 lx 失败")
}

const TOML: &str = "[package]\nname = \"checkpkg\"\nversion = \"0.1.0\"\n";

#[test]
fn submodule_resolves_package_root() {
    let dir = fixture(
        "root",
        &[
            ("lx.toml", TOML),
            (
                "geom.lx",
                "pub fn area(w: i32, h: i32): i32 {\n    w * h\n}\n",
            ),
            (
                "sub/inner.lx",
                "use @geom::area\n\npub fn box_area(): i32 {\n    area(3, 4)\n}\n",
            ),
        ],
    );
    let sub = dir.join("sub/inner.lx");
    let out = lx(&["check", "--no-cache", sub.to_str().unwrap()]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stderr:\n{stderr}");
    let out = lx(&["check", "--no-cache", dir.to_str().unwrap()]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stderr:\n{stderr}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn submodule_error_maps_to_own_file() {
    let dir = fixture(
        "err",
        &[
            ("lx.toml", TOML),
            ("geom.lx", "pub fn area(w: i32): i32 {\n    w\n}\n"),
            (
                "sub/bad.lx",
                "use @geom::area\n\npub fn f(): i32 {\n    missing_fn()\n}\n",
            ),
        ],
    );
    let sub = dir.join("sub/bad.lx");
    let out = lx(&["check", "--no-cache", sub.to_str().unwrap()]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "stderr:\n{stderr}");
    assert!(
        stderr.contains("sub/bad.lx:4"),
        "诊断没指回子模块：\n{stderr}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn nearest_manifest_wins() {
    let dir = fixture(
        "nearest",
        &[
            ("lx.toml", TOML),
            ("geom.lx", "pub fn area(): i32 {\n    1\n}\n"),
            ("sub/lx.toml", TOML),
            ("sub/geom.lx", "pub fn local_only(): i32 {\n    2\n}\n"),
            (
                "sub/inner.lx",
                "use @geom::local_only\n\npub fn f(): i32 {\n    local_only()\n}\n",
            ),
        ],
    );
    let sub = dir.join("sub/inner.lx");
    let out = lx(&["check", "--no-cache", sub.to_str().unwrap()]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stderr:\n{stderr}");
    let _ = std::fs::remove_dir_all(&dir);
}
