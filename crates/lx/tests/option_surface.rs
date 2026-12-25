//! 可选值表面语法（`docs/design/流星语言可选值设计-v1.md`）端到端回归：
//! - `T?` / `Some` / `None` 在变量、参数、返回、嵌套与 DSL 属性中的行为
//! - 旧 `Option<T>` / `Option::Some` / `Option::None` 硬切报错与改写建议
//! - `or` 表达式/块惰性、右结合、方法调用左侧与 `T?` 上下文自动提升
//! - `lx doc` 输出 `name?: T` 签名

use std::path::PathBuf;
use std::process::Command;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
}

fn tmp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("lx-optsurface-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn run_fixture(name: &str, want: &str) {
    let entry = repo_root().join("tests/core").join(name);
    assert!(entry.exists(), "找不到用例：{}", entry.display());
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&entry)
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert_eq!(stdout, want, "stderr:\n{stderr}");
}

fn run_source(name: &str, src: &str) -> String {
    let dir = tmp_dir(name);
    let file = dir.join("main.lx");
    std::fs::write(&file, src).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&file)
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        out.status.success(),
        "source:\n{src}\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    stdout
}

fn check_error(name: &str, src: &str, code: &str) -> String {
    let dir = tmp_dir(name);
    let file = dir.join("main.lx");
    std::fs::write(&file, src).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("check")
        .arg(&file)
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        !out.status.success(),
        "应当报 {code} 却通过了\nsource:\n{src}\nstderr:\n{stderr}"
    );
    assert!(
        stderr.contains(&format!("error[{code}]")),
        "期望 {code}\nsource:\n{src}\nstderr:\n{stderr}"
    );
    stderr
}

#[test]
fn optional_syntax_fixture_runs() {
    run_fixture(
        "optional_syntax.lx",
        "7\n9\n5\n8\n3\n-1\n3\n5\n6\n5\n100\ntrue\n",
    );
}

#[test]
fn optional_params_fixture_runs() {
    run_fixture(
        "optional_params.lx",
        "world:none:-1\nworld:hi:-1\nlx:none:3\nlx:yo:4\nlx:none:-1\nunset\nyes\nno\nunset\nempty\nok\n",
    );
}

#[test]
fn optional_return_fixture_runs() {
    run_fixture(
        "optional_return.lx",
        "7\n9\n3\n4\n16\n-1\n14\n-1\n1\n0\n50\n1\n1\n12\n13\n",
    );
}

#[test]
fn optional_nested_fixture_runs() {
    run_fixture(
        "optional_nested.lx",
        "some:7\ninner-none\nnone\nsome:5\ninner-none\nnone\n8\ntrue\n",
    );
}

#[test]
fn legacy_option_forms_are_errors_with_suggestions() {
    let e = check_error(
        "old-type",
        "fn main() {\n    let x: Option<i32> = Some(1)\n    println(x or 0)\n}\n",
        "LX0225",
    );
    assert!(e.contains("`i32?`"), "stderr:\n{e}");
    assert!(e.contains("`(T?)?`"), "stderr:\n{e}");

    let e = check_error(
        "old-some",
        "fn main() {\n    let x: i32? = Option::Some(1)\n    println(x or 0)\n}\n",
        "LX0233",
    );
    assert!(e.contains("请直接写 `Some(...)`"), "stderr:\n{e}");

    let e = check_error(
        "old-none",
        "fn main() {\n    let x: i32? = Option::None\n    println(x or 0)\n}\n",
        "LX0233",
    );
    assert!(e.contains("请直接写 `None`"), "stderr:\n{e}");

    let e = check_error(
        "old-use",
        "use Option::Some\nfn main() { println(\"x\") }\n",
        "LX0233",
    );
    assert!(e.contains("无需 `use`"), "stderr:\n{e}");

    let e = check_error(
        "old-pat",
        "fn main() {\n    let x: i32? = Some(1)\n    match x {\n        Option::Some(v) => println(v),\n        Option::None => println(0),\n    }\n}\n",
        "LX0233",
    );
    assert!(e.contains("Option::Some"), "stderr:\n{e}");
}

#[test]
fn optional_param_diagnostics() {
    let e = check_error(
        "param-default",
        "fn f(x?: i32 = 1): i32 { return x or 0 }\nfn main() { println(f()) }\n",
        "LX0333",
    );
    assert!(e.contains("不能带默认值"), "stderr:\n{e}");

    let e = check_error(
        "param-positional",
        "fn f(x?: i32): i32 { return x or 0 }\nfn main() { println(f(1)) }\n",
        "LX0344",
    );
    assert!(e.contains("`?`") && e.contains("x = 值"), "stderr:\n{e}");

    let e = check_error(
        "nested-lift",
        "fn main() {\n    let x: (i32?)? = 5\n    println(to_string(x.is_some()))\n}\n",
        "LX0211",
    );
    assert!(e.contains("Some(...)"), "stderr:\n{e}");

    let e = check_error(
        "none-untyped",
        "fn main() {\n    let x = None\n    println(to_string(x.is_none()))\n}\n",
        "LX0252",
    );
    assert!(e.contains("let x: i32? = None"), "stderr:\n{e}");
}

#[test]
fn or_combines_with_optional_lift_and_zero_arg_defaults() {
    let src = r#"fn pass_through(note?: str): str? {
    return note
}
fn main() {
    println(pass_through() or "empty")
    println(pass_through(note = "ok") or "empty")
    let s: str? = pass_through() or "empty"
    println(s or "bad")
    let t: str? = pass_through(note = "ok") or "empty"
    println(t or "bad")
    let v: Vec<i32> = Vec::new()
    let mut w: Vec<i32> = Vec::new()
    w.push(4)
    let mut z: Vec<i32> = Vec::new()
    println(v.first() or -1)
    println(z.pop() or -2)
    println(w.pop() or -3)
}
"#;
    assert_eq!(
        run_source("or-lift", src),
        "empty\nok\nempty\nok\n-1\n-2\n4\n"
    );
}

#[test]
fn dsl_optional_attr_accepts_none_lift_and_omission() {
    let src = r#"struct W { tag: str, kids: Vec<W> }
struct Panel { title: str, bg: str?, kids: Vec<W> }
fn swatch(bg?: str, children~: Vec<W> = Vec::new()): W {
    W { tag: (bg or "none"), kids: children }
}
fn main() {
    let red: str? = Some("red")
    let none: str? = None
    println((ui`<swatch bg="${red}"/>`)[0].tag)
    println((ui`<swatch bg="${none}"/>`)[0].tag)
    println((ui`<swatch bg="blue"/>`)[0].tag)
    println((ui`<swatch/>`)[0].tag)
    let red2: str? = Some("red")
    let a = ui`<Panel title="x" bg="${red2}"/>`
    println(a[0].title + ":" + (a[0].bg or "none"))
    let b = ui`<Panel title="y"/>`
    println(b[0].title + ":" + (b[0].bg or "none"))
}
"#;
    assert_eq!(
        run_source("dsl-opt", src),
        "red\nnone\nblue\nnone\nx:red\ny:none\n"
    );
}

#[test]
fn lx_doc_renders_optional_param_signature() {
    let dir = tmp_dir("doc");
    let pkg = dir.join("pkg");
    std::fs::create_dir_all(&pkg).unwrap();
    std::fs::write(
        pkg.join("lx.toml"),
        "[package]\nname = \"docopt\"\nversion = \"0.1.0\"\nkind = \"lib\"\n",
    )
    .unwrap();
    std::fs::write(
        pkg.join("lib.lx"),
        "pub fn greet(name~: str = \"world\", note?: str, level?: i32): str? {\n    return note\n}\n",
    )
    .unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("doc")
        .arg(&pkg)
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert!(
        stdout.contains("greet(name~: str = \"world\", note?: str, level?: i32): str?"),
        "stdout:\n{stdout}"
    );
}
