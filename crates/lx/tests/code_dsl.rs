//! 内建 `code` DSL 与 `base = "code"` 配置：原始反引号围栏、内嵌 lx 语法检查、
//! 字符串去缩进产出、`lx fmt` 递归格式化与配置校验。

use std::path::{Path, PathBuf};
use std::process::Command;

fn tmp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("lx-code-dsl-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn write_case(name: &str, cfg: Option<&str>, src: &str) -> PathBuf {
    let dir = tmp_dir(name);
    if let Some(c) = cfg {
        std::fs::write(dir.join("lx.dsl.toml"), c).unwrap();
    }
    let path = dir.join("main.lx");
    std::fs::write(&path, src).unwrap();
    path
}

fn run_check(path: &Path) -> (bool, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("check")
        .arg(path)
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    let dir = path.parent().unwrap().to_path_buf();
    let _ = std::fs::remove_dir_all(&dir);
    (out.status.success(), stderr)
}

fn check_error(name: &str, cfg: Option<&str>, src: &str, code: &str) -> String {
    let path = write_case(name, cfg, src);
    let (ok, stderr) = run_check(&path);
    assert!(
        !ok,
        "应当报 {code} 却通过了\nsource:\n{src}\nstderr:\n{stderr}"
    );
    assert!(
        stderr.contains(&format!("error[{code}]")),
        "期望 {code}\nstderr:\n{stderr}"
    );
    stderr
}

fn check_ok(name: &str, cfg: Option<&str>, src: &str) {
    let path = write_case(name, cfg, src);
    let (ok, stderr) = run_check(&path);
    assert!(ok, "应当通过却失败\nsource:\n{src}\nstderr:\n{stderr}");
}

fn run_ok(name: &str, cfg: Option<&str>, src: &str) -> String {
    let path = write_case(name, cfg, src);
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&path)
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    let _ = std::fs::remove_dir_all(path.parent().unwrap());
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    stdout
}

fn fmt_file(name: &str, cfg: Option<&str>, src: &str) -> String {
    let path = write_case(name, cfg, src);
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("fmt")
        .arg(&path)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "fmt 失败: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let text = std::fs::read_to_string(&path).unwrap();
    let _ = std::fs::remove_dir_all(path.parent().unwrap());
    text
}

#[test]
fn builtin_code_dsl_checks_lx_and_yields_dedented_text() {
    let src = r#"fn main() {
    let s = code```
        fn demo(): i32 {
            return 1 + 2
        }
    ```
    println(s)
}
"#;
    check_ok("builtin_ok", None, src);
    let out = run_ok("builtin_run", None, src);
    assert_eq!(out, "fn demo(): i32 {\n    return 1 + 2\n}\n");
}

#[test]
fn code_dsl_syntax_error_maps_to_outer_file_position() {
    let src = r#"fn main() {
    let s = code```
fn demo(: i32 {
    return 1
}
```
    println(s)
}
"#;
    let stderr = check_error("syntax_err", None, src, "LX1001");
    assert!(
        stderr.contains(":3:9"),
        "错误应定位到外层文件第 3 行第 9 列：\n{stderr}"
    );
}

#[test]
fn code_dsl_requires_raw_fence() {
    let src = "fn main() {\n    let s = code`fn x(): i32 { 1 }`\n    println(s)\n}\n";
    check_error("single_fence", None, src, "LX0362");
}

#[test]
fn code_dsl_preserves_nested_backticks_and_interpolation_text() {
    let src = r#"fn helper(name: str): str { return name }

fn main() {
    let s = code```
fn foo(name: str): str {
    let x = ui`<text>${name}</text>`
    let y = "`${helper(name)}`"
    return y
}
```
    println(s)
}
"#;
    check_ok("nested_ok", None, src);
    let out = run_ok("nested_run", None, src);
    assert!(out.contains("ui`<text>${name}</text>`"), "{out}");
    assert!(out.contains(r#""`${helper(name)}`""#), "{out}");
}

#[test]
fn fmt_formats_code_dsl_body_and_is_idempotent() {
    let src = r#"fn main() {
    let s = code```
  fn demo( a:i32,b:i32 ):i32{
return a+b
}
```
    println(s)
}
"#;
    let first = fmt_file("fmt_once", None, src);
    assert!(
        first.contains("        fn demo(a: i32, b: i32): i32 {\n"),
        "{first}"
    );
    assert!(
        first.contains("            return a + b\n        }\n"),
        "{first}"
    );
    assert!(first.contains("    ```\n"), "{first}");
    let second = fmt_file("fmt_twice", None, &first);
    assert_eq!(first, second, "lx fmt 对 code 块应幂等");
    let out = run_ok("fmt_run", None, &first);
    assert_eq!(out, "fn demo(a: i32, b: i32): i32 {\n    return a + b\n}\n");
}

#[test]
fn fmt_code_block_with_nested_ui_spread_is_idempotent() {
    let src = r#"fn main() {
    let s = code```
fn demo(): Widget {
    return single(ui`
        <column>
            ...${[a()]}
        </column>
    `)
}
```
    println(s)
}
"#;
    let first = fmt_file("fmt_spread_once", None, src);
    let second = fmt_file("fmt_spread_twice", None, &first);
    assert_eq!(
        first, second,
        "嵌套 ui 模板的 code 块格式化应幂等：\n{first}"
    );
}

#[test]
fn custom_code_dsl_inherits_code_base() {
    let cfg = r#"[[dsl]]
prefix = "snip"
base = "code"
language = "lx"
"#;
    let src = r#"fn main() {
    let s = snip```
fn square(x: i32): i32 {
    return x * x
}
```
    println(s)
}
"#;
    check_ok("custom_ok", Some(cfg), src);
    let out = run_ok("custom_run", Some(cfg), src);
    assert_eq!(out, "fn square(x: i32): i32 {\n    return x * x\n}\n");
}

#[test]
fn code_dsl_config_rejects_unknown_language_and_bad_fields() {
    check_error(
        "bad_lang",
        Some("[[dsl]]\nprefix = \"p\"\nbase = \"code\"\nlanguage = \"python\"\n"),
        "fn main() { println(1) }\n",
        "LX0366",
    );
    check_error(
        "lang_on_str",
        Some("[[dsl]]\nprefix = \"p\"\nbase = \"str\"\nlanguage = \"lx\"\n"),
        "fn main() { println(1) }\n",
        "LX0366",
    );
    check_error(
        "fragment_code",
        Some("[[dsl]]\nprefix = \"p\"\nbase = \"code\"\nroots = \"fragment\"\n"),
        "fn main() { println(1) }\n",
        "LX0366",
    );
    check_error(
        "text_render_code",
        Some("[[dsl]]\nprefix = \"p\"\nbase = \"code\"\ntext_render = \"text\"\n"),
        "fn main() { println(1) }\n",
        "LX0366",
    );
}

#[test]
fn raw_fence_rejected_for_non_code_bases() {
    let src = "fn main() {\n    let s = ui```<text>hi</text>```\n    println(s)\n}\n";
    check_error("ui_raw", None, src, "LX0362");
    check_error(
        "unclosed",
        None,
        "fn main() {\n    let s = code```\nfn x() {}\n",
        "LX0003",
    );
}
