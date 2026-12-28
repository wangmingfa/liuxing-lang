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
         fn g() raise str { let cb: fn(): i32 raise? = () => 1; let x = cb(); }\n\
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
