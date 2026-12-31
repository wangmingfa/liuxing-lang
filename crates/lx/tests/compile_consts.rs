//! 任意编译期变量：`lx.toml [consts]`、命令行 `-D`、环境变量与取值规则。
//!
//! 覆盖：
//! - 字符串 / 整数 / 布尔字面量注入，源码统一写 `LX_<KEY>`；
//! - `env` / `git` / `date` / `pkg` 规则与 `default` 回退；
//! - 多包各自的 `[consts]` 互不串值；
//! - 命令行 `-D KEY=VALUE` > 环境 `LX_DEFINE_<KEY>` > 包 `[consts]` 的优先级，
//!   且改值后重新运行自动生效（缓存不返回旧值）；
//! - 规则求值失败（缺环境变量且无 default）报 `LX0292`；
//! - `[consts]` 非法键名报 `LX0278`。

use std::path::PathBuf;
use std::process::{Command, Output};

fn fixture(name: &str, files: &[(&str, &str)]) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("lx-consts-{}-{name}", std::process::id()));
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
fn compile_consts_sources_rules_and_per_package() {
    let dir = fixture(
        "sources",
        &[
            (
                "app/lx.toml",
                "[package]\nname = \"app\"\nversion = \"1.2.3\"\n\n\
                 [deps]\ndep = { path = \"../dep\" }\n\n\
                 [consts]\n\
                 APP_NAME = \"Linc\"\n\
                 MAX_ITEMS = 42\n\
                 DEBUG = false\n\
                 NEG = -7\n\
                 CHANNEL = { env = \"LX_TEST_CONST_CHANNEL\", default = \"dev\" }\n\
                 COMMIT = { git = \"short\", default = \"nogit\" }\n\
                 DAY = { date = \"utc\" }\n\
                 STAMP = { date = \"unix\" }\n\
                 PKG_VER = { pkg = \"version\" }\n\
                 PKG_NAME_RULE = { pkg = \"name\" }\n",
            ),
            (
                "app/main.lx",
                "fn main() {\n\
                 \x20   println(LX_APP_NAME)\n\
                 \x20   println(LX_MAX_ITEMS)\n\
                 \x20   println(LX_DEBUG)\n\
                 \x20   println(LX_NEG)\n\
                 \x20   println(LX_CHANNEL)\n\
                 \x20   println(LX_COMMIT)\n\
                 \x20   println(LX_DAY)\n\
                 \x20   println(LX_STAMP)\n\
                 \x20   println(LX_PKG_VER)\n\
                 \x20   println(LX_PKG_NAME_RULE)\n\
                 \x20   println(LX_PKG_NAME)\n\
                 \x20   println(LX_PKG_VERSION)\n\
                 \x20   println(@sub::val())\n\
                 \x20   println(dep::val())\n\
                 }\n",
            ),
            (
                "app/sub.lx",
                "pub fn val(): str {\n    return LX_APP_NAME\n}\n",
            ),
            (
                "dep/lx.toml",
                "[package]\nname = \"dep\"\nversion = \"9.8.7\"\n\n[consts]\nAPP_NAME = \"DepApp\"\n",
            ),
            (
                "dep/lib.lx",
                "pub fn val(): str {\n    return LX_APP_NAME\n}\n",
            ),
        ],
    );
    let entry = dir.join("app/main.lx");
    let out = lx_env(
        &["run", entry.to_str().unwrap()],
        &[("LX_TEST_CONST_CHANNEL", "nightly")],
    );
    let stdout = stdout_of(&out);
    let stderr = stderr_of(&out);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(lines.len(), 14, "stdout:\n{stdout}");
    assert_eq!(lines[0], "Linc");
    assert_eq!(lines[1], "42");
    assert_eq!(lines[2], "false");
    assert_eq!(lines[3], "-7");
    assert_eq!(lines[4], "nightly");
    assert_eq!(lines[5], "nogit");
    assert_eq!(lines[6].len(), 10, "date rule output: {}", lines[6]);
    assert_eq!(lines[6].matches('-').count(), 2);
    assert!(lines[6].chars().all(|c| c.is_ascii_digit() || c == '-'));
    assert!(lines[7].parse::<i64>().is_ok(), "unix stamp: {}", lines[7]);
    assert_eq!(lines[8], "1.2.3");
    assert_eq!(lines[9], "app");
    assert_eq!(lines[10], "app");
    assert_eq!(lines[11], "1.2.3");
    assert_eq!(lines[12], "Linc");
    assert_eq!(lines[13], "DepApp");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn cli_and_env_override_manifest_and_invalidate_cache() {
    let dir = fixture(
        "override",
        &[
            (
                "app/lx.toml",
                "[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n\
                 [consts]\n\
                 APP_NAME = \"Default\"\n\
                 MODE = \"manifest-mode\"\n\
                 FLAG = true\n\
                 NUM = 1\n",
            ),
            (
                "app/main.lx",
                "fn main() {\n\
                 \x20   println(LX_APP_NAME)\n\
                 \x20   println(LX_MODE)\n\
                 \x20   println(LX_FLAG)\n\
                 \x20   println(LX_NUM)\n\
                 \x20   println(LX_EXTRA)\n\
                 }\n",
            ),
        ],
    );
    let entry = dir.join("app/main.lx");
    let entry = entry.to_str().unwrap();
    let envs = [
        ("LX_DEFINE_APP_NAME", "FromEnv"),
        ("LX_DEFINE_EXTRA", "env-extra"),
    ];

    // 环境变量覆盖清单，并补一个清单里没有的变量。
    let out = lx_env(&["run", entry], &envs);
    let stdout = stdout_of(&out);
    let stderr = stderr_of(&out);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert_eq!(stdout, "FromEnv\nmanifest-mode\ntrue\n1\nenv-extra\n");

    // 命令行覆盖环境变量与清单（源码没变，必须重新编译拿到新值，不能命中旧缓存）。
    let out = lx_env(
        &[
            "run",
            entry,
            "-D",
            "APP_NAME=Cli",
            "--define=MODE=cli-mode",
            "-D NUM=2",
            "-DFLAG=false",
            "--define",
            "EXTRA=cli-extra",
        ],
        &envs,
    );
    let stdout = stdout_of(&out);
    let stderr = stderr_of(&out);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert_eq!(stdout, "Cli\ncli-mode\nfalse\n2\ncli-extra\n");

    // `-D` 也可以只给命令行变量（清单里没有 EXTRA）用于 `lx check`。
    let check_ok = lx_env(
        &["check", "--no-cache", "-D", "EXTRA=check-extra", entry],
        &envs,
    );
    assert!(
        check_ok.status.success(),
        "stderr:\n{}",
        stderr_of(&check_ok)
    );
    let check_missing = lx(&["check", "--no-cache", entry]);
    let stderr = stderr_of(&check_missing);
    assert_eq!(check_missing.status.code(), Some(1), "stderr:\n{stderr}");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn rule_failure_and_invalid_key_report_diagnostics() {
    let dir = fixture(
        "errors",
        &[
            (
                "missing/lx.toml",
                "[package]\nname = \"missing\"\nversion = \"0.1.0\"\n\n\
                 [consts]\nCHANNEL = { env = \"LX_TEST_DEFINITELY_MISSING_CONST_VAR\" }\n",
            ),
            (
                "missing/main.lx",
                "fn main() {\n    println(LX_CHANNEL)\n}\n",
            ),
            (
                "badkey/lx.toml",
                "[package]\nname = \"badkey\"\nversion = \"0.1.0\"\n\n\
                 [consts]\nLX_FOO = \"x\"\n",
            ),
            ("badkey/main.lx", "fn main() {}\n"),
        ],
    );
    let missing = dir.join("missing/main.lx");
    let out = lx(&["check", "--no-cache", missing.to_str().unwrap()]);
    let stderr = stderr_of(&out);
    assert_eq!(out.status.code(), Some(1), "stderr:\n{stderr}");
    assert!(
        stderr.contains("LX0292")
            && stderr.contains("LX_CHANNEL")
            && stderr.contains("LX_TEST_DEFINITELY_MISSING_CONST_VAR"),
        "stderr:\n{stderr}"
    );

    let badkey = dir.join("badkey/main.lx");
    let out = lx(&["check", "--no-cache", badkey.to_str().unwrap()]);
    let stderr = stderr_of(&out);
    assert_eq!(out.status.code(), Some(2), "stderr:\n{stderr}");
    assert!(stderr.contains("LX0278"), "stderr:\n{stderr}");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn test_command_accepts_define() {
    let dir = fixture(
        "testcmd",
        &[
            (
                "app/lx.toml",
                "[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[consts]\nMODE = \"manifest\"\n",
            ),
            (
                "app/lib.lx",
                "fn mode(): str { return LX_MODE }\n\n#[test]\nfn mode_matches() {\n    assert(mode() == \"ci\")\n}\n",
            ),
        ],
    );
    let lib = dir.join("app/lib.lx");
    let out = lx(&["test", "-D", "MODE=ci", lib.to_str().unwrap()]);
    let stdout = stdout_of(&out);
    let stderr = stderr_of(&out);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    let _ = std::fs::remove_dir_all(&dir);
}
