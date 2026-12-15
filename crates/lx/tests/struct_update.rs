//! 结构体函数式更新 `T { f: v, ..base }` 端到端回归。
//!
//! 覆盖：
//! - 运行 `tests/core/struct_update.lx`：局部变量 / 临时值 / 全字段覆盖 /
//!   泛型实参由基值定 / 数组字段 / 含 Move 字段的搬移
//! - `..base` 不在末尾 → `LX1001`
//! - 基值类型不是目标结构体 → `LX0222`
//! - 枚举变体上的 `..` → `LX0226`
//! - 没有 `..` 时缺字段仍然报 `LX0212`
//! - 搬移语义：Move 类型基值被部分移动后整体不可用 → `LX0201`；`copy` 类型不受影响
//! - `lx fmt` 对 `..base` 幂等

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
    let path = std::env::temp_dir().join(format!("lx-structupd-{}-{name}.lx", std::process::id()));
    std::fs::write(&path, src).unwrap();
    path
}

/// 跑 `lx check`，返回（是否成功，stderr 归一后的文本）
fn check(name: &str, src: &str) -> (bool, String) {
    let p = write_temp(name, src);
    let out = run_lx(&["check", p.to_str().unwrap()]);
    let err = String::from_utf8_lossy(&out.stderr).replace("\r\n", "\n");
    let _ = std::fs::remove_file(&p);
    (out.status.success(), err)
}

/// 跑 `lx run`，返回 stdout；失败时连带 stderr 一起断言
fn run(name: &str, src: &str) -> String {
    let p = write_temp(name, src);
    let out = run_lx(&["run", p.to_str().unwrap()]);
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "运行失败\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    let _ = std::fs::remove_file(&p);
    stdout
}

#[test]
fn struct_update_runs() {
    let entry = repo_root().join("tests/core/struct_update.lx");
    assert!(entry.exists(), "找不到用例：{}", entry.display());
    let out = run_lx(&["run", entry.to_str().unwrap()]);
    assert!(
        out.status.success(),
        "运行失败：{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let want = "20\nfalse\na\n12\ntrue\nbase\n1\n9\n2\n8\n1\n3\nfalse\n5\n";
    assert_eq!(stdout, want, "输出不符");
}

#[test]
fn rest_must_be_last() {
    let (ok, err) = check(
        "last",
        "struct A { x: i32, y: i32 }\n\nfn main() {\n    let a = A { x: 1, y: 2 };\n    let b = A { ..a, x: 3 };\n    println(b.x)\n}\n",
    );
    assert!(!ok, "`..` 后写字段应当报错");
    assert!(err.contains("LX1001"), "期望 LX1001，实际：{err}");
    assert!(
        err.contains("`..基值` 之后不能再写字段"),
        "错误文案不符：{err}"
    );
}

#[test]
fn rest_base_type_mismatch() {
    let (ok, err) = check(
        "mismatch",
        "struct A { x: i32, y: i32 }\n\nstruct B { x: i32, y: i32 }\n\nfn main() {\n    let a = A { x: 1, y: 2 };\n    let b = B { x: 3, ..a };\n    println(b.x)\n}\n",
    );
    assert!(!ok, "基值类型不符应当报错");
    assert!(err.contains("LX0222"), "期望 LX0222，实际：{err}");
    assert!(err.contains("`..` 的基值必须是 `B`"), "错误文案不符：{err}");
}

#[test]
fn rest_on_enum_variant_rejected() {
    let (ok, err) = check(
        "variant",
        "struct A { x: i32, y: i32 }\n\nenum E { P { x: i32, y: i32 }, Q }\n\nfn main() {\n    let a = A { x: 1, y: 2 };\n    let e = E::P { x: 1, ..a };\n    println(0)\n}\n",
    );
    assert!(!ok, "枚举变体的 `..` 应当报错");
    assert!(err.contains("LX0226"), "期望 LX0226，实际：{err}");
}

#[test]
fn missing_field_without_rest_still_errors() {
    let (ok, err) = check(
        "missing",
        "struct A { x: i32, y: i32 }\n\nfn main() {\n    let a = A { x: 1 };\n    println(a.x)\n}\n",
    );
    assert!(!ok, "缺字段应当报错");
    assert!(err.contains("LX0212"), "期望 LX0212，实际：{err}");
}

#[test]
fn move_base_is_consumed() {
    let (ok, err) = check(
        "moved",
        "struct A { x: i32, y: i32 }\n\nfn main() {\n    let a = A { x: 1, y: 2 };\n    let b = A { x: 3, ..a };\n    println(a.x)\n}\n",
    );
    assert!(!ok, "Move 类型基值被搬走后整体不可用");
    assert!(err.contains("LX0201"), "期望 LX0201，实际：{err}");
}

#[test]
fn copy_base_survives() {
    let out = run(
        "copy",
        "copy struct C { x: i32, y: i32 }\n\nfn main() {\n    let a = C { x: 1, y: 2 };\n    let b = C { x: 3, ..a };\n    println(a.x)\n    println(b.x)\n    println(b.y)\n}\n",
    );
    assert_eq!(out, "1\n3\n2\n", "copy 类型基值应可继续使用");
}

#[test]
fn fmt_keeps_rest() {
    let p = write_temp(
        "fmt",
        "struct A { x: i32, y: i32 }\n\nfn main() {\n    let a = A { x: 1, y: 2 };\n    let b = A { x: 3, ..a };\n    println(b.x)\n}\n",
    );
    let out = run_lx(&["fmt", p.to_str().unwrap()]);
    assert!(
        out.status.success(),
        "fmt 失败：{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let once = std::fs::read_to_string(&p).unwrap();
    assert!(once.contains("..a"), "fmt 丢掉了 `..a`：\n{once}");
    // 幂等
    let out2 = run_lx(&["fmt", p.to_str().unwrap()]);
    assert!(out2.status.success());
    let twice = std::fs::read_to_string(&p).unwrap();
    assert_eq!(once, twice, "fmt 不幂等");
    let _ = std::fs::remove_file(&p);
}
