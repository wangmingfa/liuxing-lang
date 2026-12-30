//! `lx fmt`：源码格式化（保守、幂等）。
//!
//! 设计约束：
//! - 只依赖 `lexer` 的 token 流，不建 AST，因此不会因为语法版本演进而失效；
//! - **不改变换行结构**：不主动拆行、不主动合行，只在原有行内重排空白；
//! - 行首缩进按花括号深度 + 未闭合的 `(`/`[` 续行计算，`}`/`)`/`]` 开头的行回退一级；
//! - 行内相邻 token 之间的空格由规则表决定；规则未覆盖的相邻对**保留原有的有无空白**，
//!   这样 `Vec<i32>`（泛型）与 `a < b`（比较）这种只靠 token 无法区分的写法不会被改坏；
//! - 字符串/模板/字符字面量与跨行块注释**整行原样输出**，绝不重排其中内容；
//! - 注释（行注释与单行块注释）作为原子保留，不会被丢弃。
//!
//! 幂等性：输出中相邻 token 之间只可能是"无空白"或"一个空格"，行首缩进只由结构决定，
//! 因此再次格式化的结果与第一次相同（`fmt_tests` 里有对全部示例文件的断言）。

use crate::diagnostics::Diag;
use crate::lexer::{Tok, Token, lex};

/// 格式化源码。返回 `None` 表示源码有词法错误（无法安全重排），调用方应原样保留文件。
///
/// LX0275（标识符含 `__`）是命名规范约束而非结构错误：lexer 仍产出完整的标识符 token，
/// 空白重排是安全的，因此这种诊断不阻断格式化。其余词法错误 span 不可信，仍拒绝。
pub fn format(src: &str) -> Option<String> {
    let mut diags: Vec<Diag> = Vec::new();
    let toks = lex(src, &mut diags);
    if diags.iter().any(|d| d.code != "LX0275") {
        return None;
    }

    let opaques = opaque_ranges(&toks);
    let comments = comment_ranges(src, &opaques);
    let lines = line_ranges(src);

    let mut out: Vec<String> = Vec::new();
    let mut brace_depth: usize = 0;
    let mut paren_depth: usize = 0;

    for &(ls, le) in &lines {
        // 跨行字面量 / 跨行块注释触及的行：原样输出，且不参与深度计算（内容本身就是数据）。
        if let Some(verbatim) = verbatim_line(src, &opaques, &comments, ls, le) {
            out.push(verbatim);
            continue;
        }

        let atoms = build_atoms(src, &toks, &comments, ls, le);
        let code: Vec<&Atom> = atoms.iter().filter(|a| a.kind != Kind::Comment).collect();
        let opens = code.iter().filter(|a| a.kind == Kind::BraceOpen).count();
        let closes = code.iter().filter(|a| a.kind == Kind::BraceClose).count();
        let popens = code.iter().filter(|a| a.kind == Kind::Open).count();
        let pcloses = code.iter().filter(|a| a.kind == Kind::Close).count();

        if atoms.is_empty() {
            out.push(String::new());
        } else {
            let mut units = brace_depth + paren_depth;
            if code
                .first()
                .map(|a| matches!(a.kind, Kind::Close | Kind::BraceClose))
                .unwrap_or(false)
            {
                units = units.saturating_sub(1);
            }
            let mut line = "    ".repeat(units);
            let mut prev: Option<&Atom> = None;
            for a in &atoms {
                if let Some(p) = prev {
                    line.push_str(separator(src, p, a));
                }
                line.push_str(a.text(src));
                prev = Some(a);
            }
            out.push(line);
        }

        brace_depth = (brace_depth + opens).saturating_sub(closes);
        paren_depth = (paren_depth + popens).saturating_sub(pcloses);
        // 行内开了块（`{` 未在同一行闭合）时，缩进交由块深度接管：
        // 例如 `rr.map((x) => {` 的块体内层不应再叠加 `(` 的续行缩进。
        // 只在净开出花括号时清零，`Rect { w: 1 },` 这种同行闭合的不受影响。
        if opens > closes {
            paren_depth = 0;
        }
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

fn opaque_ranges(toks: &[Token]) -> Vec<Range> {
    toks.iter()
        .filter(|t| matches!(t.tok, Tok::Str(_) | Tok::Template { .. } | Tok::Char(_)))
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
        Tok::Int { .. } | Tok::Float { .. } | Tok::Char(_) => Kind::Literal,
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
}
