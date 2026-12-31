//! P4 `raise?` 错误多态诊断：冲突错误类型 LX0352、范围限制 LX0354（错误路径设计稿 v2 §5/§9）。
use std::path::PathBuf;
use std::process::Command;

fn check(name: &str, src: &str) -> (bool, String) {
    let p: PathBuf =
        std::env::temp_dir().join(format!("lx-raise-poly-{}-{name}.lx", std::process::id()));
    std::fs::write(&p, src).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .args(["check", p.to_str().unwrap()])
        .env("LX_NO_CHECK_CACHE", "1")
        .env(
            "LX_CACHE_ROOT",
            std::env::temp_dir().join(format!("lx-raise-poly-cache-{}", std::process::id())),
        )
        .output()
        .expect("启动 lx 失败");
    let mut all = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    all.push_str(&String::from_utf8_lossy(&out.stderr).replace("\r\n", "\n"));
    let _ = std::fs::remove_file(&p);
    (out.status.success(), all)
}

#[test]
fn poly_effect_conflict_reports_lx0352() {
    let (ok, out) = check(
        "conflict",
        "fn a(): i32 raise str { raise \"s\" }\n\
         fn b(): i32 raise i32 { raise 1 }\n\
         fn both(f: fn(): i32 raise?, g: fn(): i32 raise?): i32 raise? { f() + g() }\n\
         fn main() { let x = both(a, b) or { 0 }; println(x) }\n",
    );
    assert!(!ok && out.contains("LX0352"), "out:\n{out}");
}

#[test]
fn poly_scope_rejected_with_lx0354() {
    let (ok, out) = check(
        "scope",
        "trait T { fn f(cb: fn(): i32 raise?): i32 }\n\
         fn main() {}\n",
    );
    assert!(!ok && out.contains("LX0354"), "out:\n{out}");
}

#[test]
fn poly_basic_compiles() {
    let (ok, out) = check(
        "basic",
        "fn pure(x: i32): i32 { x }\n\
         fn bad(x: i32): i32 raise str { if x < 0 { raise \"n\" }; x }\n\
         fn run(f: fn(i32): i32 raise?): i32 raise? { f(1) + 1 }\n\
         fn main() { let a = run(pure); let b = run(bad) or { 0 }; println(a + b) }\n",
    );
    assert!(ok, "out:\n{out}");
}

#[test]
fn raise_fn_to_pure_callback_reports_lx0351() {
    let (ok, out) = check(
        "raise-to-pure",
        "fn bad(x: i32): i32 raise str { if x < 0 { raise \"neg\" }; x }\n\
         fn take(cb: fn(i32): i32, x: i32): i32 { cb(x) }\n\
         fn main() { let d = take(bad, 1); println(d) }\n",
    );
    assert!(!ok && out.contains("LX0351"), "out:\n{out}");
}

#[test]
fn poly_alias_param_and_struct_field_order_compile() {
    let (ok, out) = check(
        "alias-param",
        "type F = fn(): i32 raise?\n\
         fn pure(): i32 { 7 }\n\
         fn bad(): i32 raise str { raise \"no\" }\n\
         fn run(f: F, x: i32): i32 raise? { f() + x }\n\
         fn main() { println(run(pure, 1)); println(run(bad, 2) or { let _ = e; -1 }) }\n",
    );
    assert!(ok, "out:\n{out}");
    let (ok, out) = check(
        "field-order",
        "struct S { cb: fn(): i32 raise? }\n\
         fn pure(): i32 { 5 }\n\
         fn bad(): i32 raise str { raise \"no\" }\n\
         fn call(s: &S): i32 { s.cb() or { let _ = e; -1 } }\n\
         fn main() { let p = S { cb: pure }; let b = S { cb: bad }; println(call(&p)); println(call(&b)) }\n",
    );
    assert!(ok, "out:\n{out}");
}

#[test]
fn poly_struct_field_conflict_reports_lx0352_once() {
    let (ok, out) = check(
        "field-conflict",
        "struct S { cb: fn(): i32 raise? }\n\
         fn a(): i32 raise str { raise \"s\" }\n\
         fn b(): i32 raise i32 { raise 1 }\n\
         fn main() { let x = S { cb: a }; let y = S { cb: b }; println(1) }\n",
    );
    assert!(!ok && out.contains("LX0352"), "out:\n{out}");
    assert_eq!(
        out.matches("LX0352").count(),
        1,
        "LX0352 只应报一次：\n{out}"
    );
}

#[test]
fn poly_dyn_concrete_raise_diagnostics() {
    let (ok, out) = check(
        "dyn-ok",
        "trait T { fn f(&self, x: i32): i32 raise str }\n\
         struct A {}\n\
         impl T for A { fn f(&self, x: i32): i32 raise str { if x < 0 { raise \"neg\" }; x } }\n\
         fn run(t: &dyn T): i32 { t.f(1) or { let _ = e; 0 } }\n\
         fn main() { let a = A {}; println(run(&a)) }\n",
    );
    assert!(ok, "out:\n{out}");
    let (ok, out) = check(
        "dyn-unhandled",
        "trait T { fn f(&self, x: i32): i32 raise str }\n\
         struct A {}\n\
         impl T for A { fn f(&self, x: i32): i32 raise str { raise \"neg\" } }\n\
         fn run(t: &dyn T): i32 { t.f(1) }\n\
         fn main() {}\n",
    );
    assert!(!ok && out.contains("LX0351"), "out:\n{out}");
}

#[test]
fn poly_boundaries_report_lx0354() {
    for (name, src) in [
        (
            "trait",
            "trait T { fn f(cb: fn(): i32 raise?): i32 }\nfn main() {}\n",
        ),
        ("enum", "enum E { A(fn(): i32 raise?) }\nfn main() {}\n"),
        (
            "const",
            "const C: fn(): i32 raise? = pure\nfn pure(): i32 { 1 }\nfn main() {}\n",
        ),
        (
            "alias-return",
            "type F = fn(): i32 raise?\nfn pure(): i32 { 1 }\nfn make(): F { pure }\nfn main() {}\n",
        ),
        (
            "trait-impl",
            "trait T { fn f(&self): i32 }\nstruct A {}\nimpl T for A { fn f(&self): i32 raise? { 1 } }\nfn main() {}\n",
        ),
    ] {
        let (ok, out) = check(&format!("boundary-{name}"), src);
        assert!(!ok && out.contains("LX0354"), "{name} 应报 LX0354：\n{out}");
    }
    let (ok, out) = check(
        "alias-return-msg",
        "type F = fn(): i32 raise?\nfn pure(): i32 { 1 }\nfn make(): F { pure }\nfn main() {}\n",
    );
    assert!(!ok && out.contains("返回类型内嵌"), "out:\n{out}");
}

#[test]
fn poly_extern_raise_has_single_scope_diagnostic() {
    for (name, src) in [
        ("poly", "extern fn foo(x: i32): i32 raise?;\nfn main() {}\n"),
        (
            "concrete",
            "extern fn foo(x: i32): i32 raise str;\nfn main() {}\n",
        ),
    ] {
        let (ok, out) = check(&format!("extern-{name}"), src);
        assert!(!ok && out.contains("LX0355"), "{name} 应报 LX0355：\n{out}");
        if name == "poly" {
            assert_eq!(
                out.matches("LX0354").count(),
                1,
                "extern raise? 只应有一条 LX0354 范围提示：\n{out}"
            );
        }
    }
}
