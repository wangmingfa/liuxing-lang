//! 按操作系统区分编译期变量：内置 `LX_OS` / `LX_ARCH` / `LX_TARGET` 与 `[consts.<os>]` 覆盖。
//!
//! 用 `lx build --emit-c --target ...` 生成 C 文本断言注入值（可跨目标测试，不执行目标二进制），
//! 再用 `lx check --target` / `LX_TARGET` 验证诊断、覆盖优先级与缓存/目标选择。

use std::path::PathBuf;
use std::process::{Command, Output};

fn fixture(name: &str, files: &[(&str, &str)]) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("lx-consts-os-{name}-{}", std::process::id()));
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
fn target_builtins_and_os_sections_select_by_target() {
    let dir = fixture(
        "select",
        &[
            (
                "app/lx.toml",
                "[package]\nname = \"app\"\nversion = \"1.0.0\"\n\n\
                 [consts]\n\
                 NAME = \"base-name-value\"\n\
                 ONLY_BASE = \"base-only-value\"\n\n\
                 [consts.macos]\n\
                 NAME = \"macos-name-value\"\n\
                 LAYOUT = \"macos-layout-value\"\n\n\
                 [consts.win32]\n\
                 NAME = \"windows-name-value\"\n\
                 LAYOUT = \"windows-layout-value\"\n",
            ),
            (
                "app/main.lx",
                "fn main() {\n\
                 \x20   println(LX_OS)\n\
                 \x20   println(LX_ARCH)\n\
                 \x20   println(LX_TARGET)\n\
                 \x20   println(LX_NAME)\n\
                 \x20   println(LX_ONLY_BASE)\n\
                 }\n",
            ),
            ("app/layout.lx", "fn main() {\n    println(LX_LAYOUT)\n}\n"),
        ],
    );
    let main = dir.join("app/main.lx");
    let main = main.to_str().unwrap();

    // Windows：命中 `[consts.win32]`（别名归一化为 windows），覆盖基础 NAME
    let win_c = dir.join("win.c");
    let out = lx(&[
        "build",
        main,
        "--emit-c",
        "--c",
        win_c.to_str().unwrap(),
        "--target",
        "windows-x86_64",
    ]);
    let stderr = stderr_of(&out);
    assert!(out.status.success(), "stderr:\n{stderr}");
    let c = std::fs::read_to_string(&win_c).unwrap();
    for needle in [
        "\"windows\"",
        "\"x86_64\"",
        "\"windows-x86_64\"",
        "\"windows-name-value\"",
        "\"base-only-value\"",
    ] {
        assert!(c.contains(needle), "生成 C 缺少 {needle}:\n{stderr}");
    }
    assert!(
        !c.contains("macos-name-value"),
        "windows 目标不应注入 macos 值"
    );

    // macOS（darwin 别名）：命中 `[consts.macos]`
    let mac_c = dir.join("mac.c");
    let out = lx(&[
        "build",
        main,
        "--emit-c",
        "--c",
        mac_c.to_str().unwrap(),
        "--target",
        "darwin-aarch64",
    ]);
    let stderr = stderr_of(&out);
    assert!(out.status.success(), "stderr:\n{stderr}");
    let c = std::fs::read_to_string(&mac_c).unwrap();
    for needle in [
        "\"macos\"",
        "\"aarch64\"",
        "\"macos-aarch64\"",
        "\"macos-name-value\"",
        "\"base-only-value\"",
    ] {
        assert!(c.contains(needle), "生成 C 缺少 {needle}:\n{stderr}");
    }
    assert!(
        !c.contains("windows-name-value"),
        "macos 目标不应注入 windows 值"
    );

    // 仅在某 OS 小节中出现的变量：命中该 OS 有值；其它 OS 报 LX0292 并指出当前系统与所在小节
    let layout = dir.join("app/layout.lx");
    let layout = layout.to_str().unwrap();
    let ok = lx(&["check", "--no-cache", "--target", "windows", layout]);
    assert!(ok.status.success(), "stderr:\n{}", stderr_of(&ok));
    let bad = lx(&["check", "--no-cache", "--target", "linux", layout]);
    let stderr = stderr_of(&bad);
    assert_eq!(bad.status.code(), Some(1), "stderr:\n{stderr}");
    assert!(
        stderr.contains("LX0292")
            && stderr.contains("LX_LAYOUT")
            && stderr.contains("[consts.macos]")
            && stderr.contains("[consts.windows]")
            && stderr.contains("linux"),
        "stderr:\n{stderr}"
    );

    // 环境变量 LX_TARGET 也决定目标；命令行 --target 优先于环境变量
    let env_ok = lx_env(
        &["check", "--no-cache", layout],
        &[("LX_TARGET", "windows-x86_64")],
    );
    assert!(env_ok.status.success(), "stderr:\n{}", stderr_of(&env_ok));
    let override_bad = lx_env(
        &["check", "--no-cache", "--target", "linux", layout],
        &[("LX_TARGET", "windows-x86_64")],
    );
    let stderr = stderr_of(&override_bad);
    assert_eq!(override_bad.status.code(), Some(1), "stderr:\n{stderr}");
    assert!(stderr.contains("linux"), "stderr:\n{stderr}");

    // 命令行 -D 仍覆盖 OS 小节里的值
    let cli_c = dir.join("cli.c");
    let out = lx(&[
        "build",
        main,
        "--emit-c",
        "--c",
        cli_c.to_str().unwrap(),
        "--target",
        "windows-x86_64",
        "-D",
        "NAME=cli-name-value",
    ]);
    let stderr = stderr_of(&out);
    assert!(out.status.success(), "stderr:\n{stderr}");
    let c = std::fs::read_to_string(&cli_c).unwrap();
    assert!(c.contains("\"cli-name-value\""), "stderr:\n{stderr}");
    assert!(!c.contains("\"windows-name-value\""));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn host_run_reports_host_target() {
    let dir = fixture(
        "host",
        &[
            (
                "app/lx.toml",
                "[package]\nname = \"app\"\nversion = \"1.0.0\"\n\n\
                 [consts]\nNAME = \"base-name\"\n\n\
                 [consts.macos]\nNAME = \"mac-name\"\n\n\
                 [consts.windows]\nNAME = \"win-name\"\n",
            ),
            (
                "app/main.lx",
                "fn main() {\n\
                 \x20   println(LX_OS)\n\
                 \x20   println(LX_ARCH)\n\
                 \x20   println(LX_NAME)\n\
                 }\n",
            ),
        ],
    );
    let main = dir.join("app/main.lx");
    let out = lx(&["run", main.to_str().unwrap()]);
    let stdout = stdout_of(&out);
    let stderr = stderr_of(&out);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    let raw_os = std::env::consts::OS.to_ascii_lowercase();
    let host_os = match raw_os.as_str() {
        "darwin" => "macos",
        "win32" | "win" => "windows",
        other => other,
    };
    let host_arch = std::env::consts::ARCH.to_ascii_lowercase();
    let expected_name = match host_os {
        "macos" => "mac-name",
        "windows" => "win-name",
        _ => "base-name",
    };
    assert_eq!(stdout, format!("{host_os}\n{host_arch}\n{expected_name}\n"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn builtin_os_keys_are_reserved() {
    let dir = fixture(
        "reserved",
        &[
            (
                "app/lx.toml",
                "[package]\nname = \"app\"\nversion = \"1.0.0\"\n\n[consts]\nOS = \"custom\"\n",
            ),
            ("app/main.lx", "fn main() {}\n"),
        ],
    );
    let main = dir.join("app/main.lx");
    let out = lx(&["check", "--no-cache", main.to_str().unwrap()]);
    let stderr = stderr_of(&out);
    assert_eq!(out.status.code(), Some(2), "stderr:\n{stderr}");
    assert!(stderr.contains("LX0278"), "stderr:\n{stderr}");

    let dir2 = fixture(
        "reserved_cli",
        &[("main.lx", "fn main() { println(LX_OS) }\n")],
    );
    let main2 = dir2.join("main.lx");
    let out = lx(&[
        "check",
        "--no-cache",
        "-D",
        "OS=custom",
        main2.to_str().unwrap(),
    ]);
    let stderr = stderr_of(&out);
    assert_eq!(out.status.code(), Some(2), "stderr:\n{stderr}");
    assert!(stderr.contains("内置"), "stderr:\n{stderr}");

    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&dir2);
}
