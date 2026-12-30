//! `lx run` 的参数透传与用法错误：`--` 之后属于程序（`args()`），之前属于 `run`。
//!
//! 覆盖：
//! - `lx run --split x.lx -- a b`：切分模式下程序照样拿到参数
//! - `lx run x.lx a b`（漏 `--`）：点出来「要传给程序的参数请写在 `--` 之后」
//! - `lx run x.md -- a`：Markdown 代码块不接受程序参数
//! - `lx test x.lx`：测试驱动下 `args()` 恒为空表（测试名不算程序参数）
//! - `args(1)`：内建不接受参数（LX0210）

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
    let path = std::env::temp_dir().join(format!("lx-args-{}-{name}.lx", std::process::id()));
    std::fs::write(&path, src).unwrap();
    path
}

#[test]
fn split_mode_forwards_program_args() {
    let path = write_temp(
        "split",
        "fn main() {\n    let a = args()\n    println(a.len())\n    println(a.join(\"-\"))\n}\n",
    );
    let out = run_lx(&["run", "--split", path.to_str().unwrap(), "--", "x", "y z"]);
    let _ = std::fs::remove_file(&path);
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert_eq!(stdout, "2\nx-y z\n", "stderr:\n{stderr}");
}

#[test]
fn unicode_program_args_preserve_utf8() {
    // Windows CRT 的 ANSI argv 会按系统代码页乱码；生成程序必须从宽字符命令行转 UTF-8。
    let path = write_temp(
        "unicode",
        "fn main() {\n    let a = args()\n    println(a.join(\"|\"))\n}\n",
    );
    for split in [false, true] {
        let mut argv = vec!["run"];
        if split {
            argv.push("--split");
        }
        argv.push(path.to_str().unwrap());
        argv.extend_from_slice(&["--", "中文", "--query", "流星 语言", "emoji😀"]);
        let out = run_lx(&argv);
        let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
        assert_eq!(
            stdout, "中文|--query|流星 语言|emoji😀\n",
            "split={split} stderr:\n{stderr}"
        );
    }
    let _ = std::fs::remove_file(&path);
}

#[test]
fn missing_dashdash_points_at_the_fix() {
    let path = write_temp("missing", "fn main() {\n    println(args().len())\n}\n");
    let out = run_lx(&["run", path.to_str().unwrap(), "a", "b"]);
    let _ = std::fs::remove_file(&path);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(2), "stderr:\n{stderr}");
    assert!(
        stderr.contains("请写在 `--` 之后"),
        "没有点出 `--`：{stderr}"
    );
}

#[test]
fn markdown_run_rejects_program_args() {
    let md = repo_root().join("docs/tutorial/01.introduce.md");
    assert!(md.exists(), "找不到教程文件：{}", md.display());
    let out = run_lx(&["run", md.to_str().unwrap(), "--", "x"]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(2), "stderr:\n{stderr}");
    assert!(
        stderr.contains("不接受程序参数"),
        "Markdown 没有拒绝程序参数：{stderr}"
    );
}

#[test]
fn test_driver_hides_its_own_argv() {
    let path = repo_root().join("tests/core/args_core.lx");
    assert!(path.exists(), "找不到用例：{}", path.display());
    let out = run_lx(&["test", path.to_str().unwrap()]);
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert!(
        stdout.contains("test args_empty_under_test_driver ... ok"),
        "测试没跑过：{stdout}"
    );
}

#[test]
fn args_rejects_arguments() {
    let path = write_temp("arity", "fn main() {\n    println(args(1).len())\n}\n");
    let out = run_lx(&["check", path.to_str().unwrap()]);
    let _ = std::fs::remove_file(&path);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "stderr:\n{stderr}");
    assert!(
        stderr.contains("LX0210") && stderr.contains("需要 0 个参数"),
        "没有报 arity：{stderr}"
    );
}

/// 造一个临时包目录；`toml = None` 表示故意不放清单。
fn temp_pkg_dir(name: &str, toml: Option<&str>, files: &[(&str, &str)]) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("lx-pkgdir-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    if let Some(toml) = toml {
        std::fs::write(dir.join("lx.toml"), toml).unwrap();
    }
    for (rel, src) in files {
        let p = dir.join(rel);
        if let Some(parent) = p.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(p, src).unwrap();
    }
    dir
}

fn pkg_toml(bins: &[(&str, &str)]) -> String {
    let mut s = String::from("[package]\nname = \"pkgdir_test\"\nversion = \"0.1.0\"\n");
    for (name, path) in bins {
        s.push_str(&format!(
            "\n[[bin]]\nname = \"{name}\"\npath = \"{path}\"\n"
        ));
    }
    s
}

#[test]
fn run_package_dir_resolves_bin_and_forwards_args() {
    let dir = temp_pkg_dir(
        "single",
        Some(&pkg_toml(&[("hi", "main.lx")])),
        &[(
            "main.lx",
            "fn main() {\n    println(\"hi\")\n    println(args().join(\"-\"))\n}\n",
        )],
    );
    let out = run_lx(&["run", dir.to_str().unwrap(), "--", "a", "b"]);
    let _ = std::fs::remove_dir_all(&dir);
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert_eq!(stdout, "hi\na-b\n", "stderr:\n{stderr}");
}

#[test]
fn run_package_dir_multi_bin_requires_selection() {
    let dir = temp_pkg_dir(
        "multi",
        Some(&pkg_toml(&[("tool", "tool.lx"), ("bench", "bench.lx")])),
        &[
            ("tool.lx", "fn main() { println(\"tool\") }\n"),
            ("bench.lx", "fn main() { println(\"bench\") }\n"),
        ],
    );
    let out = run_lx(&["run", dir.to_str().unwrap()]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(2), "stderr:\n{stderr}");
    assert!(stderr.contains("--bin"), "没提示 --bin：{stderr}");

    let out = run_lx(&["run", dir.to_str().unwrap(), "--bin", "bench"]);
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert_eq!(stdout, "bench\n", "stderr:\n{stderr}");

    // 选项前置同样生效（解析完参数再解析目录）
    let out = run_lx(&["run", "--bin", "tool", dir.to_str().unwrap()]);
    let _ = std::fs::remove_dir_all(&dir);
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert_eq!(stdout, "tool\n", "stderr:\n{stderr}");
}

#[test]
fn run_dir_without_manifest_explains_bin() {
    let dir = temp_pkg_dir("nomanifest", None, &[("main.lx", "fn main() {}\n")]);
    let out = run_lx(&["run", dir.to_str().unwrap()]);
    let _ = std::fs::remove_dir_all(&dir);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(2), "stderr:\n{stderr}");
    assert!(
        (stderr.contains("没有 `lx.toml`") || stderr.contains("没有 `[[bin]]`"))
            && !stderr.contains("Is a directory"),
        "诊断不对：{stderr}"
    );
}

#[test]
fn build_package_dir_uses_bin_name_for_output() {
    let dir = temp_pkg_dir(
        "build",
        Some(&pkg_toml(&[("built", "main.lx")])),
        &[("main.lx", "fn main() { println(\"built\") }\n")],
    );
    let out = run_lx(&["build", dir.to_str().unwrap()]);
    let artifact = dir.join(if cfg!(windows) { "built.exe" } else { "built" });
    let exists = artifact.exists();
    let _ = std::fs::remove_dir_all(&dir);
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert!(exists, "产物没按 [[bin]] 的 name 命名：{stdout}{stderr}");
}
