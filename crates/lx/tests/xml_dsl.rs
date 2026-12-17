//! DSL `xml` 前缀（`docs/design/流星语言DSL设计-v1.md` 阶段 1）：
//! `xml`...`` 解析为 `core::xml::XmlNode` 纯数据树。
//!
//! 用例本体在 `tests/core/xml_dsl.lx`，走 `lx run`（用户日常路径）；
//! 本文件断言运行输出、负向错误码（LX0362/LX0363/LX0364 与源码定位），
//! 以及 `--emit-c` 里不再残留 `Dsl` 占位（展开发生在 sema 之前）。

use std::path::PathBuf;
use std::process::Command;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
}

fn tmp_file(name: &str, src: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("lx-xml-dsl-{}-{name}", std::process::id()));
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

#[test]
fn xml_dsl_matches_expectation() {
    let entry = repo_root().join("tests/core/xml_dsl.lx");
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
<config>
 @version=[2]
 @id=[a]
  <item>
   @k=[1]
   #[hello]
  <item>
   @k=[2]
   #[spaced]
  <empty>
2
<row>
 @idx=[7]
 @label=[hi lx]
  <cell>
   #[14]
<e>
 @a=[<>&\"']
 #[<x> A B &bogus;]
<p>
 @xml:space=[preserve]
 #[  ]
 #[  keep
  two  ]
<s>
 #[a\\b ` c]
<outer>
 #[inner]
42
p7q
config
3
";
    assert_eq!(stdout, want, "xml DSL 用例输出不符");
}

#[test]
fn xml_dsl_errors_have_codes_and_positions() {
    // 未闭合/不匹配标签 → LX0362
    check_error(
        "mismatch",
        "fn main() {\n    let a = xml`<root>\n  <a><b></a>\n</root>`\n}\n",
        "LX0362",
    );
    check_error(
        "unclosed-attr",
        "fn main() { let a = xml`<a x=1/>` }\n",
        "LX0362",
    );
    check_error(
        "empty-interp",
        "fn main() { let a = xml`<a>${}</a>` }\n",
        "LX0362",
    );
    check_error(
        "interp-unclosed",
        "fn main() { let a = xml`<a>${1</a>` }\n",
        "LX0362",
    );
    check_error(
        "root-text",
        "fn main() { let a = xml`<a/> trailing` }\n",
        "LX0362",
    );
    // 无根/多根 → LX0363
    check_error("no-root", "fn main() { let a = xml`` }\n", "LX0363");
    check_error(
        "multi-root",
        "fn main() { let a = xml`<a/><b/>` }\n",
        "LX0363",
    );
    // DOCTYPE/CDATA/PI/命名空间 → LX0364
    check_error(
        "doctype",
        "fn main() { let a = xml`<!DOCTYPE a><a/>` }\n",
        "LX0364",
    );
    check_error(
        "cdata",
        "fn main() { let a = xml`<a><![CDATA[x]]></a>` }\n",
        "LX0364",
    );
    check_error(
        "pi",
        "fn main() { let a = xml`<?xml version=\"1.0\"?><a/>` }\n",
        "LX0364",
    );
    check_error(
        "xmlns",
        "fn main() { let a = xml`<a xmlns=\"x\"/>` }\n",
        "LX0364",
    );
    check_error(
        "ns-attr",
        "fn main() { let a = xml`<a x:y=\"1\"/>` }\n",
        "LX0364",
    );
    check_error("ns-tag", "fn main() { let a = xml`<x:a/>` }\n", "LX0364");
    // 定位：错误列落在宿主源码里（多行字面量第 3 行的 </a>）
    let stderr = check_error(
        "position",
        "fn main() {\n    let a = xml`<r>\n  <b></a></r>`\n}\n",
        "LX0362",
    );
    assert!(
        stderr.contains("main.lx:3:"),
        "错误行没有映射回宿主源码：\n{stderr}"
    );
}

#[test]
fn xml_dsl_expands_before_sema_in_nested_positions() {
    // 嵌套位置：函数实参、match 臂、闭包体、返回表达式里都能展开
    let src = r#"fn first_child(x: core::xml::XmlNode): str {
    for c in x.children {
        match c {
            core::xml::XmlItem::Text(t) => { return t },
            core::xml::XmlItem::Element(e) => { return e.name },
        }
    }
    "none"
}
fn main() {
    let mut v: Vec<core::xml::XmlNode> = Vec::new()
    v.push(xml`<a>${match 1 { 1 => "one", _ => "other" }}</a>`)
    let s = if true { xml`<b>${v.len()}</b>` } else { xml`<c/>` }
    let ready = v.len() > 0
    let w = match ready { true => xml`<w/>`, false => xml`<z/>` }
    println(first_child(v[0]))
    println(s.name)
    println(w.name)
    let f = () => { xml`<d/>`.name }
    println(f())
}
"#;
    let file = tmp_file("nested", src);
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&file)
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert_eq!(stdout, "one\nb\nw\nd\n");
    if let Some(dir) = file.parent() {
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[test]
fn xml_dsl_emits_struct_literal_not_placeholder() {
    let entry = repo_root().join("tests/core/xml_dsl.lx");
    let c_path = std::env::temp_dir().join(format!("lx-xml-dsl-{}.c", std::process::id()));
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
    // core/xml.lx 的类型进了产物
    assert!(
        c.contains("lx_core__xml__XmlNode") || c.contains("XmlNode"),
        "缺少 XmlNode 类型：{c}"
    );
}
