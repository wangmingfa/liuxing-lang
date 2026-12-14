//! 包内测试：`X_test.lx`（黑盒）与 `X_wbtest.lx`（白盒）。
//!
//! 覆盖：
//! - 黑盒用 `@X::` 只访问 `pub` 项，私有项报 `LX0277`
//! - 白盒内容拼进 `mod X`，私有项可见，测试名带模块前缀
//! - 白盒里的编译诊断指回 `X_wbtest.lx` 自己的行号
//! - 缺目标模块、被 `run`/`build` 误用都给出明确错误
//! - 包目录只收 `lib.lx` / `main.lx` / 两类测试文件，不把模块文件当入口
//! - `-j 1` 与 `-j 4` 输出一致；准备阶段失败不再打印误导性的 `0 passed; 0 failed`

use std::path::PathBuf;
use std::process::{Command, Output};

fn plain_fixture(name: &str, files: &[(&str, &str)]) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("lx-pkgtest-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("建临时目录失败");
    for (file, src) in files {
        std::fs::write(dir.join(file), src).expect("写临时源文件失败");
    }
    dir
}

fn fixture(name: &str, files: &[(&str, &str)]) -> PathBuf {
    let dir = plain_fixture(name, files);
    std::fs::write(
        dir.join("lx.toml"),
        "[package]\nname = \"pkgtest\"\nversion = \"0.1.0\"\n",
    )
    .expect("写 lx.toml 失败");
    dir
}

fn lx(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_lx"))
        .args(args)
        .output()
        .expect("启动 lx 失败")
}

fn test(path: &std::path::Path, extra: &[&str]) -> Output {
    let p = path.to_string_lossy();
    let mut argv = vec!["test"];
    argv.extend_from_slice(extra);
    argv.push(&p);
    lx(&argv)
}

fn out(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).to_string()
}

fn err(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).to_string()
}

const LIB: &str = "\
pub fn api(): i32 {
    helper() * 2
}

fn helper(): i32 {
    21
}
";

#[test]
fn blackbox_only_sees_pub_items() {
    let dir = fixture(
        "blackbox",
        &[
            ("lib.lx", LIB),
            (
                "lib_test.lx",
                "#[test]\nfn t_api() {\n    assert_eq(@lib::api(), 42)\n}\n",
            ),
        ],
    );
    let o = test(&dir, &[]);
    assert!(
        o.status.success(),
        "rc={:?}, err={}",
        o.status.code(),
        err(&o)
    );
    assert!(out(&o).contains("test t_api ... ok"), "{}", out(&o));
}

#[test]
fn blackbox_private_item_is_rejected() {
    let dir = fixture(
        "blackbox-private",
        &[
            ("lib.lx", LIB),
            (
                "lib_test.lx",
                "#[test]\nfn t_priv() {\n    assert_eq(@lib::helper(), 21)\n}\n",
            ),
        ],
    );
    let o = test(&dir.join("lib_test.lx"), &[]);
    assert_eq!(o.status.code(), Some(1));
    let e = err(&o);
    assert!(e.contains("LX0277"), "{e}");
    assert!(
        e.contains("lib_test.lx:3:15"),
        "诊断应指向测试文件自己的行：{e}"
    );
    assert!(!out(&o).contains("0 passed; 0 failed"), "汇总行不该出现");
}

#[test]
fn whitebox_can_call_private_items() {
    let dir = fixture(
        "whitebox",
        &[
            ("lib.lx", LIB),
            (
                "lib_wbtest.lx",
                "#[test]\nfn t_helper() {\n    assert_eq(helper(), 21)\n}\n",
            ),
        ],
    );
    let o = test(&dir.join("lib_wbtest.lx"), &[]);
    assert!(
        o.status.success(),
        "rc={:?}, err={}",
        o.status.code(),
        err(&o)
    );
    assert!(out(&o).contains("test lib::t_helper ... ok"), "{}", out(&o));
}

#[test]
fn whitebox_diagnostic_points_to_its_own_file() {
    let dir = fixture(
        "whitebox-diag",
        &[
            ("lib.lx", LIB),
            (
                "lib_wbtest.lx",
                "\
#[test]
fn t_ok() {
    assert_eq(helper(), 21)
}

#[test]
fn t_broken() {
    let x: i32 = \"不是整数\"
}
",
            ),
        ],
    );
    let o = test(&dir.join("lib_wbtest.lx"), &[]);
    let e = err(&o);
    assert!(e.contains("LX0211"), "{e}");
    assert!(e.contains("lib_wbtest.lx:8:18"), "行号应指回白盒文件：{e}");
}

#[test]
fn whitebox_needs_its_module_file() {
    let dir = fixture(
        "orphan",
        &[(
            "orphan_wbtest.lx",
            "#[test]\nfn t_x() {\n    assert(true)\n}\n",
        )],
    );
    let o = test(&dir.join("orphan_wbtest.lx"), &[]);
    assert_eq!(o.status.code(), Some(2));
    assert!(err(&o).contains("缺少同目录的 `orphan.lx`"), "{}", err(&o));
}

#[test]
fn test_files_are_not_runnable_entries() {
    let dir = fixture(
        "not-entry",
        &[
            ("lib.lx", LIB),
            (
                "lib_wbtest.lx",
                "#[test]\nfn t_helper() {\n    assert_eq(helper(), 21)\n}\n",
            ),
        ],
    );
    let p = dir.join("lib_wbtest.lx").to_string_lossy().to_string();
    let run = lx(&["run", &p]);
    assert_eq!(run.status.code(), Some(2));
    assert!(err(&run).contains("只能由 `lx test` 运行"), "{}", err(&run));
    let build = lx(&["build", &p]);
    assert_eq!(build.status.code(), Some(2));
    assert!(
        err(&build).contains("只能由 `lx test` 运行"),
        "{}",
        err(&build)
    );
}

#[test]
fn package_dir_skips_plain_module_files() {
    let dir = fixture(
        "pkgdir",
        &[
            ("lib.lx", LIB),
            // `util.lx` 只是模块：旧行为会把它当入口连测试一起跑，新行为不收
            ("util.lx", "#[test]\nfn t_util() {\n    assert(true)\n}\n"),
            (
                "lib_test.lx",
                "#[test]\nfn t_api() {\n    assert_eq(@lib::api(), 42)\n}\n",
            ),
            (
                "lib_wbtest.lx",
                "#[test]\nfn t_helper() {\n    assert_eq(helper(), 21)\n}\n",
            ),
        ],
    );
    let o = test(&dir, &[]);
    assert!(
        o.status.success(),
        "rc={:?}, err={}",
        o.status.code(),
        err(&o)
    );
    let s = out(&o);
    assert!(s.contains("test t_api ... ok"), "{s}");
    assert!(s.contains("test lib::t_helper ... ok"), "{s}");
    assert!(!s.contains("t_util"), "模块文件不该被当入口：{s}");
}

#[test]
fn parallel_output_matches_serial() {
    let dir = fixture(
        "parallel",
        &[
            ("lib.lx", LIB),
            (
                "lib_test.lx",
                "#[test]\nfn t_api() {\n    assert_eq(@lib::api(), 42)\n}\n",
            ),
            (
                "lib_wbtest.lx",
                "#[test]\nfn t_helper() {\n    assert_eq(helper(), 21)\n}\n",
            ),
        ],
    );
    let one = test(&dir, &["-j", "1"]);
    let four = test(&dir, &["-j", "4"]);
    assert_eq!(one.status.code(), four.status.code());
    assert_eq!(out(&one), out(&four));
    assert_eq!(err(&one), err(&four));
    assert!(
        out(&four).contains("test result: ok. 2 passed; 0 failed"),
        "{}",
        out(&four)
    );
}

#[test]
fn prepare_failure_prints_no_misleading_summary() {
    // 普通目录（无 lx.toml）：所有 *.lx 都是入口，准备失败要能看见
    let dir = plain_fixture(
        "bad",
        &[("broken.lx", "fn broken() {\n    let x: i32 = \"s\"\n}\n")],
    );
    let o = test(&dir, &[]);
    assert_eq!(o.status.code(), Some(1));
    assert!(err(&o).contains("LX0211"), "{}", err(&o));
    assert!(!out(&o).contains("0 passed; 0 failed"), "{}", out(&o));
}
