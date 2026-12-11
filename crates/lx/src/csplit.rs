//! C14：把生成好的单个 C 文件切成「运行库 + 程序头 + 每个模块一个编译单元」。
//!
//! 生成器写出来的 C 是规整的（顶层只有 typedef/结构体/枚举、`#define`、
//! 单行签名的函数定义、简单的 static 变量），所以这里用按行 + 花括号深度的
//! 扫描器切分，不引入真正的 C 解析器：
//!
//! - [`externalize_runtime`]：运行库那段（GC/字符串/panic/清理报告）现在带
//!   `static`，多份就会各自持有一份堆状态，所以必须编译成**一个**目标文件：
//!   类型与 `#define` 进头文件，函数定义去掉 `static` 进 `.c`，函数原型与
//!   `extern` 变量声明进头文件。
//! - [`split_program`]：程序部分按生成时打的 `/*@u KEY*/` 标记切成
//!   「头文件」（类型、辅助函数、原型）+ 每个模块一个 `.c` 片段；片段里缺的
//!   函数原型从头文件里补（泛型实例只有定义、没有原型）。

use std::collections::BTreeMap;

/// 返回 `(头文件内容, .c 文件内容)`。
pub struct RuntimeSplit {
    pub header: String,
    pub body: String,
}

/// 运行库：头文件放类型/宏/原型/extern 变量，`.c` 放去掉 `static` 的定义。
pub fn externalize_runtime(rt: &str) -> RuntimeSplit {
    let chunks = logical_lines(rt);
    let mut header = String::new();
    let mut body = String::new();
    let mut i = 0;
    while i < chunks.len() {
        let t = chunks[i].trim();
        if t.is_empty() || t.starts_with("/*") || t.starts_with("*") || t.starts_with("//") {
            i += 1;
            continue;
        }
        // 预处理指令（含 `\` 续行的多行宏）：整块进头文件
        if t.starts_with('#') {
            header.push_str(&chunks[i]);
            header.push('\n');
            i += 1;
            continue;
        }
        // 类型定义（typedef / enum / struct / union）：头文件保留，.c 靠 include 拿到
        if t.starts_with("typedef") || starts_type_def(t) {
            let end = consume_construct(&chunks, i);
            for l in &chunks[i..=end] {
                header.push_str(l);
                header.push('\n');
            }
            i = end + 1;
            continue;
        }
        if let Some(rest) = t.strip_prefix("static ") {
            if let Some(sig) = function_signature(rest) {
                header.push_str(&sig);
                body.push_str(&chunks[i].replacen("static ", "", 1));
                body.push('\n');
                let end = consume_construct(&chunks, i);
                for l in &chunks[i + 1..=end] {
                    body.push_str(l);
                    body.push('\n');
                }
                i = end + 1;
                continue;
            }
            // static 变量：头文件里是 extern 声明，.c 里是去 static 的定义。
            // 带 `{...}` 初始化或跨行的声明要整段吃掉（数组常量表就是这样）。
            let end = if t.ends_with(';') && !t.contains('{') {
                i
            } else {
                consume_construct(&chunks, i)
            };
            let mut joined = String::new();
            for l in &chunks[i..=end] {
                if !joined.is_empty() {
                    joined.push(' ');
                }
                joined.push_str(l.trim());
            }
            let decl = joined.trim_end().trim_end_matches(';');
            let ty = match decl.split_once('=') {
                Some((left, _)) => left.trim(),
                None => decl,
            };
            let ty = ty.replacen("static ", "", 1);
            header.push_str(&format!("extern {ty};\n"));
            for l in &chunks[i..=end] {
                body.push_str(&l.replacen("static ", "", 1));
                body.push('\n');
            }
            i = end + 1;
            continue;
        }
        // 少数运行库函数本来就不带 static（如 lx_gc_collect），照样外置
        if let Some(sig) = function_signature(t) {
            header.push_str(&sig);
            body.push_str(&chunks[i]);
            body.push('\n');
            let end = consume_construct(&chunks, i);
            for l in &chunks[i + 1..=end] {
                body.push_str(l);
                body.push('\n');
            }
            i = end + 1;
            continue;
        }
        i += 1;
    }
    RuntimeSplit { header, body }
}

/// 把 `\` 续行合并成一条逻辑行（多行宏在头文件里必须整块搬走）
fn logical_lines(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut buf = String::new();
    for line in text.lines() {
        if buf.is_empty() {
            buf.push_str(line);
        } else {
            buf.push_str(line);
        }
        if line.trim_end().ends_with('\\') {
            buf.push('\n');
        } else {
            out.push(std::mem::take(&mut buf));
        }
    }
    if !buf.is_empty() {
        out.push(buf);
    }
    out
}

/// 程序部分切分结果。
pub struct ProgramSplit {
    /// 所有模块共用的头文件内容（不含 include 行）
    pub header: String,
    /// 模块键 → `.c` 片段（键是 mangle 出来的模块前缀，`""` = 包根）
    pub units: BTreeMap<String, String>,
}

/// 按 `/*@u KEY*/` 标记切分程序部分，并给每个片段补上函数原型。
pub fn split_program(prog: &str) -> ProgramSplit {
    let mut header = String::new();
    let mut units: BTreeMap<String, String> = BTreeMap::new();
    let mut cur: Option<String> = None;
    let mut buf = String::new();

    fn flush(
        header: &mut String,
        cur: &Option<String>,
        buf: &mut String,
        units: &mut BTreeMap<String, String>,
    ) {
        if buf.is_empty() {
            return;
        }
        match cur {
            Some(k) => units.entry(k.clone()).or_default().push_str(buf),
            None => header.push_str(buf),
        }
        buf.clear();
    }

    for line in prog.lines() {
        let t = line.trim();
        if let Some(key) = t
            .strip_prefix("/*@u ")
            .and_then(|r| r.strip_suffix("*/"))
        {
            flush(&mut header, &cur, &mut buf, &mut units);
            cur = Some(key.trim().to_string());
            continue;
        }
        buf.push_str(line);
        buf.push('\n');
    }
    flush(&mut header, &cur, &mut buf, &mut units);

    // 每个片段里定义的函数都补一条原型：泛型实例只有定义、没有提前发原型
    let mut protos = String::new();
    for text in units.values() {
        for p in defined_prototypes(text) {
            protos.push_str(&p);
        }
    }
    if !protos.is_empty() {
        header.push('\n');
        header.push_str(&protos);
    }
    ProgramSplit { header, units }
}

/// 顶层变量/类型定义：`enum {`、`struct X {`、`union {`
fn starts_type_def(t: &str) -> bool {
    t.starts_with("enum ")
        || t.starts_with("enum{")
        || t.starts_with("struct ")
        || t.starts_with("union ")
}

/// 从 `start` 行开始吃掉一个类型/函数定义，返回最后一行的下标（花括号平衡）。
fn consume_construct(lines: &[String], start: usize) -> usize {
    let mut depth = 0i32;
    let mut i = start;
    while i < lines.len() {
        let (o, c) = brace_delta(&lines[i]);
        depth += o - c;
        let t = lines[i].trim_end();
        if depth <= 0 && (t.ends_with(';') || t.ends_with('}')) {
            return i;
        }
        i += 1;
    }
    lines.len().saturating_sub(1)
}

/// 去掉字符串/字符字面量与注释之后数花括号
fn brace_delta(line: &str) -> (i32, i32) {
    let mut o = 0;
    let mut c = 0;
    let bytes: Vec<char> = line.chars().collect();
    let mut k = 0;
    while k < bytes.len() {
        match bytes[k] {
            '"' | '\'' => {
                let q = bytes[k];
                k += 1;
                while k < bytes.len() {
                    if bytes[k] == '\\' {
                        k += 2;
                        continue;
                    }
                    if bytes[k] == q {
                        break;
                    }
                    k += 1;
                }
            }
            '/' if k + 1 < bytes.len() && bytes[k + 1] == '/' => break,
            '{' => o += 1,
            '}' => c += 1,
            _ => {}
        }
        k += 1;
    }
    (o, c)
}

/// 顶层函数定义的首行 → 原型（不含分号）；不是函数定义就返回 `None`。
fn function_signature(t: &str) -> Option<String> {
    // 多行 `int f(void) {` 与单行 `int f(void) { return 1; }` 都认
    let head = match t.find('{') {
        Some(i) => t[..i].trim_end(),
        None => return None,
    };
    let name = function_name(head)?;
    if matches!(
        name,
        "if" | "for" | "while" | "switch" | "else" | "do" | "return"
    ) {
        return None;
    }
    Some(format!("{head};\n"))
}

/// `int foo(int a)` → `foo`
fn function_name(head: &str) -> Option<&str> {
    let open = head.find('(')?;
    if !head.ends_with(')') {
        return None;
    }
    let before = head[..open].trim_end();
    let name = before
        .rsplit(|c: char| c == ' ' || c == '*' || c == '\t')
        .next()?;
    if name.is_empty() || !name.chars().all(|c| c.is_alphanumeric() || c == '_') {
        return None;
    }
    Some(name)
}

/// 扫一段 `.c` 片段里的顶层函数定义，产出 `ret name(args);`
fn defined_prototypes(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut depth = 0i32;
    for line in text.lines() {
        let t = line.trim();
        if depth == 0 && !t.is_empty() && !t.starts_with('}') {
            let body = t.strip_prefix("static ").unwrap_or(t);
            // 单行函数 `int f(void) { return 1; }` 与多行函数都要认出来
            let head = match body.find('{') {
                Some(i) => format!("{}{{", body[..i].trim_end()),
                None => body.to_string(),
            };
            if let Some(sig) = function_signature(&head) {
                out.push(sig.trim_end().to_string());
            }
        }
        let (o, c) = brace_delta(line);
        depth += o - c;
        if depth < 0 {
            depth = 0;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runtime_types_go_to_header_functions_to_body() {
        let rt = r#"#include <stdint.h>
typedef struct lx_str { const char *data; int64_t len; } lx_str;
#define LX_ON 1
static int lx_gc_count = 0;
static void lx_gc_new(int n) {
    lx_gc_count += n;
    if (n > 0) { lx_gc_count -= 1; }
}
static lx_str lx_mk(void) { return (lx_str){0, 0}; }
"#;
        let s = externalize_runtime(rt);
        assert!(s.header.contains("#include <stdint.h>"), "{}", s.header);
        assert!(s.header.contains("typedef struct lx_str"), "{}", s.header);
        assert!(s.header.contains("#define LX_ON 1"), "{}", s.header);
        assert!(s.header.contains("extern int lx_gc_count;"), "{}", s.header);
        assert!(s.header.contains("void lx_gc_new(int n);"), "{}", s.header);
        // 定义都进 .c，且不带 static
        assert!(s.body.contains("int lx_gc_count = 0;"), "{}", s.body);
        assert!(s.body.contains("void lx_gc_new(int n) {"), "{}", s.body);
        assert!(!s.body.contains("static"), "{}", s.body);
        assert!(!s.body.contains("typedef"), "{}", s.body);
        // 函数体内部的 if 花括号不能被误当成顶层
        assert!(s.body.contains("lx_gc_count -= 1;"), "{}", s.body);
        assert!(s.body.contains("lx_str lx_mk(void) {"), "{}", s.body);
    }

    #[test]
    fn program_splits_by_unit_and_supplies_prototypes() {
        let prog = "typedef struct P { int x; } P;\n\
                    /*@u a*/\n\
                    int lx_a__f(void) {\n    return 1;\n}\n\
                    /*@u b*/\n\
                    int lx_b__g(void) {\n    return 2;\n}\n\
                    /*@u *entry*/\n\
                    int main(void) { return lx_a__f() + lx_b__g(); }\n";
        let s = split_program(prog);
        assert!(s.header.contains("typedef struct P"), "{}", s.header);
        assert!(s.header.contains("int lx_a__f(void);"), "{}", s.header);
        assert!(s.header.contains("int lx_b__g(void);"), "{}", s.header);
        assert!(s.header.contains("int main(void);"), "{}", s.header);
        assert!(s.units["a"].contains("int lx_a__f(void)"));
        assert!(s.units["b"].contains("return 2;"));
        assert!(s.units["*entry"].contains("int main(void)"));
        // 头文件里不能混进函数体
        assert!(!s.header.contains("return 1;"), "{}", s.header);
    }
}
