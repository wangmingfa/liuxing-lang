//! Markdown 支持：从 `.md` 里抽取 ```lx 围栏块，逐块做检查或运行。
//!
//! 目的是让教程里的示例成为可执行的样本：语言行为改了而文档没跟上，这里会立刻变红。
//!
//! 每个块独立处理，互不共享上下文，因此：
//! - 含顶层 `fn main` 的块：完整检查 / 可运行；
//! - 含顶层 `fn`/`struct` 等项的块：完整检查（库式代码，不需要 main）；
//! - 纯语句片段：包进 `fn main` 后检查，若引用了上文定义的名字则视为“依赖上文”跳过；
//! - 围栏可带标记：`no-run`（只示意，整块跳过）、`should-fail`（期望检查报错）、
//!   `warn-ok`（块本身就在演示某个告警，告警不算文档缺陷）、`should-panic`（期望运行时
//!   非零退出，正常退出反而算失败，与 `#[should_panic]` 同义）。标记按词精确匹配，
//!   不认识的标记（如手滑写成 `lx warn`）直接报错，不会静默退化成普通块。
//!
//! 诊断的行号会映射回 `.md` 的真实行号（在单元源码前补空行实现）。

use crate::{codegen, diagnostics, dslcfg, lexer, parser, sema};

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

    /// 围栏上不认识的标记（单词精确匹配，所以 `lx warn` 这类手滑不会命中任何标记，
    /// 会被当成普通 `lx` 块——那块的告警就静默判失败了）。交给调用方报错，别吞。
    fn unknown_flags(&self) -> Vec<&str> {
        if !self.is_lx() {
            return Vec::new();
        }
        self.info
            .split_whitespace()
            .skip(1)
            .filter(|w| !KNOWN_FLAGS.contains(w))
            .collect()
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

/// 围栏上认识的标记（`lx <标记> ...` 的后续单词）。
/// 不在这里的单词一律报错：谁手滑写 `lx warn`，那块就会静默退化成普通 `lx` 块。
const KNOWN_FLAGS: [&str; 4] = ["no-run", "should-fail", "warn-ok", "should-panic"];

/// `lx test` 从 `.lx` 源码里抽出来的一个文档示例。
///
/// 与 [`Block`] 分开：`Block` 是 Markdown 里的块（行号指 `.md`），这里的行号指
/// 源文件本身，字段也已经按「能不能当程序跑」判过了。
pub(crate) struct DocBlock {
    /// 代码首行在源文件里的行号（1 起始）
    pub line: usize,
    /// 围栏上不认识的标记（`lx test` 直接报错，与 `lx check` 一个口径）
    pub unknown: Vec<String>,
    /// 标了 `no-run`：纯示意，跳过
    pub no_run: bool,
    /// 标了 `should-fail`：期望编不过，编过了反而算失败
    pub should_fail: bool,
    /// 标了 `should-panic`：期望运行非零退出（panic），正常退出反而算失败
    pub should_panic: bool,
    /// 包好 `fn main` 的可执行源码；`None` 表示只有项定义、没有可跑的东西
    pub unit: Option<String>,
}

/// 顶层项的关键字。`const` 只能出现在项位置（语句位置是 `let`），所以它
/// 和别的项一样算「块自带定义」；但 `let` 不能列进来——它在语句位置是
/// 绝大多数教程块的写法，列进来会把纯语句块误判成 `Mixed` 而整块跳过。
const ITEM_KWS: [&str; 14] = [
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
    "const ",
    "pub const ",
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

/// 把 `///` / `//!` 注释剥成纯文本，非注释行留空——行号与原文件一一对应，
/// 后面 `extract` 给出的行号就直接是源文件的行号。
fn doc_source(src: &str) -> String {
    let mut out = String::with_capacity(src.len());
    for line in src.lines() {
        let t = line.trim_start();
        if let Some(rest) = t.strip_prefix("///").or_else(|| t.strip_prefix("//!")) {
            out.push_str(rest.strip_prefix(' ').unwrap_or(rest));
        }
        out.push('\n');
    }
    out
}

/// `lx test` 用：抽 `.lx` 源码注释里的 ```lx 块。
///
/// 只认 `///` 与 `//!` 两种行注释（块注释 `/** */` 不处理）。围栏标记与
/// `lx check` 共用一套：`no-run` 跳过、`should-fail` 反过来判、`warn-ok` 摘告警。
pub(crate) fn doc_blocks_of(src: &str) -> Vec<DocBlock> {
    extract(&doc_source(src))
        .into_iter()
        .filter(|b| b.is_lx())
        .map(|b| DocBlock {
            line: b.line,
            unknown: b.unknown_flags().into_iter().map(str::to_string).collect(),
            no_run: b.has_flag("no-run"),
            should_fail: b.has_flag("should-fail"),
            should_panic: b.has_flag("should-panic"),
            // 只有项定义的块没有 `fn main`，单独成程序链接不过；这类块归 `lx check`
            // 管（那边只做检查不链接），这里跳过。
            unit: match shape(&b) {
                Shape::Items => None,
                _ => Some(unit_source(&b)),
            },
        })
        .collect()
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
        .map(|d| diagnostics::render_terminal(path, src, d))
        .collect()
}

enum Verdict {
    Pass(String),
    Skip(String),
    /// 前端通过、输出无法校验：代码生成还没覆盖（实现限制，不是文档错误）。
    /// 与 `Skip` 分开计数，免得「跳过」变成一个什么都装的筐。
    Unsupported(String),
    /// 输出与注释对不上
    Fail(Vec<String>),
    /// 块跑不通（编译失败 / 运行非零退出）：连「输出对不对」都没得谈
    RunFail(Vec<String>),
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

/// 未知围栏标记的诊断（`lx warn` 这类手滑）。
/// 原先按词精确匹配，写错就命中不了任何标记、静默退化成普通 `lx` 块，
/// 块里的告警于是被当成文档缺陷——报错比默默跑偏更接近真实意图。
fn unknown_flag_error(b: &Block, path: &str) -> Option<Vec<String>> {
    let bad = b.unknown_flags();
    if bad.is_empty() {
        return None;
    }
    Some(vec![format!(
        "error: 未知的围栏标记 `{}`
  --> {path}:{}
   可用标记：{}",
        bad.join("`、`"),
        b.line,
        KNOWN_FLAGS.join("、")
    )])
}

/// 「未定义名字/类型/trait」这三个码既可能是引用了上文块定义的东西，也可能是
/// 快路径的 prelude 少拼了 core 模块；后者由 `module::is_core_declared` 分辨。
const DEP_CODES: [&str; 3] = ["LX0206", "LX0207", "LX0249"];

/// 一次块检查的结果。`Escalate` 表示基础层 prelude 不够，要换全量 prelude 重查。
enum Attempt {
    Done(Verdict),
    Escalate,
}

// ---- prelude 复用（设计稿《流星语言文档块检查prelude复用设计-v1》）----------------
//
// 进程内 prelude（全量 `mod core { … }`）只 lex/parse/sema 一次，得到冻结基线
// `sema::PreludeEnv`；每块在基线上 clone 一份 `Checker` 只查块自己。基线构建约
// 140 ms，按「本次 `check` 要查的 md 块总数」决定是否启用：少于阈值（单篇小 md）
// 走原来的分层子集路径，别为了 1 个块白付 140 ms。

/// 启用复用的最小 md 块数：8 块时复用 ≈146 ms，分层子集 ≈240 ms。
const PRELUDE_REUSE_MIN_BLOCKS: usize = 8;

static REUSE_ELIGIBLE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// 由 `check` 在开始检查前设置：本次要检查的 md 块总数够不够摊平基线成本。
pub fn configure_prelude_reuse(total_md_blocks: usize) {
    REUSE_ELIGIBLE.store(
        total_md_blocks >= PRELUDE_REUSE_MIN_BLOCKS,
        std::sync::atomic::Ordering::Relaxed,
    );
}

/// 统计一份 md 里「真会被检查」的 lx 块数（`no-run` 与混合形状的块不算）。
pub fn count_checkable_blocks(src: &str) -> usize {
    extract(src)
        .iter()
        .filter(|b| b.is_lx() && !b.has_flag("no-run") && shape(b) != Shape::Mixed)
        .count()
}

/// 逃生开关 `LX_DOC_FULL_PRELUDE=1`：逐块拼全量 prelude（优化前行为，对拍/排障用）。
fn full_prelude_requested() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(
        || matches!(std::env::var("LX_DOC_FULL_PRELUDE"), Ok(v) if !v.is_empty() && v != "0"),
    )
}

/// prelude 复用是否启用：`LX_DOC_PRELUDE_REUSE=1/0` 显式强制，否则看块数阈值。
fn reuse_enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(
        || match std::env::var("LX_DOC_PRELUDE_REUSE").ok().as_deref() {
            Some("1") | Some("true") => true,
            Some("0") | Some("false") => false,
            _ => REUSE_ELIGIBLE.load(std::sync::atomic::Ordering::Relaxed),
        },
    )
}

/// 全量 prelude 的冻结基线（进程级一次）。core 自身前端/检查有诊断时返回 `None`
/// 并告警一次，调用方退回不依赖基线的路径——绝不静默吞掉 core 的问题。
fn prelude_env() -> Option<&'static std::sync::Arc<sema::PreludeEnv>> {
    static ENV: std::sync::OnceLock<Option<std::sync::Arc<sema::PreludeEnv>>> =
        std::sync::OnceLock::new();
    ENV.get_or_init(|| {
        let text = crate::module::core_prelude();
        let mut diags = Vec::new();
        let tokens = lexer::lex(&text, &mut diags);
        let prog =
            parser::parse_program_with_dsl(&tokens, &mut diags, &dslcfg::DslConfig::default());
        if !diags.is_empty() {
            eprintln!(
                "warning: 预置标准库 prelude 自身前端报错（{}），文档块退回分层子集路径",
                diags[0].code
            );
            return None;
        }
        match sema::PreludeEnv::build(&prog) {
            Some(env) => Some(std::sync::Arc::new(env)),
            None => {
                eprintln!("warning: 预置标准库 prelude 自身检查未通过，文档块退回分层子集路径");
                None
            }
        }
    })
    .as_ref()
}

fn check_block(b: &Block, path: &str, syntax_only: bool, cfg: &dslcfg::DslConfig) -> Verdict {
    // 项定义和语句混在一起时，两种包装方式都不成立（lx 不支持嵌套 fn），只能跳过
    if shape(b) == Shape::Mixed {
        return Verdict::Skip("含顶层定义与语句，无法独立成编译单元".to_string());
    }

    let src = unit_source(b);
    // 1) prelude 复用：主路径（`--syntax-only` 用不上 sema；两个逃生开关优先）
    //    `mod core` 的块会与基线键撞名，极罕见，交回旧路径保证结论一致。
    if !syntax_only
        && !full_prelude_requested()
        && reuse_enabled()
        && !src.contains("mod core")
        && let Some(env) = prelude_env()
    {
        return attempt_block_reuse(b, path, cfg, &src, env);
    }
    // 2) 原路径：分层子集快路径 + 缺名回退全量（条目 51）
    let first = attempt_block(b, path, syntax_only, cfg, &src, false);
    match first {
        Attempt::Done(v) => v,
        // 基础层漏拼了块用到的模块：用全量 prelude 重查，结论以全量为准
        Attempt::Escalate => match attempt_block(b, path, syntax_only, cfg, &src, true) {
            Attempt::Done(v) => v,
            Attempt::Escalate => unreachable!("全量 prelude 不会要求再升级"),
        },
    }
}

/// 在冻结的 prelude 基线上检查一个块：块源码不拼 prelude，只 lex/parse 块自己。
/// 判定口径与「块 + 全量 prelude 拼接」路径（`LX_DOC_FULL_PRELUDE=1`）逐字一致。
fn attempt_block_reuse(
    b: &Block,
    path: &str,
    cfg: &dslcfg::DslConfig,
    src: &str,
    env: &sema::PreludeEnv,
) -> Verdict {
    let want_fail = b.has_flag("should-fail");

    let mut diags = Vec::new();
    let tokens = lexer::lex(src, &mut diags);
    let program = parser::parse_program_with_dsl(&tokens, &mut diags, cfg);
    let mut warned = tolerate_warnings(b, &mut diags);

    if !diags.is_empty() {
        // 词法/语法错误与 prelude 无关
        return if want_fail {
            Verdict::Pass(format!("如期报错（{}）", diags[0].code))
        } else {
            Verdict::Fail(render(path, src, &diags))
        };
    }

    diags.extend(sema::check_after(env, &program));
    // 丢弃豁免审计（设计稿 §7.3）：文档块里的行内标记同样生效
    crate::lint::audit(&mut diags, src, path);
    warned.extend(tolerate_warnings(b, &mut diags));

    if !diags.is_empty() {
        if want_fail {
            Verdict::Pass(format!("如期报错（{}）", diags[0].code))
        } else if diags.iter().any(|d| DEP_CODES.contains(&d.code)) {
            // 出现“未定义名字/类型/trait”通常是引用了上文块里定义的东西，属于正常的跨块依赖
            Verdict::Skip(format!("依赖上文定义的名字（{}）", diags[0].code))
        } else {
            Verdict::Fail(render(path, src, &diags))
        }
    } else if want_fail {
        Verdict::Fail(vec![format!(
            "error: {} 标记为 should-fail，但检查通过了",
            path
        )])
    } else if warned.is_empty() {
        Verdict::Pass("通过".to_string())
    } else {
        Verdict::Pass(format!("如期告警（{}）", warned.join("、")))
    }
}

/// 用一份 prelude 检查一个块。`full` 为真时拼全量 core，否则只拼 `CORE_BASE`。
fn attempt_block(
    b: &Block,
    path: &str,
    syntax_only: bool,
    cfg: &dslcfg::DslConfig,
    src: &str,
    full: bool,
) -> Attempt {
    // 逃生开关：怀疑快路径误判时 `LX_DOC_FULL_PRELUDE=1` 全量跑，行为和优化前一致
    let use_full = full || full_prelude_requested();
    // core 追加在末尾：signatures 阶段会先注册全部 impl，顺序无关；
    // 放在后面不会打乱 `unit_source` 里为了对齐行号加的前导空行。
    let prelude = if use_full {
        crate::module::core_prelude()
    } else {
        crate::module::core_prelude_base()
    };
    let text = format!("{src}{prelude}");

    let want_fail = b.has_flag("should-fail");

    let mut diags = Vec::new();
    let tokens = lexer::lex(&text, &mut diags);
    let program = parser::parse_program_with_dsl(&tokens, &mut diags, cfg);
    let mut warned = tolerate_warnings(b, &mut diags);

    if !diags.is_empty() {
        // 词法/语法错误与 prelude 内容无关，不必升级重查
        return Attempt::Done(if want_fail {
            Verdict::Pass(format!("如期报错（{}）", diags[0].code))
        } else {
            Verdict::Fail(render(path, src, &diags))
        });
    }

    if syntax_only {
        return Attempt::Done(if want_fail {
            Verdict::Fail(vec![format!(
                "error: {} 标记为 should-fail，但词法+语法检查通过了",
                path
            )])
        } else {
            Verdict::Pass("词法与语法通过".to_string())
        });
    }

    diags.extend(sema::check(&program));
    // 丢弃豁免审计（设计稿 §7.3）：文档块里的行内标记同样生效
    crate::lint::audit(&mut diags, &text, path);
    warned.extend(tolerate_warnings(b, &mut diags));

    // 快路径下：缺失的名字 core 里明明有 → 是我们少拼了模块，不是跨块依赖
    if !use_full && mentions_core_name(&diags) {
        return Attempt::Escalate;
    }

    Attempt::Done(if !diags.is_empty() {
        if want_fail {
            Verdict::Pass(format!("如期报错（{}）", diags[0].code))
        } else if diags.iter().any(|d| DEP_CODES.contains(&d.code)) {
            // 出现“未定义名字/类型/trait”通常是引用了上文块里定义的东西，属于正常的跨块依赖
            Verdict::Skip(format!("依赖上文定义的名字（{}）", diags[0].code))
        } else {
            Verdict::Fail(render(path, src, &diags))
        }
    } else if want_fail {
        Verdict::Fail(vec![format!(
            "error: {} 标记为 should-fail，但检查通过了",
            path
        )])
    } else if warned.is_empty() {
        Verdict::Pass("通过".to_string())
    } else {
        Verdict::Pass(format!("如期告警（{}）", warned.join("、")))
    })
}

/// 诊断里的缺失名字是否有 core 声明过的。
///
/// 诊断文案把名字裹在反引号里（`未定义的名字 \`foo\`` / `未知类型 \`core::json::Json\``），
/// 逐个反引号段取出来按 `::` 切开比对；命中就说明 prelude 少了模块。
fn mentions_core_name(diags: &[diagnostics::Diag]) -> bool {
    for d in diags {
        if !DEP_CODES.contains(&d.code) {
            continue;
        }
        let mut rest = d.msg.as_str();
        while let Some(i) = rest.find('`') {
            let tail = &rest[i + 1..];
            let Some(j) = tail.find('`') else { break };
            if tail[..j].split("::").any(crate::module::is_core_declared) {
                return true;
            }
            rest = &tail[j + 1..];
        }
    }
    false
}

/// `lx check <file.md>`：逐块检查；`verify` 时额外执行并核对行尾的 `// 输出` 注释。
/// 一个 lx 代码块的检查产物：输出行按块攒着，全部回收后再按原顺序打印。
///
/// `lx check --verify-output` 要跑上千个块，每块的耗时几乎全在 `cc`（生成的 C 约 7 千行，
/// 大头是运行时），而块与块互不依赖，所以按 `parallel_map` 并行；但诊断顺序必须稳定
/// （人和 CI 都按 `.md` 行号读），所以 worker 只写本地缓冲，回填时按索引保序。
struct BlockOut {
    /// `(verbose_only, line)`：通过/跳过行只在 `--verbose` 打印，失败行默认也打印。
    out: Vec<(bool, String)>,
    err: Vec<String>,
    pass: usize,
    skip: usize,
    unsupported: usize,
    fail: usize,
    mismatch: usize,
}

impl BlockOut {
    fn always(&mut self, line: String) {
        self.out.push((false, line));
    }

    fn verbose(&mut self, line: String) {
        self.out.push((true, line));
    }
}

pub fn check_md(
    path: &str,
    src: &str,
    syntax_only: bool,
    verify: bool,
    dsl: &dslcfg::LoadedConfig,
) -> crate::CheckBuf {
    check_md_jobs(path, src, syntax_only, verify, crate::default_jobs(), dsl)
}

/// `jobs` 个 worker 跑完同一份 `.md` 里的全部 lx 块。`jobs = 1` 与并行版输出逐字节一致。
/// 输出写进 `CheckBuf` 返回，由 `check` 按文件顺序统一回放（并行多文件时不交错）。
pub fn check_md_jobs(
    path: &str,
    src: &str,
    syntax_only: bool,
    verify: bool,
    jobs: usize,
    dsl: &dslcfg::LoadedConfig,
) -> crate::CheckBuf {
    let mut buf = crate::CheckBuf::default();
    let cfg_errors = diagnostics::error_count(&dsl.diags);
    for block in crate::render_config_diags(dsl) {
        buf.errln(block.trim_end());
    }
    let blocks = extract(src);
    let lx: Vec<&Block> = blocks.iter().filter(|b| b.is_lx()).collect();
    if lx.is_empty() {
        buf.stats.is_md = true;
        buf.stats.errors = cfg_errors;
        if cfg_errors > 0 {
            buf.set_rc(1);
        }
        buf.voutln(format!("{path}: 没有 ```lx 代码块"));
        return buf;
    }

    let outs = crate::parallel_map(lx.len(), jobs, |i| {
        check_one(lx[i], path, i, syntax_only, verify, &dsl.config)
    });
    let (mut pass, mut skip, mut unsupported, mut fail, mut mismatch) =
        (0usize, 0usize, 0usize, 0usize, 0usize);
    for o in &outs {
        for (verbose_only, l) in &o.out {
            if *verbose_only {
                buf.voutln(l);
            } else {
                buf.outln(l);
            }
        }
        for l in &o.err {
            buf.errln(l);
        }
        pass += o.pass;
        skip += o.skip;
        unsupported += o.unsupported;
        fail += o.fail;
        mismatch += o.mismatch;
    }

    if verify {
        buf.voutln(format!(
            "{path}: {pass} 通过，{skip} 跳过，{unsupported} 未覆盖，{fail} 失败，{mismatch} 个输出不符（共 {} 个 lx 块）",
            lx.len()
        ));
    } else {
        buf.voutln(format!(
            "{path}: {pass} 通过，{skip} 跳过，{fail} 失败（共 {} 个 lx 块）",
            lx.len()
        ));
    }
    buf.stats = crate::CheckStats {
        is_md: true,
        errors: fail + mismatch + cfg_errors,
        warnings: 0,
        blocks_pass: pass,
        blocks_skip: skip,
        blocks_fail: fail,
        blocks_mismatch: mismatch,
        blocks_unsupported: unsupported,
    };
    buf.set_rc(if fail > 0 || mismatch > 0 || cfg_errors > 0 {
        1
    } else {
        0
    });
    buf
}

/// 单块检查（原 `check_md` 循环体搬入）。只把 `println!`/`eprintln!` 换成写进本地缓冲、
/// `continue` 换成 `return o`，判定逻辑一字未动。
fn check_one(
    b: &Block,
    path: &str,
    i: usize,
    syntax_only: bool,
    verify: bool,
    cfg: &dslcfg::DslConfig,
) -> BlockOut {
    let mut o = BlockOut {
        out: Vec::new(),
        err: Vec::new(),
        pass: 0,
        skip: 0,
        unsupported: 0,
        fail: 0,
        mismatch: 0,
    };
    if let Some(bad) = unknown_flag_error(b, path) {
        o.fail += 1;
        o.always(format!("{path}:{}  失败", b.line));
        for l in bad {
            o.err.push(format!("{l}"));
        }
        return o;
    }
    if b.has_flag("no-run") {
        o.skip += 1;
        o.verbose(format!("{path}:{}  跳过（标记 no-run）", b.line));
        return o;
    }
    match check_block(b, path, syntax_only, cfg) {
        Verdict::Pass(note) => {
            o.pass += 1;
            if !verify {
                o.verbose(format!("{path}:{}  通过（{note}）", b.line));
                return o;
            }
            match verify_block(b, path, i, cfg) {
                Verdict::Pass(v) => {
                    o.verbose(format!("{path}:{}  通过（{note}；输出校验：{v}）", b.line))
                }
                Verdict::Skip(v) => o.verbose(format!(
                    "{path}:{}  通过（{note}；输出未校验：{v}）",
                    b.line
                )),
                Verdict::Unsupported(v) => {
                    o.unsupported += 1;
                    o.verbose(format!(
                        "{path}:{}  通过（{note}；输出未校验：{v}）",
                        b.line
                    ))
                }
                Verdict::Fail(lines) => {
                    o.mismatch += 1;
                    o.always(format!("{path}:{}  检查通过，但输出与注释不符", b.line));
                    for l in lines {
                        o.err.push(format!("{l}"));
                    }
                }
                Verdict::RunFail(lines) => {
                    o.fail += 1;
                    o.always(format!("{path}:{}  失败（代码块没跑通）", b.line));
                    for l in lines {
                        o.err.push(format!("{l}"));
                    }
                }
            }
        }
        Verdict::Skip(note) => {
            o.skip += 1;
            o.verbose(format!("{path}:{}  跳过（{note}）", b.line));
        }
        Verdict::Unsupported(note) => {
            o.skip += 1;
            o.verbose(format!("{path}:{}  跳过（{note}）", b.line));
        }
        Verdict::Fail(lines) => {
            o.fail += 1;
            o.always(format!("{path}:{}  失败", b.line));
            for l in lines {
                o.err.push(format!("{l}"));
            }
        }
        Verdict::RunFail(lines) => {
            o.fail += 1;
            o.always(format!("{path}:{}  失败（代码块没跑通）", b.line));
            for l in lines {
                o.err.push(format!("{l}"));
            }
        }
    }
    o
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

fn verify_block(b: &Block, path: &str, idx: usize, cfg: &dslcfg::DslConfig) -> Verdict {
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
    // 标了 `should-panic`：示例本身就是反例（越界、没兜底的 `match`…），
    // 期望它跑起来、然后非零退出。判定对象是「panic 有没有发生」，输出不参与核对，
    // 所以也不需要每行 `println` 都写 `// 输出`。
    let should_panic = b.has_flag("should-panic");
    let wants = if should_panic {
        Vec::new()
    } else {
        let Some(wants) = expect_lines(b) else {
            return Verdict::Skip("有 println 缺少可判定的行尾注释".to_string());
        };
        if wants.is_empty() {
            return Verdict::Skip("没有 println".to_string());
        }
        wants
    };

    let (out, warned) = match exec_block(b, path, idx, cfg) {
        RunResult::Ok { out, warned, .. } => {
            if should_panic {
                return Verdict::RunFail(vec![format!(
                    "error: 块标记为 should-panic，但正常退出（退出码 0）\n  --> {path}:{}\n   要演示 panic 就把触发它的语句写进块里，否则去掉这个标记",
                    b.line
                )]);
            }
            (out, warned)
        }
        RunResult::Unsupported(lines) => {
            for l in lines {
                eprintln!("{l}");
            }
            return Verdict::Unsupported("超出代码生成覆盖范围".to_string());
        }
        // 跑不通（编不过 / 链接不过）连「示例对不对」都没得谈：算失败。
        // 以前这里降级成跳过，于是运行期 panic 的示例会被静默放行（08 章 drain 那条
        // 就是这么漏了两天）。
        RunResult::Broken => {
            return Verdict::RunFail(vec![format!(
                "error: 代码块跑不通（编译或运行准备失败，见上方诊断）\n  --> {path}:{}",
                b.line
            )]);
        }
        RunResult::Exited { code, err, .. } => {
            if should_panic {
                return Verdict::Pass(format!("如期非零退出（{}）", exit_code_text(code)));
            }
            let mut lines = vec![format!(
                "error: 代码块运行时退出码 {}（示例应当正常跑完；要演示 panic 就在围栏写 should-panic）\n  --> {path}:{}",
                exit_code_text(code),
                b.line
            )];
            for l in tail_lines(&err, 3) {
                lines.push(format!("   {l}"));
            }
            return Verdict::RunFail(lines);
        }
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
    if warned.is_empty() {
        Verdict::Pass(format!("{checked} 行一致"))
    } else {
        Verdict::Pass(format!(
            "{checked} 行一致；摘掉告警（{}）",
            warned.join("、")
        ))
    }
}

/// `lx run` 单个块的执行结果。
enum RunResult {
    Ok {
        out: String,
        err: String,
        /// `warn-ok` 块被摘掉的告警码（空 = 没告警）
        warned: Vec<&'static str>,
    },
    /// 前端通过，但代码生成还没覆盖（属于实现限制，不算文档错误）
    Unsupported(Vec<String>),
    /// 块本身没跑起来：编译失败、`cc` 不可用、进程起不来
    Broken,
    /// 跑起来了，但退出码非 0（panic / `assert` 失败 / `main` 返回错误）
    Exited {
        out: String,
        err: String,
        /// `None` = 被信号终止
        code: Option<i32>,
    },
}

/// 退出码的展示形式（`None` 是被信号杀掉，别打印成 `None`）
fn exit_code_text(code: Option<i32>) -> String {
    match code {
        Some(n) => n.to_string(),
        None => "信号终止".to_string(),
    }
}

/// 取 stderr 末尾 `n` 行非空内容：panic 消息通常在最后一行
fn tail_lines(s: &str, n: usize) -> Vec<&str> {
    let all: Vec<&str> = s.lines().filter(|l| !l.trim().is_empty()).collect();
    let start = all.len().saturating_sub(n);
    all[start..].to_vec()
}

/// `lx run <file.md>`：只运行含顶层 `fn main` 的块，输出程序 stdout 并汇总。
pub fn run_md(path: &str, src: &str) -> u8 {
    let dsl = crate::load_dsl_config(path);
    if dsl.has_errors() {
        for block in crate::render_config_diags(&dsl) {
            eprintln!("{}", block.trim_end());
        }
        eprintln!("{} 个错误", diagnostics::error_count(&dsl.diags));
        return 1;
    }
    let blocks = extract(src);
    let lx: Vec<&Block> = blocks.iter().filter(|b| b.is_lx()).collect();
    if lx.is_empty() {
        println!("{path}: 没有 ```lx 代码块");
        return 0;
    }

    let (mut ran, mut skipped, mut failed, mut unsupported) = (0usize, 0usize, 0usize, 0usize);
    for (i, b) in lx.iter().enumerate() {
        if let Some(bad) = unknown_flag_error(b, path) {
            failed += 1;
            for l in bad {
                eprintln!("{l}");
            }
            continue;
        }
        if b.has_flag("no-run") || b.has_flag("should-fail") || !b.has_top_main() {
            skipped += 1;
            continue;
        }
        ran += 1;
        println!("\n{path}:{}  运行代码块 #{}", b.line, i + 1);
        match exec_block(b, path, i, &dsl.config) {
            RunResult::Ok { out, err, warned } => {
                if b.has_flag("should-panic") {
                    failed += 1;
                    println!("  标记 should-panic，但正常退出（退出码 0）");
                }
                if !warned.is_empty() {
                    println!("  摘掉告警（{}）", warned.join("、"));
                }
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
            RunResult::Broken => {
                failed += 1;
                println!("  跑不通（见上方诊断）");
            }
            RunResult::Exited { out, err, code } => {
                if !out.trim().is_empty() {
                    println!("{}", out.trim_end());
                }
                if !err.trim().is_empty() {
                    eprintln!("{}", err.trim_end());
                }
                if b.has_flag("should-panic") {
                    println!("  如期非零退出（{}）", exit_code_text(code));
                } else {
                    failed += 1;
                    println!("  退出码 {}（示例应当正常跑完）", exit_code_text(code));
                }
            }
        }
    }

    println!(
        "{path}: {ran} 块运行（{failed} 失败，{unsupported} 超出代码生成覆盖范围），{skipped} 块跳过（无顶层 fn main 或已标记）"
    );
    if failed > 0 { 1 } else { 0 }
}

fn exec_block(b: &Block, path: &str, idx: usize, cfg: &dslcfg::DslConfig) -> RunResult {
    // 与 check_block 一致：core 追加在末尾，行号对齐不受影响
    let src = format!("{}{}", unit_source(b), crate::module::core_prelude());

    let mut diags = Vec::new();
    let tokens = lexer::lex(&src, &mut diags);
    let program = parser::parse_program_with_dsl(&tokens, &mut diags, cfg);
    let mut program = program;
    if diags.is_empty() {
        // 构建路径：归一命名实参/默认值，codegen 只看位置实参
        let (lowered, sema_diags) = sema::check_and_lower(&program);
        program = lowered;
        diags.extend(sema_diags);
        // 丢弃豁免审计（设计稿 §7.3）
        crate::lint::audit(&mut diags, &src, path);
    }
    let warned = tolerate_warnings(b, &mut diags);
    if !diags.is_empty() {
        for l in render(path, &src, &diags) {
            eprintln!("{l}");
        }
        return RunResult::Broken;
    }

    // §9.3：站点表按文档内偏移还原行号（unit_source 已用空行对齐到 md 行号）
    let (c_src, cg_diags) = codegen::generate_located(&program, &|off| {
        (path.to_string(), diagnostics::line_col(&src, off).0)
    });
    if !cg_diags.is_empty() {
        return RunResult::Unsupported(render(path, &src, &cg_diags));
    }

    let pid = std::process::id();
    // 临时文件名必须每块唯一：单测是并发跑的，只带 `pid + idx` 会让不同文件里
    // 序号相同的块互相踩（表现为随机的「编译失败」）。
    static SEQ: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let c_path = std::env::temp_dir().join(format!("lx-md{pid}-{idx}-{seq}.c"));
    let exe_path = std::env::temp_dir().join(format!("lx-md{pid}-{idx}-{seq}"));
    if let Err(e) = std::fs::write(&c_path, &c_src) {
        eprintln!("error: 写入 `{}` 失败: {e}", c_path.display());
        return RunResult::Broken;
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
            return RunResult::Broken;
        }
        Err(e) => {
            eprintln!("error: 无法执行 `{cc}`: {e}");
            let _ = std::fs::remove_file(&c_path);
            return RunResult::Broken;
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
                RunResult::Ok { out, err, warned }
            } else {
                // 不在这里打印：`should-panic` 块的「非零退出」是预期结果，
                // 由调用方决定算通过还是算失败（以及怎么措辞）。
                RunResult::Exited {
                    out,
                    err,
                    code: o.status.code(),
                }
            }
        }
        Err(e) => {
            eprintln!("error: 运行生成的程序失败: {e}");
            RunResult::Broken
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
    fn doc_blocks_align_to_source_lines() {
        // 第 7 行是代码首行：注释前缀剥掉后行号不变，诊断才能落到真实位置
        let src = "fn helper(): i32 {\n    1\n}\n\n/// 示例：\n/// ```lx\n/// println(helper())\n/// ```\nfn main() {}\n";
        let blocks = doc_blocks_of(src);
        assert_eq!(blocks.len(), 1);
        assert_eq!(blocks[0].line, 7);
        let unit = blocks[0].unit.as_deref().expect("语句块应可执行");
        let lines: Vec<&str> = unit.lines().collect();
        assert_eq!(lines[5], "fn main() {", "包装的 main 占了第 6 行");
        assert_eq!(lines[6], "println(helper())", "代码仍落在原行号 7");
    }

    #[test]
    fn doc_blocks_flags_and_shapes() {
        let src = "\
/// ```lx no-run
/// println(1)
/// ```
/// ```lx should-fail
/// let x = 1 + \"s\"
/// ```
/// ```lx
/// struct P { x: i32 }
/// ```
fn main() {}
";
        let blocks = doc_blocks_of(src);
        assert_eq!(blocks.len(), 3);
        assert!(blocks[0].no_run, "no-run 要认出来");
        assert!(blocks[1].should_fail, "should-fail 要认出来");
        assert!(
            blocks[2].unit.is_none(),
            "只有项定义的块不当程序跑（归 lx check）"
        );
        assert!(blocks[0].unknown.is_empty());
    }

    #[test]
    fn doc_blocks_unknown_flag_reported() {
        let src = "/// ```lx warn\n/// println(1)\n/// ```\nfn main() {}\n";
        let blocks = doc_blocks_of(src);
        assert_eq!(blocks.len(), 1);
        assert_eq!(blocks[0].unknown, vec!["warn".to_string()]);
    }

    #[test]
    fn doc_blocks_ignore_non_lx_fences() {
        let src = "/// ```text\n/// 不是代码\n/// ```\n/// ```lx\n/// println(1)\n/// ```\nfn main() {}\n";
        let blocks = doc_blocks_of(src);
        assert_eq!(blocks.len(), 1, "只认 lx 围栏");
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
        match check_block(&bs[0], "t.md", false, &dslcfg::DslConfig::default()) {
            Verdict::Fail(_) => {}
            _ => panic!("没标 warn-ok 时应因 W0111 变红"),
        }
        let marked = format!("```lx warn-ok\n{body}\n```\n");
        let bs = extract(&marked);
        match check_block(&bs[0], "t.md", false, &dslcfg::DslConfig::default()) {
            Verdict::Pass(note) => assert!(note.contains("W0111"), "note = {note}"),
            Verdict::Fail(l) => panic!("warn-ok 应容忍告警：{l:?}"),
            Verdict::Skip(n) => panic!("不应跳过：{n}"),
            Verdict::Unsupported(n) => panic!("不应判未覆盖：{n}"),
            Verdict::RunFail(l) => panic!("不应跑不通：{l:?}"),
        }
    }

    /// `warn-ok` 只豁免告警：块里混进真错误时必须照旧变红。
    /// （原先只盖了「不标记 → Fail / 标记 → Pass」一半，这一半缺了就会退化成
    /// 「标了 warn-ok 就全绿」，告警豁免会顺手把错误也豁免掉。）
    #[test]
    fn warn_ok_still_fails_on_real_error() {
        let body = "fn main() {\n    let x: i32 = \"s\"\n    println(x)\n}";
        let plain = format!("```lx\n{body}\n```\n");
        let bs = extract(&plain);
        assert!(
            matches!(
                check_block(&bs[0], "t.md", false, &dslcfg::DslConfig::default()),
                Verdict::Fail(_)
            ),
            "类型错误本身应判失败"
        );
        let marked = format!("```lx warn-ok\n{body}\n```\n");
        let bs = extract(&marked);
        match check_block(&bs[0], "t.md", false, &dslcfg::DslConfig::default()) {
            Verdict::Fail(_) => {}
            Verdict::Pass(n) => panic!("warn-ok 不应豁免真错误：{n}"),
            Verdict::Skip(n) => panic!("不应跳过：{n}"),
            Verdict::Unsupported(n) => panic!("不应判未覆盖：{n}"),
            Verdict::RunFail(l) => panic!("不应跑不通：{l:?}"),
        }
    }

    /// 未知围栏标记报错：`lx warn` 这类手滑不能静默退化成普通 `lx` 块
    #[test]
    fn unknown_fence_flag_is_reported() {
        let b = &extract("```lx warn\nlet a = 1\n```\n")[0];
        assert_eq!(b.unknown_flags(), vec!["warn"]);
        let lines = unknown_flag_error(b, "t.md").expect("应报错");
        assert!(lines[0].contains("未知的围栏标记 `warn`"), "{lines:?}");
        assert!(
            lines[0].contains("no-run、should-fail、warn-ok"),
            "{lines:?}"
        );
        // 认得的标记不报
        let ok = &extract("```lx no-run warn-ok\nlet a = 1\n```\n")[0];
        assert!(ok.unknown_flags().is_empty());
        assert!(unknown_flag_error(ok, "t.md").is_none());
        // 非 lx 围栏上的词是语言名/参数，不算标记
        let text = &extract("```text\nfoo\n```\n")[0];
        assert!(text.unknown_flags().is_empty());
    }

    /// `exec_block` 把摘掉的告警带出来（原来直接丢弃，静默）
    #[test]
    fn exec_block_reports_tolerated_warnings() {
        let body = "struct R { tag: str }\n\
             impl R { fn drop() { println(self.tag) } }\n\
             fn main() {\n    let r = R { tag: \"x\" }\n    let g = () => r.tag\n    println(g())\n}";
        let md = format!("```lx warn-ok\n{body}\n```\n");
        let bs = extract(&md);
        match exec_block(&bs[0], "t.md", 0, &dslcfg::DslConfig::default()) {
            RunResult::Ok { warned, .. } => assert!(warned.contains(&"W0111"), "{warned:?}"),
            RunResult::Unsupported(l) => panic!("不应超出代码生成：{l:?}"),
            RunResult::Broken => panic!("不应跑不通"),
            RunResult::Exited { code, .. } => panic!("不应非零退出：{code:?}"),
        }
    }

    /// 运行期 panic 的块必须算失败。
    /// 以前这里降级成「跳过（块本身跑不通）」，于是 08 章 drain 那条越界示例
    /// 在门禁里一直是绿的——`--verify-output` 名不副实。
    #[test]
    fn verify_fails_when_block_panics() {
        let md = "```lx\nfn main() {\n    println(1)   // 输出 1\n    panic(\"boom\")\n}\n```\n";
        let bs = extract(md);
        match verify_block(&bs[0], "t.md", 0, &dslcfg::DslConfig::default()) {
            Verdict::RunFail(lines) => {
                assert!(lines[0].contains("运行时退出码"), "{lines:?}");
                assert!(lines[0].contains("t.md:"), "诊断要带 md 行号：{lines:?}");
            }
            Verdict::Fail(lines) => panic!("运行期 panic 不是「输出对不上」：{lines:?}"),
            Verdict::Pass(n) => panic!("panic 的块不该通过：{n}"),
            Verdict::Skip(n) => panic!("panic 的块不该被跳过：{n}"),
            Verdict::Unsupported(n) => panic!("不应判未覆盖：{n}"),
        }
    }

    /// `should-panic` 块：非零退出才是预期，正常退出反而变红
    #[test]
    fn should_panic_flag_accepts_expected_panic() {
        let md = "```lx should-panic\nfn main() {\n    println(1)   // 输出 1\n    panic(\"boom\")\n}\n```\n";
        let bs = extract(md);
        match verify_block(&bs[0], "t.md", 0, &dslcfg::DslConfig::default()) {
            Verdict::Pass(n) => assert!(n.contains("如期非零退出"), "note = {n}"),
            Verdict::Fail(l) | Verdict::RunFail(l) => {
                panic!("标了 should-panic 的 panic 块应通过：{l:?}")
            }
            Verdict::Skip(n) => panic!("不应跳过：{n}"),
            Verdict::Unsupported(n) => panic!("不应判未覆盖：{n}"),
        }
    }

    #[test]
    fn should_panic_flag_rejects_clean_exit() {
        let md = "```lx should-panic\nfn main() {\n    println(1)   // 输出 1\n}\n```\n";
        let bs = extract(md);
        match verify_block(&bs[0], "t.md", 0, &dslcfg::DslConfig::default()) {
            Verdict::RunFail(l) => assert!(l[0].contains("正常退出"), "{l:?}"),
            Verdict::Fail(l) => panic!("这不是「输出对不上」：{l:?}"),
            Verdict::Pass(n) => panic!("标了 should-panic 却正常退出，应算失败：{n}"),
            Verdict::Skip(n) => panic!("不应跳过：{n}"),
            Verdict::Unsupported(n) => panic!("不应判未覆盖：{n}"),
        }
    }

    /// `should-panic` 块不核对输出，所以不要求每行 `println` 都写 `// 输出`——
    /// 反例的重点是「炸了」，不是「炸之前打印了什么」
    #[test]
    fn should_panic_block_skips_output_expectation() {
        let md = "```lx should-panic\nfn main() {\n    let mut v: Vec<i32> = Vec::new()\n    v.push(1)\n    println(v[3])\n}\n```\n";
        let bs = extract(md);
        match verify_block(&bs[0], "t.md", 0, &dslcfg::DslConfig::default()) {
            Verdict::Pass(n) => assert!(n.contains("如期非零退出"), "note = {n}"),
            Verdict::Skip(n) => panic!("should-panic 块不该因为缺 `// 输出` 被跳过：{n}"),
            Verdict::Fail(l) => panic!("应通过：{l:?}"),
            Verdict::RunFail(l) => panic!("应通过：{l:?}"),
            Verdict::Unsupported(n) => panic!("不应判未覆盖：{n}"),
        }
    }

    /// 标记要能被 `lx check`（Block）和 `lx test`（DocBlock）两条路都认出来
    #[test]
    fn should_panic_flag_is_known_on_both_paths() {
        let b = &extract("```lx should-panic\nlet a = 1\n```\n")[0];
        assert!(b.unknown_flags().is_empty(), "should-panic 应是合法标记");
        assert!(b.has_flag("should-panic"));
        let src = "/// ```lx should-panic\n/// panic(\"x\")\n/// ```\nfn main() {}\n";
        let docs = doc_blocks_of(src);
        assert!(docs[0].should_panic, "`lx test` 那条路也要带上标记");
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
