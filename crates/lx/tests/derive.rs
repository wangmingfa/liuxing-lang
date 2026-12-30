//! `#[derive(Eq, Ord, Display)]` 注解式 trait 派生端到端回归。
//!
//! 覆盖：
//! - 运行 `tests/core/derive.lx`：struct/enum 派生、嵌套派生、泛型约束调用、排序、`assert_eq`
//! - 跨模块 `pub` 类型派生后经 `@mod::` 使用；泛型 `T: Display` / `T: Eq` 约束调用
//! - `#[derive]` 多行属性、`pub(all)`、浮点字段 Eq、零字段 struct/enum
//! - 负向：未知/重复/空/缺括号派生 trait（LX0310）；derive 用在函数/类型别名/测试属性
//!   用在 struct（LX0281）；泛型/元组结构体的 Display/Ord/Json/Hot（LX0311）；enum 派生 Ord（LX0249）；
//!   Eq 字段不支持（LX0244，数组/元组/引用/Vec，且不重复报两条）；Display/Ord 字段类型不支持
//!   （LX0247/LX0249）；手工 impl 与派生同名方法冲突（LX0231）
//! - `lx fmt` 保持 `#[derive(...)]` 规范且幂等
//! - `lx doc` 不展示合成 impl，`--strict` 对带 derive 的缺文档 `pub struct` 报 W0120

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
    let path = std::env::temp_dir().join(format!("lx-derive-{}-{name}.lx", std::process::id()));
    std::fs::write(&path, src).unwrap();
    path
}

fn run_prog(name: &str, src: &str) -> (String, String) {
    let path = write_temp(name, src);
    let out = run_lx(&["run", path.to_str().unwrap()]);
    let _ = std::fs::remove_file(&path);
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    (stdout, stderr)
}

fn check_diag(name: &str, src: &str) -> String {
    let path = write_temp(name, src);
    let out = run_lx(&["check", path.to_str().unwrap()]);
    let _ = std::fs::remove_file(&path);
    assert_eq!(out.status.code(), Some(1), "应报错：{src}");
    String::from_utf8_lossy(&out.stderr).into_owned()
}

fn assert_one_error(stderr: &str, src: &str) {
    assert!(
        stderr.contains("1 个错误"),
        "应只报 1 个错误（{src}）：\n{stderr}"
    );
}

#[test]
fn derive_core_runs() {
    let entry = repo_root().join("tests/core/derive.lx");
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&entry)
        .output()
        .expect("启动 lx 失败");
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    let want = "\
Point { x: 1, y: a }
true
false
true
true
true
true
Event::Ping
Event::Num(3)
Event::Move { dx: 4, dy: 5 }
true
true
false
true
Wrapper { p: Point { x: 7, y: z }, ev: Event::Move { dx: 1, dy: 2 } }
Point { x: 9, y: q }
true
false
Point { x: 1, y: a }
Point { x: 1, y: b }
Point { x: 2, y: a }
";
    assert_eq!(stdout, want, "stderr:\n{stderr}");
}

#[test]
fn derived_types_work_across_modules() {
    let (stdout, stderr) = run_prog(
        "modules",
        "mod geo {\n\
             #[derive(Eq, Ord, Display)]\n\
             pub struct Point { pub x: i32, pub y: i32 }\n\n\
             #[derive(Eq, Display)]\n\
             pub enum Shape {\n\
                 Empty,\n\
                 Dot(i32),\n\
                 Rect { w: i32, h: i32 },\n\
             }\n\
         }\n\
         use @geo::Point;\n\
         use @geo::Shape;\n\
         fn main() {\n\
             let a = @geo::Point { x: 1, y: 2 }\n\
             let b = @geo::Point { x: 2, y: 1 }\n\
             println(a)\n\
             println(a < b)\n\
             println(a == b)\n\
             println(@geo::Shape::Empty)\n\
             println(@geo::Shape::Rect { w: 3, h: 4 })\n\
             assert_eq(@geo::Shape::Dot(5), @geo::Shape::Dot(5))\n\
             println(a.to_string())\n\
         }\n",
    );
    assert_eq!(
        stdout,
        "Point { x: 1, y: 2 }\n\
         true\n\
         false\n\
         Shape::Empty\n\
         Shape::Rect { w: 3, h: 4 }\n\
         Point { x: 1, y: 2 }\n",
        "stderr:\n{stderr}"
    );
}

#[test]
fn derived_impls_satisfy_generic_bounds() {
    let (stdout, stderr) = run_prog(
        "bounds",
        "#[derive(Eq, Display)]\n\
         copy struct P { x: i32 }\n\n\
         fn same<T: Eq>(a: T, b: T): bool { a == b }\n\
         fn show<T: Display>(v: T) { println(v) }\n\n\
         fn main() {\n\
             let a = P { x: 1 }\n\
             println(same(a, P { x: 1 }))\n\
             println(same(a, P { x: 2 }))\n\
             show(a)\n\
         }\n",
    );
    assert_eq!(stdout, "true\nfalse\nP { x: 1 }\n", "stderr:\n{stderr}");
}

#[test]
fn derive_accepts_multiple_attrs_pub_all_and_scalars() {
    let (stdout, stderr) = run_prog(
        "attrs",
        "#[derive(Eq)]\n\
         #[derive(Display)]\n\
         pub(all) struct Pair {\n\
             x: i32,\n\
             f: f64,\n\
         }\n\n\
         #[derive(Eq, Display)]\n\
         struct Unit {}\n\n\
         fn main() {\n\
             let p = Pair { x: 7, f: 1.5 }\n\
             println(p)\n\
             println(p == Pair { x: 7, f: 1.5 })\n\
             println(p != Pair { x: 7, f: 2.5 })\n\
             let u = Unit {}\n\
             println(u)\n\
             println(u == Unit {})\n\
             println(p.x)\n\
         }\n",
    );
    assert_eq!(
        stdout,
        "Pair { x: 7, f: 1.5 }\n\
         true\n\
         true\n\
         Unit\n\
         true\n\
         7\n",
        "stderr:\n{stderr}"
    );
}

#[test]
fn unknown_duplicate_or_malformed_derive_reports_lx0310() {
    let stderr = check_diag(
        "unknown",
        "#[derive(Clone)]\nstruct P { x: i32 }\nfn main() {}\n",
    );
    assert!(
        stderr.contains("LX0310") && stderr.contains("Clone") && stderr.contains("Eq"),
        "stderr：{stderr}"
    );

    let stderr = check_diag(
        "dup",
        "#[derive(Eq, Eq)]\nstruct P { x: i32 }\nfn main() {}\n",
    );
    assert!(
        stderr.contains("LX0310") && stderr.contains("重复的派生 trait `Eq`"),
        "stderr：{stderr}"
    );

    let stderr = check_diag("noparen", "#[derive]\nstruct P { x: i32 }\nfn main() {}\n");
    assert!(
        stderr.contains("LX0310") && stderr.contains("需要括号"),
        "stderr：{stderr}"
    );

    let stderr = check_diag("empty", "#[derive()]\nstruct P { x: i32 }\nfn main() {}\n");
    assert!(
        stderr.contains("LX0310") && stderr.contains("不能为空"),
        "stderr：{stderr}"
    );
}

#[test]
fn derive_is_only_allowed_on_struct_and_enum() {
    let stderr = check_diag("onfn", "#[derive(Eq)]\nfn f() {}\nfn main() {}\n");
    assert!(
        stderr.contains("LX0281") && stderr.contains("不能用在函数前"),
        "stderr：{stderr}"
    );

    let stderr = check_diag(
        "onalias",
        "#[derive(Display)]\ntype Cb = fn(i32): bool\nfn main() {}\n",
    );
    assert!(
        stderr.contains("LX0281")
            && stderr.contains("不能用在类型别名前")
            && !stderr.contains("LX1001"),
        "stderr：{stderr}"
    );
    assert_one_error(&stderr, "derive on type alias");

    let stderr = check_diag("testattr", "#[test]\nstruct P { x: i32 }\nfn main() {}\n");
    assert!(
        stderr.contains("LX0281") && stderr.contains("只能用在函数上"),
        "stderr：{stderr}"
    );
}

#[test]
fn derive_rejects_generic_and_tuple_structs_with_lx0311() {
    let stderr = check_diag(
        "generic-struct",
        "#[derive(Display)]\nstruct Box<T> { v: T }\nfn main() {}\n",
    );
    assert!(
        stderr.contains("LX0311") && stderr.contains("泛型参数") && stderr.contains("Box"),
        "stderr：{stderr}"
    );

    let stderr = check_diag(
        "generic-enum",
        "#[derive(Display)]\nenum Maybe<T> { None, Some(T) }\nfn main() {}\n",
    );
    assert!(
        stderr.contains("LX0311") && stderr.contains("Maybe"),
        "stderr：{stderr}"
    );

    let stderr = check_diag(
        "tuple",
        "#[derive(Display)]\nstruct Pair(i32, i32)\nfn main() {}\n",
    );
    assert!(
        stderr.contains("LX0311") && stderr.contains("元组结构体") && stderr.contains("Pair"),
        "stderr：{stderr}"
    );
}

#[test]
fn derive_ord_on_enum_is_rejected_with_lx0249() {
    let stderr = check_diag(
        "enumord",
        "#[derive(Ord)]\nenum E { A, B(i32) }\nfn main() {}\n",
    );
    assert!(
        stderr.contains("LX0249") && stderr.contains("只能用在 struct 上"),
        "stderr：{stderr}"
    );
}

#[test]
fn derive_eq_rejects_fields_the_backend_cannot_compare() {
    for (name, field, ty) in [
        ("array", "xs: [i32; 2]", "[i32; 2]"),
        ("tuple", "t: (i32, i32)", "(i32, i32)"),
        ("vec", "v: Vec<i32>", "Vec<i32>"),
        ("ref", "r: &i32", "&i32"),
    ] {
        let src = format!("#[derive(Eq)]\nstruct P {{ {field} }}\nfn main() {{}}\n");
        let tmp = format!("eq-{name}");
        let stderr = check_diag(&tmp, &src);
        assert!(
            stderr.contains("LX0244") && stderr.contains("派生相等比较") && stderr.contains(ty),
            "{name} stderr：{stderr}"
        );
        assert_one_error(&stderr, name);
    }

    // 枚举载荷同样校验，并带上变体名与字段名
    let stderr = check_diag(
        "enum-payload",
        "#[derive(Eq)]\nenum E { A([i32; 2]) }\nfn main() {}\n",
    );
    assert!(
        stderr.contains("LX0244") && stderr.contains("变体 `A`") && stderr.contains("[i32; 2]"),
        "stderr：{stderr}"
    );
    assert_one_error(&stderr, "enum payload");
}

#[test]
fn derive_display_and_ord_validate_field_types() {
    let stderr = check_diag(
        "display-bad",
        "#[derive(Display)]\nstruct P { v: Vec<i32> }\nfn main() {}\n",
    );
    assert!(
        stderr.contains("LX0247") && stderr.contains("Vec<i32>"),
        "stderr：{stderr}"
    );

    let stderr = check_diag(
        "ord-bad",
        "#[derive(Ord)]\nstruct P { v: Vec<i32> }\nfn main() {}\n",
    );
    assert!(
        stderr.contains("LX0249") && stderr.contains("`v: Vec<i32>`"),
        "stderr：{stderr}"
    );

    let stderr = check_diag(
        "dup-impl",
        "#[derive(Display)]\nstruct P { x: i32 }\nimpl Display for P { fn to_string(&self): str { \"p\" } }\nfn main() {}\n",
    );
    assert!(
        stderr.contains("LX0231") && stderr.contains("to_string"),
        "stderr：{stderr}"
    );
}

#[test]
fn fmt_keeps_derive_attrs_idempotently() {
    let path = write_temp(
        "fmt",
        "#[derive(Eq, Ord, Display)]\n\
         pub struct Point { x: i32, y: i32 }\n\
         fn main() {}\n",
    );
    let first = run_lx(&["fmt", path.to_str().unwrap()]);
    assert!(
        first.status.success(),
        "fmt 失败：{}",
        String::from_utf8_lossy(&first.stderr)
    );
    let once = std::fs::read_to_string(&path).unwrap();
    assert_eq!(
        once,
        "#[derive(Eq, Ord, Display)]\n\
         pub struct Point { x: i32, y: i32 }\n\
         fn main() {}\n"
    );
    let second = run_lx(&["fmt", path.to_str().unwrap()]);
    assert!(second.status.success(), "fmt 应幂等成功");
    let twice = std::fs::read_to_string(&path).unwrap();
    let _ = std::fs::remove_file(&path);
    assert_eq!(once, twice, "fmt 应幂等");
}

#[test]
fn doc_hides_derived_impls_and_strict_checks_pub_types() {
    let path = write_temp(
        "doc",
        "/// 二维点。\n\
         #[derive(Eq, Display)]\n\
         pub struct Point {\n\
             /// 横坐标。\n\
             pub x: i32,\n\
         }\n\n\
         #[derive(Eq)]\n\
         pub struct Undocumented { pub y: i32 }\n",
    );
    let out = run_lx(&["doc", path.to_str().unwrap()]);
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(
        out.status.success(),
        "stderr：{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(stdout.contains("### pub struct Point"), "stdout：{stdout}");
    assert!(stdout.contains("二维点。"), "stdout：{stdout}");
    assert!(
        !stdout.contains("impl Display") && !stdout.contains("to_string"),
        "合成 impl 不应进手册：{stdout}"
    );

    let strict = run_lx(&["doc", "--strict", path.to_str().unwrap()]);
    let _ = std::fs::remove_file(&path);
    assert_eq!(strict.status.code(), Some(0), "strict 只告警不阻断");
    let stderr = String::from_utf8_lossy(&strict.stderr).into_owned();
    assert!(
        stderr.contains("W0120") && stderr.contains("Undocumented"),
        "stderr：{stderr}"
    );
    assert!(
        !stderr.contains("Point"),
        "有文档的 Point 不应告警：{stderr}"
    );
}

#[test]
fn derive_json_unsupported_field_reports_lx0311() {
    let stderr = check_diag(
        "json-bad-field",
        "#[derive(Json)]\nstruct Bad {\n    ok: i32,\n    ch: char,\n}\nfn main() {}\n",
    );
    assert!(stderr.contains("LX0311"), "应报 LX0311：\n{stderr}");
    assert!(
        stderr.contains("char"),
        "错误应指出不支持的类型：\n{stderr}"
    );
    assert_one_error(&stderr, "Json 字段类型不支持");
}

#[test]
fn derive_json_rejects_generic_and_tuple_struct() {
    let stderr = check_diag(
        "json-generic",
        "#[derive(Json)]\nstruct Boxed<T> {\n    v: T,\n}\nfn main() {}\n",
    );
    assert!(
        stderr.contains("LX0311"),
        "泛型 struct 应报 LX0311：\n{stderr}"
    );
    let stderr = check_diag(
        "json-tuple",
        "#[derive(Json)]\nstruct Pair(i32, i32);\nfn main() {}\n",
    );
    assert!(
        stderr.contains("LX0311"),
        "元组 struct 应报 LX0311：\n{stderr}"
    );
}

#[test]
fn derive_eq_enum_is_usable_from_dependent_package() {
    let root = std::env::temp_dir().join(format!("lx-derive-pkg-{}", std::process::id()));
    let dep = root.join("depk");
    let app = root.join("appk");
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&dep).unwrap();
    std::fs::create_dir_all(&app).unwrap();
    std::fs::write(
        dep.join("lx.toml"),
        "[package]\nname = \"depk\"\nversion = \"0.1.0\"\nkind = \"lib\"\n",
    )
    .unwrap();
    std::fs::write(
        dep.join("lib.lx"),
        "#[derive(Eq)]\npub copy enum Kind {\n    A,\n    B,\n}\n",
    )
    .unwrap();
    std::fs::write(
        app.join("lx.toml"),
        format!(
            "[package]\nname = \"appk\"\nversion = \"0.1.0\"\n\n[[bin]]\nname = \"appk\"\npath = \"main.lx\"\n\n[deps]\ndepk = {{ path = \"{}\" }}\n",
            dep.display()
        ),
    )
    .unwrap();
    std::fs::write(
        app.join("main.lx"),
        "use depk::Kind\nfn main() {\n    let a = Kind::A\n    let b = Kind::B\n    println(a == b)\n    println(a != b)\n}\n",
    )
    .unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg("main.lx")
        .current_dir(&app)
        .output()
        .expect("启动 lx 失败");
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert_eq!(stdout, "false\ntrue\n");
    let _ = std::fs::remove_dir_all(&root);
}
