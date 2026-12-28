//! `T raise E` 表面与语义诊断（错误路径设计稿 v2 §9）。
//!
//! 覆盖：`or` 消费与绑定、纯函数未声明 raise 调用可失败函数 LX0351、
//! 错误类型不一致 LX0352、`?` 只接受可选值 LX0356、`main` 只允许 raise str LX0357、
//! 清理位置（defer）禁止直接 raise LX0351。

use std::path::PathBuf;
use std::process::Command;

fn write_temp(name: &str, src: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!("lx-raise-{}-{name}.lx", std::process::id()));
    std::fs::write(&path, src).unwrap();
    path
}

fn run_lx(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_lx"))
        .args(args)
        .env("LX_NO_CHECK_CACHE", "1")
        .env(
            "LX_CACHE_ROOT",
            std::env::temp_dir().join(format!("lx-raise-cache-{}", std::process::id())),
        )
        .output()
        .expect("启动 lx 失败")
}

fn check(name: &str, src: &str) -> (bool, String) {
    let p = write_temp(name, src);
    let out = run_lx(&["check", p.to_str().unwrap()]);
    let mut all = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    all.push_str(&String::from_utf8_lossy(&out.stderr).replace("\r\n", "\n"));
    let _ = std::fs::remove_file(&p);
    (out.status.success(), all)
}

fn expect_ok(name: &str, src: &str) {
    let (ok, out) = check(name, src);
    assert!(ok, "应当通过：\n{out}");
}

fn expect_err(name: &str, src: &str, code: &str) {
    let (ok, out) = check(name, src);
    assert!(!ok, "应当报错 {code}：\n{out}");
    assert!(out.contains(code), "期望 {code}，实际：\n{out}");
}

#[test]
fn raise_basic_and_or_compile() {
    expect_ok(
        "basic",
        "fn f(x: i32): i32 raise str {\n    if x < 0 { raise \"neg\" }\n    x\n}\n\
         fn g() raise str { let _ = f(1) }\n\
         fn main() {\n    let a = f(1) or { panic(e) }\n    let b = f(-1) or { let _ = e; -1 }\n    println(a + b)\n}\n",
    );
}

#[test]
fn raise_errors_and_warnings() {
    expect_err(
        "pure_call",
        "fn f(): i32 raise str { raise \"x\" }\nfn main() {\n    let a = f()\n    println(a)\n}\n",
        "LX0351",
    );
    expect_err(
        "mismatch",
        "fn f(): i32 raise str { raise \"x\" }\n\
         fn g(): i32 raise i32 { f() }\nfn main() {}\n",
        "LX0352",
    );
    expect_err(
        "qmark",
        "fn f(): i32 raise str { raise \"x\" }\n\
         fn g(): i32 raise str { f()? }\nfn main() {}\n",
        "LX0356",
    );
    expect_err("main_bad", "fn main() raise i32 { raise 1 }\n", "LX0357");
    expect_err(
        "defer_raise",
        "fn main() {\n    defer raise \"x\"\n}\n",
        "LX0351",
    );
    let (ok, out) = check(
        "or_warn",
        "fn f(): i32 raise str { raise \"x\" }\nfn main() {\n    let a = f() or { 0 }\n    println(a)\n}\n",
    );
    assert!(ok, "W0130 只是告警：\n{out}");
    assert!(out.contains("W0130"), "期望 W0130，实际：\n{out}");
    let (ok, out) = check(
        "raise_str_warn",
        "enum E { Bad }\nfn f(): i32 raise E { raise \"x\" }\nfn main() {}\n",
    );
    assert!(!ok, "类型不一致应当报错：\n{out}");
    assert!(out.contains("LX0352"), "期望 LX0352，实际：\n{out}");
    assert!(
        out.contains("W0131"),
        "期望同时给 W0131 提示，实际：\n{out}"
    );
}

#[test]
fn retired_result_surface_is_rejected() {
    for (name, src) in [
        ("res_ty", "fn f(): Result<i32, str> { 1 }\nfn main() {}\n"),
        (
            "res_ok",
            "fn main() { let x: i32 = Result::Ok(1)\nprintln(x) }\n",
        ),
        (
            "res_err",
            "fn f(): i32 raise str { Result::Err(\"bad\") }\nfn main() {}\n",
        ),
        ("bare_ok", "fn main() { let x: i32 = Ok(1)\nprintln(x) }\n"),
        (
            "bare_err",
            "fn main() { let x: i32 = Err(\"bad\")\nprintln(x) }\n",
        ),
        ("use_res", "use Result::Ok\nfn main() {}\n"),
    ] {
        let (ok, out) = check(name, src);
        assert!(!ok, "旧 Result 表面应当报 LX0358：\n{out}");
        assert!(out.contains("LX0358"), "期望 LX0358，实际：\n{out}");
        assert!(out.contains("raise"), "LX0358 应带改写建议，实际：\n{out}");
    }
}

#[test]
fn user_variant_named_ok_is_not_rejected() {
    expect_ok(
        "branch_ok",
        "enum Branch { Ok(i32), Err(str) }\n\
         fn main() {\n    let b = Branch::Ok(1)\n    match b { Branch::Ok(v) => println(v), Branch::Err(e) => println(e) }\n}\n",
    );
}

#[test]
fn raise_or_compound_control_flow_diagnostics() {
    expect_err(
        "or_compound_break",
        "fn f(): i64 raise str { raise \"x\" }\n\
         fn main() {\n    let mut i = 0\n    while i < 3 {\n        let v = (f() + 1) or { break }\n        println(v)\n        i = i + 1\n    }\n}\n",
        "LX0371",
    );
    expect_err(
        "or_compound_loop_leaf",
        "fn f(): i64 raise str { raise \"x\" }\n\
         fn main() {\n    let v = (1 + loop { let a = f(); break a }) or { 0i64 }\n    println(v)\n}\n",
        "LX0371",
    );
    expect_ok(
        "or_compound_loop_ok",
        "fn f(): i64 raise str { raise \"x\" }\n\
         fn main() {\n    let v = (loop { break 7i64 }\n + f()) or { 99i64 }\n    println(v)\n}\n",
    );
}

#[test]
fn iter_lazy_adapters_accept_raising_closures() {
    for (name, call) in [
        ("map", "v.iter().map((x) => bad(x)).collect()"),
        ("filter", "v.iter().filter((x) => bad(x) > 0).collect()"),
        (
            "take_while",
            "v.iter().take_while((x) => bad(x) > 0).collect()",
        ),
        (
            "skip_while",
            "v.iter().skip_while((x) => bad(x) > 0).collect()",
        ),
        (
            "flat_map",
            "v.iter().flat_map((x) => v.iter().skip(bad(x))).collect()",
        ),
    ] {
        let src = format!(
            "fn bad(x: i32): i32 raise str {{\n    if x < 0 {{ raise \"neg\" }}\n    x * 2\n}}\n\
             fn main() {{\n    let mut v: Vec<i32> = Vec::new();\n    v.push(1);\n\
             let _ = {call} or {{ let _ = e; let z: Vec<i32> = Vec::new(); z }};\n}}\n"
        );
        let (ok, out) = check(&format!("iter_lazy_{name}"), &src);
        assert!(ok, "`{name}` 应当接受抛错闭包：\n{out}");
        assert!(
            !out.contains("LX0351"),
            "不应再报 LX0351（{name}），实际：\n{out}"
        );
    }
}

#[test]
fn for_fallible_iter_effect_diagnostics() {
    expect_err(
        "for_iter_pure",
        "fn bad(x: i32): i32 raise str {\n    if x < 0 { raise \"neg\" }\n    x * 2\n}\n\
         fn g(v: &Vec<i32>): i32 {\n    let mut s: i32 = 0;\n    for x in v.iter().map((a) => bad(a)) { s += x }\n    s\n}\n\
         fn main() { let mut v: Vec<i32> = Vec::new(); v.push(1); println(g(&v)) }\n",
        "LX0351",
    );
    expect_err(
        "for_iter_mismatch",
        "fn bs(x: i32): i32 raise str {\n    if x < 0 { raise \"neg\" }\n    x\n}\n\
         fn bi(x: i32): i32 raise i32 {\n    if x < 0 { raise 7 }\n    x\n}\n\
         fn g(v: &Vec<i32>): i32 raise str {\n    let mut s: i32 = 0;\n    for x in v.iter().map((a) => bs(a)) { s += bi(x) }\n    s\n}\n\
         fn main() { let mut v: Vec<i32> = Vec::new(); v.push(1); println(g(&v) or { let _ = e; -1 }) }\n",
        "LX0352",
    );
    expect_ok(
        "for_iter_ok",
        "fn bad(x: i32): i32 raise str {\n    if x < 0 { raise \"neg\" }\n    x * 2\n}\n\
         fn g(v: &Vec<i32>): i32 raise str {\n    let mut s: i32 = 0;\n    for x in v.iter().map((a) => bad(a)) { s += x }\n    s\n}\n\
         fn main() { let mut v: Vec<i32> = Vec::new(); v.push(1); println(g(&v) or { let _ = e; -1 }) }\n",
    );
}
