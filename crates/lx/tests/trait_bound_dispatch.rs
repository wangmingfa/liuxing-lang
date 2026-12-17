//! 泛型 bound 方法解析与关联类型投影（P2 trait 能力第 3 步）端到端回归。
//!
//! 覆盖：
//! - 正向：`fn f<T: A>(x: &T) { x.m() }`、默认方法回落、`&mut self`、继承约束传递
//! - 正向：`T::Item` / `Self::Item` 投影随单态化落地（多实例 int/str、泛型 impl 嵌套投影）
//! - 负向：无约束/约束无该方法 LX0246、多约束同名方法 LX0262、未知关联类型 LX0254、
//!   投影实参类型不匹配 LX0211、调用点投影解析后的类型不匹配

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
    let path = std::env::temp_dir().join(format!("lx-traitbound-{}-{name}.lx", std::process::id()));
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

fn run_ok(name: &str, src: &str) -> String {
    let path = write_temp(name, src);
    let out = run_lx(&["run", path.to_str().unwrap()]);
    let _ = std::fs::remove_file(&path);
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    stdout
}

#[test]
fn bound_dispatch_scenarios_run() {
    let entry = repo_root().join("tests/core/trait_bound_dispatch.lx");
    assert!(entry.exists(), "找不到用例：{}", entry.display());
    let out = run_lx(&["run", entry.to_str().unwrap()]);
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert_eq!(stdout, "4\n6\n5\n5\nhi\n5\n8\n");
}

#[test]
fn default_method_fallback_via_bound() {
    let src = r#"trait A { fn m(&self): i64 { 7 } }
struct P { x: i64 }
impl A for P {}
fn f<T: A>(t: &T): i64 { t.m() }
fn main() { let p = P { x: 1 }; println(f(&p)) }
"#;
    assert_eq!(run_ok("default-fallback", src), "7\n");
}

#[test]
fn projection_resolves_per_instantiation() {
    let src = r#"trait Get { type Item; fn get(&self): Self::Item }
struct P { x: i64 }
struct Q { s: str }
impl Get for P { type Item = i64; fn get(&self): Self::Item { self.x } }
impl Get for Q { type Item = str; fn get(&self): Self::Item { self.s } }
fn get_it<T: Get>(t: &T): T::Item { t.get() }
fn main() {
    let p = P { x: 3 }
    let q = Q { s: "ok" }
    println(get_it(&p))
    println(get_it(&q))
}
"#;
    assert_eq!(run_ok("proj-multi", src), "3\nok\n");
}

#[test]
fn nested_generic_projection_resolves() {
    let src = r#"trait A { type Item; fn get(&self): Self::Item }
trait Wrap { type Out; fn out(&self): Self::Out }
struct P { x: i64 }
impl A for P { type Item = i64; fn get(&self): Self::Item { self.x } }
struct W<T> { v: T }
impl<T: A> Wrap for W<T> {
    type Out = T::Item
    fn out(&self): Self::Out { self.v.get() }
}
fn via_wrap<X: Wrap>(x: &X): X::Out { x.out() }
fn main() { let w = W { v: P { x: 8 } }; println(via_wrap(&w)) }
"#;
    assert_eq!(run_ok("nested-proj", src), "8\n");
}

#[test]
fn unknown_method_on_bound_rejected() {
    let src = "trait A { fn m(&self): i64 }\nfn f<T: A>(t: &T) { t.n() }\nfn main() {}\n";
    let stderr = check_diag("unknown-method", src);
    assert!(stderr.contains("LX0246"), "stderr：{stderr}");
    assert!(stderr.contains("未声明它"), "stderr：{stderr}");
}

#[test]
fn method_on_unbounded_param_rejected() {
    let src = "fn f<T>(t: &T) { t.m() }\nfn main() {}\n";
    let stderr = check_diag("no-bound", src);
    assert!(stderr.contains("LX0246"), "stderr：{stderr}");
    assert!(stderr.contains("没有任何 trait 约束"), "stderr：{stderr}");
}

#[test]
fn conflicting_bound_methods_rejected() {
    let src = "trait A { fn m(&self): i64 }\ntrait B { fn m(&self): i64 }\nfn f<T: A + B>(t: &T): i64 { t.m() }\nfn main() {}\n";
    let stderr = check_diag("conflict-method", src);
    assert!(stderr.contains("LX0262"), "stderr：{stderr}");
    assert!(stderr.contains("无法确定调用哪一个"), "stderr：{stderr}");
}

#[test]
fn unknown_assoc_projection_rejected() {
    let src = "trait A { type Item; fn get(&self): Self::Item }\nfn f<T: A>(t: &T) { let x: T::Nope = 1; }\nfn main() {}\n";
    let stderr = check_diag("unknown-assoc", src);
    assert!(stderr.contains("LX0254"), "stderr：{stderr}");
    assert!(stderr.contains("T::Nope"), "stderr：{stderr}");
}

#[test]
fn projection_arg_mismatch_rejected() {
    let src = "trait A { type Item; fn get(&self): Self::Item; fn put(&self, v: Self::Item): i64 }\nfn f<T: A>(t: &T): i64 { t.put(5) }\nfn main() {}\n";
    let stderr = check_diag("proj-arg", src);
    assert!(stderr.contains("LX0211"), "stderr：{stderr}");
    assert!(stderr.contains("T::Item"), "stderr：{stderr}");
}

#[test]
fn call_site_projection_type_mismatch_rejected() {
    let src = r#"trait Get { type Item; fn get(&self): Self::Item }
struct P { x: i32 }
impl Get for P { type Item = i32; fn get(&self): Self::Item { self.x } }
fn get_it<T: Get>(t: &T): T::Item { t.get() }
fn main() { let p = P { x: 3 }; let v: i64 = get_it(&p); println(v) }
"#;
    let stderr = check_diag("call-site-proj-mismatch", src);
    assert!(
        stderr.contains("LX0211") || stderr.contains("LX0231"),
        "stderr：{stderr}"
    );
    assert!(stderr.contains("i64"), "stderr：{stderr}");
}
