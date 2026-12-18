//! `dyn Trait` 借用胖指针端到端回归（第一批用户 trait + 第二批内建 trait object / 关联类型绑定）。
//!
//! 覆盖：
//! - `&dyn Trait` / `&mut dyn Trait` 参数、变量、结构体字段、返回值与数组式分发
//! - trait 继承向上强转（`&dyn Child -> &dyn Parent`）与默认方法回落
//! - 泛型 impl 单态化生成 vtable（`impl<T: Shape> Shape for Wrap<T>`）
//! - 负向：裸 `dyn Trait` 未实现 trait 的强转（LX0211）、未知/内建 trait（LX0263）、对象安全（LX0264）、
//!   不可变胖指针调 `&mut self`（LX0204）、trait 上不存在的方法（LX0246）、
//!   未实现 trait 的类型不能强转（LX0211）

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
    let path = std::env::temp_dir().join(format!("lx-dyntrait-{}-{name}.lx", std::process::id()));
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
hello
circle
12
hello
rect
12
false
true
circle
hello
13
13
13
14
14
metrics
metrics
12
true
false
6
3
3
7
7
true
false
true
false
true
true
true
false
true
true
true
true
";

#[test]
fn dyn_trait_core_matches_expectation() {
    let entry = repo_root().join("tests/core/dyn_trait.lx");
    assert!(entry.exists(), "找不到用例：{}", entry.display());
    let out = run_lx(&["run", entry.to_str().unwrap()]);
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert_eq!(stdout, WANT, "stderr:\n{stderr}");
}

#[test]
fn dyn_trait_split_matches_expectation() {
    let entry = repo_root().join("tests/core/dyn_trait.lx");
    let out = run_lx(&["run", "--split", entry.to_str().unwrap()]);
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert_eq!(stdout, WANT, "stderr:\n{stderr}");
}

#[test]
fn bare_dyn_requires_trait_impl() {
    // 裸 `dyn Trait` 现在表示拥有式 trait object；具体值必须实现该 trait 才能装箱
    let src = "trait Shape { fn area(&self): f64 }\nfn main() { let x: dyn Shape = 1 }\n";
    let stderr = check_diag("bare", src);
    assert!(stderr.contains("LX0211"), "stderr：{stderr}");
}

#[test]
fn unknown_and_builtin_trait_rejected() {
    let src = "fn f(a: &dyn NoSuch) {}\nfn g(b: &dyn IntoIterator) {}\nfn main() {}\n";
    let stderr = check_diag("unknown", src);
    assert!(stderr.contains("LX0263"), "stderr：{stderr}");
    assert!(stderr.contains("NoSuch"), "stderr：{stderr}");
    assert!(stderr.contains("IntoIterator"), "stderr：{stderr}");
}

#[test]
fn object_safety_receiver_and_self_rejected() {
    let src = "\
trait ByValue { fn take(self) }
trait UsesSelf { fn clone_it(&self): Self }
fn f(a: &dyn ByValue, b: &dyn UsesSelf) {}
fn main() {}
";
    let stderr = check_diag("obj", src);
    assert!(stderr.contains("LX0264"), "stderr：{stderr}");
    assert!(stderr.contains("take"), "stderr：{stderr}");
    assert!(stderr.contains("clone_it"), "stderr：{stderr}");
}

#[test]
fn object_safety_assoc_and_parent_rejected() {
    let src = "\
trait HasAssoc { type Item\n fn get(&self): i64 }
trait BadParent { fn take(self) }
trait Child: BadParent { fn ok(&self): i64 }
fn f(a: &dyn HasAssoc, b: &dyn Child) {}
fn main() {}
";
    let stderr = check_diag("assoc", src);
    assert!(stderr.contains("LX0264"), "stderr：{stderr}");
    assert!(stderr.contains("关联类型"), "stderr：{stderr}");
    assert!(stderr.contains("父 trait"), "stderr：{stderr}");
}

#[test]
fn dyn_method_mutability_and_missing_method() {
    let src = "\
trait C { fn inc(&mut self)\n fn get(&self): i64 }
struct S { x: i64 }
impl C for S { fn inc(&mut self) { self.x = self.x + 1 }\n fn get(&self): i64 { self.x } }
fn main() {
    let mut s = S { x: 1 }
    let d: &dyn C = &s
    d.inc()
    d.nope()
}
";
    let stderr = check_diag("methods", src);
    assert!(stderr.contains("LX0204"), "stderr：{stderr}");
    assert!(stderr.contains("inc"), "stderr：{stderr}");
    assert!(stderr.contains("LX0246"), "stderr：{stderr}");
    assert!(stderr.contains("nope"), "stderr：{stderr}");
}

#[test]
fn coercion_requires_trait_impl() {
    let src = "\
trait Shape { fn area(&self): f64 }
struct S { x: i64 }
fn f(s: &dyn Shape) {}
fn main() { let s = S { x: 1 }\n f(&s) }
";
    let stderr = check_diag("noimpl", src);
    assert!(stderr.contains("LX0211"), "stderr：{stderr}");
}

#[test]
fn shared_dyn_cannot_coerce_to_mut_dyn() {
    let src = "\
trait C { fn inc(&mut self) }
struct S { x: i64 }
impl C for S { fn inc(&mut self) { self.x = self.x + 1 } }
fn f(s: &mut dyn C) { s.inc() }
fn main() { let mut s = S { x: 1 }\n let d: &dyn C = &s\n f(d) }
";
    let stderr = check_diag("sharedmut", src);
    assert!(stderr.contains("LX0211"), "stderr：{stderr}");
}

fn run_source(name: &str, src: &str) -> String {
    let path = write_temp(name, src);
    let out = run_lx(&["run", path.to_str().unwrap()]);
    let _ = std::fs::remove_file(&path);
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    stdout
}

fn check_ok(name: &str, src: &str) {
    let path = write_temp(name, src);
    let out = run_lx(&["check", path.to_str().unwrap()]);
    let _ = std::fs::remove_file(&path);
    assert!(
        out.status.success(),
        "stdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn builtin_trait_objects_run() {
    let src = r#"
struct P { x: i64 }
impl Display for P { fn to_string(&self): str { "P!" } }
impl Hash for P { fn hash(&self, seed: u64): u64 { seed + self.x as u64 } }
impl Eq for P { fn eq(&self, other: &P): bool { self.x == other.x } }
impl Ord for P {}
trait Named: Display { fn name(&self): str }
impl Named for P { fn name(&self): str { "p" } }
fn show(d: &dyn Display): str { d.to_string() }
fn main() {
    let p = P { x: 7 };
    let d: &dyn Display = &p;
    println(show(d));
    println(d);
    let h: &dyn Hash = &p;
    println(h.hash(5));
    let q = P { x: 7 };
    let r = P { x: 8 };
    let e1: &dyn Eq = &p;
    let e2: &dyn Eq = &q;
    let e3: &dyn Eq = &r;
    println(e1.eq(e2));
    println(e1.eq(e3));
    let n: i64 = 9;
    let de: &dyn Eq = &n;
    println(e1.eq(de));
    let o: &dyn Ord = &p;
    let np: &dyn Named = &p;
    println(np.name());
    println(np.to_string());
    println(np);
}
"#;
    let out = run_source("run-builtin", src);
    assert_eq!(out, "P!\nP!\n12\ntrue\nfalse\nfalse\np\nP!\nP!\n");
}

#[test]
fn builtin_display_accepts_scalar_and_str() {
    let src = r#"
fn main() {
    let n: i64 = 123;
    let d: &dyn Display = &n;
    println(d.to_string());
    let s: str = "hi";
    let ds: &dyn Display = &s;
    println(ds);
    let h: &dyn Hash = &s;
    println(h.hash(0));
}
"#;
    let out = run_source("run-scalar", src);
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines[0], "123");
    assert_eq!(lines[1], "hi");
    assert_eq!(lines.len(), 3);
}

#[test]
fn assoc_type_dyn_binding_runs() {
    let src = r#"
trait Base { type Item; fn get(&self): Self::Item; }
trait Child: Base { fn tag(&self): i64; fn put(&mut self, x: Self::Item); }
trait Has { type Out = i64; fn val(&self): Self::Out; }
struct C { v: i64 }
impl Base for C { type Item = i64; fn get(&self): i64 { self.v } }
impl Child for C {
    fn tag(&self): i64 { self.v * 2 }
    fn put(&mut self, x: i64) { self.v = self.v + x; }
}
impl Has for C { fn val(&self): i64 { self.v + 1 } }
fn get_base(b: &dyn Base<Item = i64>): i64 { b.get() }
fn bump(c: &mut dyn Child<Item = i64>) { c.put(10); }
fn main() {
    let mut c = C { v: 5 };
    let ch: &dyn Child<Item = i64> = &c;
    println(ch.tag());
    println(get_base(ch));
    let b: &dyn Base<Item = i64> = ch;
    println(get_base(b));
    let dm: &mut dyn Child<Item = i64> = &mut c;
    bump(dm);
    println(c.v);
    let h: &dyn Has = &c;
    println(h.val());
}
"#;
    let out = run_source("run-assoc", src);
    assert_eq!(out, "10\n5\n5\n15\n16\n");
}

#[test]
fn assoc_binding_diagnostics() {
    let base = r#"
trait Seq { type Item: Display; fn first(&self): Self::Item; }
struct A { v: i64 }
struct N { x: i64 }
impl Seq for A { type Item = i64; fn first(&self): i64 { self.v } }
"#;
    let missing = check_diag(
        "missing",
        &format!("{base}fn f(x: &dyn Seq) {{}}\nfn main() {{}}\n"),
    );
    assert!(missing.contains("LX0253"), "stderr：{missing}");
    assert!(missing.contains("Item"), "stderr：{missing}");
    let unknown = check_diag(
        "unknown_assoc",
        &format!("{base}fn f(x: &dyn Seq<Foo = i64>) {{}}\nfn main() {{}}\n"),
    );
    assert!(unknown.contains("LX0254"), "stderr：{unknown}");
    assert!(unknown.contains("Foo"), "stderr：{unknown}");
    let mismatch = check_diag(
        "mismatch_assoc",
        &format!("{base}fn main() {{ let a = A {{ v: 1 }}; let x: &dyn Seq<Item = str> = &a; }}\n"),
    );
    assert!(mismatch.contains("LX0211"), "stderr：{mismatch}");
    let bound = check_diag(
        "bound_assoc",
        &format!("{base}fn f(x: &dyn Seq<Item = N>) {{}}\nfn main() {{}}\n"),
    );
    assert!(bound.contains("LX0255"), "stderr：{bound}");
    let dup = check_diag(
        "dup_assoc",
        &format!("{base}fn f(x: &dyn Seq<Item = i64, Item = i64>) {{}}\nfn main() {{}}\n"),
    );
    assert!(dup.contains("LX0264"), "stderr：{dup}");
}

#[test]
fn assoc_binding_object_safety_and_builtin_binding_rejected() {
    check_ok(
        "self_assoc_ok",
        "trait Seq { type Item; fn first(&self): Self::Item }\nfn f(x: &dyn Seq<Item = i64>) {}\nfn main() {}\n",
    );
    let bad_self = check_diag(
        "bare_self_bad",
        "trait Seq { type Item; fn clone_it(&self): Self }\nfn f(x: &dyn Seq<Item = i64>) {}\nfn main() {}\n",
    );
    assert!(bad_self.contains("LX0264"), "stderr：{bad_self}");
    let builtin = check_diag(
        "builtin_binding",
        "fn f(x: &dyn Display<Item = i64>) {}\nfn main() {}\n",
    );
    assert!(builtin.contains("LX0254"), "stderr：{builtin}");
}

#[test]
fn eq_and_ord_trait_object_operators_and_cmp() {
    let src = "\
struct S { x: i64 }
impl Eq for S { fn eq(&self, o: &S): bool { self.x == o.x } }
impl Ord for S {}
trait T: Eq { fn tag(&self): str }
impl T for S { fn tag(&self): str { \"t\" } }
fn main() {
    let a = S { x: 1 }
    let b = S { x: 2 }
    let c = S { x: 1 }
    let x: &dyn Eq = &a
    let y: &dyn Eq = &b
    let z: &dyn Eq = &c
    println(x == z)
    println(x == y)
    println(x != y)
    let p: &dyn Ord = &a
    let q: &dyn Ord = &b
    println(p.cmp(p).is_eq())
    println(p.cmp(q).is_lt())
    println(p < q)
    println(p <= p)
    println(q > p)
    println(p >= q)
    let t1: &dyn T = &a
    let t2: &dyn T = &c
    println(t1 == t2)
    println(t1.eq(t2))
}
";
    let out = run_source("eq_ord_ops", src);
    assert_eq!(
        out,
        "true\nfalse\ntrue\ntrue\ntrue\ntrue\ntrue\ntrue\nfalse\ntrue\ntrue\n"
    );
}

#[test]
fn ord_trait_object_cmp_cross_type_panics() {
    let src = "\
fn main() {
    let n: i64 = 3
    let s: str = \"x\"
    let a: &dyn Ord = &n
    let b: &dyn Ord = &s
    let r = a.cmp(b)
    println(r.is_eq())
}
";
    let path = write_temp("ord_cross", src);
    let out = run_lx(&["run", path.to_str().unwrap()]);
    let _ = std::fs::remove_file(&path);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "stdout:\n{stderr}");
    assert!(stderr.contains("dyn Ord"), "stderr：{stderr}");
}
