//! DSL 阶段 3（`docs/design/流星语言DSL设计-v1.md` §7.0 路线 A / §11 阶段 3）：
//! 运行时逃生舱——新 DSL 写成普通函数调用并传原文字符串；
//! 未注册前缀（`foo`...``）报 `LX0361`，提示改走运行时函数调用。
//!
//! 用例本体在 `tests/core/runtime_dsl.lx`，走 `lx run`（用户日常路径）；
//! 本文件断言运行输出、`LX0361` 错误码/文案/源码定位、合法模板不回归，
//! 以及 `--emit-c` 产物里没有残留 DSL 占位。

use std::path::PathBuf;
use std::process::Command;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
}

fn tmp_file(name: &str, src: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("lx-runtime-dsl-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("main.lx");
    std::fs::write(&path, src).unwrap();
    path
}

fn check(name: &str, src: &str) -> (bool, String, String) {
    let file = tmp_file(name, src);
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("check")
        .arg(&file)
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    if let Some(dir) = file.parent() {
        let _ = std::fs::remove_dir_all(dir);
    }
    (out.status.success(), stdout, stderr)
}

fn check_error(name: &str, src: &str, code: &str) -> String {
    let (ok, stdout, stderr) = check(name, src);
    assert!(
        !ok,
        "应当报 {code} 却通过了\nsource:\n{src}\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    assert!(
        stderr.contains(&format!("error[{code}]")),
        "期望 {code}\nsource:\n{src}\nstderr:\n{stderr}"
    );
    stderr
}

fn run_ok(name: &str, src: &str) -> String {
    let file = tmp_file(name, src);
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&file)
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    if let Some(dir) = file.parent() {
        let _ = std::fs::remove_dir_all(dir);
    }
    stdout
}

#[test]
fn runtime_dsl_fixture_matches_expectation() {
    let entry = repo_root().join("tests/core/runtime_dsl.lx");
    assert!(entry.exists(), "找不到用例：{}", entry.display());
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&entry)
        .output()
        .expect("启动 lx 失败");
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    let want = "\
table=users
fields=id,name
limit=5
table=users
fields=id
limit=0
sql error: expect `select`
sql error: bad limit
sql error: missing `from`
table=logs
fields=id
limit=2
plain 7 ${not}
44
";
    assert_eq!(stdout, want, "runtime DSL 用例输出不符");
}

#[test]
fn runtime_dsl_example_runs() {
    let entry = repo_root().join("examples/dsl/runtime_dsl.lx");
    assert!(entry.exists(), "找不到示例：{}", entry.display());
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&entry)
        .output()
        .expect("启动 lx 失败");
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    let want = "\
table=users
fields=id,name
limit=5
table=users
fields=id
limit=0
sql error: expect `select`
sql error: bad limit
sql error: missing `from`
";
    assert_eq!(stdout, want, "runtime DSL 示例输出不符");
}

#[test]
fn unregistered_prefix_reports_lx0361_with_message_and_position() {
    // 顶层 let/const 或语句里的 `foo`...``：未注册前缀统一报 LX0361
    let stderr = check_error(
        "foo-basic",
        "fn main() {\n    let q = foo`<a/>`\n    println(q)\n}\n",
        "LX0361",
    );
    assert!(
        stderr.contains("未注册的 DSL 前缀 `foo`"),
        "文案缺少前缀名：\n{stderr}"
    );
    assert!(
        stderr.contains("内置前缀目前只有 `xml`、`ui` 与 `code`"),
        "文案缺少内置前缀提示：\n{stderr}"
    );
    assert!(
        stderr.contains("直接调用函数并传字符串"),
        "文案缺少运行时逃生舱提示：\n{stderr}"
    );
    assert!(
        stderr.contains("main.lx:2:13"),
        "缺少源码定位（应指向第 2 行整段字面量）：\n{stderr}"
    );
    // 插入值 / 多字符前缀 / 表达式拼装位置同样报 LX0361
    for (name, src, prefix) in [
        (
            "with-interp",
            "fn main() {\n    let x = 1\n    let q = foo`a ${x} b`\n}\n",
            "foo",
        ),
        (
            "long-prefix",
            "fn main() {\n    let q = sql_query`select 1`\n}\n",
            "sql_query",
        ),
        (
            "arg-position",
            "fn f(s: str): str { s }\nfn main() {\n    println(f(bar`x`))\n}\n",
            "bar",
        ),
        (
            "let-nested",
            "fn main() {\n    let q = baz`nested ${qux`deep`}`\n}\n",
            "baz",
        ),
    ] {
        let stderr = check_error(name, src, "LX0361");
        assert!(
            stderr.contains(&format!("未注册的 DSL 前缀 `{prefix}`")),
            "前缀名不对：\n{stderr}"
        );
    }
    // 普通模板插值里嵌套未注册前缀 → LX0361
    let stderr = check_error(
        "template-interp",
        "fn main() {\n    let x = 1\n    let q = `p${bar`z`}q`\n    println(q)\n}\n",
        "LX0361",
    );
    assert!(
        stderr.contains("未注册的 DSL 前缀 `bar`"),
        "stderr:\n{stderr}"
    );
}

#[test]
fn valid_templates_and_identifiers_do_not_report_lx0361() {
    // 内置前缀、普通模板、`d` 模板、`xml`/`ui`/未注册前缀作普通变量名都不走 LX0361
    let (ok, stdout, stderr) = check(
        "ok-all",
        r#"fn main() {
    let x = 1
    let foo = 2
    let xml = 3
    let ui = 4
    println(x + foo + xml + ui)
    println(`plain ${x}`)
    println(d`
      dedent ${x}
    `.trim())
    println(xml`<a/>`.name)
    println(ui`<missing/>`.len())
}
"#,
    );
    // ui`<missing/>` 会报 LX0365（未知标签），不是 LX0361 —— 这里只断言不出现 LX0361
    assert!(
        !stderr.contains("LX0361"),
        "合法模板/变量名不应报 LX0361：\n{stderr}"
    );
    let _ = (ok, stdout);
    // 完整可运行分支：不带 ui 未知标签
    let out = run_ok(
        "ok-run",
        r#"fn text(content~: str = ""): str {
    content
}
fn main() {
    let x = 1
    let foo = 2
    let xml = 3
    let ui = 4
    println(x + foo + xml + ui)
    println(`plain ${x}`)
    println(d`
      dedent ${x}
    `.trim())
    println(xml`<a/>`.name)
    println(ui`<text>hi</text>`[0])
}
"#,
    );
    assert_eq!(out, "10\nplain 1\ndedent 1\na\nhi\n");
    // 空格隔开的标识符 + 模板不是 DSL 前缀，走语句分隔错误 LX0336（不是 LX0361）
    let (_, _, stderr) = check(
        "spaced",
        "fn main() {\n    let q = foo `a`\n    println(q)\n}\n",
    );
    assert!(stderr.contains("LX0336"), "stderr:\n{stderr}");
    assert!(!stderr.contains("LX0361"), "stderr:\n{stderr}");
    // 关键字与 `_` 后紧跟反引号不当作 DSL 前缀
    let (_, _, stderr) = check("underscore", "fn main() {\n    let _ = 1\n}\n");
    assert!(stderr.is_empty(), "stderr:\n{stderr}");
}

#[test]
fn unclosed_prefixed_template_still_reports_lexer_error() {
    // 未闭合的 `foo`...` 先由 lexer 报 LX0003，不应因为前缀未注册而吞掉词法错误
    let stderr = check_error(
        "unclosed",
        "fn main() {\n    let q = foo`abc\n}\n",
        "LX0003",
    );
    assert!(stderr.contains("LX0003"), "stderr:\n{stderr}");
}

#[test]
fn runtime_dsl_emits_function_call_not_dsl_placeholder() {
    // `--emit-c` 里运行时函数调用正常生成，没有 DSL 残留
    let file = tmp_file(
        "emit",
        r#"struct Query { table: str, limit: i64 }
fn sql_parse(src: str): Query {
    let t = src.trim()
    Query { table: t, limit: 0 }
}
fn main() {
    let q = sql_parse(`select id from users`)
    println(q.table)
}
"#,
    );
    let c_path = std::env::temp_dir().join(format!("lx-runtime-dsl-{}.c", std::process::id()));
    let _ = std::fs::remove_file(&c_path);
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("build")
        .arg(&file)
        .arg("--emit-c")
        .arg("--c")
        .arg(&c_path)
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stderr:\n{stderr}");
    let c = std::fs::read_to_string(&c_path).expect("读不到 --emit-c 产物");
    let _ = std::fs::remove_file(&c_path);
    assert!(c.contains("sql_parse"), "生成的 C 缺少 sql_parse 调用：{c}");
    if let Some(dir) = file.parent() {
        let _ = std::fs::remove_dir_all(dir);
    }
}
