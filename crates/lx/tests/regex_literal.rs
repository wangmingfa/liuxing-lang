//! 正则表达式字面量与 `core::regex` 回归：
//! - 词法消歧（`/` 除法 / 注释 / 正则字面量）、`lx fmt` 保留字面量原文
//! - 编译期语法校验与 `LX1011` 诊断偏移
//! - 字面量/动态 API、捕获、UTF-8 字节偏移、零宽推进、替换模板、切分、限制
//! - Pike VM 对病态模式 `(a+)+$` 不回溯卡死
//! - Linc 搜索迁移后的逐行/码点列/整词/零宽过滤行为

use std::path::PathBuf;
use std::process::{Command, Output};

fn lx(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_lx"))
        .args(args)
        .output()
        .expect("启动 lx 失败")
}

fn fixture(name: &str, src: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("lx-regex-test-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("main.lx");
    std::fs::write(&path, src).unwrap();
    path
}

const RUNTIME_SRC: &str = r#"
fn check(cond: bool, msg: str) {
    if !cond {
        println("FAIL: " + msg)
        panic("regex test failed: " + msg)
    }
}

fn main() {
    // 字面量与除法/注释消歧
    let re: Regex = /\d+/g
    check(re.pattern() == "\\d+" && re.flags() == "g" && re.is_global(), "literal metadata")
    check(re.test("a123b"), "literal test")
    let a = 10
    let b = 2
    check(a / b == 5, "division after ident")
    check((a + 2) / 3 == 4, "division after paren")
    // 行注释与块注释不回归
    let c = 20 / 4
    check(c == 5, "division after comment")

    // 动态构造 + 基本匹配 / 捕获 / UTF-8 字节偏移
    let r = Regex::compile("\\d+") or { panic("compile") }
    let m = r.exec("abc 123 def")
    match m {
        Some(x) => {
            check(x.text == "123" && x.start == 4 && x.end == 7, "exec offsets")
            check(x.groups.len() == 1 && x.groups[0].text == "123", "group 0")
        },
        None => { check(false, "exec none") }
    }
    let zh: Regex = /你(好+)/
    match zh.exec("xx你好好的") {
        Some(x) => {
            check(x.start == 2 && x.end == 11, "utf8 whole offsets")
            check(x.text == "你好好" && x.groups[1].text == "好好", "utf8 capture")
        },
        None => { check(false, "zh none") }
    }
    let grp: Regex = /(a)(b)?/
    match grp.exec("za") {
        Some(x) => {
            check(x.text == "a" && x.groups[1].text == "a" && !x.groups[2].matched, "unmatched group")
        },
        None => { check(false, "grp none") }
    }
    let repg: Regex = /(a)+/
    match repg.exec("aaa") {
        Some(x) => { check(x.groups[1].text == "a", "repeated group last capture") },
        None => { check(false, "repg none") }
    }

    // 顺序与惰性/边界量词
    let alt1: Regex = /a|ab/
    match alt1.exec("ab") { Some(x) => { check(x.text == "a", "alt priority 1") }, None => { check(false, "alt1") } }
    let alt2: Regex = /ab|a/
    match alt2.exec("ab") { Some(x) => { check(x.text == "ab", "alt priority 2") }, None => { check(false, "alt2") } }
    let lazy: Regex = /a+?b/
    match lazy.exec("aaab") { Some(x) => { check(x.text == "aaab", "lazy") }, None => { check(false, "lazy") } }
    let bounds: Regex = /a{2,4}/
    match bounds.exec("aaaaa") { Some(x) => { check(x.text == "aaaa", "bounds") }, None => { check(false, "bounds") } }

    // 标志 i / m / s / g
    let ic: Regex = /[a-z]+/i
    check(ic.test("ABC"), "icase class")
    let ml: Regex = /^b$/m
    check(ml.test("a\nb\nc") && !(/^b$/).test("a\nb\nc"), "multiline")
    let ds: Regex = /a.b/s
    check(ds.test("a\nb") && !(/a.b/).test("a\nb"), "dotall")
    let wb: Regex = /\bword\b/
    check(wb.test("a word!") && !wb.test("aword"), "ascii word boundary")

    // find_all 零宽推进 + 限制 + replace / split
    let star: Regex = /a*/
    let ms = star.find_all("baa")
    check(ms.len() == 3, "a* count")
    check(ms[0].start == 0 && ms[0].end == 0, "a* zero")
    check(ms[1].text == "aa" && ms[1].start == 1 && ms[1].end == 3, "a* run")
    check(ms[2].start == 3 && ms[2].end == 3, "a* tail zero")
    let empty: Regex = /(?:)/
    check(empty.find_all("ab").len() == 3, "empty regex find_all")
    check(star.replace_all("baa", "-") == "-b--", "replace zero width")
    let comma: Regex = /,/
    check(comma.replace_all("a,b,c", ";") == "a;b;c", "replace_all no g")
    check(comma.replace("a,b,c", ";") == "a;b,c", "replace first no g")
    let gcomma: Regex = /,/g
    check(gcomma.replace("a,b,c", ";") == "a;b;c", "replace g")
    let gm: Regex = /(\w+)@(\w+)/
    check(gm.replace("a@b c@d", "$2:$1") == "b:a c@d", "replace template first")
    let gm2: Regex = /(\w+)@(\w+)/g
    check(gm2.replace("a@b c@d", "${2}-$1-$$") == "b-a-$ d-c-$", "replace template global")
    let sp = comma.split("a,b,c")
    check(sp.len() == 3 && sp[0] == "a" && sp[2] == "c", "split")
    let sp2 = comma.splitn("a,b,c", 2)
    check(sp2.len() == 2 && sp2[0] == "a" && sp2[1] == "b,c", "splitn 2")
    check(comma.splitn("a,b,c", 0).len() == 0, "splitn 0")
    check(comma.splitn("a,b,c", 1).len() == 1, "splitn 1")
    check(comma.find_all_limit("a,b,c", 2).len() == 2, "find_all_limit 2")
    check(comma.find_all_limit("a,b,c", 0).len() == 0, "find_all_limit 0")
    let esc = Regex::escape("a.b*c?")
    let rc = Regex::compile(esc) or { panic("escape compile") }
    check(rc.test("a.b*c?"), "escape")

    // 转义斜杠与字符类内斜杠
    let url: Regex = /https?:\/\/[a-z.]+/
    check(url.test("see http://a.com now"), "escaped slash")
    let slash: Regex = /[//]+/
    check(slash.test("a//b"), "slash in class")

    // 空文本与病态模式（Pike VM 不回溯）
    check(empty.test("") && empty.find_all("").len() == 1, "empty text")
    let cat: Regex = /(a+)+$/
    let mut s = ""
    let mut i: i32 = 0
    while i < 40 {
        s = s + "a"
        i = i + 1
    }
    s = s + "b"
    check(!cat.test(s), "pathological pattern")

    // 动态编译错误偏移/消息
    let mut got_err = false
    let _ = Regex::compile_flags("a", "gg") or {
        got_err = true
        check(e.offset == 1 && e.describe().contains("偏移 1"), "flag error")
        /(?:)/
    }
    check(got_err, "bad flag compile")
    got_err = false
    let _ = Regex::compile("(a") or {
        got_err = true
        check(e.offset == 0 && e.message.contains("缺少"), "pattern error")
        /(?:)/
    }
    check(got_err, "bad pattern compile")

    // 限制在动态编译时返回 RegexError
    got_err = false
    let _ = Regex::compile("a{1025}") or {
        got_err = true
        check(e.message.contains("1024"), "quantifier bound")
        /(?:)/
    }
    check(got_err, "bound error")

    println("REGEX ALL OK")
}
"#;

#[test]
fn regex_literal_runtime_semantics() {
    let path = fixture("runtime", RUNTIME_SRC);
    let out = lx(&["run", path.to_str().unwrap()]);
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert_eq!(stdout, "REGEX ALL OK\n", "stderr:\n{stderr}");
    let _ = std::fs::remove_dir_all(path.parent().unwrap());
}

#[test]
fn regex_literal_compile_diagnostics_and_spans() {
    let src = "fn main() {\n\
    let a = /(abc/\n\
    let b = /[z-a]/\n\
    let c = /\\q/\n\
    let d = /(?=a)/\n\
    let e = /a/gg\n\
    let f = /a/z\n\
    let g = /abc\n\
    let h = a / b\n\
}\n";
    let path = fixture("bad", src);
    let out = lx(&["check", "--no-cache", path.to_str().unwrap()]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "stderr:\n{stderr}");
    for needle in [
        "LX1011",
        "模式内偏移 0: 缺少匹配的 ')'",
        "模式内偏移 3: 字符类范围反转",
        "模式内偏移 0: 未知转义序列: \\q",
        "不支持的正则扩展语法",
        "重复的标志: g",
        "未知的正则标志: z",
        "正则字面量未闭合",
        ":2:10",
        ":3:13",
        ":4:10",
        ":8:9",
    ] {
        assert!(stderr.contains(needle), "缺少 `{needle}`：\n{stderr}");
    }
    let _ = std::fs::remove_dir_all(path.parent().unwrap());
}

#[test]
fn regex_literal_fmt_preserves_literals() {
    let src = "fn main() {\n    let a = /\\d+/g\n    let b = /[//]+/\n    let c = /a\\/\\/b/i\n    let d = (1 + 2) / 3\n    println(a.pattern() + b.pattern() + c.pattern() + to_string(d))\n}\n";
    let path = fixture("fmt", src);
    let out = lx(&["fmt", "--check", path.to_str().unwrap()]);
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "已格式化的正则字面量不应被改写：\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    let _ = std::fs::remove_dir_all(path.parent().unwrap());
}

#[test]
fn regex_literal_limits_and_nesting() {
    let mut deep = String::new();
    for _ in 0..65 {
        deep.push('(');
    }
    deep.push('a');
    for _ in 0..65 {
        deep.push(')');
    }
    let src = format!("fn main() {{\n    let a = /{deep}/\n    let b = /a{{1025}}/\n}}\n");
    let path = fixture("limits", &src);
    let out = lx(&["check", "--no-cache", path.to_str().unwrap()]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "stderr:\n{stderr}");
    assert!(stderr.contains("括号嵌套超过上限 64"), "stderr:\n{stderr}");
    assert!(
        stderr.contains("量词上界不能超过 1024"),
        "stderr:\n{stderr}"
    );
    let _ = std::fs::remove_dir_all(path.parent().unwrap());
}
