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
        // `static inline` 函数必须把定义留在头文件里，供每个编译单元内联；
        // 只留原型会退化成 C99 的 inline 外部定义语义（链接期缺符号）。
        if t.starts_with("static inline ") {
            let end = consume_construct(&chunks, i);
            for l in &chunks[i..=end] {
                header.push_str(l);
                header.push('\n');
            }
            i = end + 1;
            continue;
        }
        if let Some(rest) = t.strip_prefix("static ") {
            if let Some(sig) = function_signature(rest).or_else(|| multiline_signature(&chunks, i))
            {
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
            // 取类型要去掉注释：注释里也可能有 `=`（如 `/* NULL = 非工作线程 */`）
            let code = strip_comments(&joined);
            let decl = code.trim_end().trim_end_matches(';').trim_end();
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
        if let Some(sig) = function_signature(t).or_else(|| multiline_signature(&chunks, i)) {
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

/// 把 `\` 续行合并成一条逻辑行（多行宏在头文件里必须整块搬走）；
/// 跨行 `/* ... */` 注释也整块合成一条，否则注释中间行会被当成 C 代码。
fn logical_lines(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut buf = String::new();
    let mut in_comment = false;
    for line in text.lines() {
        if in_comment {
            buf.push('\n');
            buf.push_str(line);
            if line.contains("*/") {
                in_comment = false;
                out.push(std::mem::take(&mut buf));
            }
            continue;
        }
        if line.trim_start().starts_with("/*") && !line.contains("*/") {
            in_comment = true;
            buf.push_str(line);
            continue;
        }
        // 行内注释未闭合（`int managed;  /* 说明`）：把后续行一起并进这条逻辑行，
        // 否则注释续行会被当成 C 代码，头文件里留下未闭合注释。
        if let Some(p) = line.find("/*") {
            if !line[p + 2..].contains("*/") {
                in_comment = true;
                buf.push_str(line);
                continue;
            }
        }
        buf.push_str(line);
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
        if let Some(key) = t.strip_prefix("/*@u ").and_then(|r| r.strip_suffix("*/")) {
            flush(&mut header, &cur, &mut buf, &mut units);
            cur = Some(key.trim().to_string());
            continue;
        }
        buf.push_str(line);
        buf.push('\n');
    }
    flush(&mut header, &cur, &mut buf, &mut units);

    // C14 增量第二批：不再把所有片段里的函数定义原型统一倒进公共头——那样
    // 任何模块新增/改名一个函数都会改 `lx_prog.h`，令全部 `.o` 缓存失效。
    // 片段定义的原型改由 `defined_prototype_pairs` 交给 `generate_split`，按
    // 引用注入到实际调用它的单元（头文件自身引用到的才进头）。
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
        // 逻辑行可能带着尾部跨行注释，判断结尾要看去掉注释后的代码
        let code = strip_comments(t);
        let code = code.trim_end();
        if depth <= 0 && (code.ends_with(';') || code.ends_with('}')) {
            return i;
        }
        i += 1;
    }
    lines.len().saturating_sub(1)
}

/// 去掉 C 注释（保留字符串/字符字面量），用于判断一段代码的结尾
fn strip_comments(text: &str) -> String {
    let b: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            q @ ('"' | '\'') => {
                out.push(q);
                i += 1;
                while i < b.len() {
                    out.push(b[i]);
                    if b[i] == '\\' {
                        i += 1;
                        if i < b.len() {
                            out.push(b[i]);
                        }
                    } else if b[i] == q {
                        i += 1;
                        break;
                    }
                    i += 1;
                }
            }
            '/' if i + 1 < b.len() && b[i + 1] == '*' => {
                i += 2;
                while i + 1 < b.len() && !(b[i] == '*' && b[i + 1] == '/') {
                    i += 1;
                }
                i = (i + 2).min(b.len());
            }
            '/' if i + 1 < b.len() && b[i + 1] == '/' => {
                while i < b.len() && b[i] != '\n' {
                    i += 1;
                }
            }
            c => {
                out.push(c);
                i += 1;
            }
        }
    }
    out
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

/// 跨行函数头：`static lx_task_handle *lx_task_spawn(lx_closure *task, size_t ret_size,`
/// 后面几行才出现参数收尾与 `{`，单行判断拿不到签名，把行拼到 `{` 为止再认。
fn multiline_signature(chunks: &[String], start: usize) -> Option<String> {
    let mut head = String::new();
    let mut i = start;
    // 函数头不会太长，兜底 12 行，避免把整段文件拼进来
    while i < chunks.len() && i < start + 12 {
        let line = chunks[i].trim();
        let line = if i == start {
            line.strip_prefix("static ").unwrap_or(line)
        } else {
            line
        };
        // 出现分号说明这只是声明序列，不是函数头
        if line.contains(';') {
            return None;
        }
        if let Some(j) = line.find('{') {
            let tail = line[..j].trim_end();
            if !tail.is_empty() {
                if !head.is_empty() {
                    head.push(' ');
                }
                head.push_str(tail);
            }
            return function_signature(&format!("{head} {{"));
        }
        if !line.is_empty() {
            if !head.is_empty() {
                head.push(' ');
            }
            head.push_str(line);
        }
        i += 1;
    }
    None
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

/// 自检：头文件里有没有「越界」的函数定义。
///
/// `static` 的定义合法——头文件被每个编译单元包含，各拿一份副本，链接期互不干扰
/// （运行库辅助函数、状态机 poll 就是这么放的）。非 `static` 的定义不合法：那是
/// 一个跨单元函数，必须落在某个 `.c` 里、头里只留原型，否则每个包含头文件的单元
/// 都会报 `static declaration of 'x' follows non-static declaration`——闭包 /
/// 任务体 / trampoline 的定义曾漏在头文件里，就是这个问题。
///
/// 返回这些越界函数的名字（正常情况下为空）。
pub fn external_definitions(header: &str) -> Vec<String> {
    let chunks = logical_lines(header);
    let mut out = Vec::new();
    let mut depth = 0i32;
    for (i, chunk) in chunks.iter().enumerate() {
        let t = chunk.trim();
        let code = strip_comments(t);
        let code = code.trim();
        // typedef 与 static 定义都在头文件里合法；纯注释行没有代码，直接跳过
        // （不能往下走，否则 `multiline_signature` 会拿下一行的函数头当成它的）
        let candidate = depth == 0
            && !code.is_empty()
            && code.contains('(')
            && !t.starts_with('}')
            && !t.starts_with('#')
            && !code.starts_with("static ")
            && !code.starts_with("typedef ");
        let sig = if candidate {
            function_signature(code).or_else(|| multiline_signature(&chunks, i))
        } else {
            None
        };
        if let Some(sig) = sig {
            let head = sig.trim_end().trim_end_matches(';');
            if let Some(name) = function_name(head) {
                out.push(name.to_string());
            }
        }
        let (o, c) = brace_delta(chunk);
        depth += o - c;
        if depth < 0 {
            depth = 0;
        }
    }
    out
}

/// 扫一段 `.c` 片段里的顶层函数定义，产出 `(符号名, "ret name(args);")`。
/// C14 增量第二批：供按引用注入到各自单元与公共头。
pub fn defined_prototype_pairs(text: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut depth = 0i32;
    for line in text.lines() {
        let t = line.trim();
        if depth == 0 && !t.is_empty() && !t.starts_with('}') {
            if t.starts_with("static ") {
                let (o, c) = brace_delta(line);
                depth += o - c;
                if depth < 0 {
                    depth = 0;
                }
                continue;
            }
            let body = t;
            // 单行函数 `int f(void) { return 1; }` 与多行函数都要认出来
            let head = match body.find('{') {
                Some(i) => format!("{}{{", body[..i].trim_end()),
                None => body.to_string(),
            };
            if let Some(sig) = function_signature(&head) {
                let sig = sig.trim_end().to_string();
                let name_head = sig.trim_end_matches(';');
                if let Some(name) = function_name(name_head) {
                    out.push((name.to_string(), sig));
                }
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

/// 扫一段 `.c` 片段里的顶层函数定义，产出 `ret name(args);`
fn defined_prototypes(text: &str) -> Vec<String> {
    defined_prototype_pairs(text)
        .into_iter()
        .map(|(_, sig)| sig)
        .collect()
}

/// 提取 `static` 顶层函数定义的原型（保留 `static` 前缀），给单元顶部前置声明用。
pub fn static_prototypes(text: &str) -> String {
    let mut out = String::new();
    let mut depth = 0i32;
    for line in text.lines() {
        let t = line.trim();
        if depth == 0 && !t.is_empty() && !t.starts_with('}') {
            if let Some(body) = t.strip_prefix("static ") {
                let head = match body.find('{') {
                    Some(i) => format!("{}{{", body[..i].trim_end()),
                    None => body.to_string(),
                };
                if let Some(sig) = function_signature(&head) {
                    out.push_str("static ");
                    out.push_str(sig.trim_end());
                    out.push_str(";\n");
                }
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
    fn multiline_signature_and_block_comments() {
        let rt = r#"/* §17.5 spawn：句柄与任务体
   组可以为 NULL（块外调用不计 drain；组内调用传组，计入 pending）。 */
static lx_task_handle *lx_task_spawn(lx_closure *task, size_t ret_size,
                                     void (*body)(void *, lx_rt_task *),
                                     lx_task_group *g) {
    if (!lx_rt_started) lx_rt_start(0);
    lx_task_handle *h = (lx_task_handle *)malloc(1);
    return h;
}
"#;
        let s = externalize_runtime(rt);
        assert!(
            s.header.contains("lx_task_handle *lx_task_spawn("),
            "{}",
            s.header
        );
        assert!(
            !s.header.contains('{'),
            "头文件里不能有函数体：{}",
            s.header
        );
        assert!(!s.header.contains("组可以为 NULL"), "{}", s.header);
        assert!(
            s.body.contains("lx_task_handle *lx_task_spawn("),
            "{}",
            s.body
        );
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
        // C14 增量第二批：函数原型不再统一倒进公共头（避免模块改动牵连全部
        // `.o`）；定义的原型改由 `defined_prototype_pairs` 交给按引用注入。
        assert!(!s.header.contains("int lx_a__f(void);"), "{}", s.header);
        assert!(!s.header.contains("int lx_b__g(void);"), "{}", s.header);
        assert!(!s.header.contains("int main(void);"), "{}", s.header);
        let protos = defined_prototype_pairs(&s.units["a"]);
        assert!(
            protos
                .iter()
                .any(|(n, d)| n == "lx_a__f" && d == "int lx_a__f(void);")
        );
        assert!(s.units["a"].contains("int lx_a__f(void)"));
        assert!(s.units["b"].contains("return 2;"));
        assert!(s.units["*entry"].contains("int main(void)"));
        // 头文件里不能混进函数体
        assert!(!s.header.contains("return 1;"), "{}", s.header);
    }

    #[test]
    fn external_definitions_flags_defs_in_header() {
        // 闭包定义漏进头文件的那种形态：非 static 定义 + 头里已有非 static 原型
        let header = "typedef struct E { int x; } E;\n\
                      int lx_lambda_1(void *_env, void *_ret, void *_w);\n\
                      int lx_lambda_1(void *_env, void *_ret, void *_w) {\n\
                          return 0;\n\
                      }\n";
        assert_eq!(
            external_definitions(header),
            vec!["lx_lambda_1".to_string()]
        );
        // static 定义、原型、typedef、#define 都不算
        let ok = "#define LX_ON 1\n\
                  typedef struct E { int x; } E;\n\
                  static int lx_poll(E *e) {\n\
                      return e->x;\n\
                  }\n\
                  int lx_user(int a);\n";
        assert!(external_definitions(ok).is_empty());
    }
}
