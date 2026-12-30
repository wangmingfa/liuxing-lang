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

fn host_target() -> String {
    format!(
        "{}-{}",
        std::env::consts::OS.to_ascii_lowercase(),
        std::env::consts::ARCH.to_ascii_lowercase()
    )
}

/// 与宿主不同的目标（OS、arch 均翻转），避免在 ubuntu x86_64 上写死
/// linux-x86_64 当交叉目标、在 macOS arm64 上写死 macos-aarch64 当交叉目标。
fn cross_target() -> String {
    let os = if std::env::consts::OS.eq_ignore_ascii_case("linux") {
        "macos"
    } else {
        "linux"
    };
    let arch = if std::env::consts::ARCH == "x86_64" {
        "aarch64"
    } else {
        "x86_64"
    };
    format!("{os}-{arch}")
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
    let host = host_target();
    // run 之前 --target 是「未知选项」直接报错；现在应构建并运行成功。
    let out = lx()
        .arg("run")
        .arg("--target")
        .arg(&host)
        .arg(&src)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "lx run --target 应可用\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "hi");
}

#[test]
fn run_accepts_sysroot_and_cc_flags() {
    // run 的选项解析应接受 --sysroot/--cc；用不存在的编译器让构建在调用 cc 时
    // 失败即可（不能拿空目录当宿主 sysroot：GCC 15 下会因找不到系统头而失败，
    // 且不同平台的宿主 sysroot 语义不同）。
    let src = fixture("run-sysroot-flags");
    let out = lx()
        .arg("run")
        .arg("--target")
        .arg(host_target())
        .arg("--sysroot")
        .arg(std::env::temp_dir().join("lx-build-target-sysroot"))
        .arg("--cc")
        .arg("lx-no-such-cross-cc")
        .arg(&src)
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "假编译器不应构建成功");
    assert!(
        !stderr.contains("未知选项"),
        "run 不应把 --sysroot/--cc 当未知选项\nstderr: {stderr}"
    );
    assert!(
        stderr.contains("lx-no-such-cross-cc") || stderr.contains("无法执行"),
        "应接受选项并尝试调用指定编译器\nstderr: {stderr}"
    );
}

#[test]
fn cross_target_with_default_cc_prints_toolchain_hint() {
    let src = fixture("cross-hint");
    let target = cross_target();
    let out = lx()
        .env_remove("CC")
        .arg("build")
        .arg("--target")
        .arg(&target)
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
        stderr.contains("提示") && stderr.contains(&target) && stderr.contains("--sysroot"),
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
        .arg(cross_target())
        .arg("--cc")
        .arg("aarch64-linux-gnu-gcc")
        .arg("--emit-c")
        .arg(&src)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        !stderr.contains("提示"),
        "显式 --cc 后不应再打提示\nstderr: {stderr}"
    );
}

/// `[build] opt_level` 真正进入 `lx build` 的 cc 参数；`LX_OPT_LEVEL` 优先；
/// `lx run` 属于开发构建，忽略 `[build] opt_level` 仍用 `-O1`。
#[cfg(unix)]
#[test]
fn build_opt_level_from_manifest_and_env_override() {
    use std::os::unix::fs::PermissionsExt;

    let dir = std::env::temp_dir().join(format!("lx-build-opt-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("lx.toml"),
        "[package]\nname = \"optpkg\"\nversion = \"0.1.0\"\nkind = \"bin\"\n\
         [[bin]]\nname = \"optpkg\"\npath = \"main.lx\"\n\
         [build]\nopt_level = \"2\"\n",
    )
    .unwrap();
    std::fs::write(dir.join("main.lx"), "fn main() {\n    println(\"ok\")\n}\n").unwrap();
    let wrapper = dir.join("cc-proxy.sh");
    std::fs::write(
        &wrapper,
        "#!/bin/sh\nprintf '%s\\n' \"$@\" >> \"$LX_CC_LOG\"\nexec cc \"$@\"\n",
    )
    .unwrap();
    let mut perm = std::fs::metadata(&wrapper).unwrap().permissions();
    perm.set_mode(0o755);
    std::fs::set_permissions(&wrapper, perm).unwrap();

    let cc_log = dir.join("cc.log");
    let cache_root = dir.join("cache");
    let run_cmd = |sub: &str, env_opt: Option<&str>, tag: &str| -> String {
        let _ = std::fs::remove_file(&cc_log);
        let cache_case = cache_root.join(tag);
        let mut c = lx();
        c.arg(sub)
            .arg("--cc")
            .arg(&wrapper)
            .arg(&dir)
            .env("LX_CC_LOG", &cc_log)
            .env("LX_CACHE_ROOT", &cache_case)
            .env("LX_NO_BUILD_CACHE", "1")
            .env("LX_NO_CODEGEN_CACHE", "1")
            .env("LX_NO_FRONTEND_CACHE", "1")
            .env_remove("LX_OPT_LEVEL");
        if let Some(v) = env_opt {
            c.env("LX_OPT_LEVEL", v);
        }
        let out = c.output().unwrap();
        assert!(
            out.status.success(),
            "lx {sub} 失败\nstdout: {}\nstderr: {}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        std::fs::read_to_string(&cc_log).unwrap_or_default()
    };

    let log = run_cmd("build", None, "manifest");
    assert!(
        log.contains("-O2"),
        "lx build 应使用 [build] opt_level=2\n{log}"
    );
    assert!(!log.contains("-O1"), "lx build 不应混入默认 -O1\n{log}");

    let log = run_cmd("build", Some("3"), "env");
    assert!(
        log.contains("-O3"),
        "LX_OPT_LEVEL=3 应覆盖 [build] opt_level\n{log}"
    );
    assert!(!log.contains("-O2"), "环境变量覆盖后不应使用 -O2\n{log}");

    let log = run_cmd("run", None, "run");
    assert!(
        log.contains("-O1"),
        "lx run 应忽略 [build] opt_level，仍用 -O1\n{log}"
    );
    assert!(
        !log.contains("-O2"),
        "lx run 不应使用 [build] 的 -O2\n{log}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}
