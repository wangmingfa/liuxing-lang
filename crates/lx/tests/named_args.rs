//! 命名参数 + 参数默认值（设计稿 v1）：正向行为逐行断言 + 错误码负向用例。

use std::path::PathBuf;
use std::process::Command;

fn lx() -> Command {
    Command::new(env!("CARGO_BIN_EXE_lx"))
}

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
}

fn tmp_file(name: &str, src: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("lx-named-args-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("main.lx");
    std::fs::write(&path, src).unwrap();
    path
}

/// 期望 `check` 报出给定错误码（只看 code，不锁文案）。
fn assert_code(name: &str, src: &str, code: &str) {
    let file = tmp_file(name, src);
    let out = lx().arg("check").arg(&file).output().unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        !out.status.success(),
        "应当报 {code} 却通过了\nsource:\n{src}\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    assert!(
        stderr.contains(&format!("error[{code}]")),
        "期望 {code}\nsource:\n{src}\nstderr:\n{stderr}"
    );
    if let Some(dir) = file.parent() {
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[test]
fn named_args_matches_expectation() {
    let entry = repo_root().join("tests/core/named_args.lx");
    assert!(entry.exists(), "找不到用例：{}", entry.display());

    let out = lx().arg("run").arg(&entry).output().expect("启动 lx 失败");
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");

    let want = "\
12
34
809
203
809
0
4
10
5
5
708
9
21
3
44
49
11
x
22022
55055
30104
8
";
    assert_eq!(stdout, want, "stderr:\n{stderr}");
}

#[test]
fn unknown_label_is_rejected() {
    assert_code(
        "unknown-label",
        "fn f(a~: i32): i32 { a }\nfn main() { println(f(b = 1)) }\n",
        "LX0340",
    );
}

#[test]
fn missing_required_label_is_rejected() {
    assert_code(
        "missing-label",
        "fn f(a~: i32, b~: i32 = 2): i32 { a + b }\nfn main() { println(f(b = 1)) }\n",
        "LX0341",
    );
}

#[test]
fn duplicate_label_is_rejected() {
    assert_code(
        "dup-label",
        "fn f(a~: i32): i32 { a }\nfn main() { println(f(a = 1, a = 2)) }\n",
        "LX0342",
    );
}

#[test]
fn positional_args_on_labelled_fn_are_rejected() {
    // P2=B：带标签函数必须全命名，位置实参和混排都报 LX0344
    assert_code(
        "positional",
        "fn f(a~: i32, b~: i32): i32 { a + b }\nfn main() { println(f(1, 2)) }\n",
        "LX0344",
    );
    assert_code(
        "mixed",
        "fn f(a~: i32, b~: i32): i32 { a + b }\nfn main() { println(f(1, b = 2)) }\n",
        "LX0344",
    );
}

#[test]
fn label_on_plain_fn_is_rejected() {
    assert_code(
        "no-tilde",
        "fn f(a: i32): i32 { a }\nfn main() { println(f(a = 1)) }\n",
        "LX0340",
    );
}

#[test]
fn default_value_rules_are_enforced() {
    // P3=A：默认值不得引用自身
    assert_code(
        "self-ref",
        "fn f(a~: i32 = a): i32 { a }\nfn main() { println(f()) }\n",
        "LX0343",
    );
    // 不得引用后面的形参
    assert_code(
        "forward-ref",
        "fn f(a~: i32 = b, b~: i32 = 1): i32 { a + b }\nfn main() { println(f()) }\n",
        "LX0343",
    );
    // 引用的前参必须 Copy
    assert_code(
        "move-ref",
        "struct S { v: i32 }\nfn f(x~: S = S { v: 1 }, y~: i32 = x.v): i32 { y }\nfn main() { println(f()) }\n",
        "LX0343",
    );
    // 默认值里不得出现 return
    assert_code(
        "return-in-default",
        "fn f(a~: i32 = { return 1 }): i32 { a }\nfn main() { println(f()) }\n",
        "LX0343",
    );
    // 非 `~` 形参不能带默认值（parser 复用同一码）
    assert_code(
        "default-without-tilde",
        "fn f(a: i32 = 1): i32 { a }\nfn main() { println(f(2)) }\n",
        "LX0343",
    );
}

#[test]
fn labels_through_fn_value_are_rejected() {
    // P5=B：标签与默认值不进函数类型
    assert_code(
        "fn-value",
        "fn f(a~: i32 = 1): i32 { a }\nfn main() { println(f(a = 2)) }\nfn g(h: fn(i32): i32) { let _ = h(a = 1) }\n",
        "LX0345",
    );
}

#[test]
fn nested_named_calls_in_block_args_are_lowered() {
    // 回归：调用点实参本身是块表达式、块内又有命名调用（且外层带默认值）时，
    // lower 曾先遍历旧实参再遍历归一后的新实参，表项在第一次就被摘掉，
    // 克隆体里的内层调用漏归一（codegen 少传默认实参）。
    let src = "\
enum Tone { Normal, Danger }
struct W { n: i64 }
fn button(label~: str = \"\", tone~: Tone = Tone::Normal): W { W { n: label.len() as i64 } }
fn outer(a~: i64 = 0, kids~: Vec<W> = Vec::new()): W { W { n: a + kids.len() as i64 } }
fn main() {
    let p = outer(a = 4, kids = { let mut k: Vec<W> = Vec::new(); k.push(button(label = \"ok\")); k })
    println(to_string(p.n))
}
";
    let file = tmp_file("nested-block", src);
    let out = lx().arg("run").arg(&file).output().unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert_eq!(stdout, "5\n");
    if let Some(dir) = file.parent() {
        let _ = std::fs::remove_dir_all(dir);
    }
}
