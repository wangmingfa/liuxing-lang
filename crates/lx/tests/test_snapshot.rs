//! 快照测试（`#[snapshot]` + `lx test --update`）的端到端回归：
//! 直接驱动 `lx test`，比对通过/失败、快照文件生成与刷新。
//!
//! 覆盖：
//! - `--update` 生成快照文件（只写 `#[snapshot]` 测试）
//! - 快照一致 → 通过（`ok（快照）`）
//! - 快照不符 → 失败，输出「快照/实际」两段
//! - 缺快照 → 失败，提示用 `--update`
//! - `#[snapshot]` 未配 `#[test]` → LX0289

use std::path::PathBuf;
use std::process::Command;

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_lx")
}

/// 往进程专属临时目录写一个 `.lx` 源文件，返回其路径。
fn write_src(name: &str, src: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("lx-snapshot-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join(name);
    std::fs::write(&p, src).unwrap();
    p
}

fn snap_path(p: &PathBuf) -> String {
    format!("{}.snap", p.display())
}

fn run_test(args: &[&str]) -> (bool, String, String) {
    let out = Command::new(bin()).arg("test").args(args).output().unwrap();
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

#[test]
fn snapshot_update_then_match() {
    let p = write_src(
        "snap.lx",
        "\
#[test]
#[snapshot]
fn adds() {
    println(1 + 1)
    println(\"he\" + \"llo\")
}
#[test]
fn plain() {
    assert(1 + 1 == 2)
}
",
    );
    let snap = snap_path(&p);

    // 1) `--update` 生成快照（只写 `#[snapshot]` 测试）
    let (ok, out, err) = run_test(&["--update", &p.display().to_string()]);
    assert!(ok, "stdout:\n{out}\nstderr:\n{err}");
    assert!(std::path::Path::new(&snap).exists(), "快照文件应已生成");
    assert!(out.contains("已更新 1 个快照"), "{out}");

    // 2) 一致 → 全过
    let (ok, out, err) = run_test(&[&p.display().to_string()]);
    assert!(ok, "stdout:\n{out}\nstderr:\n{err}");
    assert!(out.contains("test adds ... ok（快照）"), "{out}");
    assert!(out.contains("test result: ok. 2 passed; 0 failed"), "{out}");

    let _ = std::fs::remove_file(&p);
    let _ = std::fs::remove_file(&snap);
}

#[test]
fn snapshot_mismatch_fails() {
    let p = write_src(
        "mismatch.lx",
        "#[test]\n#[snapshot]\nfn adds() {\n    println(1 + 1)\n}\n",
    );
    let snap = snap_path(&p);
    let _ = run_test(&["--update", &p.display().to_string()]);

    // 改输出 → 快照不符
    std::fs::write(
        &p,
        "#[test]\n#[snapshot]\nfn adds() {\n    println(2 + 2)\n}\n",
    )
    .unwrap();
    let (ok, out, _err) = run_test(&[&p.display().to_string()]);
    assert!(!ok, "应失败：\n{out}");
    assert!(out.contains("快照不符"), "{out}");
    assert!(out.contains("--- 快照 ---"), "{out}");
    assert!(out.contains("--- 实际 ---"), "{out}");
    assert!(
        out.contains("test result: FAILED. 0 passed; 1 failed"),
        "{out}"
    );

    let _ = std::fs::remove_file(&p);
    let _ = std::fs::remove_file(&snap);
}

#[test]
fn snapshot_missing_fails() {
    let p = write_src(
        "missing.lx",
        "#[test]\n#[snapshot]\nfn adds() {\n    println(1)\n}\n",
    );
    let (ok, out, _err) = run_test(&[&p.display().to_string()]);
    assert!(!ok, "应失败：\n{out}");
    assert!(out.contains("缺少快照"), "{out}");
    assert!(out.contains("--update"), "{out}");

    let _ = std::fs::remove_file(&p);
}

#[test]
fn snapshot_requires_test_attr() {
    let p = write_src(
        "req.lx",
        "#[snapshot]\nfn not_a_test() {\n    println(1)\n}\n",
    );
    let (ok, _out, err) = run_test(&[&p.display().to_string()]);
    assert!(!ok, "应失败：\n{err}");
    assert!(err.contains("LX0289"), "{err}");

    let _ = std::fs::remove_file(&p);
}
