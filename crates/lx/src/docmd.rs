//! Markdown 支持：从 `.md` 里抽取 ```lx 围栏块，逐块做检查或运行。
//!
//! 目的是让教程里的示例成为可执行的样本：语言行为改了而文档没跟上，这里会立刻变红。
//!
//! 每个块独立处理，互不共享上下文，因此：
//! - 含顶层 `fn main` 的块：完整检查 / 可运行；
//! - 含顶层 `fn`/`struct` 等项的块：完整检查（库式代码，不需要 main）；
//! - 纯语句片段：包进 `fn main` 后检查，若引用了上文定义的名字则视为“依赖上文”跳过；
//! - 围栏可带标记：`no-run`（只示意，整块跳过）、`should-fail`（期望检查报错）。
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
    ds.iter().map(|d| diagnostics::render(path, src, d)).collect()
}

enum Verdict {
    Pass(String),
    Skip(String),
    Fail(Vec<String>),
}

fn check_block(b: &Block, path: &str, syntax_only: bool) -> Verdict {
    // 项定义和语句混在一起时，两种包装方式都不成立（lx 不支持嵌套 fn），只能跳过
    if shape(b) == Shape::Mixed {
        return Verdict::Skip("含顶层定义与语句，无法独立成编译单元".to_string());
    }

    let src = unit_source(b);
    let want_fail = b.has_flag("should-fail");

    let mut diags = Vec::new();
    let tokens = lexer::lex(&src, &mut diags);
    let program = parser::parse_program(&tokens, &mut diags);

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

    Verdict::Pass("通过".to_string())
}

/// `lx check <file.md>`：逐块检查。返回 0 全通过 / 1 有失败。
pub fn check_md(path: &str, src: &str, syntax_only: bool) -> u8 {
    let blocks = extract(src);
    let lx: Vec<&Block> = blocks.iter().filter(|b| b.is_lx()).collect();
    if lx.is_empty() {
        println!("{path}: 没有 ```lx 代码块");
        return 0;
    }

    let (mut pass, mut skip, mut fail) = (0usize, 0usize, 0usize);
    for b in &lx {
        if b.has_flag("no-run") {
            skip += 1;
            println!("{path}:{}  跳过（标记 no-run）", b.line);
            continue;
        }
        match check_block(b, path, syntax_only) {
            Verdict::Pass(note) => {
                pass += 1;
                println!("{path}:{}  通过（{note}）", b.line);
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

    println!(
        "{path}: {pass} 通过，{skip} 跳过，{fail} 失败（共 {} 个 lx 块）",
        lx.len()
    );
    if fail > 0 { 1 } else { 0 }
}

/// `lx run` 单个块的执行结果。
enum RunResult {
    Ok,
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
        match run_block(b, path, i) {
            RunResult::Ok => {}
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

fn run_block(b: &Block, path: &str, idx: usize) -> RunResult {
    let src = unit_source(b);

    let mut diags = Vec::new();
    let tokens = lexer::lex(&src, &mut diags);
    let program = parser::parse_program(&tokens, &mut diags);
    if diags.is_empty() {
        diags.extend(sema::check(&program));
    }
    if !diags.is_empty() {
        for l in render(path, &src, &diags) {
            eprintln!("{l}");
        }
        return RunResult::Failed;
    }

    let (c_src, cg_diags) = codegen::generate(&program);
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
            let out = String::from_utf8_lossy(&o.stdout);
            if !out.trim().is_empty() {
                println!("{}", out.trim_end());
            }
            let err = String::from_utf8_lossy(&o.stderr);
            if !err.trim().is_empty() {
                eprintln!("{}", err.trim_end());
            }
            if o.status.success() {
                RunResult::Ok
            } else {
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
