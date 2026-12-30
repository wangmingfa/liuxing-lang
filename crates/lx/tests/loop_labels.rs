//! 循环标签 `'outer:` / `break 'outer` / `continue 'outer` 回归测试。
//!
//! 覆盖：
//! - 两层/三层循环的带标签跳转、普通 break 仍只影响最内层
//! - 跨层 continue/break 逐层执行中间块 `defer` 与局部量 `drop` 且恰好一次
//! - `match` 臂内带标签跳转、while/for/loop 语句与 loop 表达式
//! - 未标注结果类型的 loop 表达式通过嵌套循环内的 `break 'label 值` 推断类型
//! - 字符字面量 `'x'` / 字节字面量 `b'z'` 与循环标签消歧
//! - `--split` 模式输出一致
//! - 负向：未定义标签、重复活跃标签、带值 break 指向非 loop、闭包不能借用外层标签、标签位置非法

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
    let path = std::env::temp_dir().join(format!("lx-looplabels-{}-{name}.lx", std::process::id()));
    std::fs::write(&path, src).unwrap();
    path
}

fn check_diag(name: &str, src: &str) -> String {
    let path = write_temp(name, src);
    let out = run_lx(&["check", path.to_str().unwrap()]);
    let _ = std::fs::remove_file(&path);
    assert_eq!(out.status.code(), Some(1), "应报错：{src}");
    String::from_utf8_lossy(&out.stderr).into_owned()
}

const WANT: &str = "\
break 4
defer 0-0
defer 0-1
drop row0
defer 1-0
defer 1-1
drop row1
defer 2-0
defer 2-1
drop row2
rows 3
scan 1
len 2
pairs 2
val 42 3
blk 4
q
a
122
";

#[test]
fn loop_labels_core_matches_expectation() {
    let entry = repo_root().join("tests/core/loop_labels.lx");
    assert!(entry.exists(), "找不到用例：{}", entry.display());
    let out = run_lx(&["run", entry.to_str().unwrap()]);
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert_eq!(stdout, WANT, "stderr:\n{stderr}");
}

#[test]
fn loop_labels_split_matches_expectation() {
    let entry = repo_root().join("tests/core/loop_labels.lx");
    let out = run_lx(&["run", "--split", entry.to_str().unwrap()]);
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert_eq!(stdout, WANT, "stderr:\n{stderr}");
}

#[test]
fn loop_label_undefined_is_rejected() {
    let b = check_diag(
        "undef-break",
        "fn main() {\n    for _ in 0..2 { break 'missing }\n}\n",
    );
    assert!(
        b.contains("LX0240") && b.contains("'missing"),
        "stderr：{b}"
    );
    let c = check_diag(
        "undef-continue",
        "fn main() {\n    for _ in 0..2 { continue 'missing }\n}\n",
    );
    assert!(
        c.contains("LX0240") && c.contains("'missing"),
        "stderr：{c}"
    );
}

#[test]
fn loop_label_duplicate_active_is_rejected() {
    let stderr = check_diag(
        "dup",
        "fn main() {\n    'a: for _ in 0..2 {\n        'a: for _ in 0..2 { break 'a }\n    }\n}\n",
    );
    assert!(stderr.contains("LX0240"), "stderr：{stderr}");
    assert!(stderr.contains("重复"), "stderr：{stderr}");
}

#[test]
fn loop_label_value_break_requires_loop_expression() {
    let stderr = check_diag(
        "value-while",
        "fn main() {\n    'a: while true { break 'a 1 }\n}\n",
    );
    assert!(stderr.contains("LX0240"), "stderr：{stderr}");
    assert!(stderr.contains("带值的 `break`"), "stderr：{stderr}");
}

#[test]
fn loop_label_cannot_cross_closure_boundary() {
    let stderr = check_diag(
        "closure",
        "fn main() {\n    'outer: loop {\n        let f = () => {\n            break 'outer\n        }\n        f()\n        break\n    }\n}\n",
    );
    assert!(stderr.contains("LX0240"), "stderr：{stderr}");
    assert!(stderr.contains("'outer"), "stderr：{stderr}");
}

#[test]
fn loop_label_only_attaches_to_loop_forms() {
    let stderr = check_diag("label-if", "fn main() {\n    'x: if true { }\n}\n");
    assert!(stderr.contains("LX1009"), "stderr：{stderr}");
}

#[test]
fn char_literal_disambiguation_keeps_errors() {
    let stderr = check_diag("char-multi", "fn main() {\n    let x = 'ab'\n}\n");
    assert!(stderr.contains("LX0004"), "stderr：{stderr}");
    assert!(stderr.contains("字符字面量不合法"), "stderr：{stderr}");
    assert!(!stderr.contains("循环标签"), "stderr：{stderr}");
}

#[test]
fn loop_labels_work_in_async_fn_with_cleanup() {
    let src = "\
async fn work(): i32 raise str {
    yield_now().await
    let mut total = 0
    'outer: for i in 0..3 {
        defer println(`d${i}`)
        for j in 0..3 {
            if j == 1 {
                continue 'outer
            }
            if i == 2 {
                break 'outer
            }
            total = total + 1
        }
    }
    total
}

async fn main() raise str {
    let x = work().await
    println(x)
}
";
    let path = write_temp("async", src);
    let out = run_lx(&["run", path.to_str().unwrap()]);
    let _ = std::fs::remove_file(&path);
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert_eq!(stdout, "d0\nd1\nd2\n2\n", "stderr:\n{stderr}");
}
