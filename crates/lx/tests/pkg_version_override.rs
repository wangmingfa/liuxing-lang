//! 命令行 / 环境覆盖包版本元数据：`-D PKG_VERSION=...` / `LX_DEFINE_PKG_VERSION`。
//!
//! 覆盖：
//! - 只作用于入口包（`pkgs[0]`）：入口的 `LX_PKG_VERSION` 与 `{ pkg = "version" }` 跟随覆盖，
//!   依赖包仍取各自 `lx.toml` 的 version；
//! - 覆盖值永远是 `str`（`-D PKG_VERSION=12345` 不会变成整数导致类型错误）；
//! - 优先级 `-D` > `LX_DEFINE_PKG_VERSION`；改值后重新运行必须重新编译（缓存不返回旧值）；
//! - 入口包没写 `[package] version` 时也能靠 `-D PKG_VERSION=...` / 环境补上；
//! - `PKG_NAME` 同理只覆盖入口包，`OS` / `ARCH` / `TARGET` 仍禁止覆盖。

use std::path::PathBuf;
use std::process::{Command, Output};

fn fixture(name: &str, files: &[(&str, &str)]) -> PathBuf {
    let dir =
        std::env::temp_dir().join(format!("lx-pkgver-override-{name}-{}", std::process::id()));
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

fn lx_env(args: &[&str], envs: &[(&str, &str)]) -> Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_lx"));
    cmd.args(args);
    for (k, v) in envs {
        cmd.env(k, v);
    }
    cmd.output().expect("启动 lx 失败")
}

fn stdout_of(out: &Output) -> String {
    String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n")
}

fn stderr_of(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

#[test]
fn cli_overrides_entry_package_version_only() {
    let dir = fixture(
        "override",
        &[
            (
                "app/lx.toml",
                "[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n\
                 [deps]\ndep = { path = \"../dep\" }\n\n\
                 [consts]\n\
                 RULE_VER = { pkg = \"version\" }\n\
                 RULE_NAME = { pkg = \"name\" }\n",
            ),
            (
                "app/main.lx",
                "const FROM_BUILTIN: str = LX_PKG_VERSION\n\n\
                 fn main() {\n\
                 \x20   println(LX_PKG_VERSION)\n\
                 \x20   println(FROM_BUILTIN)\n\
                 \x20   println(LX_RULE_VER)\n\
                 \x20   println(LX_PKG_NAME)\n\
                 \x20   println(LX_RULE_NAME)\n\
                 \x20   println(dep::version())\n\
                 }\n",
            ),
            (
                "dep/lx.toml",
                "[package]\nname = \"dep\"\nversion = \"2.0.0\"\n",
            ),
            (
                "dep/lib.lx",
                "pub fn version(): str {\n    return LX_PKG_VERSION\n}\n",
            ),
        ],
    );
    let entry = dir.join("app/main.lx");
    let entry = entry.to_str().unwrap();

    // 未覆盖：入口取自己的 0.1.0，依赖取自己的 2.0.0
    let out = lx(&["run", entry]);
    let stdout = stdout_of(&out);
    let stderr = stderr_of(&out);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert_eq!(stdout, "0.1.0\n0.1.0\n0.1.0\napp\napp\n2.0.0\n");

    // GitHub Release 场景：把 tag 作为入口包版本传入；依赖包版本保持不变
    let out = lx(&["run", entry, "-D", "PKG_VERSION=v1.2.3"]);
    let stdout = stdout_of(&out);
    let stderr = stderr_of(&out);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert_eq!(stdout, "v1.2.3\nv1.2.3\nv1.2.3\napp\napp\n2.0.0\n");

    // 覆盖值永远按 str 处理：纯数字 tag 不能触发整数推断
    let out = lx(&["run", entry, "--define=PKG_VERSION=12345"]);
    let stdout = stdout_of(&out);
    let stderr = stderr_of(&out);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert_eq!(stdout, "12345\n12345\n12345\napp\napp\n2.0.0\n");

    // 环境变量覆盖 + 命令行优先 + 改值后缓存失效
    let out = lx_env(&["run", entry], &[("LX_DEFINE_PKG_VERSION", "env-tag")]);
    let stdout = stdout_of(&out);
    let stderr = stderr_of(&out);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert_eq!(stdout, "env-tag\nenv-tag\nenv-tag\napp\napp\n2.0.0\n");

    let out = lx_env(
        &["run", entry, "-D", "PKG_VERSION=cli-tag"],
        &[("LX_DEFINE_PKG_VERSION", "env-tag")],
    );
    let stdout = stdout_of(&out);
    let stderr = stderr_of(&out);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert_eq!(stdout, "cli-tag\ncli-tag\ncli-tag\napp\napp\n2.0.0\n");

    // PKG_NAME 同理只覆盖入口包
    let out = lx(&["run", entry, "-D", "PKG_NAME=renamed-app"]);
    let stdout = stdout_of(&out);
    let stderr = stderr_of(&out);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert_eq!(
        stdout,
        "0.1.0\n0.1.0\n0.1.0\nrenamed-app\nrenamed-app\n2.0.0\n"
    );

    // OS/ARCH/TARGET 不开放命令行覆盖（应由 --target / LX_TARGET 决定）
    let out = lx(&["check", "--no-cache", "-D", "OS=custom", entry]);
    let stderr = stderr_of(&out);
    assert_eq!(out.status.code(), Some(2), "stderr:\n{stderr}");
    assert!(stderr.contains("内置"), "stderr:\n{stderr}");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn cli_override_satisfies_missing_manifest_version() {
    let dir = fixture(
        "missing-version",
        &[
            ("app/lx.toml", "[package]\nname = \"app\"\n"),
            (
                "app/main.lx",
                "const V: str = LX_PKG_VERSION\nfn main() {\n    println(V)\n}\n",
            ),
        ],
    );
    let entry = dir.join("app/main.lx");
    let entry = entry.to_str().unwrap();

    let bad = lx(&["check", "--no-cache", entry]);
    let stderr = stderr_of(&bad);
    assert_eq!(bad.status.code(), Some(1), "stderr:\n{stderr}");
    assert!(stderr.contains("LX0292"), "stderr:\n{stderr}");

    let ok = lx(&["check", "--no-cache", "-D", "PKG_VERSION=0.9.0", entry]);
    assert!(ok.status.success(), "stderr:\n{}", stderr_of(&ok));

    let out = lx(&["run", entry, "-D", "PKG_VERSION=0.9.0"]);
    let stdout = stdout_of(&out);
    let stderr = stderr_of(&out);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert_eq!(stdout, "0.9.0\n");

    let out = lx_env(&["run", entry], &[("LX_DEFINE_PKG_VERSION", "0.9.1")]);
    let stdout = stdout_of(&out);
    let stderr = stderr_of(&out);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert_eq!(stdout, "0.9.1\n");

    let _ = std::fs::remove_dir_all(&dir);
}
