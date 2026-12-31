//! 递归下降语法分析（SPEC-CORE §3）。
//!
//! 换行规则：Newline 只在 `(` `[` 之外产生；表达式在遇到 Newline 时自然结束
//! （二元运算符必须与左操作数同一行），块内语句由 Newline 或 `;` 分隔。

use crate::ast::*;
use crate::diagnostics::{Diag, Span};
use crate::dslcfg::{DslConfig, DslScopes};
use crate::lexer::{Tok, Token, lex_at};
use crate::module::SourceMap;

pub fn parse_program(toks: &[Token], diags: &mut Vec<Diag>) -> Program {
    parse_program_with_dsl(toks, diags, &DslConfig::default())
}

/// 带 `lx.dsl.toml` 配置解析并展开程序（`check`/`build`/`test`/LSP 用）。
pub fn parse_program_with_dsl(toks: &[Token], diags: &mut Vec<Diag>, cfg: &DslConfig) -> Program {
    let p = parse_program_no_derive_with_dsl(toks, diags, cfg);
    crate::derive::expand(p, diags)
}

/// 带多作用域 `lx.dsl.toml` 配置解析并展开程序：按 `map` 把每个 DSL 字面量还原到
/// 所属源文件，再取该文件自己的配置（依赖包/同包多模块互不串用）。
pub fn parse_program_with_scopes(
    toks: &[Token],
    diags: &mut Vec<Diag>,
    scopes: &DslScopes,
    map: &SourceMap,
) -> Program {
    parse_program_with_scopes_and_prefixes(toks, diags, scopes, map, Vec::new())
}

/// 同 [`parse_program_with_scopes`]，并在 DSL 展开前带上依赖包前缀（`ui` 标签的
/// `@` 包根/依赖包路径解析要按包边界截断）。
pub fn parse_program_with_scopes_and_prefixes(
    toks: &[Token],
    diags: &mut Vec<Diag>,
    scopes: &DslScopes,
    map: &SourceMap,
    pkg_prefixes: Vec<String>,
) -> Program {
    let p = parse_program_items_raw(toks, diags);
    finish_parsed_program(
        Program {
            items: p,
            pkg_deps: Vec::new(),
            pkg_prefixes: Vec::new(),
        },
        diags,
        scopes,
        map,
        pkg_prefixes,
    )
}

/// 错误路径 v2 §9：旧 `Result` 表面硬切（LX0358）。
///
/// 在 token 层统一拦截，类型/表达式/模式/`use`/声明都覆盖，且不误伤用户自己枚举的
/// `Branch::Ok`（`::` 之后的 Ok/Err 是变体名，不拦）；编译器 lower 生成的内部
/// `Result` 走 AST 构造、不再经过 parser，因此不受影响。
fn reject_retired_result_surface(toks: &[Token], diags: &mut Vec<Diag>) {
    let mut after_colon2 = false;
    let mut prev_sig: Option<&Tok> = None;
    let mut depth: i32 = 0;
    let mut enum_body_depth: Option<i32> = None;
    let mut pending_enum = false;
    for t in toks {
        if matches!(t.tok, Tok::Newline) {
            continue;
        }
        if matches!(t.tok, Tok::Enum) {
            pending_enum = true;
        } else if matches!(t.tok, Tok::LBrace) {
            depth += 1;
            if pending_enum {
                enum_body_depth = Some(depth);
                pending_enum = false;
            }
        } else if matches!(t.tok, Tok::RBrace) {
            if enum_body_depth == Some(depth) {
                enum_body_depth = None;
            }
            depth -= 1;
        }
        if let Tok::Ident(name) = &t.tok {
            let enum_variant_decl = enum_body_depth == Some(depth)
                && matches!(prev_sig, Some(Tok::LBrace | Tok::Comma));
            match name.as_str() {
                "Result" => diags.push(Diag::new(
                    "LX0358",
                    "`Result` 已退役并保留给编译器内部：`Result<T, E>` → `T raise E`；`Result::Ok(v)` → `v`；`Result::Err(e)` → `raise e`；`?` → 去掉；`.unwrap_or(x)` → `or x`；`.expect(m)` → `or { panic(m) }`；`match Ok/Err` → `or { … }`",
                    t.span,
                )),
                "Ok" | "Err" if !after_colon2 && !enum_variant_decl => diags.push(Diag::new(
                    "LX0358",
                    format!("`{name}` 随 `Result` 退役：成功值直接写 `v`，错误写 `raise e`；请把函数返回类型改为 `T raise E`"),
                    t.span,
                )),
                _ => {}
            }
        }
        after_colon2 = matches!(t.tok, Tok::ColonColon);
        prev_sig = Some(&t.tok);
    }
}

/// 只做核心语法解析（不跑 struct 方法提升 / 生命周期归一 / DSL / derive）。
/// 供前端按文件缓存：每个源文件片段独立解析后，再统一走 `finish_parsed_program`。
pub fn parse_program_items_raw(toks: &[Token], diags: &mut Vec<Diag>) -> Vec<Item> {
    reject_retired_result_surface(toks, diags);
    let mut p = Parser {
        toks,
        pos: 0,
        diags,
        allow_struct: true,
        stop_is_at: None,
        cast_hint: false,
    };
    p.program().items
}

/// 已按文件拼装好的 raw Program 走完整语法变换链（与整份解析出口完全一致）。
pub fn finish_parsed_program(
    mut p: Program,
    diags: &mut Vec<Diag>,
    scopes: &DslScopes,
    map: &SourceMap,
    pkg_prefixes: Vec<String>,
) -> Program {
    p = crate::ast::lower_struct_methods(p);
    p = crate::ast::normalize_lifecycle_methods(p);
    p.pkg_prefixes = pkg_prefixes;
    let p = crate::dsl::expand_with_scopes(p, diags, scopes, map);
    crate::derive::expand(p, diags)
}

/// 解析但不展开 `#[derive(...)]`；供 `derive::expand` 解析自己生成的合成 impl 源码，
/// 避免递归展开（合成源码不含 DSL，用默认空配置）。
pub(crate) fn parse_program_no_derive(toks: &[Token], diags: &mut Vec<Diag>) -> Program {
    parse_program_no_derive_with_dsl(toks, diags, &DslConfig::default())
}

fn parse_program_no_derive_with_dsl(
    toks: &[Token],
    diags: &mut Vec<Diag>,
    cfg: &DslConfig,
) -> Program {
    reject_retired_result_surface(toks, diags);
    let mut p = Parser {
        toks,
        pos: 0,
        diags,
        allow_struct: true,
        stop_is_at: None,
        cast_hint: false,
    };
    let p = crate::ast::lower_struct_methods(p.program());
    let p = crate::ast::normalize_lifecycle_methods(p);
    crate::dsl::expand_with_cfg(p, diags, cfg)
}

/// 解析单个表达式片段；模板字符串的 `${ ... }` 用这个入口。
pub fn parse_expr_tokens(toks: &[Token], diags: &mut Vec<Diag>) -> Option<Expr> {
    reject_retired_result_surface(toks, diags);
    let mut p = Parser {
        toks,
        pos: 0,
        diags,
        allow_struct: true,
        stop_is_at: None,
        cast_hint: false,
    };
    let e = match p.expr() {
        Ok(e) => e,
        Err(_) => return None,
    };
    p.separators();
    if !matches!(p.tok(), Tok::Eof) {
        let got = p.tok().describe();
        let _: PResult<()> = p.error("LX1009", format!("模板插值里有多余的记号：{got}"));
        return None;
    }
    Some(e)
}

struct Parser<'t, 'd> {
    toks: &'t [Token],
    pos: usize,
    diags: &'d mut Vec<Diag>,
    allow_struct: bool,
    /// 只在 `if` 条件顶层停下的 `is` 下标（供 `if x is pat { ... }` 绑定作用域）。
    stop_is_at: Option<usize>,
    /// `cast_expr` 解析 `as` 后的类型时为 true：`x as u32 < 128` 的 `<` 是比较符
    /// 不是泛型实参（`u32 < 128` 当泛型实参会报看不懂的「需要一个类型」）。
    cast_hint: bool,
}

/// 找到模板插值 `${ ... }` 的匹配 `}`，跳过字符串/字符/嵌套模板。
pub(crate) fn template_expr_end(raw: &str, start: usize) -> Option<usize> {
    let bytes = raw.as_bytes();
    let mut i = start;
    let mut depth = 1usize;
    while i < raw.len() {
        match bytes[i] {
            b'"' => i = skip_quoted(raw, i, b'"')?,
            b'\'' => i = skip_quoted(raw, i, b'\'')?,
            b'`' => i = skip_quoted(raw, i, b'`')?,
            b'{' => {
                depth += 1;
                i += 1;
            }
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
                i += 1;
            }
            b'/' if i + 1 < raw.len() && bytes[i + 1] == b'/' => {
                i += 2;
                while i < raw.len() && bytes[i] != b'\n' {
                    i += 1;
                }
            }
            b'/' if i + 1 < raw.len() && bytes[i + 1] == b'*' => {
                i += 2;
                while i + 1 < raw.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                    i += 1;
                }
                i = (i + 2).min(raw.len());
            }
            b'\\' => {
                i += 1;
                if i < raw.len() {
                    let (_, len) = raw[i..].chars().next().map(|c| (c, c.len_utf8())).unwrap();
                    i += len;
                }
            }
            _ => {
                let (_, len) = raw[i..].chars().next().map(|c| (c, c.len_utf8())).unwrap();
                i += len;
            }
        }
    }
    None
}

fn skip_quoted(raw: &str, start: usize, quote: u8) -> Option<usize> {
    let bytes = raw.as_bytes();
    let mut i = start + 1;
    while i < raw.len() {
        match bytes[i] {
            b if b == quote => return Some(i + 1),
            b'\\' => {
                i += 1;
                if i < raw.len() {
                    let (_, len) = raw[i..].chars().next().map(|c| (c, c.len_utf8())).unwrap();
                    i += len;
                }
            }
            _ => {
                let (_, len) = raw[i..].chars().next().map(|c| (c, c.len_utf8())).unwrap();
                i += len;
            }
        }
    }
    None
}

/// 把模板原文展开为 `"文本" + to_string(表达式) + ...`；`dedent` 为真时先按
/// `DedentPlan` 跳过 `d` 模板需要去掉的缩进。失败时已写诊断，返回 `None`。
/// 普通模板（parser）与 `base = "str"` 的自定义 DSL（dsl.rs）共用同一口径。
pub(crate) fn template_parts(
    raw: &str,
    content_start: usize,
    span: Span,
    dedent: bool,
    extra_escape: Option<&str>,
    diags: &mut Vec<Diag>,
) -> Option<Expr> {
    let plan = if dedent {
        Some(DedentPlan::new(raw))
    } else {
        None
    };
    let mut parts: Vec<Expr> = Vec::new();
    let mut text = String::new();
    let bytes = raw.as_bytes();
    let mut i = 0usize;
    while i < raw.len() {
        if let Some(n) = plan.as_ref().and_then(|p| p.skip_at(i)) {
            i += n;
            continue;
        }
        if bytes[i] == b'\\' {
            if i + 1 < raw.len() {
                let next = raw[i + 1..].chars().next().unwrap();
                if matches!(next, '`' | '$' | '\\') {
                    text.push(next);
                    i += 1 + next.len_utf8();
                    continue;
                }
                if let Some(extra) = extra_escape {
                    if !extra.is_empty() && raw[i + 1..].starts_with(extra) {
                        text.push_str(extra);
                        i += 1 + extra.len();
                        continue;
                    }
                }
            }
            text.push('\\');
            i += 1;
            continue;
        }
        if bytes[i] == b'$' && i + 1 < raw.len() && bytes[i + 1] == b'{' {
            if !text.is_empty() {
                parts.push(Expr::new(ExprKind::Str(std::mem::take(&mut text)), span));
            }
            let expr_start = i + 2;
            let Some(end) = template_expr_end(raw, expr_start) else {
                diags.push(Diag::new("LX1009", "模板插值 `${` 没有闭合", span));
                return None;
            };
            let fragment = &raw[expr_start..end];
            let trimmed = fragment.trim();
            if trimmed.is_empty() {
                diags.push(Diag::new("LX1009", "模板插值不能为空", span));
                return None;
            }
            let lead = fragment.len() - fragment.trim_start().len();
            let toks = lex_at(trimmed, content_start + expr_start + lead, diags);
            let Some(expr) = parse_expr_tokens(&toks, diags) else {
                return None;
            };
            let call = Expr::new(
                ExprKind::Call {
                    callee: Box::new(Expr::new(
                        ExprKind::Path(vec!["to_string".to_string()]),
                        span,
                    )),
                    args: vec![expr],
                    labels: vec![None],
                },
                span,
            );
            parts.push(call);
            i = end + 1;
            continue;
        }
        let (c, len) = raw[i..].chars().next().map(|c| (c, c.len_utf8())).unwrap();
        text.push(c);
        i += len;
    }
    if !text.is_empty() {
        parts.push(Expr::new(ExprKind::Str(text), span));
    }
    if parts.is_empty() {
        return Some(Expr::new(ExprKind::Str(String::new()), span));
    }
    // 模板 `${...}` 展开成 `"文本" + to_string(...) + ...`。不能按左结合
    // 逐个套 `Binary(Add)`：20+ 处插值会叠出 40+ 层 AST，sema lowering 与
    // codegen 的递归遍历在 1MB CLI 工作线程栈上会栈溢出。这里构造成平衡树，
    // 叶子顺序不变（求值仍是左到右，字符串拼接语义不变），深度只有 O(log n)。
    Some(build_concat_tree(parts))
}

fn build_concat_tree(mut parts: Vec<Expr>) -> Expr {
    if parts.len() == 1 {
        return parts.pop().unwrap();
    }
    let right = parts.split_off(parts.len() / 2);
    let lhs = build_concat_tree(parts);
    let rhs = build_concat_tree(right);
    let span = lhs.span.merge(rhs.span);
    Expr::new(
        ExprKind::Binary {
            op: BinOp::Add,
            lhs: Box::new(lhs),
            rhs: Box::new(rhs),
        },
        span,
    )
}

/// `d\`` 模板的编译期 dedent 计划：只记录需要从原文跳过的字节区间。
struct DedentPlan {
    skips: Vec<(usize, usize)>,
}

impl DedentPlan {
    fn new(raw: &str) -> Self {
        let bytes = raw.as_bytes();
        let len = raw.len();
        if len == 0 {
            return Self { skips: Vec::new() };
        }
        // 标记 `${...}` 内部区间；表达式源码不参与模板输出的缩进计算。
        let mut in_expr = vec![false; len];
        let mut i = 0usize;
        while i < len {
            if bytes[i] == b'\\' {
                i += 1;
                if i < len {
                    let (_, n) = raw[i..].chars().next().map(|c| (c, c.len_utf8())).unwrap();
                    i += n;
                }
                continue;
            }
            if bytes[i] == b'$' && i + 1 < len && bytes[i + 1] == b'{' {
                if let Some(end) = template_expr_end(raw, i + 2) {
                    for mask in in_expr.iter_mut().take(end + 1).skip(i) {
                        *mask = true;
                    }
                    i = end + 1;
                    continue;
                }
            }
            let (_, n) = raw[i..].chars().next().map(|c| (c, c.len_utf8())).unwrap();
            i += n;
        }

        let mut skips: Vec<(usize, usize)> = Vec::new();
        if bytes[0] == b'\n' {
            skips.push((0, 1));
        }

        let mut line_starts: Vec<usize> = vec![0];
        for (idx, b) in bytes.iter().enumerate() {
            if *b == b'\n' && idx + 1 < len {
                line_starts.push(idx + 1);
            }
        }

        let mut common: Option<String> = None;
        let mut prefix_ranges: Vec<(usize, String)> = Vec::new();
        for &start in &line_starts {
            if start >= len {
                continue;
            }
            if in_expr[start] {
                // 行首就是 `${` 时，这一行的可见缩进是 0；
                // 若行首位于表达式源码内部，则这一行不是模板输出行，直接忽略。
                if bytes[start] == b'$' && start + 1 < len && bytes[start + 1] == b'{' {
                    common = Some(String::new());
                }
                continue;
            }
            let mut p = start;
            while p < len && !in_expr[p] && matches!(bytes[p], b' ' | b'\t') {
                p += 1;
            }
            let blank = p >= len || bytes[p] == b'\n';
            if blank {
                continue;
            }
            let pref = &raw[start..p];
            prefix_ranges.push((start, pref.to_string()));
            common = Some(match common {
                Some(cur) => common_ws_prefix(&cur, pref),
                None => pref.to_string(),
            });
        }

        let n = common.map(|p| p.len()).unwrap_or(0);
        if n > 0 {
            for (start, pref) in prefix_ranges {
                if pref.len() >= n {
                    skips.push((start, start + n));
                }
            }
        }

        // 去掉结尾换行；如果最后一行只有空白（常见于闭合反引号前），整行去掉。
        let last_line = raw.rfind('\n').map(|p| p + 1).unwrap_or(0);
        let last_blank = last_line < len
            && !in_expr[last_line]
            && bytes[last_line..].iter().all(|b| *b == b' ' || *b == b'\t');
        let mut end = len;
        if last_blank {
            end = last_line;
            if end > 0 && bytes[end - 1] == b'\n' {
                end -= 1;
            }
        } else if bytes[len - 1] == b'\n' {
            end = len - 1;
        }
        if end < len {
            skips.push((end, len));
        }

        // 合并重叠区间，保证 skip_at 只需看一个区间。
        skips.sort_by_key(|(start, _)| *start);
        let mut merged: Vec<(usize, usize)> = Vec::new();
        for (start, end) in skips {
            if end <= start {
                continue;
            }
            match merged.last_mut() {
                Some((_, last_end)) if start <= *last_end => {
                    *last_end = (*last_end).max(end);
                }
                _ => merged.push((start, end)),
            }
        }
        Self { skips: merged }
    }

    fn skip_at(&self, i: usize) -> Option<usize> {
        self.skips
            .iter()
            .find(|(start, end)| *start == i && *end > i)
            .map(|(start, end)| end - start)
    }
}

fn common_ws_prefix(a: &str, b: &str) -> String {
    let n = a.bytes().zip(b.bytes()).take_while(|(x, y)| x == y).count();
    a[..n].to_string()
}

struct PErr {
    span: Span,
}

type PResult<T> = Result<T, PErr>;

impl Parser<'_, '_> {
    // ---- 基元 ------------------------------------------------------------

    fn tok(&self) -> &Tok {
        &self.toks[self.pos.min(self.toks.len() - 1)].tok
    }

    fn tok_at(&self, n: usize) -> &Tok {
        let i = (self.pos + n).min(self.toks.len() - 1);
        &self.toks[i].tok
    }

    fn span(&self) -> Span {
        self.toks[self.pos.min(self.toks.len() - 1)].span
    }

    /// 上一个已消费记号的 span。
    fn prev_span(&self) -> Span {
        let i = self.pos.saturating_sub(1);
        self.toks.get(i).map(|t| t.span).unwrap_or_default()
    }

    /// 以“起点 span 到上一个已消费记号”覆盖整个表达式节点。
    fn node(&self, kind: ExprKind, start: Span) -> Expr {
        Expr::new(kind, start.merge(self.prev_span()))
    }

    fn bin(&self, op: BinOp, lhs: Expr, rhs: Expr) -> Expr {
        let span = lhs.span.merge(rhs.span);
        Expr::new(
            ExprKind::Binary {
                op,
                lhs: Box::new(lhs),
                rhs: Box::new(rhs),
            },
            span,
        )
    }

    fn bump(&mut self) -> Token {
        let t = self.toks[self.pos.min(self.toks.len() - 1)].clone();
        if self.pos < self.toks.len() - 1 {
            self.pos += 1;
        }
        t
    }

    fn at(&self, t: &Tok) -> bool {
        self.tok() == t
    }

    fn eat(&mut self, t: &Tok) -> bool {
        if self.at(t) {
            self.bump();
            true
        } else {
            false
        }
    }

    fn ident(&mut self, what: &str) -> PResult<String> {
        if let Tok::Ident(name) = self.tok().clone() {
            self.bump();
            Ok(name)
        } else {
            self.error("LX1001", format!("期望{what}"))
        }
    }

    fn error<T>(&mut self, code: &'static str, msg: impl Into<String>) -> PResult<T> {
        let span = self.span();
        let msg = msg.into();
        self.diags.push(Diag::new(code, msg, span));
        Err(PErr { span })
    }

    /// 记一条诊断但继续解析（用于"能继续就继续"的检查）
    fn report(&mut self, code: &'static str, msg: impl Into<String>) {
        let span = self.span();
        let msg = msg.into();
        self.diags.push(Diag::new(code, msg, span));
    }

    /// 校验正则字面量 `/pattern/flags`；失败报 LX1011 并把 span 映射到模式/标志字符。
    fn check_regex_literal(&mut self, sp: Span, pattern: &str, flags: &str) {
        let Err(e) = crate::regex_literal::validate(pattern, flags) else {
            return;
        };
        let (start, end, msg) = if e.in_flags {
            let flag_start = sp.start + 1 + pattern.len() + 1;
            let s = flag_start + e.offset;
            let ch_len = flags[e.offset..]
                .chars()
                .next()
                .map(|c| c.len_utf8())
                .unwrap_or(1);
            (
                s,
                s + ch_len,
                format!("正则字面量标志错误（偏移 {}）: {}", e.offset, e.message),
            )
        } else {
            let s = sp.start + 1 + e.offset;
            let ch_len = pattern[e.offset..]
                .chars()
                .next()
                .map(|c| c.len_utf8())
                .unwrap_or(1);
            (
                s,
                s + ch_len,
                format!("模式内偏移 {}: {}", e.offset, e.message),
            )
        };
        self.diags
            .push(Diag::new("LX1011", msg, Span::new(start, end)));
    }

    fn expect(&mut self, t: Tok, what: &str) -> PResult<Token> {
        if self.at(&t) {
            Ok(self.bump())
        } else {
            let got = self.tok().describe();
            self.error("LX1002", format!("期望{what}，实际是{got}"))
        }
    }

    fn separators(&mut self) {
        while matches!(self.tok(), Tok::Newline | Tok::Semi) {
            self.bump();
        }
    }

    /// 跳过换行/分号分隔符，返回其中 `;` 的个数。
    ///
    /// 用于「空语句」判定：语句位置上的分号只有两种合法来源——上一条语句没
    /// 自己吃掉自己的结尾分号（此时最多一个），或者语句自己吃掉了（此时不该
    /// 再有）。多出来的 `;` 是空语句，要报 `LX0336`。
    fn skip_separators_counting_semi(&mut self) -> (usize, Span) {
        // span 取「第一个 `;`」的位置，而不是分隔符序列开头：序列常常以换行打头，
        // 报错时箭头指到换行上会看不出是哪处分号多余。没有 `;` 时退回当前记号位置。
        let mut span = self.span();
        let mut saw_semi = false;
        let mut n = 0;
        while matches!(self.tok(), Tok::Newline | Tok::Semi) {
            if matches!(self.tok(), Tok::Semi) {
                if !saw_semi {
                    span = self.span();
                    saw_semi = true;
                }
                n += 1;
            }
            self.bump();
        }
        (n, span)
    }

    /// 判「语句/项位置上的分号是不是空语句」。`prev_consumed_semi` 表示上一条
    /// 语句/项自己吃掉了结尾的 `;`；`had_prev` 表示前面确实有一条语句/项
    /// （块/程序开头就是 `;` 也算空语句）。返回 true 表示有多的分号。
    fn empty_semicolon(prev_consumed_semi: bool, had_prev: bool, semis: usize) -> bool {
        if !had_prev {
            return semis > 0;
        }
        semis > usize::from(!prev_consumed_semi)
    }

    fn at_item_start(&self) -> bool {
        matches!(
            self.tok(),
            Tok::Pub
                | Tok::Copy
                | Tok::Unsafe
                | Tok::Hash
                | Tok::Fn
                // `extern fn`：项恢复要把它当项起点，否则声明里出错会跳过整项
                | Tok::Extern
                | Tok::Struct
                | Tok::Enum
                | Tok::Trait
                | Tok::Impl
                | Tok::Mod
                | Tok::Use
                | Tok::Const
                | Tok::Let
        )
    }

    // ---- 程序与项 --------------------------------------------------------

    fn program(&mut self) -> Program {
        let mut items = Vec::new();
        // 与 `block()` 同一口径：空语句（多出来的 `;`）一律报错。
        let mut prev_consumed_semi = false;
        let mut had_prev = false;
        loop {
            let (semis, semi_span) = self.skip_separators_counting_semi();
            if Self::empty_semicolon(prev_consumed_semi, had_prev, semis) {
                self.diags.push(Diag::new(
                    "LX0336",
                    "多余的分号：空语句不允许；一处分号只用来结束一条语句",
                    semi_span,
                ));
            }
            if matches!(self.tok(), Tok::Eof) {
                break;
            }
            let before = self.pos;
            match self.item() {
                Ok(item) => {
                    items.push(item);
                    had_prev = true;
                    prev_consumed_semi =
                        self.pos > 0 && matches!(self.toks[self.pos - 1].tok, Tok::Semi);
                    // 顶层项之间同样必须有换行或 `;` 分隔（与 `block()` 的语句
                    // 分隔检查同一口径）：`fn f(): i64 { 1 } fn g(): i64 { 2 }`
                    // 写成一行且无分隔时要报错，别静默当成两个项。
                    // 判据同 `block()`：看「当前/上一个记号」，因为项解析可能会
                    // 吃掉自己的结尾记号。
                    let prev_sep = self.pos > 0
                        && matches!(self.toks[self.pos - 1].tok, Tok::Newline | Tok::Semi);
                    if !matches!(self.tok(), Tok::Newline | Tok::Semi | Tok::Eof) && !prev_sep {
                        let got = self.tok().describe();
                        self.diags.push(Diag::new(
                            "LX0336",
                            format!(
                                "顶层项没有正确结束：{got} 是多余的记号；两个顶层项之间要用换行或 `;` 分隔"
                            ),
                            self.span(),
                        ));
                        self.recover_item();
                    }
                }
                Err(_) => {
                    self.recover_item();
                    if self.pos == before {
                        self.pos += 1;
                    }
                }
            }
        }
        Program {
            items,
            pkg_deps: Vec::new(),
            pkg_prefixes: Vec::new(),
        }
    }

    fn recover_item(&mut self) {
        if matches!(self.tok(), Tok::Eof) {
            return;
        }
        self.pos += 1;
        while !self.at_item_start() && !matches!(self.tok(), Tok::Eof) {
            self.pos += 1;
        }
    }
    fn item(&mut self) -> PResult<Item> {
        let attrs = self.attrs()?;
        let mut is_pub = false;
        let mut pub_all = false;
        if self.eat(&Tok::Pub) {
            is_pub = true;
            // `pub(all)`：一键公开 struct 全部字段 / enum 全部变体的字段。
            // 只认这一个括号参数（v0 不做 `pub(crate)` 等其它可见性修饰）。
            if self.eat(&Tok::LParen) {
                match self.tok().clone() {
                    Tok::Ident(n) if n == "all" => {
                        self.bump();
                    }
                    _ => {
                        return self.error(
                            "LX0297",
                            "`pub(…)` 只支持 `pub(all)`；v0 不做 `pub(crate)` 等其它可见性修饰",
                        );
                    }
                }
                self.expect(Tok::RParen, "`)`")?;
                pub_all = true;
            }
        }
        let is_copy = self.eat(&Tok::Copy);
        // §17.2：`unsafe share struct/enum` —— 唯一的手写 share 入口。
        // `share` 是上下文关键字（不进词法关键字表，免得撞用户标识符）。
        let mut is_unsafe_share = false;
        if matches!(self.tok(), Tok::Unsafe)
            && matches!(self.tok_at(1), Tok::Ident(n) if n == "share")
        {
            self.pos += 2;
            is_unsafe_share = true;
        }
        if pub_all && !matches!(self.tok(), Tok::Struct | Tok::Enum) {
            let is_type_alias = matches!(self.tok(), Tok::Ident(n) if n == "type")
                && matches!(self.tok_at(1), Tok::Ident(_));
            if is_type_alias {
                // 仍按 type 别名继续解析，免得错误恢复把 `fn(...)` 里的 `fn` 当顶层项再报一条
                let span = self.span();
                self.diags.push(Diag::new(
                    "LX0297",
                    "`pub(all)` 只能用在 `struct` 或 `enum` 前",
                    span,
                ));
            } else {
                return self.error("LX0297", "`pub(all)` 只能用在 `struct` 或 `enum` 前");
            }
        }
        match self.tok().clone() {
            Tok::Trait
            | Tok::Impl
            | Tok::Mod
            | Tok::Use
            | Tok::Const
            | Tok::Let
            | Tok::Fn
            | Tok::Async
                if is_unsafe_share =>
            {
                let span = self.span();
                self.diags.push(Diag::new(
                    "LX0282",
                    "`unsafe share` 只能用在 `struct` 或 `enum` 声明前",
                    span,
                ));
                Err(PErr { span })
            }
            Tok::Extern if matches!(self.tok_at(1), Tok::Ident(n) if n == "type") => {
                if let Some(a) = attrs.first() {
                    self.diags.push(Diag::new(
                        "LX0281",
                        format!("属性 `#[{}]` 不能用在 extern type 声明前", a.name),
                        a.span,
                    ));
                }
                self.extern_type_decl(is_pub)
            }
            Tok::Fn | Tok::Async | Tok::Blocking | Tok::Extern => {
                self.check_fn_attrs(&attrs)?;
                Ok(Item::Fn(self.fn_decl(is_pub, attrs)?))
            }
            Tok::Struct => {
                self.check_type_attrs(&attrs, "struct")?;
                self.struct_decl(attrs, is_pub, pub_all, is_copy, is_unsafe_share)
            }
            Tok::Enum => {
                self.check_type_attrs(&attrs, "enum")?;
                self.enum_decl(attrs, is_pub, pub_all, is_copy, is_unsafe_share)
            }
            // `type Name = fn(...)`：`type` 是上下文关键字（只在项位置、后跟标识符时生效，
            // 不进词法关键字表，`let type = …` 这类标识符用法不受影响）。
            // 放在通用属性错误分支之前，避免 `#[derive] type` 恢复时把别名里的
            // `fn(...)` 误当顶层函数再报一条。
            Tok::Ident(ref n) if n == "type" && matches!(self.tok_at(1), Tok::Ident(_)) => {
                if is_unsafe_share {
                    let span = self.span();
                    self.diags.push(Diag::new(
                        "LX0282",
                        "`unsafe share` 只能用在 `struct` 或 `enum` 声明前",
                        span,
                    ));
                    return Err(PErr { span });
                }
                if let Some(a) = attrs.first() {
                    let msg = if a.name == "derive" {
                        "`#[derive(...)]` 只能用在 `struct` 或 `enum` 前，不能用在类型别名前"
                            .to_string()
                    } else {
                        format!("属性 `#[{}]` 只能用在函数上，不能用在类型别名前面", a.name)
                    };
                    self.diags.push(Diag::new("LX0281", msg, a.span));
                }
                Ok(Item::TypeAlias(self.type_alias_decl(is_pub)?))
            }
            other if !attrs.is_empty() => {
                let span = attrs.first().map(|a| a.span).unwrap_or_else(|| self.span());
                let what = other.describe();
                let msg = if attrs[0].name == "derive" {
                    format!("`#[derive(...)]` 只能用在 `struct` 或 `enum` 前，不能用在{what}前面")
                } else {
                    format!(
                        "属性 `#[{}]` 只能用在函数上，不能用在{what}前面",
                        attrs[0].name
                    )
                };
                self.diags.push(Diag::new("LX0281", msg, span));
                Err(PErr { span })
            }
            Tok::Trait => self.trait_decl(is_pub),
            Tok::Impl => self.impl_block(),
            Tok::Mod => self.mod_decl(),
            Tok::Use => self.use_decl(is_pub),
            Tok::Const => self.const_decl(is_pub),
            Tok::Let => {
                let g = self.global_let(is_pub)?;
                Ok(Item::GlobalLet(g))
            }
            Tok::ErrDefer => {
                let span = self.span();
                self.bump();
                self.diags
                    .push(Diag::new("LX0307", "`errdefer` 只能用在块内", span));
                Err(PErr { span })
            }
            other => {
                let d = other.describe();
                self.error("LX1003", format!("这里需要一个顶层项，实际是{d}"))
            }
        }
    }

    fn type_alias_decl(&mut self, is_pub: bool) -> PResult<TypeAliasDecl> {
        let start = self.span();
        self.bump(); // 上下文关键字 `type`
        let name = self.ident("类型别名")?;
        // 泛型参数：带了泛型就是名义类型别名（`type Text[T] = Widget[T]`），
        // 纯书写别名——别名名不进方法表、不作 impl 目标、不支持限定构造
        // （`Text::new` 不会静默命中 `Widget::new`，见 sema 的登记口径）。
        let generics = self.generics()?;
        self.expect(Tok::Eq, "`=`")?;
        let ty = self.ty()?;
        self.eat(&Tok::Semi);
        let span = start.merge(self.prev_span());
        // RHS 两种合法形态：函数类型（`type Cb = fn(i32): void`）或类型路径
        //（`type Numbers = Vec<i32>` 全实例化、`type Text<T> = Widget<T>` 带参数）。
        // 引用/切片/元组等不成 alias 目标（它们没有可唯一化的名字）。
        if !matches!(ty, Type::Fn { .. } | Type::Path { .. }) {
            let d = Diag::new(
                "LX0298",
                "`type` 别名的右侧必须是函数类型（`fn(...)`）或类型路径（`Vec<i32>` / `Widget<T>`）：引用、切片等不成别名目标",
                span,
            );
            self.diags.push(d);
            return Err(PErr { span });
        }
        Ok(TypeAliasDecl {
            span,
            is_pub,
            name,
            generics,
            ty,
        })
    }

    fn generics(&mut self) -> PResult<Vec<GenericParam>> {
        let mut out = Vec::new();
        if !self.eat(&Tok::Lt) {
            return Ok(out);
        }
        loop {
            if self.eat(&Tok::Gt) {
                break;
            }
            let name = self.ident("泛型参数名")?;
            let mut bounds = Vec::new();
            if self.eat(&Tok::Colon) {
                bounds.push(self.trait_ref()?);
                while self.eat(&Tok::Plus) {
                    bounds.push(self.trait_ref()?);
                }
            }
            out.push(GenericParam { name, bounds });
            if self.eat(&Tok::Comma) {
                continue;
            }
            self.expect(Tok::Gt, "`>`")?;
            break;
        }
        Ok(out)
    }

    /// trait 引用：`Path` 或 `Path<Arg, ...>`（泛型约束/父 trait/关联类型界限共用）。
    fn trait_ref(&mut self) -> PResult<TraitRef> {
        let path = self.path()?;
        let args = self.generic_args()?;
        Ok(TraitRef { path, args })
    }

    /// 类型前的属性只允许 `#[derive(...)]`；测试属性等标在 struct/enum 上报 LX0281。
    fn check_type_attrs(&mut self, attrs: &[Attr], what: &str) -> PResult<()> {
        if let Some(a) = attrs.iter().find(|a| a.name != "derive") {
            let span = a.span;
            self.diags.push(Diag::new(
                "LX0281",
                format!("属性 `#[{}]` 只能用在函数上，不能用在{what}前面", a.name),
                span,
            ));
            return Err(PErr { span });
        }
        Ok(())
    }

    /// 函数前不允许 `#[derive(...)]`（它只作用于类型声明）。
    fn check_fn_attrs(&mut self, attrs: &[Attr]) -> PResult<()> {
        if let Some(a) = attrs.iter().find(|a| a.name == "derive") {
            let span = a.span;
            self.diags.push(Diag::new(
                "LX0281",
                "`#[derive(...)]` 只能用在 `struct` 或 `enum` 前，不能用在函数前",
                span,
            ));
            return Err(PErr { span });
        }
        Ok(())
    }

    /// `#[test]` / `#[bench]` / `#[should_panic]` / `#[snapshot]` / `#[ignore]` / `#[derive(...)]`；
    /// 前五个不带参数，`derive` 带一个 trait 名单（`Eq`、`Ord`、`Display`）。
    fn attrs(&mut self) -> PResult<Vec<Attr>> {
        let mut out = Vec::new();
        while self.at(&Tok::Hash) {
            let span = self.span();
            self.bump();
            self.expect(Tok::LBracket, "`[`")?;
            let name = self.ident("属性名")?;
            if name == "derive" {
                if !self.eat(&Tok::LParen) {
                    self.diags.push(Diag::new(
                        "LX0310",
                        "`#[derive(...)]` 需要括号里的 trait 列表（支持 `Eq`、`Ord`、`Display`、`Hash`、`Json`、`Hot`）",
                        span,
                    ));
                    return Err(PErr { span });
                }
                let mut args = Vec::new();
                loop {
                    if self.eat(&Tok::RParen) {
                        break;
                    }
                    let arg = self.ident("派生 trait 名")?;
                    args.push(arg);
                    if self.eat(&Tok::Comma) {
                        // 允许尾逗号：`#[derive(Eq, Ord,)]`
                        if self.eat(&Tok::RParen) {
                            break;
                        }
                        continue;
                    }
                    self.expect(Tok::RParen, "`)`")?;
                    break;
                }
                if args.is_empty() {
                    self.diags.push(Diag::new(
                        "LX0310",
                        "`#[derive(...)]` 的 trait 列表不能为空；支持 `Eq`、`Ord`、`Display`、`Hash`、`Json`、`Hot`",
                        span,
                    ));
                    return Err(PErr { span });
                }
                self.expect(Tok::RBracket, "`]`")?;
                out.push(Attr {
                    span,
                    name,
                    args,
                    kv: Vec::new(),
                });
            } else if name == "export" {
                // `#[export(symbol = "lx_hot_abi_version")]`：把顶层 lx 函数导出为
                // 精确的 C ABI 符号（用于热模块等共享库入口；只接受 `symbol = "..."`）。
                if !self.eat(&Tok::LParen) {
                    self.diags.push(Diag::new(
                        "LX0320",
                        "`#[export(...)]` 需要括号里的 `symbol = \"...\"`，如 `#[export(symbol = \"lx_hot_abi_version\")]`",
                        span,
                    ));
                    return Err(PErr { span });
                }
                let mut kv: Vec<(String, crate::ast::FfiVal)> = Vec::new();
                loop {
                    if self.eat(&Tok::RParen) {
                        break;
                    }
                    let key = self.ident("export 参数名")?;
                    self.expect(Tok::Eq, "`=`")?;
                    match self.tok().clone() {
                        Tok::Str(v) => {
                            self.bump();
                            if kv.iter().any(|(k, _)| *k == key) {
                                self.diags.push(Diag::new(
                                    "LX0320",
                                    format!("`#[export(...)]` 的键 `{key}` 重复了"),
                                    span,
                                ));
                                return Err(PErr { span });
                            }
                            kv.push((key, crate::ast::FfiVal::Str(v)));
                        }
                        _ => {
                            self.diags.push(Diag::new(
                                "LX0320",
                                "`#[export(...)]` 的值必须是字符串字面量",
                                self.span(),
                            ));
                            return Err(PErr { span });
                        }
                    }
                    if self.eat(&Tok::Comma) {
                        if self.eat(&Tok::RParen) {
                            break;
                        }
                        continue;
                    }
                    self.expect(Tok::RParen, "`)`")?;
                    break;
                }
                self.expect(Tok::RBracket, "`]`")?;
                out.push(Attr {
                    span,
                    name,
                    args: Vec::new(),
                    kv,
                });
            } else if name == "ffi" {
                // `#[ffi(abi = "c", symbol = "abs", borrow = ["s"], owned = ["p"])]`
                // ——FFI 稿 v1.2 阶段 1b，P1=A。只认 `key = 值`，值必须是字符串字面量
                // 或字符串字面量数组；键不校验语义（交 sema，便于集中报未知键）。
                if !self.eat(&Tok::LParen) {
                    self.diags.push(Diag::new(
                        "LX0320",
                        "`#[ffi(...)]` 需要括号里的键值实参，如 `#[ffi(symbol = \"abs\", borrow = [\"s\"])]`",
                        span,
                    ));
                    return Err(PErr { span });
                }
                let mut kv: Vec<(String, crate::ast::FfiVal)> = Vec::new();
                loop {
                    if self.eat(&Tok::RParen) {
                        break;
                    }
                    let key = self.ident("ffi 参数名")?;
                    self.expect(Tok::Eq, "`=`")?;
                    let val = if self.eat(&Tok::LBracket) {
                        let mut vals = Vec::new();
                        loop {
                            if self.eat(&Tok::RBracket) {
                                break;
                            }
                            match self.tok().clone() {
                                Tok::Str(v) => {
                                    vals.push(v);
                                    self.bump();
                                }
                                _ => {
                                    self.diags.push(Diag::new(
                                        "LX0320",
                                        "`#[ffi(...)]` 的列表元素必须是字符串字面量",
                                        self.span(),
                                    ));
                                    return Err(PErr { span });
                                }
                            }
                            if self.eat(&Tok::Comma) {
                                continue;
                            }
                            self.expect(Tok::RBracket, "`]`")?;
                            break;
                        }
                        crate::ast::FfiVal::List(vals)
                    } else {
                        match self.tok().clone() {
                            Tok::Str(v) => {
                                self.bump();
                                crate::ast::FfiVal::Str(v)
                            }
                            _ => {
                                self.diags.push(Diag::new(
                                    "LX0320",
                                    format!("`#[ffi({key} = ...)]` 的值必须是字符串或字符串数组"),
                                    self.span(),
                                ));
                                return Err(PErr { span });
                            }
                        }
                    };
                    if kv.iter().any(|(k, _)| *k == key) {
                        self.diags.push(Diag::new(
                            "LX0320",
                            format!("`#[ffi(...)]` 的键 `{key}` 重复了"),
                            span,
                        ));
                        return Err(PErr { span });
                    }
                    kv.push((key, val));
                    if self.eat(&Tok::Comma) {
                        // 允许尾逗号：`#[ffi(symbol = "abs",)]`
                        if self.eat(&Tok::RParen) {
                            break;
                        }
                        continue;
                    }
                    self.expect(Tok::RParen, "`)`")?;
                    break;
                }
                self.expect(Tok::RBracket, "`]`")?;
                out.push(Attr {
                    span,
                    name,
                    args: Vec::new(),
                    kv,
                });
            } else {
                if !self.at(&Tok::RBracket) {
                    let span = self.span();
                    self.diags.push(Diag::new(
                        "LX0282",
                        "属性暂不支持参数，目前只支持 `#[test]`、`#[bench]`、`#[should_panic]`、`#[snapshot]`、`#[ignore]`，以及带参数列表的 `#[derive(Eq, Ord, Display, Hash, Json, Hot)]`",
                        span,
                    ));
                    return Err(PErr { span });
                }
                self.bump();
                if name != "test"
                    && name != "bench"
                    && name != "should_panic"
                    && name != "snapshot"
                    && name != "ignore"
                    && name != "lxpkg"
                {
                    self.diags.push(Diag::new(
                        "LX0280",
                        format!(
                            "未知属性 `#[{name}]`；目前只支持 `#[test]`、`#[bench]`、`#[should_panic]`、`#[snapshot]`、`#[ignore]`、`#[lxpkg]` 与 `#[derive(...)]`"
                        ),
                        span,
                    ));
                    return Err(PErr { span });
                }
                out.push(Attr {
                    span,
                    name,
                    args: Vec::new(),
                    kv: Vec::new(),
                });
            }
            // 属性与被标注项可以隔一个换行：`#[test]` 自己占一行是惯用写法
            while matches!(self.tok(), Tok::Newline) {
                self.bump();
            }
        }
        Ok(out)
    }

    /// `extern type Name;`：外部不透明类型（FFI 稿 P8 扩展），只能用于 `Ptr<Name>`。
    fn extern_type_decl(&mut self, is_pub: bool) -> PResult<Item> {
        let span = self.span();
        self.bump(); // extern
        self.bump(); // type（已在 item() 里确认）
        let name = self.ident("外部类型名")?;
        let generics = self.generics()?;
        let had_semi = {
            let mut k = 0;
            while matches!(self.tok_at(k), Tok::Newline) {
                k += 1;
            }
            matches!(self.tok_at(k), Tok::Semi)
        };
        self.separators();
        if !had_semi {
            self.diags.push(Diag::new(
                "LX0316",
                format!("`extern type {name}` 是声明，结尾要写 `;`"),
                self.span(),
            ));
        }
        Ok(Item::ExternType(ExternTypeDecl {
            span,
            is_pub,
            name,
            generics,
        }))
    }

    fn fn_decl(&mut self, is_pub: bool, attrs: Vec<Attr>) -> PResult<FnDecl> {
        let span = self.span();
        // `extern fn`（FFI 稿 v1.2 P1=A）：外部函数声明，没有函数体。
        // 写在 `fn` 之前；extern 不与 async/blocking 叠加（那是 C 函数，不挂 lx 运行时）。
        let is_extern = self.eat(&Tok::Extern);
        let is_async = self.eat(&Tok::Async);
        let is_blocking = self.eat(&Tok::Blocking);
        self.expect(Tok::Fn, "`fn`")?;
        if is_extern && (is_async || is_blocking) {
            self.diags.push(Diag::new(
                "LX0317",
                "`extern fn` 不能和 `async`/`blocking` 一起用：外部函数由 C 实现，不走 lx 运行时",
                span,
            ));
        }
        let name = self.ident("函数名")?;
        let generics = self.generics()?;
        let (params, is_variadic) = self.params(is_extern)?;
        // 友好提示：lx 返回类型用 `:`（`fn f(): i32`），不是 Rust 式的 `->`。
        // `->` 被词法切成 `-` + `>`，不拦的话错误会落在函数体的 `{` 上
        // （「期望`{`，实际是`-`」），看不出是返回类型写错了。拦下后吃掉
        // `->` 和误写的返回类型，让函数体照常解析，只出一条专门诊断。
        let mut hinted_ret: Option<Type> = None;
        let mut ret_span: Option<Span> = None;
        if self.at(&Tok::Minus) && matches!(self.tok_at(1), Tok::Gt) {
            self.diags.push(Diag::new(
                "LX0382",
                "返回类型用 `:` 写（`fn f(): i32`），不是 `->`",
                self.span(),
            ));
            self.bump();
            self.bump();
            let ts = self.span();
            hinted_ret = Some(self.ty()?);
            ret_span = Some(ts.merge(self.prev_span()));
        }
        let ret = if self.eat(&Tok::Colon) {
            let ts = self.span();
            let t = self.ty()?;
            ret_span = Some(ts.merge(self.prev_span()));
            Some(t)
        } else {
            hinted_ret
        };
        let ret = self.raise_suffix(ret)?;
        if ret_span.is_some() {
            match ret_span {
                Some(sp) => ret_span = Some(sp.merge(self.prev_span())),
                None => {}
            }
        }
        // `#[lxpkg]`：预编译包接口 stub 的“有 Lx ABI 但无函数体”声明。
        // 只允许写在 `.lxpkg` 生成的接口源里；语义检查仍按普通 Lx 函数，代码生成
        // 只发射原型、不发射函数体，链接到预编译对象。
        let is_lxpkg = attrs.iter().any(|a| a.name == "lxpkg");
        if is_lxpkg && (is_extern || is_async || is_blocking) {
            self.diags.push(Diag::new(
                "LX0403",
                "`#[lxpkg]` 只能用于同步的普通 Lx 函数声明".to_string(),
                span,
            ));
        }
        // `separators()` 会把 `;` 当普通分隔符吃掉，所以分号必须在这里先探测，
        // 否则合法的 `extern fn f(): i32;` 会被误判成缺分号。
        let had_semi = {
            let mut k = 0;
            while matches!(self.tok_at(k), Tok::Newline) {
                k += 1;
            }
            matches!(self.tok_at(k), Tok::Semi)
        };
        self.separators();
        // 外部声明以 `;` 结尾、不读块；普通函数必须有体。
        let body = if is_extern {
            if is_lxpkg {
                self.diags.push(Diag::new(
                    "LX0403",
                    "`#[lxpkg]` 不能与 `extern fn` 同时使用：前者是 Lx ABI 导入，后者是 C FFI 导入"
                        .to_string(),
                    span,
                ));
            }
            if !had_semi {
                self.diags.push(Diag::new(
                    "LX0316",
                    format!("`extern fn {name}` 是声明，结尾要写 `;`，不能带函数体"),
                    self.span(),
                ));
                // 容错：把误写的函数体吃掉，避免整文件解析连锁失败。
                if self.at(&Tok::LBrace) {
                    let _ = self.block();
                }
            }
            None
        } else if is_lxpkg {
            if !had_semi {
                self.diags.push(Diag::new(
                    "LX0403",
                    format!("`#[lxpkg] fn {name}` 是预编译包接口声明，结尾要写 `;`"),
                    self.span(),
                ));
            }
            if self.at(&Tok::LBrace) {
                self.diags.push(Diag::new(
                    "LX0403",
                    format!("`#[lxpkg] fn {name}` 只能写声明，不能带函数体"),
                    self.span(),
                ));
                let _ = self.block();
            }
            None
        } else {
            Some(self.block()?)
        };
        Ok(FnDecl {
            span,
            is_pub,
            is_async,
            is_blocking,
            attrs,
            name,
            generics,
            params,
            ret,
            ret_span,
            is_extern,
            is_variadic,
            body,
        })
    }

    fn params(&mut self, allow_variadic: bool) -> PResult<(Vec<Param>, bool)> {
        self.expect(Tok::LParen, "`(`")?;
        let mut out = Vec::new();
        let mut variadic = false;
        loop {
            if self.eat(&Tok::RParen) {
                break;
            }
            // `...` 被词法器切成 `..` + `.`；只允许出现在 extern fn 参数表最后
            if self.at(&Tok::DotDot) && matches!(self.tok_at(1), Tok::Dot) {
                let vspan = self.span();
                self.bump();
                self.bump();
                variadic = true;
                if !allow_variadic {
                    self.diags.push(Diag::new(
                        "LX0330",
                        "`...` 变参只能用于 `extern fn` 声明".to_string(),
                        vspan,
                    ));
                } else if out.is_empty() {
                    self.diags.push(Diag::new(
                        "LX0330",
                        "C 变参 `...` 前至少要有一个具名固定形参（为了跨编译器可移植性）"
                            .to_string(),
                        vspan,
                    ));
                }
                if self.eat(&Tok::Comma) {
                    // 允许尾逗号
                }
                if !self.eat(&Tok::RParen) {
                    self.diags.push(Diag::new(
                        "LX0330",
                        "`...` 必须是参数表中的最后一项，后面不能再有形参".to_string(),
                        self.span(),
                    ));
                    while !self.at(&Tok::RParen) && !self.at(&Tok::Eof) {
                        self.bump();
                    }
                    let _ = self.eat(&Tok::RParen);
                }
                break;
            }
            out.push(self.param()?);
            if self.eat(&Tok::Comma) {
                continue;
            }
            self.expect(Tok::RParen, "`)`")?;
            break;
        }
        Ok((out, variadic))
    }

    fn param(&mut self) -> PResult<Param> {
        let start = self.span();
        // self / &self / &mut self
        if self.at(&Tok::SelfKw) {
            self.bump();
            return Ok(Param {
                name: None,
                self_kind: Some(SelfKind::Value),
                is_mut: false,
                ty: None,
                ty_span: None,
                span: start.merge(self.prev_span()),
                label: false,
                optional: false,
                default: None,
            });
        }
        if self.at(&Tok::Amp) {
            if matches!(self.tok_at(1), Tok::SelfKw) {
                self.bump();
                self.bump();
                return Ok(Param {
                    name: None,
                    self_kind: Some(SelfKind::Ref),
                    is_mut: false,
                    ty: None,
                    ty_span: None,
                    span: start.merge(self.prev_span()),
                    label: false,
                    optional: false,
                    default: None,
                });
            }
            if matches!(self.tok_at(1), Tok::Mut) && matches!(self.tok_at(2), Tok::SelfKw) {
                self.pos += 3;
                return Ok(Param {
                    name: None,
                    self_kind: Some(SelfKind::RefMut),
                    is_mut: false,
                    ty: None,
                    ty_span: None,
                    span: start.merge(self.prev_span()),
                    label: false,
                    optional: false,
                    default: None,
                });
            }
        }
        let is_mut = self.eat(&Tok::Mut);
        let name_span = self.span();
        let name = self.ident("参数名")?;
        // `name~`：命名参数标签；`name?`：可选命名参数（类型自动是 `T?`，缺省即 None）。
        let tilde = self.eat(&Tok::Tilde);
        let optional = if tilde && self.at(&Tok::Question) {
            self.diags.push(Diag::new(
                "LX0333",
                "不能同时写 `~` 和 `?`：可选命名参数写成 `name?: T`，普通命名参数写成 `name~: T`"
                    .to_string(),
                name_span,
            ));
            self.bump();
            true
        } else {
            self.eat(&Tok::Question)
        };
        let label = tilde || optional;
        let mut ty_span: Option<Span> = None;
        let payload_ty = if self.eat(&Tok::Colon) {
            let ts = self.span();
            let t = self.ty()?;
            ty_span = Some(ts.merge(self.prev_span()));
            Some(t)
        } else {
            if optional {
                self.diags.push(Diag::new(
                    "LX0333",
                    "可选命名参数 `name?: T` 必须写类型；缺省时类型就是 `T?`，实参可省略（值为 None）"
                        .to_string(),
                    name_span,
                ));
            }
            None
        };
        let ty = payload_ty.map(|t| {
            if optional {
                Type::Path {
                    path: vec!["Option".to_string()],
                    args: vec![t],
                }
            } else {
                t
            }
        });
        if self.at(&Tok::Eq) {
            if optional {
                self.diags.push(Diag::new(
                    "LX0333",
                    "可选命名参数 `name?: T` 不能带默认值：省略实参就是 None；要自定义默认值请写 `name~: T? = 默认值` 或 `name~: T = 默认值`"
                        .to_string(),
                    name_span,
                ));
            } else if !label {
                self.diags.push(Diag::new(
                    "LX0343",
                    "只有命名形参（`name~: T`）或可选命名参数（`name?: T`）才能带默认值"
                        .to_string(),
                    name_span,
                ));
            }
            self.bump();
            let default = self.expr()?;
            return Ok(Param {
                name: Some(name),
                self_kind: None,
                is_mut,
                ty,
                ty_span,
                span: name_span,
                label,
                optional,
                default: Some(Box::new(default)),
            });
        }
        Ok(Param {
            name: Some(name),
            self_kind: None,
            is_mut,
            ty,
            ty_span,
            span: name_span,
            label,
            optional,
            default: None,
        })
    }

    fn struct_decl(
        &mut self,
        attrs: Vec<Attr>,
        is_pub: bool,
        pub_all: bool,
        is_copy: bool,
        is_unsafe_share: bool,
    ) -> PResult<Item> {
        let span = self.span();
        self.expect(Tok::Struct, "`struct`")?;
        let name = self.ident("结构体名")?;
        let generics = self.generics()?;
        self.separators();
        let mut methods = Vec::new();
        let mut fields = if self.eat(&Tok::LBrace) {
            let mut fs = Vec::new();
            loop {
                self.separators();
                if self.eat(&Tok::RBrace) {
                    break;
                }
                // 规范 §2.1：方法可以直接写在类型体内（`fn drop() { … }`）。
                // 这里按语法形状收下，出口处由 lower_struct_methods 展开成 impl。
                if matches!(self.tok(), Tok::Fn | Tok::Async | Tok::Blocking) {
                    let attrs = self.attrs()?;
                    methods.push(self.fn_decl(false, attrs)?);
                    continue;
                }
                fs.push(self.field_decl()?);
                if self.eat(&Tok::Comma) {
                    continue;
                }
                self.separators();
                if self.eat(&Tok::RBrace) {
                    break;
                }
                if matches!(self.tok(), Tok::Fn | Tok::Async | Tok::Blocking) {
                    continue;
                }
                continue;
            }
            fs
        } else {
            self.expect(Tok::LParen, "`{` 或 `(`")?;
            let mut fs = Vec::new();
            loop {
                if self.eat(&Tok::RParen) {
                    break;
                }
                let ty = self.ty()?;
                fs.push(FieldDecl {
                    is_pub: false,
                    name: fs.len().to_string(),
                    ty,
                    label: false,
                    default: None,
                });
                if self.eat(&Tok::Comma) {
                    continue;
                }
                self.expect(Tok::RParen, "`)`")?;
                break;
            }
            fs
        };
        // `pub(all)` 在解析期展开成逐字段 `pub`（不新增 AST 字段）。
        if pub_all {
            for f in &mut fields {
                f.is_pub = true;
            }
        }
        Ok(Item::Struct(StructDecl {
            span,
            attrs,
            is_pub,
            is_copy,
            is_unsafe_share,
            name,
            generics,
            fields,
            methods,
        }))
    }

    fn field_decl(&mut self) -> PResult<FieldDecl> {
        let is_pub = self.eat(&Tok::Pub);
        let name = self.ident("字段名")?;
        // `field~`：命名字段标签（同函数形参 `~`），用于 DSL `ui` 按名匹配。
        let label = self.eat(&Tok::Tilde);
        self.expect(Tok::Colon, "`:`")?;
        let ty = self.ty()?;
        // `field~: T = default_expr`：字段默认值，struct 字面量缺该字段时注入。
        let default = if self.eat(&Tok::Eq) {
            if !label {
                self.diags.push(Diag::new(
                    "LX0343",
                    "只有命名字段（`field~: T`）才能带默认值；请写成 `field~: T = 默认值`",
                    self.span(),
                ));
            }
            Some(Box::new(self.expr()?))
        } else {
            None
        };
        Ok(FieldDecl {
            is_pub,
            name,
            ty,
            label,
            default,
        })
    }

    fn enum_decl(
        &mut self,
        attrs: Vec<Attr>,
        is_pub: bool,
        pub_all: bool,
        is_copy: bool,
        is_unsafe_share: bool,
    ) -> PResult<Item> {
        let span = self.span();
        self.expect(Tok::Enum, "`enum`")?;
        let name = self.ident("枚举名")?;
        let generics = self.generics()?;
        self.separators();
        self.expect(Tok::LBrace, "`{`")?;
        let mut variants = Vec::new();
        loop {
            self.separators();
            if self.eat(&Tok::RBrace) {
                break;
            }
            let vname = self.ident("变体名")?;
            let fields = if self.eat(&Tok::LParen) {
                let mut ts = Vec::new();
                loop {
                    if self.eat(&Tok::RParen) {
                        break;
                    }
                    ts.push(self.ty()?);
                    if self.eat(&Tok::Comma) {
                        continue;
                    }
                    self.expect(Tok::RParen, "`)`")?;
                    break;
                }
                VariantFields::Tuple(ts)
            } else if self.eat(&Tok::LBrace) {
                let mut fs = Vec::new();
                loop {
                    self.separators();
                    if self.eat(&Tok::RBrace) {
                        break;
                    }
                    fs.push(self.field_decl()?);
                    if self.eat(&Tok::Comma) {
                        continue;
                    }
                    self.separators();
                    self.expect(Tok::RBrace, "`}`")?;
                    break;
                }
                VariantFields::Struct(fs)
            } else {
                VariantFields::Unit
            };
            variants.push(VariantDecl {
                name: vname,
                fields,
            });
            if self.eat(&Tok::Comma) {
                continue;
            }
            self.separators();
            self.expect(Tok::RBrace, "`}`")?;
            break;
        }
        // `pub(all)` 展开成变体结构体字段的 `pub`（元组载荷没有字段可见性）。
        if pub_all {
            for v in &mut variants {
                if let VariantFields::Struct(fs) = &mut v.fields {
                    for f in fs {
                        f.is_pub = true;
                    }
                }
            }
        }
        Ok(Item::Enum(EnumDecl {
            span,
            attrs,
            is_pub,
            is_copy,
            is_unsafe_share,
            name,
            generics,
            variants,
        }))
    }

    fn trait_decl(&mut self, is_pub: bool) -> PResult<Item> {
        let start = self.span();
        self.expect(Tok::Trait, "`trait`")?;
        let name = self.ident("trait 名")?;
        let generics = self.generics()?;
        self.separators();
        let mut supers = Vec::new();
        if self.eat(&Tok::Colon) {
            loop {
                supers.push(self.trait_ref()?);
                self.separators();
                if !self.eat(&Tok::Plus) {
                    break;
                }
                self.separators();
            }
        }
        self.separators();
        self.expect(Tok::LBrace, "`{`")?;
        let mut methods = Vec::new();
        let mut assocs = Vec::new();
        loop {
            self.separators();
            if self.eat(&Tok::RBrace) {
                break;
            }
            // `type Item;` / `type Item = u32;`：`type` 是上下文关键字。
            if matches!(self.tok(), Tok::Ident(n) if n == "type")
                && matches!(self.tok_at(1), Tok::Ident(_))
            {
                self.bump();
                let name = self.ident("关联类型名")?;
                let mut bounds = Vec::new();
                if self.eat(&Tok::Colon) {
                    bounds.push(self.trait_ref()?);
                    while self.eat(&Tok::Plus) {
                        bounds.push(self.trait_ref()?);
                    }
                }
                let default = if self.eat(&Tok::Eq) {
                    Some(self.ty()?)
                } else {
                    None
                };
                self.eat(&Tok::Semi);
                assocs.push(AssocDecl {
                    name,
                    default,
                    bounds,
                });
                continue;
            }
            let mspan = self.span();
            let m_is_async = self.eat(&Tok::Async);
            let m_is_blocking = self.eat(&Tok::Blocking);
            self.expect(Tok::Fn, "`fn`")?;
            let mname = self.ident("方法名")?;
            let mgenerics = self.generics()?;
            let (params, _) = self.params(false)?;
            let ret = if self.eat(&Tok::Colon) {
                Some(self.ty()?)
            } else {
                None
            };
            let ret = self.raise_suffix(ret)?;
            self.separators();
            // `fn m(&self): T { … }` 带默认体；`fn m(&self): T;` 是纯签名（分号可省，换行收尾亦可）。
            let body = if self.at(&Tok::LBrace) {
                Some(self.block()?)
            } else {
                self.eat(&Tok::Semi);
                None
            };
            methods.push(FnSig {
                span: mspan.merge(self.prev_span()),
                name: mname,
                generics: mgenerics,
                is_async: m_is_async,
                is_blocking: m_is_blocking,
                params,
                ret,
                body,
            });
        }
        Ok(Item::Trait(TraitDecl {
            span: start.merge(self.prev_span()),
            is_pub,
            name,
            generics,
            supers,
            methods,
            assocs,
        }))
    }

    fn impl_block(&mut self) -> PResult<Item> {
        let start = self.span();
        self.expect(Tok::Impl, "`impl`")?;
        // 三种写法：`impl Type { .. }`、`impl Trait for Type { .. }`、
        // 以及带界限的 `impl<T: Ord> Type { .. }`
        let generics = self.generics()?;
        let first = self.ty()?;
        let (target, trait_path) = if self.eat(&Tok::For) {
            let trait_path = match first {
                Type::Path { path, args } => Some(TraitRef { path, args }),
                _ => {
                    self.diags.push(Diag::new(
                        "LX1011",
                        "`impl Trait for Type` 里 `for` 前面必须是 trait 名（可带泛型实参）",
                        self.prev_span(),
                    ));
                    None
                }
            };
            (self.ty()?, trait_path)
        } else {
            (first, None)
        };
        self.separators();
        self.expect(Tok::LBrace, "`{`")?;
        let mut methods = Vec::new();
        let mut assocs = Vec::new();
        loop {
            self.separators();
            if self.eat(&Tok::RBrace) {
                break;
            }
            // `type Item = u32;`：关联类型绑定。
            if matches!(self.tok(), Tok::Ident(n) if n == "type")
                && matches!(self.tok_at(1), Tok::Ident(_))
            {
                self.bump();
                let name = self.ident("关联类型名")?;
                self.expect(Tok::Eq, "`=`")?;
                let ty = self.ty()?;
                self.eat(&Tok::Semi);
                assocs.push(AssocBinding { name, ty });
                continue;
            }
            let attrs = self.attrs()?;
            methods.push(self.fn_decl(false, attrs)?);
        }
        Ok(Item::Impl(ImplBlock {
            span: start.merge(self.prev_span()),
            generics,
            target,
            trait_path,
            methods,
            derived: false,
            assocs,
        }))
    }

    fn mod_decl(&mut self) -> PResult<Item> {
        let start = self.span();
        self.expect(Tok::Mod, "`mod`")?;
        let name = self.ident("模块名")?;
        // `;` 也是分隔符，必须在 separators() 之前判断，否则会被吞掉
        if self.at(&Tok::Semi) {
            // C13.1：跨文件模块改成按路径自动加载，`mod NAME;` 不再需要
            return self.error(
                "LX0274",
                format!(
                    "不再支持 `mod {name};`：跨文件模块按路径自动加载，直接用 `use @{name}::…` 或 `@{name}::…` 引用即可（`mod {name} {{ … }}` 这种文件内分组仍然可用）"
                ),
            );
        }
        let items = {
            self.expect(Tok::LBrace, "`{`")?;
            let mut items = Vec::new();
            loop {
                self.separators();
                if self.eat(&Tok::RBrace) {
                    break;
                }
                let before = self.pos;
                match self.item() {
                    Ok(i) => items.push(i),
                    Err(_) => {
                        self.recover_item();
                        if self.pos == before {
                            self.pos += 1;
                        }
                    }
                }
            }
            Some(items)
        };
        Ok(Item::Mod(ModDecl {
            span: start.merge(self.prev_span()),
            name,
            items,
        }))
    }

    fn use_decl(&mut self, is_pub: bool) -> PResult<Item> {
        let start = self.span();
        self.expect(Tok::Use, "`use`")?;
        let path = self.path()?;
        if path.first().map(String::as_str) == Some("Option") && path.len() >= 2 {
            self.diags.push(Diag::new(
                "LX0233",
                "`use Option::...` 已移除：`Some`/`None` 是预置构造器，无需 `use`（配合 `T?` 类型）"
                    .to_string(),
                start.merge(self.prev_span()),
            ));
        }
        let alias = if self.eat(&Tok::As) {
            Some(self.ident("别名")?)
        } else {
            None
        };
        self.eat(&Tok::Semi);
        let span = start.merge(self.prev_span());
        Ok(Item::Use(UseDecl {
            is_pub,
            path,
            alias,
            span,
        }))
    }

    fn const_decl(&mut self, is_pub: bool) -> PResult<Item> {
        let start = self.span();
        self.expect(Tok::Const, "`const`")?;
        let name = self.ident("常量名")?;
        self.expect(Tok::Colon, "`:`")?;
        let ty = self.ty()?;
        self.expect(Tok::Eq, "`=`")?;
        let value = self.expr()?;
        self.eat(&Tok::Semi);
        Ok(Item::Const(ConstDecl {
            span: start.merge(self.prev_span()),
            is_pub,
            name,
            ty,
            value,
        }))
    }

    fn global_let(&mut self, is_pub: bool) -> PResult<GlobalLet> {
        let start = self.span();
        self.expect(Tok::Let, "`let`")?;
        let is_mut = self.eat(&Tok::Mut);
        let name = self.ident("变量名")?;
        let ty = if self.eat(&Tok::Colon) {
            Some(self.ty()?)
        } else {
            None
        };
        self.expect(Tok::Eq, "`=`")?;
        let value = self.expr()?;
        self.eat(&Tok::Semi);
        Ok(GlobalLet {
            span: start.merge(self.prev_span()),
            is_pub,
            is_mut,
            name,
            ty,
            value,
        })
    }

    // ---- 语句 ------------------------------------------------------------

    fn block(&mut self) -> PResult<Block> {
        self.expect(Tok::LBrace, "`{`")?;
        let mut stmts = Vec::new();
        // 上一条语句自己有没有吃掉结尾的 `;`（`let`/表达式语句会吃，`if`/`while`
        // 等不带分号的语句不吃）。用来判「这里的分号是不是空语句」。
        let mut prev_consumed_semi = false;
        let mut had_prev = false;
        loop {
            let (semis, semi_span) = self.skip_separators_counting_semi();
            if Self::empty_semicolon(prev_consumed_semi, had_prev, semis) {
                self.diags.push(Diag::new(
                    "LX0336",
                    "多余的分号：空语句不允许；一处分号只用来结束一条语句",
                    semi_span,
                ));
            }
            if self.eat(&Tok::RBrace) {
                break;
            }
            if matches!(self.tok(), Tok::Eof) {
                return self.error("LX1004", "块没有闭合，缺少 `}`");
            }
            let before = self.pos;
            match self.stmt() {
                Ok(s) => {
                    stmts.push(s);
                    had_prev = true;
                    prev_consumed_semi =
                        self.pos > 0 && matches!(self.toks[self.pos - 1].tok, Tok::Semi);
                    // 语句之间必须有换行或 `;` 分隔。检查「当前/上一个记号」而不是只看当前
                    // 记号：`let`/表达式语句会自己吃掉结尾的 `;`，`if` 探 else 时也可能
                    // 已经吃掉 then 块后的换行；只看当前记号会把合法写法误报。
                    let prev_sep = self.pos > 0
                        && matches!(self.toks[self.pos - 1].tok, Tok::Newline | Tok::Semi);
                    if !matches!(
                        self.tok(),
                        Tok::Newline | Tok::Semi | Tok::RBrace | Tok::Eof
                    ) && !prev_sep
                    {
                        let got = self.tok().describe();
                        self.diags.push(Diag::new(
                            "LX0336",
                            format!(
                                "语句没有正确结束：{got} 是多余的记号；`let`/表达式之后要用换行或 `;` 分隔下一条语句"
                            ),
                            self.span(),
                        ));
                        self.recover_stmt();
                    }
                }
                Err(_) => {
                    self.recover_stmt();
                    if self.pos == before {
                        self.pos += 1;
                    }
                }
            }
        }
        Ok(Block { stmts })
    }

    fn while_stmt(&mut self, label: Option<String>) -> PResult<StmtKind> {
        self.expect(Tok::While, "`while`")?;
        let cond = self.cond_expr()?;
        self.separators();
        let body = self.block()?;
        Ok(StmtKind::While { label, cond, body })
    }

    fn loop_stmt(&mut self, label: Option<String>) -> PResult<StmtKind> {
        self.expect(Tok::Loop, "`loop`")?;
        self.separators();
        let body = self.block()?;
        Ok(StmtKind::Loop { label, body })
    }

    fn for_stmt(&mut self, label: Option<String>) -> PResult<StmtKind> {
        self.expect(Tok::For, "`for`")?;
        let first = self.pat()?;
        // `for i, v in xs`：第一个模式是下标，第二个是元素。
        // 单绑定 `for v in xs` 保持原样；`for (k, v) in xs` 的元组模式
        // 由 `pat()` 一次吃完，不走这条分支。
        let (pat, index_pat) = if self.eat(&Tok::Comma) {
            let second = self.pat()?;
            (second, Some(first))
        } else {
            (first, None)
        };
        self.expect(Tok::In, "`in`")?;
        let iter = self.cond_expr()?;
        self.separators();
        let body = self.block()?;
        Ok(StmtKind::For {
            label,
            pat,
            index_pat,
            iter,
            body,
        })
    }

    fn recover_stmt(&mut self) {
        if matches!(self.tok(), Tok::Eof | Tok::RBrace) {
            return;
        }
        self.pos += 1;
        while !matches!(
            self.tok(),
            Tok::Newline | Tok::Semi | Tok::RBrace | Tok::Eof
        ) {
            self.pos += 1;
        }
    }

    fn stmt(&mut self) -> PResult<Stmt> {
        let span = self.span();
        let kind = self.stmt_kind()?;
        Ok(Stmt { kind, span })
    }

    fn stmt_kind(&mut self) -> PResult<StmtKind> {
        match self.tok().clone() {
            Tok::Let => self.let_stmt(),
            Tok::Defer => {
                self.bump();
                let e = self.expr()?;
                Ok(StmtKind::Defer(e))
            }
            Tok::ErrDefer => {
                self.bump();
                let e = self.expr()?;
                Ok(StmtKind::ErrDefer(e))
            }
            Tok::Return => {
                self.bump();
                let e = if matches!(
                    self.tok(),
                    Tok::Newline | Tok::Semi | Tok::RBrace | Tok::Eof
                ) {
                    None
                } else {
                    Some(self.expr()?)
                };
                // 无返回值函数直接写 `return`；`return ()` / `return (())` 的 unit 字面量
                // 在语法层直接拒绝（不留给语义/代码生成），并降为裸 return 避免级联诊断。
                if let Some(expr) = &e {
                    let mut inner = expr;
                    while let ExprKind::Group(next) = &inner.kind {
                        inner = next.as_ref();
                    }
                    if matches!(&inner.kind, ExprKind::Tuple(items) if items.is_empty()) {
                        self.diags.push(Diag::new(
                            "LX1012",
                            "无返回值的函数直接写 `return`，不要写 `return ()`",
                            expr.span,
                        ));
                        return Ok(StmtKind::Return(None));
                    }
                }
                Ok(StmtKind::Return(e))
            }
            Tok::Break => {
                self.bump();
                let label = if let Tok::Label(name) = self.tok().clone() {
                    self.bump();
                    Some(name)
                } else {
                    None
                };
                let e = if matches!(
                    self.tok(),
                    Tok::Newline | Tok::Semi | Tok::RBrace | Tok::Eof
                ) {
                    None
                } else {
                    Some(self.expr()?)
                };
                Ok(StmtKind::Break { label, value: e })
            }
            Tok::Continue => {
                self.bump();
                let label = if let Tok::Label(name) = self.tok().clone() {
                    self.bump();
                    Some(name)
                } else {
                    None
                };
                Ok(StmtKind::Continue { label })
            }
            Tok::While => self.while_stmt(None),
            Tok::Loop => self.loop_stmt(None),
            Tok::For => self.for_stmt(None),
            Tok::Label(name) => {
                let label_span = self.span();
                self.bump();
                self.expect(Tok::Colon, "`:`")?;
                match self.tok() {
                    Tok::While => self.while_stmt(Some(name)),
                    Tok::Loop => self.loop_stmt(Some(name)),
                    Tok::For => self.for_stmt(Some(name)),
                    other => {
                        let d = other.describe();
                        self.diags.push(Diag::new(
                            "LX1009",
                            format!(
                                "循环标签 `'{name}` 只能修饰 `loop`、`while` 或 `for`，实际是{d}"
                            ),
                            label_span,
                        ));
                        Err(PErr { span: label_span })
                    }
                }
            }
            _ => self.expr_or_assign(),
        }
    }

    fn let_stmt(&mut self) -> PResult<StmtKind> {
        self.expect(Tok::Let, "`let`")?;
        let is_mut = self.eat(&Tok::Mut);
        let pat = self.pat()?;
        let ty = if self.eat(&Tok::Colon) {
            Some(self.ty()?)
        } else {
            None
        };
        self.expect(Tok::Eq, "`=`")?;
        let init = self.expr()?;
        self.eat(&Tok::Semi);
        Ok(StmtKind::Let {
            pat,
            ty,
            init,
            is_mut,
        })
    }

    fn expr_or_assign(&mut self) -> PResult<StmtKind> {
        let place = self.expr()?;
        let op = match self.tok() {
            Tok::Eq => Some(AssignOp::Assign),
            Tok::PlusEq => Some(AssignOp::Add),
            Tok::MinusEq => Some(AssignOp::Sub),
            Tok::StarEq => Some(AssignOp::Mul),
            Tok::SlashEq => Some(AssignOp::Div),
            _ => None,
        };
        match op {
            Some(op) => {
                let span = self.span();
                if !is_place(&place) {
                    self.diags.push(Diag::new(
                        "LX1005",
                        "赋值号左边必须是变量、字段、下标或解引用",
                        span,
                    ));
                }
                self.bump();
                let value = self.expr()?;
                Ok(StmtKind::Assign { place, op, value })
            }
            None => {
                let semi = self.eat(&Tok::Semi);
                Ok(StmtKind::Expr { expr: place, semi })
            }
        }
    }

    // ---- 类型 ------------------------------------------------------------

    /// 类型：`T?` 是 `Option<T>` 的后缀糖，在解析阶段直接归一到 `Type::Path`
    /// （不新增类型变体）；`?` 只贴紧左侧的一个 `ty_core`，`&str?` 是 `&Option<str>`，
    /// `fn(): i32?` 的 `?` 落在返回类型上，要看整个函数请写 `(fn(): i32)?`。
    fn ty(&mut self) -> PResult<Type> {
        let base = self.ty_core()?;
        if self.eat(&Tok::Question) {
            if self.at(&Tok::Question) {
                return self.error("LX1006", "类型位置不能连续叠加 `?`；要写两层请用 `(T?)?`");
            }
            return Ok(Type::Path {
                path: vec!["Option".to_string()],
                args: vec![base],
            });
        }
        Ok(base)
    }

    /// 解析返回类型末尾的 `raise E` / `raise?`（错误路径设计稿 v2 §3.1）。
    /// `base` 是 `:` 后已经解析的成功类型；无返回类型声明（`fn f() raise E`）时为 None，
    /// 此时成功类型按单位 `()` 处理。`raise?` 是错误多态标注（§5）。
    fn raise_suffix(&mut self, base: Option<Type>) -> PResult<Option<Type>> {
        if !self.at(&Tok::Raise) {
            return Ok(base);
        }
        let rspan = self.span();
        self.bump();
        let ann = if self.eat(&Tok::Question) {
            RaiseAnn::Poly
        } else if matches!(
            self.tok(),
            Tok::Semi
                | Tok::LBrace
                | Tok::RParen
                | Tok::Comma
                | Tok::Eof
                | Tok::Newline
                | Tok::FatArrow
        ) {
            self.diags.push(Diag::new(
                "LX0350",
                "`raise` 后面要跟错误类型 `E` 或 `?`：写 `raise E`（具体错误类型）或 `raise?`（错误多态）",
                rspan,
            ));
            return Ok(base);
        } else {
            RaiseAnn::Concrete(Box::new(self.ty()?))
        };
        let base = base.unwrap_or(Type::Tuple(Vec::new()));
        if self.at(&Tok::Raise) {
            let dup = self.span();
            self.bump();
            if self.eat(&Tok::Question) {
            } else if !matches!(
                self.tok(),
                Tok::Semi
                    | Tok::LBrace
                    | Tok::RParen
                    | Tok::Comma
                    | Tok::Eof
                    | Tok::Newline
                    | Tok::FatArrow
            ) {
                let _ = self.ty();
            }
            self.diags.push(Diag::new(
                "LX0353",
                "`raise E` 与 `raise?` 不能同时出现，也不能重复写 `raise`；要具体错误类型写 `raise E`，要透传回调错误写 `raise?`",
                dup,
            ));
        }
        Ok(Some(Type::Raise {
            base: Box::new(base),
            err: ann,
        }))
    }

    fn ty_core(&mut self) -> PResult<Type> {
        match self.tok().clone() {
            Tok::Amp => {
                self.bump();
                let mutable = self.eat(&Tok::Mut);
                let inner = self.ty()?;
                Ok(Type::Ref {
                    mutable,
                    inner: Box::new(inner),
                })
            }
            Tok::LBracket => {
                self.bump();
                let elem = self.ty()?;
                if self.eat(&Tok::Semi) {
                    let len = self.expr()?;
                    self.expect(Tok::RBracket, "`]`")?;
                    Ok(Type::Array {
                        elem: Box::new(elem),
                        len: Box::new(len),
                    })
                } else {
                    self.expect(Tok::RBracket, "`]`")?;
                    Ok(Type::Slice(Box::new(elem)))
                }
            }
            Tok::LParen => {
                self.bump();
                if self.eat(&Tok::RParen) {
                    return Ok(Type::Tuple(Vec::new()));
                }
                let first = self.ty()?;
                if self.eat(&Tok::Comma) {
                    let mut items = vec![first];
                    loop {
                        if self.eat(&Tok::RParen) {
                            break;
                        }
                        items.push(self.ty()?);
                        if self.eat(&Tok::Comma) {
                            continue;
                        }
                        self.expect(Tok::RParen, "`)`")?;
                        break;
                    }
                    Ok(Type::Tuple(items))
                } else {
                    self.expect(Tok::RParen, "`)`")?;
                    Ok(first)
                }
            }
            Tok::Fn => {
                self.bump();
                let is_mut = self.eat(&Tok::Mut);
                self.expect(Tok::LParen, "`(`")?;
                let mut params = Vec::new();
                loop {
                    if self.eat(&Tok::RParen) {
                        break;
                    }
                    params.push(self.ty()?);
                    if self.eat(&Tok::Comma) {
                        continue;
                    }
                    self.expect(Tok::RParen, "`)`")?;
                    break;
                }
                let base_ret = if self.eat(&Tok::Colon) {
                    Some(self.ty()?)
                } else {
                    None
                };
                let ret = self.raise_suffix(base_ret)?.map(Box::new);
                Ok(Type::Fn {
                    is_mut,
                    params,
                    ret,
                })
            }
            Tok::Bang => {
                self.bump();
                Ok(Type::Never)
            }
            Tok::Dyn => {
                self.bump();
                let mut parts = Vec::new();
                loop {
                    let path = self.path()?;
                    let mut args = Vec::new();
                    let mut bindings = Vec::new();
                    if self.eat(&Tok::Lt) {
                        loop {
                            if self.eat(&Tok::Gt) {
                                break;
                            }
                            // `Assoc = Ty` 是关联类型绑定；其余是 trait 泛型实参
                            if matches!(self.tok(), Tok::Ident(_)) && *self.tok_at(1) == Tok::Eq {
                                let name = self.ident("关联类型名")?;
                                self.expect(Tok::Eq, "`=`")?;
                                let ty = self.ty()?;
                                bindings.push((name, ty));
                            } else {
                                args.push(self.ty()?);
                            }
                            if self.eat(&Tok::Comma) {
                                continue;
                            }
                            self.expect(Tok::Gt, "`>`")?;
                            break;
                        }
                    }
                    parts.push(DynTrait {
                        path,
                        args,
                        bindings,
                    });
                    if !self.eat(&Tok::Plus) {
                        break;
                    }
                }
                Ok(Type::Dyn(parts))
            }
            // 类型位置也允许 `@`/`self::`/`super::` 路径：`let r: @shape::Rect`
            Tok::Ident(_) | Tok::At => {
                let sp = self.span();
                let path = self.path()?;
                let args = self.generic_args()?;
                let span = sp.merge(self.prev_span());
                if path.len() == 1 && path[0] == "Option" {
                    self.diags.push(Diag::new(
                        "LX0225",
                        "`Option<T>` 写法已移除，请改写为 `T?`：如 `Option<i32>` → `i32?`、`Option<Option<T>>` → `(T?)?`；内层是引用/函数/元组等复杂类型时加括号（`(&T)?`、`(fn(): T)?`）。`Option` 枚举仍保留，仅供 `T?` 与 `Some`/`None` 内部使用",
                        span,
                    ));
                }
                Ok(Type::Path { path, args })
            }
            other => {
                let d = other.describe();
                self.error("LX1006", format!("这里需要一个类型，实际是{d}"))
            }
        }
    }

    fn generic_args(&mut self) -> PResult<Vec<Type>> {
        let mut args = Vec::new();
        // cast 上下文（`x as u32 < 128`）：`<` 后跟字面量说明这是比较运算符，
        // 不是泛型实参——报专门诊断并把 `<` 留给二元层当比较解析（语义正确、
        // 只出一条诊断）。
        if self.cast_hint
            && self.at(&Tok::Lt)
            && matches!(
                self.tok_at(1),
                Tok::Int { .. }
                    | Tok::Float { .. }
                    | Tok::True
                    | Tok::False
                    | Tok::Str(_)
                    | Tok::Char(_)
                    | Tok::Minus
            )
        {
            self.diags.push(Diag::new(
                "LX0383",
                "比较运算符紧跟 `as` 转换：请给转换加括号（`(x as u32) < 128`）",
                self.span(),
            ));
            return Ok(args);
        }
        if !self.eat(&Tok::Lt) {
            return Ok(args);
        }
        loop {
            if self.eat(&Tok::Gt) {
                break;
            }
            args.push(self.ty()?);
            if self.eat(&Tok::Comma) {
                continue;
            }
            self.expect(Tok::Gt, "`>`")?;
            break;
        }
        Ok(args)
    }

    fn path(&mut self) -> PResult<Path> {
        let mut segs: Path = Vec::new();
        // 路径首段：`@` = 本包根（`@geo::poly`），`self::` / `super::` = 模块相对
        if self.eat(&Tok::At) {
            segs.push("@".to_string());
        } else if self.at(&Tok::SelfKw) && *self.tok_at(1) == Tok::ColonColon {
            self.bump();
            self.bump();
            segs.push("self".to_string());
        }
        segs.push(self.ident("路径段")?);
        while self.eat(&Tok::ColonColon) {
            segs.push(self.ident("路径段")?);
        }
        Ok(segs)
    }

    /// 旧 `Option::Some` / `Option::None` 写法一律报错并给出新写法建议（硬切，不做兼容别名）。
    fn reject_legacy_option_path(&mut self, path: &Path, span: Span) {
        if path.first().map(String::as_str) == Some("Option") && path.len() >= 2 {
            let msg = match path.last().map(String::as_str) {
                Some("Some") => {
                    "`Option::Some(...)` 已移除，请直接写 `Some(...)`（配合 `T?` 类型）"
                }
                Some("None") => "`Option::None` 已移除，请直接写 `None`（配合 `T?` 类型）",
                _ => "`Option::...` 已移除，请直接写 `Some(...)` 或 `None`（配合 `T?` 类型）",
            };
            self.diags.push(Diag::new("LX0233", msg.to_string(), span));
        }
    }

    // ---- 表达式 ----------------------------------------------------------

    fn cond_expr(&mut self) -> PResult<Expr> {
        let saved = self.allow_struct;
        self.allow_struct = false;
        let r = self.expr();
        self.allow_struct = saved;
        r
    }

    fn expr(&mut self) -> PResult<Expr> {
        // `raise expr`：最低优先级前缀表达式（错误路径设计稿 v2 §3.3），操作数是
        // 其后的整个表达式（`raise a or b` 解析成 `raise (a or b)`）；需要嵌进更大
        // 表达式时加括号：`1 + (raise e)`。
        if self.at(&Tok::Raise) {
            let start = self.span();
            self.bump();
            if self.at(&Tok::Question) {
                return self.error(
                    "LX0350",
                    "表达式位置写 `raise <表达式>`；`raise?` 只用于函数签名/函数类型的错误多态标注",
                );
            }
            if matches!(
                self.tok(),
                Tok::Semi
                    | Tok::RBrace
                    | Tok::RParen
                    | Tok::RBracket
                    | Tok::Comma
                    | Tok::Newline
                    | Tok::Eof
            ) {
                return self.error(
                    "LX0350",
                    "`raise` 后面缺少要抛出的错误表达式：写 `raise <表达式>`",
                );
            }
            let inner = self.expr()?;
            return Ok(self.node(ExprKind::Raise(Box::new(inner)), start));
        }
        // `or` / `catch` 是最低优先级的后缀关键字：绑住它前面整个表达式
        // （设计稿 §4.1 规则 7、§6.1），所以放在所有二元运算之上、
        // `range_expr` 之下收口。两者可选链式混写，但都要求右侧带块。
        let mut e = self.range_expr()?;
        loop {
            if self.at(&Tok::Or) {
                self.bump();
                // 右侧可以是块 `or { … }`，也可以是单个表达式 `or 默认值`。
                // 按设计稿右结合且惰性：表达式右侧直接调 `expr()` 会把后面的
                // `or`/`catch` 收进右侧，形成右结合链；块保持既有语义。
                let bare_or = !self.at(&Tok::LBrace);
                let block = if !bare_or {
                    self.block()?
                } else {
                    let span = self.span();
                    let rhs = self.expr()?;
                    Block {
                        stmts: vec![Stmt {
                            kind: StmtKind::Expr {
                                expr: rhs,
                                semi: false,
                            },
                            span,
                        }],
                    }
                };
                let span = e.span;
                e = self.node(
                    ExprKind::OrElse {
                        operand: Box::new(e),
                        block,
                        bare: bare_or,
                    },
                    span,
                );
                continue;
            }
            if self.at(&Tok::Catch) {
                self.bump();
                // 绑定可省：`catch { … }`；`catch (e)` 绑载荷；`catch (_)` 等价省略，
                // `lx fmt` 归一成不带绑定（设计稿 §4.1 规则 3）。
                let mut bind = None;
                if self.at(&Tok::LParen) {
                    self.bump();
                    let name = if self.at(&Tok::Underscore) {
                        // `catch (_)` 与省略等价：不产生绑定
                        self.bump();
                        None
                    } else if let Tok::Ident(n) = self.tok().clone() {
                        self.bump();
                        Some(n)
                    } else {
                        let got = self.tok().describe();
                        return self
                            .error("LX0305", format!("`catch (` 里要一个绑定名，实际是{got}"));
                    };
                    self.expect(Tok::RParen, "`)`")?;
                    bind = name;
                }
                if !self.at(&Tok::LBrace) {
                    let got = self.tok().describe();
                    return self.error(
                        "LX0305",
                        format!("`catch` 后面必须是块，实际是{got}（写成 `catch {{ … }}`）"),
                    );
                }
                let block = self.block()?;
                let span = e.span;
                e = self.node(
                    ExprKind::Catch {
                        operand: Box::new(e),
                        bind,
                        block,
                    },
                    span,
                );
                continue;
            }
            break;
        }
        Ok(e)
    }

    fn range_expr(&mut self) -> PResult<Expr> {
        let start = self.span();
        // 前缀 `..hi`：只有上界的区间，等价于 `0..hi` 用在 `for` 里
        if matches!(self.tok(), Tok::DotDot | Tok::DotDotEq) {
            let inclusive = matches!(self.tok(), Tok::DotDotEq);
            self.bump();
            let hi = Box::new(self.or_expr()?);
            return Ok(self.node(
                ExprKind::Range {
                    lo: None,
                    hi: Some(hi),
                    inclusive,
                },
                start,
            ));
        }
        let lhs = self.or_expr()?;
        let inclusive = match self.tok() {
            Tok::DotDot => false,
            Tok::DotDotEq => true,
            _ => return Ok(lhs),
        };
        self.bump();
        let hi = if matches!(
            self.tok(),
            Tok::RBracket
                | Tok::RParen
                | Tok::Comma
                | Tok::FatArrow
                | Tok::Newline
                | Tok::Semi
                | Tok::LBrace
                | Tok::Eof
        ) {
            None
        } else {
            Some(Box::new(self.or_expr()?))
        };
        Ok(self.node(
            ExprKind::Range {
                lo: Some(Box::new(lhs)),
                hi,
                inclusive,
            },
            start,
        ))
    }

    fn or_expr(&mut self) -> PResult<Expr> {
        let mut lhs = self.and_expr()?;
        while self.at(&Tok::PipePipe) {
            self.bump();
            let rhs = self.and_expr()?;
            lhs = self.bin(BinOp::Or, lhs, rhs);
        }
        Ok(lhs)
    }

    fn and_expr(&mut self) -> PResult<Expr> {
        let mut lhs = self.cmp_expr()?;
        while self.at(&Tok::AmpAmp) {
            self.bump();
            let rhs = self.cmp_expr()?;
            lhs = self.bin(BinOp::And, lhs, rhs);
        }
        Ok(lhs)
    }

    fn cmp_expr(&mut self) -> PResult<Expr> {
        let lhs = self.is_expr()?;
        let op = match self.tok() {
            Tok::EqEq => BinOp::Eq,
            Tok::Ne => BinOp::Ne,
            Tok::Le => BinOp::Le,
            Tok::Ge => BinOp::Ge,
            Tok::Lt => BinOp::Lt,
            Tok::Gt => BinOp::Gt,
            _ => return Ok(lhs),
        };
        self.bump();
        let rhs = self.is_expr()?;
        Ok(self.bin(op, lhs, rhs))
    }

    /// `expr is pat`：布尔模式测试。独立表达式不允许绑定变量（绑定只在
    /// `if expr is pat { ... }` 的 then 分支可见）；这里直接脱糖成 `match`
    /// 复用 pattern 语义、类型检查和代码生成，`_` 分支标记为语法合成。
    fn is_expr(&mut self) -> PResult<Expr> {
        let mut e = self.bitor_expr()?;
        loop {
            if !self.at(&Tok::Is) || self.stop_is_at == Some(self.pos) {
                break;
            }
            let span = e.span;
            self.bump();
            let pat = self.pat()?;
            if pat.binds() {
                self.diags.push(Diag::new(
                    "LX1010",
                    "`is` 表达式里的模式不能绑定变量；需要绑定请用 `if value is 模式 { ... }` 条件形式",
                    span,
                ));
            }
            let yes = self.node(ExprKind::Bool(true), span);
            let no = self.node(ExprKind::Bool(false), span);
            e = self.node(
                ExprKind::Match {
                    scrutinee: Box::new(e),
                    arms: vec![
                        MatchArm {
                            pat,
                            guard: None,
                            body: yes,
                            span,
                        },
                        MatchArm {
                            pat: Pat::Wild,
                            guard: None,
                            body: no,
                            span: Span::default(),
                        },
                    ],
                },
                span,
            );
        }
        Ok(e)
    }

    fn bitor_expr(&mut self) -> PResult<Expr> {
        let mut lhs = self.bitxor_expr()?;
        while self.at(&Tok::Pipe) {
            self.bump();
            let rhs = self.bitxor_expr()?;
            lhs = self.bin(BinOp::BitOr, lhs, rhs);
        }
        Ok(lhs)
    }

    fn bitxor_expr(&mut self) -> PResult<Expr> {
        let mut lhs = self.bitand_expr()?;
        while self.at(&Tok::Caret) {
            self.bump();
            let rhs = self.bitand_expr()?;
            lhs = self.bin(BinOp::BitXor, lhs, rhs);
        }
        Ok(lhs)
    }

    fn bitand_expr(&mut self) -> PResult<Expr> {
        let mut lhs = self.shift_expr()?;
        while self.at(&Tok::Amp) {
            self.bump();
            let rhs = self.shift_expr()?;
            lhs = self.bin(BinOp::BitAnd, lhs, rhs);
        }
        Ok(lhs)
    }

    fn adjacent(&self, n: usize) -> bool {
        if self.pos + n + 1 >= self.toks.len() {
            return false;
        }
        self.toks[self.pos + n].span.end == self.toks[self.pos + n + 1].span.start
    }

    fn shift_expr(&mut self) -> PResult<Expr> {
        let mut lhs = self.add_expr()?;
        loop {
            let op = if self.at(&Tok::Lt) && matches!(self.tok_at(1), Tok::Lt) && self.adjacent(0) {
                Some(BinOp::Shl)
            } else if self.at(&Tok::Gt) && matches!(self.tok_at(1), Tok::Gt) && self.adjacent(0) {
                Some(BinOp::Shr)
            } else {
                None
            };
            let Some(op) = op else { break };
            self.pos += 2;
            let rhs = self.add_expr()?;
            lhs = self.bin(op, lhs, rhs);
        }
        Ok(lhs)
    }

    fn add_expr(&mut self) -> PResult<Expr> {
        let mut lhs = self.mul_expr()?;
        loop {
            let op = match self.tok() {
                Tok::Plus => BinOp::Add,
                Tok::Minus => BinOp::Sub,
                _ => break,
            };
            self.bump();
            let rhs = self.mul_expr()?;
            lhs = self.bin(op, lhs, rhs);
        }
        Ok(lhs)
    }

    fn mul_expr(&mut self) -> PResult<Expr> {
        let mut lhs = self.cast_expr()?;
        loop {
            let op = match self.tok() {
                Tok::Star => BinOp::Mul,
                Tok::Slash => BinOp::Div,
                Tok::Percent => BinOp::Rem,
                _ => break,
            };
            self.bump();
            let rhs = self.cast_expr()?;
            lhs = self.bin(op, lhs, rhs);
        }
        Ok(lhs)
    }

    fn cast_expr(&mut self) -> PResult<Expr> {
        let mut e = self.unary_expr()?;
        while self.at(&Tok::As) {
            self.bump();
            self.cast_hint = true;
            let ty = self.ty()?;
            self.cast_hint = false;
            let start = e.span;
            e = self.node(
                ExprKind::Cast {
                    expr: Box::new(e),
                    ty,
                },
                start,
            );
        }
        Ok(e)
    }

    fn unary_expr(&mut self) -> PResult<Expr> {
        let start = self.span();
        let op = match self.tok() {
            Tok::Minus => Some(UnOp::Neg),
            Tok::Bang => Some(UnOp::Not),
            Tok::Star => Some(UnOp::Deref),
            Tok::Amp => {
                if matches!(self.tok_at(1), Tok::Mut) {
                    Some(UnOp::RefMut)
                } else {
                    Some(UnOp::Ref)
                }
            }
            _ => None,
        };
        match op {
            Some(op) => {
                self.bump();
                if op == UnOp::RefMut {
                    self.bump();
                }
                let expr = self.unary_expr()?;
                Ok(self.node(
                    ExprKind::Unary {
                        op,
                        expr: Box::new(expr),
                    },
                    start,
                ))
            }
            None => self.postfix_expr(),
        }
    }

    fn postfix_expr(&mut self) -> PResult<Expr> {
        let mut e = self.primary_expr()?;
        loop {
            match self.tok() {
                Tok::LParen => {
                    self.bump();
                    // 参数被 `(` `,` 分开，内部允许结构体字面量（与 Rust 一致）
                    let saved = self.allow_struct;
                    self.allow_struct = true;
                    let r = self.call_args();
                    self.allow_struct = saved;
                    let (args, labels) = r?;
                    let start = e.span;
                    e = self.node(
                        ExprKind::Call {
                            callee: Box::new(e),
                            args,
                            labels,
                        },
                        start,
                    );
                }
                Tok::LBracket => {
                    self.bump();
                    e = self.index_or_slice(e)?;
                }
                Tok::Dot => {
                    self.bump();
                    // M8（§16.7）：时长字面量后缀（`5.seconds`、`30.ms`）在这里折算成毫秒整数（i64）。
                    // v1 不建立 Duration/Deadline 单位类型，时长就是毫秒数（见 README 已知限制）。
                    if let ExprKind::Int { raw, suffix: None } = &e.kind
                        && let Tok::Ident(unit) = self.tok().clone()
                        && let Some(scale) = duration_scale(&unit)
                    {
                        self.bump();
                        if let Some(v) = parse_int_i64(raw) {
                            let span = e.span;
                            e = self.node(
                                ExprKind::Int {
                                    raw: v.saturating_mul(scale).to_string(),
                                    suffix: Some("i64".into()),
                                },
                                span,
                            );
                            continue;
                        }
                    }
                    // §17.4：`h.await` —— await 是保留关键字，这里按后缀语法收下
                    if matches!(self.tok(), Tok::Await) {
                        self.bump();
                        let start = e.span;
                        e = self.node(ExprKind::Await { base: Box::new(e) }, start);
                        continue;
                    }
                    // 元组按位置取字段：`t.0`
                    let name = if let Tok::Int { raw, suffix: None } = self.tok().clone() {
                        self.bump();
                        raw
                    } else {
                        self.ident("字段名")?
                    };
                    let start = e.span;
                    e = self.node(
                        ExprKind::Field {
                            base: Box::new(e),
                            name,
                        },
                        start,
                    );
                }
                Tok::Question => {
                    self.bump();
                    let start = e.span;
                    e = self.node(ExprKind::Try(Box::new(e)), start);
                }
                _ => break,
            }
        }
        Ok(e)
    }

    /// 实参表。返回 `(args, labels)`，两者同长；`labels[i]` 为 `Some(name)` 表示该实参
    /// 是命名实参：`name = expr`（歧义判定见 `labeled_arg`）。
    fn call_args(&mut self) -> PResult<(Vec<Expr>, Vec<Option<String>>)> {
        let mut args = Vec::new();
        let mut labels = Vec::new();
        loop {
            if self.eat(&Tok::RParen) {
                break;
            }
            let (a, label) = self.labeled_arg()?;
            args.push(a);
            labels.push(label);
            if self.eat(&Tok::Comma) {
                continue;
            }
            self.expect(Tok::RParen, "`)`")?;
            break;
        }
        Ok((args, labels))
    }

    /// 单个实参：`ident = expr` 是命名实参，`ident ~` 是简写（等价 `ident = ident`），
    /// 其余走普通表达式。
    ///
    /// 歧义：`f(a = 1)` 只在「`ident` 后紧跟单个 `=`」时才按命名实参解析；`f(a == 1)`
    /// 是 `EqEq`，不受影响；`f(x = y)` 里的 `=`（赋值表达式）在实参位置本来就不是合法
    /// 表达式，所以这里抢下 `=` 不会改变既有合法程序的语义。
    fn labeled_arg(&mut self) -> PResult<(Expr, Option<String>)> {
        if let (Tok::Ident(name), Tok::Eq) = (self.tok().clone(), self.tok_at(1).clone()) {
            let name = name.clone();
            self.bump();
            self.bump();
            let value = self.expr()?;
            return Ok((value, Some(name)));
        }
        if let (Tok::Ident(name), Tok::Tilde) = (self.tok().clone(), self.tok_at(1).clone()) {
            let ident_span = self.span();
            self.bump();
            self.bump();
            let expr = Expr::new(ExprKind::Path(vec![name.clone()]), ident_span);
            return Ok((expr, Some(name)));
        }
        Ok((self.expr()?, None))
    }

    fn index_or_slice(&mut self, base: Expr) -> PResult<Expr> {
        // `[` 已消费
        let lo = if matches!(self.tok(), Tok::RBracket | Tok::DotDot | Tok::DotDotEq) {
            None
        } else {
            Some(Box::new(self.or_expr()?))
        };
        let inclusive = match self.tok() {
            Tok::DotDot => false,
            Tok::DotDotEq => true,
            Tok::RBracket => {
                let index = match lo {
                    Some(lo) => *lo,
                    None => return self.error("LX1007", "空下标 `[]`"),
                };
                self.bump();
                let start = base.span;
                return Ok(self.node(
                    ExprKind::Index {
                        base: Box::new(base),
                        index: Box::new(index),
                    },
                    start,
                ));
            }
            _ => return self.error("LX1008", "下标里出现了意外的记号"),
        };
        self.bump();
        let hi = if self.at(&Tok::RBracket) {
            None
        } else {
            Some(Box::new(self.or_expr()?))
        };
        self.expect(Tok::RBracket, "`]`")?;
        let start = base.span;
        Ok(self.node(
            ExprKind::Slice {
                base: Box::new(base),
                lo,
                hi,
                inclusive,
            },
            start,
        ))
    }

    /// 把模板字符串展开为 `"文本" + to_string(表达式) + ...`，复用已有的 str 拼接。
    fn template_expr(
        &mut self,
        raw: &str,
        content_start: usize,
        span: Span,
        dedent: bool,
    ) -> PResult<Expr> {
        match template_parts(raw, content_start, span, dedent, None, self.diags) {
            Some(e) => Ok(e),
            None => Err(PErr { span }),
        }
    }

    /// 把任务体表达式包成 0 参闭包体。`spawn { … }` / `spawn_blocking { … }`
    /// 的块直接当闭包体——不要再多包一层 `Block{ [ExprStmt(块)] }`：多出来
    /// 的一层会让 sema 把任务体顶层语句当嵌套块（真挂起点只能切在闭包体
    /// 顶层），codegen 的 spawn_body_suspends 也扫不到挂起点。
    ///
    /// §17.3：箭头闭包 `() => …` 同样直接取它的体。`spawn` 的任务体本来
    /// 就是「一次 0 参调用」（与 `spawn f()` 同一条路径），闭包自己就是那个
    /// 可调用体；再包一层块就退化成「只把闭包造出来」——任务体什么都不做
    /// （`spawn () => { println("a") }` 静默不打印），结果类型也成了
    /// `fn(): T`（尾位置的 `h.await` 因此误报 LX0223）。
    ///
    /// 返回的 `Option<Type>` 是闭包上写的返回类型标注（`() : T => …`），
    /// 要原样交给外层闭包节点，别让标注在剥壳时丢掉。
    fn task_body_block(&mut self, e: Expr, sp: Span) -> (Option<Type>, ClosureBody) {
        let esp = e.span;
        match e {
            Expr {
                kind: ExprKind::Block(b),
                ..
            } => (None, ClosureBody::Block(b)),
            Expr {
                kind: ExprKind::Closure { params, ret, body },
                ..
            } => {
                if !params.is_empty() {
                    // 任务体是一次 0 参调用，带参数的闭包拿不到实参
                    self.diags.push(Diag::new(
                        "LX0290",
                        "`spawn` 的任务体是一次 0 参调用：箭头闭包不能带参数".to_string(),
                        esp,
                    ));
                }
                (ret, body)
            }
            e => (
                None,
                ClosureBody::Block(Block {
                    stmts: vec![Stmt {
                        kind: StmtKind::Expr {
                            expr: e,
                            semi: false,
                        },
                        span: sp,
                    }],
                }),
            ),
        }
    }

    fn primary_expr(&mut self) -> PResult<Expr> {
        match self.tok().clone() {
            Tok::SpawnThread => {
                // §17.4：`spawn_thread { … }` —— 块体按 0 参闭包建模，
                // 捕获检查与提升都复用闭包管线（block() 自己吃 `{`）
                let sp = self.span();
                self.bump();
                let saved = self.allow_struct;
                self.allow_struct = true;
                let b = self.block()?;
                self.allow_struct = saved;
                Ok(Expr::new(
                    ExprKind::SpawnThread {
                        body: Box::new(Expr::new(
                            ExprKind::Closure {
                                params: Vec::new(),
                                ret: None,
                                body: ClosureBody::Block(b),
                            },
                            sp,
                        )),
                    },
                    sp,
                ))
            }
            Tok::Spawn => {
                // §17.3/§16.6：`spawn <后缀表达式>` —— 提交到工作池，按 0 参闭包
                // 建模（捕获检查/提升复用闭包管线）。spawn 绑定比二元运算符紧：
                // `spawn f(x) + 1` 解析为 `(spawn f(x)) + 1`。
                let sp = self.span();
                self.bump();
                let e = self.postfix_expr()?;
                let (ret, body) = self.task_body_block(e, sp);
                Ok(Expr::new(
                    ExprKind::Spawn {
                        body: Box::new(Expr::new(
                            ExprKind::Closure {
                                params: Vec::new(),
                                ret,
                                body,
                            },
                            sp,
                        )),
                    },
                    sp,
                ))
            }
            Tok::SpawnBlocking => {
                // §17.5：`spawn_blocking <后缀表达式>` —— 提交阻塞池（与工作池
                // 分离），按 0 参闭包建模（同 spawn）。不要求在 task_group 块内；
                // 组内出现则计入 drain。
                let sp = self.span();
                self.bump();
                let e = self.postfix_expr()?;
                let (ret, body) = self.task_body_block(e, sp);
                Ok(Expr::new(
                    ExprKind::SpawnBlocking {
                        body: Box::new(Expr::new(
                            ExprKind::Closure {
                                params: Vec::new(),
                                ret,
                                body,
                            },
                            sp,
                        )),
                    },
                    sp,
                ))
            }
            Tok::TaskGroup => {
                // §16.6：`task_group { … }` —— 唯一的并发收束方式，块退出 drain
                let sp = self.span();
                self.bump();
                let saved = self.allow_struct;
                self.allow_struct = true;
                let b = self.block()?;
                self.allow_struct = saved;
                Ok(Expr::new(ExprKind::TaskGroup { body: b }, sp))
            }
            Tok::Int { raw, suffix } => {
                let sp = self.span();
                self.bump();
                Ok(Expr::new(ExprKind::Int { raw, suffix }, sp))
            }
            Tok::Float { raw, suffix } => {
                let sp = self.span();
                self.bump();
                Ok(Expr::new(ExprKind::Float { raw, suffix }, sp))
            }
            Tok::Str(s) => {
                let sp = self.span();
                self.bump();
                Ok(Expr::new(ExprKind::Str(s), sp))
            }
            Tok::Template {
                raw,
                content_start,
                dedent,
                prefix,
                raw_fence,
            } => {
                let sp = self.span();
                self.bump();
                match prefix {
                    Some(prefix) => Ok(Expr::new(
                        ExprKind::Dsl {
                            prefix,
                            raw,
                            content_start,
                            raw_fence,
                        },
                        sp,
                    )),
                    None => self.template_expr(&raw, content_start, sp, dedent),
                }
            }
            Tok::Char(c) => {
                let sp = self.span();
                self.bump();
                Ok(Expr::new(ExprKind::Char(c), sp))
            }
            Tok::Byte(b) => {
                let sp = self.span();
                self.bump();
                Ok(Expr::new(ExprKind::Byte(b), sp))
            }
            Tok::Regex { pattern, flags } => {
                let sp = self.span();
                self.bump();
                self.check_regex_literal(sp, &pattern, &flags);
                // 降级为内部构造调用 core::regex::regex_literal(pattern, flags)：
                // 字面量模式已在编译期校验，不产生 raise 效应；运行期由纯 lx 引擎编译执行。
                let callee = Expr::new(
                    ExprKind::Path(vec![
                        "core".to_string(),
                        "regex".to_string(),
                        "regex_literal".to_string(),
                    ]),
                    sp,
                );
                let pat_arg = Expr::new(ExprKind::Str(pattern), sp);
                let flags_arg = Expr::new(ExprKind::Str(flags), sp);
                Ok(Expr::new(
                    ExprKind::Call {
                        callee: Box::new(callee),
                        args: vec![pat_arg, flags_arg],
                        labels: vec![None, None],
                    },
                    sp,
                ))
            }
            Tok::True => {
                let sp = self.span();
                self.bump();
                Ok(Expr::new(ExprKind::Bool(true), sp))
            }
            Tok::False => {
                let sp = self.span();
                self.bump();
                Ok(Expr::new(ExprKind::Bool(false), sp))
            }
            Tok::SelfKw if *self.tok_at(1) == Tok::ColonColon => {
                let sp = self.span();
                let path = self.path()?;
                Ok(Expr::new(ExprKind::Path(path), sp))
            }
            Tok::SelfKw => {
                let sp = self.span();
                self.bump();
                Ok(Expr::new(ExprKind::SelfExpr, sp))
            }
            Tok::At => {
                let sp = self.span();
                let path = self.path()?;
                if self.allow_struct && self.at(&Tok::LBrace) {
                    self.struct_lit(path)
                } else {
                    Ok(Expr::new(ExprKind::Path(path), sp))
                }
            }
            Tok::Ident(_) => {
                let sp = self.span();
                let mut path = self.path()?;
                self.reject_legacy_option_path(&path, sp.merge(self.prev_span()));
                // 裸 `Some` / `None` 是可选值的预置构造器，内部归一成 `Option::Some` / `Option::None`。
                // 用户自己的 enum 变体同名时仍写 `Enum::Some` / `Enum::None`（或按 scrutinee 短写模式）。
                if path.len() == 1 && (path[0] == "Some" || path[0] == "None") {
                    path = vec!["Option".to_string(), path[0].clone()];
                }
                // 泛型路径特判：`RawBuf<f32>::zeroed(...)`。只在 `<...>` 后面紧跟
                // `::` 时才成立；否则回退把 `<` 留给二元比较解析（`a < b`）。
                if path.len() == 1 && self.at(&Tok::Lt) {
                    let save_pos = self.pos;
                    let save_diags = self.diags.len();
                    if let Ok(args) = self.generic_args() {
                        if !args.is_empty() && self.eat(&Tok::ColonColon) {
                            let mut full = path;
                            full.push(self.ident("路径段")?);
                            while self.eat(&Tok::ColonColon) {
                                full.push(self.ident("路径段")?);
                            }
                            return Ok(Expr::new(ExprKind::GenericPath { path: full, args }, sp));
                        }
                    }
                    self.pos = save_pos;
                    self.diags.truncate(save_diags);
                }
                if self.allow_struct && self.at(&Tok::LBrace) {
                    self.struct_lit(path)
                } else {
                    Ok(Expr::new(ExprKind::Path(path), sp))
                }
            }
            Tok::LParen => {
                if self.closure_ahead() {
                    self.closure()
                } else {
                    self.paren_or_tuple()
                }
            }
            Tok::LBracket => {
                let sp = self.span();
                self.bump();
                self.array_lit(sp)
            }
            Tok::If => self.if_expr(),
            Tok::Match => self.match_expr(),
            Tok::Loop => self.loop_expr(None),
            Tok::Label(name) => {
                let sp = self.span();
                self.bump();
                self.expect(Tok::Colon, "`:`")?;
                if self.at(&Tok::Loop) {
                    let mut e = self.loop_expr(Some(name))?;
                    e.span = sp.merge(self.prev_span());
                    Ok(e)
                } else {
                    let d = self.tok().describe();
                    self.error(
                        "LX1009",
                        format!("循环标签 `'{name}` 在表达式位置只能修饰 `loop`，实际是{d}"),
                    )
                }
            }
            Tok::LBrace if self.json_object_ahead() => self.json_object_lit(),
            Tok::LBrace => {
                let sp = self.span();
                let block = self.block()?;
                Ok(self.node(ExprKind::Block(block), sp))
            }
            other => {
                let d = other.describe();
                self.error("LX1009", format!("这里需要一个表达式，实际是{d}"))
            }
        }
    }

    fn paren_or_tuple(&mut self) -> PResult<Expr> {
        let start = self.span();
        self.expect(Tok::LParen, "`(`")?;
        // 括号把结构体字面量的 `{` 和语句块隔开了，内部不再需要 allow_struct=false。
        // 与 Rust 一致：`if (Point { x: 1 }).x > 0 {}` 可以解析。
        let saved = self.allow_struct;
        self.allow_struct = true;
        let r = self.paren_or_tuple_body(start);
        self.allow_struct = saved;
        r
    }

    fn paren_or_tuple_body(&mut self, start: Span) -> PResult<Expr> {
        if self.eat(&Tok::RParen) {
            return Ok(self.node(ExprKind::Tuple(Vec::new()), start));
        }
        let first = self.expr()?;
        if self.eat(&Tok::Comma) {
            let mut items = vec![first];
            loop {
                if self.eat(&Tok::RParen) {
                    break;
                }
                items.push(self.expr()?);
                if self.eat(&Tok::Comma) {
                    continue;
                }
                self.expect(Tok::RParen, "`)`")?;
                break;
            }
            Ok(self.node(ExprKind::Tuple(items), start))
        } else {
            self.expect(Tok::RParen, "`)`")?;
            Ok(self.node(ExprKind::Group(Box::new(first)), start))
        }
    }

    fn array_lit(&mut self, start: Span) -> PResult<Expr> {
        if self.eat(&Tok::RBracket) {
            return Ok(self.node(ExprKind::Array(Vec::new()), start));
        }
        let first = self.expr()?;
        if self.eat(&Tok::Semi) {
            let count = self.expr()?;
            self.expect(Tok::RBracket, "`]`")?;
            return Ok(self.node(
                ExprKind::ArrayRepeat {
                    elem: Box::new(first),
                    count: Box::new(count),
                },
                start,
            ));
        }
        let mut items = vec![first];
        while self.eat(&Tok::Comma) {
            if self.eat(&Tok::RBracket) {
                return Ok(self.node(ExprKind::Array(items), start));
            }
            items.push(self.expr()?);
        }
        self.expect(Tok::RBracket, "`]`")?;
        Ok(self.node(ExprKind::Array(items), start))
    }

    fn loop_expr(&mut self, label: Option<String>) -> PResult<Expr> {
        let start = self.span();
        self.expect(Tok::Loop, "`loop`")?;
        self.separators();
        let body = self.block()?;
        Ok(self.node(ExprKind::Loop { label, body }, start))
    }

    fn if_expr(&mut self) -> PResult<Expr> {
        let start = self.span();
        self.expect(Tok::If, "`if`")?;
        // `if expr is pat { then } else { else }`：脱糖成 match，让模式绑定
        // 的作用域自然落在 then 分支里。
        if let Some(is_idx) = self.top_level_is_index() {
            let saved = self.stop_is_at;
            self.stop_is_at = Some(is_idx);
            let scrutinee = self.cond_expr();
            self.stop_is_at = saved;
            let scrutinee = scrutinee?;
            self.expect(Tok::Is, "`is`")?;
            let pat = self.pat()?;
            // `if x is Some(v) && cond { … }`：`&& cond` 作为 match 守卫，
            // 守卫里可以直接用模式绑定的变量。
            let guard = if self.eat(&Tok::AmpAmp) {
                Some(self.cond_expr()?)
            } else {
                None
            };
            let arm_span = start.merge(self.prev_span());
            self.separators();
            let then_block = self.block()?;
            let then_span = self.prev_span();
            self.separators();
            let else_ = if self.eat(&Tok::Else) {
                self.separators();
                if self.at(&Tok::If) {
                    Some(self.if_expr()?)
                } else {
                    let b = self.block()?;
                    Some(self.node(ExprKind::Block(b), self.prev_span()))
                }
            } else {
                None
            };
            let then_expr = self.node(ExprKind::Block(then_block), then_span);
            let else_expr = else_.unwrap_or_else(|| {
                self.node(ExprKind::Block(Block { stmts: Vec::new() }), then_span)
            });
            return Ok(self.node(
                ExprKind::Match {
                    scrutinee: Box::new(scrutinee),
                    arms: vec![
                        MatchArm {
                            pat,
                            guard,
                            body: then_expr,
                            span: arm_span,
                        },
                        MatchArm {
                            pat: Pat::Wild,
                            guard: None,
                            body: else_expr,
                            span: Span::default(),
                        },
                    ],
                },
                start,
            ));
        }
        let cond = self.cond_expr()?;
        self.separators();
        let then_block = self.block()?;
        self.separators();
        let else_ = if self.eat(&Tok::Else) {
            self.separators();
            if self.at(&Tok::If) {
                Some(Box::new(self.if_expr()?))
            } else {
                let b = self.block()?;
                Some(Box::new(self.node(ExprKind::Block(b), self.prev_span())))
            }
        } else {
            None
        };
        Ok(self.node(
            ExprKind::If {
                cond: Box::new(cond),
                then_block,
                else_,
            },
            start,
        ))
    }

    /// 向前扫描 `if` 条件：找括号/方括号/花括号深度 0 且位于 then 块 `{` 之前的 `is`。
    fn top_level_is_index(&self) -> Option<usize> {
        let mut i = self.pos;
        let mut paren = 0i32;
        let mut bracket = 0i32;
        let mut brace = 0i32;
        let mut saw_bool_op = false;
        while i < self.toks.len() {
            match &self.toks[i].tok {
                Tok::Newline => {}
                Tok::Eof => break,
                // `&&`/`||` 先出现说明 `is` 只是条件的一部分（如 `a && x is pat`），
                // 走普通条件解析（独立 is 表达式不允许绑定）。
                Tok::AmpAmp | Tok::PipePipe if paren == 0 && bracket == 0 && brace == 0 => {
                    saw_bool_op = true;
                }
                Tok::LParen => paren += 1,
                Tok::RParen => {
                    if paren == 0 {
                        break;
                    }
                    paren -= 1;
                }
                Tok::LBracket => bracket += 1,
                Tok::RBracket => {
                    if bracket == 0 {
                        break;
                    }
                    bracket -= 1;
                }
                Tok::LBrace => {
                    if paren == 0 && bracket == 0 && brace == 0 {
                        break;
                    }
                    brace += 1;
                }
                Tok::RBrace => {
                    if brace == 0 {
                        break;
                    }
                    brace -= 1;
                }
                Tok::Is if paren == 0 && bracket == 0 && brace == 0 && !saw_bool_op => {
                    return Some(i);
                }
                _ => {}
            }
            i += 1;
        }
        None
    }

    fn match_expr(&mut self) -> PResult<Expr> {
        let start = self.span();
        self.expect(Tok::Match, "`match`")?;
        let scrutinee = self.cond_expr()?;
        self.separators();
        self.expect(Tok::LBrace, "`{`")?;
        let mut arms = Vec::new();
        loop {
            self.separators();
            if self.eat(&Tok::RBrace) {
                break;
            }
            let arm_span = self.span();
            let pat = self.pat()?;
            // 或模式带绑定时，各备选必须绑同一组名字（顺序无关）；`with`
            // 提供的默认绑定也算该分支的绑定。任意嵌套层级的 `|` 都要检查并展开。
            self.validate_or_bindings(&pat);
            let guard = if self.eat(&Tok::If) {
                Some(self.expr()?)
            } else {
                None
            };
            self.expect(Tok::FatArrow, "`=>`")?;
            self.separators();
            let body = self.expr()?;
            // `A(x) | B(x) => …`：各备选都要给同名变量一个来源，展开成多条分支
            // （守卫与分支体各复制一份）。嵌套在元组/变体/对象里的带绑定 `|`
            // 也按笛卡尔积展开成整条模式，避免 codegen 处理跨分支绑定。
            // 不做去重：谁先命中就只跑谁的分支体，语义与「一个模式内部按备选绑定」等价。
            for alt in Self::expand_pat_arms(&pat) {
                arms.push(MatchArm {
                    pat: alt,
                    guard: guard.clone(),
                    body: body.clone(),
                    span: arm_span,
                });
            }
            self.eat(&Tok::Comma);
            self.separators();
        }
        Ok(self.node(
            ExprKind::Match {
                scrutinee: Box::new(scrutinee),
                arms,
            },
            start,
        ))
    }

    /// 递归检查所有 `|` 的绑定一致性（顶层与嵌套），`with` 默认绑定计入分支绑定。
    fn validate_or_bindings(&mut self, pat: &Pat) {
        match pat {
            Pat::Or(alts) => {
                if alts.iter().any(Pat::binds) {
                    let names = |p: &Pat| {
                        let mut v = Vec::new();
                        p.binding_names(&mut v);
                        v.sort();
                        v.dedup();
                        v
                    };
                    let want = names(&alts[0]);
                    for alt in &alts[1..] {
                        let got = names(alt);
                        if got != want {
                            let fmt = |v: &[String]| {
                                if v.is_empty() {
                                    "无绑定".to_string()
                                } else {
                                    v.join("、")
                                }
                            };
                            self.report(
                                "LX0251",
                                format!(
                                    "`|` 各分支必须绑定同名变量：第一支绑 {}，这一支绑 {}",
                                    fmt(&want),
                                    fmt(&got)
                                ),
                            );
                        }
                    }
                }
                for alt in alts {
                    self.validate_or_bindings(alt);
                }
            }
            Pat::Tuple(ps) => {
                for p in ps {
                    self.validate_or_bindings(p);
                }
            }
            Pat::Array { items, .. } => {
                for p in items {
                    self.validate_or_bindings(p);
                }
            }
            Pat::Variant { fields, .. } => {
                if let Some(ps) = fields {
                    for p in ps {
                        self.validate_or_bindings(p);
                    }
                }
            }
            Pat::Struct { fields, .. } => {
                for (_, p) in fields {
                    self.validate_or_bindings(p);
                }
            }
            Pat::JsonObject { fields, .. } => {
                for (_, _, p) in fields {
                    self.validate_or_bindings(p);
                }
            }
            Pat::As { pat, .. } | Pat::With { pat, .. } => self.validate_or_bindings(pat),
            Pat::Wild | Pat::Binding(..) | Pat::Literal(_) | Pat::Range { .. } => {}
        }
    }

    /// 把带绑定的嵌套 `|` 展开成若干条不含该 `|` 的模式（笛卡尔积）。
    fn expand_pat_arms(pat: &Pat) -> Vec<Pat> {
        fn cross(ps: &[Pat]) -> Vec<Vec<Pat>> {
            let Some((first, rest)) = ps.split_first() else {
                return vec![Vec::new()];
            };
            let tails = cross(rest);
            let mut out = Vec::new();
            for head in Parser::expand_pat_arms(first) {
                for tail in &tails {
                    let mut v = vec![head.clone()];
                    v.extend(tail.iter().cloned());
                    out.push(v);
                }
            }
            out
        }
        match pat {
            Pat::Or(alts) => {
                if alts.iter().any(Pat::binds) {
                    let mut out = Vec::new();
                    for alt in alts {
                        out.extend(Self::expand_pat_arms(alt));
                    }
                    out
                } else {
                    vec![pat.clone()]
                }
            }
            Pat::Tuple(ps) => cross(ps).into_iter().map(Pat::Tuple).collect(),
            Pat::Array {
                items,
                rest,
                rest_name,
            } => cross(items)
                .into_iter()
                .map(|xs| Pat::Array {
                    items: xs,
                    rest: *rest,
                    rest_name: rest_name.clone(),
                })
                .collect(),
            Pat::Variant { path, fields, rest } => match fields {
                Some(ps) => cross(ps)
                    .into_iter()
                    .map(|xs| Pat::Variant {
                        path: path.clone(),
                        fields: Some(xs),
                        rest: *rest,
                    })
                    .collect(),
                None => vec![pat.clone()],
            },
            Pat::Struct { path, fields, rest } => {
                let pats: Vec<Pat> = fields.iter().map(|(_, p)| p.clone()).collect();
                cross(&pats)
                    .into_iter()
                    .map(|xs| Pat::Struct {
                        path: path.clone(),
                        fields: fields.iter().map(|(k, _)| k.clone()).zip(xs).collect(),
                        rest: *rest,
                    })
                    .collect()
            }
            Pat::JsonObject { fields, rest } => {
                let pats: Vec<Pat> = fields.iter().map(|(_, _, p)| p.clone()).collect();
                cross(&pats)
                    .into_iter()
                    .map(|xs| Pat::JsonObject {
                        fields: fields
                            .iter()
                            .map(|(k, o, _)| (k.clone(), *o))
                            .zip(xs)
                            .map(|((k, o), p)| (k, o, p))
                            .collect(),
                        rest: *rest,
                    })
                    .collect()
            }
            Pat::As { pat, name, span } => Self::expand_pat_arms(pat)
                .into_iter()
                .map(|q| Pat::As {
                    pat: Box::new(q),
                    name: name.clone(),
                    span: *span,
                })
                .collect(),
            Pat::With { pat, defaults } => Self::expand_pat_arms(pat)
                .into_iter()
                .map(|q| Pat::With {
                    pat: Box::new(q),
                    defaults: defaults.clone(),
                })
                .collect(),
            _ => vec![pat.clone()],
        }
    }

    /// 判断 `{` 是否开始一个 JSON 对象字面量：跳过换行后必须是
    /// 字符串字面量 + 冒号，避免把 `{ "hi" }` 这种块表达式误判成对象。
    fn json_object_ahead(&self) -> bool {
        let mut i = self.pos + 1;
        while matches!(self.toks.get(i).map(|t| &t.tok), Some(Tok::Newline)) {
            i += 1;
        }
        if !matches!(self.toks.get(i).map(|t| &t.tok), Some(Tok::Str(_))) {
            return false;
        }
        i += 1;
        while matches!(self.toks.get(i).map(|t| &t.tok), Some(Tok::Newline)) {
            i += 1;
        }
        matches!(self.toks.get(i).map(|t| &t.tok), Some(Tok::Colon))
    }

    fn skip_newlines(&mut self) {
        while matches!(self.tok(), Tok::Newline) {
            self.bump();
        }
    }

    fn json_object_lit(&mut self) -> PResult<Expr> {
        let saved = self.allow_struct;
        self.allow_struct = true;
        let r = self.json_object_lit_body();
        self.allow_struct = saved;
        r
    }

    fn json_object_lit_body(&mut self) -> PResult<Expr> {
        self.expect(Tok::LBrace, "`{`")?;
        let mut fields = Vec::new();
        loop {
            self.skip_newlines();
            if self.eat(&Tok::RBrace) {
                break;
            }
            let key = match self.tok().clone() {
                Tok::Str(s) => {
                    self.bump();
                    s
                }
                other => {
                    return self.error(
                        "LX1009",
                        format!(
                            "JSON 对象字面量的键必须是字符串字面量，实际是{}",
                            other.describe()
                        ),
                    );
                }
            };
            self.skip_newlines();
            self.expect(Tok::Colon, "`:`")?;
            self.skip_newlines();
            let value = self.expr()?;
            fields.push((key, value));
            self.skip_newlines();
            if self.eat(&Tok::Comma) {
                continue;
            }
            if self.eat(&Tok::RBrace) {
                break;
            }
            return self.error("LX1001", "JSON 对象字面量的字段之间需要 `,` 分隔");
        }
        Ok(self.node(ExprKind::JsonObject(fields), self.prev_span()))
    }

    fn struct_lit(&mut self, path: Path) -> PResult<Expr> {
        self.expect(Tok::LBrace, "`{`")?;
        let mut fields = Vec::new();
        let mut rest = None;
        loop {
            self.separators();
            if self.eat(&Tok::RBrace) {
                break;
            }
            // 函数式更新 `T { ..base, f: v }`：`..` 收尾，之后不得再有字段
            if self.eat(&Tok::DotDot) {
                rest = Some(Box::new(self.expr()?));
                self.separators();
                self.eat(&Tok::Comma);
                self.separators();
                if !self.eat(&Tok::RBrace) {
                    return self.error(
                        "LX1001",
                        "`..基值` 之后不能再写字段：`..` 表示「其余字段都从基值搬」，必须放在最后",
                    );
                }
                break;
            }
            let name = self.ident("字段名")?;
            let value = if self.eat(&Tok::Colon) {
                Some(self.expr()?)
            } else {
                None
            };
            fields.push(FieldInit { name, value });
            if self.eat(&Tok::Comma) {
                continue;
            }
            self.separators();
            self.expect(Tok::RBrace, "`}`")?;
            break;
        }
        Ok(self.node(ExprKind::StructLit { path, fields, rest }, self.prev_span()))
    }

    // ---- 闭包 ------------------------------------------------------------

    fn closure_ahead(&self) -> bool {
        let mut i = self.pos;
        let mut depth = 0i32;
        loop {
            match self.toks.get(i).map(|t| &t.tok) {
                Some(Tok::LParen) => depth += 1,
                Some(Tok::RParen) => {
                    depth -= 1;
                    if depth == 0 {
                        i += 1;
                        break;
                    }
                }
                Some(Tok::Eof) | None => return false,
                _ => {}
            }
            i += 1;
        }
        while matches!(self.toks.get(i).map(|t| &t.tok), Some(Tok::Newline)) {
            i += 1;
        }
        match self.toks.get(i).map(|t| &t.tok) {
            Some(Tok::FatArrow) | Some(Tok::Raise) => true,
            Some(Tok::Colon) => {
                i += 1;
                let mut n = 0;
                while n < 48 {
                    match self.toks.get(i).map(|t| &t.tok) {
                        Some(Tok::FatArrow) => return true,
                        Some(Tok::Newline) | Some(Tok::Semi) | Some(Tok::LBrace)
                        | Some(Tok::Comma) | Some(Tok::RBrace) | Some(Tok::Eof) | None => {
                            return false;
                        }
                        _ => {
                            i += 1;
                            n += 1;
                        }
                    }
                }
                false
            }
            _ => false,
        }
    }

    fn closure(&mut self) -> PResult<Expr> {
        let start = self.span();
        let (params, _) = self.params(false)?;
        let ret = if self.eat(&Tok::Colon) {
            Some(self.ty()?)
        } else {
            None
        };
        let ret = self.raise_suffix(ret)?;
        self.expect(Tok::FatArrow, "`=>`")?;
        self.separators();
        let body = if self.at(&Tok::LBrace) {
            ClosureBody::Block(self.block()?)
        } else {
            ClosureBody::Expr(Box::new(self.expr()?))
        };
        Ok(self.node(ExprKind::Closure { params, ret, body }, start))
    }

    // ---- 模式 ------------------------------------------------------------

    fn pat(&mut self) -> PResult<Pat> {
        // `as` 的优先级低于 `|`：`"a" | "b" as s` 绑定整个或模式匹配到的值。
        // 单支要用 `as` 时写 `(pat as name) | ...`。
        let mut p = self.pat_or()?;
        while self.eat(&Tok::As) {
            let span = self.prev_span();
            let name = self.ident("绑定名")?;
            p = Pat::As {
                pat: Box::new(p),
                name,
                span,
            };
        }
        Ok(p)
    }

    fn pat_or(&mut self) -> PResult<Pat> {
        let first = self.pat_atom()?;
        if !self.at(&Tok::Pipe) {
            return Ok(first);
        }
        let mut parts = vec![first];
        while self.eat(&Tok::Pipe) {
            parts.push(self.pat_atom()?);
        }
        Ok(Pat::Or(parts))
    }

    /// 范围模式的一个边界：只允许整数/浮点/字符字面量或它们前面的负号。
    /// 浮点/类型是否合法留给 sema 按被匹配值类型报更准确的诊断。
    fn pat_range_bound(&mut self, side: &str) -> PResult<Expr> {
        match self.tok().clone() {
            Tok::Int { .. } | Tok::Float { .. } | Tok::Char(_) => self.primary_expr(),
            Tok::Minus => {
                let start = self.span();
                self.bump();
                match self.tok().clone() {
                    Tok::Int { .. } | Tok::Float { .. } => {
                        let inner = self.primary_expr()?;
                        Ok(Expr::new(
                            ExprKind::Unary {
                                op: UnOp::Neg,
                                expr: Box::new(inner),
                            },
                            start.merge(self.prev_span()),
                        ))
                    }
                    other => self.error(
                        "LX1010",
                        format!(
                            "范围模式的{side}边界前只能跟整数或字符字面量，实际是{}",
                            other.describe()
                        ),
                    ),
                }
            }
            other => self.error(
                "LX1010",
                format!(
                    "范围模式的{side}边界必须是整数或字符字面量，实际是{}",
                    other.describe()
                ),
            ),
        }
    }

    /// 半开范围模式 `lo..` / `lo..hi` 的可选上界：只有下一个记号能作为边界字面量时才消费。
    fn pat_range_upper_opt(&mut self, side: &str) -> PResult<Option<Box<Expr>>> {
        if matches!(
            self.tok(),
            Tok::Int { .. } | Tok::Float { .. } | Tok::Char(_) | Tok::Minus
        ) {
            Ok(Some(Box::new(self.pat_range_bound(side)?)))
        } else {
            Ok(None)
        }
    }

    fn pat_atom(&mut self) -> PResult<Pat> {
        match self.tok().clone() {
            Tok::Ident(s) if s == "null" => {
                let sp = self.span();
                self.bump();
                let e = Expr::new(ExprKind::Path(vec!["null".into()]), sp);
                Ok(Pat::Literal(Box::new(e)))
            }
            Tok::LBrace => {
                // JSON 对象模式：`{ "k": pat, .. }`（只在 Json 匹配中由 sema 接受）
                self.bump();
                let mut fields = Vec::new();
                let mut rest = false;
                loop {
                    self.skip_newlines();
                    if self.eat(&Tok::RBrace) {
                        break;
                    }
                    if self.eat(&Tok::DotDot) {
                        rest = true;
                        self.skip_newlines();
                        if self.eat(&Tok::Comma) {
                            self.skip_newlines();
                            self.expect(Tok::RBrace, "`}`")?;
                            break;
                        }
                        self.expect(Tok::RBrace, "`}`")?;
                        break;
                    }
                    let key = match self.tok().clone() {
                        Tok::Str(s) => {
                            self.bump();
                            crate::ast::JsonPatKey::Str(s)
                        }
                        Tok::Ident(_) | Tok::At => {
                            let sp = self.span();
                            let path = self.path()?;
                            crate::ast::JsonPatKey::Path(path, sp)
                        }
                        other => {
                            return self.error(
                                "LX1009",
                                format!(
                                    "JSON 对象模式的键必须是字符串字面量或 str 常量，实际是{}",
                                    other.describe()
                                ),
                            );
                        }
                    };
                    self.skip_newlines();
                    let optional = self.eat(&Tok::Question);
                    self.skip_newlines();
                    self.expect(Tok::Colon, "`:`")?;
                    self.skip_newlines();
                    let p = self.pat()?;
                    fields.push((key, optional, p));
                    self.skip_newlines();
                    if self.eat(&Tok::Comma) {
                        continue;
                    }
                    if self.eat(&Tok::RBrace) {
                        break;
                    }
                    return self.error("LX1001", "JSON 对象模式的字段之间需要 `,` 分隔");
                }
                Ok(Pat::JsonObject { fields, rest })
            }
            Tok::Underscore => {
                self.bump();
                Ok(Pat::Wild)
            }
            Tok::DotDotEq => {
                let start = self.span();
                self.bump();
                let hi = self.pat_range_bound("上")?;
                Ok(Pat::Range {
                    lo: None,
                    hi: Some(Box::new(hi)),
                    inclusive: true,
                    span: start.merge(self.prev_span()),
                })
            }
            Tok::DotDot => {
                let start = self.span();
                self.bump();
                let hi = self.pat_range_bound("上")?;
                Ok(Pat::Range {
                    lo: None,
                    hi: Some(Box::new(hi)),
                    inclusive: false,
                    span: start.merge(self.prev_span()),
                })
            }
            Tok::Int { .. } | Tok::Float { .. } | Tok::Char(_) => {
                let start = self.span();
                let e = self.primary_expr()?;
                if self.eat(&Tok::DotDotEq) {
                    let hi = self.pat_range_bound("上")?;
                    Ok(Pat::Range {
                        lo: Some(Box::new(e)),
                        hi: Some(Box::new(hi)),
                        inclusive: true,
                        span: start.merge(self.prev_span()),
                    })
                } else if self.eat(&Tok::DotDot) {
                    let hi = self.pat_range_upper_opt("上")?;
                    Ok(Pat::Range {
                        lo: Some(Box::new(e)),
                        hi,
                        inclusive: false,
                        span: start.merge(self.prev_span()),
                    })
                } else {
                    Ok(Pat::Literal(Box::new(e)))
                }
            }
            Tok::Str(_) | Tok::True | Tok::False => {
                let e = self.primary_expr()?;
                Ok(Pat::Literal(Box::new(e)))
            }
            Tok::Minus => {
                let start = self.span();
                self.bump();
                let sp = self.prev_span();
                let e = self.primary_expr()?;
                let lit = Expr::new(
                    ExprKind::Unary {
                        op: UnOp::Neg,
                        expr: Box::new(e),
                    },
                    sp,
                );
                if self.eat(&Tok::DotDotEq) {
                    let hi = self.pat_range_bound("上")?;
                    Ok(Pat::Range {
                        lo: Some(Box::new(lit)),
                        hi: Some(Box::new(hi)),
                        inclusive: true,
                        span: start.merge(self.prev_span()),
                    })
                } else if self.eat(&Tok::DotDot) {
                    let hi = self.pat_range_upper_opt("上")?;
                    Ok(Pat::Range {
                        lo: Some(Box::new(lit)),
                        hi,
                        inclusive: false,
                        span: start.merge(self.prev_span()),
                    })
                } else {
                    Ok(Pat::Literal(Box::new(lit)))
                }
            }
            Tok::LParen => {
                self.bump();
                let mut items = Vec::new();
                loop {
                    if self.eat(&Tok::RParen) {
                        break;
                    }
                    let item = self.pat()?;
                    // `(pat with x = expr, y = expr)`：给或模式分支补默认绑定
                    if items.is_empty() && matches!(self.tok(), Tok::Ident(s) if s == "with") {
                        self.bump();
                        let mut defaults = Vec::new();
                        loop {
                            let sp = self.span();
                            let name = self.ident("默认绑定名")?;
                            self.expect(Tok::Eq, "`=`")?;
                            let e = self.expr()?;
                            defaults.push((name, e, sp));
                            if self.eat(&Tok::Comma) {
                                self.skip_newlines();
                                continue;
                            }
                            self.expect(Tok::RParen, "`)`")?;
                            break;
                        }
                        return Ok(Pat::With {
                            pat: Box::new(item),
                            defaults,
                        });
                    }
                    items.push(item);
                    if self.eat(&Tok::Comma) {
                        continue;
                    }
                    self.expect(Tok::RParen, "`)`")?;
                    break;
                }
                if items.len() == 1 {
                    Ok(items.pop().expect("len == 1"))
                } else {
                    Ok(Pat::Tuple(items))
                }
            }
            Tok::LBracket => {
                // 数组 / 切片 / Vec 模式：`[a, b]`、`[a, ..]`、`[a, ..rest, b]`
                self.bump();
                let mut items = Vec::new();
                let mut rest: Option<usize> = None;
                let mut rest_name: Option<(String, Span)> = None;
                loop {
                    self.skip_newlines();
                    if self.eat(&Tok::RBracket) {
                        break;
                    }
                    if self.eat(&Tok::DotDot) {
                        if rest.is_some() {
                            return self.error("LX1010", "数组模式里只能有一个 `..`");
                        }
                        rest = Some(items.len());
                        self.skip_newlines();
                        if let Tok::Ident(name) = self.tok().clone() {
                            let sp = self.span();
                            self.bump();
                            rest_name = Some((name, sp));
                        } else if self.at(&Tok::Underscore) {
                            self.bump();
                        }
                        self.skip_newlines();
                        if self.eat(&Tok::Comma) {
                            continue;
                        }
                        self.expect(Tok::RBracket, "`]`")?;
                        break;
                    }
                    items.push(self.pat()?);
                    self.skip_newlines();
                    if self.eat(&Tok::Comma) {
                        continue;
                    }
                    self.expect(Tok::RBracket, "`]`")?;
                    break;
                }
                Ok(Pat::Array {
                    items,
                    rest,
                    rest_name,
                })
            }
            Tok::Ident(_) | Tok::At => {
                let pspan = self.span();
                let path = self.path()?;
                self.reject_legacy_option_path(&path, pspan.merge(self.prev_span()));
                if self.eat(&Tok::LParen) {
                    let mut fields = Vec::new();
                    let mut rest = false;
                    loop {
                        self.skip_newlines();
                        if self.eat(&Tok::RParen) {
                            break;
                        }
                        if self.eat(&Tok::DotDot) {
                            rest = true;
                            self.skip_newlines();
                            if self.eat(&Tok::Comma) {
                                self.skip_newlines();
                            }
                            self.expect(Tok::RParen, "`)`")?;
                            break;
                        }
                        fields.push(self.pat()?);
                        self.skip_newlines();
                        if self.eat(&Tok::Comma) {
                            continue;
                        }
                        self.expect(Tok::RParen, "`)`")?;
                        break;
                    }
                    Ok(Pat::Variant {
                        path,
                        fields: Some(fields),
                        rest,
                    })
                } else if self.at(&Tok::LBrace) {
                    // 结构体模式：`Point { x: 0, y, .. }`
                    self.bump();
                    let mut fields = Vec::new();
                    let mut rest = false;
                    loop {
                        if self.eat(&Tok::RBrace) {
                            break;
                        }
                        if self.eat(&Tok::DotDot) {
                            rest = true;
                            if self.eat(&Tok::Comma) {
                                continue;
                            }
                            self.expect(Tok::RBrace, "`}`")?;
                            break;
                        }
                        let fname_span = self.span();
                        let fname = self.ident("字段名")?;
                        let fp = if self.eat(&Tok::Colon) {
                            self.pat()?
                        } else {
                            // `Point { x }` 是 `x: x` 的简写
                            Pat::Binding(fname.clone(), fname_span)
                        };
                        fields.push((fname, fp));
                        if self.eat(&Tok::Comma) {
                            continue;
                        }
                        self.expect(Tok::RBrace, "`}`")?;
                        break;
                    }
                    Ok(Pat::Struct { path, fields, rest })
                } else if path.len() == 1
                    && path[0]
                        .chars()
                        .next()
                        .is_some_and(|c| c.is_lowercase() || c == '_')
                {
                    Ok(Pat::Binding(path[0].clone(), pspan))
                } else {
                    Ok(Pat::Variant {
                        path,
                        fields: None,
                        rest: false,
                    })
                }
            }
            other => {
                let d = other.describe();
                self.error("LX1010", format!("这里需要一个模式，实际是{d}"))
            }
        }
    }
}

fn is_place(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Path(_) | ExprKind::Field { .. } | ExprKind::Index { .. } => true,
        // `*r = v`：解引用引用后写入被指向的位置
        ExprKind::Unary {
            op: UnOp::Deref, ..
        } => true,
        ExprKind::Group(inner) => is_place(inner),
        _ => false,
    }
}

/// M8：时长单位后缀 → 毫秒倍数（`5.seconds` / `30.ms`）。
fn duration_scale(unit: &str) -> Option<i64> {
    match unit {
        "ms" | "millis" => Some(1),
        "second" | "seconds" => Some(1000),
        "minute" | "minutes" => Some(60 * 1000),
        "hour" | "hours" => Some(60 * 60 * 1000),
        _ => None,
    }
}

fn parse_int_i64(raw: &str) -> Option<i64> {
    let t = raw.replace('_', "");
    if let Some(h) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        i64::from_str_radix(h, 16).ok()
    } else if let Some(o) = t.strip_prefix("0o").or_else(|| t.strip_prefix("0O")) {
        i64::from_str_radix(o, 8).ok()
    } else if let Some(b) = t.strip_prefix("0b").or_else(|| t.strip_prefix("0B")) {
        i64::from_str_radix(b, 2).ok()
    } else {
        t.parse::<i64>().ok()
    }
}

#[cfg(test)]
mod tests {
    use super::parse_program;
    use crate::lexer::lex;

    fn parse_codes(src: &str) -> Vec<&'static str> {
        let mut diags = Vec::new();
        let toks = lex(src, &mut diags);
        let _ = parse_program(&toks, &mut diags);
        diags.into_iter().map(|d| d.code).collect()
    }

    #[test]
    fn extra_tokens_after_statement_report_lx0336() {
        for src in [
            "fn main() { let s = 1 2 3; println(s) }",
            "fn main() {\n    let s = 1 2 3\n    println(s)\n}",
            "fn main() {\n    1 2 3\n}",
            "fn main() {\n    let q = 1 `a`;\n    println(q)\n}",
            "fn main() {\n    let q = \"a\" `b``c`;\n    println(q)\n}",
            "fn main() {\n    let c = true\n    if c { println(1) } println(2)\n}",
        ] {
            let got = parse_codes(src);
            assert!(got.contains(&"LX0336"), "{src}\n实际：{got:?}");
        }
    }

    #[test]
    fn as_followed_by_comparison_reports_lx0383() {
        // `x as u32 < 128`：`<` 后跟字面量说明是比较符，报专门诊断并按
        // `(x as u32) < 128` 语义继续解析（只出一条诊断）
        for src in [
            "fn f(x: i32) { let y = x as u32 < 128 }",
            "fn g(x: i32) { let y = x as i64 < -1 }",
        ] {
            let got = parse_codes(src);
            assert!(got.contains(&"LX0383"), "{src}\n实际：{got:?}");
            assert!(!got.contains(&"LX1006"), "{src} 不应级联：{got:?}");
        }
        // 正常泛型 cast 与加括号形态不受影响
        for src in [
            "fn f(x: i32) { let y = x as i32 }",
            "fn g(x: i32) { let y = (x as u32) < 128 }",
            "fn h(x: i32) { let y = x as Vec<i32> }",
        ] {
            let got = parse_codes(src);
            assert!(!got.contains(&"LX0383"), "{src}\n实际：{got:?}");
        }
    }

    #[test]
    fn rust_style_arrow_return_reports_lx0382() {
        // lx 返回类型用 `:`；误写 Rust 式 `->` 时给专门诊断，不级联到函数体
        for src in [
            "fn f(x: i32) -> i32 { x }",
            "fn take(w: Pair<i32>) -> i32 { w.a }",
            "struct S<T> { v: T }\nfn g(s: S<i32>) -> i32 { s.v }",
        ] {
            let got = parse_codes(src);
            assert!(got.contains(&"LX0382"), "{src}\n实际：{got:?}");
            assert!(!got.contains(&"LX1002"), "{src} 不应级联：{got:?}");
        }
        // 正常冒号形态不受影响
        for src in [
            "fn f(x: i32): i32 { x }",
            "fn g() { }",
            "extern fn h(x: i32): i32;",
        ] {
            let got = parse_codes(src);
            assert!(!got.contains(&"LX0382"), "{src}\n实际：{got:?}");
        }
    }

    #[test]
    fn unregistered_dsl_prefix_reports_lx0361() {
        // 未知前缀在词法层也按 DSL sigil 收下，由 `dsl::expand` 报 `LX0361`。
        for src in [
            "fn main() {\n    let q = foo`<a/>`;\n    println(q)\n}",
            "fn main() {\n    let x = 1\n    let q = x`a ${x} b`;\n    println(q)\n}",
            "fn main() {\n    let q = `p${bar`z`}q`;\n    println(q)\n}",
        ] {
            let got = parse_codes(src);
            assert!(got.contains(&"LX0361"), "{src}\n实际：{got:?}");
        }
        // 内建前缀与普通模板、`d` 模板不报 LX0361
        for src in [
            "fn main() {\n    let q = xml`<a/>`;\n    println(q.name)\n}",
            "fn main() {\n    let q = `a ${1}`;\n    println(q)\n}",
            "fn main() {\n    let q = d`a`;\n    println(q)\n}",
            "fn main() {\n    let foo = 1\n    let q = foo `a`;\n    println(foo)\n    println(q)\n}",
        ] {
            let got = parse_codes(src);
            assert!(!got.contains(&"LX0361"), "{src}\n实际：{got:?}");
        }
    }

    #[test]
    fn newline_and_semicolon_still_separate_statements() {
        for src in [
            "fn main() { let s = 1; println(s); }",
            "fn main() {\n    let s = 1\n    println(s)\n}",
            "fn main() {\n    let c = true\n    if c { println(1) }\n    println(2)\n}",
            "fn main() {\n    let c = true\n    if c {\n        println(1)\n    }\n    else { println(2) }\n}",
            "fn main() {\n    let c = true\n    let x = if c { 1 }\n    else { 2 }\n    println(x)\n}",
            "fn main() {\n    let x = {\n        1;\n        2\n    }\n    println(x)\n}",
        ] {
            let got = parse_codes(src);
            assert!(got.is_empty(), "{src}\n实际：{got:?}");
        }
    }

    // ---- P1：错误路径 v2 的 raise 表面语法 ----

    fn parse_prog(src: &str) -> (crate::ast::Program, Vec<&'static str>) {
        let mut diags = Vec::new();
        let toks = lex(src, &mut diags);
        let prog = parse_program(&toks, &mut diags);
        (prog, diags.into_iter().map(|d| d.code).collect())
    }

    #[test]
    fn return_unit_literal_reports_lx1012() {
        for src in [
            "fn f() { return () }",
            "fn f() {\n    return ()\n}",
            "fn f(): () { return (()) }",
            "fn f() { if true { return () } }",
            "fn f() { return (); }",
        ] {
            let got = parse_codes(src);
            assert!(got.contains(&"LX1012"), "{src}\n实际：{got:?}");
            assert!(!got.contains(&"LX1009"), "{src} 不应级联：{got:?}");
        }
        for src in [
            "fn f() { return }",
            "fn f(): () { return }",
            "fn f() { return () => 1 }",
            "fn f() { let u = () }",
            "fn f() { let c = () => 1; return c() }",
        ] {
            let got = parse_codes(src);
            assert!(!got.contains(&"LX1012"), "{src}\n实际：{got:?}");
        }
    }

    #[test]
    fn raise_signatures_parse_cleanly() {
        for src in [
            "fn f(x: i32): i32 raise str {\n    if x < 0 { raise \"neg\" }\n    x\n}",
            "fn f() raise str { raise \"x\" }",
            "fn f(): () raise str { raise \"x\" }",
            "fn f(): i32 raise? { 1 }",
            "struct S { v: i32 }\nimpl S { fn get(&self): i32 raise str { self.v } }",
            "trait T { fn run(&self): i32 raise str; fn stop(&self) raise str; }",
            "fn apply(f: fn(i32): i32 raise str): i32 raise str { f(1) }",
            "fn apply(f: fn(i32) raise str): i32 raise str { 1 }",
            "fn apply(f: fn(i32) raise?): i32 raise? { 1 }",
            "fn main() { let h = (x: i32): i32 raise str => x; let _ = h }",
            "fn main() { let h = (x: i32) raise str => { raise \"x\" }; let _ = h }",
            "fn main() { let x = 1; let y = raise \"bad\"; println(x) }",
        ] {
            let (_, got) = parse_prog(src);
            assert!(got.is_empty(), "{src}\n实际诊断：{got:?}");
        }
    }

    #[test]
    fn raise_expression_ast_and_precedence() {
        // `raise a or b`：raise 最低优先级前缀 → raise 的 Child Expression 是 OrElse
        let (prog, got) = parse_prog("fn f() raise str { let x = raise a or b; x }");
        assert!(got.is_empty(), "{got:?}");
        let crate::ast::Item::Fn(f) = &prog.items[0] else {
            panic!("expected fn");
        };
        let body = f.body.as_ref().unwrap();
        let crate::ast::StmtKind::Let { init, .. } = &body.stmts[0].kind else {
            panic!("expected let");
        };
        assert!(
            matches!(init.kind, crate::ast::ExprKind::Raise(_)),
            "raise 应该包住整个 `a or b`：{:?}",
            init.kind
        );
    }

    #[test]
    fn raise_missing_type_or_operand_reports_lx0350() {
        for src in [
            "fn f(): i32 raise { 1 }",
            "fn f() raise { }",
            "fn f(): i32 raise? raise str { 1 }",
            "fn f() raise str raise? { 1 }",
        ] {
            let (_, got) = parse_prog(src);
            if src.contains("raise? raise") || src.contains("raise str raise?") {
                assert!(got.contains(&"LX0353"), "{src}\n实际：{got:?}");
            } else {
                assert!(got.contains(&"LX0350"), "{src}\n实际：{got:?}");
            }
        }
        for src in [
            "fn main() { raise }",
            "fn main() { raise; }",
            "fn main() { let x = raise?; }",
            "fn main() { if true { raise } else { 1 } }",
        ] {
            let (_, got) = parse_prog(src);
            assert!(got.contains(&"LX0350"), "{src}\n实际：{got:?}");
        }
    }
}
