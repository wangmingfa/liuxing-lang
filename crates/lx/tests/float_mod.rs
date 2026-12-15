//! 浮点取模：C 的 `%` 只接受整数，f64 取模必须走 libm 的 `fmod`。
//!
//! 原缺陷：codegen 把 `%` 原样搬进 C 源码，`double % double` 过不了 cc
//! （`invalid operands to binary expression`）。修法是二元运算发射处按结果类型
//! 分流：f64 一侧即生成 `fmod(l, r)`，整数取模仍保留 C 的 `%`。
//!
//! 正向用例本体在 `tests/core/float_mod.lx`，走 `lx run`（用户日常路径）；
//! 生成 C 的分流断言与负向用例在本文件。

use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
}

fn run_case(name: &str) -> (Option<i32>, String, String) {
    let entry = repo_root().join("tests/core").join(name);
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&entry)
        .output()
        .expect("启动 lx 失败");
    (
        out.status.code(),
        String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n"),
        String::from_utf8_lossy(&out.stderr).replace("\r\n", "\n"),
    )
}

fn emit_c_src(tag: &str, src: &str) -> String {
    let dir = std::env::temp_dir().join(format!("lx-float-mod-{tag}-{}", std::process::id()));
    fs::create_dir_all(&dir).expect("建临时目录失败");
    let entry = dir.join("probe.lx");
    fs::write(&entry, src).expect("写临时源码失败");
    let out = dir.join("probe.c");
    let st = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("build")
        .arg(&entry)
        .arg("--emit-c")
        .arg("--c")
        .arg(&out)
        .output()
        .expect("启动 lx build 失败");
    assert!(
        st.status.success(),
        "生成 C 失败：{}",
        String::from_utf8_lossy(&st.stderr)
    );
    fs::read_to_string(&out).expect("读生成 C 失败")
}

/// 逐行锁定 `fmod` 的取余结果（符号跟随被除数）
#[test]
fn float_mod_run() {
    let want = "1.5\n\
1\n\
-1.5\n\
2\n\
0\n\
1.5\n\
-1\n";
    let (code, stdout, stderr) = run_case("float_mod.lx");
    assert_eq!(stdout, want, "stderr:\n{stderr}");
    assert_eq!(code, Some(0), "stderr:\n{stderr}");
    assert!(!stderr.contains("error:"), "stderr:\n{stderr}");
    assert!(!stderr.contains("warning:"), "stderr:\n{stderr}");
}

/// 浮点取模生成 `fmod` 调用；整数取模仍是 C 的 `%`，不被 fmod 分流
#[test]
fn float_mod_emit_fmod_not_int_percent() {
    let c = emit_c_src(
        "float",
        "fn main() {\n    let x: f64 = 10.5 % 3.0\n    println(x)\n}\n",
    );
    assert!(c.contains("fmod("), "浮点取模应走 fmod：{c}");

    let c = emit_c_src("int", "fn main() {\n    let x = 7 % 3\n    println(x)\n}\n");
    assert!(!c.contains("fmod("), "整数取模不应走 fmod：{c}");
    assert!(c.contains("%"), "整数取模仍应是 C 的 `%`：{c}");
}

/// 混合整数/浮点取模仍在语义阶段拒绝（与其它算术同口径，类型转换表是更大的 P3 项）
#[test]
fn mixed_int_float_mod_rejected() {
    let dir = std::env::temp_dir().join(format!("lx-float-mod-mix-{}", std::process::id()));
    fs::create_dir_all(&dir).expect("建临时目录失败");
    let entry = dir.join("probe.lx");
    fs::write(&entry, "fn main() {\n    let x: f64 = 7.0 % 2\n}\n").expect("写临时源码失败");
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("check")
        .arg(&entry)
        .output()
        .expect("启动 lx 失败");
    let stderr = String::from_utf8_lossy(&out.stderr).replace("\r\n", "\n");
    assert!(stderr.contains("LX0211"), "stderr:\n{stderr}");
}
