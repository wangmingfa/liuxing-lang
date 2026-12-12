//! Markdown 支持：从 `.md` 里抽取 ```lx 围栏块，逐块做检查或运行。
//!
//! 目的是让教程里的示例成为可执行的样本：语言行为改了而文档没跟上，这里会立刻变红。
//!
//! 每个块独立处理，互不共享上下文，因此：
//! - 含顶层 `fn main` 的块：完整检查 / 可运行；
//! - 含顶层 `fn`/`struct` 等项的块：完整检查（库式代码，不需要 main）；
//! - 纯语句片段：包进 `fn main` 后检查，若引用了上文定义的名字则视为“依赖上文”跳过；
//! - 围栏可带标记：`no-run`（只示意，整块跳过）、`should-fail`（期望检查报错）、
//!   `warn-ok`（块本身就在演示某个告警，告警不算文档缺陷）。
//!
//! 诊断的行号会映射回 `.md` 的真实行号（在单元源码前补空行实现）。

use crate::{codegen, diagnostics, lexer, parser, sema};

/// 文档中的一个围栏代码块。
struct Block {
    /// 围栏信息串，如 `lx`、`lx should-fail`
    info: String,
    code: String,
    /// 代码首行在 `.md` 里的行号（1 起始）
    line: usize,
}

impl Block {
    fn is_lx(&self) -> bool {
        self.info.split_whitespace().next() == Some("lx")
    }

    fn has_flag(&self, flag: &str) -> bool {
        self.info.split_whitespace().skip(1).any(|w| w == flag)
    }

    /// 顶层（行首无缩进）是否有 `fn main`
    fn has_top_main(&self) -> bool {
        top_line(&self.code, |l| l.starts_with("fn main"))
    }

    /// 顶层是否有以项关键字开头的行（这类块可以单独作为编译单元）
    fn has_top_item(&self) -> bool {
        top_line(&self.code, is_top_item_line)
    }

    /// 顶层是否有语句（既不是项，也不是项体的收尾 `}` 或注释）
    fn has_top_statement(&self) -> bool {
        top_line(&self.code, |l| {
            let t = l.trim_end();
            if t == "}" || t == "};" {
                return false;
            }
            if t.starts_with("//") || t.starts_with("/*") {
                return false;
            }
            !is_top_item_line(t)
        })
    }
}

const ITEM_KWS: [&str; 12] = [
    "fn ",
    "pub fn ",
    "struct ",
    "pub struct ",
    "copy struct ",
    "enum ",
    "pub enum ",
    "copy enum ",
    "impl ",
    "trait ",
    "use ",
    "pub use ",
];

fn is_top_item_line(l: &str) -> bool {
    l.starts_with('#') || ITEM_KWS.iter().any(|k| l.starts_with(*k))
}

/// 块的形态：决定怎么包装成可独立检查的编译单元。
#[derive(Clone, Copy, PartialEq, Eq)]
enum Shape {
    /// 自带 `fn main`
    Main,
    /// 只有项定义，没有顶层语句
    Items,
    /// 只有语句
    Statements,
    /// 项与语句混在一起（教程里的“先定义、再演示”写法）
    Mixed,
}

fn shape(b: &Block) -> Shape {
    match (b.has_top_main(), b.has_top_item(), b.has_top_statement()) {
        (true, _, _) => Shape::Main,
        (false, true, false) => Shape::Items,
        (false, false, _) => Shape::Statements,
        (false, true, true) => Shape::Mixed,
    }
}

fn top_line(code: &str, pred: impl Fn(&str) -> bool) -> bool {
    code.lines()
        .any(|l| !l.is_empty() && !l.starts_with(' ') && !l.starts_with('\t') && pred(l))
}

/// 抽出所有围栏块（不筛语言标记）。
fn extract(src: &str) -> Vec<Block> {
    let mut out = Vec::new();
    let mut cur: Option<(String, usize, Vec<&str>)> = None;
    for (idx, line) in src.lines().enumerate() {
        let t = line.trim_start();
        match cur.as_mut() {
            Some((info, start, buf)) => {
                if is_fence_close(t) {
                    out.push(Block {
                        info: info.clone(),
                        code: buf.join("\n"),
                        line: *start,
                    });
                    cur = None;
                } else {
                    buf.push(line);
                }
            }
            None => {
                if t.starts_with("```") {
                    let info = t.trim_start_matches('`').trim().to_string();
                    // 围栏下一行是代码首行
                    cur = Some((info, idx + 2, Vec::new()));
                }
            }
        }
    }
    out
}

fn is_fence_close(t: &str) -> bool {
    t.starts_with("```") && t.trim_start_matches('`').trim().is_empty()
}

/// 构造可独立检查的源码，行号与 `.md` 对齐。
fn unit_source(b: &Block) -> String {
    let code = b.code.trim_end_matches('\n');
    match shape(b) {
        Shape::Main | Shape::Items => {
            format!("{}{}", "\n".repeat(b.line.saturating_sub(1)), code)
        }
        _ => {
            let mut s = String::from("\n".repeat(b.line.saturating_sub(2)));
            s.push_str("fn main() {\n");
            s.push_str(code);
            if !code.ends_with('\n') {
                s.push('\n');
            }
            s.push_str("}\n");
            s
        }
    }
}

fn render(path: &str, src: &str, ds: &[diagnostics::Diag]) -> Vec<String> {
    ds.iter()
        .map(|d| diagnostics::render(path, src, d))
        .collect()
}

enum Verdict {
    Pass(String),
    Skip(String),
    Fail(Vec<String>),
}

/// `warn-ok` 块：把告警从诊断里摘掉（返回被摘掉的码），只剩错误才会让块变红。
/// 教程里有块故意演示某个告警（如 `W0111`），告警本身就是示例内容。
fn tolerate_warnings(b: &Block, diags: &mut Vec<diagnostics::Diag>) -> Vec<&'static str> {
    if !b.has_flag("warn-ok") {
        return Vec::new();
    }
    let mut codes: Vec<&'static str> = diags
        .iter()
        .filter(|d| d.is_warning())
        .map(|d| d.code)
        .collect();
    diags.retain(|d| !d.is_warning());
    codes.sort();
    codes.dedup();
    codes
}

fn check_block(b: &Block, path: &str, syntax_only: bool) -> Verdict {
    // 项定义和语句混在一起时，两种包装方式都不成立（lx 不支持嵌套 fn），只能跳过
    if shape(b) == Shape::Mixed {
        return Verdict::Skip("含顶层定义与语句，无法独立成编译单元".to_string());
    }

    let src = unit_source(b);
    let want_fail = b.has_flag("should-fail");

    // core 追加在末尾：signatures 阶段会先注册全部 impl，
    // 顺序无关；放在后面不会打乱 `unit_source` 里为了对齐行号加的前导空行。
    let full = format!("{src}{}", crate::module::core_prelude());

    let mut diags = Vec::new();
    let tokens = lexer::lex(&full, &mut diags);
    let program = parser::parse_program(&tokens, &mut diags);
    let mut warned = tolerate_warnings(b, &mut diags);

    if !diags.is_empty() {
        return if want_fail {
            Verdict::Pass(format!("如期报错（{}）", diags[0].code))
        } else {
            Verdict::Fail(render(path, &src, &diags))
        };
    }

    if syntax_only {
        return if want_fail {
            Verdict::Fail(vec![format!(
                "error: {} 标记为 should-fail，但词法+语法检查通过了",
                path
            )])
        } else {
            Verdict::Pass("词法与语法通过".to_string())
        };
    }

    diags.extend(sema::check(&program));
    warned.extend(tolerate_warnings(b, &mut diags));

    if !diags.is_empty() {
        if want_fail {
            return Verdict::Pass(format!("如期报错（{}）", diags[0].code));
        }
        // 出现“未定义名字/类型/trait”通常是引用了上文块里定义的东西，属于正常的跨块依赖
        const DEP_CODES: [&str; 3] = ["LX0206", "LX0207", "LX0249"];
        if diags.iter().any(|d| DEP_CODES.contains(&d.code)) {
            return Verdict::Skip(format!("依赖上文定义的名字（{}）", diags[0].code));
        }
        return Verdict::Fail(render(path, &src, &diags));
    }

    if want_fail {
        return Verdict::Fail(vec![format!(
            "error: {} 标记为 should-fail，但检查通过了",
            path
        )]);
    }

    if warned.is_empty() {
        Verdict::Pass("通过".to_string())
    } else {
        Verdict::Pass(format!("如期告警（{}）", warned.join("、")))
    }
}

/// `lx check <file.md>`：逐块检查；`verify` 时额外执行并核对行尾的 `// 输出` 注释。
pub fn check_md(path: &str, src: &str, syntax_only: bool, verify: bool) -> u8 {
    let blocks = extract(src);
    let lx: Vec<&Block> = blocks.iter().filter(|b| b.is_lx()).collect();
    if lx.is_empty() {
        println!("{path}: 没有 ```lx 代码块");
        return 0;
    }

    let (mut pass, mut skip, mut fail, mut mismatch) = (0usize, 0usize, 0usize, 0usize);
    for (i, b) in lx.iter().enumerate() {
        if b.has_flag("no-run") {
            skip += 1;
            println!("{path}:{}  跳过（标记 no-run）", b.line);
            continue;
        }
        match check_block(b, path, syntax_only) {
            Verdict::Pass(note) => {
                pass += 1;
                if !verify {
                    println!("{path}:{}  通过（{note}）", b.line);
                    continue;
                }
                match verify_block(b, path, i) {
                    Verdict::Pass(v) => {
                        println!("{path}:{}  通过（{note}；输出校验：{v}）", b.line)
                    }
                    Verdict::Skip(v) => {
                        println!("{path}:{}  通过（{note}；输出未校验：{v}）", b.line)
                    }
                    Verdict::Fail(lines) => {
                        mismatch += 1;
                        println!("{path}:{}  检查通过，但输出与注释不符", b.line);
                        for l in lines {
                            eprintln!("{l}");
                        }
                    }
                }
            }
            Verdict::Skip(note) => {
                skip += 1;
                println!("{path}:{}  跳过（{note}）", b.line);
            }
            Verdict::Fail(lines) => {
                fail += 1;
                println!("{path}:{}  失败", b.line);
                for l in lines {
                    eprintln!("{l}");
                }
            }
        }
    }

    if verify {
        println!(
            "{path}: {pass} 通过，{skip} 跳过，{fail} 失败，{mismatch} 个输出不符（共 {} 个 lx 块）",
            lx.len()
        );
    } else {
        println!(
            "{path}: {pass} 通过，{skip} 跳过，{fail} 失败（共 {} 个 lx 块）",
            lx.len()
        );
    }
    if fail > 0 || mismatch > 0 { 1 } else { 0 }
}

/// 一处 `println` 行尾注释所要求的输出行。
struct Want {
    /// 该 `println` 在 `.md` 里的行号
    line: usize,
    /// 期望的逐行输出；空表示这一行不该产生输出
    wants: Vec<String>,
    /// `// 输出 4 行`：只断言行数，不比对内容（多行文本写不进行尾注释）
    count: Option<usize>,
}

/// 从块里提取所有输出期望。任一行无法判定就返回 `None`（整块不校验）。
fn expect_lines(b: &Block) -> Option<Vec<Want>> {
    let mut out = Vec::new();
    for (off, l) in b.code.lines().enumerate() {
        // 整行注释不产生输出；被注释掉的 `// println(...)` 也不算
        if l.trim_start().starts_with("//") {
            continue;
        }
        // `print` 不换行，会把相邻输出拼在一起，行对齐无从谈起
        if l.contains("print(") && !l.contains("println(") {
            return None;
        }
        // `defer println(...)`、`A => println(...)` 这类行同样产生输出
        if !l.contains("println(") {
            continue;
        }
        let md_line = b.line + off;
        let comment = match l.rfind("//") {
            Some(at) => l[at + 2..].trim(),
            None => return None,
        };
        let mut wants = Vec::new();
        let mut count = None;
        if comment.contains("本分支不执行") || comment.contains("不产生输出") {
            // 这一行不产生输出：未命中的分支、未调用的闭包、panic 之前的求值等
        } else if let Some(n) = count_hint(comment) {
            count = Some(n);
        } else if let Some(rest) = comment.split("依次输出").nth(1) {
            wants = literals(rest)?;
        } else {
            let raw = comment.strip_prefix("输出").unwrap_or(comment);
            // `输出 25（dist 返回平方和）`：中文括号里是解释，不是值
            let raw = raw.split('（').next().unwrap_or("").trim();
            wants = literals(raw)?;
        }
        out.push(Want {
            line: md_line,
            wants,
            count,
        });
    }
    Some(out)
}

/// `输出 4 行` / `输出 4 行 <ul> 片段`：只断言行数，不比对内容。
fn count_hint(comment: &str) -> Option<usize> {
    let rest = comment.strip_prefix("输出")?.trim_start();
    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    if digits.is_empty() {
        return None;
    }
    let tail = rest[digits.len()..].trim_start();
    if tail.starts_with('行') {
        digits.parse().ok()
    } else {
        None
    }
}

/// 把注释里的一段文本拆成期望输出行；含中文（即“说明性文字”）时判定不可校验。
fn literals(raw: &str) -> Option<Vec<String>> {
    let raw = raw.trim();
    if raw.is_empty() {
        return Some(Vec::new());
    }
    if (raw.starts_with('"') && raw.ends_with('"') && raw.len() >= 2)
        || (raw.starts_with('\'') && raw.ends_with('\'') && raw.len() >= 2)
    {
        return Some(vec![raw[1..raw.len() - 1].to_string()]);
    }
    let mut vals = Vec::new();
    for tok in raw.split_whitespace() {
        if !is_ascii_literal(tok) {
            return None;
        }
        vals.push(tok.to_string());
    }
    Some(vals)
}

fn is_ascii_literal(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_ascii())
}

/// 块内是否有“非 main 的函数体里出现 println”——这类输出行数取决于调用次数，无法逐行对齐。
fn printfn_in_non_main(b: &Block) -> bool {
    let mut depth = 0i32;
    let mut cur: Option<&str> = None;
    for l in b.code.lines() {
        let t = l.trim_start();
        if depth == 0 && t.starts_with("fn ") {
            cur = Some(t);
        }
        depth += l.matches('{').count() as i32;
        depth -= l.matches('}').count() as i32;
        if depth <= 0 {
            depth = 0;
            if cur.is_some() && !l.contains('{') {
                // 单行 `fn f() { ... }` 已结束
            }
        }
        if depth > 0 && l.contains("println(") {
            if let Some(f) = cur {
                if !f.starts_with("fn main") {
                    return true;
                }
            }
        }
    }
    false
}

fn verify_block(b: &Block, path: &str, idx: usize) -> Verdict {
    // 反例块本来就编译不过，校验对象是诊断而不是运行输出
    if b.has_flag("should-fail") {
        return Verdict::Skip("反例块，只校验诊断".to_string());
    }
    // 多个 defer 后登记先执行，输出顺序与代码行顺序对不上，无法逐行对齐
    if b.code.matches("defer println").count() > 1 {
        return Verdict::Skip("按 defer 逆序执行，输出与代码行序不同".to_string());
    }
    // 没有 fn main 的块（含包 main 的片段）可以跑；纯项块链接不出 main
    if shape(b) == Shape::Items {
        return Verdict::Skip("没有 fn main".to_string());
    }
    if printfn_in_non_main(b) {
        return Verdict::Skip("函数体内有 println，行数取决于调用次数".to_string());
    }
    let Some(wants) = expect_lines(b) else {
        return Verdict::Skip("有 println 缺少可判定的行尾注释".to_string());
    };
    if wants.is_empty() {
        return Verdict::Skip("没有 println".to_string());
    }

    let out = match exec_block(b, path, idx) {
        RunResult::Ok { out, .. } => out,
        RunResult::Unsupported(_) => return Verdict::Skip("超出代码生成覆盖范围".to_string()),
        RunResult::Failed => return Verdict::Skip("块本身跑不通（见 `lx run`）".to_string()),
    };

    let lines: Vec<&str> = out.lines().collect();
    let mut cur = 0usize;
    let mut bad = Vec::new();
    let mut checked = 0usize;
    for w in &wants {
        if let Some(n) = w.count {
            if cur + n > lines.len() {
                bad.push(format!(
                    "error: 输出行数不足\n  --> {path}:{}\n   注释期望 {n} 行，但只剩 {} 行",
                    w.line,
                    lines.len() - cur.min(lines.len())
                ));
                cur = usize::MAX;
                break;
            }
            checked += n;
            cur += n;
            continue;
        }
        for exp in &w.wants {
            checked += 1;
            match lines.get(cur) {
                Some(actual) => {
                    if actual.trim_end() != exp {
                        bad.push(format!(
                            "error: 输出与注释不符\n  --> {path}:{}\n   注释期望 `{exp}`，实际输出 `{}`",
                            w.line,
                            actual.trim_end()
                        ));
                    }
                    cur += 1;
                }
                None => {
                    bad.push(format!(
                        "error: 输出行数不足\n  --> {path}:{}\n   注释期望 `{exp}`，但程序只输出 {} 行",
                        w.line,
                        lines.len()
                    ));
                    cur = usize::MAX;
                    break;
                }
            }
        }
        if cur == usize::MAX {
            break;
        }
    }
    if !bad.is_empty() {
        return Verdict::Fail(bad);
    }
    if cur != lines.len() {
        return Verdict::Fail(vec![format!(
            "error: 有 {} 行输出没有对应注释\n  --> {path}:{}",
            lines.len() - cur,
            b.line
        )]);
    }
    Verdict::Pass(format!("{checked} 行一致"))
}

/// `lx run` 单个块的执行结果。
enum RunResult {
    Ok {
        out: String,
        err: String,
    },
    /// 前端通过，但代码生成还没覆盖（属于实现限制，不算文档错误）
    Unsupported(Vec<String>),
    Failed,
}

/// `lx run <file.md>`：只运行含顶层 `fn main` 的块，输出程序 stdout 并汇总。
pub fn run_md(path: &str, src: &str) -> u8 {
    let blocks = extract(src);
    let lx: Vec<&Block> = blocks.iter().filter(|b| b.is_lx()).collect();
    if lx.is_empty() {
        println!("{path}: 没有 ```lx 代码块");
        return 0;
    }

    let (mut ran, mut skipped, mut failed, mut unsupported) = (0usize, 0usize, 0usize, 0usize);
    for (i, b) in lx.iter().enumerate() {
        if b.has_flag("no-run") || b.has_flag("should-fail") || !b.has_top_main() {
            skipped += 1;
            continue;
        }
        ran += 1;
        println!("\n{path}:{}  运行代码块 #{}", b.line, i + 1);
        match exec_block(b, path, i) {
            RunResult::Ok { out, err } => {
                if !out.trim().is_empty() {
                    println!("{}", out.trim_end());
                }
                if !err.trim().is_empty() {
                    eprintln!("{}", err.trim_end());
                }
            }
            RunResult::Unsupported(lines) => {
                unsupported += 1;
                println!("  跳过：超出代码生成覆盖范围");
                for l in lines {
                    eprintln!("{l}");
                }
            }
            RunResult::Failed => failed += 1,
        }
    }

    println!(
        "{path}: {ran} 块运行（{failed} 失败，{unsupported} 超出代码生成覆盖范围），{skipped} 块跳过（无顶层 fn main 或已标记）"
    );
    if failed > 0 { 1 } else { 0 }
}

fn exec_block(b: &Block, path: &str, idx: usize) -> RunResult {
    // 与 check_block 一致：core 追加在末尾，行号对齐不受影响
    let src = format!("{}{}", unit_source(b), crate::module::core_prelude());

    let mut diags = Vec::new();
    let tokens = lexer::lex(&src, &mut diags);
    let program = parser::parse_program(&tokens, &mut diags);
    if diags.is_empty() {
        diags.extend(sema::check(&program));
    }
    tolerate_warnings(b, &mut diags);
    if !diags.is_empty() {
        for l in render(path, &src, &diags) {
            eprintln!("{l}");
        }
        return RunResult::Failed;
    }

    // §9.3：站点表按文档内偏移还原行号（unit_source 已用空行对齐到 md 行号）
    let (c_src, cg_diags) = codegen::generate_located(&program, &|off| {
        (path.to_string(), diagnostics::line_col(&src, off).0)
    });
    if !cg_diags.is_empty() {
        return RunResult::Unsupported(render(path, &src, &cg_diags));
    }

    let pid = std::process::id();
    let c_path = std::env::temp_dir().join(format!("lx-md{pid}-{idx}.c"));
    let exe_path = std::env::temp_dir().join(format!("lx-md{pid}-{idx}"));
    if let Err(e) = std::fs::write(&c_path, &c_src) {
        eprintln!("error: 写入 `{}` 失败: {e}", c_path.display());
        return RunResult::Failed;
    }

    let cc = std::env::var("CC").unwrap_or_else(|_| "cc".to_string());
    let compiled = std::process::Command::new(&cc)
        .args(["-std=c99", "-O1", "-o"])
        .arg(&exe_path)
        .arg(&c_path)
        .output();
    match compiled {
        Ok(o) if o.status.success() => {}
        Ok(o) => {
            eprintln!("error: `{cc}` 编译失败");
            let err = String::from_utf8_lossy(&o.stderr);
            if !err.trim().is_empty() {
                eprintln!("{}", err.trim_end());
            }
            let _ = std::fs::remove_file(&c_path);
            return RunResult::Failed;
        }
        Err(e) => {
            eprintln!("error: 无法执行 `{cc}`: {e}");
            let _ = std::fs::remove_file(&c_path);
            return RunResult::Failed;
        }
    }

    let result = std::process::Command::new(&exe_path).output();
    let _ = std::fs::remove_file(&exe_path);
    let _ = std::fs::remove_file(&c_path);

    match result {
        Ok(o) => {
            let out = String::from_utf8_lossy(&o.stdout).to_string();
            let err = String::from_utf8_lossy(&o.stderr).to_string();
            if o.status.success() {
                RunResult::Ok { out, err }
            } else {
                if !out.trim().is_empty() {
                    println!("{}", out.trim_end());
                }
                if !err.trim().is_empty() {
                    eprintln!("{}", err.trim_end());
                }
                eprintln!("error: 程序退出码 {:?}", o.status.code());
                RunResult::Failed
            }
        }
        Err(e) => {
            eprintln!("error: 运行生成的程序失败: {e}");
            RunResult::Failed
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extract_keeps_md_line_numbers() {
        let md = "# 标题\n\n```lx\nlet a = 1\n```\n";
        let blocks = extract(md);
        assert_eq!(blocks.len(), 1);
        assert_eq!(blocks[0].line, 4, "代码首行应在第 4 行");
        assert_eq!(blocks[0].code, "let a = 1");
        assert!(blocks[0].is_lx());
    }

    #[test]
    fn warn_ok_block_passes_with_expected_warning() {
        // 被闭包捕获的 drop 类型会得到 W0111；这个坑本身就在演示那条告警
        let body = r###"struct Res { tag: str }
impl Res {
    fn drop() {
        println(`drop-${self.tag}`)
    }
}
fn main() {
    let r = Res { tag: "x" }
    let g = () => r.tag
    println(g())
}"###;
        let plain = format!("```lx\n{body}\n```\n");
        let bs = extract(&plain);
        match check_block(&bs[0], "t.md", false) {
            Verdict::Fail(_) => {}
            _ => panic!("没标 warn-ok 时应因 W0111 变红"),
        }
        let marked = format!("```lx warn-ok\n{body}\n```\n");
        let bs = extract(&marked);
        match check_block(&bs[0], "t.md", false) {
            Verdict::Pass(note) => assert!(note.contains("W0111"), "note = {note}"),
            Verdict::Fail(l) => panic!("warn-ok 应容忍告警：{l:?}"),
            Verdict::Skip(n) => panic!("不应跳过：{n}"),
        }
    }

    #[test]
    fn fence_flags_are_parsed() {
        let md = "```lx should-fail\nlet a = 1\n```\n";
        let blocks = extract(md);
        assert!(blocks[0].is_lx());
        assert!(blocks[0].has_flag("should-fail"));
        assert!(!blocks[0].has_flag("no-run"));
    }

    #[test]
    fn literals_accept_ascii_and_reject_notes() {
        assert_eq!(literals("25").unwrap(), vec!["25".to_string()]);
        assert_eq!(
            literals("\"hello world\"").unwrap(),
            vec!["hello world".to_string()]
        );
        assert_eq!(
            literals("0 1 2 3").unwrap(),
            vec![
                "0".to_string(),
                "1".to_string(),
                "2".to_string(),
                "3".to_string(),
            ]
        );
        // 中文是说明，不是断言
        assert!(literals("dist 返回平方和").is_none());
    }

    #[test]
    fn expect_lines_reads_each_println() {
        let md = "```lx\nprintln(1)  // 输出 1\nprintln(2)  // 输出 2\n```\n";
        let blocks = extract(md);
        let wants = expect_lines(&blocks[0]).expect("应当可判定");
        assert_eq!(wants.len(), 2);
        assert_eq!(wants[0].wants, vec!["1".to_string()]);
        assert_eq!(wants[1].line, 3, "行号应映射回 .md");
    }

    #[test]
    fn expect_lines_ignores_commented_out_println() {
        let md = "```lx\nprintln(1)  // 输出 1\n// println(2)\n```\n";
        let blocks = extract(md);
        let wants = expect_lines(&blocks[0]).expect("应当可判定");
        assert_eq!(wants.len(), 1);
        assert_eq!(wants[0].wants, vec!["1".to_string()]);
    }

    #[test]
    fn expect_lines_accepts_no_output_marker() {
        let md =
            "```lx\nlet f = () => println(1)  // 不产生输出，仅定义\nprintln(2)  // 输出 2\n```\n";
        let blocks = extract(md);
        let wants = expect_lines(&blocks[0]).expect("应当可判定");
        assert_eq!(wants.len(), 2);
        assert!(wants[0].wants.is_empty());
        assert_eq!(wants[1].wants, vec!["2".to_string()]);
    }

    #[test]
    fn expect_lines_accepts_line_count_hint() {
        let md = "```lx\nprintln(x)  // 输出 4 行 <ul> 片段\n```\n";
        let blocks = extract(md);
        let wants = expect_lines(&blocks[0]).expect("应当可判定");
        assert_eq!(wants[0].count, Some(4));
        assert!(wants[0].wants.is_empty());
        // 纯数字不是行数断言
        assert_eq!(count_hint("输出 42"), None);
        assert_eq!(count_hint("输出 2 行"), Some(2));
    }

    #[test]
    fn expect_lines_rejects_missing_comment() {
        let md = "```lx\nprintln(1)\n```\n";
        let blocks = extract(md);
        assert!(expect_lines(&blocks[0]).is_none());
    }
}
