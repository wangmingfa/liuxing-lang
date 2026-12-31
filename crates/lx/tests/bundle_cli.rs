//! `lx build` 的 `[bundle]` 集成测试：清单诊断、跨目标/缺工具预检、`--no-bundle`
//! 旁路，以及用假打包工具验证 macOS `.dmg` 编排与运行期资源根自动探测。
//! 真实 hdiutil/codesign/makensis/appimagetool 的产出由本地手工验证与 CI 按需执行，
//! 这里不依赖宿主机预装外部打包工具。

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("lx-bundle-cli-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn run_lx(cwd: &Path, args: &[&str], envs: &[(&str, &str)]) -> Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_lx"));
    cmd.current_dir(cwd).args(args);
    cmd.env("LX_CACHE_ROOT", cwd.join("cache"));
    cmd.env("LX_NO_BUILD_CACHE", "1");
    cmd.env("LX_NO_CODEGEN_CACHE", "1");
    cmd.env("LX_NO_FRONTEND_CACHE", "1");
    cmd.env("LX_OPT_LEVEL", "0");
    for (k, v) in envs {
        cmd.env(k, v);
    }
    cmd.output().expect("启动 lx 失败")
}

fn write_pkg(root: &Path, toml: &str, main: &str) {
    fs::create_dir_all(root).unwrap();
    fs::write(root.join("lx.toml"), toml).unwrap();
    fs::write(root.join("main.lx"), main).unwrap();
}

fn stdout(out: &Output) -> String {
    String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n")
}

fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).replace("\r\n", "\n")
}

#[test]
fn bundle_config_requires_version_and_rejects_unknown_field() {
    let dir = temp_dir("config");
    let pkg = dir.join("pkg");
    write_pkg(
        &pkg,
        "[package]\nname = \"bad\"\n[[bin]]\nname = \"bad\"\npath = \"main.lx\"\n[bundle]\nname = \"Bad\"\n",
        "fn main() {}\n",
    );
    let out = run_lx(&dir, &["build", pkg.to_str().unwrap()], &[]);
    assert!(!out.status.success());
    let err = stderr(&out);
    assert!(err.contains("LX0410"), "stderr:\n{err}");
    assert!(err.contains("version"), "stderr:\n{err}");

    write_pkg(
        &pkg,
        "[package]\nname = \"bad\"\nversion = \"0.1.0\"\n[[bin]]\nname = \"bad\"\npath = \"main.lx\"\n[bundle]\nbogus = \"x\"\n",
        "fn main() {}\n",
    );
    let out = run_lx(&dir, &["build", pkg.to_str().unwrap()], &[]);
    assert!(!out.status.success());
    assert!(stderr(&out).contains("LX0410"), "stderr:\n{}", stderr(&out));
    assert!(
        stderr(&out).contains("未知字段"),
        "stderr:\n{}",
        stderr(&out)
    );
}

#[test]
fn cross_target_bundle_is_rejected_with_lx0411() {
    let dir = temp_dir("cross");
    let pkg = dir.join("pkg");
    write_pkg(
        &pkg,
        "[package]\nname = \"cross\"\nversion = \"0.1.0\"\n[[bin]]\nname = \"cross\"\npath = \"main.lx\"\n[bundle]\nname = \"Cross\"\n",
        "fn main() {}\n",
    );
    let other = if cfg!(target_os = "macos") {
        "linux-x86_64"
    } else if cfg!(target_os = "windows") {
        "linux-x86_64"
    } else {
        "macos-aarch64"
    };
    let out = run_lx(
        &dir,
        &["build", pkg.to_str().unwrap(), "--target", other],
        &[],
    );
    assert_eq!(out.status.code(), Some(2), "stderr:\n{}", stderr(&out));
    let err = stderr(&out);
    assert!(err.contains("LX0411"), "stderr:\n{err}");
    assert!(err.contains("宿主本机"), "stderr:\n{err}");
}

#[test]
fn no_bundle_skips_preflight_and_packaging() {
    let dir = temp_dir("nobundle");
    let pkg = dir.join("pkg");
    write_pkg(
        &pkg,
        "[package]\nname = \"plain\"\nversion = \"0.1.0\"\n[[bin]]\nname = \"plain\"\npath = \"main.lx\"\n[bundle]\nname = \"Plain\"\n",
        "fn main() { println(\"plain-ok\") }\n",
    );
    let out = run_lx(
        &dir,
        &["build", pkg.to_str().unwrap(), "--no-bundle"],
        &[
            ("LX_HDIUTIL", "/definitely/missing/hdiutil"),
            ("LX_CODESIGN", "/definitely/missing/codesign"),
            ("LX_SIPS", "/definitely/missing/sips"),
            ("LX_ICONUTIL", "/definitely/missing/iconutil"),
            ("LX_MAKENSIS", "/definitely/missing/makensis"),
            ("LX_APPIMAGETOOL", "/definitely/missing/appimagetool"),
        ],
    );
    assert!(out.status.success(), "stderr:\n{}", stderr(&out));
    let so = stdout(&out);
    assert!(so.contains("已生成可执行"), "stdout:\n{so}");
    assert!(!so.contains("已打包"), "stdout:\n{so}");
    // [bundle] 包未给 -o：默认可执行文件进入 out_dir（dist），包根不落产物
    assert!(pkg.join("dist/plain").is_file() || pkg.join("dist/plain.exe").is_file());
    assert!(!pkg.join("plain").exists() && !pkg.join("plain.exe").exists());
}

#[test]
fn no_bundle_skips_post_build_hook() {
    let dir = temp_dir("nobundle-hook");
    let pkg = dir.join("pkg");
    write_pkg(
        &pkg,
        "[package]\nname = \"plain\"\nversion = \"0.1.0\"\n[[bin]]\nname = \"plain\"\npath = \"main.lx\"\n[bundle]\nname = \"Plain\"\n[hooks]\npost_build = [\"definitely-not-a-real-post-build-command\"]\n",
        "fn main() {}\n",
    );
    let out = run_lx(
        &dir,
        &["build", pkg.to_str().unwrap(), "--no-bundle"],
        &[
            ("LX_HDIUTIL", "/definitely/missing/hdiutil"),
            ("LX_CODESIGN", "/definitely/missing/codesign"),
            ("LX_SIPS", "/definitely/missing/sips"),
            ("LX_ICONUTIL", "/definitely/missing/iconutil"),
            ("LX_MAKENSIS", "/definitely/missing/makensis"),
            ("LX_APPIMAGETOOL", "/definitely/missing/appimagetool"),
        ],
    );
    assert!(out.status.success(), "stderr:\n{}", stderr(&out));
    let so = stdout(&out);
    assert!(!so.contains("post_build"), "stdout:\n{so}");
    assert!(!so.contains("已打包"), "stdout:\n{so}");
}

#[test]
fn explicit_out_overrides_bundle_dist_default() {
    let dir = temp_dir("explicit-out");
    let pkg = dir.join("pkg");
    write_pkg(
        &pkg,
        "[package]\nname = \"custom\"\nversion = \"0.1.0\"\n[[bin]]\nname = \"custom\"\npath = \"main.lx\"\n[bundle]\nname = \"Custom\"\n",
        "fn main() {}\n",
    );
    let custom = dir.join("custom-bin");
    let out = run_lx(
        &dir,
        &[
            "build",
            pkg.to_str().unwrap(),
            "--no-bundle",
            "-o",
            custom.to_str().unwrap(),
        ],
        &[],
    );
    assert!(out.status.success(), "stderr:\n{}", stderr(&out));
    assert!(custom.is_file());
    assert!(!pkg.join("dist").exists());
}

#[test]
fn missing_bundle_tool_reports_lx0413() {
    let dir = temp_dir("missing-tool");
    let pkg = dir.join("pkg");
    write_pkg(
        &pkg,
        "[package]\nname = \"needtool\"\nversion = \"0.1.0\"\n[[bin]]\nname = \"needtool\"\npath = \"main.lx\"\n[bundle]\nname = \"NeedTool\"\n",
        "fn main() {}\n",
    );
    let env_key = if cfg!(target_os = "macos") {
        "LX_HDIUTIL"
    } else if cfg!(target_os = "windows") {
        "LX_MAKENSIS"
    } else {
        "LX_APPIMAGETOOL"
    };
    let out = run_lx(
        &dir,
        &["build", pkg.to_str().unwrap()],
        &[(env_key, "/definitely/missing/tool")],
    );
    assert_eq!(out.status.code(), Some(2), "stderr:\n{}", stderr(&out));
    let err = stderr(&out);
    assert!(err.contains("LX0413"), "stderr:\n{err}");
}

#[test]
fn post_build_does_not_run_for_emit_c_or_run() {
    let dir = temp_dir("hook-skip-modes");
    let pkg = dir.join("pkg");
    write_pkg(
        &pkg,
        "[package]\nname = \"modes\"\nversion = \"0.1.0\"\n[[bin]]\nname = \"modes\"\npath = \"main.lx\"\n[hooks]\npost_build = [\"definitely-not-a-real-post-build-command\"]\n",
        "fn main() { println(\"run-ok\") }\n",
    );

    let out = run_lx(&dir, &["build", pkg.to_str().unwrap(), "--emit-c"], &[]);
    assert!(out.status.success(), "stderr:\n{}", stderr(&out));
    assert!(
        !stdout(&out).contains("post_build") && !stderr(&out).contains("LX0415"),
        "stdout:\n{}\nstderr:\n{}",
        stdout(&out),
        stderr(&out)
    );

    let out = run_lx(&dir, &["run", pkg.to_str().unwrap()], &[]);
    assert!(out.status.success(), "stderr:\n{}", stderr(&out));
    assert!(stdout(&out).contains("run-ok"), "stdout:\n{}", stdout(&out));
    assert!(
        !stdout(&out).contains("post_build") && !stderr(&out).contains("LX0415"),
        "stdout:\n{}\nstderr:\n{}",
        stdout(&out),
        stderr(&out)
    );
}

#[cfg(unix)]
#[test]
fn post_build_dispatches_host_os_passes_env_and_can_be_disabled_or_fails() {
    use std::os::unix::fs::PermissionsExt;

    let dir = temp_dir("post-hook");
    let pkg = dir.join("pkg");
    fs::create_dir_all(&pkg).unwrap();
    let host = if cfg!(target_os = "macos") {
        "macos"
    } else {
        "linux"
    };
    let host_cmd = format!("{host} = [\"sh\", \"./hook.sh\", \"{host}\"]");
    let toml = format!(
        "[package]\nname = \"hooktest\"\nversion = \"0.1.0\"\n\
         [[bin]]\nname = \"hooktest\"\npath = \"main.lx\"\n\
         [hooks.post_build]\n\
         default = [\"definitely-not-a-real-default-hook\"]\n\
         windows = [\"definitely-not-a-real-windows-hook\"]\n\
         {host_cmd}\n"
    );
    write_pkg(&pkg, &toml, "fn main() {}\n");
    let hook = pkg.join("hook.sh");
    fs::write(
        &hook,
        "#!/bin/sh\n\
         if [ \"${LX_TEST_HOOK_FAIL:-0}\" = \"1\" ]; then exit 7; fi\n\
         {\n\
           printf '%s\\n' \"$1\"\n\
           printf '%s\\n' \"$LX_PACKAGE_ROOT\"\n\
           printf '%s\\n' \"$LX_BUILD_BIN\"\n\
           printf '%s\\n' \"$LX_BUILD_OUT_DIR\"\n\
           printf '%s\\n' \"${LX_BUNDLE_ARTIFACT:-unset}\"\n\
           printf '%s\\n' \"${LX_BUNDLE_KIND:-unset}\"\n\
           printf '%s\\n' \"${LX_BUNDLE_APP:-unset}\"\n\
           pwd\n\
         } > \"$LX_TEST_HOOK_LOG\"\n",
    )
    .unwrap();
    let mut perms = fs::metadata(&hook).unwrap().permissions();
    perms.set_mode(0o755);
    fs::set_permissions(&hook, perms).unwrap();
    let log = dir.join("hook.log");
    let log_s = log.to_string_lossy().into_owned();

    // 非零退出：build 失败并报 LX0415，不写日志
    let out = run_lx(
        &dir,
        &["build", pkg.to_str().unwrap()],
        &[
            ("LX_TEST_HOOK_LOG", log_s.as_str()),
            ("LX_TEST_HOOK_FAIL", "1"),
        ],
    );
    assert_eq!(out.status.code(), Some(1), "stderr:\n{}", stderr(&out));
    assert!(stderr(&out).contains("LX0415"), "stderr:\n{}", stderr(&out));
    assert!(!log.exists());

    // 正常执行：只选宿主 OS 的命令，落在包根并传入绝对产物路径
    let out = run_lx(
        &dir,
        &["build", pkg.to_str().unwrap()],
        &[("LX_TEST_HOOK_LOG", log_s.as_str())],
    );
    assert!(out.status.success(), "stderr:\n{}", stderr(&out));
    let so = stdout(&out);
    assert!(
        so.contains(&format!("执行 post_build（{host}）")),
        "stdout:\n{so}"
    );
    let logged = fs::read_to_string(&log).unwrap();
    let lines: Vec<&str> = logged.lines().collect();
    assert_eq!(lines.len(), 8, "hook log:\n{logged}");
    assert_eq!(lines[0], host);
    let pkg_abs = fs::canonicalize(&pkg).unwrap();
    assert_eq!(fs::canonicalize(lines[1]).unwrap(), pkg_abs);
    let bin = Path::new(lines[2]);
    assert!(bin.is_absolute() && bin.is_file(), "bin={}", bin.display());
    assert_eq!(fs::canonicalize(lines[3]).unwrap(), pkg_abs);
    assert_eq!(lines[4], "unset");
    assert_eq!(lines[5], "unset");
    assert_eq!(lines[6], "unset");
    assert_eq!(fs::canonicalize(lines[7]).unwrap(), pkg_abs);

    // --no-hooks：跳过钩子
    fs::remove_file(&log).unwrap();
    let out = run_lx(
        &dir,
        &["build", pkg.to_str().unwrap(), "--no-hooks"],
        &[("LX_TEST_HOOK_LOG", log_s.as_str())],
    );
    assert!(out.status.success(), "stderr:\n{}", stderr(&out));
    assert!(!log.exists(), "--no-hooks 不应执行命令");
    assert!(
        !stdout(&out).contains("post_build"),
        "stdout:\n{}",
        stdout(&out)
    );
}

#[cfg(target_os = "macos")]
#[test]
fn macos_bundle_builds_dmg_and_runtime_detects_resources_root() {
    use std::os::unix::fs::PermissionsExt;

    let dir = temp_dir("macos-full");
    let pkg = dir.join("pkg");
    let assets = pkg.join("assets");
    fs::create_dir_all(&assets).unwrap();
    fs::write(assets.join("data.txt"), b"asset-ok").unwrap();
    // 最小 PNG 头（仅用于触发 sips/iconutil 假工具的 png→icns 编排）
    let mut png = Vec::new();
    png.extend_from_slice(b"\x89PNG\r\n\x1a\n");
    png.extend_from_slice(&13u32.to_be_bytes());
    png.extend_from_slice(b"IHDR");
    png.extend_from_slice(&64u32.to_be_bytes());
    png.extend_from_slice(&64u32.to_be_bytes());
    png.extend_from_slice(&[0u8; 5]);
    fs::write(assets.join("icon.png"), &png).unwrap();

    write_pkg(
        &pkg,
        r#"[package]
name = "hello"
version = "0.1.0"

[[bin]]
name = "hello"
path = "main.lx"

[bundle]
name = "Hello App"
identifier = "dev.lx.hello"
icon = "assets/icon.png"
resources = ["assets"]
description = "Hello <Bundle> & Test"
publisher = "Liuxing"

[bundle.macos]
sign = "ad-hoc"
minimum_system_version = "11.0"

[bundle.windows]
desktop_shortcut = true

[bundle.linux]
categories = ["Development", "IDE"]

[hooks.post_build]
macos = ["./hook.sh"]
"#,
        r#"fn main() {
    match env("LX_PACKAGE_ROOT") {
        Some(root) => println("root=" + root),
        None => println("root=none"),
    }
}
"#,
    );
    let hook = pkg.join("hook.sh");
    fs::write(
        &hook,
        "#!/bin/sh\n\
         {\n\
           printf '%s\\n' \"$LX_BUNDLE_ARTIFACT\"\n\
           printf '%s\\n' \"$LX_BUNDLE_APP\"\n\
           printf '%s\\n' \"$LX_BUNDLE_KIND\"\n\
           printf '%s\\n' \"$LX_PACKAGE_ROOT\"\n\
           printf '%s\\n' \"$LX_BUILD_BIN\"\n\
           printf '%s\\n' \"$LX_BUILD_OUT_DIR\"\n\
           pwd\n\
         } > \"$LX_TEST_HOOK_LOG\"\n",
    )
    .unwrap();
    {
        use std::os::unix::fs::PermissionsExt;
        let mut perms = fs::metadata(&hook).unwrap().permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&hook, perms).unwrap();
    }

    let tools = dir.join("tools");
    fs::create_dir_all(&tools).unwrap();
    let fake_hdiutil = tools.join("hdiutil.sh");
    fs::write(
        &fake_hdiutil,
        "#!/bin/sh\nlast=\"\"\nfor a in \"$@\"; do last=\"$a\"; done\nprintf fake-dmg > \"$last\"\n",
    )
    .unwrap();
    let fake_codesign = tools.join("codesign.sh");
    fs::write(
        &fake_codesign,
        "#!/bin/sh\nprintf '%s\\n' \"$*\" >> \"$LX_TEST_LOG\"\n",
    )
    .unwrap();
    let fake_sips = tools.join("sips.sh");
    fs::write(
        &fake_sips,
        "#!/bin/sh\nprev=\"\"\nfor a in \"$@\"; do if [ \"$prev\" = \"--out\" ]; then printf png > \"$a\"; fi; prev=\"$a\"; done\n",
    )
    .unwrap();
    let fake_iconutil = tools.join("iconutil.sh");
    fs::write(
        &fake_iconutil,
        "#!/bin/sh\nprev=\"\"\nfor a in \"$@\"; do if [ \"$prev\" = \"-o\" ]; then printf icns > \"$a\"; fi; prev=\"$a\"; done\n",
    )
    .unwrap();
    for p in [&fake_hdiutil, &fake_codesign, &fake_sips, &fake_iconutil] {
        let mut perms = fs::metadata(p).unwrap().permissions();
        perms.set_mode(0o755);
        fs::set_permissions(p, perms).unwrap();
    }
    let log = dir.join("codesign.log");
    let log_s = log.to_string_lossy().into_owned();
    let hook_log = dir.join("hook.log");
    let hook_log_s = hook_log.to_string_lossy().into_owned();
    let envs = [
        ("LX_HDIUTIL", fake_hdiutil.to_str().unwrap()),
        ("LX_CODESIGN", fake_codesign.to_str().unwrap()),
        ("LX_SIPS", fake_sips.to_str().unwrap()),
        ("LX_ICONUTIL", fake_iconutil.to_str().unwrap()),
        ("LX_TEST_LOG", log_s.as_str()),
        ("LX_TEST_HOOK_LOG", hook_log_s.as_str()),
    ];
    let out = run_lx(&dir, &["build", pkg.to_str().unwrap()], &envs);
    assert!(out.status.success(), "stderr:\n{}", stderr(&out));
    let so = stdout(&out);
    let arch = std::env::consts::ARCH;
    let dmg = pkg
        .join("dist")
        .join(format!("Hello_App-0.1.0-macos-{arch}.dmg"));
    assert!(dmg.is_file(), "stdout:\n{so}\nstderr:\n{}", stderr(&out));
    assert!(so.contains("已打包"), "stdout:\n{so}");
    let staging = pkg.join("dist/.lx-bundle/macos");
    assert!(
        pkg.join("dist/hello").is_file(),
        "可执行产物应落在 dist/hello"
    );
    assert!(!pkg.join("hello").exists(), "包根不应再留下 hello");
    let app = staging.join("Hello App.app");
    assert!(app.join("Contents/MacOS/hello").is_file());
    assert!(app.join("Contents/Resources/assets/data.txt").is_file());
    assert_eq!(
        fs::read(app.join("Contents/Resources/AppIcon.icns")).unwrap(),
        b"icns"
    );
    let plist = fs::read_to_string(app.join("Contents/Info.plist")).unwrap();
    assert!(plist.contains("<string>dev.lx.hello</string>"), "{plist}");
    assert!(plist.contains("Hello &lt;Bundle&gt; &amp; Test"), "{plist}");
    let sign_log = fs::read_to_string(&log).unwrap();
    assert!(sign_log.contains("--sign -"), "{sign_log}");
    assert!(sign_log.contains("Hello App.app"), "{sign_log}");
    assert!(app.join("Contents/MacOS/hello").is_file());

    // post_build 在打包成功之后执行，拿到最终 dmg、staging .app 与构建产物路径
    let hook_out = fs::read_to_string(&hook_log).expect("post_build 应已执行");
    let lines: Vec<&str> = hook_out.lines().collect();
    assert_eq!(lines.len(), 7, "hook log:\n{hook_out}");
    let pkg_abs = fs::canonicalize(&pkg).unwrap();
    let dmg_abs = fs::canonicalize(&dmg).unwrap();
    let app_abs = fs::canonicalize(&app).unwrap();
    assert_eq!(fs::canonicalize(lines[0]).unwrap(), dmg_abs);
    assert_eq!(fs::canonicalize(lines[1]).unwrap(), app_abs);
    assert_eq!(lines[2], "dmg");
    assert_eq!(fs::canonicalize(lines[3]).unwrap(), pkg_abs);
    assert_eq!(
        fs::canonicalize(lines[4]).unwrap(),
        fs::canonicalize(pkg_abs.join("dist/hello")).unwrap()
    );
    assert_eq!(
        fs::canonicalize(lines[5]).unwrap(),
        fs::canonicalize(pkg_abs.join("dist")).unwrap()
    );
    assert_eq!(fs::canonicalize(lines[6]).unwrap(), pkg_abs);

    // 直接运行打包后的可执行文件（不设 LX_PACKAGE_ROOT），应自动探测到 Contents/Resources
    let run = Command::new(app.join("Contents/MacOS/hello"))
        .env_remove("LX_PACKAGE_ROOT")
        .output()
        .expect("运行打包后可执行文件失败");
    assert!(run.status.success(), "stderr:\n{}", stderr(&run));
    let want = format!(
        "root={}/Contents/Resources\n",
        fs::canonicalize(&app).unwrap().display()
    );
    assert_eq!(stdout(&run), want);
}
