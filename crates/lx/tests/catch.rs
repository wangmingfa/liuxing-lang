//! `expr catch (…) { … }` panic 边界（错误路径设计稿 §4）端到端回归。
//!
//! 覆盖：
//! - 运行 `tests/core/catch.lx`：正常路径取值、panic 路径接住并绑 `e`、
//!   绑定省略、块左值、catch 块里再 panic 由外层接住
//! - 绑定与外层重名 → `LX0307`
//! - `catch` 块类型与左侧不一致 → `LX0306`
//! - `catch` 后面不是块 → `LX0305`
//! - 左侧跨 `.await` → `LX0305`
//! - `lx fmt` 把 `f()catch(e){…}` 规范成 `f() catch (e) { … }` 且幂等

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
    let path = std::env::temp_dir().join(format!("lx-catch-{}-{name}.lx", std::process::id()));
    std::fs::write(&path, src).unwrap();
    path
}

fn check_err(name: &str, src: &str, want: &str) {
    let p = write_temp(name, src);
    let out = run_lx(&["check", p.to_str().unwrap()]);
    let err = String::from_utf8_lossy(&out.stderr).replace("\r\n", "\n");
    let _ = std::fs::remove_file(&p);
    assert!(!out.status.success(), "应当报错：\n{err}");
    assert!(err.contains(want), "期望 `{want}`，实际：\n{err}");
}

#[test]
fn catch_runs_and_binds_payload() {
    let entry = repo_root().join("tests/core/catch.lx");
    let out = run_lx(&["run", entry.to_str().unwrap()]);
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr).replace("\r\n", "\n");
    assert_eq!(
        stdout, "6\n接住：负数\n-1\n-7\n4\n外层接住：二次\n9\n0\n",
        "stderr:\n{stderr}"
    );
    assert!(out.status.success(), "stderr:\n{stderr}");
}

#[test]
fn catch_binding_shadowing_is_rejected() {
    check_err(
        "shadow",
        "fn boom(): i32 {\n    panic(\"x\")\n}\n\
         fn main() {\n    let e = 1;\n    let a = boom() catch (e) { 0 };\n    println(a)\n}\n",
        "LX0307",
    );
}

#[test]
fn catch_block_type_must_match_value() {
    check_err(
        "mismatch",
        "fn boom(): i32 {\n    panic(\"x\")\n}\n\
         fn main() {\n    let a = boom() catch { \"x\" };\n    println(a)\n}\n",
        "LX0306",
    );
}

#[test]
fn catch_requires_block() {
    check_err(
        "noblock",
        "fn main() {\n    let a = 1 catch 2;\n    println(a)\n}\n",
        "LX0305",
    );
}

#[test]
fn catch_cannot_cross_await() {
    check_err(
        "await",
        "async fn add(a: i32, b: i32): i32 {\n    yield_now().await\n    a + b\n}\n\
         async fn main() {\n    let h = add(2, 3);\n    let x = h.await catch { 0 };\n    println(x)\n}\n",
        "LX0305",
    );
}

#[test]
fn fmt_normalizes_catch() {
    let p = write_temp(
        "fmt",
        "fn boom(): i32 {\n    panic(\"x\")\n}\n\
         fn main() {\n    let a=boom()catch(e){-1}\n    let b=boom()catch{-2}\n    println(a)\n    println(b)\n}\n",
    );
    let out = run_lx(&["fmt", p.to_str().unwrap()]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let got = std::fs::read_to_string(&p).unwrap();
    let _ = std::fs::remove_file(&p);
    assert!(
        got.contains("let a = boom() catch (e) { -1 }"),
        "实际：\n{got}"
    );
    assert!(got.contains("let b = boom() catch { -2 }"), "实际：\n{got}");
    // 幂等：再跑一次不再改动
    let p2 = write_temp("fmt2", &got);
    let out2 = run_lx(&["fmt", "--check", p2.to_str().unwrap()]);
    let _ = std::fs::remove_file(&p2);
    assert!(
        out2.status.success(),
        "fmt 不幂等：{}",
        String::from_utf8_lossy(&out2.stderr)
    );
}
