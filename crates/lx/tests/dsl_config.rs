//! `lx.dsl.toml` 配置驱动自定义 DSL（设计稿 §7.4）：
//! 正例（str/xml 基座、render、text_render、fragment、跨模块/use、LSP 补全）
//! 与大量反面用例（配置语法/字段校验、XML 语法、节点白名单、子标签返回类型检查、
//! 类型别名/泛型跳过交 sema 兜底）。

use std::path::{Path, PathBuf};
use std::process::Command;

fn tmp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("lx-dsl-cfg-{}-{name}", std::process::id()));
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
        "应当报 {code} 却通过了\ncfg: {cfg:?}\nsource:\n{src}\nstderr:\n{stderr}"
    );
    assert!(
        stderr.contains(&format!("error[{code}]")),
        "期望 {code}\ncfg: {cfg:?}\nsource:\n{src}\nstderr:\n{stderr}"
    );
    stderr
}

fn check_ok(name: &str, cfg: Option<&str>, src: &str) {
    let path = write_case(name, cfg, src);
    let (ok, stderr) = run_check(&path);
    assert!(
        ok,
        "应当通过却失败了\ncfg: {cfg:?}\nsource:\n{src}\nstderr:\n{stderr}"
    );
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
    let dir = path.parent().unwrap().to_path_buf();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    stdout
}

const STR_CFG: &str = r#"
[[dsl]]
prefix = "sql"
base = "str"
"#;

const STR_RENDER_CFG: &str = r#"
[[dsl]]
prefix = "sql"
base = "str"
render = "sql_parse"
"#;

const FORM_CFG: &str = r#"
[[dsl]]
prefix = "form"
base = "xml"
text_render = "text"

[[dsl.node]]
tag = "Form"
render = "form_new"

[[dsl.node]]
tag = "FormItem"
render = "item_new"
"#;

const FRAGMENT_CFG: &str = r#"
[[dsl]]
prefix = "frag"
base = "xml"
roots = "fragment"
text_render = "text"

[[dsl.node]]
tag = "A"
render = "a_new"

[[dsl.node]]
tag = "B"
render = "b_new"
"#;

const FORM_PRELUDE: &str = r#"
struct Node { tag: str, kids: Vec<Node> }
fn text(content~: str = ""): Node { Node { tag: content, kids: Vec::new() } }
fn form_new(children~: Vec<Node> = Vec::new()): Node { Node { tag: "form", kids: children } }
fn item_new(label~: str = "", children~: Vec<Node> = Vec::new()): Node {
    Node { tag: "item:" + label, kids: children }
}
"#;

// ---------------------------------------------------------------------------
// 正例
// ---------------------------------------------------------------------------

#[test]
fn str_base_concatenates_template_text_and_keeps_escapes() {
    let src = r#"
fn main() {
    let n = 3
    let a = sql`select ${n + 1} from t`
    println(a)
    let b = sql`a \` b \$ c \\ d \q`
    println(b)
    let c = sql``
    println("[" + c + "]")
}
"#;
    assert_eq!(
        run_ok("str-basic", Some(STR_CFG), src),
        "select 4 from t\na ` b $ c \\ d \\q\n[]\n"
    );
}

#[test]
fn str_base_render_wraps_concatenated_string() {
    let src = r#"
fn sql_parse(s: str): str { "SQL(" + s + ")" }
fn main() {
    println(sql`select 1`)
    println(sql`select ${2}`)
}
"#;
    assert_eq!(
        run_ok("str-render", Some(STR_RENDER_CFG), src),
        "SQL(select 1)\nSQL(select 2)\n"
    );
}

const STR_FRAG_CFG: &str = r#"
[[dsl]]
prefix = "sql"
base = "str"
roots = "fragment"
sep = ";"
"#;

const STR_FRAG_RENDER_CFG: &str = r#"
[[dsl]]
prefix = "sql"
base = "str"
roots = "fragment"
sep = ";"
render = "sql_parse"
"#;

#[test]
fn str_fragment_splits_top_level_and_skips_empty_segments() {
    let src = r#"
fn main() {
    let n = 1
    let xs = sql`a${n}; b \; c ; ${"x;y"}; ; `
    println(xs.len())
    for x in xs { println("[" + x + "]") }
}
"#;
    assert_eq!(
        run_ok("str-frag", Some(STR_FRAG_CFG), src),
        "3\n[a1]\n[b ; c]\n[x;y]\n"
    );
}

#[test]
fn str_fragment_render_runs_per_segment() {
    let src = r#"
fn sql_parse(s: str): str { "SQL(" + s + ")" }
fn main() {
    let xs = sql`select 1; select ${2}`
    for x in xs { println(x) }
}
"#;
    assert_eq!(
        run_ok("str-frag-render", Some(STR_FRAG_RENDER_CFG), src),
        "SQL(select 1)\nSQL(select 2)\n"
    );
}

#[test]
fn xml_base_expands_tags_through_node_table() {
    let src = r#"
struct Node { tag: str, kids: Vec<Node> }
fn text(content~: str = ""): Node { Node { tag: content, kids: Vec::new() } }
fn form_new(children~: Vec<Node> = Vec::new()): Node { Node { tag: "form", kids: children } }
fn item_new(label~: str = "", children~: Vec<Node> = Vec::new()): Node {
    Node { tag: "item:" + label, kids: children }
}
fn main() {
    let f = form`<Form><FormItem label="a"><FormItem label="b"/></FormItem>text</Form>`
    println(f.tag)
    for k in f.kids {
        println(k.tag)
        for kk in k.kids {
            println("  " + kk.tag)
        }
    }
    let g = form`<Form/>`
    println(g.kids.len())
}
"#;
    assert_eq!(
        run_ok("xml-basic", Some(FORM_CFG), src),
        "form\nitem:a\n  item:b\ntext\n0\n"
    );
}

#[test]
fn xml_base_supports_custom_text_render_and_type_new() {
    let cfg = r#"
[[dsl]]
prefix = "form"
base = "xml"
text_render = "txt"

[[dsl.node]]
tag = "Form"
render = "Node::new"

[[dsl.node]]
tag = "Input"
render = "input"
"#;
    let src = r#"
struct Node { tag: str, kids: Vec<Node> }
impl Node {
    fn new(children~: Vec<Node> = Vec::new()): Node { Node { tag: "form", kids: children } }
}
fn txt(content~: str = ""): Node { Node { tag: "t:" + content, kids: Vec::new() } }
fn input(name~: str = "", children~: Vec<Node> = Vec::new()): Node {
    Node { tag: "in:" + name, kids: children }
}
fn main() {
    let f = form`<Form><Input name="x">hello</Input></Form>`
    println(f.tag + "/" + to_string(f.kids.len()))
    println(f.kids[0].tag)
    println(f.kids[0].kids[0].tag)
}
"#;
    assert_eq!(run_ok("xml-new", Some(cfg), src), "form/1\nin:x\nt:hello\n");
}

#[test]
fn xml_base_fragment_allows_multiple_roots_and_root_text() {
    let src = r#"
struct Node { tag: str, kids: Vec<Node> }
fn text(content~: str = ""): Node { Node { tag: content, kids: Vec::new() } }
fn a_new(): Node { Node { tag: "a", kids: Vec::new() } }
fn b_new(): Node { Node { tag: "b", kids: Vec::new() } }
fn main() {
    let v = frag`<A/><B/>root`
    println(to_string(v.len()))
    println(v[0].tag)
    println(v[1].tag)
    println(v[2].tag)
}
"#;
    assert_eq!(
        run_ok("fragment-ok", Some(FRAGMENT_CFG), src),
        "3\na\nb\nroot\n"
    );
}

#[test]
fn xml_base_default_text_render_is_text() {
    let cfg = r#"
[[dsl]]
prefix = "form"
base = "xml"

[[dsl.node]]
tag = "Form"
render = "form_new"
"#;
    let src = r#"
struct Node { tag: str, kids: Vec<Node> }
fn text(content~: str = ""): Node { Node { tag: content, kids: Vec::new() } }
fn form_new(children~: Vec<Node> = Vec::new()): Node { Node { tag: "form", kids: children } }
fn main() {
    let f = form`<Form>hi</Form>`
    println(f.kids[0].tag)
}
"#;
    assert_eq!(run_ok("xml-default-text", Some(cfg), src), "hi\n");
}

#[test]
fn xml_base_resolves_render_through_modules_and_use() {
    let cfg = r#"
[[dsl]]
prefix = "kit"
base = "xml"
[[dsl.node]]
tag = "Box"
render = "kit_ui::box_new"
[[dsl.node]]
tag = "Label"
render = "kit_ui::label_new"
"#;
    let src = r#"
mod kit_ui {
    pub struct W { tag: str, kids: Vec<W> }
    pub fn box_new(children~: Vec<W> = Vec::new()): W { W { tag: "box", kids: children } }
    pub fn label_new(text~: str = ""): W { W { tag: "L:" + text, kids: Vec::new() } }
}
use kit_ui::W
fn main() {
    let w = kit`<Box><Label text="x"/></Box>`
    println(w.tag)
    println(w.kids[0].tag)
}
"#;
    assert_eq!(run_ok("xml-modules", Some(cfg), src), "box\nL:x\n");
}

#[test]
fn xml_base_diagnostics_collect_multiple_errors() {
    let src = r#"
struct Node { tag: str, kids: Vec<Node> }
fn text(content~: str = ""): Node { Node { tag: content, kids: Vec::new() } }
fn form_new(children~: Vec<Node> = Vec::new()): Node { Node { tag: "form", kids: children } }
fn item_new(label~: str = ""): Node { Node { tag: "item", kids: Vec::new() } }
fn main() {
    let a = form`<Form><Bad/><FormItem nope="1"/><Missing/></Form>`
}
"#;
    // 未登记标签/找不到符号仍 LX0365；未知属性 LX0346；三处都要报出来
    let stderr = check_error("xml-multi-errs", Some(FORM_CFG), src, "LX0365");
    assert!(
        stderr.contains("error[LX0346]"),
        "未知属性应报 LX0346:\n{stderr}"
    );
    let n = stderr.matches("error[LX03").count();
    assert!(n >= 3, "期望至少 3 条 DSL 诊断，实际 {n}:\n{stderr}");
}

#[test]
fn package_scope_does_not_leak_config_to_siblings() {
    // 包根的 lx.dsl.toml 只作用于入口与同包文件；删掉配置后同一前缀报 LX0361
    check_error(
        "no-config",
        None,
        "fn main() {\n    let a = sql`x`\n}\n",
        "LX0361",
    );
    let stderr = check_error(
        "unregistered-msg",
        None,
        "fn main() {\n    let a = foo`x`\n}\n",
        "LX0361",
    );
    assert!(
        stderr.contains("未注册的 DSL 前缀 `foo`"),
        "缺前缀名：\n{stderr}"
    );
    assert!(
        stderr.contains("内置前缀目前只有 `xml` 与 `ui`"),
        "缺内置前缀提示：\n{stderr}"
    );
    assert!(
        stderr.contains("lx.dsl.toml"),
        "应提示用 lx.dsl.toml 注册：\n{stderr}"
    );
}

// ---------------------------------------------------------------------------
// 反面：配置本身不合法（LX0366 / LX0360）
// ---------------------------------------------------------------------------

#[test]
fn config_toml_shape_errors() {
    // 未闭合字符串
    check_error(
        "cfg-unclosed-str",
        Some("[[dsl]]\nprefix = \"sql\nbase = \"str\"\n"),
        "fn main() {}",
        "LX0366",
    );
    // 非法转义
    check_error(
        "cfg-bad-escape",
        Some("[[dsl]]\nprefix = \"a\\q\"\nbase = \"str\"\n"),
        "fn main() {}",
        "LX0366",
    );
    // 缺 `=`
    check_error(
        "cfg-no-eq",
        Some("[[dsl]]\nprefix \"sql\"\nbase = \"str\"\n"),
        "fn main() {}",
        "LX0366",
    );
    // 非字符串值
    check_error(
        "cfg-non-string",
        Some("[[dsl]]\nprefix = 123\nbase = \"str\"\n"),
        "fn main() {}",
        "LX0366",
    );
    // 顶层键值不在任何节里
    check_error(
        "cfg-top-kv",
        Some("prefix = \"sql\"\n"),
        "fn main() {}",
        "LX0366",
    );
    // 未知节
    check_error(
        "cfg-unknown-section",
        Some("[[meta]]\nname = \"x\"\n"),
        "fn main() {}",
        "LX0366",
    );
    // 未知字段
    check_error(
        "cfg-unknown-key",
        Some("[[dsl]]\nprefix = \"sql\"\nbase = \"str\"\nparent = \"x\"\n"),
        "fn main() {}",
        "LX0366",
    );
    // 同一节重复键
    check_error(
        "cfg-dup-key",
        Some("[[dsl]]\nprefix = \"sql\"\nbase = \"str\"\nbase = \"str\"\n"),
        "fn main() {}",
        "LX0366",
    );
    // 值后多余内容
    check_error(
        "cfg-trailing",
        Some("[[dsl]]\nprefix = \"sql\" base = \"str\"\n"),
        "fn main() {}",
        "LX0366",
    );
}

#[test]
fn config_missing_or_bad_fields() {
    check_error(
        "cfg-no-prefix",
        Some("[[dsl]]\nbase = \"str\"\n"),
        "fn main() {}",
        "LX0366",
    );
    check_error(
        "cfg-no-base",
        Some("[[dsl]]\nprefix = \"sql\"\n"),
        "fn main() {}",
        "LX0366",
    );
    check_error(
        "cfg-bad-base",
        Some("[[dsl]]\nprefix = \"sql\"\nbase = \"json\"\n"),
        "fn main() {}",
        "LX0366",
    );
    check_error(
        "cfg-bad-roots",
        Some(
            "[[dsl]]\nprefix = \"f\"\nbase = \"xml\"\nroots = \"many\"\n[[dsl.node]]\ntag = \"A\"\nrender = \"a\"\n",
        ),
        "fn main() {}",
        "LX0366",
    );
    check_ok(
        "cfg-str-roots-single",
        Some("[[dsl]]\nprefix = \"sql\"\nbase = \"str\"\nroots = \"single\"\n"),
        "fn main() {}",
    );
    check_error(
        "cfg-str-frag-no-sep",
        Some("[[dsl]]\nprefix = \"sql\"\nbase = \"str\"\nroots = \"fragment\"\n"),
        "fn main() {}",
        "LX0366",
    );
    check_error(
        "cfg-str-sep-without-frag",
        Some("[[dsl]]\nprefix = \"sql\"\nbase = \"str\"\nsep = \";\"\n"),
        "fn main() {}",
        "LX0366",
    );
    check_error(
        "cfg-xml-sep",
        Some(
            "[[dsl]]\nprefix = \"f\"\nbase = \"xml\"\nsep = \";\"\n[[dsl.node]]\ntag = \"A\"\nrender = \"a\"\n",
        ),
        "fn main() {}",
        "LX0366",
    );
    check_error(
        "cfg-str-text-render",
        Some("[[dsl]]\nprefix = \"sql\"\nbase = \"str\"\ntext_render = \"text\"\n"),
        "fn main() {}",
        "LX0366",
    );
    check_error(
        "cfg-str-node",
        Some(
            "[[dsl]]\nprefix = \"sql\"\nbase = \"str\"\n[[dsl.node]]\ntag = \"A\"\nrender = \"a\"\n",
        ),
        "fn main() {}",
        "LX0366",
    );
    check_error(
        "cfg-xml-dsl-render",
        Some(
            "[[dsl]]\nprefix = \"f\"\nbase = \"xml\"\nrender = \"x\"\n[[dsl.node]]\ntag = \"A\"\nrender = \"a\"\n",
        ),
        "fn main() {}",
        "LX0366",
    );
    check_error(
        "cfg-xml-no-nodes",
        Some("[[dsl]]\nprefix = \"f\"\nbase = \"xml\"\n"),
        "fn main() {}",
        "LX0366",
    );
    check_error(
        "cfg-empty-render",
        Some("[[dsl]]\nprefix = \"sql\"\nbase = \"str\"\nrender = \"\"\n"),
        "fn main() {}",
        "LX0366",
    );
    check_error(
        "cfg-bad-render-path",
        Some("[[dsl]]\nprefix = \"sql\"\nbase = \"str\"\nrender = \"a b\"\n"),
        "fn main() {}",
        "LX0366",
    );
    check_error(
        "cfg-bad-text-render",
        Some(
            "[[dsl]]\nprefix = \"f\"\nbase = \"xml\"\ntext_render = \"a::\"\n[[dsl.node]]\ntag = \"A\"\nrender = \"a\"\n",
        ),
        "fn main() {}",
        "LX0366",
    );
    check_error(
        "cfg-node-no-tag",
        Some("[[dsl]]\nprefix = \"f\"\nbase = \"xml\"\n[[dsl.node]]\nrender = \"a\"\n"),
        "fn main() {}",
        "LX0366",
    );
    check_error(
        "cfg-node-empty-tag",
        Some("[[dsl]]\nprefix = \"f\"\nbase = \"xml\"\n[[dsl.node]]\ntag = \"\"\nrender = \"a\"\n"),
        "fn main() {}",
        "LX0366",
    );
    check_error(
        "cfg-node-no-render",
        Some("[[dsl]]\nprefix = \"f\"\nbase = \"xml\"\n[[dsl.node]]\ntag = \"A\"\n"),
        "fn main() {}",
        "LX0366",
    );
    check_error(
        "cfg-node-empty-render",
        Some("[[dsl]]\nprefix = \"f\"\nbase = \"xml\"\n[[dsl.node]]\ntag = \"A\"\nrender = \"\"\n"),
        "fn main() {}",
        "LX0366",
    );
    check_error(
        "cfg-node-bad-render",
        Some(
            "[[dsl]]\nprefix = \"f\"\nbase = \"xml\"\n[[dsl.node]]\ntag = \"A\"\nrender = \"1bad\"\n",
        ),
        "fn main() {}",
        "LX0366",
    );
    check_error(
        "cfg-dup-tag",
        Some(
            "[[dsl]]\nprefix = \"f\"\nbase = \"xml\"\n[[dsl.node]]\ntag = \"A\"\nrender = \"a\"\n[[dsl.node]]\ntag = \"A\"\nrender = \"b\"\n",
        ),
        "fn main() {}",
        "LX0366",
    );
    check_error(
        "cfg-node-before-dsl",
        Some("[[dsl.node]]\ntag = \"A\"\nrender = \"a\"\n"),
        "fn main() {}",
        "LX0366",
    );
    // 一个坏条目不应吞掉后面的好条目：`sql` 仍被注册（只报配置错误，不再报 LX0361）
    let path = write_case(
        "cfg-partial-ok",
        Some(
            "[[dsl]]\nprefix = \"bad\"\nbase = \"nope\"\n[[dsl]]\nprefix = \"sql\"\nbase = \"str\"\n",
        ),
        "fn main() {\n    let a = sql`x`\n}\n",
    );
    let (ok, stderr) = run_check(&path);
    assert!(!ok, "配置有错应失败：\n{stderr}");
    assert!(stderr.contains("error[LX0366]"), "stderr:\n{stderr}");
    assert!(
        !stderr.contains("LX0361"),
        "好前缀 `sql` 不应被连带报未注册：\n{stderr}"
    );
}

#[test]
fn config_prefix_validation_and_collisions() {
    for (name, prefix) in [
        ("kw", "fn"),
        ("double-underscore", "a__b"),
        ("underscore", "_"),
        ("d", "d"),
        ("digit-first", "1sql"),
        ("dash", "my-sql"),
        ("space", "a b"),
        ("dot", "a.b"),
    ] {
        check_error(
            name,
            Some(&format!("[[dsl]]\nprefix = \"{prefix}\"\nbase = \"str\"\n")),
            "fn main() {}",
            "LX0366",
        );
    }
    // 覆盖内置前缀 → LX0360
    for builtin in ["xml", "ui"] {
        let stderr = check_error(
            &format!("builtin-{builtin}"),
            Some(&format!(
                "[[dsl]]\nprefix = \"{builtin}\"\nbase = \"str\"\n"
            )),
            "fn main() {}",
            "LX0360",
        );
        assert!(
            stderr.contains(&format!("`{builtin}` 是内置前缀")),
            "缺内置占用说明：\n{stderr}"
        );
    }
    // 配置内重复注册 → LX0360
    check_error(
        "dup-prefix",
        Some(
            "[[dsl]]\nprefix = \"sql\"\nbase = \"str\"\n[[dsl]]\nprefix = \"sql\"\nbase = \"str\"\n",
        ),
        "fn main() {}",
        "LX0360",
    );
}

// ---------------------------------------------------------------------------
// 反面：str 基座
// ---------------------------------------------------------------------------

#[test]
fn str_base_negative_cases() {
    // 空插值 / 未闭合插值 → LX1009
    check_error(
        "str-empty-interp",
        Some(STR_CFG),
        "fn main() {\n    let a = sql`x${}y`\n}\n",
        "LX1009",
    );
    check_error(
        "str-unclosed-interp",
        Some(STR_CFG),
        "fn main() {\n    let a = sql`x${1`\n}\n",
        "LX1009",
    );
    // 插值内语法错误
    check_error(
        "str-expr-syntax",
        Some(STR_CFG),
        "fn main() {\n    let a = sql`x${1 +}`\n}\n",
        "LX1009",
    );
    // fragment：切分后全空 → LX0365
    check_error(
        "str-frag-empty",
        Some(STR_FRAG_CFG),
        "fn main() {\n    let a = sql`  ;; ; `\n}\n",
        "LX0365",
    );
    // fragment + render 不存在 → LX0365（解析阶段求元素类型）
    check_error(
        "str-frag-render-missing",
        Some(STR_FRAG_RENDER_CFG),
        "fn main() {\n    let a = sql`x; y`\n}\n",
        "LX0365",
    );
    // fragment 插值错误仍是 LX1009
    check_error(
        "str-frag-bad-interp",
        Some(STR_FRAG_CFG),
        "fn main() {\n    let a = sql`x${ }; y`\n}\n",
        "LX1009",
    );
    // 未闭合字面量（词法错误）
    check_error(
        "str-unclosed-literal",
        Some(STR_CFG),
        "fn main() {\n    let a = sql`abc\n}\n",
        "LX0003",
    );
    // render 不存在 → 交 sema LX0206
    check_error(
        "str-render-missing",
        Some(STR_RENDER_CFG),
        "fn main() {\n    let a = sql`x`\n}\n",
        "LX0206",
    );
    // render 参数类型不符 → 交 sema LX0211
    check_error(
        "str-render-bad-arg",
        Some(STR_RENDER_CFG),
        "fn sql_parse(n: i64): i64 { n }\nfn main() {\n    let a = sql`x`\n}\n",
        "LX0211",
    );
    // render 返回值与上下文类型不符 → 交 sema LX0211
    check_error(
        "str-render-bad-ret",
        Some(STR_RENDER_CFG),
        "fn sql_parse(s: str): i64 { 1 }\nfn main() {\n    let a: str = sql`x`\n}\n",
        "LX0211",
    );
}

// ---------------------------------------------------------------------------
// 反面：XML 基座语法（内置 XML 子集校验）
// ---------------------------------------------------------------------------

#[test]
fn xml_base_syntax_errors() {
    let src = |body: &str| format!("fn main() {{\n    let a = form`{body}`\n}}\n");
    // 大小写/未闭合/不匹配标签 → LX0362
    check_error(
        "xml-unclosed",
        Some(FORM_CFG),
        &src("<Form><FormItem></Form>"),
        "LX0362",
    );
    check_error(
        "xml-mismatch",
        Some(FORM_CFG),
        &src("<Form></FormItem>"),
        "LX0362",
    );
    check_error(
        "xml-attr-no-quote",
        Some(FORM_CFG),
        &src("<FormItem label=x/>"),
        "LX0362",
    );
    check_error(
        "xml-attr-no-eq",
        Some(FORM_CFG),
        &src("<FormItem label/>"),
        "LX0362",
    );
    check_error(
        "xml-empty-interp",
        Some(FORM_CFG),
        &src("<Form>${}</Form>"),
        "LX0362",
    );
    check_error(
        "xml-unclosed-interp",
        Some(FORM_CFG),
        &src("<Form>${1</Form>"),
        "LX0362",
    );
    check_error(
        "xml-root-text",
        Some(FORM_CFG),
        &src("<Form/> trailing"),
        "LX0362",
    );
    check_error(
        "xml-comment-unclosed",
        Some(FORM_CFG),
        &src("<Form><!-- oops</Form>"),
        "LX0362",
    );
    // 单根：0 个或多根 → LX0363
    check_error("xml-no-root", Some(FORM_CFG), &src("  "), "LX0363");
    check_error(
        "xml-multi-root",
        Some(FORM_CFG),
        &src("<Form/><Form/>"),
        "LX0363",
    );
    check_error(
        "xml-no-root-comment",
        Some(FORM_CFG),
        &src("<!-- only comment -->"),
        "LX0363",
    );
    // DOCTYPE/CDATA/PI/命名空间 → LX0364
    check_error(
        "xml-doctype",
        Some(FORM_CFG),
        &src("<!DOCTYPE a><Form/>"),
        "LX0364",
    );
    check_error(
        "xml-cdata",
        Some(FORM_CFG),
        &src("<Form><![CDATA[x]]></Form>"),
        "LX0364",
    );
    check_error(
        "xml-pi",
        Some(FORM_CFG),
        &src("<?xml version=\"1.0\"?><Form/>"),
        "LX0364",
    );
    check_error(
        "xml-xmlns",
        Some(FORM_CFG),
        &src("<Form xmlns=\"x\"/>"),
        "LX0364",
    );
    check_error(
        "xml-ns-attr",
        Some(FORM_CFG),
        &src("<Form a:b=\"1\"/>"),
        "LX0364",
    );
    check_error("xml-ns-tag", Some(FORM_CFG), &src("<x:Form/>"), "LX0364");
}

// ---------------------------------------------------------------------------
// 反面：节点白名单 / 属性 / 子节点类型
// ---------------------------------------------------------------------------

#[test]
fn xml_base_node_table_and_attr_errors() {
    // 未登记标签
    let stderr = check_error(
        "node-unknown",
        Some(FORM_CFG),
        "fn main() {\n    let a = form`<Form><Invalid/></Form>`\n}\n",
        "LX0365",
    );
    assert!(
        stderr.contains("不在 DSL `form` 的允许节点表中"),
        "缺节点表说明：\n{stderr}"
    );
    // 大小写不一致
    check_error(
        "node-case",
        Some(FORM_CFG),
        "fn main() {\n    let a = form`<form/>`\n}\n",
        "LX0365",
    );
    // 未知属性
    check_error(
        "node-unknown-attr",
        Some(FORM_CFG),
        &format!("{FORM_PRELUDE}fn main() {{\n    let a = form`<FormItem nope=\"1\"/>`\n}}\n"),
        "LX0346",
    );
    // 重复属性
    check_error(
        "node-dup-attr",
        Some(FORM_CFG),
        &format!(
            "{FORM_PRELUDE}fn main() {{\n    let a = form`<FormItem label=\"a\" label=\"b\"/>`\n}}\n"
        ),
        "LX0365",
    );
    // 属性值类型不合法
    let src = format!(
        "{FORM_PRELUDE}enum E {{ A, B }}\nfn num(n~: i64 = 1): Node {{ Node {{ tag: \"\", kids: Vec::new() }} }}\nfn main() {{\n    let a = form`<Form><FormItem label=\"x\"/></Form>`\n}}\n"
    );
    let _ = src;
    let cfg = r#"
[[dsl]]
prefix = "form"
base = "xml"
[[dsl.node]]
tag = "Form"
render = "form_new"
[[dsl.node]]
tag = "Num"
render = "num"
"#;
    check_error(
        "node-bad-int-attr",
        Some(cfg),
        "struct Node { tag: str, kids: Vec<Node> }\nfn form_new(children~: Vec<Node> = Vec::new()): Node { Node { tag: \"f\", kids: children } }\nfn num(n~: i64 = 1): Node { Node { tag: \"n\", kids: Vec::new() } }\nfn main() {\n    let a = form`<Form><Num n=\"abc\"/></Form>`\n}\n",
        "LX0351",
    );
    // 位置形参缺属性
    check_error(
        "node-pos-missing",
        Some(FORM_CFG),
        "struct Node { tag: str, kids: Vec<Node> }\nfn form_new(children~: Vec<Node> = Vec::new()): Node { Node { tag: \"f\", kids: children } }\nfn item_new(label: str): Node { Node { tag: label, kids: Vec::new() } }\nfn main() {\n    let a = form`<Form><FormItem/></Form>`\n}\n",
        "LX0365",
    );
    // 没有 children 形参却给元素子节点
    check_error(
        "node-no-children",
        Some(FORM_CFG),
        "struct Node { tag: str, kids: Vec<Node> }\nfn form_new(children~: Vec<Node> = Vec::new()): Node { Node { tag: \"f\", kids: children } }\nfn item_new(label~: str = \"\"): Node { Node { tag: label, kids: Vec::new() } }\nfn main() {\n    let a = form`<Form><FormItem><FormItem/></FormItem></Form>`\n}\n",
        "LX0365",
    );
    // render 不存在
    let stderr = check_error(
        "render-missing",
        Some(
            "[[dsl]]\nprefix = \"form\"\nbase = \"xml\"\n[[dsl.node]]\ntag = \"Form\"\nrender = \"nope\"\n[[dsl.node]]\ntag = \"Missing\"\nrender = \"also_nope\"\n",
        ),
        "fn main() {\n    let a = form`<Form><Missing/></Form>`\n}\n",
        "LX0365",
    );
    assert!(
        stderr.matches("error[LX0365]").count() >= 2,
        "多个坏节点都要报出来：\n{stderr}"
    );
    // render 的 `Type::new` 找不到关联函数
    check_error(
        "render-new-missing",
        Some(
            "[[dsl]]\nprefix = \"form\"\nbase = \"xml\"\n[[dsl.node]]\ntag = \"Form\"\nrender = \"Form::new\"\n",
        ),
        "struct Form { x: i64 }\nfn main() {\n    let a = form`<Form/>`\n}\n",
        "LX0365",
    );
    // text_render 不存在
    check_error(
        "text-render-missing",
        Some(
            "[[dsl]]\nprefix = \"form\"\nbase = \"xml\"\ntext_render = \"nope\"\n[[dsl.node]]\ntag = \"Form\"\nrender = \"form_new\"\n",
        ),
        &format!("{FORM_PRELUDE}fn main() {{\n    let a = form`<Form>hi</Form>`\n}}\n"),
        "LX0365",
    );
    // text_render 是 `Type::new` 不允许
    check_error(
        "text-render-new",
        Some(
            "[[dsl]]\nprefix = \"form\"\nbase = \"xml\"\ntext_render = \"Node::new\"\n[[dsl.node]]\ntag = \"Form\"\nrender = \"form_new\"\n",
        ),
        &format!("{FORM_PRELUDE}fn main() {{\n    let a = form`<Form>hi</Form>`\n}}\n"),
        "LX0365",
    );
}

#[test]
fn child_return_type_mismatch_reports_lx0349_at_child_tag() {
    let cfg = r#"
[[dsl]]
prefix = "form"
base = "xml"
[[dsl.node]]
tag = "Form"
render = "form_new"
[[dsl.node]]
tag = "FormItem"
render = "bad_item"
"#;
    let src = r#"
struct Node { tag: str, kids: Vec<Node> }
struct Other { x: i64 }
fn form_new(children~: Vec<Node> = Vec::new()): Node { Node { tag: "form", kids: children } }
fn bad_item(label~: str = ""): Other { Other { x: 1 } }
fn main() {
    let a = form`<Form>
  <FormItem label="x"/>
</Form>`
}
"#;
    let stderr = check_error("child-mismatch", Some(cfg), src, "LX0349");
    assert!(
        stderr.contains("`<FormItem>` 返回 `Other`，不能放进 `<Form>` 的 `children: Vec<Node>`"),
        "文案不对：\n{stderr}"
    );
    assert!(
        stderr.contains("main.lx:8:"),
        "定位应在子标签行：\n{stderr}"
    );
    // 文本子节点返回类型不符（无 content 形参走 text_render）
    let cfg2 = r#"
[[dsl]]
prefix = "form"
base = "xml"
[[dsl.node]]
tag = "Form"
render = "form_new"
[[dsl.node]]
tag = "Item"
render = "item_new"
"#;
    let src2 = r#"
struct Node { tag: str, kids: Vec<Node> }
struct Other { x: i64 }
fn text(content~: str = ""): Other { Other { x: 0 } }
fn form_new(children~: Vec<Node> = Vec::new()): Node { Node { tag: "f", kids: children } }
fn item_new(): Node { Node { tag: "i", kids: Vec::new() } }
fn main() {
    let a = form`<Form>hello<Item/></Form>`
}
"#;
    check_error("child-text-mismatch", Some(cfg2), src2, "LX0349");
    // 子标签返回 Option<T> 也不算匹配（包装类型不同）
    let cfg3 = r#"
[[dsl]]
prefix = "form"
base = "xml"
[[dsl.node]]
tag = "Form"
render = "form_new"
[[dsl.node]]
tag = "Item"
render = "opt_item"
"#;
    let src3 = r#"
struct Node { tag: str, kids: Vec<Node> }
fn form_new(children~: Vec<Node> = Vec::new()): Node { Node { tag: "f", kids: children } }
fn opt_item(): Node? { Option::None }
fn main() {
    let a = form`<Form><Item/></Form>`
}
"#;
    check_error("child-option-mismatch", Some(cfg3), src3, "LX0349");
    // 返回类型一致时通过
    let ok = r#"
struct Node { tag: str, kids: Vec<Node> }
fn form_new(children~: Vec<Node> = Vec::new()): Node { Node { tag: "f", kids: children } }
fn item_new(): Node { Node { tag: "i", kids: Vec::new() } }
fn main() {
    let a = form`<Form><Item/></Form>`
    println(a.kids[0].tag)
}
"#;
    assert_eq!(
        run_ok(
            "child-ok",
            Some(
                "[[dsl]]\nprefix = \"form\"\nbase = \"xml\"\n[[dsl.node]]\ntag = \"Form\"\nrender = \"form_new\"\n[[dsl.node]]\ntag = \"Item\"\nrender = \"item_new\"\n"
            ),
            ok
        ),
        "i\n"
    );
}

#[test]
fn child_return_type_alias_and_generic_fall_back_to_sema() {
    // 类型别名判不了返回类型是否相等：跳过展开期检查，由 sema 判（不一致报 LX0211）
    let cfg = r#"
[[dsl]]
prefix = "form"
base = "xml"
[[dsl.node]]
tag = "Form"
render = "form_new"
[[dsl.node]]
tag = "Item"
render = "alias_item"
"#;
    let bad = r#"
struct Node { tag: str, kids: Vec<Node> }
struct Other { x: i64 }
type AliasItem = Other
fn form_new(children~: Vec<Node> = Vec::new()): Node { Node { tag: "f", kids: children } }
fn alias_item(): AliasItem { Other { x: 1 } }
fn main() {
    let a = form`<Form><Item/></Form>`
}
"#;
    let stderr = check_error("alias-mismatch", Some(cfg), bad, "LX0211");
    assert!(
        !stderr.contains("error[LX0365]"),
        "别名不应在展开期误报 LX0365：\n{stderr}"
    );
    // 泛型返回类型（T）同样跳过交 sema
    let generic_src = r#"
struct Node { tag: str, kids: Vec<Node> }
fn form_new(children~: Vec<Node> = Vec::new()): Node { Node { tag: "f", kids: children } }
fn make<T>(v: T): T { v }
fn main() {
    let a = form`<Form/>`
}
"#;
    check_ok("generic-skip", Some(cfg), generic_src);
}

// ---------------------------------------------------------------------------
// 反面：fragment 基座
// ---------------------------------------------------------------------------

#[test]
fn fragment_negative_cases() {
    // 空片段：无上下文类型 → 交 sema 报 LX0252（提示标注 Vec<T>）
    check_error(
        "frag-empty",
        Some(FRAGMENT_CFG),
        "fn main() {\n    let v = frag``\n}\n",
        "LX0252",
    );
    // 空片段带类型标注/上下文 → 正常得到空 Vec
    let empty_ok = r#"
struct Node { tag: str, kids: Vec<Node> }
fn a_new(): Node { Node { tag: "a", kids: Vec::new() } }
fn b_new(): Node { Node { tag: "b", kids: Vec::new() } }
fn take(xs: Vec<Node>): i64 { xs.len() as i64 }
fn main() {
    let v: Vec<Node> = frag``
    println(to_string(v.len()))
    println(to_string(take(frag``)))
}
"#;
    assert_eq!(
        run_ok("frag-empty-typed", Some(FRAGMENT_CFG), empty_ok),
        "0\n0\n"
    );
    // 各根返回类型不同 → 交 sema LX0211（push 进 Vec 元素类型）
    let cfg = r#"
[[dsl]]
prefix = "frag"
base = "xml"
roots = "fragment"
[[dsl.node]]
tag = "A"
render = "a_fn"
[[dsl.node]]
tag = "B"
render = "b_fn"
"#;
    let src = r#"
fn a_fn(): i64 { 1 }
fn b_fn(): str { "x" }
fn main() {
    let v = frag`<A/><B/>`
}
"#;
    let stderr = check_error("frag-mixed", Some(cfg), src, "LX0211");
    assert!(
        !stderr.contains("error[LX0365]"),
        "根间类型不一致交 sema：\n{stderr}"
    );
    // fragment 仍校验 XML 内容
    check_error(
        "frag-bad-xml",
        Some(FRAGMENT_CFG),
        "fn main() {\n    let v = frag`<A><B></A>`\n}\n",
        "LX0362",
    );
    check_error(
        "frag-unknown-tag",
        Some(FRAGMENT_CFG),
        "fn main() {\n    let v = frag`<A/><Z/>`\n}\n",
        "LX0365",
    );
    check_error(
        "frag-cdata",
        Some(FRAGMENT_CFG),
        "fn main() {\n    let v = frag`<![CDATA[x]]>`\n}\n",
        "LX0364",
    );
}

// ---------------------------------------------------------------------------
// 缓存：改 lx.dsl.toml 后 `lx check` 不能命中旧结果
// ---------------------------------------------------------------------------

#[test]
fn check_cache_key_includes_dsl_config() {
    let dir = tmp_dir("cache");
    std::fs::write(dir.join("lx.dsl.toml"), STR_CFG).unwrap();
    let main = dir.join("main.lx");
    std::fs::write(&main, "fn main() {\n    let a = sql`x`\n}\n").unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("check")
        .arg(&main)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "stderr:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    // 把配置改成非法 base：同一文件必须因缓存键变化而重新检查并报错
    std::fs::write(
        dir.join("lx.dsl.toml"),
        "[[dsl]]\nprefix = \"sql\"\nbase = \"nope\"\n",
    )
    .unwrap();
    let out2 = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("check")
        .arg(&main)
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&out2.stderr);
    assert!(!out2.status.success(), "改配置后应失败：\n{stderr}");
    assert!(stderr.contains("error[LX0366]"), "stderr:\n{stderr}");
    let _ = std::fs::remove_dir_all(&dir);
}

// ---------------------------------------------------------------------------
// `lx check` 文档模式 / `lx run <md>` 与 `lx test` 文档示例块加载配置
// ---------------------------------------------------------------------------

fn write_md_case(name: &str, cfg: Option<&str>, md: &str) -> PathBuf {
    let dir = tmp_dir(name);
    if let Some(c) = cfg {
        std::fs::write(dir.join("lx.dsl.toml"), c).unwrap();
    }
    let path = dir.join("guide.md");
    std::fs::write(&path, md).unwrap();
    path
}

fn check_md_output(path: &Path, extra: &[&str]) -> std::process::Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_lx"));
    cmd.arg("check").arg(path).args(extra);
    cmd.output().unwrap()
}

#[test]
fn md_check_and_verify_output_use_sibling_dsl_config() {
    let md = "```lx\nfn main() {\n    let a = sql`select 1`\n    println(a)   // 输出 \"select 1\"\n}\n```\n";
    let path = write_md_case("md-check", Some(STR_CFG), md);
    let out = check_md_output(&path, &["--verify-output", "--verbose"]);
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    let dir = path.parent().unwrap().to_path_buf();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        out.status.success(),
        "md 所在目录的 lx.dsl.toml 应生效\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    assert!(stdout.contains("输出校验"), "stdout:\n{stdout}");
}

#[test]
fn md_without_config_still_reports_unregistered_prefix() {
    let md = "```lx\nfn main() {\n    let a = sql`select 1`\n}\n```\n";
    let path = write_md_case("md-no-cfg", None, md);
    let out = check_md_output(&path, &[]);
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    let dir = path.parent().unwrap().to_path_buf();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(!out.status.success(), "stderr:\n{stderr}");
    assert!(stderr.contains("error[LX0361]"), "stderr:\n{stderr}");
}

#[test]
fn md_check_reports_invalid_dsl_config() {
    let md = "```lx\nfn main() {\n    println(1)\n}\n```\n";
    let path = write_md_case(
        "md-bad-cfg",
        Some("[[dsl]]\nprefix = \"sql\"\nbase = \"nope\"\n"),
        md,
    );
    let out = check_md_output(&path, &[]);
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    let dir = path.parent().unwrap().to_path_buf();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(!out.status.success(), "stderr:\n{stderr}");
    assert!(
        stderr.contains("error[LX0366]") && stderr.contains("lx.dsl.toml"),
        "配置诊断应指向 lx.dsl.toml\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
}

#[test]
fn md_run_uses_sibling_dsl_config() {
    let md = "```lx\nfn render(s: str): str {\n    s\n}\nfn main() {\n    println(sql`select 1`)\n}\n```\n";
    let cfg = "[[dsl]]\nprefix = \"sql\"\nbase = \"str\"\nrender = \"render\"\n";
    let path = write_md_case("md-run", Some(cfg), md);
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&path)
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    let dir = path.parent().unwrap().to_path_buf();
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(
        out.status.code(),
        Some(0),
        "stdout:\n{stdout}\nstderr:\n{stderr}"
    );
    assert!(stdout.contains("select 1"), "stdout:\n{stdout}");
}

#[test]
fn md_run_rejects_invalid_dsl_config() {
    let md = "```lx\nfn main() {\n    println(1)\n}\n```\n";
    let path = write_md_case(
        "md-run-bad-cfg",
        Some("[[dsl]]\nprefix = \"sql\"\nbase = \"nope\"\n"),
        md,
    );
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&path)
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    let dir = path.parent().unwrap().to_path_buf();
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(out.status.code(), Some(1), "stderr:\n{stderr}");
    assert!(stderr.contains("error[LX0366]"), "stderr:\n{stderr}");
}

#[test]
fn test_doc_examples_use_file_dsl_config() {
    let dir = tmp_dir("test-doc-cfg");
    std::fs::write(dir.join("lx.dsl.toml"), STR_CFG).unwrap();
    let path = dir.join("main.lx");
    std::fs::write(
        &path,
        "/// ```lx\n/// fn main() {\n///     println(sql`x`)\n/// }\n/// ```\nfn main() {}\n",
    )
    .unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("test")
        .arg(&path)
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        out.status.success(),
        "lx test 的文档示例应使用同文件配置\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
}

// ---------------------------------------------------------------------------
// 多作用域：依赖包 / 同包多模块各自携带 `lx.dsl.toml`（设计稿 §7.4）
// ---------------------------------------------------------------------------

fn write_tree(name: &str, files: &[(&str, &str)]) -> PathBuf {
    let root = tmp_dir(name);
    for (rel, src) in files {
        let path = root.join(rel);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(&path, src).unwrap();
    }
    root
}

fn run_lx(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_lx"))
        .args(args)
        .output()
        .unwrap()
}

const APP_TOML: &str = "[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[deps]\nkit = { path = \"../kit\", version = \"^0.1\" }\n";
const KIT_TOML: &str = "[package]\nname = \"kit\"\nversion = \"0.1.0\"\n";
const TAG_CFG: &str = "[[dsl]]\nprefix = \"tag\"\nbase = \"str\"\nrender = \"wrap\"\n";
const SUB_CFG: &str = "[[dsl]]\nprefix = \"q\"\nbase = \"str\"\n";

fn dep_app_fixture(
    name: &str,
    app_cfg: Option<&str>,
    kit_cfg: Option<&str>,
    kit_lib: &str,
    app_main: &str,
) -> PathBuf {
    let mut files: Vec<(&str, &str)> = vec![
        ("app/lx.toml", APP_TOML),
        ("app/main.lx", app_main),
        ("kit/lx.toml", KIT_TOML),
        ("kit/lib.lx", kit_lib),
    ];
    if let Some(c) = app_cfg {
        files.push(("app/lx.dsl.toml", c));
    }
    if let Some(c) = kit_cfg {
        files.push(("kit/lx.dsl.toml", c));
    }
    write_tree(name, &files)
}

#[test]
fn dependency_package_uses_own_dsl_config_without_leaking() {
    let app_main = "use kit::render;\nfn main() {\n    let a = sql`select ${1 + 1}`\n    println(a)\n    println(render())\n}\n";
    let kit_lib = "fn wrap(s: str): str { \"[\" + s + \"]\" }\npub fn render(): str {\n    tag`hi ${1 + 1}`\n}\n";
    let root = dep_app_fixture("dep-own", Some(STR_CFG), Some(TAG_CFG), kit_lib, app_main);
    let main = root.join("app/main.lx");

    let out = run_lx(&["check", &main.to_string_lossy()]);
    assert!(
        out.status.success(),
        "入口与依赖包各自用自己目录的配置\nstderr:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let out = run_lx(&["run", &main.to_string_lossy()]);
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(
        out.status.code(),
        Some(0),
        "stdout:\n{stdout}\nstderr:\n{stderr}"
    );
    assert_eq!(stdout, "select 2\n[hi 2]\n");

    // 入口包配置不泄漏给依赖包：依赖里写入口才有的 `sql` 报 LX0361（定位到 kit/lib.lx）
    std::fs::write(
        root.join("kit/lib.lx"),
        "pub fn render(): str {\n    sql`select 1`\n}\n",
    )
    .unwrap();
    let out = run_lx(&["check", &main.to_string_lossy()]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "依赖不应看到入口配置：\n{stderr}");
    assert!(stderr.contains("error[LX0361]"), "stderr:\n{stderr}");
    assert!(
        stderr.contains("kit/lib.lx"),
        "诊断应指向依赖文件：\n{stderr}"
    );

    // 依赖包配置不泄漏给入口包：入口写 `tag` 报 LX0361（定位到 app/main.lx）
    std::fs::write(
        root.join("kit/lib.lx"),
        "fn wrap(s: str): str { \"[\" + s + \"]\" }\npub fn render(): str {\n    tag`hi`\n}\n",
    )
    .unwrap();
    std::fs::write(
        &main,
        "use kit::render;\nfn main() {\n    let a = tag`x`\n    println(render())\n}\n",
    )
    .unwrap();
    let out = run_lx(&["check", &main.to_string_lossy()]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "入口不应看到依赖配置：\n{stderr}");
    assert!(stderr.contains("error[LX0361]"), "stderr:\n{stderr}");
    assert!(
        stderr.contains("app/main.lx"),
        "诊断应指向入口文件：\n{stderr}"
    );

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn nested_dependency_config_does_not_inherit_entry_package_scope() {
    // 依赖包嵌在入口包目录内但自带 `lx.toml`：入口包配置不能越过依赖包根
    let root = write_tree(
        "dep-nested",
        &[
            (
                "app/lx.toml",
                "[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[deps]\nkit = { path = \"vendor/kit\", version = \"^0.1\" }\n",
            ),
            ("app/lx.dsl.toml", STR_CFG),
            (
                "app/main.lx",
                "use kit::render;\nfn main() {\n    println(sql`ok`)\n    println(render())\n}\n",
            ),
            ("app/vendor/kit/lx.toml", KIT_TOML),
            (
                "app/vendor/kit/lib.lx",
                "pub fn render(): str {\n    sql`x`\n}\n",
            ),
        ],
    );
    let main = root.join("app/main.lx");
    let out = run_lx(&["check", &main.to_string_lossy()]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "依赖包应独立作用域：\n{stderr}");
    assert!(stderr.contains("error[LX0361]"), "stderr:\n{stderr}");
    assert!(stderr.contains("vendor/kit/lib.lx"), "stderr:\n{stderr}");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn dependency_config_error_reported_and_invalidates_check_cache() {
    let app_main = "use kit::render;\nfn main() {\n    println(render())\n}\n";
    let kit_lib =
        "fn wrap(s: str): str { \"[\" + s + \"]\" }\npub fn render(): str {\n    tag`hi`\n}\n";
    let root = dep_app_fixture("dep-cfg-err", None, Some(TAG_CFG), kit_lib, app_main);
    let main = root.join("app/main.lx");
    let cfg = root.join("kit/lx.dsl.toml");

    // 先成功一次，让检查结果进缓存
    let out = run_lx(&["check", &main.to_string_lossy()]);
    assert!(
        out.status.success(),
        "stderr:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );

    // 把依赖包的配置改坏：同一入口文件必须因缓存键覆盖依赖配置而重查并报 LX0366
    std::fs::write(&cfg, "[[dsl]]\nprefix = \"tag\"\nbase = \"nope\"\n").unwrap();
    let out = run_lx(&["check", &main.to_string_lossy()]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "依赖配置错误应失败：\n{stderr}");
    assert!(stderr.contains("error[LX0366]"), "stderr:\n{stderr}");
    assert!(
        stderr.contains("kit/lx.dsl.toml") || stderr.contains("kit\\lx.dsl.toml"),
        "诊断应指向依赖包的配置文件：\n{stderr}"
    );

    // run / build 同样中止并报 LX0366
    for mode in ["run", "build"] {
        let out = run_lx(&[mode, &main.to_string_lossy()]);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(1), "{mode} stderr:\n{stderr}");
        assert!(stderr.contains("error[LX0366]"), "{mode} stderr:\n{stderr}");
    }

    // 修好配置后同文件重新检查通过
    std::fs::write(&cfg, TAG_CFG).unwrap();
    let out = run_lx(&["check", &main.to_string_lossy()]);
    assert!(
        out.status.success(),
        "stderr:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn same_package_submodule_config_overrides_package_root() {
    let root = write_tree(
        "pkg-sub-cfg",
        &[
            (
                "lx.toml",
                "[package]\nname = \"app\"\nversion = \"0.1.0\"\n",
            ),
            ("lx.dsl.toml", STR_CFG),
            ("sub/lx.dsl.toml", SUB_CFG),
            ("sub/tool.lx", "pub fn ask(): str { q`select 1` }\n"),
            ("sub2/tool.lx", "pub fn ask2(): str { sql`select 2` }\n"),
            (
                "main.lx",
                "use @sub::tool::ask;\nuse @sub2::tool::ask2;\nfn main() {\n    println(sql`root`)\n    println(ask())\n    println(ask2())\n}\n",
            ),
        ],
    );
    let main = root.join("main.lx");
    let out = run_lx(&["run", &main.to_string_lossy()]);
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(
        out.status.code(),
        Some(0),
        "stdout:\n{stdout}\nstderr:\n{stderr}"
    );
    assert_eq!(stdout, "root\nselect 1\nselect 2\n");

    // 子目录配置覆盖包根配置，不合并：sub/tool.lx 不能用包根的 sql
    std::fs::write(
        root.join("sub/tool.lx"),
        "pub fn ask(): str { sql`select 1` }\n",
    )
    .unwrap();
    let out = run_lx(&["check", &main.to_string_lossy()]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "子目录配置应覆盖包根：\n{stderr}");
    assert!(stderr.contains("error[LX0361]"), "stderr:\n{stderr}");
    assert!(
        stderr.contains("sub/tool.lx") || stderr.contains("sub\\tool.lx"),
        "stderr:\n{stderr}"
    );

    // 子目录配置不泄漏给兄弟目录：sub2/tool.lx 仍按包根配置，不能用 q
    std::fs::write(
        root.join("sub/tool.lx"),
        "pub fn ask(): str { q`select 1` }\n",
    )
    .unwrap();
    std::fs::write(
        root.join("sub2/tool.lx"),
        "pub fn ask2(): str { q`select 2` }\n",
    )
    .unwrap();
    let out = run_lx(&["check", &main.to_string_lossy()]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "子目录配置不应泄漏：\n{stderr}");
    assert!(stderr.contains("error[LX0361]"), "stderr:\n{stderr}");
    assert!(
        stderr.contains("sub2/tool.lx") || stderr.contains("sub2\\tool.lx"),
        "stderr:\n{stderr}"
    );
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn lx_test_uses_dependency_package_config() {
    let app_main = "use kit::render;\n#[test]\nfn t_scoped() {\n    assert_eq(render(), \"[hi 2]\")\n}\nfn main() {}\n";
    let kit_lib = "fn wrap(s: str): str { \"[\" + s + \"]\" }\npub fn render(): str {\n    tag`hi ${1 + 1}`\n}\n";
    let root = dep_app_fixture("dep-test-cfg", None, Some(TAG_CFG), kit_lib, app_main);
    let main = root.join("app/main.lx");
    let out = run_lx(&["test", &main.to_string_lossy()]);
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert!(stdout.contains("t_scoped ... ok"), "stdout:\n{stdout}");
    let _ = std::fs::remove_dir_all(&root);
}

// ---------------------------------------------------------------------------
// 仓库内示例 / 回归夹具
// ---------------------------------------------------------------------------

fn run_repo_fixture(rel: &str) -> String {
    let entry = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join(rel);
    assert!(entry.exists(), "找不到用例：{}", entry.display());
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&entry)
        .output()
        .expect("启动 lx 失败");
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    stdout
}

#[test]
fn dsl_config_example_runs() {
    let out = run_repo_fixture("examples/dsl/dsl_config/main.lx");
    assert_eq!(
        out,
        "users/5\n2\nusers/5\nlogs/2\nform\n  item:name\n    input:user\n  item:note\n    text:hello\n"
    );
}

#[test]
fn dsl_config_regression_fixture_matches_expectation() {
    let out = run_repo_fixture("tests/core/dsl_config/main.lx");
    let want = "\
users/7
2
users/7
users/2
[a|b ,|c,d]
plain ` keep
[]
form
  item:a
    input:x
  text:hi
3
input:p
form
text:tail
";
    assert_eq!(out, want, "配置驱动 DSL 回归用例输出不符");
}

// ---------------------------------------------------------------------------
// `[[dsl.node]]` 的 `attrs` 逐标签属性白名单与 TOML 值子集
// ---------------------------------------------------------------------------

fn attrs_cfg() -> &'static str {
    r#"
[[dsl]]
prefix = "form"
base = "xml"

[[dsl.node]]
tag = "Form"
render = "form_new"
attrs = ["children"]

[[dsl.node]]
tag = "Item"
render = "item_new"
attrs = [
    "kind", # 注释
    "data-id",
]

[[dsl.node]]
tag = "Bare"
render = "bare_new"
attrs = []
"#
}

const ATTRS_PRELUDE: &str = r#"
struct Node { tag: str, kids: Vec<Node> }
fn form_new(children~: Vec<Node> = Vec::new()): Node { Node { tag: "form", kids: children } }
fn item_new(kind~: str = "", data_id~: str = "", extra~: str = ""): Node {
    Node { tag: kind + "/" + data_id + "/" + extra, kids: Vec::new() }
}
fn bare_new(x~: str = ""): Node { Node { tag: "bare:" + x, kids: Vec::new() } }
"#;

#[test]
fn xml_node_attrs_whitelist_allows_listed_normalized_and_empty() {
    let src = format!(
        "{ATTRS_PRELUDE}fn main() {{\n    let a = form`<Form><Item kind=\"k\" data-id=\"42\"/><Bare/></Form>`\n    println(a.kids[0].tag)\n    println(a.kids[1].tag)\n}}\n"
    );
    assert_eq!(
        run_ok("attrs-allow", Some(attrs_cfg()), &src),
        "k/42/\nbare:\n"
    );
    // 未配置 attrs 的节点按渲染函数形参校验（白名单缺省不限制）
    let cfg = r#"
[[dsl]]
prefix = "form"
base = "xml"
[[dsl.node]]
tag = "Form"
render = "form_new"
[[dsl.node]]
tag = "Item"
render = "item_new"
"#;
    let src = format!(
        "{ATTRS_PRELUDE}fn main() {{\n    let a = form`<Form><Item extra=\"e\"/></Form>`\n    println(a.kids[0].tag)\n}}\n"
    );
    assert_eq!(run_ok("attrs-none", Some(cfg), &src), "//e\n");
}

#[test]
fn xml_node_attrs_whitelist_rejects_unlisted_even_if_param_exists() {
    // extra 是渲染函数的形参，但不在白名单里 → 仍报 LX0365
    let src = format!(
        "{ATTRS_PRELUDE}fn main() {{\n    let a = form`<Form><Item extra=\"e\"/></Form>`\n}}\n"
    );
    let stderr = check_error("attrs-reject", Some(attrs_cfg()), &src, "LX0365");
    assert!(
        stderr.contains("属性 `extra` 不在标签 `<Item>` 的属性白名单里"),
        "缺白名单文案：\n{stderr}"
    );
    assert!(
        stderr.contains("允许：kind、data-id"),
        "缺允许列表：\n{stderr}"
    );
    // 空数组 attrs = []：任何属性都不允许
    let src = format!(
        "{ATTRS_PRELUDE}fn main() {{\n    let a = form`<Form><Bare x=\"1\"/></Form>`\n}}\n"
    );
    let stderr = check_error("attrs-empty-reject", Some(attrs_cfg()), &src, "LX0365");
    assert!(
        stderr.contains("该标签不允许任何属性"),
        "缺空白名单文案：\n{stderr}"
    );
    // 白名单内的属性若渲染函数没有对应形参，仍按未知属性报 LX0346
    let cfg = r#"
[[dsl]]
prefix = "form"
base = "xml"
[[dsl.node]]
tag = "Form"
render = "form_new"
[[dsl.node]]
tag = "NoParam"
render = "no_param"
attrs = ["missing"]
"#;
    check_error(
        "attrs-listed-unknown-param",
        Some(cfg),
        "struct Node { tag: str, kids: Vec<Node> }\nfn form_new(children~: Vec<Node> = Vec::new()): Node { Node { tag: \"f\", kids: children } }\nfn no_param(): Node { Node { tag: \"n\", kids: Vec::new() } }\nfn main() {\n    let a = form`<Form><NoParam missing=\"x\"/></Form>`\n}\n",
        "LX0346",
    );
}

#[test]
fn config_toml_value_subset_and_attrs_errors() {
    // 非法 attrs 配置（非数组 / 元素非字符串 / 名字非法 / 归一后重复）→ LX0366
    for (name, attrs) in [
        ("cfg-attrs-not-array", "attrs = \"kind\""),
        ("cfg-attrs-non-str-elem", "attrs = [\"kind\", 1]"),
        ("cfg-attrs-bad-name", "attrs = [\"1bad\"]"),
        ("cfg-attrs-dup-norm", "attrs = [\"a-b\", \"a_b\"]"),
    ] {
        let cfg = format!(
            "[[dsl]]\nprefix = \"form\"\nbase = \"xml\"\n[[dsl.node]]\ntag = \"A\"\nrender = \"a\"\n{attrs}\n"
        );
        let stderr = check_error(name, Some(&cfg), "fn main() {}", "LX0366");
        assert!(stderr.contains("lx.dsl.toml"), "stderr:\n{stderr}");
    }
    // TOML 值子集：数字/布尔/内联表被识别并给出类型不符诊断（不再是笼统的值必须为字符串）
    let cfg = "[[dsl]]\nprefix = 1\nbase = \"str\"\n";
    let stderr = check_error("cfg-int-prefix", Some(cfg), "fn main() {}", "LX0366");
    assert!(
        stderr.contains("必须是字符串（实际是整数）"),
        "stderr:\n{stderr}"
    );
    let cfg = "[[dsl]]\nprefix = \"f\"\nbase = \"xml\"\n[[dsl.node]]\ntag = \"A\"\nrender = { tag = \"render\" }\n";
    let stderr = check_error("cfg-inline-table", Some(cfg), "fn main() {}", "LX0366");
    assert!(
        stderr.contains("必须是字符串（实际是内联表）"),
        "stderr:\n{stderr}"
    );
    // 内联表/数组值必须语法完整：尾逗号只允许出现在数组里，内联表尾逗号报 LX0366
    let cfg = "[[dsl]]\nprefix = \"f\"\nbase = { a = 1, }\n";
    check_error(
        "cfg-inline-trailing-comma",
        Some(cfg),
        "fn main() {}",
        "LX0366",
    );
}
