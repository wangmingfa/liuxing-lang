//! `lx lsp`：编辑器语言服务（LSP 3.3 最小子集，stdio + JSON-RPC 2.0）。
//!
//! 能力：full-sync 文档管理、词法/语法/语义诊断实时推送、hover、
//! 顶层符号（函数/结构体/枚举/变体/方法/常量）跳转与 documentSymbol。
//! 手写 JSON 层保持 lx 零依赖；分发逻辑与 IO 分离以便单测。

use crate::ast::{EnumDecl, ImplBlock, Item, StructDecl, TraitDecl};
use crate::diagnostics::{Diag, Span};
use crate::lexer::{lex, Tok, Token};
use crate::parser::parse_program;

// ---------------------------------------------------------------------------
// 极简 JSON（够协议用：null / bool / 数字(原样保留) / 字符串 / 数组 / 对象）
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub enum Json {
    Null,
    Bool(bool),
    Num(String),
    Str(String),
    Arr(Vec<Json>),
    Obj(Vec<(String, Json)>),
}

impl Json {
    pub fn get(&self, key: &str) -> Option<&Json> {
        match self {
            Json::Obj(kv) => kv.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Json::Str(s) => Some(s),
            _ => None,
        }
    }
    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Json::Num(n) => n.parse().ok(),
            _ => None,
        }
    }
    pub fn member(&self, key: &str) -> Option<&Json> {
        self.get(key)
    }
    /// 快速构造 {key: value} 对象
    pub fn obj(pairs: Vec<(&str, Json)>) -> Json {
        Json::Obj(pairs.into_iter().map(|(k, v)| (k.to_string(), v)).collect())
    }
    pub fn str(s: impl Into<String>) -> Json {
        Json::Str(s.into())
    }
    pub fn num(n: impl std::fmt::Display) -> Json {
        Json::Num(n.to_string())
    }

    pub fn dump(&self, out: &mut String) {
        match self {
            Json::Null => out.push_str("null"),
            Json::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
            Json::Num(n) => out.push_str(n),
            Json::Str(s) => escape_json(s, out),
            Json::Arr(xs) => {
                out.push('[');
                for (i, x) in xs.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    x.dump(out);
                }
                out.push(']');
            }
            Json::Obj(kv) => {
                out.push('{');
                for (i, (k, v)) in kv.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    escape_json(k, out);
                    out.push(':');
                    v.dump(out);
                }
                out.push('}');
            }
        }
    }

    pub fn to_string(&self) -> String {
        let mut s = String::new();
        self.dump(&mut s);
        s
    }
}

fn escape_json(s: &str, out: &mut String) {
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                out.push_str(&format!("\\u{:04x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

struct JsonParser<'a> {
    b: &'a [u8],
    i: usize,
}

pub fn json_parse(s: &str) -> Result<Json, String> {
    let mut p = JsonParser {
        b: s.as_bytes(),
        i: 0,
    };
    p.ws();
    let v = p.value()?;
    p.ws();
    if p.i != p.b.len() {
        return Err(format!("JSON 尾部有残留（位置 {}）", p.i));
    }
    Ok(v)
}

impl<'a> JsonParser<'a> {
    fn ws(&mut self) {
        while self.i < self.b.len() && matches!(self.b[self.i], b' ' | b'\t' | b'\r' | b'\n') {
            self.i += 1;
        }
    }
    fn peek(&self) -> Option<u8> {
        self.b.get(self.i).copied()
    }
    fn eat(&mut self, c: u8) -> Result<(), String> {
        if self.peek() == Some(c) {
            self.i += 1;
            Ok(())
        } else {
            Err(format!("期望 `{}`，实际 {:?}", c as char, self.peek()))
        }
    }
    fn value(&mut self) -> Result<Json, String> {
        match self.peek() {
            Some(b'{') => self.object(),
            Some(b'[') => self.array(),
            Some(b'"') => Ok(Json::Str(self.string()?)),
            Some(b't') => self.lit("true", Json::Bool(true)),
            Some(b'f') => self.lit("false", Json::Bool(false)),
            Some(b'n') => self.lit("null", Json::Null),
            Some(c) if c == b'-' || c.is_ascii_digit() => self.number(),
            _ => Err("不是合法的 JSON 值".to_string()),
        }
    }
    fn lit(&mut self, word: &str, v: Json) -> Result<Json, String> {
        if self.b[self.i..].starts_with(word.as_bytes()) {
            self.i += word.len();
            Ok(v)
        } else {
            Err(format!("期望 `{word}`"))
        }
    }
    fn number(&mut self) -> Result<Json, String> {
        let start = self.i;
        if self.peek() == Some(b'-') {
            self.i += 1;
        }
        while self.i < self.b.len()
            && (self.b[self.i].is_ascii_digit()
                || matches!(self.b[self.i], b'.' | b'e' | b'E' | b'+' | b'-'))
        {
            self.i += 1;
        }
        Ok(Json::Num(
            String::from_utf8_lossy(&self.b[start..self.i]).into_owned(),
        ))
    }
    fn string(&mut self) -> Result<String, String> {
        self.eat(b'"')?;
        let mut s = String::new();
        loop {
            let c = self.peek().ok_or_else(|| "字符串未闭合".to_string())?;
            self.i += 1;
            match c {
                b'"' => return Ok(s),
                b'\\' => {
                    let e = self.peek().ok_or_else(|| "转义未闭合".to_string())?;
                    self.i += 1;
                    match e {
                        b'"' => s.push('"'),
                        b'\\' => s.push('\\'),
                        b'/' => s.push('/'),
                        b'n' => s.push('\n'),
                        b'r' => s.push('\r'),
                        b't' => s.push('\t'),
                        b'b' => s.push('\u{8}'),
                        b'f' => s.push('\u{c}'),
                        b'u' => {
                            let hi = self.hex4()?;
                            if (0xD800..0xDC00).contains(&hi) {
                                // 代理对
                                if self.peek() == Some(b'\\')
                                    && self.b.get(self.i + 1) == Some(&b'u')
                                {
                                    self.i += 2;
                                    let lo = self.hex4()?;
                                    if (0xDC00..0xE000).contains(&lo) {
                                        let cp =
                                            0x10000 + ((hi - 0xD800) << 10) + (lo - 0xDC00);
                                        if let Some(c) = char::from_u32(cp) {
                                            s.push(c);
                                        }
                                        continue;
                                    }
                                }
                                s.push('\u{fffd}');
                            } else if let Some(c) = char::from_u32(hi) {
                                s.push(c);
                            } else {
                                s.push('\u{fffd}');
                            }
                        }
                        _ => return Err("未知转义".to_string()),
                    }
                }
                _ => {
                    // UTF-8 多字节：把首个字节连同后续 continuation 一起取
                    let start = self.i - 1;
                    let len = utf8_len(c);
                    self.i = self.i + len.saturating_sub(1).min(self.b.len() - self.i);
                    if let Ok(t) = std::str::from_utf8(&self.b[start..self.i]) {
                        s.push_str(t);
                    } else {
                        return Err("字符串里有非法 UTF-8".to_string());
                    }
                }
            }
        }
    }
    fn hex4(&mut self) -> Result<u32, String> {
        if self.i + 4 > self.b.len() {
            return Err("\\u 不完整".to_string());
        }
        let t = std::str::from_utf8(&self.b[self.i..self.i + 4]).map_err(|e| e.to_string())?;
        self.i += 4;
        u32::from_str_radix(t, 16).map_err(|e| e.to_string())
    }
    fn array(&mut self) -> Result<Json, String> {
        self.eat(b'[')?;
        let mut xs = Vec::new();
        self.ws();
        if self.peek() == Some(b']') {
            self.i += 1;
            return Ok(Json::Arr(xs));
        }
        loop {
            self.ws();
            xs.push(self.value()?);
            self.ws();
            match self.peek() {
                Some(b',') => self.i += 1,
                Some(b']') => {
                    self.i += 1;
                    return Ok(Json::Arr(xs));
                }
                _ => return Err("数组缺 `,` 或 `]`".to_string()),
            }
        }
    }
    fn object(&mut self) -> Result<Json, String> {
        self.eat(b'{')?;
        let mut kv = Vec::new();
        self.ws();
        if self.peek() == Some(b'}') {
            self.i += 1;
            return Ok(Json::Obj(kv));
        }
        loop {
            self.ws();
            let k = self.string()?;
            self.ws();
            self.eat(b':')?;
            self.ws();
            let v = self.value()?;
            kv.push((k, v));
            self.ws();
            match self.peek() {
                Some(b',') => self.i += 1,
                Some(b'}') => {
                    self.i += 1;
                    return Ok(Json::Obj(kv));
                }
                _ => return Err("对象缺 `,` 或 `}`".to_string()),
            }
        }
    }
}

fn utf8_len(first: u8) -> usize {
    if first < 0x80 {
        1
    } else if first >> 5 == 0b110 {
        2
    } else if first >> 4 == 0b1110 {
        3
    } else {
        4
    }
}

// ---------------------------------------------------------------------------
// 位置换算：LSP 用 (0 基行号, UTF-16 列)，lx 内部用字节偏移
// ---------------------------------------------------------------------------

fn line_starts(src: &str) -> Vec<usize> {
    let mut v = vec![0usize];
    for (i, b) in src.bytes().enumerate() {
        if b == b'\n' {
            v.push(i + 1);
        }
    }
    v
}

/// 字节偏移 → (0 基行, UTF-16 列)
pub fn lsp_pos_of(src: &str, starts: &[usize], off: usize) -> (u32, u32) {
    let off = off.min(src.len());
    let line = match starts.binary_search(&off) {
        Ok(i) => i,
        Err(i) => i - 1,
    };
    let ls = starts[line];
    let col = src[ls..off].chars().map(|c| c.len_utf16() as u32).sum();
    (line as u32, col)
}

/// (0 基行, UTF-16 列) → 字节偏移
pub fn byte_of_lsp(src: &str, starts: &[usize], line: u32, col: u32) -> usize {
    let li = (line as usize).min(starts.len() - 1);
    let ls = starts[li];
    let end = if li + 1 < starts.len() {
        starts[li + 1] - 1
    } else {
        src.len()
    };
    let mut used = 0u32;
    for (i, c) in src[ls..end].char_indices() {
        if used >= col {
            return ls + i;
        }
        used += c.len_utf16() as u32;
    }
    end.min(ls + src[ls..end].len())
}

fn range_json(src: &str, starts: &[usize], sp: Span) -> Json {
    let (sl, sc) = lsp_pos_of(src, starts, sp.start);
    let (el, ec) = lsp_pos_of(src, starts, sp.end);
    Json::obj(vec![(
        "range",
        Json::obj(vec![
            ("start", Json::obj(vec![("line", Json::num(sl)), ("character", Json::num(sc))])),
            ("end", Json::obj(vec![("line", Json::num(el)), ("character", Json::num(ec))])),
        ]),
    )])
}

// ---------------------------------------------------------------------------
// 文档分析：诊断 + 符号表
// ---------------------------------------------------------------------------

const SK_METHOD: i64 = 6;
const SK_FUNCTION: i64 = 12;
const SK_VARIABLE: i64 = 13;
const SK_CONSTANT: i64 = 14;
const SK_STRUCT: i64 = 23;
const SK_ENUM: i64 = 24;
const SK_ENUM_MEMBER: i64 = 22;
const SK_INTERFACE: i64 = 11;

#[derive(Debug, Clone)]
pub struct Symbol {
    pub name: String,
    pub kind: i64,
    pub detail: String,
    /// 名字自身的 span（选择范围）
    pub name_span: Span,
    /// 整个声明的 span
    pub full_span: Span,
    pub children: Vec<Symbol>,
}

pub struct Doc {
    pub text: String,
    pub version: i64,
    pub diags: Vec<Diag>,
    pub syms: Vec<Symbol>,
    /// 词法 token 流（悬停/跳转按位置取词用）
    pub idents: Vec<(String, Span)>,
    pub starts: Vec<usize>,
}

/// 从 token 流里找 `span` 起点之后第一个叫 `name` 的标识符（即声明处名字）
fn find_name(tokens: &[Token], span: Span, name: &str) -> Span {
    for t in tokens {
        if t.span.start >= span.start
            && t.span.end <= span.end
            && matches!(&t.tok, Tok::Ident(s) if s == name)
        {
            return t.span;
        }
    }
    span
}

/// 取声明头部文本：从 span 起到第一个 `{` 为止（去空白）
fn head_snippet(src: &str, span: Span) -> String {
    let body = &src[span.start.min(src.len())..span.end.min(src.len())];
    let cut = body.find('{').unwrap_or(body.len());
    let head = body[..cut].trim_end();
    // 头部太长（比如跨行的泛型参数）就截断到第一个换行
    match head.find('\n') {
        Some(i) if head.len() - i > 60 => format!("{} …", head[..i].trim_end()),
        _ => head.to_string(),
    }
}

pub fn analyze(src: &str) -> Doc {
    let mut diags = Vec::new();
    let tokens = lex(src, &mut diags);
    let prog = parse_program(&tokens, &mut diags);
    diags.extend(crate::sema::check(&prog));
    let idents: Vec<(String, Span)> = tokens
        .iter()
        .filter_map(|t| match &t.tok {
            Tok::Ident(s) => Some((s.clone(), t.span)),
            _ => None,
        })
        .collect();
    let syms = scan_symbols(src, &tokens);
    Doc {
        text: src.to_string(),
        version: 0,
        diags,
        syms,
        idents,
        starts: line_starts(src),
    }
}

struct Scan<'a> {
    src: &'a str,
    toks: &'a [Token],
    /// 花括号深度栈：进入 impl/trait 体时压入其起始深度
    ctx: Vec<(usize, String, i64)>,
}

fn line_bounds(src: &str, off: usize) -> (usize, usize) {
    let start = src[..off].rfind('\n').map(|i| i + 1).unwrap_or(0);
    let end = src[start..]
        .find('\n')
        .map(|i| start + i)
        .unwrap_or(src.len());
    (start, end)
}

impl<'a> Scan<'a> {
    fn head(&self, line_start: usize, cut_byte: usize) -> String {
        let (ls, le) = line_bounds(self.src, line_start);
        let up = cut_byte.min(le).max(ls);
        let h = self.src[ls..up].trim();
        let h = h.trim_end_matches('{').trim_end().to_string();
        h
    }
}

fn ident_at<'a>(toks: &'a [Token], i: usize) -> Option<&'a str> {
    match toks.get(i).map(|t| &t.tok) {
        Some(Tok::Ident(s)) => Some(s.as_str()),
        _ => None,
    }
}

/// 找 `open`（`{` 下标）对应的 `}` token 下标；未闭合返回末位
fn brace_end(toks: &[Token], open: usize) -> usize {
    let mut depth = 0i32;
    for (i, t) in toks.iter().enumerate().skip(open) {
        match t.tok {
            Tok::LBrace => depth += 1,
            Tok::RBrace => {
                depth -= 1;
                if depth == 0 {
                    return i;
                }
            }
            _ => {}
        }
    }
    toks.len().saturating_sub(1)
}

pub fn scan_symbols(src: &str, toks: &[Token]) -> Vec<Symbol> {
    let mut syms: Vec<Symbol> = Vec::new();
    let mut i = 0usize;
    let mut method_ctx: Option<String> = None;
    let mut impl_end = usize::MAX;
    while i < toks.len() {
        let t = &toks[i];
        // 离开 impl/trait 体
        if i > impl_end {
            method_ctx = None;
            impl_end = usize::MAX;
        }
        match &t.tok {
            Tok::Struct | Tok::Enum | Tok::Trait => {
                let Some(name) = ident_at(toks, i + 1) else {
                    i += 1;
                    continue;
                };
                let ns = toks[i + 1].span;
                let brace = (i + 2)..toks.len();
                let open = brace.clone().find(|k| matches!(toks[*k].tok, Tok::LBrace));
                let close = open.map(|o| brace_end(toks, o)).unwrap_or(toks.len() - 1);
                let full = Span::new(t.span.start, toks[close].span.end);
                let cut = open
                    .map(|o| toks[o].span.start)
                    .unwrap_or_else(|| line_bounds(src, t.span.start).1);
                let head = Scan { src, toks, ctx: vec![] }.head(t.span.start, cut);
                let kind = match t.tok {
                    Tok::Struct => SK_STRUCT,
                    Tok::Enum => SK_ENUM,
                    _ => SK_INTERFACE,
                };
                let mut children = Vec::new();
                if matches!(t.tok, Tok::Enum) {
                    // 变体：`{` 或 `,` 之后的 Ident，且后面不是 `:`
                    let mut k = open.unwrap() + 1;
                    let stop = close;
                    let mut prev_comma = true;
                    while k < stop {
                        let tk = &toks[k].tok;
                        match tk {
                            Tok::Comma => prev_comma = true,
                            Tok::Ident(vn) if prev_comma => {
                                let is_field = matches!(toks.get(k + 1).map(|x| &x.tok), Some(Tok::Colon));
                                if !is_field {
                                    children.push(Symbol {
                                        name: vn.clone(),
                                        kind: SK_ENUM_MEMBER,
                                        detail: format!("{name}::{vn}"),
                                        name_span: toks[k].span,
                                        full_span: toks[k].span,
                                        children: Vec::new(),
                                    });
                                }
                                prev_comma = false;
                            }
                            Tok::Ident(_) => prev_comma = false,
                            _ => {}
                        }
                        k += 1;
                    }
                }
                if matches!(t.tok, Tok::Trait) {
                    method_ctx = Some(format!("trait {name}"));
                    impl_end = close;
                }
                syms.push(Symbol {
                    name: name.to_string(),
                    kind,
                    detail: head,
                    name_span: ns,
                    full_span: full,
                    children,
                });
                i += 2;
                continue;
            }
            Tok::Impl => {
                // impl Target / impl Tr for Target
                let mut k = i + 1;
                let mut target = String::new();
                while k < toks.len() && !matches!(toks[k].tok, Tok::LBrace) {
                    if let Tok::Ident(w) = &toks[k].tok {
                        target = w.clone();
                    }
                    k += 1;
                }
                if k + 1 < toks.len() {
                    // `for` 后还有类型：取最后一个 Ident
                    let mut j = k;
                    while j < toks.len() && !matches!(toks[j].tok, Tok::LBrace) {
                        if let Tok::Ident(w) = &toks[j].tok {
                            target = w.clone();
                        }
                        j += 1;
                    }
                }
                let open = (i..toks.len()).find(|k| matches!(toks[*k].tok, Tok::LBrace));
                let close = open.map(|o| brace_end(toks, o)).unwrap_or(toks.len() - 1);
                method_ctx = Some(format!("impl {target}"));
                impl_end = close;
                i += 1;
                continue;
            }
            Tok::Fn => {
                let Some(name) = ident_at(toks, i + 1) else {
                    i += 1;
                    continue;
                };
                let ns = toks[i + 1].span;
                // 行首（或 pub/行首缩进后）才算声明；同时判断是否在 impl/trait 体内
                let line_start = src[..t.span.start].rfind('\n').map(|x| x + 1).unwrap_or(0);
                let prefix = src[line_start..t.span.start].trim();
                let is_decl = prefix.is_empty() || prefix == "pub";
                if !is_decl {
                    i += 1;
                    continue;
                }
                // 头部文本：到本行第一个 `{`
                let (ls, le) = line_bounds(src, t.span.start);
                let body_open = (i + 2)..toks.len();
                let open = body_open.clone().find(|k| matches!(toks[*k].tok, Tok::LBrace));
                let head_end = open
                    .map(|o| toks[o].span.start)
                    .unwrap_or(le);
                let head = src[ls..head_end.min(le)].trim().trim_end_matches('{').trim_end().to_string();
                let kind = if method_ctx.is_some() { SK_METHOD } else { SK_FUNCTION };
                let _ = name;
                syms.push(Symbol {
                    name: name.to_string(),
                    kind,
                    detail: match &method_ctx {
                        Some(ctx) => format!("{ctx}\n{head}"),
                        None => head,
                    },
                    name_span: ns,
                    full_span: Span::new(t.span.start, open.map(|o| toks[brace_end(toks, o)].span.end).unwrap_or(le)),
                    children: Vec::new(),
                });
                i += 2;
                continue;
            }
            Tok::Const | Tok::Let => {
                // 仅顶层（第 0 列）
                let line_start = src[..t.span.start].rfind('\n').map(|x| x + 1).unwrap_or(0);
                let prefix = src[line_start..t.span.start].trim();
                let is_decl = prefix.is_empty()
                    || prefix == "pub"
                    || prefix == "mut"
                    || prefix == "pub mut"
                    || prefix == "mut pub";
                let next_name = |k: usize| -> Option<(String, Span)> {
                    let mut m = k;
                    while m < toks.len() && !matches!(toks[m].tok, Tok::Eq | Tok::Colon) {
                        if let Tok::Ident(n) = &toks[m].tok {
                            return Some((n.clone(), toks[m].span));
                        }
                        m += 1;
                    }
                    None
                };
                let Some((name, ns)) = (is_decl && matches!(t.tok, Tok::Const | Tok::Let)).then(|| next_name(i + 1)).flatten() else {
                    i += 1;
                    continue;
                };
                let (ls, le) = line_bounds(src, t.span.start);
                let eq = (i + 1)..toks.len();
                let cut = eq
                    .clone()
                    .find(|k| matches!(toks[*k].tok, Tok::Eq))
                    .map(|k| toks[k].span.start)
                    .unwrap_or(le)
                    .min(le);
                syms.push(Symbol {
                    name,
                    kind: if matches!(t.tok, Tok::Const) { SK_CONSTANT } else { SK_VARIABLE },
                    detail: src[ls..cut].trim().to_string(),
                    name_span: ns,
                    full_span: Span::new(t.span.start, le),
                    children: Vec::new(),
                });
                i += 2;
                continue;
            }
            _ => {}
        }
        i += 1;
    }
    syms
}

// ---------------------------------------------------------------------------
// 服务器
// ---------------------------------------------------------------------------

pub struct Reply {
    pub response: Option<Json>,
    pub error: Option<(i64, String)>,
    pub notify: Vec<(String, Json)>,
    /// 请求 id；None 表示这是通知（不应答）
    pub id: Option<Json>,
}

impl Reply {
    fn none() -> Reply {
        Reply {
            response: None,
            error: None,
            notify: Vec::new(),
            id: None,
        }
    }
    fn ok(result: Json) -> Reply {
        Reply {
            response: Some(result),
            error: None,
            notify: Vec::new(),
            id: None,
        }
    }
    /// 完整封装（响应优先、随后是通知），供 serve 写出
    pub fn frames(&self) -> Vec<Json> {
        let mut out = Vec::new();
        if let Some(id) = &self.id {
            let mut kv = vec![
                ("jsonrpc".to_string(), Json::str("2.0")),
                ("id".to_string(), id.clone()),
            ];
            if let Some((code, msg)) = &self.error {
                kv.push((
                    "error".to_string(),
                    Json::obj(vec![("code", Json::num(*code)), ("message", Json::str(msg.clone()))]),
                ));
            } else {
                kv.push((
                    "result".to_string(),
                    self.response.clone().unwrap_or(Json::Null),
                ));
            }
            out.push(Json::Obj(kv));
        }
        for (method, params) in &self.notify {
            out.push(Json::obj(vec![
                ("jsonrpc", Json::str("2.0")),
                ("method", Json::str(method.clone())),
                ("params", params.clone()),
            ]));
        }
        out
    }
}

pub struct Server {
    pub docs: std::collections::HashMap<String, Doc>,
    shutdown: bool,
}

impl Server {
    pub fn new() -> Server {
        Server {
            docs: std::collections::HashMap::new(),
            shutdown: false,
        }
    }

    /// 处理一条已解析的 JSON-RPC 消息
    pub fn handle(&mut self, msg: &Json) -> Reply {
        let id = msg.get("id").cloned();
        let Some(method) = msg.get("method").and_then(|m| m.as_str()).map(str::to_string) else {
            // 客户端发来的响应（如 window/showMessageRequest），忽略
            return Reply::none();
        };
        let params = msg.get("params").cloned().unwrap_or(Json::Null);
        let mut reply = match method.as_str() {
            "initialize" => self.on_initialize(),
            "initialized" | "textDocument/didSave" | "workspace/didChangeConfiguration" => {
                Reply::none()
            }
            "shutdown" => {
                self.shutdown = true;
                Reply::ok(Json::Null)
            }
            "exit" => Reply::none(),
            "textDocument/didOpen" => self.on_open(&params),
            "textDocument/didChange" => self.on_change(&params),
            "textDocument/didClose" => self.on_close(&params),
            "textDocument/hover" => self.on_hover(&params),
            "textDocument/definition" => self.on_definition(&params),
            "textDocument/documentSymbol" => self.on_document_symbol(&params),
            other => {
                if id.is_some() {
                    Reply {
                        response: None,
                        error: Some((-32601, format!("方法未实现：{other}"))),
                        notify: Vec::new(),
                        id: None,
                    }
                } else {
                    Reply::none()
                }
            }
        };
        match &id {
            Some(i) => reply.id = Some(i.clone()),
            None => reply.error = None, // 通知出错只能静默
        }
        reply
    }

    fn on_initialize(&self) -> Reply {
        Reply::ok(Json::obj(vec![
            (
                "capabilities",
                Json::obj(vec![
                    ("textDocumentSync", Json::num(1i64)), // full
                    ("hoverProvider", Json::Bool(true)),
                    ("definitionProvider", Json::Bool(true)),
                    ("documentSymbolProvider", Json::Bool(true)),
                ]),
            ),
            (
                "serverInfo",
                Json::obj(vec![
                    ("name", Json::str("lx")),
                    ("version", Json::str(env!("CARGO_PKG_VERSION"))),
                ]),
            ),
        ]))
    }

    fn refresh(&mut self, uri: &str, text: String, version: i64) -> Vec<(String, Json)> {
        let doc = analyze(&text);
        let diags = publish_diagnostics(uri, version, &doc);
        self.docs.insert(uri.to_string(), doc);
        vec![("textDocument/publishDiagnostics".to_string(), diags)]
    }

    fn on_open(&mut self, params: &Json) -> Reply {
        let td = params.get("textDocument");
        let uri = td.and_then(|t| t.get("uri")).and_then(|u| u.as_str()).unwrap_or("");
        let text = td
            .and_then(|t| t.get("text"))
            .and_then(|u| u.as_str())
            .unwrap_or("")
            .to_string();
        let version = td
            .and_then(|t| t.get("version"))
            .and_then(|v| v.as_i64())
            .unwrap_or(0);
        Reply {
            response: None,
            error: None,
            notify: self.refresh(uri, text, version),
            id: None,
        }
    }

    fn on_change(&mut self, params: &Json) -> Reply {
        let uri = params
            .get("textDocument")
            .and_then(|t| t.get("uri"))
            .and_then(|u| u.as_str())
            .unwrap_or("");
        let version = params
            .get("textDocument")
            .and_then(|t| t.get("version"))
            .and_then(|v| v.as_i64())
            .unwrap_or(0);
        // full sync：取最后一个带 text 的 change
        let text = params
            .get("contentChanges")
            .and_then(|c| match c {
                Json::Arr(xs) => xs.iter().rev().find_map(|x| x.get("text").and_then(|t| t.as_str()).map(str::to_string)),
                _ => None,
            });
        let mut r = Reply::none();
        if let Some(t) = text {
            r.notify = self.refresh(uri, t, version);
        }
        r
    }

    fn on_close(&mut self, params: &Json) -> Reply {
        let uri = params
            .get("textDocument")
            .and_then(|t| t.get("uri"))
            .and_then(|u| u.as_str())
            .unwrap_or("")
            .to_string();
        self.docs.remove(&uri);
        Reply {
            response: None,
            error: None,
            id: None,
            notify: vec![(
                "textDocument/publishDiagnostics".to_string(),
                Json::obj(vec![
                    ("uri", Json::str(uri)),
                    ("diagnostics", Json::Arr(Vec::new())),
                ]),
            )],
        }
    }

    fn find_sym<'s>(doc: &'s Doc, name: &str) -> Option<&'s Symbol> {
        for s in &doc.syms {
            if s.name == name {
                return Some(s);
            }
            for c in &s.children {
                if c.name == name {
                    return Some(c);
                }
            }
        }
        None
    }

    fn on_hover(&self, params: &Json) -> Reply {
        let (uri, line, col) = match pos_params(params) {
            Some(v) => v,
            None => return Reply::ok(Json::Null),
        };
        let Some(doc) = self.docs.get(&uri) else {
            return Reply::ok(Json::Null);
        };
        let off = byte_of_lsp(&doc.text, &doc.starts, line, col);
        let name = word_in(&doc.idents, off);
        let Some(name) = name else {
            return Reply::ok(Json::Null);
        };
        let Some(sym) = Self::find_sym(doc, &name) else {
            return Reply::ok(Json::Null);
        };
        let text = format!("```lx\n{}\n```", sym.detail);
        Reply::ok(Json::obj(vec![
            (
                "contents",
                Json::obj(vec![
                    ("kind", Json::str("markdown")),
                    ("value", Json::str(text)),
                ]),
            ),
            (
                "range",
                range_json(&doc.text, &doc.starts, sym.name_span).get("range").cloned().unwrap_or(Json::Null),
            ),
        ]))
    }

    fn on_definition(&self, params: &Json) -> Reply {
        let (uri, line, col) = match pos_params(params) {
            Some(v) => v,
            None => return Reply::ok(Json::Null),
        };
        let Some(doc) = self.docs.get(&uri) else {
            return Reply::ok(Json::Null);
        };
        let off = byte_of_lsp(&doc.text, &doc.starts, line, col);
        let Some(name) = word_in(&doc.idents, off) else {
            return Reply::ok(Json::Null);
        };
        let Some(sym) = Self::find_sym(doc, &name) else {
            return Reply::ok(Json::Null);
        };
        let mut r = range_json(&doc.text, &doc.starts, sym.name_span);
        if let Json::Obj(kv) = &mut r {
            kv.insert(0, ("uri".to_string(), Json::str(uri)));
        }
        Reply::ok(Json::Arr(vec![r]))
    }

    fn on_document_symbol(&self, params: &Json) -> Reply {
        let uri = params
            .get("textDocument")
            .and_then(|t| t.get("uri"))
            .and_then(|u| u.as_str())
            .unwrap_or("");
        let Some(doc) = self.docs.get(uri) else {
            return Reply::ok(Json::Arr(Vec::new()));
        };
        let mut out = Vec::new();
        for s in &doc.syms {
            out.push(sym_json(doc, s));
        }
        Reply::ok(Json::Arr(out))
    }

    pub fn wants_exit(&self) -> bool {
        self.shutdown
    }
}

fn sym_json(doc: &Doc, s: &Symbol) -> Json {
    let (fs, cs) = lsp_pos_of(&doc.text, &doc.starts, s.full_span.start);
    let (fe, ce) = lsp_pos_of(&doc.text, &doc.starts, s.full_span.end);
    let (ns, nc) = lsp_pos_of(&doc.text, &doc.starts, s.name_span.start);
    let (ne, ec) = lsp_pos_of(&doc.text, &doc.starts, s.name_span.end);
    let children: Vec<Json> = s.children.iter().map(|c| sym_json(doc, c)).collect();
    Json::obj(vec![
        ("name", Json::str(s.name.clone())),
        ("kind", Json::num(s.kind)),
        ("detail", Json::str(s.detail.clone())),
        (
            "range",
            Json::obj(vec![
                ("start", Json::obj(vec![("line", Json::num(fs)), ("character", Json::num(cs))])),
                ("end", Json::obj(vec![("line", Json::num(fe)), ("character", Json::num(ce))])),
            ]),
        ),
        (
            "selectionRange",
            Json::obj(vec![
                ("start", Json::obj(vec![("line", Json::num(ns)), ("character", Json::num(nc))])),
                ("end", Json::obj(vec![("line", Json::num(ne)), ("character", Json::num(ec))])),
            ]),
        ),
        ("children", Json::Arr(children)),
    ])
}

fn word_in(idents: &[(String, Span)], off: usize) -> Option<String> {
    idents
        .iter()
        .find(|(_, sp)| off >= sp.start && off < sp.end)
        .or_else(|| {
            idents
                .iter()
                .find(|(_, sp)| off > sp.start && off <= sp.end)
        })
        .map(|(n, _)| n.clone())
}

fn pos_params(params: &Json) -> Option<(String, u32, u32)> {
    let uri = params
        .get("textDocument")?
        .get("uri")?
        .as_str()?
        .to_string();
    let pos = params.get("position")?;
    let line = pos.get("line")?.as_i64()? as u32;
    let col = pos.get("character")?.as_i64()? as u32;
    Some((uri, line, col))
}

fn publish_diagnostics(uri: &str, version: i64, doc: &Doc) -> Json {
    let items: Vec<Json> = doc
        .diags
        .iter()
        .map(|d| {
            let (sl, sc) = lsp_pos_of(&doc.text, &doc.starts, d.span.start);
            let (el, ec) = lsp_pos_of(&doc.text, &doc.starts, d.span.end);
            Json::obj(vec![
                (
                    "range",
                    Json::obj(vec![
                        (
                            "start",
                            Json::obj(vec![
                                ("line", Json::num(sl)),
                                ("character", Json::num(sc)),
                            ]),
                        ),
                        (
                            "end",
                            Json::obj(vec![("line", Json::num(el)), ("character", Json::num(ec))]),
                        ),
                    ]),
                ),
                ("severity", Json::num(1i64)),
                ("code", Json::str(d.code)),
                ("source", Json::str("lx")),
                ("message", Json::str(d.msg.clone())),
            ])
        })
        .collect();
    Json::obj(vec![
        ("uri", Json::str(uri)),
        ("version", Json::num(version)),
        ("diagnostics", Json::Arr(items)),
    ])
}

// ---------------------------------------------------------------------------
// stdio 循环
// ---------------------------------------------------------------------------

fn read_msg<R: std::io::BufRead>(r: &mut R) -> Option<String> {
    let mut len: Option<usize> = None;
    let mut line = String::new();
    loop {
        line.clear();
        match r.read_line(&mut line) {
            Ok(0) => return None,
            Ok(_) => {}
            Err(_) => return None,
        }
        let t = line.trim_end();
        if t.is_empty() {
            break;
        }
        if let Some(v) = t.strip_prefix("Content-Length:").or_else(|| t.strip_prefix("content-length:")) {
            len = v.trim().parse().ok();
        }
    }
    let n = len?;
    let mut buf = vec![0u8; n];
    let mut read = 0usize;
    while read < n {
        match r.read(&mut buf[read..]) {
            Ok(0) => return None,
            Ok(k) => read += k,
            Err(_) => return None,
        }
    }
    Some(String::from_utf8_lossy(&buf).into_owned())
}

pub fn serve() -> u8 {
    use std::io::Write;
    let stdin = std::io::stdin();
    let mut reader = stdin.lock();
    let mut server = Server::new();
    let stdout = std::io::stdout();
    let mut writer = stdout.lock();
    loop {
        let Some(body) = read_msg(&mut reader) else {
            return 0;
        };
        let Ok(msg) = json_parse(&body) else {
            continue;
        };
        let reply = server.handle(&msg);
        for framed in reply.frames() {
            let body = framed.to_string();
            let _ = write!(writer, "Content-Length: {}\r\n\r\n{}", body.len(), body);
            let _ = writer.flush();
        }
        if method_is_exit(&msg) {
            return 0;
        }
    }
}

fn method_is_exit(msg: &Json) -> bool {
    msg.get("method")
        .and_then(|m| m.as_str())
        == Some("exit")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_roundtrip_and_escapes() {
        let src = r#"{"a":[1,-2.5,true,null,"x\u0041\n中\""],"o":{"k":"v"}}"#;
        let v = json_parse(src).expect("parse");
        let back = v.to_string();
        let v2 = json_parse(&back).expect("reparse");
        assert_eq!(v, v2);
        // \u0041 -> A
        match &v {
            Json::Obj(kv) => {
                let arr = kv.iter().find(|(k, _)| k == "a").unwrap();
                if let Json::Arr(xs) = &arr.1 {
                    assert_eq!(xs[4], Json::str("xA\n中\""));
                } else {
                    panic!("数组缺失");
                }
            }
            _ => panic!(),
        }
        // 数字保持原样（id 往返）
        assert_eq!(json_parse(r#"{"id":42}"#).unwrap().get("id").unwrap().to_string(), "42");
    }

    #[test]
    fn utf16_columns_count_bmp_and_astral() {
        let src = "let 名字 = 1\nlet x = 2\n";
        let starts = line_starts(src);
        // 第 2 行第 0 列
        assert_eq!(lsp_pos_of(src, &starts, starts[1] + 4, ), (1, 4));
        // 第 1 行：`let ` 之后是 CJK，每字 1 个 UTF-16 单元；`=` 的字节偏移
        let off = src.find('=').unwrap();
        let (l, c) = lsp_pos_of(src, &starts, off);
        assert_eq!((l, c), (0, 7));
        // 往返
        assert_eq!(byte_of_lsp(src, &starts, 0, 7), off);
        // 表情符号：2 个 UTF-16 单元
        let s2 = "let a = \"\u{1F600}\"\n";
        let src2 = format!("let e = {s2}");
        let st2 = line_starts(&src2);
        let off2 = src2.find(s2.trim_end_matches('\n')).unwrap();
        assert_eq!(lsp_pos_of(&src2, &st2, off2).1, 8);
    }

    #[test]
    fn initialize_advertises_capabilities() {
        let mut srv = Server::new();
        let req = json_parse(r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#).unwrap();
        let rep = srv.handle(&req);
        let resp = rep.response.expect("应有 result");
        let caps = resp.get("capabilities").expect("capabilities");
        assert_eq!(caps.get("hoverProvider"), Some(&Json::Bool(true)));
        assert_eq!(caps.get("textDocumentSync").and_then(|v| v.as_i64()), Some(1));
    }

    fn pos_request(id: i64, method: &str, line: u32, ch: u32) -> Json {
        Json::obj(vec![
            ("jsonrpc", Json::str("2.0")),
            ("id", Json::num(id)),
            ("method", Json::str(method)),
            (
                "params",
                Json::obj(vec![
                    ("textDocument", Json::obj(vec![("uri", Json::str("file:///t.lx"))])),
                    (
                        "position",
                        Json::obj(vec![
                            ("line", Json::num(line)),
                            ("character", Json::num(ch)),
                        ]),
                    ),
                ]),
            ),
        ])
    }

    fn open_src(srv: &mut Server, src: &str) -> Vec<(String, Json)> {
        let params = json_parse(&format!(
            "{{\"textDocument\":{{\"uri\":\"file:///t.lx\",\"version\":1,\"text\":{}}}}}",
            Json::Str(src.to_string()).to_string()
        ))
        .unwrap();
        let req = Json::obj(vec![
            ("jsonrpc", Json::str("2.0")),
            ("method", Json::str("textDocument/didOpen")),
            ("params", params),
        ]);
        srv.handle(&req).notify
    }

    #[test]
    fn didopen_publishes_diagnostics_and_symbols_work() {
        let mut srv = Server::new();
        let src = "struct P { x: i32 }\nfn score(p: P): i32 { p.x }\nfn main() { println(score(P { x: 1 })) }\n";
        let notify = open_src(&mut srv, src);
        // 诊断（应为空：程序合法）
        let (_, params) = &notify[0];
        assert_eq!(params.get("diagnostics").map(|d| match d {
            Json::Arr(xs) => xs.len(),
            _ => usize::MAX,
        }), Some(0));
        // hover `score` 定义行（第 2 行，字符 4）
        let req = pos_request(7, "textDocument/hover", 1, 5);
        let rep = srv.handle(&req);
        let r = rep.response.expect("hover 应有结果");
        let val = r
            .get("contents")
            .and_then(|c| c.get("value"))
            .and_then(|v| v.as_str())
            .expect("contents.value");
        assert!(val.contains("fn score"), "实际：{val}");
        // definition 从 main 里跳 score（第 3 行 `score(` 处）
        let line3 = src.find("score(P").unwrap();
        let ch = {
            let ls = srv.docs["file:///t.lx"].starts[2];
            // 第 3 行内偏移即 character（全 ASCII）
            (line3 - ls) as u32
        };
        let req = pos_request(8, "textDocument/definition", 2, ch);
        let rep = srv.handle(&req);
        let arr = rep.response.expect("definition 结果");
        let item = match &arr {
            Json::Arr(xs) => xs.first().expect("至少一个位置").clone(),
            other => panic!("应为数组：{other:?}"),
        };
        assert_eq!(item.get("uri").and_then(|u| u.as_str()), Some("file:///t.lx"));
        let start = item.get("range").and_then(|r| r.get("start")).expect("range.start");
        // score 定义在第 2 行（0 基 1）
        assert_eq!(start.get("line").and_then(|v| v.as_i64()), Some(1));
        // documentSymbol：score/main/P
        let req = json_parse(
            "{\"jsonrpc\":\"2.0\",\"id\":9,\"method\":\"textDocument/documentSymbol\",\"params\":{\"textDocument\":{\"uri\":\"file:///t.lx\"}}}",
        )
        .unwrap();
        let rep = srv.handle(&req);
        let names: Vec<String> = match rep.response.expect("符号表") {
            Json::Arr(xs) => xs
                .iter()
                .filter_map(|x| x.get("name").and_then(|n| n.as_str()).map(str::to_string))
                .collect(),
            other => panic!("{other:?}"),
        };
        assert!(names.contains(&"score".to_string()) && names.contains(&"P".to_string()), "实际：{names:?}");
    }

    #[test]
    fn enum_variants_and_methods_resolve() {
        let mut srv = Server::new();
        let src = "enum E { A(i32), B }\nstruct S { v: E }\nimpl S {\n    fn get(&self): i32 { 0 }\n}\nfn f(s: S): i32 { s.get() }\n";
        open_src(&mut srv, src);
        // 跳转 `E` 的变体 B（第 1 行 `B`）
        let off = src.rfind(" B ").unwrap();
        let (_, ch) = {
            let d = &srv.docs["file:///t.lx"];
            lsp_pos_of(&d.text, &d.starts, off + 1)
        };
        let req = pos_request(10, "textDocument/definition", 0, ch);
        let rep = srv.handle(&req);
        let arr = rep.response.expect("应有变体位置");
        match &arr {
            Json::Arr(xs) => assert!(!xs.is_empty(), "变体 B 应可跳转"),
            other => panic!("{other:?}"),
        }
        // 方法 get：第 3 行
        let d = &srv.docs["file:///t.lx"];
        let off = d.text.find("fn get").unwrap();
        let (l, c) = lsp_pos_of(&d.text, &d.starts, off + 4);
        let req = pos_request(11, "textDocument/hover", l, c);
        let rep = srv.handle(&req);
        let r = rep.response.expect("hover");
        let val = r.get("contents").and_then(|c| c.get("value")).and_then(|v| v.as_str()).unwrap_or("").to_string();
        assert!(val.contains("impl S"), "方法 hover 应标注 impl S：{val}");
    }

    #[test]
    fn broken_code_reports_diagnostics() {
        let mut srv = Server::new();
        let notify = open_src(&mut srv, "fn main() { let x: i32 = \"s\" }\n");
        let (_, params) = &notify[0];
        let xs = match params.get("diagnostics").expect("diagnostics") {
            Json::Arr(xs) => xs.clone(),
            other => panic!("{other:?}"),
        };
        assert!(!xs.is_empty(), "应有诊断");
        assert!(xs[0].get("code").and_then(|c| c.as_str()).unwrap_or("").starts_with("LX"));
        assert_eq!(xs[0].get("severity").and_then(|v| v.as_i64()), Some(1));
    }

    #[test]
    fn unknown_method_returns_error_and_close_clears() {
        let mut srv = Server::new();
        open_src(&mut srv, "fn main() { print(1) }\n");
        let req = json_parse(
            "{\"jsonrpc\":\"2.0\",\"id\":3,\"method\":\"textDocument/semanticTokens/full\"}",
        )
        .unwrap();
        let rep = srv.handle(&req);
        assert!(rep.error.is_some(), "未实现方法应回错误");
        // didClose 清空诊断
        let req = json_parse(
            "{\"jsonrpc\":\"2.0\",\"method\":\"textDocument/didClose\",\"params\":{\"textDocument\":{\"uri\":\"file:///t.lx\"}}}",
        )
        .unwrap();
        let rep = srv.handle(&req);
        assert!(srv.docs.is_empty());
        let (_, params) = &rep.notify[0];
        match params.get("diagnostics") {
            Some(Json::Arr(xs)) => assert!(xs.is_empty()),
            other => panic!("{other:?}"),
        }
    }
}
