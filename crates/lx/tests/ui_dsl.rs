//! DSL `ui` 前缀（`docs/design/流星语言DSL设计-v1.md` 阶段 2）：
//! `ui`...`` 编译期展开为 builder 调用（子节点作构造参数）。
//!
//! 用例本体在 `tests/core/ui_dsl.lx`，走 `lx run`（用户日常路径）；
//! 本文件断言运行输出、负向错误码（`LX0346`–`LX0352` / `LX0365` 与源码定位）、跨模块解析、
//! 嵌套位置、`--emit-c` 产物（展开发生在 sema 之前），以及 `xml` 不回归。

use std::path::PathBuf;
use std::process::Command;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
}

fn tmp_file(name: &str, src: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("lx-ui-dsl-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("main.lx");
    std::fs::write(&path, src).unwrap();
    path
}

fn check_error(name: &str, src: &str, code: &str) -> String {
    let file = tmp_file(name, src);
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("check")
        .arg(&file)
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(
        !out.status.success(),
        "应当报 {code} 却通过了\nsource:\n{src}\nstderr:\n{stderr}"
    );
    assert!(
        stderr.contains(&format!("error[{code}]")),
        "期望 {code}\nsource:\n{src}\nstderr:\n{stderr}"
    );
    if let Some(dir) = file.parent() {
        let _ = std::fs::remove_dir_all(dir);
    }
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
fn ui_dsl_matches_expectation() {
    let entry = repo_root().join("tests/core/ui_dsl.lx");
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
column
8
2
a
b
8
1
button:c:2:7
button:e:2:7
v=3
true/1.5
false/0
7
none
1:2
2
5
1
t
2
true
0.5
[]
0
false
0
2
a3b
p-b:true
b:6:true
true/0
true
none
m:3
base:9:false:0.5
3:head:b
2
3:tail
row:z
row:y
root:r
42
";
    assert_eq!(stdout, want, "ui DSL 用例输出不符");
}

#[test]
fn ui_dsl_errors_have_codes_and_positions() {
    // 未知标签（小写 → 自由函数、大写 → 类型）→ LX0365
    check_error(
        "missing-fn",
        "fn main() {\n    let a = ui`<missing/>`\n}\n",
        "LX0365",
    );
    check_error(
        "missing-type",
        "fn main() {\n    let a = ui`<Missing/>`\n}\n",
        "LX0365",
    );
    // 未知属性 / 重复属性
    check_error(
        "unknown-attr",
        "fn column(gap~: i64 = 8): i64 { gap }\nfn main() {\n    let a = ui`<column nope=\"1\"/>`\n}\n",
        "LX0346",
    );
    check_error(
        "dup-attr",
        "fn column(gap~: i64 = 8): i64 { gap }\nfn main() {\n    let a = ui`<column gap=\"1\" gap=\"2\"/>`\n}\n",
        "LX0365",
    );
    // 属性字面量类型不合法
    check_error(
        "bad-int",
        "fn column(gap~: i64 = 8): i64 { gap }\nfn main() {\n    let a = ui`<column gap=\"abc\"/>`\n}\n",
        "LX0351",
    );
    check_error(
        "bad-float",
        "fn f(r~: f64 = 0.0): f64 { r }\nfn main() {\n    let a = ui`<f r=\"x\"/>`\n}\n",
        "LX0351",
    );
    check_error(
        "bad-bool",
        "fn f(b~: bool = false): bool { b }\nfn main() {\n    let a = ui`<f b=\"yes\"/>`\n}\n",
        "LX0351",
    );
    // 枚举非变体 / 带载荷变体
    check_error(
        "bad-enum",
        "enum Align { Start, Center }\nfn f(a~: Align = Align::Start): i64 { 0 }\nfn main() {\n    let a = ui`<f a=\"bogus\"/>`\n}\n",
        "LX0347",
    );
    check_error(
        "payload-enum",
        "enum E { One(i64) }\nfn f(a~: E = E::One(1)): i64 { 0 }\nfn main() {\n    let a = ui`<f a=\"one\"/>`\n}\n",
        "LX0347",
    );
    // 缺属性：带 `~` 的函数走默认值（不报错），位置形参缺属性报 LX0365
    let stderr = check_error(
        "pos-missing",
        "fn pos(a: i64, b: i64): i64 { a + b }\nfn main() {\n    let a = ui`<pos a=\"1\"/>`\n}\n",
        "LX0365",
    );
    assert!(
        stderr.contains("main.lx:3:"),
        "错误行没有映射回宿主源码：\n{stderr}"
    );
    // 没有 children 形参却给了元素子节点
    check_error(
        "no-children",
        "fn box(gap~: i64 = 1): i64 { gap }\nfn text(c~: str = \"\"): i64 { 0 }\nfn main() {\n    let a = ui`<box><text>x</text></box>`\n}\n",
        "LX0365",
    );
    // 多个元素子节点但目标没有 children 形参（含空子元素）
    check_error(
        "no-children-empty",
        "fn box(gap~: i64 = 1): i64 { gap }\nfn main() {\n    let a = ui`<box><box/></box>`\n}\n",
        "LX0365",
    );
    // 未知属性的位置映射到宿主源码列
    let stderr = check_error(
        "position",
        "fn column(gap~: i64 = 8): i64 { gap }\nfn main() {\n    let a = ui`<column\n  nope=\"1\"/>`\n}\n",
        "LX0346",
    );
    assert!(
        stderr.contains("main.lx:4:"),
        "错误行没有映射回宿主源码：\n{stderr}"
    );
}

#[test]
fn ui_dsl_diagnostics_collect_multiple_errors() {
    // 一个片段里多处错误都要报出来，而不是只报第一处
    let file = tmp_file(
        "multi",
        "fn column(gap~: i64 = 8): i64 { gap }\nfn main() {\n    let a = ui`<missing/><column nope=\"1\"/><column gap=\"x\"/>`\n    let b = ui`<column gap=\"abc\"/>`\n}\n",
    );
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("check")
        .arg(&file)
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success());
    // 未知标签仍报 LX0365；未知属性 LX0346；两处属性值非法 LX0351
    for code in ["LX0365", "LX0346", "LX0351"] {
        assert!(
            stderr.contains(&format!("error[{code}]")),
            "缺少 {code}:\n{stderr}"
        );
    }
    let count = stderr.matches("error[LX03").count();
    assert!(
        count >= 4,
        "期望至少 4 条 DSL 诊断，实际 {count}:\n{stderr}"
    );
    if let Some(dir) = file.parent() {
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[test]
fn ui_dsl_resolves_through_modules_and_use() {
    let src = r#"mod ui_kit {
    pub enum Align { Start, Center, End }
    pub struct W { tag: str }
    pub fn text(content~: str = ""): W { W { tag: content } }
    pub fn row(gap~: i64 = 8, align~: Align = Align::Start, children~: Vec<W> = Vec::new()): W {
        let mut c = 0
        for _k in children { c = c + 1 }
        W { tag: "row:" + to_string(gap) + ":" + to_string(c) }
    }
    pub fn local_page() {
        let ws = ui`<row gap="4" align="center"><text>hi</text></row>`
        println(ws[0].tag)
    }
}
use ui_kit::W
use ui_kit::row
use ui_kit::text
fn badge(label~: &str, active~: bool = false, width~: f64 = 0.0): str {
    to_string(label.len() as i64) + ":" + to_string(active) + ":" + to_string(width)
}
fn main() {
    ui_kit::local_page()
    let ws = ui`<row gap="4"><text>yo</text></row>`
    println(ws[0].tag)
    let b = ui`<badge label="ok" active="true" width="200"/>`
    println(b[0])
    let w: W = ws[0]
    println(w.tag)
}
"#;
    assert_eq!(
        run_ok("modules", src),
        "row:4:1\nrow:4:1\n2:true:200\nrow:4:1\n"
    );
}

#[test]
fn ui_dsl_expands_before_sema_in_nested_positions() {
    let src = r#"struct W { tag: str, kids: Vec<W> }
fn text(content~: str = ""): W { W { tag: content, kids: Vec::new() } }
fn column(gap~: i64 = 8, children~: Vec<W> = Vec::new()): W {
    W { tag: "c" + to_string(gap) + ":" + to_string(children.len()), kids: children }
}
fn tag_of(v: &Vec<W>): str { v[0].tag }
fn main() {
    // 函数实参、match 臂、条件表达式、闭包体里都能展开
    let mut v: Vec<W> = Vec::new()
    v.push(ui`<column gap="3"><text>a</text></column>`[0])
    let s: Vec<W> = if true { ui`<text>yes</text>` } else { ui`<text>no</text>` }
    let ready = v.len() > 0
    let w: Vec<W> = match ready { true => ui`<text>w</text>`, false => ui`<text>z</text>` }
    let f = () => { tag_of(&ui`<text>d</text>`) }
    println(v[0].tag)
    println(tag_of(&s))
    println(w[0].tag)
    println(f())
}
"#;
    assert_eq!(run_ok("nested", src), "c3:1\nyes\nw\nd\n");
}

#[test]
fn ui_dsl_accepts_struct_literal_targets() {
    // 没有 `new` 的 struct：整类型标签退化成 struct 字面量，缺字段按声明补常量；
    // 无法补常量的字段（如用户类型）报 LX0365
    let src = r#"struct Panel {
    title: str,
    gap: i64,
    active: bool,
    ratio: f64,
    list: Vec<i64>,
}
fn main() {
    let a = ui`<Panel title="t" gap="2" active="true" ratio="0.5"/>`
    println("[" + a[0].title + "]")
    println(to_string(a[0].gap))
    println(to_string(a[0].active))
    println(to_string(a[0].ratio))
    let b = ui`<Panel/>`
    println("[" + b[0].title + "]")
    println(to_string(b[0].gap))
    println(to_string(b[0].active))
    println(to_string(b[0].ratio))
    println(to_string(b[0].list.len()))
}
"#;
    assert_eq!(
        run_ok("struct-lit", src),
        "[t]\n2\ntrue\n0.5\n[]\n0\nfalse\n0\n0\n"
    );
    check_error(
        "struct-missing-field",
        "struct S { t: str }\nstruct Panel { p: S }\nfn main() {\n    let a = ui`<Panel/>`\n}\n",
        "LX0365",
    );
    check_error(
        "struct-children",
        "struct S { t: str }\nstruct Panel { p: str }\nfn main() {\n    let a = ui`<Panel><S t=\"x\"/></Panel>`\n}\n",
        "LX0365",
    );
}

#[test]
fn ui_dsl_emits_calls_not_placeholder() {
    let entry = repo_root().join("tests/core/ui_dsl.lx");
    let c_path = std::env::temp_dir().join(format!("lx-ui-dsl-{}.c", std::process::id()));
    let _ = std::fs::remove_file(&c_path);
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("build")
        .arg(&entry)
        .arg("--emit-c")
        .arg("--c")
        .arg(&c_path)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "stderr:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let c = std::fs::read_to_string(&c_path).expect("读不到 --emit-c 产物");
    let _ = std::fs::remove_file(&c_path);
    // 展开后的 builder 调用进了产物（`ui` 占位不再残留）
    assert!(
        c.contains("lx_column") && c.contains("lx_text") && c.contains("lx_button"),
        "缺少展开后的调用：{c}"
    );
    assert!(!c.contains("dsl_placeholder"), "产物里残留了 DSL 占位：{c}");
}

#[test]
fn xml_dsl_is_unaffected_by_ui() {
    // `xml` 仍要求单根，多根报 LX0363；`ui` 才接受片段
    check_error(
        "xml-multi",
        "fn main() {\n    let a = xml`<a/><b/>`\n}\n",
        "LX0363",
    );
    let out = run_ok(
        "xml-ok",
        "fn main() {\n    let a = xml`<a/>`\n    println(a.name)\n}\n",
    );
    assert_eq!(out, "a\n");
}

#[test]
fn ui_dsl_typed_attr_forms_and_spread() {
    let src = r#"struct W { kind: str, kids: Vec<W> }
struct Panel { title: str, gap: i64, active: bool, ratio: f64 }
fn text(content~: str = ""): W { W { kind: content, kids: Vec::new() } }
fn column(gap~: i64 = 8, children~: Vec<W> = Vec::new()): W {
    W { kind: "c:" + to_string(children.len()), kids: children }
}
fn bell(active~: bool? = Option::None): str {
    match active {
        Option::Some(v) => to_string(v),
        Option::None => "none"
    }
}
fn main() {
    let t = "hi"
    let n: i64 = 4
    let p = Panel { title: "base", gap: 1, active: false, ratio: 0.5 }
    // 引号内 `{expr}`、无引号 `{expr}`/`${expr}`、无值布尔属性（bool 与 Option<bool>）
    let a = ui`<Panel title="x-{t}" gap={n} active/>`
    println(a[0].title + ":" + to_string(a[0].gap) + ":" + to_string(a[0].active))
    let b = ui`<bell active/>`
    println(b[0])
    // struct 字面量 rest spread：显式属性覆盖，缺字段走 spread
    let c = ui`<Panel gap={9} ...${p}/>`
    println(c[0].title + ":" + to_string(c[0].gap) + ":" + to_string(c[0].active) + ":" + to_string(c[0].ratio))
    // 子节点 spread 与根级 spread（单 spread 根直接透传）
    let k1: Vec<W> = ui`<text>a</text><text>b</text>`
    let d = ui`<column><text>h</text>...${k1}</column>`
    println(d[0].kind + ":" + d[0].kids[0].kind + ":" + d[0].kids[2].kind)
    let k2: Vec<W> = ui`<text>a</text><text>b</text>`
    let e: Vec<W> = ui`...{k2}`
    println(to_string(e.len()))
    let k3: Vec<W> = ui`<text>a</text><text>b</text>`
    let f = ui`...${k3}<text>z</text>`
    println(to_string(f.len()) + ":" + f[2].kind)
}
"#;
    assert_eq!(
        run_ok("typed-forms", src),
        "x-hi:4:true\ntrue\nbase:9:false:0.5\nc:3:h:b\n2\n3:z\n"
    );
}

#[test]
fn ui_dsl_mut_str_binding() {
    let src = r#"struct W { n: i64, kids: Vec<W> }
fn edit(label~: &mut str, children~: Vec<W> = Vec::new()): W {
    W { n: label.len() as i64, kids: children }
}
fn main() {
    let mut s = "abcd"
    let a = ui`<edit label={s}/>`
    println(to_string(a[0].n))
}
"#;
    assert_eq!(run_ok("mut-str", src), "4\n");
}

#[test]
fn ui_dsl_dedicated_codes() {
    // 未知 `on_*` 事件属性 → LX0348；普通未知属性仍 LX0346
    let stderr = check_error(
        "unknown-on",
        "struct W { tag: str }\nfn text(c~: str = \"\"): W { W { tag: c } }\nfn main() {\n    let a = ui`<text on_click={1}/>`\n}\n",
        "LX0348",
    );
    assert!(stderr.contains("on_click"), "stderr:\n{stderr}");
    check_error(
        "unknown-field",
        "struct P { gap: i64 }\nfn main() {\n    let a = ui`<P nope=\"1\"/>`\n}\n",
        "LX0346",
    );
    // `&mut str` 属性值必须是变量或字段路径，字面量文本 → LX0352
    let stderr = check_error(
        "mut-str-literal",
        "struct W { n: i64 }\nfn edit(label~: &mut str): W { W { n: label.len() as i64 } }\nfn main() {\n    let a = ui`<edit label=\"hi there\"/>`\n}\n",
        "LX0352",
    );
    assert!(stderr.contains("&mut str"), "stderr:\n{stderr}");
    // 子节点返回类型与父 `children: Vec<T>` 的元素类型不一致 → LX0349
    check_error(
        "child-type",
        "struct A { t: str }\nstruct B { t: str }\nfn text(c~: str = \"\"): A { A { t: c } }\nfn column(children~: Vec<B> = Vec::new()): B { B { t: \"c\" } }\nfn main() {\n    let a = ui`<column><text>x</text></column>`\n}\n",
        "LX0349",
    );
    // `children` 形参不是 `Vec<T>` → LX0349
    check_error(
        "children-not-vec",
        "struct B { t: str }\nfn text(c~: str = \"\"): B { B { t: c } }\nfn column(children~: i64 = 0): B { B { t: \"c\" } }\nfn main() {\n    let a = ui`<column><text>x</text></column>`\n}\n",
        "LX0349",
    );
}

#[test]
fn ui_dsl_typed_forms_errors() {
    // 无值属性只能用于 bool / Option<bool>
    let stderr = check_error(
        "bare-int",
        "struct P { gap: i64 }\nfn main() {\n    let a = ui`<P gap/>`\n}\n",
        "LX0351",
    );
    assert!(stderr.contains("无值属性"), "stderr:\n{stderr}");
    // 属性 spread 只能出现一次
    check_error(
        "spread-twice",
        "struct P { t: str }\nfn main() {\n    let a = P { t: \"a\" }\n    let b = ui`<P t=\"b\" ...${a} ...${a}/>`\n}\n",
        "LX0365",
    );
    // 只有 struct 字面量目标支持属性 spread
    check_error(
        "spread-fn",
        "fn f(gap~: i64 = 1): i64 { gap }\nfn main() {\n    let a = ui`<f ...${1}/>`\n}\n",
        "LX0365",
    );
    // spread 语法错误 / 空插值 / `{}` 空插值 → LX0362
    check_error(
        "spread-syntax",
        "struct P { t: str }\nfn main() {\n    let a = P { t: \"a\" }\n    let b = ui`<P ...a/>`\n}\n",
        "LX0362",
    );
    check_error(
        "empty-brace",
        "fn main() {\n    let a = ui`<p label=\"{}\"/>`\n}\n",
        "LX0362",
    );
    check_error(
        "empty-brace-unquoted",
        "fn main() {\n    let a = ui`<p label={}/>`\n}\n",
        "LX0362",
    );
    // 单冒号仍按命名空间报 LX0364；非法模块路径报 LX0362
    check_error(
        "single-colon",
        "fn main() {\n    let a = ui`<a:b/>`\n}\n",
        "LX0364",
    );
    check_error(
        "bad-path",
        "fn main() {\n    let a = ui`<a::/>`\n}\n",
        "LX0362",
    );
    // 空 `ui` 片段：带类型标注或上下文时得到空 Vec，无上下文交 sema 报 LX0252
    let empty_ok = r#"struct W { tag: str }
fn text(c~: str = ""): W { W { tag: c } }
fn take(xs: Vec<W>): i64 { xs.len() as i64 }
fn main() {
    let a: Vec<W> = ui``
    println(to_string(a.len()))
    let b: Vec<str> = ui``
    println(to_string(b.len()))
    println(to_string(take(ui``)))
}
"#;
    assert_eq!(run_ok("empty-typed", empty_ok), "0\n0\n0\n");
    check_error(
        "empty-untyped",
        "fn main() {\n    let a = ui``\n}\n",
        "LX0252",
    );
    // 多个纯 spread 根且没有标签/文本锚定元素类型 → LX0365
    check_error(
        "multi-spread-root",
        "fn text(c~: str = \"\"): str { c }\nfn main() {\n    let xs = ui`<text>a</text>`\n    let y = ui`...${xs}...${xs}`\n}\n",
        "LX0365",
    );
}

#[test]
fn ui_dsl_tag_module_paths_and_dep_package() {
    // 模块路径标签（`mod::fn` / `@` 包根）与 `use` 别名
    let src = r#"struct W { tag: str }
mod kit {
    use super::W
    pub fn row(label~: str = ""): W { W { tag: "row:" + label } }
    pub fn in_mod(): str {
        let a = ui`<@root_fn tag="a"/>`
        a[0].tag
    }
    pub mod deep {
        use super::super::W
        pub fn col(): W { W { tag: "col" } }
    }
}
use kit::row as r
fn root_fn(tag~: str = ""): W { W { tag: "root:" + tag } }
fn main() {
    println(ui`<kit::row label="k"/>`[0].tag)
    println(ui`<@kit::row label="g"/>`[0].tag)
    println(ui`<kit::deep::col/>`[0].tag)
    println(ui`<@kit::deep::col/>`[0].tag)
    println(ui`<r label="u"/>`[0].tag)
    println(kit::in_mod())
}
"#;
    assert_eq!(
        run_ok("module-paths", src),
        "row:k\nrow:g\ncol\ncol\nrow:u\nroot:a\n"
    );

    // 依赖包：入口可以用 `kit::row` / `@kit::row`，依赖包内 `@row` 指自己的包根
    let dir = std::env::temp_dir().join(format!("lx-ui-dsl-{}-dep", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("app")).unwrap();
    std::fs::create_dir_all(dir.join("kit")).unwrap();
    std::fs::write(
        dir.join("app/lx.toml"),
        "[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[deps]\nkit = { path = \"../kit\", version = \"^0.1\" }\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("kit/lx.toml"),
        "[package]\nname = \"kit\"\nversion = \"0.1.0\"\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("kit/lib.lx"),
        "pub struct Card { tag: str }\npub fn row(label~: str = \"\"): Card { Card { tag: \"row:\" + label } }\npub fn inner(): str {\n    let a = ui`<@row label=\"in\"/>`\n    a[0].tag\n}\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("app/main.lx"),
        "fn main() {\n    println(ui`<kit::row label=\"a\"/>`[0].tag)\n    println(ui`<@kit::row label=\"b\"/>`[0].tag)\n    println(ui`<kit::Card tag=\"c\"/>`[0].tag)\n    println(kit::inner())\n}\n",
    )
    .unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(dir.join("app/main.lx"))
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(out.status.code(), Some(0), "stderr:\n{stderr}");
    assert_eq!(stdout, "row:a\nrow:b\nc\nrow:in\n");
}

#[test]
fn xml_stays_strict_about_ui_typed_forms() {
    // 内建 `xml` 仍是严格 XML 子集：无值属性、无引号 `{expr}`、spread 都报 LX0362
    check_error(
        "xml-bare",
        "fn main() {\n    let a = xml`<p label/>`\n}\n",
        "LX0362",
    );
    check_error(
        "xml-unquoted-brace",
        "fn main() {\n    let a = xml`<p label={1}/>`\n}\n",
        "LX0362",
    );
    check_error(
        "xml-spread",
        "fn main() {\n    let xs = Vec::new()\n    let a = xml`<p ...${xs}/>`\n}\n",
        "LX0362",
    );
}
