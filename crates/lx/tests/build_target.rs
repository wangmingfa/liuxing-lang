// 阶段 0 target CLI / 交叉编译回归（FFI 设计 v1.2 §6.5/§9）：
// `lx target` 汇报生效目标与构建参数；`--target`/`--sysroot`/`--cc` 在 build 与 run
// 两侧都被接受；交叉目标 + 默认 cc 时打交叉工具链提示（不做自动探测，只留入口）。

use std::process::Command;

fn lx() -> Command {
    Command::new(env!("CARGO_BIN_EXE_lx"))
}

/// 写一个最小可编译/可运行的 .lx 到临时目录，返回路径。
fn fixture(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("lx-build-target-{}", tag));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let src = dir.join("main.lx");
    std::fs::write(&src, "fn main() {\n    println(\"hi\")\n}\n").unwrap();
    src
}

#[test]
fn target_cmd_reports_host_target() {
    let out = lx().arg("target").output().unwrap();
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    for key in ["os:", "arch:", "triple:", "cc:", "sysroot:"] {
        assert!(stdout.contains(key), "缺字段 {key}\n{stdout}");
    }
    let expect = format!(
        "triple: {}-{}",
        std::env::consts::OS.to_ascii_lowercase(),
        std::env::consts::ARCH.to_ascii_lowercase()
    );
    assert!(
        stdout.contains(&expect),
        "triple 应为宿主 {expect}\n{stdout}"
    );
}

#[test]
fn target_cmd_honors_target_override() {
    let out = lx()
        .arg("target")
        .arg("--target")
        .arg("linux-x86_64")
        .output()
        .unwrap();
    assert!(out.status.success());
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("triple: linux-x86_64"), "{stdout}");
    assert!(stdout.contains("os: linux"), "{stdout}");
}

#[test]
fn build_accepts_sysroot_and_cc_flags() {
    let src = fixture("emit-c-flags");
    let out = lx()
        .arg("build")
        .arg("--emit-c")
        .arg("--sysroot")
        .arg("/tmp/lx-sysroot-probe")
        .arg("--cc")
        .arg("clang")
        .arg(&src)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "build --emit-c 应接受 --sysroot/--cc\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn run_accepts_target_flags_end_to_end() {
    let src = fixture("run-flags");
    let sysroot = std::env::temp_dir().join("lx-build-target-sysroot");
    let _ = std::fs::create_dir_all(&sysroot);
    let host = format!(
        "{}-{}",
        std::env::consts::OS.to_ascii_lowercase(),
        std::env::consts::ARCH.to_ascii_lowercase()
    );
    // run 之前 --target 是「未知选项」直接报错；现在应构建并运行成功。
    let out = lx()
        .arg("run")
        .arg("--target")
        .arg(&host)
        .arg("--sysroot")
        .arg(&sysroot)
        .arg(&src)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "lx run --target/--sysroot 应可用\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "hi");
}

#[test]
fn cross_target_with_default_cc_prints_toolchain_hint() {
    let src = fixture("cross-hint");
    let out = lx()
        .env_remove("CC")
        .arg("build")
        .arg("--target")
        .arg("linux-x86_64")
        .arg(&src)
        .arg("-o")
        .arg(
            std::env::temp_dir()
                .join("lx-build-target-cross-out")
                .to_str()
                .unwrap(),
        )
        .output()
        .unwrap();
    // 提示必须在 stderr（构建本身可能因宿主 cc 链不了 -ldl 而失败，这不影响提示）。
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("提示") && stderr.contains("linux-x86_64") && stderr.contains("--sysroot"),
        "交叉目标 + 默认 cc 应打工具链提示\nstderr: {stderr}"
    );
}

#[test]
fn cross_target_with_explicit_cc_suppresses_hint() {
    let src = fixture("cross-hint-cc");
    let out = lx()
        .env_remove("CC")
        .arg("build")
        .arg("--target")
        .arg("linux-x86_64")
        .arg("--cc")
        .arg("aarch64-linux-gnu-gcc")
        .arg("--emit-c")
        .arg(&src)
        .output()
        .unwrap();
    assert!(out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        !stderr.contains("提示"),
        "显式 --cc 后不应再打提示\nstderr: {stderr}"
    );
}
