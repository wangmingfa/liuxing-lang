//! 手写左结合二元表达式链（如 80 项 `x + x + ...`）不能在 lowering /
//! codegen 递归遍历时把 1MB CLI 工作线程栈打爆，也不能让生成的 C 括号嵌套
//! 超过 cc 上限；同时校验长链仍按从左到右求值。

use std::path::PathBuf;
use std::process::Command;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
}

fn run_cold(file: &std::path::Path) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(file)
        .env("LX_NO_FRONTEND_CACHE", "1")
        .env("LX_NO_CODEGEN_CACHE", "1")
        .env("LX_NO_BUILD_CACHE", "1")
        .output()
        .expect("启动 lx 失败")
}

#[test]
fn many_binary_chain_fixture_runs() {
    let entry = repo_root().join("tests/core/many_binary_chain.lx");
    let out = run_cold(&entry);
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "80 项二元链运行失败\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    assert_eq!(stdout, "80\ntrue\n", "stderr:\n{stderr}");
}

#[test]
fn long_binary_chain_300_terms_keeps_left_to_right_order() {
    let dir = std::env::temp_dir().join(format!("lx-bin-chain-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let terms: String = (1..=300)
        .map(|i| format!("step({i})"))
        .collect::<Vec<_>>()
        .join(" + ");
    let src = format!(
        "fn step(n: i32): i32 {{\n    print(n)\n    return 1\n}}\nfn main() {{\n    let y = {terms}\n    println(\"\")\n    println(y)\n}}\n"
    );
    let file = dir.join("main.lx");
    std::fs::write(&file, src).unwrap();

    let out = run_cold(&file);
    let _ = std::fs::remove_dir_all(&dir);

    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "300 项二元链运行失败\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    let order: String = (1..=300).map(|i| i.to_string()).collect();
    assert_eq!(stdout, format!("{order}\n300\n"), "stderr:\n{stderr}");
}

#[test]
fn very_long_binary_chain_2000_terms_survives_sema() {
    let dir = std::env::temp_dir().join(format!("lx-sema-bin-chain-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let sum: String = (0..2000).map(|_| "x").collect::<Vec<_>>().join(" + ");
    let ors: String = (0..2000).map(|_| "a").collect::<Vec<_>>().join(" || ");
    let src = format!(
        "fn main() {{\n    let x = 1\n    let y = {sum}\n    println(y)\n    let a = true\n    let b = {ors}\n    println(b)\n}}\n"
    );
    let file = dir.join("main.lx");
    std::fs::write(&file, src).unwrap();

    let out = run_cold(&file);
    let _ = std::fs::remove_dir_all(&dir);

    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "2000 项二元链运行失败（sema 递归栈溢出回归）\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    assert_eq!(stdout, "2000\ntrue\n", "stderr:\n{stderr}");
}
