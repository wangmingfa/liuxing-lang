//! 内置包版本常量 `LX_PKG_VERSION`：编译时从各包自己的 `[package] version` 注入。
//!
//! 覆盖：
//! - 包根、包内子模块、依赖包各自拿到自己的版本；
//! - 改动 `lx.toml` 版本后重新编译自动生效（缓存不返回旧值）；
//! - 用了常量但没写 `version` 时在检查阶段报 LX0292。

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn fixture(name: &str, files: &[(&str, &str)]) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("lx-pkgver-{}-{name}", std::process::id()));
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

fn write(path: &Path, text: &str) {
    std::fs::write(path, text).unwrap();
}

#[test]
fn pkg_version_is_injected_per_package_and_follows_manifest() {
    let dir = fixture(
        "multi",
        &[
            (
                "app/lx.toml",
                "[package]\nname = \"app\"\nversion = \"1.2.3\"\n\n[deps]\ndep = { path = \"../dep\" }\n",
            ),
            (
                "app/main.lx",
                "const VERSION: str = LX_PKG_VERSION\n\nfn main() {\n    println(VERSION)\n    println(@sub::helper::sub_version())\n    println(dep::ver())\n}\n",
            ),
            (
                "app/sub/helper.lx",
                "pub fn sub_version(): str {\n    return LX_PKG_VERSION\n}\n",
            ),
            (
                "dep/lx.toml",
                "[package]\nname = \"dep\"\nversion = \"2.3.4\"\n",
            ),
            (
                "dep/lib.lx",
                "pub const VERSION: str = LX_PKG_VERSION\n\npub fn ver(): str {\n    return VERSION\n}\n",
            ),
        ],
    );
    let entry = dir.join("app/main.lx");

    let out = lx(&["run", entry.to_str().unwrap()]);
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert_eq!(stdout, "1.2.3\n1.2.3\n2.3.4\n");

    // 只改清单版本、不改源码：重新编译必须拿到新版本（不能命中旧缓存）。
    write(
        &dir.join("app/lx.toml"),
        "[package]\nname = \"app\"\nversion = \"1.2.4\"\n\n[deps]\ndep = { path = \"../dep\" }\n",
    );
    let out = lx(&["run", entry.to_str().unwrap()]);
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert_eq!(stdout, "1.2.4\n1.2.4\n2.3.4\n");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn pkg_version_requires_manifest_version() {
    let dir = fixture(
        "missing",
        &[
            ("app/lx.toml", "[package]\nname = \"app\"\n"),
            (
                "app/main.lx",
                "const VERSION: str = LX_PKG_VERSION\nfn main() {\n    println(VERSION)\n}\n",
            ),
        ],
    );
    let entry = dir.join("app/main.lx");
    let out = lx(&["check", "--no-cache", entry.to_str().unwrap()]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "stderr:\n{stderr}");
    assert!(
        stderr.contains("LX0292") && stderr.contains("LX_PKG_VERSION"),
        "stderr:\n{stderr}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}
