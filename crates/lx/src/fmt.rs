//! `lx fmt`：源码格式化（保守、幂等）。
//!
//! 设计约束：
//! - 只依赖 `lexer` 的 token 流，不建 AST，因此不会因为语法版本演进而失效；
//! - 默认只做原有行内的空白重排；仅对两类结构主动整理：足够长的链式调用按 `.method`
//!   折行；`ui`/`xml` 以及 `lx.dsl.toml` 中 `base = "xml"` 的 DSL 模板整理首尾围栏并
//!   按标签嵌套重排缩进。普通字符串/普通模板/跨行块注释仍整行原样输出；
//! - 行首缩进按花括号深度 + 未闭合的 `(`/`[` 续行计算，`}`/`)`/`]` 开头的行回退一级；
//! - 行内相邻 token 之间的空格由规则表决定；规则未覆盖的相邻对**保留原有的有无空白**，
//!   这样 `Vec<i32>`（泛型）与 `a < b`（比较）这种只靠 token 无法区分的写法不会被改坏；
//! - 字符串/模板/字符字面量与跨行块注释**整行原样输出**，绝不重排其中内容；
//! - 注释（行注释与单行块注释）作为原子保留，不会被丢弃。
//!
//! 幂等性：输出中相邻 token 之间只可能是"无空白"或"一个空格"，行首缩进只由结构决定，
//! 因此再次格式化的结果与第一次相同（`fmt_tests` 里有对全部示例文件的断言）。

use crate::diagnostics::Diag;
use crate::dslcfg::{DslBase, DslConfig};
use crate::lexer::{Tok, Token, lex};

/// 格式化源码。返回 `None` 表示源码有词法错误（无法安全重排），调用方应原样保留文件。
///
/// LX0275（标识符含 `__`）是命名规范约束而非结构错误：lexer 仍产出完整的标识符 token，
/// 空白重排是安全的，因此这种诊断不阻断格式化。其余词法错误 span 不可信，仍拒绝。
pub fn format(src: &str) -> Option<String> {
    let cfg = DslConfig::default();
    format_with_dsl(src, &cfg)
}

/// 按指定包的 `lx.dsl.toml` 配置格式化：除内建 `ui`/`xml` 外，配置中
/// `base = "xml"` 的前缀也按 XML 标签规则整理模板；`base = "str"` 一律不动。
/// `code` 基座（内建 `code` 与配置 `base = "code"`）先用对应的语言格式化器处理
/// 原始围栏内的代码，再进入普通源码格式化流程。
pub fn format_with_dsl(src: &str, cfg: &DslConfig) -> Option<String> {
    let pre = format_code_dsl_blocks(src, cfg)?;
    format_core(&pre, cfg)
}

fn is_code_dsl_prefix(prefix: &str, cfg: &DslConfig) -> bool {
    if prefix == "code" {
        return true;
    }
    cfg.entry(prefix)
        .map(|e| e.base == DslBase::Code)
        .unwrap_or(false)
}

/// 先格式化 `code```...``` ` 原始围栏里的代码（目前只处理内嵌 lx 语言）。
/// 围栏内语法无法解析时原样保留该块，不让整份文件的格式化失败。
fn format_code_dsl_blocks(src: &str, cfg: &DslConfig) -> Option<String> {
    let mut diags: Vec<Diag> = Vec::new();
    let toks = lex(src, &mut diags);
    if diags.iter().any(|d| d.code != "LX0275") {
        return None;
    }
    let mut blocks: Vec<(usize, usize, String)> = Vec::new();
    for t in &toks {
        if let Tok::Template {
            raw,
            prefix: Some(p),
            raw_fence: true,
            ..
        } = &t.tok
            && is_code_dsl_prefix(p, cfg)
        {
            blocks.push((t.span.start, t.span.end, raw.clone()));
        }
    }
    if blocks.is_empty() {
        return Some(src.to_string());
    }
    let mut out = src.to_string();
    for (start, end, raw) in blocks.into_iter().rev() {
        // 围栏内文本通常已带有外层缩进；先去掉公共缩进/首尾空行再递归格式化，
        // 否则每轮都会把已带缩进的模板再次当基线缩进，导致 fmt 不幂等。
        let dedented = dedent_code_source(&raw);
        let Some(inner) = format_with_dsl(&dedented, cfg) else {
            continue;
        };
        let slice = &src[start..end];
        let Some(bt) = slice.find('`') else {
            continue;
        };
        let prefix = &slice[..bt];
        let fence_len = slice[bt..].bytes().take_while(|&b| b == b'`').count();
        if fence_len < 3 {
            continue;
        }
        let fence = "`".repeat(fence_len);
        let line_start = src[..start].rfind('\n').map(|i| i + 1).unwrap_or(0);
        let line_lead = &src[line_start..start];
        let base_indent: String = line_lead
            .chars()
            .take_while(|c| *c == ' ' || *c == '\t')
            .collect();
        let inner_trim = inner.trim_matches('\n');
        let replacement = if inner_trim.trim().is_empty() {
            // 不能直接拼成 6 个连续反引号：lexer 会把它们当成更长的开围栏。
            format!("{prefix}{fence}\n{base_indent}{fence}")
        } else {
            let content_indent = format!("{base_indent}    ");
            let mut r = String::new();
            r.push_str(prefix);
            r.push_str(&fence);
            r.push('\n');
            for line in inner_trim.split('\n') {
                if line.is_empty() {
                    r.push('\n');
                } else {
                    r.push_str(&content_indent);
                    r.push_str(line);
                    r.push('\n');
                }
            }
            r.push_str(&base_indent);
            r.push_str(&fence);
            r
        };
        out.replace_range(start..end, &replacement);
    }
    Some(out)
}

fn dedent_code_source(raw: &str) -> String {
    let mut lines: Vec<&str> = raw
        .split('\n')
        .map(|l| l.strip_suffix('\r').unwrap_or(l))
        .collect();
    while lines.first().is_some_and(|l| l.trim().is_empty()) {
        lines.remove(0);
    }
    while lines.last().is_some_and(|l| l.trim().is_empty()) {
        lines.pop();
    }
    let mut common: Option<&str> = None;
    for l in &lines {
        if l.trim().is_empty() {
            continue;
        }
        let ws_len = l.len() - l.trim_start_matches([' ', '\t']).len();
        let ws = &l[..ws_len];
        common = Some(match common {
            None => ws,
            Some(c) => {
                let n = c
                    .as_bytes()
                    .iter()
                    .zip(ws.as_bytes())
                    .take_while(|(a, b)| a == b)
                    .count();
                &c[..n]
            }
        });
    }
    let indent = common.unwrap_or("");
    lines
        .iter()
        .map(|l| l.strip_prefix(indent).unwrap_or(l))
        .collect::<Vec<_>>()
        .join("\n")
}

fn format_core(src: &str, cfg: &DslConfig) -> Option<String> {
    let mut diags: Vec<Diag> = Vec::new();
    let toks = lex(src, &mut diags);
    if diags.iter().any(|d| d.code != "LX0275") {
        return None;
    }

    let opaques = opaque_ranges(&toks);
    let comments = comment_ranges(src, &opaques);
    let lines = line_ranges(src);
    let dsl_toks = collect_dsl_toks(&toks, cfg);
    let ordinary_opaques: Vec<Range> = opaque_ranges(&toks)
        .into_iter()
        .filter(|r| {
            !dsl_toks
                .iter()
                .any(|d| d.start == r.start && d.end == r.end)
        })
        .collect();

    let mut out: Vec<String> = Vec::new();
    let mut brace_depth: usize = 0;
    let mut paren_depth: usize = 0;
    let mut li = 0usize;

    while li < lines.len() {
        let (ls, le) = lines[li];
        // 行首触及 XML 基座 DSL 模板：把模板连同它结束行上的后续 token 当作一个逻辑块。
        let has_dsl_start = dsl_toks
            .iter()
            .any(|d| d.start >= ls && d.start < le.max(ls + 1));
        if has_dsl_start {
            let mut extent_end = le;
            loop {
                let mut extended = false;
                for d in &dsl_toks {
                    if d.start >= ls && d.start < extent_end.max(ls + 1) && d.end > extent_end {
                        extent_end = line_end_at(src, d.end);
                        extended = true;
                    }
                }
                if !extended {
                    break;
                }
            }
            let last_li = lines
                .iter()
                .position(|&(a, _)| a >= extent_end)
                .unwrap_or(lines.len());
            // 同时夹杂跨行普通字面量/块注释时保守地原样保留。
            let mixed_verbatim = ordinary_opaques
                .iter()
                .chain(comments.iter())
                .any(|r| r.start < extent_end && r.end > ls && src[r.start..r.end].contains('\n'));
            if mixed_verbatim {
                for &(a, b) in &lines[li..last_li] {
                    out.push(src[a..b].to_string());
                }
                li = last_li;
                continue;
            }
            let atoms = build_atoms_marked(src, &toks, &comments, ls, extent_end, &dsl_toks);
            let code: Vec<&Atom> = atoms.iter().filter(|a| a.kind != Kind::Comment).collect();
            let opens = code.iter().filter(|a| a.kind == Kind::BraceOpen).count();
            let closes = code.iter().filter(|a| a.kind == Kind::BraceClose).count();
            let popens = code.iter().filter(|a| a.kind == Kind::Open).count();
            let pcloses = code.iter().filter(|a| a.kind == Kind::Close).count();
            let units_actual = brace_depth + paren_depth;
            let mut units = units_actual;
            let first = code.first().map(|a| a.kind);
            if matches!(first, Some(Kind::Close | Kind::BraceClose)) {
                units = units.saturating_sub(1);
            }
            if first == Some(Kind::Dot) {
                units += 1;
            }
            if atoms.is_empty() {
                out.push(String::new());
            } else {
                render_atoms(src, &atoms, units, units_actual, cfg, &mut out);
            }
            brace_depth = (brace_depth + opens).saturating_sub(closes);
            paren_depth = (paren_depth + popens).saturating_sub(pcloses);
            if opens > closes {
                paren_depth = 0;
            }
            li = last_li;
            continue;
        }

        // 跨行字面量 / 跨行块注释触及的行：原样输出，且不参与深度计算（内容本身就是数据）。
        if let Some(verbatim) = verbatim_line(src, &ordinary_opaques, &comments, ls, le) {
            out.push(verbatim);
            li += 1;
            continue;
        }

        let atoms = build_atoms_marked(src, &toks, &comments, ls, le, &dsl_toks);
        let code: Vec<&Atom> = atoms.iter().filter(|a| a.kind != Kind::Comment).collect();
        let opens = code.iter().filter(|a| a.kind == Kind::BraceOpen).count();
        let closes = code.iter().filter(|a| a.kind == Kind::BraceClose).count();
        let popens = code.iter().filter(|a| a.kind == Kind::Open).count();
        let pcloses = code.iter().filter(|a| a.kind == Kind::Close).count();

        if atoms.is_empty() {
            out.push(String::new());
        } else {
            let units_actual = brace_depth + paren_depth;
            let mut units = units_actual;
            let first = code.first().map(|a| a.kind);
            if matches!(first, Some(Kind::Close | Kind::BraceClose)) {
                units = units.saturating_sub(1);
            }
            if first == Some(Kind::Dot) {
                units += 1;
            }
            render_atoms(src, &atoms, units, units_actual, cfg, &mut out);
        }

        brace_depth = (brace_depth + opens).saturating_sub(closes);
        paren_depth = (paren_depth + popens).saturating_sub(pcloses);
        if opens > closes {
            paren_depth = 0;
        }
        li += 1;
    }

    Some(finish(out, uses_crlf(src)))
}

fn uses_crlf(src: &str) -> bool {
    let crlf = src.as_bytes().windows(2).filter(|w| w == b"\r\n").count();
    let lf = src.as_bytes().iter().filter(|&&b| b == b'\n').count();
    crlf * 2 > lf
}

/// 收尾：去行尾空白、折叠连续空行（最多保留 1 行）、去首尾空行、补行尾换行。
fn finish(mut lines: Vec<String>, crlf: bool) -> String {
    for l in lines.iter_mut() {
        let trimmed = l.trim_end();
        if trimmed.len() != l.len() {
            l.truncate(trimmed.len());
        }
    }
    let mut collapsed: Vec<&str> = Vec::new();
    for l in &lines {
        if l.is_empty() && collapsed.last().map(|p| p.is_empty()).unwrap_or(false) {
            continue;
        }
        collapsed.push(l);
    }
    while collapsed.first().map(|l| l.is_empty()).unwrap_or(false) {
        collapsed.remove(0);
    }
    while collapsed.last().map(|l| l.is_empty()).unwrap_or(false) {
        collapsed.pop();
    }
    let nl = if crlf { "\r\n" } else { "\n" };
    let mut s = collapsed.join(nl);
    if !s.is_empty() {
        s.push_str(nl);
    }
    s
}

/// 字节区间，带类别。
#[derive(Clone, Copy)]
struct Range {
    start: usize,
    end: usize,
}

/// XML 基座 DSL 模板 token（内建 `ui`/`xml` 或配置中 `base = "xml"`）。
struct DslTok {
    start: usize,
    end: usize,
    raw: String,
}

fn is_xml_dsl_prefix(prefix: &str, cfg: &DslConfig) -> bool {
    if prefix == "ui" || prefix == "xml" {
        return true;
    }
    cfg.entry(prefix)
        .map(|e| e.base == DslBase::Xml)
        .unwrap_or(false)
}

fn collect_dsl_toks(toks: &[Token], cfg: &DslConfig) -> Vec<DslTok> {
    toks.iter()
        .filter_map(|t| match &t.tok {
            Tok::Template {
                raw,
                prefix: Some(p),
                ..
            } if is_xml_dsl_prefix(p, cfg) => Some(DslTok {
                start: t.span.start,
                end: t.span.end,
                raw: raw.clone(),
            }),
            _ => None,
        })
        .collect()
}

fn line_end_at(src: &str, pos: usize) -> usize {
    let b = src.as_bytes();
    let mut i = pos.min(b.len());
    while i < b.len() && b[i] != b'\n' {
        i += 1;
    }
    if i > 0 && b[i - 1] == b'\r' { i - 1 } else { i }
}

fn opaque_ranges(toks: &[Token]) -> Vec<Range> {
    toks.iter()
        .filter(|t| {
            matches!(
                t.tok,
                Tok::Str(_) | Tok::Template { .. } | Tok::Char(_) | Tok::Regex { .. }
            )
        })
        .map(|t| Range {
            start: t.span.start,
            end: t.span.end,
        })
        .collect()
}

/// 扫描注释区间。注释不是 token，必须自己扫；扫描时跳过字面量内部，避免把字符串里的 `//` 当注释。
fn comment_ranges(src: &str, opaques: &[Range]) -> Vec<Range> {
    let b = src.as_bytes();
    let mut out = Vec::new();
    let mut i = 0usize;
    let mut oi = 0usize;
    while i < b.len() {
        while oi < opaques.len() && opaques[oi].end <= i {
            oi += 1;
        }
        if oi < opaques.len() && i >= opaques[oi].start && i < opaques[oi].end {
            i = opaques[oi].end;
            continue;
        }
        if b[i] == b'/' && b.get(i + 1) == Some(&b'/') {
            let start = i;
            while i < b.len() && b[i] != b'\n' {
                i += 1;
            }
            out.push(Range { start, end: i });
            continue;
        }
        if b[i] == b'/' && b.get(i + 1) == Some(&b'*') {
            let start = i;
            i += 2;
            let mut level = 1usize;
            while i < b.len() && level > 0 {
                if b[i] == b'/' && b.get(i + 1) == Some(&b'*') {
                    level += 1;
                    i += 2;
                } else if b[i] == b'*' && b.get(i + 1) == Some(&b'/') {
                    level -= 1;
                    i += 2;
                } else {
                    i += 1;
                }
            }
            out.push(Range { start, end: i });
            continue;
        }
        i += 1;
    }
    out
}

/// 行区间列表（不含行尾 `\n`，`\r` 也剥掉）。
fn line_ranges(src: &str) -> Vec<(usize, usize)> {
    let b = src.as_bytes();
    let mut v = Vec::new();
    let mut start = 0usize;
    for i in 0..b.len() {
        if b[i] == b'\n' {
            let mut end = i;
            if end > start && b[end - 1] == b'\r' {
                end -= 1;
            }
            v.push((start, end));
            start = i + 1;
        }
    }
    if start < b.len() {
        v.push((start, b.len()));
    }
    v
}

/// 该行是否必须原样输出：与跨行字面量或跨行块注释相交。返回原行文本。
fn verbatim_line(
    src: &str,
    opaques: &[Range],
    comments: &[Range],
    ls: usize,
    le: usize,
) -> Option<String> {
    let hit = opaques
        .iter()
        .chain(comments.iter())
        .any(|r| r.start < le.max(ls + 1) && r.end > ls && src[r.start..r.end].contains('\n'));
    if !hit {
        return None;
    }
    Some(src[ls..le].to_string())
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// `(` 或 `[`
    Open,
    /// `)` 或 `]`
    Close,
    BraceOpen,
    BraceClose,
    Comma,
    Semi,
    Colon,
    /// `::`
    PathSep,
    Dot,
    /// `..` / `..=`：范围运算符，两侧贴住边界（`0..4`、`..-3`、`4..`）
    RangeDots,
    /// 字面量边界：范围符后贴住（`0..4`、`'a'..'z'`）
    Literal,
    Question,
    /// `~`：命名参数标签，贴住前面的标识符（`gap~: i32`）
    Tilde,
    /// `->`（lexer 产出相邻的 `-` `>`，这里合并）
    Arrow,
    /// 需要两侧空格的运算符
    Op,
    /// 开启一个表达式位置的关键字（`return` / `break` / `if` …），
    /// 其后的一元 `-`/`+`/`*` 应贴住操作数。
    Keyword,
    /// 可见性前缀：`pub(all)` 的 `(` 要贴住 `pub`
    Pub,
    Comment,
    /// XML 基座 DSL 模板（`ui\`...\`` / `xml\`...\`` / 配置 `base = "xml"`）
    DslTemplate,
    Other,
}

struct Atom {
    start: usize,
    end: usize,
    kind: Kind,
    /// 仅对 `-`/`+`/`*` 有意义：`Some(true)` 表示一元（后一个原子贴住），
    /// `Some(false)` 表示二元（后一个原子留空格），`None` 表示无法判定（行首），保留原有间隔。
    attach: Option<bool>,
}

impl Atom {
    fn text<'a>(&self, src: &'a str) -> &'a str {
        &src[self.start..self.end]
    }
}

/// 出现在这些类别之后，`-`/`+`/`*` 是一元前缀（表达式起始位置）。
fn unary_context(p: Kind) -> bool {
    matches!(
        p,
        Kind::Open
            | Kind::Comma
            | Kind::Semi
            | Kind::Colon
            | Kind::BraceOpen
            | Kind::Op
            | Kind::Arrow
            | Kind::Keyword
            | Kind::RangeDots
    )
}

fn kind_of(t: &Tok) -> Kind {
    match t {
        Tok::LParen | Tok::LBracket => Kind::Open,
        Tok::RParen | Tok::RBracket => Kind::Close,
        Tok::LBrace => Kind::BraceOpen,
        Tok::RBrace => Kind::BraceClose,
        Tok::Comma => Kind::Comma,
        Tok::Semi => Kind::Semi,
        Tok::Colon => Kind::Colon,
        Tok::ColonColon => Kind::PathSep,
        Tok::Dot => Kind::Dot,
        Tok::DotDot | Tok::DotDotEq => Kind::RangeDots,
        Tok::Int { .. } | Tok::Float { .. } | Tok::Char(_) | Tok::Regex { .. } => Kind::Literal,
        Tok::Question => Kind::Question,
        Tok::Tilde => Kind::Tilde,
        Tok::Pub => Kind::Pub,
        Tok::Label(_) => Kind::Keyword,
        Tok::Return
        | Tok::Break
        | Tok::Defer
        | Tok::ErrDefer
        | Tok::In
        | Tok::Else
        | Tok::If
        | Tok::While
        | Tok::Match
        | Tok::For
        | Tok::Loop
        // `expr or { … }` / `expr catch { … }` 的后缀关键字：右侧总是块，
        // 归到 Keyword 让 `or -1` 这类写法把一元号贴住操作数
        | Tok::Or
        | Tok::Catch
        | Tok::Raise
        | Tok::Is => Kind::Keyword,
        // `<` `>` 不在此列：泛型与比较只靠 token 无法区分。
        // `&` `|` `^` `!` 也不在此列：一元/二元语义要更多上下文，保守保留原样。
        Tok::FatArrow
        | Tok::Eq
        | Tok::EqEq
        | Tok::Ne
        | Tok::Le
        | Tok::Ge
        | Tok::PlusEq
        | Tok::MinusEq
        | Tok::StarEq
        | Tok::SlashEq
        | Tok::AmpAmp
        | Tok::PipePipe
        | Tok::Plus
        | Tok::Minus
        | Tok::Star
        | Tok::Slash
        | Tok::Percent => Kind::Op,
        _ => Kind::Other,
    }
}

fn build_atoms(src: &str, toks: &[Token], comments: &[Range], ls: usize, le: usize) -> Vec<Atom> {
    let mut atoms: Vec<Atom> = Vec::new();
    let in_line = |span_start: usize| span_start >= ls && span_start < le.max(ls + 1);

    let mut i = 0usize;
    while i < toks.len() {
        let t = &toks[i];
        if !in_line(t.span.start) {
            i += 1;
            continue;
        }
        // `-` 紧跟 `>` 视为箭头，合并成一个原子。
        if t.tok == Tok::Minus {
            if let Some(n) = toks.get(i + 1) {
                if n.tok == Tok::Gt && n.span.start == t.span.end && in_line(n.span.start) {
                    atoms.push(Atom {
                        start: t.span.start,
                        end: n.span.end,
                        kind: Kind::Arrow,
                        attach: None,
                    });
                    i += 2;
                    continue;
                }
            }
        }
        atoms.push(Atom {
            start: t.span.start,
            end: t.span.end,
            kind: kind_of(&t.tok),
            attach: None,
        });
        i += 1;
    }
    for c in comments {
        if c.start >= ls && c.start < le.max(ls + 1) {
            atoms.push(Atom {
                start: c.start,
                end: c.end,
                kind: Kind::Comment,
                attach: None,
            });
        }
    }
    atoms.sort_by_key(|a| a.start);
    // 判定 `-`/`+`/`*` 是一元还是二元。
    // 行首时两者都可能（`-1` 是负号、跨行续写的 `+ 2` 是二元），保留原间隔不做改动。
    let mut prev: Option<Kind> = None;
    for a in atoms.iter_mut() {
        if a.kind == Kind::Op {
            let t = &src[a.start..a.end];
            a.attach = if t == "-" || t == "+" || t == "*" {
                match prev {
                    None => None,
                    Some(p) if unary_context(p) => Some(true),
                    Some(_) => Some(false),
                }
            } else {
                // 其余运算符一律二元：两侧留空格。
                Some(false)
            };
        }
        prev = Some(a.kind);
    }
    atoms
}

fn build_atoms_marked(
    src: &str,
    toks: &[Token],
    comments: &[Range],
    ls: usize,
    le: usize,
    dsl_toks: &[DslTok],
) -> Vec<Atom> {
    let mut atoms = build_atoms(src, toks, comments, ls, le);
    for a in atoms.iter_mut() {
        if dsl_toks
            .iter()
            .any(|d| d.start == a.start && d.end == a.end)
        {
            a.kind = Kind::DslTemplate;
        }
    }
    atoms
}

fn display_width(s: &str) -> usize {
    s.chars()
        .map(|c| if (c as u32) >= 0x2E80 { 2 } else { 1 })
        .sum()
}

fn render_simple_line(src: &str, atoms: &[Atom], units: usize) -> String {
    let mut line = "    ".repeat(units);
    let mut prev: Option<&Atom> = None;
    for a in atoms {
        if let Some(p) = prev {
            line.push_str(separator(src, p, a));
        }
        line.push_str(a.text(src));
        prev = Some(a);
    }
    line
}

/// 渲染一行 atoms：可能展开 DSL 模板为多行，或把长链式调用拆成多行。
fn render_atoms(
    src: &str,
    atoms: &[Atom],
    units: usize,
    units_actual: usize,
    _cfg: &DslConfig,
    out: &mut Vec<String>,
) {
    if atoms.iter().any(|a| a.kind == Kind::DslTemplate) {
        render_with_templates(src, atoms, units, out);
        return;
    }
    if let Some(cuts) = chain_split_cuts(src, atoms, units) {
        render_chain(src, atoms, &cuts, units, units_actual, out);
    } else {
        out.push(render_simple_line(src, atoms, units));
    }
}

/// 返回每个 `.method(...)` 点号在 atoms 中的下标；不满足链式拆行条件时返回 `None`。
fn chain_split_cuts(src: &str, atoms: &[Atom], units: usize) -> Option<Vec<usize>> {
    if atoms
        .iter()
        .any(|a| matches!(a.kind, Kind::Comment | Kind::DslTemplate))
    {
        return None;
    }
    let mut cand = Vec::new();
    for i in 0..atoms.len() {
        if atoms[i].kind == Kind::Dot
            && i + 2 < atoms.len()
            && atoms[i + 1].kind == Kind::Other
            && atoms[i + 2].kind == Kind::Open
            && atoms[i].end == atoms[i + 1].start
            && atoms[i + 1].end == atoms[i + 2].start
            && &src[atoms[i + 2].start..atoms[i + 2].end] == "("
        {
            cand.push(i);
        }
    }
    if cand.len() < 2 {
        return None;
    }
    let mut depths = vec![0usize; atoms.len()];
    let mut d = 0isize;
    for (i, a) in atoms.iter().enumerate() {
        depths[i] = d.max(0) as usize;
        match a.kind {
            Kind::Open => d += 1,
            Kind::Close => d -= 1,
            _ => {}
        }
    }
    let cd = depths[cand[0]];
    if cand.iter().any(|&i| depths[i] != cd) {
        return None;
    }
    fn call_end(atoms: &[Atom], open: usize) -> Option<usize> {
        let mut d = 0isize;
        for (j, a) in atoms.iter().enumerate().skip(open) {
            match a.kind {
                Kind::Open => d += 1,
                Kind::Close => {
                    d -= 1;
                    if d == 0 {
                        return Some(j);
                    }
                }
                _ => {}
            }
        }
        None
    }
    for k in 0..cand.len() - 1 {
        let end = call_end(atoms, cand[k] + 2)?;
        let mut j = end + 1;
        while j < cand[k + 1] {
            if j + 1 < atoms.len() && atoms[j].kind == Kind::Dot && atoms[j + 1].kind == Kind::Other
            {
                j += 2;
            } else {
                return None;
            }
        }
        if j != cand[k + 1] {
            return None;
        }
    }
    let line = render_simple_line(src, atoms, units);
    if cand.len() < 3 && display_width(&line) <= 100 {
        return None;
    }
    Some(cand)
}

fn render_chain(
    src: &str,
    atoms: &[Atom],
    cuts: &[usize],
    units: usize,
    units_actual: usize,
    out: &mut Vec<String>,
) {
    let mut cur = "    ".repeat(units);
    let mut prev: Option<&Atom> = None;
    let mut delim_net = 0isize;
    for (i, a) in atoms.iter().enumerate() {
        if cuts.contains(&i) {
            out.push(cur);
            let opens_before = delim_net.max(0) as usize;
            cur = "    ".repeat(units_actual + opens_before + 1);
            prev = None;
        }
        if let Some(p) = prev {
            cur.push_str(separator(src, p, a));
        }
        cur.push_str(a.text(src));
        match a.kind {
            Kind::Open => delim_net += 1,
            Kind::Close => delim_net -= 1,
            _ => {}
        }
        prev = Some(a);
    }
    out.push(cur);
}

/// 展开 XML 基座 DSL 模板：`prefix\` 后换行，正文按标签深度缩进，闭反引号单独一行。
fn render_with_templates(src: &str, atoms: &[Atom], units: usize, out: &mut Vec<String>) {
    let indent = "    ".repeat(units);
    let mut cur = indent.clone();
    let mut prev: Option<&Atom> = None;
    for a in atoms {
        if a.kind == Kind::DslTemplate {
            let text = a.text(src);
            if let Some(bt) = text.find('`') {
                let raw = &text[bt + 1..text.len() - 1];
                if let Some(body) = format_dsl_body(raw, &indent) {
                    if let Some(p) = prev {
                        cur.push_str(separator(src, p, a));
                    }
                    cur.push_str(&text[..=bt]);
                    out.push(cur);
                    out.extend(body);
                    cur = format!("{}`", indent);
                    prev = Some(a);
                    continue;
                }
            }
        }
        if let Some(p) = prev {
            cur.push_str(separator(src, p, a));
        }
        cur.push_str(a.text(src));
        prev = Some(a);
    }
    out.push(cur);
}

/// 整理 DSL 正文：只改标签行的缩进与围栏外空白，不动文本行、属性值、插值；
/// 内容不是标签形态（如纯文本）时返回 `None`，保持原模板不动。
fn format_dsl_body(raw: &str, base_indent: &str) -> Option<Vec<String>> {
    let t = raw.trim();
    if t.is_empty() || !t.starts_with('<') || !t.ends_with('>') {
        return None;
    }
    let mut src_lines: Vec<&str> = raw.lines().collect();
    while src_lines
        .first()
        .map(|l| l.trim().is_empty())
        .unwrap_or(false)
    {
        src_lines.remove(0);
    }
    while src_lines
        .last()
        .map(|l| l.trim().is_empty())
        .unwrap_or(false)
    {
        src_lines.pop();
    }
    let content_indent = format!("{}    ", base_indent);
    let mut out = Vec::new();
    let mut depth = 0usize;
    let mut prev_blank = false;
    for line in src_lines {
        let line = line.trim_end_matches('\r').trim_end();
        let trimmed = line.trim();
        if trimmed.is_empty() {
            if !prev_blank && !out.is_empty() {
                out.push(String::new());
                prev_blank = true;
            }
            continue;
        }
        prev_blank = false;
        let (leading_closes, delta) = scan_dsl_tags(trimmed)?;
        let indent_depth = depth.saturating_sub(leading_closes);
        if trimmed.starts_with('<') {
            let mut l = content_indent.clone();
            l.push_str(&"    ".repeat(indent_depth));
            l.push_str(trimmed);
            out.push(l);
        } else {
            // 文本行（非标签开头）保持原缩进与内容，避免改动文本节点语义。
            out.push(line.to_string());
        }
        depth = ((depth as isize) + delta).max(0) as usize;
    }
    Some(out)
}

/// 扫描一行 DSL 标签，返回（行首连续闭标签数，标签深度净变化）。
/// 遇到跨行标签/注释/插值时返回 `None`，由调用方保守跳过整段模板格式化。
fn scan_dsl_tags(line: &str) -> Option<(usize, isize)> {
    let b = line.as_bytes();
    let mut i = 0usize;
    let mut delta = 0isize;
    let mut leading_closes = 0usize;
    let mut leading = true;
    while i < b.len() {
        if b[i].is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if b[i] == b'$' && b.get(i + 1) == Some(&b'{') {
            i = skip_interp(b, i)?;
            leading = false;
            continue;
        }
        if b[i] != b'<' {
            leading = false;
            i += 1;
            continue;
        }
        if b[i..].starts_with(b"<!--") {
            let end = line[i + 4..].find("-->")? + i + 4 + 3;
            leading = false;
            i = end;
            continue;
        }
        if b[i..].starts_with(b"</") {
            i = skip_tag_end(b, i)?;
            delta -= 1;
            if leading {
                leading_closes += 1;
            } else {
                leading = false;
            }
            continue;
        }
        if b[i..].starts_with(b"<!") || b[i..].starts_with(b"<?") {
            i = skip_tag_end(b, i)?;
            leading = false;
            continue;
        }
        // 开标签：跳过引号与 `${...}`，找到 `>` 并判断是否 `/>`。
        let mut j = i + 1;
        let mut found = None;
        while j < b.len() {
            match b[j] {
                b'"' | b'\'' => {
                    j = skip_quoted(b, j)?;
                }
                b'$' if b.get(j + 1) == Some(&b'{') => {
                    j = skip_interp(b, j)?;
                }
                b'>' => {
                    found = Some(j);
                    break;
                }
                _ => j += 1,
            }
        }
        let gt = found?;
        let mut k = gt;
        while k > i && b[k - 1].is_ascii_whitespace() {
            k -= 1;
        }
        let self_close = k > i + 1 && b[k - 1] == b'/';
        if !self_close {
            delta += 1;
        }
        leading = false;
        i = gt + 1;
    }
    Some((leading_closes, delta))
}

fn skip_quoted(b: &[u8], start: usize) -> Option<usize> {
    let q = b[start];
    let mut i = start + 1;
    while i < b.len() {
        if b[i] == b'\\' {
            i += 2;
            continue;
        }
        if b[i] == q {
            return Some(i + 1);
        }
        i += 1;
    }
    None
}

fn skip_interp(b: &[u8], start: usize) -> Option<usize> {
    // `start` 指向 `$`，下一字节是 `{`。
    let mut i = start + 2;
    let mut depth = 1usize;
    while i < b.len() {
        match b[i] {
            b'"' | b'\'' => i = skip_quoted(b, i)?,
            b'{' => {
                depth += 1;
                i += 1;
            }
            b'}' => {
                depth -= 1;
                i += 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => i += 1,
        }
    }
    None
}

fn skip_tag_end(b: &[u8], start: usize) -> Option<usize> {
    let mut i = start + 1;
    while i < b.len() {
        if b[i] == b'>' {
            return Some(i + 1);
        }
        i += 1;
    }
    None
}

/// 两个相邻原子之间的分隔文本。
///
/// 注释前/后的间隔**原样保留**：示例与文档里有大量按列对齐的行尾注释
/// （`println(x)      // 说明`），压成一个空格会把对齐打散。空白间隔原样搬运也天然幂等。
fn separator<'a>(src: &'a str, prev: &Atom, cur: &Atom) -> &'a str {
    if cur.kind == Kind::Comment || prev.kind == Kind::Comment {
        let gap = &src[prev.end..cur.start];
        if gap.bytes().all(|b| b == b' ' || b == b'\t') {
            return gap;
        }
        return " ";
    }
    if space_between(prev, cur) { " " } else { "" }
}

fn space_between(prev: &Atom, cur: &Atom) -> bool {
    // 闭合与分隔符前不留空格
    if matches!(
        cur.kind,
        Kind::Close
            | Kind::Comma
            | Kind::Semi
            | Kind::Colon
            | Kind::PathSep
            | Kind::Dot
            | Kind::Question
            | Kind::Tilde
    ) {
        return false;
    }
    // 开放与限定符后不留空格；`pub(all)` 的括号贴住 `pub`
    if prev.kind == Kind::Pub && cur.kind == Kind::Open {
        return false;
    }
    match prev.kind {
        Kind::Open | Kind::PathSep | Kind::Dot => return false,
        Kind::RangeDots => {
            if cur.kind == Kind::Literal {
                return false;
            }
            if cur.kind == Kind::Op {
                return cur.attach != Some(true);
            }
            if matches!(cur.kind, Kind::Arrow | Kind::Keyword) {
                return true;
            }
            return cur.start > prev.end;
        }
        // `gap~: i32`：`~` 后接冒号已由上面的 cur 规则吃掉，其余情形留空格
        Kind::Tilde => return true,
        Kind::BraceOpen => return cur.kind != Kind::BraceClose,
        Kind::Comma | Kind::Semi | Kind::Colon => return true,
        // 运算符之后：一元贴住（`-1`、`*r`），二元留空格，行首无法判定时保留原样。
        Kind::Op => {
            return match prev.attach {
                Some(true) => false,
                Some(false) => true,
                None => cur.start > prev.end,
            };
        }
        _ => {}
    }
    // 后缀关键字（`or`）与前置表达式之间必须有空格：`f() or { … }`，
    // 不能落成 `f()or`（`else` / `match` 等接在 `}` 后同理）。
    if cur.kind == Kind::RangeDots {
        if prev.kind == Kind::Literal {
            return false;
        }
        return cur.start > prev.end;
    }
    if cur.kind == Kind::Keyword {
        return true;
    }
    // 关键字后的括号留空格：`catch (e)`、`if (x)`、`return (a + b)`
    // （`pub(all)` 的贴写法在上面已经先返回了）
    if prev.kind == Kind::Keyword && cur.kind == Kind::Open {
        return true;
    }
    if cur.kind == Kind::BraceClose {
        return prev.kind != Kind::BraceOpen;
    }
    if cur.kind == Kind::BraceOpen {
        return true;
    }
    if cur.kind == Kind::Op {
        return true;
    }
    if prev.kind == Kind::Arrow || cur.kind == Kind::Arrow {
        return true;
    }
    // 规则未覆盖：保留原有的有无空白（不做无依据的改动）
    cur.start > prev.end
}

#[cfg(test)]
mod tests {
    use super::*;

    fn f(src: &str) -> String {
        format(src).expect("示例源码应可格式化")
    }

    /// 格式化后的源码不应因为格式化本身产生任何诊断。
    fn assert_still_valid(src: &str) {
        let out = f(src);
        let mut d: Vec<Diag> = Vec::new();
        let toks = lex(&out, &mut d);
        let prog = crate::parser::parse_program(&toks, &mut d);
        d.extend(crate::sema::check(&prog));
        assert!(d.is_empty(), "格式化后出现诊断：{:?}\n---\n{out}", d);
    }

    #[test]
    fn normalizes_indentation() {
        let src = "fn main() {\n   let x = 1;\n      if x == 1 {\n  println(x);\n }\n}\n";
        let want = "fn main() {\n    let x = 1;\n    if x == 1 {\n        println(x);\n    }\n}\n";
        assert_eq!(f(src), want);
    }

    #[test]
    fn punctuation_spacing() {
        let src = "fn f( a : i32 , b : i32 ) : i32 { a+b }\n";
        let want = "fn f(a: i32, b: i32): i32 { a + b }\n";
        assert_eq!(f(src), want);
    }

    #[test]
    fn pub_all_paren_stays_attached() {
        let src = "pub ( all )   struct S { x: i32 }\n\
                   pub(all) enum E { A { y: i32 } }\n\
                   fn main() {}\n";
        let want = "pub(all) struct S { x: i32 }\n\
                    pub(all) enum E { A { y: i32 } }\n\
                    fn main() {}\n";
        assert_eq!(f(src), want);
    }

    #[test]
    fn range_pattern_dots_and_negative_bounds_stay_attached() {
        let src = "fn f(n: i32): str {\n    match n {\n        .. - 3 => \"a\",\n        -3 .. - 1 => \"b\",\n        0 .. 4 => \"c\",\n        4 .. => \"d\",\n        _ => \"e\",\n    }\n}\n";
        let want = "fn f(n: i32): str {\n    match n {\n        ..-3 => \"a\",\n        -3..-1 => \"b\",\n        0..4 => \"c\",\n        4.. => \"d\",\n        _ => \"e\",\n    }\n}\n";
        assert_eq!(f(src), want);
        assert_eq!(f(want), want);
    }

    #[test]
    fn binary_operators_get_spaces() {
        let src = "fn main() {\n    let a = 1+2*3;\n    let b = a%4/2;\n    println(a-b);\n}\n";
        assert_eq!(
            f(src),
            "fn main() {\n    let a = 1 + 2 * 3;\n    let b = a % 4 / 2;\n    println(a - b);\n}\n"
        );
    }

    #[test]
    fn deref_stays_attached() {
        let src = "fn main() {\n    let mut x = 1;\n    let r = &mut x;\n    *r = 2;\n}\n";
        assert_eq!(f(src), src);
    }

    #[test]
    fn unary_after_keyword() {
        let src = "fn sign(x: f64): i32 {\n    if x < 0.0 {\n        return -1;\n    }\n    return 1;\n}\n";
        assert_eq!(f(src), src);
    }

    #[test]
    fn unary_sign_stays_attached() {
        let src = "fn main() {\n    let a: i32 = -1;\n    println(-a);\n    println(1 - -1);\n}\n";
        let out = f(src);
        assert!(out.contains("= -1;"), "{out}");
        assert!(out.contains("println(-a);"), "{out}");
        assert!(out.contains("println(1 - -1);"), "{out}");
    }

    #[test]
    fn assignment_and_arrow_spacing() {
        let src = "fn g(x:i32)->i32{ x }\nfn main(){ let y=1; let z: fn(i32)->i32=g; }\n";
        let out = f(src);
        assert!(out.contains("fn g(x: i32) -> i32 { x }"), "{out}");
        assert!(out.contains("let y = 1;"), "{out}");
        assert!(out.contains("fn(i32) -> i32 = g"), "{out}");
    }

    #[test]
    fn generic_and_comparison_untouched() {
        // 只靠 token 无法区分泛型与比较，两边的空格形态都按原样保留。
        let src = "fn main() {\n    let a: Vec<i32> = Vec::new();\n    let b = 1<2;\n    let c = 1 < 2;\n    println(a.len());\n    println(b);\n    println(c);\n}\n";
        let out = f(src);
        assert!(out.contains("Vec<i32>"), "{out}");
        assert!(out.contains("let b = 1<2;"), "{out}");
        assert!(out.contains("let c = 1 < 2;"), "{out}");
    }

    #[test]
    fn path_separator_and_dot() {
        let src = "fn main() {\n    let s: str = \"x\";\n    let n = s::len().to_string();\n}\n";
        let out = f(src);
        assert!(!out.contains(" :: "), "{out}");
        assert!(!out.contains(" . "), "{out}");
    }

    #[test]
    fn keeps_line_comments() {
        let src = "fn main() {\n        // 缩进注释\n   let x = 1; // 行尾注释\n}\n";
        let want = "fn main() {\n    // 缩进注释\n    let x = 1; // 行尾注释\n}\n";
        assert_eq!(f(src), want);
    }

    #[test]
    fn keeps_inline_block_comment() {
        let src = "fn main() {\n    let x = 1; /* 说明 */ let y = 2;\n}\n";
        let out = f(src);
        assert!(out.contains("/* 说明 */"), "{out}");
        assert!(out.contains("let y = 2;"), "{out}");
    }

    #[test]
    fn multiline_block_comment_is_verbatim() {
        let src = "fn main() {\n  /* 第一行\n     第二行保持原样\n  */\n   let x = 1;\n}\n";
        let out = f(src);
        assert!(out.contains("     第二行保持原样"), "{out}");
        assert!(out.contains("    let x = 1;"), "{out}");
    }

    #[test]
    fn template_string_is_verbatim() {
        let src =
            "fn main() {\n   let name = \"a\";\n   let s = `hi ${name}`;\n   println(s);\n}\n";
        let out = f(src);
        assert!(out.contains("`hi ${name}`"), "{out}");
    }

    #[test]
    fn collapses_blank_lines_and_trailing_ws() {
        let src = "fn main() {   \n\n\n    let x = 1;   \n\n\n}\n";
        let out = f(src);
        assert_eq!(out, "fn main() {\n\n    let x = 1;\n\n}\n");
    }

    #[test]
    fn continuation_lines_indent() {
        let src = "fn main() {\nlet v = Vec::with_capacity(\n10,\n);\n}\n";
        let out = f(src);
        assert!(out.contains("\n        10,\n"), "{out}");
        assert!(out.contains("\n    );\n"), "{out}");
    }

    #[test]
    fn idempotent_on_its_own_output() {
        let src = "fn main( ) {\n  let x=1 ;\n     if x>0 { println( x ) ; }\n}\n";
        let once = f(src);
        let twice = f(&once);
        assert_eq!(once, twice);
    }

    #[test]
    fn block_closure_body_uses_brace_depth_only() {
        // 块体闭包：`(` 的续行缩进不该叠加到块体内层。
        let src = "fn main() {\n    let r = p.map((x) => {\n        let y = x + 1\n        y\n    })\n}\n";
        assert_eq!(f(src), src);
    }

    #[test]
    fn comment_alignment_is_preserved() {
        // 行尾注释的按列对齐不能被压成一个空格。
        let src = "fn main() {\n    println(1)      // 一\n    println(22)     // 二\n}\n";
        assert_eq!(f(src), src);
    }

    #[test]
    fn crlf_is_preserved() {
        let src = "fn main() {\r\n   let x = 1;\r\n}\r\n";
        let out = f(src);
        assert_eq!(out, "fn main() {\r\n    let x = 1;\r\n}\r\n");
    }

    #[test]
    fn lex_error_returns_none() {
        assert!(format("fn main() {\n    let s = \"未闭合\n}\n").is_none());
    }

    #[test]
    fn lx0275_double_underscore_still_formats() {
        // LX0275 是命名规范约束，token 流完整：仍可重排空白且幂等。
        let src = "fn main() {\n   let a__b=1\n}\n";
        let want = "fn main() {\n    let a__b = 1\n}\n";
        let once = f(src);
        assert_eq!(once, want);
        assert_eq!(f(&once), once, "LX0275 源码格式化需幂等");
        // 诊断本身仍然存在：fmt 容忍不等于 check 放过。
        let mut d: Vec<Diag> = Vec::new();
        lex(&once, &mut d);
        assert!(d.iter().any(|x| x.code == "LX0275"));
    }

    #[test]
    fn examples_stay_valid_and_idempotent() {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples");
        fn collect_lx(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
            for e in std::fs::read_dir(dir)
                .expect("examples 目录")
                .filter_map(|e| e.ok())
            {
                let p = e.path();
                if p.is_dir() {
                    collect_lx(&p, out);
                } else if p.extension().map(|x| x == "lx").unwrap_or(false) {
                    out.push(p);
                }
            }
        }
        let mut checked = 0usize;
        let mut entries: Vec<_> = Vec::new();
        collect_lx(std::path::Path::new(dir), &mut entries);
        entries.sort();
        for p in entries {
            let src = std::fs::read_to_string(&p).expect("读取示例");
            let Some(once) = format(&src) else {
                // 少数示例刻意演示编译错误，跳过（词法错误除外，词法错误必须为 None 才算对）。
                continue;
            };
            let twice = format(&once).expect("二次格式化");
            assert_eq!(once, twice, "{} 不满足幂等性", p.display());
            checked += 1;
        }
        assert!(checked > 20, "示例文件太少，疑似路径不对：{checked}");
    }

    #[test]
    fn formatting_examples_keeps_them_valid() {
        // 抽样验证：格式化不会引入诊断。用语义干净的示例做断言。
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples");
        for name in [
            "basics/hello.lx",
            "basics/closures.lx",
            "std/strings.lx",
            "std/iterators.lx",
        ] {
            let p = std::path::Path::new(dir).join(name);
            let Ok(src) = std::fs::read_to_string(&p) else {
                continue;
            };
            assert_still_valid(&src);
        }
    }

    #[test]
    fn raise_syntax_spacing_and_idempotence() {
        for (src, want) in [
            (
                "fn f( x : i32 ) : i32 raise str{raise \"x\"}\n",
                "fn f(x: i32): i32 raise str { raise \"x\" }\n",
            ),
            (
                "fn g( ) raise str{raise \"x\"}\n",
                "fn g() raise str { raise \"x\" }\n",
            ),
            ("fn h(): i32 raise?{1}\n", "fn h(): i32 raise? { 1 }\n"),
            (
                "fn main(){let h = ( x : i32 ) : i32 raise str=>x\nprintln(h(1))}\n",
                "fn main() { let h = (x: i32): i32 raise str => x\n    println(h(1)) }\n",
            ),
        ] {
            let once = f(src);
            assert_eq!(once, want);
            assert_eq!(f(&once), once, "raise 格式化需幂等");
        }
    }

    #[test]
    fn long_chain_wraps_and_is_idempotent() {
        let src = "fn main() {\n    let fade_style = Style::default().w(120.0f32).h(28.0f32).rounded(6.0f32).bg(Color::hex(0x18a058u32)).opacity(0.0f32)\n}\n";
        let want = "fn main() {\n    let fade_style = Style::default()\n        .w(120.0f32)\n        .h(28.0f32)\n        .rounded(6.0f32)\n        .bg(Color::hex(0x18a058u32))\n        .opacity(0.0f32)\n}\n";
        let once = f(src);
        assert_eq!(once, want);
        assert_eq!(f(&once), once, "链式拆行需幂等");
    }

    #[test]
    fn short_chain_and_single_call_stay_inline() {
        let src = "fn main() {\n    let a = x.foo().bar();\n    let b = y.baz();\n}\n";
        let out = f(src);
        assert!(out.contains("let a = x.foo().bar();"), "{out}");
        assert!(out.contains("let b = y.baz();"), "{out}");
        assert_eq!(f(&out), out);
    }

    #[test]
    fn nested_chain_in_call_wraps_and_is_idempotent() {
        let src = "fn main() {\n    return single(Style::default().w(120.0f32).h(28.0f32).rounded(6.0f32).bg(Color::white()))\n}\n";
        let once = f(src);
        assert!(once.contains("return single(Style::default()"), "{once}");
        assert!(once.contains("\n            .w(120.0f32)"), "{once}");
        assert!(once.contains("\n            .h(28.0f32)"), "{once}");
        assert_eq!(f(&once), once, "嵌套链式拆行需幂等");
    }

    #[test]
    fn single_line_ui_dsl_gets_fences_and_tag_indent() {
        let src = "fn main() {\n    let view = ui`<tag></tag>`;\n}\n";
        let want = "fn main() {\n    let view = ui`\n        <tag></tag>\n    `;\n}\n";
        let once = f(src);
        assert_eq!(once, want);
        assert_eq!(f(&once), once, "DSL 围栏格式化需幂等");
    }

    #[test]
    fn ui_dsl_multiline_is_reindented_and_keeps_suffix() {
        let src = "fn build_page(): Widget {\n    return single(ui`<column gap=\"10\">\n  <transition prop=\"opacity\" duration=\"200ms\" easing=\"ease-out\">\n    <container style=\"${fade_style}\"/>\n  </transition>\n</column>`)\n}\n";
        let want = "fn build_page(): Widget {\n    return single(ui`\n        <column gap=\"10\">\n            <transition prop=\"opacity\" duration=\"200ms\" easing=\"ease-out\">\n                <container style=\"${fade_style}\"/>\n            </transition>\n        </column>\n    `)\n}\n";
        let once = f(src);
        assert_eq!(once, want);
        assert_eq!(f(&once), once, "多行 DSL 格式化需幂等");
    }

    #[test]
    fn custom_dsl_uses_config_base_xml_only() {
        let toml = r#"
[[dsl]]
prefix = "form"
base = "xml"

[[dsl.node]]
tag = "row"
render = "row_fn"

[[dsl]]
prefix = "sql"
base = "str"
"#;
        let (cfg, diags) = DslConfig::parse(toml);
        assert!(diags.is_empty(), "{diags:?}");
        let src = "fn main() {\n    let a = form`<row/>`;\n    let b = sql`<row/>`;\n    let c = other`<row/>`;\n}\n";
        let out = format_with_dsl(src, &cfg).expect("可格式化");
        assert!(out.contains("form`\n        <row/>\n    `"), "{out}");
        assert!(
            out.contains("sql`<row/>`"),
            "str 基座 DSL 不应改空白：{out}"
        );
        assert!(out.contains("other`<row/>`"), "未注册前缀保持原样：{out}");
        assert_eq!(format_with_dsl(&out, &cfg).as_deref(), Some(out.as_str()));
    }

    #[test]
    fn plain_template_and_text_dsl_stay_verbatim() {
        let src = "fn main() {\n    let s = `hi ${name}`;\n    let raw = xml`hello`;\n}\n";
        let out = f(src);
        assert!(out.contains("`hi ${name}`"), "{out}");
        assert!(
            out.contains("xml`hello`"),
            "纯文本 DSL 不应加缩进改语义：{out}"
        );
    }
}
