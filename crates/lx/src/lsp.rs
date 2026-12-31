//! `lx lsp`：编辑器语言服务（LSP 3.3 最小子集，stdio + JSON-RPC 2.0）。
//!
//! 能力：full-sync 文档管理、词法/语法/语义诊断实时推送、hover、
//! 顶层符号（函数/结构体/枚举/变体/方法/常量）跳转与 documentSymbol。
//! 诊断按模块展开后的全文计算并经 SourceMap 还原到各原文件，`mod NAME;`
//! 不再误报语法错误，子模块错误也不混入父文件；符号表仍取单文件原文
//! （span 是原文坐标，跳转/悬停依赖它）。
//! definition/hover 支持 `mod NAME;` 声明的跨文件限定名（`a::b::c`）：
//! 沿模块链用 module::Resolver 定位文件，inline mod 仍在本文件内解析。
//! 手写 JSON 层保持 lx 零依赖；分发逻辑与 IO 分离以便单测。

use crate::diagnostics::{Diag, Span};
use crate::lexer::{Tok, Token, lex, lex_at};
use crate::module::{FsResolver, Resolver};
use crate::parser::{parse_program, parse_program_with_scopes_and_prefixes};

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
                                        let cp = 0x10000 + ((hi - 0xD800) << 10) + (lo - 0xDC00);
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
            (
                "start",
                Json::obj(vec![("line", Json::num(sl)), ("character", Json::num(sc))]),
            ),
            (
                "end",
                Json::obj(vec![("line", Json::num(el)), ("character", Json::num(ec))]),
            ),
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

/// `textDocument/completion` 的 CompletionItemKind（与上面的 SymbolKind 是两套值）。
const CK_METHOD: i64 = 2;
const CK_FUNCTION: i64 = 3;
const CK_VARIABLE: i64 = 6;
const CK_INTERFACE: i64 = 8;
const CK_ENUM: i64 = 13;
const CK_KEYWORD: i64 = 14;
const CK_ENUM_MEMBER: i64 = 20;
const CK_CONSTANT: i64 = 21;
const CK_STRUCT: i64 = 22;

/// 触发字符：`:` 用于 `.lx` 的限定名，其余用于 `lx.dsl.toml` 的节头/键值。
const COMPLETION_TRIGGERS: &[&str] = &[":", "\"", "'", "=", "["];

/// 只在配置文档里有意义的触发字符：`.lx` 里被这些字符触发时返回空列表，避免在
/// 赋值/字符串里误弹关键字补全。
const CONFIG_ONLY_TRIGGERS: &[&str] = &["\"", "'", "=", "["];

/// SymbolKind → CompletionItemKind。
fn completion_kind(sym_kind: i64) -> i64 {
    match sym_kind {
        SK_METHOD => CK_METHOD,
        SK_FUNCTION => CK_FUNCTION,
        SK_VARIABLE => CK_VARIABLE,
        SK_CONSTANT => CK_CONSTANT,
        SK_STRUCT => CK_STRUCT,
        SK_ENUM => CK_ENUM,
        SK_ENUM_MEMBER => CK_ENUM_MEMBER,
        SK_INTERFACE => CK_INTERFACE,
        _ => CK_KEYWORD,
    }
}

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
    /// 文档里出现的限定路径 `a::b::c`：每段连同其 span，供跨模块跳转用
    pub paths: Vec<QualifiedPath>,
    /// 顶层（含 inline mod 内）的 `use` 导入表：绑定名 → 路径，供裸名跳转用
    pub imports: Vec<Import>,
    /// 局部量声明/引用表：let / 形参 / 模式绑定 / self 及其使用处，供局部跳转与 hover 用
    pub locals: crate::sema::LocalSyms,
    /// `code` 原始围栏内嵌 lx 代码的局部量（刷新时合并回 `locals`，避免被模块展开结果清掉）
    code_locals: crate::sema::LocalSyms,
    pub starts: Vec<usize>,
}

/// 一条 `use` 导入。
#[derive(Debug, Clone)]
pub struct Import {
    /// 绑定进本模块的名字（`use a::b as c` 取 `c`，否则取路径末段）
    pub name: String,
    /// 完整路径段，可能以 `@` / `self` 开头
    pub path: Vec<String>,
    /// 整条 `use` 语句的 span（判断光标是否落在 use 上）
    pub span: Span,
}

/// 一条 `Ident (:: Ident)*` 路径及其整体 span。
#[derive(Debug, Clone)]
pub struct QualifiedPath {
    pub parts: Vec<String>,
    pub span: Span,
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

/// 从 token 流里提取 `a::b::c` 形式的限定路径（至少两段）。
/// 只收集 `Ident (ColonColon Ident)+`，单段标识符不在此列（仍走 idents 查找）。
fn qualified_paths(toks: &[Token]) -> Vec<QualifiedPath> {
    let mut out = Vec::new();
    let mut i = 0;
    while i + 2 < toks.len() {
        let Tok::Ident(first) = &toks[i].tok else {
            i += 1;
            continue;
        };
        if toks[i + 1].tok != Tok::ColonColon || !matches!(toks[i + 2].tok, Tok::Ident(_)) {
            i += 1;
            continue;
        }
        // 已确认 toks[i] 与 toks[i+2] 都是 Ident，中间是 ::
        let Tok::Ident(second) = &toks[i + 2].tok else {
            unreachable!()
        };
        let mut parts = vec![first.clone(), second.clone()];
        let mut j = i + 2; // 当前已收进 parts 的最后一段 Ident 的下标
        while j + 2 < toks.len() && toks[j + 1].tok == Tok::ColonColon {
            if let Tok::Ident(s) = &toks[j + 2].tok {
                parts.push(s.clone());
                j += 2;
            } else {
                break;
            }
        }
        out.push(QualifiedPath {
            parts,
            span: Span::new(toks[i].span.start, toks[j].span.end),
        });
        i = j + 1;
    }
    out
}

/// 模板字面量 `${...}` 插值里的 token 组：外层 `lex` 把整个模板收成一个
/// `Tok::Template`（普通模板与 `xml`/`ui` 等 DSL 前缀模板都一样），插值里的
/// 标识符/路径不在外层 token 流里。这里按 parser（`template_expr`）与 `dsl`
/// 解析器同一口径扫描 `${...}`（转义与嵌套用 `template_expr_end`），对每段
/// 插值用 `lex_at` 带上原文件绝对偏移词法化，再递归处理插值里嵌套的模板。
/// 返回的每组 token 都对应一个独立表达式片段，供补全 `idents`/`paths` 用。
fn template_inner_token_groups(tokens: &[Token]) -> Vec<Vec<Token>> {
    let mut groups = Vec::new();
    for t in tokens {
        let Tok::Template {
            raw,
            content_start,
            prefix,
            raw_fence,
            ..
        } = &t.tok
        else {
            continue;
        };
        // 原始围栏（code 基座）不做 `${...}` 插值，里面的 `${}` 是代码原文。
        if *raw_fence {
            continue;
        }
        let dsl = prefix.is_some();
        let bytes = raw.as_bytes();
        let mut i = 0usize;
        while i < raw.len() {
            if bytes[i] == b'\\' {
                let skip_next = i + 1 < raw.len()
                    && if dsl {
                        // DSL 只认 `\`` 逃生，其余反斜杠是普通字符
                        bytes[i + 1] == b'`'
                    } else {
                        matches!(bytes[i + 1], b'`' | b'$' | b'\\')
                    };
                i += if skip_next { 2 } else { 1 };
                continue;
            }
            if bytes[i] == b'$' && i + 1 < raw.len() && bytes[i + 1] == b'{' {
                let expr_start = i + 2;
                let Some(end) = crate::parser::template_expr_end(raw, expr_start) else {
                    break;
                };
                let fragment = &raw[expr_start..end];
                let trimmed = fragment.trim();
                if !trimmed.is_empty() {
                    let lead = fragment.len() - fragment.trim_start().len();
                    let mut inner_diags = Vec::new();
                    let toks = lex_at(trimmed, content_start + expr_start + lead, &mut inner_diags);
                    groups.extend(template_inner_token_groups(&toks));
                    groups.push(toks);
                }
                i = end + 1;
                continue;
            }
            let (_, len) = raw[i..].chars().next().map(|c| (c, c.len_utf8())).unwrap();
            i += len;
        }
    }
    groups
}

#[derive(Default)]
struct CodeFenceExtras {
    tokens: Vec<Token>,
    locals: crate::sema::LocalSyms,
    imports: Vec<Import>,
}

fn merge_local_syms(dst: &mut crate::sema::LocalSyms, src: &crate::sema::LocalSyms) {
    let base = dst.defs.len();
    dst.defs.extend(src.defs.iter().cloned());
    for (span, idx) in &src.refs {
        dst.refs.push((*span, base + *idx));
    }
}

/// 收集 `code` 原始围栏内嵌 lx 代码的 token、局部量和 `use`：
/// 外层词法把整个围栏收成一个 `Tok::Template`，其内容不参与普通 token 流，
/// 因此 hover/跳转/补全需要把内层代码按原文件绝对偏移重新词法化并补进来。
fn collect_code_fence_extras(tokens: &[Token], out: &mut CodeFenceExtras, depth: usize) {
    if depth > 8 {
        return;
    }
    for t in tokens {
        let Tok::Template {
            raw,
            content_start,
            raw_fence: true,
            ..
        } = &t.tok
        else {
            continue;
        };
        let mut ignored = Vec::new();
        let inner = lex_at(raw, *content_start, &mut ignored);
        out.tokens.extend(inner.iter().cloned());
        // 内嵌代码只取出 AST 与局部量；语法诊断已由外层 `expand_code_dsl` 按绝对偏移报过，
        // 这里不再做语义诊断（示例代码常缺 import / 外部上下文）。
        let mut parse_diags = Vec::new();
        let items = crate::parser::parse_program_items_raw(&inner, &mut parse_diags);
        let prog = crate::ast::Program {
            items,
            pkg_deps: Vec::new(),
            pkg_prefixes: Vec::new(),
        };
        collect_uses(&prog.items, &mut out.imports);
        let (_sema_diags, inner_locals) = crate::sema::check_with_locals(&prog);
        let base = out.locals.defs.len();
        out.locals.defs.extend(inner_locals.defs.iter().cloned());
        for (span, idx) in &inner_locals.refs {
            out.locals.refs.push((*span, base + *idx));
        }
        // 内嵌代码里的 `ui`/`xml` 模板 `${...}` 插值在 raw AST 里是 opaque Template，
        // sema 不会登记其中的局部量引用；这里按名字补上最近声明，让 hover/跳转命中。
        for group in template_inner_token_groups(&inner) {
            for tok in &group {
                let Tok::Ident(name) = &tok.tok else {
                    continue;
                };
                let mut best: Option<(usize, usize)> = None;
                for i in base..out.locals.defs.len() {
                    let d = &out.locals.defs[i];
                    if d.name == *name && d.decl_span.start <= tok.span.start {
                        if best.map_or(true, |(ds, _)| d.decl_span.start >= ds) {
                            best = Some((d.decl_span.start, i));
                        }
                    }
                }
                if let Some((_, idx)) = best
                    && !out.locals.refs.iter().any(|(s, j)| {
                        *j == idx && s.start == tok.span.start && s.end == tok.span.end
                    })
                {
                    out.locals.refs.push((tok.span, idx));
                }
            }
        }
        collect_code_fence_extras(&inner, out, depth + 1);
    }
}

pub fn analyze(src: &str) -> Doc {
    let mut diags = Vec::new();
    let tokens = lex(src, &mut diags);
    let prog = parse_program(&tokens, &mut diags);
    let (sema_diags, mut locals) = crate::sema::check_with_locals(&prog);
    diags.extend(sema_diags);
    let mut fence_extras = CodeFenceExtras::default();
    collect_code_fence_extras(&tokens, &mut fence_extras, 0);
    merge_local_syms(&mut locals, &fence_extras.locals);
    let mut idents: Vec<(String, Span)> = tokens
        .iter()
        .filter_map(|t| match &t.tok {
            Tok::Ident(s) => Some((s.clone(), t.span)),
            _ => None,
        })
        .collect();
    let mut paths = qualified_paths(&tokens);
    // 模板 `${…}` 插值里的标识符与限定路径：hover/跳转按光标处 ident 查找，
    // 缺了它们模板里的变量会像“不可见”一样 hover 为空、跳转无反应。
    for group in &template_inner_token_groups(&tokens) {
        idents.extend(group.iter().filter_map(|t| match &t.tok {
            Tok::Ident(s) => Some((s.clone(), t.span)),
            _ => None,
        }));
        paths.extend(qualified_paths(group));
    }
    // code 原始围栏内嵌 lx 代码及其中的 ui/xml 插值同样参与符号索引。
    idents.extend(fence_extras.tokens.iter().filter_map(|t| match &t.tok {
        Tok::Ident(s) => Some((s.clone(), t.span)),
        _ => None,
    }));
    paths.extend(qualified_paths(&fence_extras.tokens));
    for group in &template_inner_token_groups(&fence_extras.tokens) {
        idents.extend(group.iter().filter_map(|t| match &t.tok {
            Tok::Ident(s) => Some((s.clone(), t.span)),
            _ => None,
        }));
        paths.extend(qualified_paths(group));
    }
    idents.sort_by_key(|(_, sp)| (sp.start, sp.end));
    paths.sort_by_key(|p| p.span.start);
    let syms = scan_symbols(src, &tokens);
    let mut imports = Vec::new();
    collect_uses(&prog.items, &mut imports);
    imports.extend(fence_extras.imports);
    Doc {
        text: src.to_string(),
        version: 0,
        diags,
        syms,
        idents,
        paths,
        imports,
        locals,
        code_locals: fence_extras.locals,
        starts: line_starts(src),
    }
}

/// 收集顶层与 inline `mod` 里的 `use`。
fn collect_uses(items: &[crate::ast::Item], out: &mut Vec<Import>) {
    for it in items {
        match it {
            crate::ast::Item::Use(u) => {
                let name = match &u.alias {
                    Some(a) => a.clone(),
                    None => match u.path.last() {
                        Some(last) => last.clone(),
                        None => continue,
                    },
                };
                out.push(Import {
                    name,
                    path: u.path.clone(),
                    span: u.span,
                });
            }
            crate::ast::Item::Mod(m) => {
                if let Some(inner) = &m.items {
                    collect_uses(inner, out);
                }
            }
            _ => {}
        }
    }
}

/// 是否为 `lx.dsl.toml` 配置文档。
fn is_config_uri(uri: &str) -> bool {
    let Some(path) = uri_to_path(uri) else {
        return false;
    };
    path == crate::dslcfg::CONFIG_FILE
        || path.ends_with(&format!("/{}", crate::dslcfg::CONFIG_FILE))
        || path.ends_with(&format!("\\{}", crate::dslcfg::CONFIG_FILE))
}

/// 配置文档的分析：只有配置诊断（`LX0366`/`LX0360`），不做 `.lx` 词法/语义分析。
fn config_analyze(src: &str) -> Doc {
    let (_cfg, diags) = crate::dslcfg::DslConfig::parse(src);
    Doc {
        text: src.to_string(),
        version: 0,
        diags,
        syms: Vec::new(),
        idents: Vec::new(),
        paths: Vec::new(),
        imports: Vec::new(),
        locals: crate::sema::LocalSyms::default(),
        code_locals: crate::sema::LocalSyms::default(),
        starts: line_starts(src),
    }
}

/// 配置文档的诊断（`refresh` 用）。
fn config_diags(src: &str) -> Vec<Diag> {
    crate::dslcfg::DslConfig::parse(src).1
}

fn push_cfg_item(
    out: &mut Vec<Json>,
    seen: &mut std::collections::HashSet<String>,
    prefix: &str,
    label: &str,
    kind: i64,
    detail: &str,
) {
    if !label.starts_with(prefix) || label.is_empty() || !seen.insert(label.to_string()) {
        return;
    }
    out.push(Json::obj(vec![
        ("label", Json::str(label.to_string())),
        ("kind", Json::num(kind)),
        ("detail", Json::str(detail.to_string())),
    ]));
}

/// 从符号表收集可用的渲染函数候选：
/// 自由函数 `fn_name`、关联函数 `Type::new`、`impl` 方法 `Type::method`。
fn push_fn_candidates(out: &mut Vec<(String, i64, String)>, syms: &[Symbol]) {
    for sym in syms {
        match sym.kind {
            SK_FUNCTION => out.push((sym.name.clone(), CK_FUNCTION, sym.detail.clone())),
            SK_STRUCT => out.push((
                format!("{}::new", sym.name),
                CK_METHOD,
                format!("{}::new", sym.name),
            )),
            SK_METHOD => {
                let target = sym
                    .detail
                    .lines()
                    .next()
                    .and_then(|l| l.strip_prefix("impl "))
                    .map(|s| s.trim().to_string());
                if let Some(t) = target {
                    out.push((
                        format!("{t}::{}", sym.name),
                        CK_METHOD,
                        format!("{t}::{}", sym.name),
                    ));
                }
            }
            _ => {}
        }
    }
}

/// `render`/`text_render` 的候选：已打开的 `.lx` 文档 + 配置目录（及工作区根）下
/// 磁盘上 `.lx` 文件的顶层符号（经 resolver 读取，未保存缓冲区优先、已打开文档不重复扫）。
fn config_fn_candidates(server: &Server, cfg_path: Option<&str>) -> Vec<(String, i64, String)> {
    let mut out: Vec<(String, i64, String)> = Vec::new();
    let mut seen_docs: std::collections::HashSet<String> = std::collections::HashSet::new();
    for (uri, doc) in &server.docs {
        if is_config_uri(uri) {
            continue;
        }
        if let Some(p) = uri_to_path(uri) {
            seen_docs.insert(crate::paths::normalize(&p));
        }
        push_fn_candidates(&mut out, &doc.syms);
    }
    // 磁盘上的 `.lx` 文件：先配置文档所在目录，再 initialize 通告的工作区根
    let mut dirs: Vec<String> = Vec::new();
    if let Some(p) = cfg_path {
        let dir = crate::paths::parent(p);
        if !dir.is_empty() && dir != "." {
            dirs.push(dir);
        }
    }
    if let Some(root) = &server.workspace_root {
        if !dirs.iter().any(|d| d == root) {
            dirs.push(root.clone());
        }
    }
    let overlay = Overlay {
        inner: server.resolver.as_ref(),
        docs: &server.docs,
    };
    let mut scanned: std::collections::HashSet<String> = std::collections::HashSet::new();
    for dir in dirs {
        if scanned.len() >= 512 {
            break;
        }
        for path in overlay.list_lx(&dir) {
            let norm = crate::paths::normalize(&path);
            if !scanned.insert(norm.clone()) || seen_docs.contains(&norm) {
                continue;
            }
            let Some(src) = overlay.read(&norm) else {
                continue;
            };
            let mut diags = Vec::new();
            let toks = lex(&src, &mut diags);
            let syms = scan_symbols(&src, &toks);
            push_fn_candidates(&mut out, &syms);
            if scanned.len() >= 512 {
                break;
            }
        }
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out.dedup_by(|a, b| a.0 == b.0);
    out
}

/// 配置文档补全：节头、键名，以及 `base`/`roots`/`render`/`text_render`/`prefix` 的取值。
fn config_completion_items(
    server: &Server,
    cfg_path: Option<&str>,
    doc: &Doc,
    line: u32,
    col: u32,
    prefix: &str,
) -> Vec<Json> {
    let mut out: Vec<Json> = Vec::new();
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    let off = byte_of_lsp(&doc.text, &doc.starts, line, col);
    let li = (line as usize).min(doc.starts.len().saturating_sub(1));
    let ls = doc.starts[li];
    let before = &doc.text[ls..off.min(doc.text.len())];
    let trimmed_start = before.trim_start();

    // 当前节：之前最后一个 `[[...]]` 头
    let mut section = "";
    for l in doc.text[..ls.min(doc.text.len())].lines() {
        let t = l.trim();
        if t.starts_with("[[") {
            section = if t.contains("dsl.node") {
                "node"
            } else if t.contains("]]") {
                "dsl"
            } else {
                ""
            };
        }
    }

    // 节头补全：行首 `[[`（只敲了一个 `[` 时先不弹，避免补出上一节的键名）
    if trimmed_start.starts_with("[[") {
        let hprefix = trimmed_start
            .trim_start_matches('[')
            .trim_end_matches(']')
            .trim();
        push_cfg_item(
            &mut out,
            &mut seen,
            hprefix,
            "dsl",
            CK_KEYWORD,
            "注册一个 DSL 前缀",
        );
        push_cfg_item(
            &mut out,
            &mut seen,
            hprefix,
            "dsl.node",
            CK_KEYWORD,
            "给 XML 基座的 DSL 登记允许的标签",
        );
        return out;
    }
    if trimmed_start.starts_with('[') || trimmed_start.starts_with('#') {
        return out;
    }

    // `key = value` 位置
    if let Some(eq) = before.find('=') {
        let key = before[..eq].trim().trim_start_matches("- ").trim();
        let after_eq = &before[eq + 1..];
        // 去掉空白和起始引号，取光标前正在输入的值（允许 `::` 路径）
        let val = after_eq.trim_start();
        let val = val.trim_start_matches(['"', '\'']);
        let val = val.trim_start();
        let mut vprefix = String::new();
        for ch in val.chars().rev() {
            if ch.is_alphanumeric() || ch == '_' || ch == ':' {
                vprefix.push(ch);
            } else {
                break;
            }
        }
        let vprefix: String = vprefix.chars().rev().collect();
        match key {
            "base" => {
                for (v, d) in [
                    ("str", "纯字符串模板，不校验内容"),
                    ("xml", "XML 子集语法，按节点表校验标签"),
                    ("code", "原始围栏内嵌源码，校验语法并产出 str"),
                ] {
                    push_cfg_item(&mut out, &mut seen, &vprefix, v, CK_KEYWORD, d);
                }
            }
            "roots" => {
                for (v, d) in [
                    ("single", "正好一个根，产物 T"),
                    (
                        "fragment",
                        "多个根（str 基座按 sep 切分；xml 按标签/文本），产物 Vec<T>",
                    ),
                ] {
                    push_cfg_item(&mut out, &mut seen, &vprefix, v, CK_KEYWORD, d);
                }
            }
            "language" => {
                for (v, d) in [("lx", "内嵌 lx 源码（当前唯一支持的语言）")] {
                    push_cfg_item(&mut out, &mut seen, &vprefix, v, CK_KEYWORD, d);
                }
            }
            "render" | "text_render" => {
                for (name, kind, detail) in config_fn_candidates(server, cfg_path) {
                    push_cfg_item(&mut out, &mut seen, &vprefix, &name, kind, &detail);
                }
            }
            "prefix" => {
                // 占用提示：内置前缀与已配置前缀都列出来，提醒不要重名
                for p in crate::dslcfg::BUILTIN_PREFIXES {
                    push_cfg_item(
                        &mut out,
                        &mut seen,
                        &vprefix,
                        p,
                        CK_KEYWORD,
                        "内置前缀（不可覆盖）",
                    );
                }
                let (cfg, _diags) = crate::dslcfg::DslConfig::parse(&doc.text);
                for e in &cfg.entries {
                    push_cfg_item(
                        &mut out,
                        &mut seen,
                        &vprefix,
                        &e.prefix,
                        CK_KEYWORD,
                        "已在 lx.dsl.toml 里配置（不可重复）",
                    );
                }
            }
            "tag" => {
                let (cfg, _diags) = crate::dslcfg::DslConfig::parse(&doc.text);
                for e in &cfg.entries {
                    for n in &e.nodes {
                        push_cfg_item(
                            &mut out,
                            &mut seen,
                            &vprefix,
                            &n.tag,
                            CK_KEYWORD,
                            "已登记的标签",
                        );
                    }
                }
            }
            _ => {}
        }
        return out;
    }

    // 键名补全
    let keys: &[&str] = if section == "node" {
        crate::dslcfg::KEY_NODE
    } else if section == "dsl" {
        crate::dslcfg::KEY_DSL
    } else {
        &[]
    };
    for k in keys {
        let detail = match *k {
            "prefix" => "DSL 前缀名（如 sql / form）",
            "base" => "基座语法：str、xml 或 code",
            "roots" => "根形态：single（单根，产物 T）| fragment（多根，产物 Vec<T>）",
            "sep" => "str 基座 + fragment：顶层根分隔符（如 \";\"）",
            "render" => "str/code 基座：把拼好的字符串交给该函数（可选；str fragment 时逐段调用）",
            "text_render" => "XML 基座：文本子节点渲染函数（默认 text）",
            "language" => "code 基座的内嵌语言（当前只支持 lx，默认 lx）",
            "tag" => "XML 基座：允许的标签名",
            "attrs" => "XML 基座：该标签允许的属性名白名单（字符串数组，可选）",
            _ => "",
        };
        push_cfg_item(&mut out, &mut seen, prefix, k, CK_KEYWORD, detail);
    }
    out
}

/// 用模块展开后的全文重做诊断，再经 SourceMap 还原到各原文件的局部 span；
/// 只返回属于 `path` 的诊断——子模块的诊断归子模块，不混进当前文件。
///
/// 展开失败（找不到模块/循环引用）时，`ModuleError` 的 span 本就是相对当前
/// 文件原文的，直接转成一条诊断报在当前文件即可。
fn expanded_diags(src: &str, path: &str, resolver: &dyn Resolver) -> Vec<Diag> {
    expanded_analysis(src, path, resolver).0
}

/// 同 [`expanded_diags`]，同时返回当前文件的局部量表。
///
/// 单文件 `analyze` 不展开 `use core::…`，`Json` 这类导入类型会变成 `Ty::Error`，
/// 模式绑定（`num is Number(n, ..)` 的 `n`）连 def 都登记不上，hover 只能显示名字。
/// 这里在模块展开后的全文上做同一遍 sema（诊断本来就跑这一遍），把落在当前文件的
/// 声明/引用 span 经 SourceMap 映射回原文，hover 就能给出推断类型（如 `n: f64`）。
fn expanded_analysis(
    src: &str,
    path: &str,
    resolver: &dyn Resolver,
) -> (Vec<Diag>, crate::sema::LocalSyms) {
    // 编辑器里也按 `lx.toml` 的依赖解析，否则依赖引用的文件加载不进来
    let man = crate::manifest::load_graph(path).unwrap_or_default();
    let (expanded, sm) = match crate::module::expand_file_with(src, path, resolver, &man) {
        Ok(v) => v,
        Err(e) => {
            return (
                vec![Diag::new(e.code, e.msg, e.span)],
                crate::sema::LocalSyms::default(),
            );
        }
    };
    // 多作用域 `lx.dsl.toml` 经同一个 resolver（Overlay）读取，未保存的配置缓冲区优先：
    // 入口包、同包子模块、依赖包各自用自己目录作用域的配置。
    let scopes = crate::dslcfg::DslScopes::load(resolver, &sm.file_paths());
    let mut all = Vec::new();
    let toks = lex(&expanded, &mut all);
    let mut prog =
        parse_program_with_scopes_and_prefixes(&toks, &mut all, &scopes, &sm, man.prefixes.clone());
    prog.pkg_deps = man.root_aliases();
    prog.pkg_prefixes = man.prefixes.clone();
    // 编辑 core/<name>.lx 时按标准库口径检查，与 `lx check` 对齐（main.rs 里
    // is_core_source_path → check_std）。否则 core 文件在展开后是根模块，
    // mod_path 第一段不是 "core"，`&mut` 回嵌的 in_std() 豁免失效，会把
    // Vec::get_mut 这类合法写法误报成 LX0303。
    let (sema_diags, all_locals) = if crate::module::is_core_source_path(path) {
        crate::sema::check_std_with_locals(&prog)
    } else {
        crate::sema::check_with_locals(&prog)
    };
    all.extend(sema_diags);
    // 丢弃豁免审计（设计稿 §7.3）：按原文件判，别把子模块的豁免算到父文件头上
    crate::lint::audit_expanded(&mut all, &sm);
    let mut mine = Vec::new();
    for d in all {
        let (dpath, span) = sm.map_span(d.span);
        if dpath == path {
            mine.push(Diag::new(d.code, d.msg, span));
        }
    }
    // 只保留当前文件的局部量：defs 里下标会变，refs 的 idx 要跟着重映射
    let mut locals = crate::sema::LocalSyms::default();
    let mut remap = std::collections::HashMap::new();
    for (idx, def) in all_locals.defs.iter().enumerate() {
        if def.name.is_empty() || (def.decl_span.start == 0 && def.decl_span.end == 0) {
            continue;
        }
        let (dpath, span) = sm.map_span(def.decl_span);
        if dpath == path {
            remap.insert(idx, locals.defs.len());
            locals.defs.push(crate::sema::LocalSym {
                name: def.name.clone(),
                decl_span: span,
                ty: def.ty.clone(),
            });
        }
    }
    for (span, idx) in &all_locals.refs {
        let Some(&new_idx) = remap.get(idx) else {
            continue;
        };
        let (rpath, rspan) = sm.map_span(*span);
        if rpath == path {
            locals.refs.push((rspan, new_idx));
        }
    }
    (mine, locals)
}

/// 把编辑器里未保存的缓冲区叠加到真实文件系统之上。
///
/// `expand_file` 展开子模块时会读文件；如果直接读磁盘，编辑器里刚改、还没保存的
/// 子模块内容就看不到，诊断会滞后一拍。这里按 URI 优先取内存中的文档文本。
struct Overlay<'a> {
    inner: &'a dyn Resolver,
    docs: &'a std::collections::HashMap<String, Doc>,
}

impl Resolver for Overlay<'_> {
    fn locate(&self, dir: &str, name: &str) -> Option<String> {
        self.inner.locate(dir, name)
    }

    fn read(&self, path: &str) -> Option<String> {
        if let Some(doc) = self.docs.get(&path_to_uri(path)) {
            return Some(doc.text.clone());
        }
        self.inner.read(path)
    }

    fn list_lx(&self, dir: &str) -> Vec<String> {
        let mut out = self.inner.list_lx(dir);
        let prefix = format!("{}/", crate::paths::normalize(dir).trim_end_matches('/'));
        for uri in self.docs.keys() {
            if is_config_uri(uri) {
                continue;
            }
            let Some(p) = uri_to_path(uri) else {
                continue;
            };
            let norm = crate::paths::normalize(&p);
            if norm.ends_with(".lx") && norm.starts_with(&prefix) {
                out.push(norm);
            }
        }
        out.sort();
        out.dedup();
        out
    }
}

/// 已打开的 `.lx` 文档（经模块展开）是否用到某份 `lx.dsl.toml`。
///
/// 多作用域下配置可能来自入口包、同包子模块或依赖包目录：先看入口文件自己的
/// 作用域，失败或未命中再展开模块，检查展开涉及的所有源文件作用域配置。
fn doc_uses_config(src: &str, path: &str, resolver: &dyn Resolver, cfg_path: &str) -> bool {
    let dir = crate::paths::parent(path);
    let entry = crate::dslcfg::load_with(resolver, &dir);
    if entry.path == cfg_path {
        return true;
    }
    let man = crate::manifest::load_graph(path).unwrap_or_default();
    match crate::module::expand_file_with(src, path, resolver, &man) {
        Ok((_, sm)) => {
            let scopes = crate::dslcfg::DslScopes::load(resolver, &sm.file_paths());
            scopes
                .loaded()
                .iter()
                .any(|c| crate::paths::normalize(&c.path) == cfg_path)
        }
        Err(_) => false,
    }
}

/// `src`（位于 `path`）的模块依赖闭包里是否含 `target`。
///
/// 中间模块可能没被编辑器打开，只按"已打开文档的直接父"找会断链，所以这里沿 `mod`
/// 声明一路展开；`Resolver` 传入的是 Overlay，因此读到的是编辑器缓冲区的最新内容。
fn depends_on(src: &str, path: &str, target: &str, resolver: &dyn Resolver) -> bool {
    let mut stack = vec![(src.to_string(), path.to_string())];
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    while let Some((text, here)) = stack.pop() {
        if !seen.insert(here.clone()) {
            continue;
        }
        let Some(dir) = parent_dir(&here) else {
            continue;
        };
        let _ = &dir;
        // C13.1：没有 `mod NAME;` 了，依赖关系看 `@a::b::c` 这类路径引用。
        for parts in crate::module::refs_of(&text) {
            // 引用里的最后一段可能是项名，按前缀从长到短试（`@a::b::f` → a/b.lx、a.lx）
            let hit = (1..=parts.len()).rev().any(|n| {
                let suffix = format!("{}.lx", parts[..n].join("/"));
                target == suffix || target.ends_with(&format!("/{suffix}"))
            });
            if hit {
                return true;
            }
            let suffix = format!("{}.lx", parts.join("/"));
            // 候选文件：相对本文档目录逐级向上找（LSP 不知道项目根，做保守近似）
            let mut here_dir: Option<String> = parent_dir(&here);
            for _ in 0..6 {
                let Some(d) = here_dir.clone() else { break };
                let cand = format!("{d}/{suffix}");
                if let Some(child_text) = resolver.read(&cand) {
                    if cand == target {
                        return true;
                    }
                    stack.push((child_text, cand));
                    break;
                }
                let up = parent_dir(&d);
                if up.as_deref() == Some(d.as_str()) {
                    break;
                }
                here_dir = up;
            }
        }
    }
    false
}

fn diags_equal(a: &[Diag], b: &[Diag]) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|(x, y)| {
            x.code == y.code
                && x.msg == y.msg
                && x.span.start == y.span.start
                && x.span.end == y.span.end
        })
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
                let head = Scan {
                    src,
                    toks,
                    ctx: vec![],
                }
                .head(t.span.start, cut);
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
                                let is_field =
                                    matches!(toks.get(k + 1).map(|x| &x.tok), Some(Tok::Colon));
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
                let open = body_open
                    .clone()
                    .find(|k| matches!(toks[*k].tok, Tok::LBrace));
                let head_end = open.map(|o| toks[o].span.start).unwrap_or(le);
                let head = src[ls..head_end.min(le)]
                    .trim()
                    .trim_end_matches('{')
                    .trim_end()
                    .to_string();
                let kind = if method_ctx.is_some() {
                    SK_METHOD
                } else {
                    SK_FUNCTION
                };
                let _ = name;
                syms.push(Symbol {
                    name: name.to_string(),
                    kind,
                    detail: match &method_ctx {
                        Some(ctx) => format!("{ctx}\n{head}"),
                        None => head,
                    },
                    name_span: ns,
                    full_span: Span::new(
                        t.span.start,
                        open.map(|o| toks[brace_end(toks, o)].span.end)
                            .unwrap_or(le),
                    ),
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
                let Some((name, ns)) = (is_decl && matches!(t.tok, Tok::Const | Tok::Let))
                    .then(|| next_name(i + 1))
                    .flatten()
                else {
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
                    kind: if matches!(t.tok, Tok::Const) {
                        SK_CONSTANT
                    } else {
                        SK_VARIABLE
                    },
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
                    Json::obj(vec![
                        ("code", Json::num(*code)),
                        ("message", Json::str(msg.clone())),
                    ]),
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
    /// 模块文件定位器；注入 trait 以便用内存文件系统单测跨文件跳转
    resolver: Box<dyn Resolver>,
    /// 编辑器打开的工作区根路径（从 didOpen 的文件路径推导），用于兜底解析模块
    workspace_root: Option<String>,
    /// 标准库源码根目录（`core/`）：`core::…` 路径与内建方法调用跳到这里。
    /// None（安装版二进制且源码树不可达）时 core 跳转降级为「不跳」，其余功能不受影响
    core_root: Option<String>,
    shutdown: bool,
}

impl Server {
    pub fn new() -> Server {
        Server::with_resolver(Box::new(FsResolver))
    }

    /// 注入自定义 resolver（测试用内存文件系统，生产用 FsResolver）。
    pub fn with_resolver(resolver: Box<dyn Resolver>) -> Server {
        Server {
            docs: std::collections::HashMap::new(),
            resolver,
            workspace_root: None,
            core_root: core_root_dir(),
            shutdown: false,
        }
    }

    /// 处理一条已解析的 JSON-RPC 消息
    pub fn handle(&mut self, msg: &Json) -> Reply {
        let id = msg.get("id").cloned();
        let Some(method) = msg
            .get("method")
            .and_then(|m| m.as_str())
            .map(str::to_string)
        else {
            // 客户端发来的响应（如 window/showMessageRequest），忽略
            return Reply::none();
        };
        let params = msg.get("params").cloned().unwrap_or(Json::Null);
        let mut reply = match method.as_str() {
            "initialize" => self.on_initialize(&params),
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
            "textDocument/completion" => self.on_completion(&params),
            "textDocument/references" => self.on_references(&params),
            "textDocument/rename" => self.on_rename(&params),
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

    fn on_initialize(&mut self, params: &Json) -> Reply {
        // 记录工作区根：配置补全的 `render`/`text_render` 候选除了已打开文档，
        // 还会扫描工作区根与配置文件所在目录下的 `.lx`（rootUri 优先，兼容 rootPath）。
        let root = params
            .get("rootUri")
            .and_then(|v| v.as_str())
            .and_then(uri_to_path)
            .or_else(|| {
                params
                    .get("rootPath")
                    .and_then(|v| v.as_str())
                    .map(crate::paths::normalize)
            })
            .or_else(|| {
                params
                    .get("workspaceFolders")
                    .and_then(|v| match v {
                        Json::Arr(a) => a.first(),
                        _ => None,
                    })
                    .and_then(|f| f.get("uri"))
                    .and_then(|v| v.as_str())
                    .and_then(uri_to_path)
            });
        if let Some(r) = root {
            self.workspace_root = Some(crate::paths::normalize(&r));
        }
        Reply::ok(Json::obj(vec![
            (
                "capabilities",
                Json::obj(vec![
                    ("textDocumentSync", Json::num(1i64)), // full
                    ("hoverProvider", Json::Bool(true)),
                    ("definitionProvider", Json::Bool(true)),
                    ("documentSymbolProvider", Json::Bool(true)),
                    (
                        "completionProvider",
                        Json::obj(vec![(
                            "triggerCharacters",
                            Json::Arr(COMPLETION_TRIGGERS.iter().map(|t| Json::str(*t)).collect()),
                        )]),
                    ),
                    ("referencesProvider", Json::Bool(true)),
                    ("renameProvider", Json::Bool(true)),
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
        if is_config_uri(uri) {
            let mut doc = config_analyze(&text);
            doc.version = version;
            let mut notes = vec![(
                "textDocument/publishDiagnostics".to_string(),
                publish_diagnostics(uri, version, &doc),
            )];
            self.docs.insert(uri.to_string(), doc);
            // 配置变更：重算依赖这份 `lx.dsl.toml` 的已打开 `.lx` 文档
            let edited_path = uri_to_path(uri);
            let overlay = Overlay {
                inner: self.resolver.as_ref(),
                docs: &self.docs,
            };
            let mut affected: Vec<String> = Vec::new();
            let edited_norm = edited_path.as_deref().map(crate::paths::normalize);
            for (other_uri, other_doc) in &self.docs {
                if other_uri == uri || is_config_uri(other_uri) {
                    continue;
                }
                let Some(other_path) = uri_to_path(other_uri) else {
                    continue;
                };
                if let Some(cfg_path) = edited_norm.as_deref()
                    && doc_uses_config(&other_doc.text, &other_path, &overlay, cfg_path)
                {
                    affected.push(other_uri.clone());
                }
            }
            for puri in affected {
                let Some(ppath) = uri_to_path(&puri) else {
                    continue;
                };
                let Some((ptext, pversion)) =
                    self.docs.get(&puri).map(|d| (d.text.clone(), d.version))
                else {
                    continue;
                };
                let fresh = {
                    let overlay = Overlay {
                        inner: self.resolver.as_ref(),
                        docs: &self.docs,
                    };
                    expanded_diags(&ptext, &ppath, &overlay)
                };
                if let Some(pdoc) = self.docs.get_mut(&puri) {
                    if !diags_equal(&pdoc.diags, &fresh) {
                        pdoc.diags = fresh;
                        let json = publish_diagnostics(&puri, pversion, pdoc);
                        notes.push(("textDocument/publishDiagnostics".to_string(), json));
                    }
                }
            }
            return notes;
        }
        // 仅分析 LX 文档：内置 LX LSP 会收到编辑器所有已打开文件的 didOpen，
        // 其它语言（如 Rust/JSON）若按 LX 解析，遇到复杂语法会慢数秒并阻塞客户端写入。
        let is_lx = uri_to_path(uri).is_some_and(|p| p.ends_with(".lx"));
        if !is_lx {
            self.docs.remove(uri);
            let empty = Json::obj(vec![
                ("uri", Json::str(uri)),
                ("version", Json::num(version)),
                ("diagnostics", Json::Arr(Vec::new())),
            ]);
            return vec![("textDocument/publishDiagnostics".to_string(), empty)];
        }
        let mut doc = analyze(&text);
        doc.version = version;
        // 符号表/idents/paths 仍来自单文件分析（span 是原文坐标，跳转/悬停依赖它）。
        // 诊断与局部量表改用模块展开后的全文重算，`mod NAME;` 不再被误报为语法错误或
        // 未定义名字，`use core::json::Json` 这类导入类型也能解析出真实类型；
        // 经 SourceMap 还原后只留当前文件的诊断/局部量，子模块的归子模块文件。
        let mut edited_path = None;
        if let Some(path) = uri_to_path(uri) {
            let overlay = Overlay {
                inner: self.resolver.as_ref(),
                docs: &self.docs,
            };
            let (diags, mut locals) = expanded_analysis(&text, &path, &overlay);
            merge_local_syms(&mut locals, &doc.code_locals);
            doc.diags = diags;
            doc.locals = locals;
            edited_path = Some(path);
        }
        let mut notes = vec![(
            "textDocument/publishDiagnostics".to_string(),
            publish_diagnostics(uri, version, &doc),
        )];
        self.docs.insert(uri.to_string(), doc);

        // 反向依赖：找出**依赖闭包里含本文件**的其它已打开文档，逐一重算诊断。
        // 改了子模块后，引用它的父文件检查结论可能变化，不重推的话编辑器里会留下过期诊断。
        // 注意中间模块可能没被打开（如 main -> shape -> poly），所以不能只看直接父文件，
        // 要沿 `mod` 声明走完整条链；读取一律经过 Overlay，看到的是编辑器里的最新内容。
        if let Some(path) = edited_path {
            let overlay = Overlay {
                inner: self.resolver.as_ref(),
                docs: &self.docs,
            };
            let mut affected: Vec<String> = Vec::new();
            for (other_uri, other_doc) in &self.docs {
                if other_uri == uri {
                    continue;
                }
                let Some(other_path) = uri_to_path(other_uri) else {
                    continue;
                };
                if depends_on(&other_doc.text, &other_path, &path, &overlay) {
                    affected.push(other_uri.clone());
                }
            }
            for puri in affected {
                let Some(ppath) = uri_to_path(&puri) else {
                    continue;
                };
                let Some((ptext, pversion)) =
                    self.docs.get(&puri).map(|d| (d.text.clone(), d.version))
                else {
                    continue;
                };
                let fresh = {
                    let overlay = Overlay {
                        inner: self.resolver.as_ref(),
                        docs: &self.docs,
                    };
                    expanded_diags(&ptext, &ppath, &overlay)
                };
                if let Some(pdoc) = self.docs.get_mut(&puri) {
                    if !diags_equal(&pdoc.diags, &fresh) {
                        pdoc.diags = fresh;
                        let json = publish_diagnostics(&puri, pversion, pdoc);
                        notes.push(("textDocument/publishDiagnostics".to_string(), json));
                    }
                }
            }
        }
        notes
    }

    fn on_open(&mut self, params: &Json) -> Reply {
        let td = params.get("textDocument");
        let uri = td
            .and_then(|t| t.get("uri"))
            .and_then(|u| u.as_str())
            .unwrap_or("");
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
        let text = params.get("contentChanges").and_then(|c| match c {
            Json::Arr(xs) => xs
                .iter()
                .rev()
                .find_map(|x| x.get("text").and_then(|t| t.as_str()).map(str::to_string)),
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

    /// 光标落在局部量的引用或声明处 → 跳到声明处，detail 带类型。
    /// `refs` 由 sema 按作用域解析后记录（遮蔽正确），取覆盖 off 的最窄 span。
    fn local_target(doc: &Doc, off: usize, uri: &str) -> Option<Target> {
        let mut best: Option<(usize, usize)> = None; // (span 宽度, def 下标)
        for (span, idx) in &doc.locals.refs {
            if off >= span.start && off <= span.end && *idx < doc.locals.defs.len() {
                let width = span.end - span.start;
                if best.map_or(true, |(w, _)| width < w) {
                    best = Some((width, *idx));
                }
            }
        }
        if best.is_none() {
            // 光标在声明处本身：点 n 跳 n、hover 出类型
            for (idx, def) in doc.locals.defs.iter().enumerate() {
                let span = def.decl_span;
                if off >= span.start && off <= span.end {
                    let width = span.end - span.start;
                    if best.is_none() || width < best.unwrap().0 {
                        best = Some((width, idx));
                    }
                }
            }
        }
        if let Some((_, idx)) = best {
            let def = &doc.locals.defs[idx];
            return Some(Target {
                uri: uri.to_string(),
                text: None,
                span: def.decl_span,
                detail: local_detail(doc, def),
            });
        }
        // 兜底：类型未解析时 sema 不会登记模式绑定（如 `if x is Number(n, ..)` 的 n）。
        // 若该名字在 sema 表里完全没出现、也不是顶层符号/import/方法/限定路径段，
        // 按「同名首次出现」作为声明处——模式绑定通常就是该名字在源码里的第一次出现。
        // 上下文排除必须是保守的：方法调用和 a::b 路径段交给 resolve_targets 后续逻辑。
        if method_call_name(doc, off).is_some() {
            return None;
        }
        // 字段访问 `v.field` / `v.method`：光标前最近的非空白字符是 `.`，
        // 交回后续逻辑（字段与方法语义不同，不能按同名跳转）。
        let before = doc
            .text
            .get(..off.min(doc.text.len()))
            .unwrap_or(&doc.text)
            .trim_end();
        if before.ends_with('.') {
            return None;
        }
        if let Some(qp) = qualified_path_at(&doc.paths, off) {
            if part_index_at(doc, qp, off).is_some() || (off >= qp.span.start && off <= qp.span.end)
            {
                return None;
            }
        }
        let name = word_in(&doc.idents, off)?;
        let in_sema = doc.locals.defs.iter().any(|d| d.name == name)
            || doc.locals.refs.iter().any(|(s, i)| {
                *i < doc.locals.defs.len() && doc.locals.defs[*i].name == name && s.start <= off
            });
        if in_sema || Self::find_sym(doc, &name).is_some() {
            return None;
        }
        if doc.imports.iter().any(|i| i.name == name) {
            return None;
        }
        let first = doc
            .idents
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, s)| *s)?;
        Some(Target {
            uri: uri.to_string(),
            text: None,
            span: first,
            detail: name.clone(),
        })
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
        let Some(target) = self.resolve_targets(&uri, off).into_iter().next() else {
            return Reply::ok(Json::Null);
        };
        let text = format!("```lx\n{}\n```", target.detail);
        // range 指向请求文档里光标所在的那个标识符/限定路径：不能用目标 span——
        // 局部量的目标 span 是声明处，编辑器会把提示框锚到声明处而不是鼠标下。
        // （旧逻辑同文件分支直接用 target.span，hover 使用处时会弹到 let/模式绑定的位置。）
        let span = word_at(&doc.idents, off)
            .map(|(_, s)| s)
            .or_else(|| qualified_path_at(&doc.paths, off).map(|p| p.span))
            .unwrap_or(target.span);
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
                range_json(&doc.text, &doc.starts, span)
                    .get("range")
                    .cloned()
                    .unwrap_or(Json::Null),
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
        // 一处光标可能命中多个目标（方法调用在标准库多文件里有同名实现），全部返回交给编辑器列清单
        let targets = self.resolve_targets(&uri, off);
        if targets.is_empty() {
            return Reply::ok(Json::Null);
        }
        let arr: Vec<Json> = targets
            .iter()
            .map(|target| {
                // 跨文件用目标文档行表，同文件用请求文档行表
                let target_starts;
                let (src, starts) = match &target.text {
                    Some(t) => {
                        target_starts = line_starts(t);
                        (t.as_str(), target_starts.as_slice())
                    }
                    None => (doc.text.as_str(), doc.starts.as_slice()),
                };
                let mut r = range_json(src, starts, target.span);
                if let Json::Obj(kv) = &mut r {
                    kv.insert(0, ("uri".to_string(), Json::str(target.uri.clone())));
                }
                r
            })
            .collect();
        Reply::ok(Json::Arr(arr))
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

    fn on_completion(&self, params: &Json) -> Reply {
        let (uri, line, col) = match pos_params(params) {
            Some(v) => v,
            None => return Reply::ok(Json::Null),
        };
        let Some(doc) = self.docs.get(&uri) else {
            return Reply::ok(Json::Null);
        };
        let trigger = params
            .get("context")
            .and_then(|c| c.get("triggerCharacter"))
            .and_then(|c| c.as_str());
        let items = if is_config_uri(&uri) {
            let prefix = prefix_at(&doc.text, &doc.starts, line, col);
            let cfg_path = uri_to_path(&uri);
            config_completion_items(self, cfg_path.as_deref(), doc, line, col, &prefix)
        } else if trigger.is_some_and(|t| CONFIG_ONLY_TRIGGERS.contains(&t)) {
            Vec::new()
        } else {
            let prefix = prefix_at(&doc.text, &doc.starts, line, col);
            completion_items(doc, &prefix)
        };
        // CompletionList：isIncomplete=false 表示已给全（本实现不做懒加载补全）。
        Reply::ok(Json::obj(vec![
            ("isIncomplete", Json::Bool(false)),
            ("items", Json::Arr(items)),
        ]))
    }

    /// 光标处标识符名（纯词法：idents 只含 Tok::Ident，关键字/字符串不算）。
    fn ident_name_at(&self, params: &Json) -> Option<String> {
        let (uri, line, col) = pos_params(params)?;
        let doc = self.docs.get(&uri)?;
        let off = byte_of_lsp(&doc.text, &doc.starts, line, col);
        word_in(&doc.idents, off)
    }

    fn on_references(&self, params: &Json) -> Reply {
        let Some(name) = self.ident_name_at(params) else {
            return Reply::ok(Json::Arr(Vec::new()));
        };
        // 遍历所有打开文档，收集同名标识符的每个出现位置。
        // HashMap 迭代顺序不定，排序保证结果稳定（按 uri 再按偏移量）。
        let mut locs: Vec<(String, usize, Json)> = Vec::new();
        for (uri, doc) in &self.docs {
            for (_, sp) in &doc.idents {
                if doc.text[sp.start..sp.end] == name {
                    let loc = Json::obj(vec![
                        ("uri", Json::str(uri.clone())),
                        (
                            "range",
                            range_json(&doc.text, &doc.starts, *sp)
                                .get("range")
                                .cloned()
                                .unwrap_or(Json::Null),
                        ),
                    ]);
                    locs.push((uri.clone(), sp.start, loc));
                }
            }
        }
        locs.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)));
        Reply::ok(Json::Arr(locs.into_iter().map(|(_, _, loc)| loc).collect()))
    }

    fn on_rename(&self, params: &Json) -> Reply {
        let Some(name) = self.ident_name_at(params) else {
            return Reply::ok(Json::Null);
        };
        let new_name = params.get("newName").and_then(|v| v.as_str()).unwrap_or("");
        if new_name.is_empty() {
            return Reply::ok(Json::Null);
        }
        // 同名标识符批量替换。注意：纯词法匹配，不同作用域的同名变量会一起改，
        // 这是 v0 的已知局限（无作用域感知的符号表），写在教程里。
        let mut changes: Vec<(String, Json)> = Vec::new();
        for (uri, doc) in &self.docs {
            let mut edits = Vec::new();
            for (_, sp) in &doc.idents {
                if doc.text[sp.start..sp.end] == name {
                    edits.push(Json::obj(vec![
                        (
                            "range",
                            range_json(&doc.text, &doc.starts, *sp)
                                .get("range")
                                .cloned()
                                .unwrap_or(Json::Null),
                        ),
                        ("newText", Json::str(new_name.to_string())),
                    ]));
                }
            }
            if !edits.is_empty() {
                changes.push((uri.clone(), Json::Arr(edits)));
            }
        }
        changes.sort_by(|a, b| a.0.cmp(&b.0));
        let pairs: Vec<(&str, Json)> = changes
            .iter()
            .map(|(uri, edits)| (uri.as_str(), edits.clone()))
            .collect();
        Reply::ok(Json::obj(vec![("changes", Json::obj(pairs))]))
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
                (
                    "start",
                    Json::obj(vec![("line", Json::num(fs)), ("character", Json::num(cs))]),
                ),
                (
                    "end",
                    Json::obj(vec![("line", Json::num(fe)), ("character", Json::num(ce))]),
                ),
            ]),
        ),
        (
            "selectionRange",
            Json::obj(vec![
                (
                    "start",
                    Json::obj(vec![("line", Json::num(ns)), ("character", Json::num(nc))]),
                ),
                (
                    "end",
                    Json::obj(vec![("line", Json::num(ne)), ("character", Json::num(ec))]),
                ),
            ]),
        ),
        ("children", Json::Arr(children)),
    ])
}

fn word_at<'a>(idents: &'a [(String, Span)], off: usize) -> Option<(&'a str, Span)> {
    let (n, sp) = idents
        .iter()
        .find(|(_, sp)| off >= sp.start && off < sp.end)
        .or_else(|| {
            idents
                .iter()
                .find(|(_, sp)| off > sp.start && off <= sp.end)
        })?;
    Some((n.as_str(), *sp))
}

fn word_in(idents: &[(String, Span)], off: usize) -> Option<String> {
    word_at(idents, off).map(|(n, _)| n.to_string())
}

/// 局部量 hover 的详情：`名字: 类型`。
/// 单文件分析不展开 core 依赖，`Json` 这类导入类型解析不到时 sema 会给出
/// `Ty::Error`（渲染成 `<错误>` / `&<错误>`）；这时不把 `<错误>` 当类型给用户看，
/// 退回源码里手写的类型标注（`let user: Json` / 形参 `j: &Json`），没写标注就只显示名字。
fn local_detail(doc: &Doc, def: &crate::sema::LocalSym) -> String {
    let ty = if def.ty.contains("<错误>") {
        written_type_after(&doc.text, def.decl_span.end)
    } else {
        Some(def.ty.clone())
    };
    match ty {
        Some(t) => format!("{}: {}", def.name, t),
        None => def.name.clone(),
    }
}

/// 声明处名字之后紧跟的 `: 类型` 原文（`let x: Json = …`、形参 `j: &Json,`）。
/// 只用于类型解析失败时的 hover 降级，取到边界符（`=` `,` `)` `{` `;` 换行）为止。
fn written_type_after(text: &str, from: usize) -> Option<String> {
    let rest = text.get(from..)?.trim_start();
    let rest = rest.strip_prefix(':')?;
    let end = rest
        .find(|c: char| matches!(c, '=' | ',' | ')' | '{' | ';' | '\n'))
        .unwrap_or(rest.len());
    let t = rest[..end].trim();
    (!t.is_empty()).then(|| t.to_string())
}

// ---------------------------------------------------------------------------
// 自动补全
// ---------------------------------------------------------------------------

/// 一条补全候选：`(标签, 简述)`。
/// `textDocument/completion` 的 kind 用 LSP CompletionItemKind（14=关键字、3=函数、
/// 2=方法、22=结构体、13=枚举、20=枚举成员、6=变量、21=常量、8=接口）；
/// 文档大纲（SymbolKind）另用上面的 `SK_*` 值，两套不要混。
///
/// 词表显式列出而非从词法器反射：Rust 没有枚举 variant 的运行时遍历，
/// 单测 `completion_covers_all_keywords` 会从 lexer 的 keyword() 反查，
/// 新增关键字而忘了补这里时会红，兼顾抗漂移。
const COMPLETION_KEYWORDS: &[(&str, &str)] = &[
    ("fn", "函数"),
    ("let", "绑定"),
    ("mut", "可变"),
    ("struct", "结构体"),
    ("enum", "枚举"),
    ("impl", "实现"),
    ("trait", "trait"),
    ("copy", "可复制声明"),
    ("mod", "模块"),
    ("use", "导入"),
    ("pub", "公开"),
    ("const", "常量"),
    ("defer", "延迟执行"),
    ("errdefer", "仅在错误退出时执行"),
    ("return", "返回"),
    ("if", "条件"),
    ("else", "否则"),
    ("match", "匹配"),
    ("while", "循环"),
    ("loop", "循环"),
    ("for", "遍历"),
    ("in", "遍历于"),
    ("break", "跳出"),
    ("continue", "继续"),
    ("true", "真"),
    ("false", "假"),
    ("self", "自身"),
    ("as", "转换"),
    ("dyn", "动态分发（保留）"),
    ("move", "移动（保留）"),
    ("ref", "引用（保留）"),
    ("where", "约束（保留）"),
    ("async", "异步"),
    ("await", "等待"),
    ("unsafe", "不安全（保留）"),
    ("spawn_thread", "起线程"),
    ("spawn", "派生任务"),
    ("spawn_blocking", "提交阻塞池"),
    ("task_group", "任务组"),
    ("blocking", "阻塞标注"),
];

/// 内建类型与常用全局函数/常量。kind：类型用 8（接口），函数 3，枚举成员 20。
const COMPLETION_BUILTINS: &[(&str, i64, &str)] = &[
    ("i8", CK_INTERFACE, "8 位整数（v0 未完整支持）"),
    ("i16", CK_INTERFACE, "16 位整数（v0 未完整支持）"),
    ("i32", CK_INTERFACE, "32 位整数"),
    ("i64", CK_INTERFACE, "64 位整数"),
    ("isize", CK_INTERFACE, "指针宽整数（v0 未完整支持）"),
    ("u8", CK_INTERFACE, "8 位无符号（v0 未完整支持）"),
    ("u16", CK_INTERFACE, "16 位无符号（v0 未完整支持）"),
    ("u32", CK_INTERFACE, "32 位无符号"),
    ("u64", CK_INTERFACE, "64 位无符号"),
    ("usize", CK_INTERFACE, "指针宽无符号"),
    ("f32", CK_INTERFACE, "单精度浮点"),
    ("f64", CK_INTERFACE, "双精度浮点"),
    ("bool", CK_INTERFACE, "布尔"),
    ("char", CK_INTERFACE, "字符"),
    ("str", CK_INTERFACE, "字符串"),
    ("Vec", CK_INTERFACE, "向量"),
    ("Map", CK_INTERFACE, "映射"),
    ("Set", CK_INTERFACE, "集合"),
    ("Option", CK_INTERFACE, "可选值"),
    ("Result", CK_INTERFACE, "结果"),
    ("Some", CK_ENUM_MEMBER, "Some"),
    ("None", CK_ENUM_MEMBER, "None"),
    ("Ok", CK_ENUM_MEMBER, "Result::Ok"),
    ("Err", CK_ENUM_MEMBER, "Result::Err"),
    ("print", CK_FUNCTION, "打印"),
    ("println", CK_FUNCTION, "打印并换行"),
    ("assert", CK_FUNCTION, "断言"),
    ("assert_eq", CK_FUNCTION, "相等断言"),
    ("panic", CK_FUNCTION, "触发 panic"),
    ("args", CK_FUNCTION, "程序参数"),
    ("yield_now", CK_FUNCTION, "挂起一次"),
    ("sleep", CK_FUNCTION, "异步睡眠"),
    ("with_timeout", CK_FUNCTION, "超时组合子"),
    ("race", CK_FUNCTION, "竞速组合子"),
    ("read_file", CK_FUNCTION, "读文件"),
    ("write_file", CK_FUNCTION, "写文件"),
    ("env", CK_FUNCTION, "读环境变量"),
    ("random", CK_FUNCTION, "随机数"),
    ("unix_ms", CK_FUNCTION, "墙钟毫秒"),
];

/// 光标处正在输入的前缀：取光标前一个标识符 token 的 span 到光标的文本。
/// 若光标不在标识符中间（刚敲完空格/点/括号），返回空串（列全部候选）。
fn prefix_at(text: &str, starts: &[usize], line: u32, col: u32) -> String {
    let off = byte_of_lsp(text, starts, line, col);
    let line_idx = (line as usize).min(starts.len().saturating_sub(1));
    let ls = starts[line_idx];
    let before = &text[ls..off];
    let mut prefix = String::new();
    for ch in before.chars().rev() {
        if ch.is_alphanumeric() || ch == '_' {
            prefix.push(ch);
        } else {
            break;
        }
    }
    prefix.chars().rev().collect()
}

/// 收集补全项：关键字 + 内建 + 当前文档符号，按前缀过滤，去重、截断。
fn completion_items(doc: &Doc, prefix: &str) -> Vec<Json> {
    fn push(
        out: &mut Vec<Json>,
        seen: &mut std::collections::HashSet<String>,
        prefix: &str,
        label: &str,
        kind: i64,
        detail: &str,
    ) {
        if !label.starts_with(prefix) || label.is_empty() || !seen.insert(label.to_string()) {
            return;
        }
        out.push(Json::obj(vec![
            ("label", Json::str(label.to_string())),
            ("kind", Json::num(kind)),
            ("detail", Json::str(detail.to_string())),
        ]));
    }

    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for (name, detail) in COMPLETION_KEYWORDS {
        push(&mut out, &mut seen, prefix, name, CK_KEYWORD, detail);
    }
    for (name, kind, detail) in COMPLETION_BUILTINS {
        push(&mut out, &mut seen, prefix, name, *kind, detail);
    }
    // 文档符号递归收集；名字不匹配仍要递归进 children（子符号可能匹配）。
    fn push_syms(
        syms: &[Symbol],
        out: &mut Vec<Json>,
        seen: &mut std::collections::HashSet<String>,
        prefix: &str,
    ) {
        for s in syms {
            if !s.name.starts_with(prefix) || !seen.insert(s.name.clone()) {
                // 名字不匹配仍要递归进 children（子符号可能匹配）
            } else {
                out.push(Json::obj(vec![
                    ("label", Json::str(s.name.clone())),
                    ("kind", Json::num(completion_kind(s.kind))),
                    ("detail", Json::str(s.detail.clone())),
                ]));
            }
            push_syms(&s.children, out, seen, prefix);
        }
    }
    push_syms(&doc.syms, &mut out, &mut seen, prefix);
    out.truncate(100); // 防止空前缀时列表过大
    out
}

// ---------------------------------------------------------------------------
// 跨文件符号解析
// ---------------------------------------------------------------------------

/// `file:///a/b.lx` → `/a/b.lx`；非 file scheme 返回 None。
fn uri_to_path(uri: &str) -> Option<String> {
    let rest = uri.strip_prefix("file://")?;
    // Windows：`file:///C:/x` 的 rest 是 `/C:/x`，去掉开头的斜杠
    if rest.starts_with('/') && rest.as_bytes().get(2) == Some(&b':') {
        return Some(rest[1..].to_string());
    }
    Some(rest.to_string())
}

/// `/a/b.lx` → `file:///a/b.lx`；Windows `C:/x` → `file:///C:/x`。
/// 先 normalize：调用方可能传 `C:\x` 或 `C:/x`，统一成同一种 URI 形式，
/// 否则 Overlay::read 用规范化路径生成的 URI 找不到按原始路径打开的文档。
fn path_to_uri(path: &str) -> String {
    let path = crate::paths::normalize(path);
    if path.starts_with('/') {
        format!("file://{path}")
    } else {
        format!("file:///{path}")
    }
}

fn parent_dir(path: &str) -> Option<String> {
    match crate::paths::parent(path) {
        d if d == "." => None,
        d => Some(d),
    }
}

/// 光标落在 `use` 路径的第几段上（返回 `imp.path` 的下标）。
/// 不在任何段上（比如点在 `use` 关键字上）时按末段处理。
fn import_part_index(doc: &Doc, imp: &Import, off: usize) -> usize {
    let mut expect = 0usize;
    while expect < imp.path.len() && matches!(imp.path[expect].as_str(), "@" | "self" | "super") {
        expect += 1;
    }
    for (name, sp) in &doc.idents {
        if sp.start < imp.span.start || sp.end > imp.span.end || expect >= imp.path.len() {
            continue;
        }
        if *name != imp.path[expect] {
            continue;
        }
        if off >= sp.start && off <= sp.end {
            return expect;
        }
        expect += 1;
    }
    imp.path.len().saturating_sub(1)
}

/// 光标落在限定路径的第几段上（段号从 0 起）。
fn part_index_at(doc: &Doc, qp: &QualifiedPath, off: usize) -> Option<usize> {
    let mut idx = 0usize;
    for (name, sp) in &doc.idents {
        if sp.start < qp.span.start || sp.end > qp.span.end || idx >= qp.parts.len() {
            continue;
        }
        if *name != qp.parts[idx] {
            continue;
        }
        if off >= sp.start && off <= sp.end {
            return Some(idx);
        }
        idx += 1;
    }
    None
}

/// 光标 off 落在哪个限定路径上（`a::b::c`），返回路径段。
fn qualified_path_at<'a>(paths: &'a [QualifiedPath], off: usize) -> Option<&'a QualifiedPath> {
    paths
        .iter()
        .find(|p| off >= p.span.start && off < p.span.end)
        .or_else(|| {
            paths
                .iter()
                .find(|p| off > p.span.start && off <= p.span.end)
        })
}

/// 跳转解析结果：目标 uri + 目标文档原文（同文件时为空）+ 符号 span + hover 详情。
struct Target {
    uri: String,
    /// 跨文件时为目标文档原文，同文件时为 None（调用方用当前 doc）
    text: Option<String>,
    span: Span,
    detail: String,
}

impl Server {
    /// 解析光标处的符号，可能命中多处（方法调用在标准库多文件里有同名实现）。
    /// 优先级：`use` 行 → 当前文件符号 → `use` 裸名 → 内建方法调用（core）→ 限定路径。
    fn resolve_targets(&self, uri: &str, off: usize) -> Vec<Target> {
        let Some(doc) = self.docs.get(uri) else {
            return Vec::new();
        };
        let Some(path) = uri_to_path(uri) else {
            return Vec::new();
        };
        // 0) 光标在 `use` 语句上：直接跳到被导入的东西
        if let Some(imp) = doc
            .imports
            .iter()
            .find(|i| off >= i.span.start && off <= i.span.end)
        {
            let upto = import_part_index(doc, imp, off) + 1;
            if upto >= 2 {
                if let Some(t) = self.resolve_segs(&path, &imp.path[..upto]) {
                    return vec![t];
                }
            }
        }
        // 1) 当前文件：单个标识符命中符号表
        if let Some(name) = word_in(&doc.idents, off) {
            // 1a) 局部量（let / 形参 / 模式绑定 / self）优先：局部遮蔽顶层符号。
            // 引用表按 span 命中，声明处也按 decl_span 命中（点声明跳自己、hover 出类型）。
            if let Some(t) = Self::local_target(doc, off, uri) {
                return vec![t];
            }
            if let Some(sym) = Self::find_sym(doc, &name) {
                return vec![Target {
                    uri: uri.to_string(),
                    text: None,
                    span: sym.name_span,
                    detail: sym.detail.clone(),
                }];
            }
            // 1b) 裸名来自 `use`：跳到导入处定义的符号（跨文件）
            if let Some(imp) = doc.imports.iter().find(|i| i.name == name) {
                if let Some(t) = self.resolve_segs(&path, &imp.path) {
                    return vec![t];
                }
            }
            // 1c) 方法调用（`recv.method(`）且本地未命中：兜底到标准库 impl 表
            if method_call_name(doc, off).is_some() {
                return self.core_method_targets(&name);
            }
        }
        // 2) 跨文件：光标落在限定路径 a::b::c 上，只解析到光标所在的那一段
        if let Some(qp) = qualified_path_at(&doc.paths, off) {
            let upto = part_index_at(doc, qp, off)
                .map(|i| i + 1)
                .unwrap_or(qp.parts.len());
            if upto >= 2 {
                if let Some(t) = self.resolve_segs(&path, &qp.parts[..upto]) {
                    return vec![t];
                }
            }
        }
        Vec::new()
    }

    /// 在标准库源码里找同名方法定义（`recv.method(...)` 本地未命中时的兜底）。
    /// 遍历 `core/<name>.lx` 的全部符号（含 impl 内的方法），返回所有命中；
    /// core 源码不可达（安装版二进制）时返回空。
    fn core_method_targets(&self, name: &str) -> Vec<Target> {
        let Some(root) = self.core_root.clone() else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for (fname, _) in crate::module::CORE_FILES {
            let file = crate::paths::join(&root, &format!("{fname}.lx"));
            let Some(text) = self.resolver.read(&file) else {
                continue;
            };
            collect_named(&analyze(&text).syms, name, &file, &text, &mut out);
        }
        out
    }

    /// 把一条路径（可能以 `@` / `self` / `super` / 依赖别名 / `core` 开头）解析到定义处。
    fn resolve_segs(&self, from: &str, segs: &[String]) -> Option<Target> {
        let (anchor, rest) = anchor_of(&self.core_root, from, segs)?;
        if rest.is_empty() {
            // 整个路径就是一个模块：依赖是库根文件，包内是空路径（不跳）
            return match &anchor {
                Anchor::Lib(lib) => self.target_at_file(lib, 0, String::new()),
                Anchor::Dir(_) => None,
            };
        }
        // 从最深的前缀往浅处试：rest[..k] 是模块文件，rest[k..] 是文件里的名字链
        for k in (0..rest.len()).rev() {
            let Some(file) = module_file_for(&anchor, &rest[..k]) else {
                continue;
            };
            if self.resolver.read(&file).is_none() {
                continue;
            }
            let text = self.resolver.read(&file)?;
            let target_doc = analyze(&text);
            if let Some((span, detail)) = find_chain(&target_doc, &rest[k..]) {
                return Some(Target {
                    uri: path_to_uri(&file),
                    text: Some(text),
                    span,
                    detail,
                });
            }
        }
        // 整条都是模块：跳模块文件首行
        let file = module_file_for(&anchor, &rest)?;
        self.target_at_file(&file, 0, String::new())
    }

    /// 跨文件跳转：`file` 的 `off` 处（模块级跳转用 0）。
    fn target_at_file(&self, file: &str, off: usize, detail: String) -> Option<Target> {
        let text = self.resolver.read(file)?;
        Some(Target {
            uri: path_to_uri(file),
            text: Some(text),
            span: Span::new(off, off),
            detail,
        })
    }
}

/// 模块树锚点。
enum Anchor {
    /// 包根目录：`@`、`self::`、`super::`、裸首段都从这里的模块树找
    Dir(String),
    /// 依赖包的库根文件：别名后的段属于依赖包，根是它的库根文件
    Lib(String),
}

/// 把 `segs` 拆成"锚点 + 包内剩余段"。
fn anchor_of(
    core_root: &Option<String>,
    from: &str,
    segs: &[String],
) -> Option<(Anchor, Vec<String>)> {
    let mut rest: Vec<String> = segs.to_vec();
    let first = rest.first()?.clone();
    let root = pkg_root_dir(from);
    let anchor = match first.as_str() {
        // `core` 是编译器保留的标准库命名空间（用户定义自己的 core 报 LX0295），
        // 解析到标准库源码目录，而不是包内恰好同名的目录
        "core" if core_root.is_some() => {
            rest.remove(0);
            Anchor::Dir(core_root.clone().unwrap())
        }
        "@" => {
            rest.remove(0);
            Anchor::Dir(root.clone())
        }
        "self" => {
            rest.remove(0);
            Anchor::Dir(module_dir(from, &root))
        }
        "super" => {
            let mut dir = module_dir(from, &root);
            while rest.first().map(|s| s.as_str()) == Some("super") {
                rest.remove(0);
                let up = parent_dir(&dir)?;
                // 不越过包根
                dir = if up.len() < root.len() {
                    root.clone()
                } else {
                    up
                };
            }
            Anchor::Dir(dir)
        }
        _ => match dep_lib(&root, &first) {
            Some(lib) => {
                rest.remove(0);
                Anchor::Lib(lib)
            }
            None => Anchor::Dir(root),
        },
    };
    Some((anchor, rest))
}

/// 标准库源码根目录（`core/`）。编译期从 `CARGO_MANIFEST_DIR`（`crates/lx`）
/// 推导 `<仓库根>/core`；`LX_CORE_DIR` 环境变量优先，供源码树外的安装版覆盖。
/// 目录里连 `str.lx` 都没有就当作没有标准库源码——core 跳转降级为「不跳」，
/// 其余 LSP 功能不受影响。
fn core_root_dir() -> Option<String> {
    if let Ok(p) = std::env::var("LX_CORE_DIR") {
        if crate::paths::is_file(&crate::paths::join(&p, "str.lx")) {
            return Some(p);
        }
    }
    let manifest = option_env!("CARGO_MANIFEST_DIR")?;
    let d = crate::paths::join(manifest, "../../core");
    if crate::paths::is_file(&crate::paths::join(&d, "str.lx")) {
        Some(d)
    } else {
        None
    }
}

/// 包根目录：从文件所在目录逐级上找 `lx.toml`；没有清单就当作单文件包。
fn pkg_root_dir(from: &str) -> String {
    let start = match parent_dir(from) {
        Some(d) => d,
        None => return ".".to_string(),
    };
    let mut dir = start.clone();
    for _ in 0..8 {
        if crate::paths::is_file(&crate::paths::join(&dir, "lx.toml")) {
            return dir;
        }
        match parent_dir(&dir) {
            Some(up) if up != dir => dir = up,
            _ => break,
        }
    }
    start
}

/// 文件所在模块目录（相对包根）。
fn module_dir(from: &str, root: &str) -> String {
    let rel = from.strip_prefix(root).unwrap_or(from);
    let rel = rel.trim_start_matches('/');
    match rel.rfind('/') {
        Some(0) | None => root.to_string(),
        Some(i) => format!("{root}/{}", &rel[..i]),
    }
}

/// 依赖别名 → 依赖包的库根文件。
fn dep_lib(root: &str, alias: &str) -> Option<String> {
    let man = crate::manifest::load_dir(root).ok()?;
    let spec = man.deps.get(alias)?;
    let dir = crate::manifest::resolve_dep_dir(root, spec).ok()?;
    let dep = crate::manifest::load_dir(&dir).ok()?;
    Some(dep.lib_file(&dir))
}

/// `prefix` 对应的模块文件；`Lib` 锚点的空前缀就是库根文件本身。
fn module_file_for(anchor: &Anchor, prefix: &[String]) -> Option<String> {
    match anchor {
        Anchor::Lib(lib) => {
            if prefix.is_empty() {
                Some(lib.clone())
            } else {
                let dir = parent_dir(lib)?;
                Some(crate::paths::join(
                    &dir,
                    &format!("{}.lx", prefix.join("/")),
                ))
            }
        }
        Anchor::Dir(dir) => {
            if prefix.is_empty() {
                None
            } else {
                Some(crate::paths::join(dir, &format!("{}.lx", prefix.join("/"))))
            }
        }
    }
}

/// 在 `doc` 里沿名字链（结构体/枚举的成员）找最终符号。
fn find_chain(doc: &Doc, names: &[String]) -> Option<(Span, String)> {
    let mut level: &[Symbol] = &doc.syms;
    let mut last: Option<&Symbol> = None;
    for n in names {
        let found = level.iter().find(|s| &s.name == n)?;
        last = Some(found);
        level = &found.children;
    }
    let s = last?;
    Some((s.name_span, s.detail.clone()))
}

/// 在符号树里递归找 `name`，命中即收集（core 方法兜底用）。
fn collect_named(syms: &[Symbol], name: &str, file: &str, text: &str, out: &mut Vec<Target>) {
    for s in syms {
        if s.name == name {
            out.push(Target {
                uri: path_to_uri(file),
                text: Some(text.to_string()),
                span: s.name_span,
                detail: s.detail.clone(),
            });
        }
        collect_named(&s.children, name, file, text, out);
    }
}

/// 光标处是不是方法调用名（`recv.method(`）：标识符前紧跟 `.`、
/// 其后紧跟 `(`。字段访问（`v.len`）与区间（`a..b`）都不算。
fn method_call_name(doc: &Doc, off: usize) -> Option<String> {
    let (name, sp) = doc
        .idents
        .iter()
        .find(|(_, sp)| off >= sp.start && off < sp.end)
        .or_else(|| {
            doc.idents
                .iter()
                .find(|(_, sp)| off > sp.start && off <= sp.end)
        })?
        .clone();
    let before = doc.text[..sp.start].trim_end_matches([' ', '\t']);
    if !before.ends_with('.') || before.ends_with("..") {
        return None;
    }
    let after = doc.text[sp.end..].trim_start_matches([' ', '\t']);
    if !after.starts_with('(') {
        return None;
    }
    Some(name)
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
                            Json::obj(vec![("line", Json::num(sl)), ("character", Json::num(sc))]),
                        ),
                        (
                            "end",
                            Json::obj(vec![("line", Json::num(el)), ("character", Json::num(ec))]),
                        ),
                    ]),
                ),
                // LSP: 1=Error, 2=Warning；与 CLI 的 `Diag::is_warning()`（`W` 前缀）同口径，
                // 否则 `W0121` 这类告警在终端是黄色、在编辑器里却是红色错误波浪线。
                (
                    "severity",
                    Json::num(if d.is_warning() { 2i64 } else { 1i64 }),
                ),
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
        if let Some(v) = t
            .strip_prefix("Content-Length:")
            .or_else(|| t.strip_prefix("content-length:"))
        {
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
    msg.get("method").and_then(|m| m.as_str()) == Some("exit")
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
        assert_eq!(
            json_parse(r#"{"id":42}"#)
                .unwrap()
                .get("id")
                .unwrap()
                .to_string(),
            "42"
        );
    }

    #[test]
    fn utf16_columns_count_bmp_and_astral() {
        let src = "let 名字 = 1\nlet x = 2\n";
        let starts = line_starts(src);
        // 第 2 行第 0 列
        assert_eq!(lsp_pos_of(src, &starts, starts[1] + 4,), (1, 4));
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
        let req =
            json_parse(r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#).unwrap();
        let rep = srv.handle(&req);
        let resp = rep.response.expect("应有 result");
        let caps = resp.get("capabilities").expect("capabilities");
        assert_eq!(caps.get("hoverProvider"), Some(&Json::Bool(true)));
        let expected_triggers: Vec<Json> =
            COMPLETION_TRIGGERS.iter().map(|t| Json::str(*t)).collect();
        assert_eq!(
            caps.get("completionProvider"),
            Some(&Json::obj(vec![(
                "triggerCharacters",
                Json::Arr(expected_triggers),
            )]))
        );
        assert_eq!(
            caps.get("textDocumentSync").and_then(|v| v.as_i64()),
            Some(1)
        );
    }

    /// 从一次 completion 请求的响应里取所有 label。
    fn completion_labels(rep: Reply) -> Vec<String> {
        let resp = rep.response.expect("completion 应有 result");
        let Json::Arr(items) = resp.get("items").expect("items") else {
            panic!("items 应是数组");
        };
        items
            .iter()
            .filter_map(|it| it.get("label").and_then(|l| l.as_str()).map(str::to_string))
            .collect()
    }

    #[test]
    fn completion_filters_by_prefix_and_includes_symbols() {
        let mut srv = Server::new();
        // 第 0 行有符号 prepare；第 1 行末尾的 `pri` 用于测前缀过滤。
        open_src(&mut srv, "fn prepare() {}\nfn main() { let x = 1; pri }");
        // `pri` 在第 1 行列 23..26，光标放列 26（词尾）→ 前缀 pri
        let labels =
            completion_labels(srv.handle(&pos_request(30, "textDocument/completion", 1, 26)));
        assert!(
            labels.contains(&"print".to_string()),
            "应有 print：{labels:?}"
        );
        assert!(
            labels.contains(&"println".to_string()),
            "应有 println：{labels:?}"
        );
        assert!(
            labels.iter().all(|l| l.starts_with("pri")),
            "全部应以 pri 开头：{labels:?}"
        );
        assert!(!labels.contains(&"fn".to_string()), "fn 不以 pri 开头");

        // 前缀 `pre` 命中文档符号 prepare：另开一份含 `pre` 光标词的源码
        let mut srv2 = Server::new();
        open_src(&mut srv2, "fn prepare() {}\nfn main() { pre }");
        let labels =
            completion_labels(srv2.handle(&pos_request(31, "textDocument/completion", 1, 15)));
        assert!(
            labels.contains(&"prepare".to_string()),
            "应含文档符号 prepare：{labels:?}"
        );
        assert!(
            labels.iter().all(|l| l.starts_with("pre")),
            "全部应以 pre 开头：{labels:?}"
        );
    }

    #[test]
    fn completion_empty_prefix_lists_keywords_and_builtins() {
        let mut srv = Server::new();
        open_src(&mut srv, "fn main() {  }");
        // 光标在行首之后空白处：前缀为空，列出全部候选（截断到 100）
        let labels =
            completion_labels(srv.handle(&pos_request(32, "textDocument/completion", 0, 0)));
        assert!(labels.contains(&"fn".to_string()), "应含关键字 fn");
        assert!(labels.contains(&"i32".to_string()), "应含内建类型 i32");
        assert!(labels.contains(&"main".to_string()), "应含文档符号 main");
        // 去重：同一个名字只出现一次
        let uniq: std::collections::HashSet<&String> = labels.iter().collect();
        assert_eq!(uniq.len(), labels.len(), "不应有重复 label");
    }

    /// 抗漂移：lexer 认得的关键字，补全词表都要覆盖（保留字也算）。
    #[test]
    fn completion_covers_all_keywords() {
        let words: std::collections::HashSet<&str> =
            COMPLETION_KEYWORDS.iter().map(|(w, _)| *w).collect();
        for kw in [
            "fn",
            "let",
            "mut",
            "struct",
            "enum",
            "impl",
            "trait",
            "copy",
            "mod",
            "use",
            "pub",
            "const",
            "defer",
            "errdefer",
            "return",
            "if",
            "else",
            "match",
            "while",
            "loop",
            "for",
            "in",
            "break",
            "continue",
            "true",
            "false",
            "self",
            "as",
            "dyn",
            "move",
            "ref",
            "where",
            "async",
            "await",
            "unsafe",
            "spawn_thread",
            "spawn",
            "spawn_blocking",
            "task_group",
            "blocking",
        ] {
            assert!(words.contains(kw), "补全词表缺关键字 {kw}");
            assert!(
                crate::lexer::keyword(kw).is_some(),
                "测试关键字 {kw} 应被 lexer 认可"
            );
        }
    }

    fn pos_request(id: i64, method: &str, line: u32, ch: u32) -> Json {
        Json::obj(vec![
            ("jsonrpc", Json::str("2.0")),
            ("id", Json::num(id)),
            ("method", Json::str(method)),
            (
                "params",
                Json::obj(vec![
                    (
                        "textDocument",
                        Json::obj(vec![("uri", Json::str("file:///t.lx"))]),
                    ),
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
    fn non_lx_document_is_ignored_without_analysis() {
        let mut srv = Server::new();
        let params = json_parse(
            "{\"textDocument\":{\"uri\":\"file:///proj/ast.rs\",\"languageId\":\"rust\",\"version\":1,\"text\":\"fn main( { let x = \\\"not lx\\\"; }\"}}",
        )
        .unwrap();
        let req = Json::obj(vec![
            ("jsonrpc", Json::str("2.0")),
            ("method", Json::str("textDocument/didOpen")),
            ("params", params),
        ]);
        let rep = srv.handle(&req);
        assert_eq!(rep.notify.len(), 1);
        let (method, note) = &rep.notify[0];
        assert_eq!(method, "textDocument/publishDiagnostics");
        assert!(matches!(note.get("diagnostics"), Some(Json::Arr(xs)) if xs.is_empty()));
        assert!(!srv.docs.contains_key("file:///proj/ast.rs"));
    }

    #[test]
    fn didopen_publishes_diagnostics_and_symbols_work() {
        let mut srv = Server::new();
        let src = "struct P { x: i32 }\nfn score(p: P): i32 { p.x }\nfn main() { println(score(P { x: 1 })) }\n";
        let notify = open_src(&mut srv, src);
        // 诊断（应为空：程序合法）
        let (_, params) = &notify[0];
        assert_eq!(
            params.get("diagnostics").map(|d| match d {
                Json::Arr(xs) => xs.len(),
                _ => usize::MAX,
            }),
            Some(0)
        );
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
        assert_eq!(
            item.get("uri").and_then(|u| u.as_str()),
            Some("file:///t.lx")
        );
        let start = item
            .get("range")
            .and_then(|r| r.get("start"))
            .expect("range.start");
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
        assert!(
            names.contains(&"score".to_string()) && names.contains(&"P".to_string()),
            "实际：{names:?}"
        );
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
        let val = r
            .get("contents")
            .and_then(|c| c.get("value"))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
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
        assert!(
            xs[0]
                .get("code")
                .and_then(|c| c.as_str())
                .unwrap_or("")
                .starts_with("LX")
        );
        assert_eq!(xs[0].get("severity").and_then(|v| v.as_i64()), Some(1));
    }

    #[test]
    fn warning_code_publishes_warning_severity() {
        let mut srv = Server::new();
        let src = "fn maybe(): i32? {\n    Some(2)\n}\nfn main() {\n    maybe()\n    println(\"ok\")\n}\n";
        let notify = open_src(&mut srv, src);
        let (_, params) = &notify[0];
        let xs = match params.get("diagnostics").expect("diagnostics") {
            Json::Arr(xs) => xs.clone(),
            other => panic!("{other:?}"),
        };
        let w = xs
            .iter()
            .find(|d| {
                d.get("code")
                    .and_then(|c| c.as_str())
                    .is_some_and(|c| c == "W0121")
            })
            .expect("应报 W0121");
        // CLI 把 W0121 当告警；LSP 必须发 Warning(2) 而不是 Error(1)，
        // 否则编辑器画红色波浪线，与终端的黄色 warning 不一致。
        assert_eq!(w.get("severity").and_then(|v| v.as_i64()), Some(2));
    }

    fn open_uri_src(srv: &mut Server, uri: &str, src: &str) -> Vec<(String, Json)> {
        let params = Json::obj(vec![(
            "textDocument",
            Json::obj(vec![
                ("uri", Json::str(uri)),
                ("version", Json::num(1)),
                ("text", Json::str(src.to_string())),
            ]),
        )]);
        let req = Json::obj(vec![
            ("jsonrpc", Json::str("2.0")),
            ("method", Json::str("textDocument/didOpen")),
            ("params", params),
        ]);
        srv.handle(&req).notify
    }

    fn diag_codes(notify: &[(String, Json)]) -> Vec<String> {
        let params = &notify[0].1;
        match params.get("diagnostics").expect("diagnostics") {
            Json::Arr(xs) => xs
                .iter()
                .map(|d| {
                    d.get("code")
                        .and_then(|c| c.as_str())
                        .unwrap_or("")
                        .to_string()
                })
                .collect(),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn at_paths_have_no_syntax_or_undefined_errors() {
        // 单文件 analyze 不认识 `@` 引用会报未定义名字；走模块展开后应全部消失。
        let mut srv = multi_file_server();
        let main = "file:///proj/main.lx";
        let src = files_main_text();
        let codes = diag_codes(&open_uri_src(&mut srv, main, &src));
        assert!(
            codes.iter().all(|c| !c.starts_with("LX1002")),
            "不应有语法误报：{codes:?}"
        );
        // 单文件分析作对照：跨文件符号必然未定义
        let single = analyze(&src);
        assert!(
            single.diags.iter().any(|d| d.code.starts_with("LX0206")),
            "单文件分析应报未定义名字，作为对照：{:?}",
            single.diags.iter().map(|d| &d.code).collect::<Vec<_>>()
        );
    }

    #[test]
    fn child_module_error_is_not_reported_on_parent_file() {
        // 子模块里制造一个类型错误：诊断 span 归 geom.lx，不应算到 main 头上。
        let main_src = "fn main() { @geom::f() }\n";
        let geom_src = "pub fn f() { let x: i32 = \"bad\" }\n";
        let mut files = std::collections::HashMap::new();
        files.insert("/proj/main.lx".to_string(), main_src.to_string());
        files.insert("/proj/geom.lx".to_string(), geom_src.to_string());
        let file_map = files.clone();
        let mut srv = Server::with_resolver(Box::new(MemResolver(files)));

        let main_codes = diag_codes(&open_uri_src(&mut srv, "file:///proj/main.lx", main_src));
        assert!(
            main_codes.is_empty(),
            "main 不应承载子模块错误：{main_codes:?}"
        );

        // 直接打开 geom.lx 则能看到自己的错误（用独立 server，避免上面的 doc 缓存干扰）
        let mut srv2 = Server::with_resolver(Box::new(MemResolver(file_map)));
        let geom_codes = diag_codes(&open_uri_src(&mut srv2, "file:///proj/geom.lx", geom_src));
        assert!(
            geom_codes.iter().any(|c| c.starts_with("LX")),
            "geom.lx 应能看到自己的类型错误：{geom_codes:?}"
        );
    }

    // ---- 跨文件跳转：内存文件系统 ----

    #[derive(Clone)]
    struct MemResolver(std::collections::HashMap<String, String>);

    impl Resolver for MemResolver {
        fn locate(&self, dir: &str, name: &str) -> Option<String> {
            for cand in [
                crate::paths::join(dir, &format!("{name}.lx")),
                crate::paths::join(dir, &format!("{name}/mod.lx")),
            ] {
                if self.0.contains_key(&cand) {
                    return Some(cand);
                }
            }
            None
        }
        fn read(&self, path: &str) -> Option<String> {
            self.0.get(path).cloned()
        }
        fn list_lx(&self, dir: &str) -> Vec<String> {
            let prefix = format!("{}/", crate::paths::normalize(dir).trim_end_matches('/'));
            let mut out: Vec<String> = self
                .0
                .keys()
                .filter(|k| k.ends_with(".lx") && crate::paths::normalize(k).starts_with(&prefix))
                .cloned()
                .collect();
            out.sort();
            out
        }
    }

    /// 模拟 didChange（full sync），返回本次产生的通知。
    fn change_uri_src(srv: &mut Server, uri: &str, src: &str) -> Vec<(String, Json)> {
        let params = Json::obj(vec![
            (
                "textDocument",
                Json::obj(vec![("uri", Json::str(uri)), ("version", Json::num(2))]),
            ),
            (
                "contentChanges",
                Json::Arr(vec![Json::obj(vec![("text", Json::str(src.to_string()))])]),
            ),
        ]);
        let req = Json::obj(vec![
            ("jsonrpc", Json::str("2.0")),
            ("method", Json::str("textDocument/didChange")),
            ("params", params),
        ]);
        srv.handle(&req).notify
    }

    /// 取出某个 uri 的 publishDiagnostics 里的诊断码列表。
    fn codes_for(notify: &[(String, Json)], uri: &str) -> Option<Vec<String>> {
        notify
            .iter()
            .find(|(method, p)| {
                method == "textDocument/publishDiagnostics"
                    && p.get("uri").and_then(|u| u.as_str()) == Some(uri)
            })
            .map(|(_, p)| match p.get("diagnostics") {
                Some(Json::Arr(xs)) => xs
                    .iter()
                    .map(|d| {
                        d.get("code")
                            .and_then(|c| c.as_str())
                            .unwrap_or("")
                            .to_string()
                    })
                    .collect(),
                _ => Vec::new(),
            })
    }

    #[test]
    fn editing_child_module_refreshes_open_parent() {
        let mut srv = multi_file_server();
        let main = "file:///proj/main.lx";
        let geom = "file:///proj/geom.lx";
        // 内容与磁盘一致时打开子模块，父文件诊断没有变化，不应重推。
        let same = "fn tri_area(base: i32, h: i32): i32 { base * h / 2 }\n";
        let n = open_uri_src(&mut srv, geom, same);
        assert!(codes_for(&n, main).is_none(), "诊断未变时不应给父文件重推");

        // 改名后父文件的 `geom::tri_area` 失效。这里**没有写磁盘**，
        // 父文件能算出错误正说明展开读的是编辑器缓冲区（Overlay）而不是磁盘旧内容。
        let n = change_uri_src(
            &mut srv,
            geom,
            "fn tri_area2(base: i32, h: i32): i32 { base * h / 2 }\n",
        );
        let codes = codes_for(&n, main).expect("父文件应收到重推的诊断");
        assert!(
            codes.iter().any(|c| c.starts_with("LX")),
            "父文件应报出未定义名字：{codes:?}"
        );
    }

    #[test]
    fn nested_module_edit_refreshes_through_chain() {
        let mut srv = multi_file_server();
        let main = "file:///proj/main.lx";
        let poly = "file:///proj/shape/poly.lx";
        // main -> shape -> poly：改最里层，main 的诊断要跟着变。
        let n = change_uri_src(&mut srv, poly, "fn name2(): str { \"x\" }\n");
        let codes = codes_for(&n, main).expect("main 经 shape 的传递依赖应收到诊断");
        assert!(!codes.is_empty(), "main 的 shape::poly::name 应变为未定义");
    }

    #[test]
    fn unrelated_file_edit_does_not_notify_parents() {
        let mut srv = multi_file_server();
        let other = "file:///proj/other.lx";
        let n = open_uri_src(&mut srv, other, "fn z(): i32 { 1 }\n");
        assert_eq!(n.len(), 1, "打开无关文件只应推自己的诊断");
        let n = change_uri_src(&mut srv, other, "fn z(): i32 { 2 }\n");
        assert_eq!(n.len(), 1, "无关文件的改动不应触发父文件重推");
    }

    fn multi_file_server() -> Server {
        let mut files = std::collections::HashMap::new();
        files.insert("/proj/main.lx".to_string(), files_main_text());
        files.insert(
            "/proj/geom.lx".to_string(),
            "fn tri_area(base: i32, h: i32): i32 { base * h / 2 }\n".to_string(),
        );
        files.insert(
            "/proj/shape.lx".to_string(),
            "pub struct Rect { w: i32, h: i32 }\npub fn make_rect(w: i32, h: i32): Rect { Rect { w, h } }\npub fn describe(): str { @shape::poly::name() }\n".to_string(),
        );
        files.insert(
            "/proj/shape/poly.lx".to_string(),
            "pub fn name(): str { \"rectangle\" }\n".to_string(),
        );
        let mut srv = Server::with_resolver(Box::new(MemResolver(files)));
        let params = Json::obj(vec![(
            "textDocument",
            Json::obj(vec![
                ("uri", Json::str("file:///proj/main.lx")),
                ("version", Json::num(1)),
                ("text", Json::str(files_main_text())),
            ]),
        )]);
        let req = Json::obj(vec![
            ("jsonrpc", Json::str("2.0")),
            ("method", Json::str("textDocument/didOpen")),
            ("params", params),
        ]);
        let _ = srv.handle(&req);
        srv
    }

    fn files_main_text() -> String {
        "use @geom::tri_area;\nuse @shape::make_rect;\nfn main() { @shape::poly::name() }\n"
            .to_string()
    }

    fn pos_at(uri: &str, id: i64, method: &str, line: u32, ch: u32) -> Json {
        Json::obj(vec![
            ("jsonrpc", Json::str("2.0")),
            ("id", Json::num(id)),
            ("method", Json::str(method)),
            (
                "params",
                Json::obj(vec![
                    ("textDocument", Json::obj(vec![("uri", Json::str(uri))])),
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

    /// 打开一份文档（`with_resolver` 的用例要自己塞进 docs）
    fn open_at(srv: &mut Server, uri: &str, src: &str) {
        let params = Json::obj(vec![(
            "textDocument",
            Json::obj(vec![
                ("uri", Json::str(uri)),
                ("version", Json::num(1)),
                ("text", Json::str(src)),
            ]),
        )]);
        let _ = srv.handle(&Json::obj(vec![
            ("jsonrpc", Json::str("2.0")),
            ("method", Json::str("textDocument/didOpen")),
            ("params", params),
        ]));
    }

    fn definition_loc(reply: Reply) -> (String, i64) {
        let arr = reply.response.expect("definition 结果");
        match &arr {
            Json::Arr(xs) => {
                let item = xs.first().expect("至少一个位置");
                let uri = item
                    .get("uri")
                    .and_then(|u| u.as_str())
                    .unwrap_or("")
                    .to_string();
                let line = item
                    .get("range")
                    .and_then(|r| r.get("start"))
                    .and_then(|s| s.get("line"))
                    .and_then(|v| v.as_i64())
                    .unwrap_or(-1);
                (uri, line)
            }
            other => panic!("应为数组：{other:?}"),
        }
    }

    #[test]
    fn cross_file_definition_single_and_nested() {
        let mut srv = multi_file_server();
        let main = "file:///proj/main.lx";
        // 第 3 行 `shape::make_rect(...)`：make_rect 起点
        let src = srv.docs[main].text.clone();
        let off = src.find("make_rect").unwrap();
        let (line, ch) = {
            let d = &srv.docs[main];
            lsp_pos_of(&d.text, &d.starts, off)
        };
        let (uri, ln) =
            definition_loc(srv.handle(&pos_at(main, 1, "textDocument/definition", line, ch)));
        assert_eq!(uri, "file:///proj/shape.lx");
        assert_eq!(ln, 1, "make_rect 在 shape.lx 第 2 行（0 基 1）");

        // `geom::tri_area`
        let off = src.find("tri_area").unwrap();
        let (line, ch) = {
            let d = &srv.docs[main];
            lsp_pos_of(&d.text, &d.starts, off)
        };
        let (uri, ln) =
            definition_loc(srv.handle(&pos_at(main, 2, "textDocument/definition", line, ch)));
        assert_eq!(uri, "file:///proj/geom.lx");
        assert_eq!(ln, 0);

        // 三层限定路径 `shape::poly::name` → shape/mod.lx → poly.lx
        let off = src.find("name()").unwrap();
        let (line, ch) = {
            let d = &srv.docs[main];
            lsp_pos_of(&d.text, &d.starts, off)
        };
        let (uri, ln) =
            definition_loc(srv.handle(&pos_at(main, 5, "textDocument/definition", line, ch)));
        assert_eq!(uri, "file:///proj/shape/poly.lx", "嵌套模块链应逐层 locate");
        assert_eq!(ln, 0);
    }

    #[test]
    fn cross_file_hover_uses_target_detail() {
        let mut srv = multi_file_server();
        let main = "file:///proj/main.lx";
        let src = srv.docs[main].text.clone();
        let off = src.find("make_rect").unwrap();
        let (line, ch) = {
            let d = &srv.docs[main];
            lsp_pos_of(&d.text, &d.starts, off)
        };
        let rep = srv.handle(&pos_at(main, 3, "textDocument/hover", line, ch));
        let val = rep
            .response
            .and_then(|r| {
                r.get("contents")
                    .and_then(|c| c.get("value"))
                    .and_then(|v| v.as_str())
                    .map(str::to_string)
            })
            .unwrap_or_default();
        assert!(
            val.contains("fn make_rect"),
            "跨文件 hover 应显示目标签名：{val}"
        );
    }

    #[test]
    fn inline_mod_still_resolves_in_same_file() {
        let mut srv = Server::new();
        let src = "mod util {\n    pub fn square(x: i32): i32 { x * x }\n}\nfn main() { println(util::square(5)) }\n";
        open_src(&mut srv, src);
        let off = src.rfind("square").unwrap();
        let (line, ch) = {
            let d = &srv.docs["file:///t.lx"];
            lsp_pos_of(&d.text, &d.starts, off)
        };
        let (uri, ln) = definition_loc(srv.handle(&pos_at(
            "file:///t.lx",
            4,
            "textDocument/definition",
            line,
            ch,
        )));
        assert_eq!(uri, "file:///t.lx", "inline mod 不应跨文件");
        assert_eq!(ln, 1, "square 声明在第 2 行（0 基 1）");
    }

    /// 裸名经 `use` 导入后跳转：`use @lib::fib;` + `fib(10)`
    #[test]
    fn imported_bare_name_jumps_to_source() {
        let mut files = std::collections::HashMap::new();
        files.insert(
            "/proj/lib.lx".to_string(),
            "pub fn fib(n: i32): i32 { n }\npub enum Color { Red, Blue }\n".to_string(),
        );
        files.insert(
            "/proj/main.lx".to_string(),
            "use @lib::fib;\nuse @lib::Color::Red;\nfn main() { fib(10) }\n".to_string(),
        );
        let mut srv = Server::with_resolver(Box::new(MemResolver(files)));
        let main = "file:///proj/main.lx";
        let src = "use @lib::fib;\nuse @lib::Color::Red;\nfn main() { fib(10) }\n";
        open_at(&mut srv, main, src);
        let (line, ch) = {
            let starts = line_starts(src);
            lsp_pos_of(src, &starts, src.rfind("fib").unwrap())
        };
        let rep = srv.handle(&pos_at(main, 1, "textDocument/definition", line, ch));
        let (uri, ln) = definition_loc(rep);
        assert_eq!(uri, "file:///proj/lib.lx");
        assert_eq!(ln, 0, "fib 在 lib.lx 第 1 行");

        // 枚举变体经 `use` 导入：光标在 use 行的 `Red` 上
        let (line, ch) = {
            let starts = line_starts(src);
            lsp_pos_of(src, &starts, src.find("Red").unwrap())
        };
        let rep = srv.handle(&pos_at(main, 2, "textDocument/definition", line, ch));
        let (uri, ln) = definition_loc(rep);
        assert_eq!(uri, "file:///proj/lib.lx");
        assert_eq!(ln, 1, "Red 是 Color 的变体，在 lib.lx 第 2 行");
    }

    /// `use` 行上的路径段本身也能跳（模块 vs 项）
    #[test]
    fn use_line_jumps_to_module_and_item() {
        let mut files = std::collections::HashMap::new();
        files.insert(
            "/proj/main.lx".to_string(),
            "use @geo::poly::tri_area;\nfn main() { tri_area(2, 3) }\n".to_string(),
        );
        files.insert(
            "/proj/geo/poly.lx".to_string(),
            "pub struct Tri { a: i32 }\npub fn tri_area(b: i32, h: i32): i32 { b * h / 2 }\n"
                .to_string(),
        );
        let mut srv = Server::with_resolver(Box::new(MemResolver(files)));
        let main = "file:///proj/main.lx";
        let src = "use @geo::poly::tri_area;\nfn main() { tri_area(2, 3) }\n";
        open_at(&mut srv, main, src);
        let starts = line_starts(src);

        // 末段是项：跳到 tri_area
        let (line, ch) = lsp_pos_of(src, &starts, src.find("tri_area").unwrap());
        let (uri, ln) =
            definition_loc(srv.handle(&pos_at(main, 1, "textDocument/definition", line, ch)));
        assert_eq!(uri, "file:///proj/geo/poly.lx");
        assert_eq!(ln, 1);

        // `poly` 段是模块：落在模块文件里（poly.lx 里没有叫 poly 的符号 → 文件首行）
        let (line, ch) = lsp_pos_of(src, &starts, src.find("poly").unwrap());
        let (uri, ln) =
            definition_loc(srv.handle(&pos_at(main, 2, "textDocument/definition", line, ch)));
        assert_eq!(uri, "file:///proj/geo/poly.lx");
        assert_eq!(ln, 0);
    }

    /// URI ↔ 路径：Windows 盘符要能原样往返（纯字符串转换，mac/Linux 上同样跑）
    #[test]
    fn uri_roundtrip_handles_windows_drive_paths() {
        assert_eq!(
            uri_to_path("file:///C:/proj/main.lx").as_deref(),
            Some("C:/proj/main.lx")
        );
        assert_eq!(
            uri_to_path("file:///c:/proj/a.lx").as_deref(),
            Some("c:/proj/a.lx")
        );
        assert_eq!(path_to_uri("C:/proj/a.lx"), "file:///C:/proj/a.lx");
        assert_eq!(path_to_uri("/proj/a.lx"), "file:///proj/a.lx");
        // 万一路径带反斜杠，先归一再转 URI
        assert_eq!(
            path_to_uri(&crate::paths::normalize(r"C:\proj\a.lx")),
            "file:///C:/proj/a.lx"
        );
        assert_eq!(uri_to_path("untitled:Untitled-1"), None);
    }

    /// 依赖别名 + 依赖自己的 `[lib] path`：`use libpkg::hi;` 要落进依赖源码
    #[test]
    fn dep_alias_resolves_through_manifest() {
        let root = std::env::temp_dir().join(format!("lx_lsp_dep_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let app = root.join("app");
        let pkg = root.join("libpkg");
        std::fs::create_dir_all(&app).unwrap();
        std::fs::create_dir_all(pkg.join("src")).unwrap();
        std::fs::write(
            app.join("lx.toml"),
            "[package]\nname = \"app\"\n\n[deps]\nlibpkg = \"../libpkg\"\n",
        )
        .unwrap();
        let main_src = "use libpkg::hi;\nfn main() { hi() }\n";
        std::fs::write(app.join("main.lx"), main_src).unwrap();
        std::fs::write(
            pkg.join("lx.toml"),
            "[package]\nname = \"libpkg\"\n\n[lib]\npath = \"src/root.lx\"\n",
        )
        .unwrap();
        std::fs::write(pkg.join("src/root.lx"), "pub fn hi(): i32 { 1 }\n").unwrap();

        let mut srv = Server::new();
        let uri = path_to_uri(&app.join("main.lx").to_string_lossy());
        let params = Json::obj(vec![(
            "textDocument",
            Json::obj(vec![
                ("uri", Json::str(uri.clone())),
                ("version", Json::num(1)),
                ("text", Json::str(main_src)),
            ]),
        )]);
        let _ = srv.handle(&Json::obj(vec![
            ("jsonrpc", Json::str("2.0")),
            ("method", Json::str("textDocument/didOpen")),
            ("params", params),
        ]));

        let starts = line_starts(main_src);
        let (line, ch) = lsp_pos_of(main_src, &starts, main_src.rfind("hi").unwrap());
        let (target, ln) =
            definition_loc(srv.handle(&pos_at(&uri, 1, "textDocument/definition", line, ch)));
        assert_eq!(
            target,
            path_to_uri(&crate::paths::normalize(
                &pkg.join("src/root.lx").to_string_lossy()
            ))
        );
        assert_eq!(ln, 0);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// 编译期推导的标准库目录必须真的指到仓库 core/（cargo test 下
    /// CARGO_MANIFEST_DIR 有值，曾因层级写错指向 <共享目录>/core 而静默失效）
    #[test]
    fn core_root_dir_finds_repo_core_from_manifest() {
        let root = core_root_dir().expect("cargo test 下应能推导出仓库 core/");
        assert_eq!(
            crate::paths::join(&root, "str.lx"),
            crate::paths::join(
                option_env!("CARGO_MANIFEST_DIR").unwrap(),
                "../../core/str.lx"
            ),
            "core 根目录应从 crates/lx 上两级到仓库根"
        );
        assert!(crate::paths::is_file(&crate::paths::join(&root, "str.lx")));
    }

    /// 编辑 core/<name>.lx 时诊断按标准库口径走 check_std，`&mut` 回嵌合法。
    /// 回归：LSP 曾用普通 sema::check 把 `Vec::get_mut` 的 `Option<&mut T>`
    /// 误报成 LX0303，而 `lx check core/*.lx` 全过；同一份代码放普通文件仍须报。
    #[test]
    fn core_source_diagnostics_exempt_lx0303() {
        let src =
            "pub struct V {}\nimpl V { fn get_mut(&mut self): (&mut i32)? { return None } }\n";
        let open = |path: &str| {
            let uri = path_to_uri(path);
            let mut files = std::collections::HashMap::new();
            files.insert(path.to_string(), src.to_string());
            let mut srv = Server::with_resolver(Box::new(MemResolver(files)));
            let params = Json::obj(vec![(
                "textDocument",
                Json::obj(vec![
                    ("uri", Json::str(&uri)),
                    ("version", Json::num(1)),
                    ("text", Json::str(src)),
                ]),
            )]);
            let req = Json::obj(vec![
                ("jsonrpc", Json::str("2.0")),
                ("method", Json::str("textDocument/didOpen")),
                ("params", params),
            ]);
            let notify = srv.handle(&req).notify;
            codes_for(&notify, &uri).expect("didOpen 应发布诊断")
        };

        let core_codes = open("/proj/core/vec.lx");
        assert!(
            !core_codes.iter().any(|c| c == "LX0303"),
            "core 源文件的 &mut 回嵌不该报 LX0303，实际={core_codes:?}"
        );

        let user_codes = open("/proj/main.lx");
        assert!(
            user_codes.iter().any(|c| c == "LX0303"),
            "普通文件的 &mut 回嵌仍须报 LX0303，实际={user_codes:?}"
        );
    }

    /// `core::…` 路径跳进标准库源码：`use` 行与类型标注都落进 core/<模块>.lx
    #[test]
    fn core_path_definition_jumps_into_stdlib() {
        let mut files = std::collections::HashMap::new();
        files.insert(
            "/proj/core/json.lx".to_string(),
            "pub struct Json {}\nimpl Json { pub fn null(): Json { Json {} } }\n".to_string(),
        );
        let src = "use core::json::Json;\nfn main() { let j: core::json::Json = Json::null(); }\n";
        files.insert("/proj/main.lx".to_string(), src.to_string());
        let mut srv = Server::with_resolver(Box::new(MemResolver(files)));
        srv.core_root = Some("/proj/core".to_string());

        let main = "file:///proj/main.lx";
        open_at(&mut srv, main, src);
        let starts = line_starts(src);
        // use 行上的 core::json::Json：光标在末段 Json，跳 struct Json 的定义行
        let (line, ch) = lsp_pos_of(src, &starts, src.find("::Json").unwrap() + 2);
        let (target, ln) =
            definition_loc(srv.handle(&pos_at(main, 1, "textDocument/definition", line, ch)));
        assert_eq!(target, path_to_uri("/proj/core/json.lx"));
        assert_eq!(ln, 0, "应落在 struct Json 定义行");
        // 类型标注里的 core::json::Json：同样落进标准库
        let (line, ch) = lsp_pos_of(src, &starts, src.rfind("::Json").unwrap() + 2);
        let (target, ln) =
            definition_loc(srv.handle(&pos_at(main, 2, "textDocument/definition", line, ch)));
        assert_eq!(target, path_to_uri("/proj/core/json.lx"));
        assert_eq!(ln, 0);
    }

    /// 内建方法调用 `'a'.shout()` 跳进 core/char.lx 的 impl 表；
    /// 字段访问（`v.len`，后面不是 `(`）不兜底 core
    #[test]
    fn core_method_call_jumps_into_stdlib_impl() {
        let mut files = std::collections::HashMap::new();
        files.insert(
            "/proj/core/char.lx".to_string(),
            "impl char {\n    pub fn shout(self): str { \"hi\" }\n}\n".to_string(),
        );
        files.insert(
            "/proj/main.lx".to_string(),
            "fn main() { println('a'.shout()) }\n".to_string(),
        );
        files.insert(
            "/proj/field.lx".to_string(),
            "struct V { len: i32 }\nfn main() { let v = V { len: 1 }; let n = v.len; }\n"
                .to_string(),
        );
        let mut srv = Server::with_resolver(Box::new(MemResolver(files)));
        srv.core_root = Some("/proj/core".to_string());

        let main = "file:///proj/main.lx";
        let src = "fn main() { println('a'.shout()) }\n";
        open_at(&mut srv, main, src);
        let starts = line_starts(src);
        let (line, ch) = lsp_pos_of(src, &starts, src.find("shout").unwrap());
        let (target, ln) =
            definition_loc(srv.handle(&pos_at(main, 1, "textDocument/definition", line, ch)));
        assert_eq!(target, path_to_uri("/proj/core/char.lx"));
        assert_eq!(ln, 1, "应落在 impl char 里的 fn shout（第 2 行）");

        // 字段访问不是方法调用：definition 应回空
        let field = "file:///proj/field.lx";
        let fsrc = "struct V { len: i32 }\nfn main() { let v = V { len: 1 }; let n = v.len; }\n";
        open_at(&mut srv, field, fsrc);
        let fstarts = line_starts(fsrc);
        let (line, ch) = lsp_pos_of(fsrc, &fstarts, fsrc.rfind("v.len").unwrap() + 2);
        let rep = srv.handle(&pos_at(field, 2, "textDocument/definition", line, ch));
        let is_empty = match rep.response {
            Some(Json::Arr(v)) if v.is_empty() => true,
            Some(Json::Null) => true,
            _ => false,
        };
        assert!(is_empty, "字段访问不应跳 core，应回空结果");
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

    /// 从 references 响应里取所有 (uri, line, char) 位置。
    fn ref_locations(rep: Reply) -> Vec<(String, i64, i64)> {
        let resp = rep.response.expect("references 应有 result");
        let Json::Arr(locs) = resp else {
            panic!("references 应是数组");
        };
        locs.iter()
            .map(|loc| {
                let uri = loc
                    .get("uri")
                    .and_then(|u| u.as_str())
                    .unwrap_or("")
                    .to_string();
                let start = loc
                    .get("range")
                    .and_then(|r| r.get("start"))
                    .expect("start");
                (
                    uri,
                    start.get("line").and_then(|v| v.as_i64()).unwrap_or(-1),
                    start
                        .get("character")
                        .and_then(|v| v.as_i64())
                        .unwrap_or(-1),
                )
            })
            .collect()
    }

    #[test]
    fn references_finds_all_occurrences_across_docs() {
        let mut srv = Server::new();
        let a = "file:///p/a.lx";
        let b = "file:///p/b.lx";
        // counter 在 a 出现 3 次（声明+2 用），在 b 出现 1 次；别的名字不算。
        open_uri_src(
            &mut srv,
            a,
            "fn counter() {}\nfn main() { counter(); counter() }",
        );
        open_uri_src(&mut srv, b, "fn main() { counter(); let other = 1 }");
        let locs = ref_locations(srv.handle(&pos_at(a, 40, "textDocument/references", 1, 13)));
        assert_eq!(locs.len(), 4, "counter 共 4 处：{locs:?}");
        assert!(locs.iter().filter(|(u, _, _)| u == a).count() == 3);
        assert!(locs.iter().filter(|(u, _, _)| u == b).count() == 1);
        assert!(locs.iter().all(|(u, _, _)| u == a || u == b));
    }

    #[test]
    fn rename_builds_workspace_edit() {
        let mut srv = Server::new();
        let a = "file:///p/a.lx";
        let b = "file:///p/b.lx";
        open_uri_src(&mut srv, a, "fn counter() {}\nfn main() { counter() }");
        open_uri_src(&mut srv, b, "fn main() { counter() }");
        let req = Json::obj(vec![
            ("jsonrpc", Json::str("2.0")),
            ("id", Json::num(41i64)),
            ("method", Json::str("textDocument/rename")),
            (
                "params",
                Json::obj(vec![
                    ("textDocument", Json::obj(vec![("uri", Json::str(a))])),
                    (
                        "position",
                        Json::obj(vec![
                            ("line", Json::num(0i64)),
                            ("character", Json::num(4i64)),
                        ]),
                    ),
                    ("newName", Json::str("tick")),
                ]),
            ),
        ]);
        let resp = srv.handle(&req).response.expect("rename 应有 result");
        let Json::Obj(changes) = resp.get("changes").expect("changes") else {
            panic!("changes 应是对象");
        };
        // 两个文件都出现 counter，各有一条 edits 数组
        let edits_a = changes
            .iter()
            .find(|(k, _)| *k == a)
            .map(|(_, v)| v)
            .expect("a 的编辑");
        let Json::Arr(ea) = edits_a else {
            panic!("edits 应是数组")
        };
        assert_eq!(ea.len(), 2, "a 里 counter 出现 2 次");
        assert!(
            ea.iter()
                .all(|e| e.get("newText").and_then(|v| v.as_str()) == Some("tick"))
        );
        assert!(changes.iter().any(|(k, _)| *k == b), "b 也应在 changes 里");

        // 空 newName：返回 null 不生成编辑
        let mut req2 = req.clone();
        if let Json::Obj(kv) = &mut req2 {
            for (k, v) in kv.iter_mut() {
                if *k == "params" {
                    if let Json::Obj(pkv) = v {
                        for (pk, pv) in pkv.iter_mut() {
                            if *pk == "newName" {
                                *pv = Json::str("");
                            }
                        }
                    }
                }
            }
        }
        let rep2 = srv.handle(&req2);
        assert_eq!(rep2.response, Some(Json::Null), "空新名应返回 null");
    }

    #[test]
    fn initialize_advertises_refs_and_rename() {
        let mut srv = Server::new();
        let req =
            json_parse(r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#).unwrap();
        let caps = srv
            .handle(&req)
            .response
            .expect("result")
            .get("capabilities")
            .expect("caps")
            .clone();
        assert_eq!(caps.get("referencesProvider"), Some(&Json::Bool(true)));
        assert_eq!(caps.get("renameProvider"), Some(&Json::Bool(true)));
    }

    fn hover_value(reply: Reply) -> String {
        let v = reply.response.expect("hover 结果");
        v.get("contents")
            .and_then(|c| c.get("value"))
            .and_then(|s| s.as_str())
            .unwrap_or("")
            .to_string()
    }

    /// 局部量（let / 形参）定义跳转 + hover 带类型，走 sema 符号路径。
    #[test]
    fn local_definition_and_hover() {
        let src = "fn main() {\n    let x: i32 = 5\n    let y = x + 1\n    println(y)\n}\n";
        let uri = "file:///local.lx";
        let mut srv = Server::new();
        open_at(&mut srv, uri, src);
        // `let x` 在 line1 ch8；`x + 1` 的 x 在 line2 ch12
        let (_, ln) = definition_loc(srv.handle(&pos_at(uri, 1, "textDocument/definition", 2, 12)));
        assert_eq!(ln, 1, "使用处应跳到 let x 声明行");
        let h = hover_value(srv.handle(&pos_at(uri, 2, "textDocument/hover", 2, 12)));
        assert!(h.contains("x: i32"), "hover 应带局部量类型，实际={h}");
    }

    /// 类型未解析时的模式绑定（如 `if num is Number(n, ..) && n == ...`）：
    /// 守卫里的 n 应跳到模式里的 n，反向跳自己。
    #[test]
    fn local_definition_for_is_pattern_binding() {
        let src = "fn main() {\n    let num = 5\n    let is_five = if num is Number(n, ..) && n == 5.0 { true } else { false }\n    println(is_five)\n}\n";
        let uri = "file:///ispat.lx";
        let mut srv = Server::new();
        open_at(&mut srv, uri, src);
        let line = src.lines().nth(2).unwrap();
        let decl_col = line.find("n, ..").unwrap() as u32;
        let use_col = line.find("n ==").unwrap() as u32;
        // 守卫里的 n → 模式里的 n（同一行）
        let (_, ln) =
            definition_loc(srv.handle(&pos_at(uri, 1, "textDocument/definition", 2, use_col)));
        assert_eq!(ln, 2);
        let r = srv.handle(&pos_at(uri, 2, "textDocument/definition", 2, use_col));
        let resp = r.response.expect("definition");
        if let Json::Arr(xs) = resp {
            let ch = xs[0]
                .get("range")
                .and_then(|q| q.get("start"))
                .and_then(|s| s.get("character"))
                .and_then(|n| n.as_i64())
                .unwrap_or(-1);
            assert_eq!(ch, decl_col as i64, "应跳到模式绑定 n 的列");
        } else {
            panic!("definition 应返回数组");
        }
    }

    /// hover 的 range 必须锚在鼠标所在的标识符上：局部量跳转目标 span 是声明处，
    /// 直接拿它当 range 会让提示框弹到声明处而不是鼠标下。
    #[test]
    fn hover_range_anchors_at_cursor_identifier() {
        let src = "fn main() {\n    let value: i32 = 5\n    let y = value + 1\n    println(y)\n}\n";
        let uri = "file:///hover_range.lx";
        let mut srv = Server::new();
        open_at(&mut srv, uri, src);
        let line = src.lines().nth(2).unwrap();
        let col = line.find("value").unwrap() as u32;
        let rep = srv.handle(&pos_at(uri, 1, "textDocument/hover", 2, col));
        let val = hover_value(rep);
        assert!(val.contains("value: i32"), "hover 应带类型：{val}");
        // 重新发一次请求取 range（hover_value 消耗了 Reply）
        let rep = srv.handle(&pos_at(uri, 2, "textDocument/hover", 2, col));
        let r = rep.response.expect("hover");
        let start = r
            .get("range")
            .and_then(|q| q.get("start"))
            .expect("range.start");
        assert_eq!(
            start.get("line").and_then(|n| n.as_i64()),
            Some(2),
            "range 应在鼠标所在行"
        );
        assert_eq!(
            start.get("character").and_then(|n| n.as_i64()),
            Some(col as i64),
            "range 应落在鼠标处标识符，而不是声明处"
        );
    }

    /// 单文件分析解析不到 core 类型时（`let user: Json = …`），sema 给的是
    /// `Ty::Error`；hover 不应显示 `<错误>`，应退回源码里写的类型标注。
    #[test]
    fn hover_unresolved_type_uses_written_annotation() {
        let src = "fn main() {\n    let user: Json = { \"user\": \"lx\" }\n    println(user)\n}\n";
        let uri = "file:///unknown_ty.lx";
        let mut srv = Server::new();
        open_at(&mut srv, uri, src);
        // 声明处 hover
        let h = hover_value(srv.handle(&pos_at(uri, 1, "textDocument/hover", 1, 8)));
        assert!(h.contains("user: Json"), "应退回手写标注：{h}");
        assert!(!h.contains("错误"), "不应把 Ty::Error 渲染给用户：{h}");
        // 使用处 hover
        let col = src.lines().nth(2).unwrap().find("user").unwrap() as u32;
        let h = hover_value(srv.handle(&pos_at(uri, 2, "textDocument/hover", 2, col)));
        assert!(h.contains("user: Json"), "使用处也应显示标注类型：{h}");
        assert!(!h.contains("错误"), "不应出现 <错误>：{h}");
    }

    /// `use core::json::Json` 展开后能解析出真实类型：`if num is Number(n, ..)`
    /// 的模式绑定 n hover 应显示 `n: f64`，而不是只有名字。
    #[test]
    fn hover_is_pattern_binding_shows_inferred_type() {
        let src = "use core::json::Json;\nfn main() {\n    let num: Json = 5\n    let ok = if num is Number(n, ..) && n == 5.0 { true } else { false }\n    println(ok)\n}\n";
        let uri = "file:///ispat_hover.lx";
        let mut srv = Server::new();
        open_at(&mut srv, uri, src);
        let line = src.lines().nth(3).unwrap();
        // 模式里的绑定 n
        let decl_col = line.find("n, ..").unwrap() as u32;
        let h = hover_value(srv.handle(&pos_at(uri, 3, "textDocument/hover", 3, decl_col)));
        assert!(h.contains("n: f64"), "模式绑定应显示推断类型：{h}");
        assert!(!h.contains("错误"), "不应出现 <错误>：{h}");
        // 守卫里的使用处 n
        let use_col = line.find("n ==").unwrap() as u32;
        let h = hover_value(srv.handle(&pos_at(uri, 3, "textDocument/hover", 3, use_col)));
        assert!(h.contains("n: f64"), "守卫里的 n 也应显示推断类型：{h}");
    }

    /// XML DSL 模板 `${…}` 插值里的变量：hover 显示推断类型、跳转回到 let 声明。
    /// 外层词法把整个 `xml`...`` 收成一个模板 token，插值里的标识符此前不在
    /// `doc.idents` 里，resolve_targets 第一步就返回空；补进插值 token 后属性值
    /// 与文本里的变量都能命中 locals（sema 的 DSL 展开保留原文件绝对偏移）。
    #[test]
    fn xml_template_interp_definition_and_hover() {
        let src = r#"fn main() {
    let n = 7
    let name = "1x"
    let doc = xml`<row idx="${n}" label="hi ${name}"><cell>${n * 2}</cell></row>`
    println(doc.name)
}
"#;
        let uri = "file:///xml_interp.lx";
        let mut srv = Server::new();
        open_at(&mut srv, uri, src);
        let line = src.lines().nth(3).unwrap();
        let attr_n = (line.find("${n}").unwrap() + 2) as u32;
        let attr_name = (line.find("${name}").unwrap() + 2) as u32;
        let expr_n = (line.find("${n *").unwrap() + 2) as u32;
        // hover：属性值插值与文本表达式里的变量都应带类型
        let h = hover_value(srv.handle(&pos_at(uri, 1, "textDocument/hover", 3, attr_n)));
        assert!(h.contains("n: i32"), "属性值插值里的 n 应显示类型：{h}");
        let h = hover_value(srv.handle(&pos_at(uri, 2, "textDocument/hover", 3, attr_name)));
        assert!(
            h.contains("name: str"),
            "属性值插值里的 name 应显示类型：{h}"
        );
        let h = hover_value(srv.handle(&pos_at(uri, 3, "textDocument/hover", 3, expr_n)));
        assert!(h.contains("n: i32"), "文本插值里的 n 应显示类型：{h}");
        // definition：从插值变量跳回 let 声明（第 1 行 n / 第 2 行 name）
        let (_, ln) =
            definition_loc(srv.handle(&pos_at(uri, 1, "textDocument/definition", 3, attr_n)));
        assert_eq!(ln, 1, "应跳到 let n 声明行");
        let (_, ln) =
            definition_loc(srv.handle(&pos_at(uri, 2, "textDocument/definition", 3, expr_n)));
        assert_eq!(ln, 1, "文本插值里的 n 也应跳到 let n 声明行");
        let (_, ln) =
            definition_loc(srv.handle(&pos_at(uri, 3, "textDocument/definition", 3, attr_name)));
        assert_eq!(ln, 2, "name 应跳到 let name 声明行");
        // hover range 锚在插值内的标识符上，而不是声明处
        let rep = srv.handle(&pos_at(uri, 4, "textDocument/hover", 3, attr_n));
        let r = rep.response.expect("hover");
        let ch = r
            .get("range")
            .and_then(|q| q.get("start"))
            .and_then(|s| s.get("character"))
            .and_then(|n| n.as_i64())
            .unwrap_or(-1);
        assert_eq!(ch, attr_n as i64, "hover range 应落在插值内光标处的标识符");
    }
    /// `code` 原始围栏内嵌 lx 代码（及其 `ui` 模板 `${…}` 插值）里的局部量：
    /// hover 显示推断类型、跳转回到内嵌代码里的声明行，不能被外层文档分析吞掉。
    #[test]
    fn code_dsl_nested_ui_interp_definition_and_hover() {
        let src = r#"fn main() {
    let demo = code```
        fn demo_fn(s: i32): i32 {
            let x = s + 1
            let w = ui`<text>${x}</text>`
            return x
        }
    ```
}
"#;
        let uri = "file:///code_dsl_ui_interp.lx";
        let mut srv = Server::new();
        open_at(&mut srv, uri, src);
        let interp_line = src.lines().nth(4).unwrap();
        let interp_x = (interp_line.find("${x}").unwrap() + 2) as u32;
        let h = hover_value(srv.handle(&pos_at(uri, 4, "textDocument/hover", 4, interp_x)));
        assert!(
            h.contains("x: i32"),
            "code 围栏内 ui 插值里的 x 应显示类型：{h}"
        );
        let (_, ln) =
            definition_loc(srv.handle(&pos_at(uri, 4, "textDocument/definition", 4, interp_x)));
        assert_eq!(ln, 3, "ui 插值里的 x 应跳到 code 围栏内 let x 声明行");

        let use_line = src.lines().nth(3).unwrap();
        let use_s = use_line.find("s +").unwrap() as u32;
        let h = hover_value(srv.handle(&pos_at(uri, 3, "textDocument/hover", 3, use_s)));
        assert!(
            h.contains("s: i32"),
            "code 围栏内局部引用 s 应显示类型：{h}"
        );
        let (_, ln) =
            definition_loc(srv.handle(&pos_at(uri, 3, "textDocument/definition", 3, use_s)));
        assert_eq!(ln, 2, "code 围栏内的 s 应跳到 demo_fn 形参声明行");
    }

    fn open_at_reply(srv: &mut Server, uri: &str, version: i64, src: &str) -> Reply {
        let params = Json::obj(vec![(
            "textDocument",
            Json::obj(vec![
                ("uri", Json::str(uri)),
                ("version", Json::num(version)),
                ("text", Json::str(src)),
            ]),
        )]);
        srv.handle(&Json::obj(vec![
            ("jsonrpc", Json::str("2.0")),
            ("method", Json::str("textDocument/didOpen")),
            ("params", params),
        ]))
    }

    fn change_at(srv: &mut Server, uri: &str, version: i64, src: &str) -> Reply {
        let params = Json::obj(vec![
            (
                "textDocument",
                Json::obj(vec![
                    ("uri", Json::str(uri)),
                    ("version", Json::num(version)),
                ]),
            ),
            (
                "contentChanges",
                Json::Arr(vec![Json::obj(vec![("text", Json::str(src))])]),
            ),
        ]);
        srv.handle(&Json::obj(vec![
            ("jsonrpc", Json::str("2.0")),
            ("method", Json::str("textDocument/didChange")),
            ("params", params),
        ]))
    }

    fn cfg_diag_codes(notify: &[(String, Json)]) -> Vec<String> {
        let mut out = Vec::new();
        for (_, params) in notify {
            if let Some(Json::Arr(xs)) = params.get("diagnostics") {
                for d in xs {
                    if let Some(c) = d.get("code").and_then(|c| c.as_str()) {
                        out.push(c.to_string());
                    }
                }
            }
        }
        out
    }

    #[test]
    fn config_document_diagnostics_and_malformed_no_panic() {
        let mut srv = Server::new();
        let cfg_uri = "file:///proj/lx.dsl.toml";
        // 覆盖内置前缀 + 未知 base
        let rep = open_at_reply(
            &mut srv,
            cfg_uri,
            1,
            "[[dsl]]\nprefix = \"xml\"\nbase = \"nope\"\n",
        );
        let codes = cfg_diag_codes(&rep.notify);
        assert!(codes.contains(&"LX0360".to_string()), "codes: {codes:?}");
        assert!(codes.contains(&"LX0366".to_string()), "codes: {codes:?}");
        // 畸形配置（未闭合字符串）不 panic，仍给出 LX0366
        let rep = change_at(
            &mut srv,
            cfg_uri,
            2,
            "[[dsl]]\nprefix = \"sql\nbase = \"xml\"\n",
        );
        let codes = cfg_diag_codes(&rep.notify);
        assert!(codes.contains(&"LX0366".to_string()), "codes: {codes:?}");
        // 空文档 / 随机垃圾同样不 panic
        let rep = change_at(&mut srv, cfg_uri, 3, "[[[[\n= = =\n\"");
        assert_eq!(rep.notify.len(), 1);
        // 扩展后的值子集与 attrs 配置错误仍稳定产出 LX0366（不 panic）
        let rep = change_at(
            &mut srv,
            cfg_uri,
            4,
            "[[dsl]]\nprefix = \"form\"\nbase = \"xml\"\n[[dsl.node]]\ntag = \"A\"\nrender = \"a\"\nattrs = [\"1bad\", ]\n",
        );
        let codes = cfg_diag_codes(&rep.notify);
        assert!(codes.contains(&"LX0366".to_string()), "codes: {codes:?}");
    }

    #[test]
    fn config_completion_keys_values_and_fn_candidates() {
        let mut srv = Server::new();
        // 打开一个 .lx 文档提供函数候选
        open_src(
            &mut srv,
            "fn sql_parse(s: str): str { s }\nstruct Form { x: i64 }\nimpl Form { fn new(): Form { Form { x: 0 } } }\nfn main() {}\n",
        );
        let cfg_uri = "file:///proj/lx.dsl.toml";
        let cfg =
            "[[dsl]]\nprefix = \"sql\"\nbase = \"\"\n\n[[dsl.node]]\ntag = \"\"\nrender = \"\"\n";
        open_at_reply(&mut srv, cfg_uri, 1, cfg);

        // 1) `base = "` 行（第 2 行 0 基，列 9 在引号后）→ str / xml
        let labels =
            completion_labels(srv.handle(&pos_at(cfg_uri, 1, "textDocument/completion", 2, 9)));
        assert!(labels.contains(&"str".to_string()), "labels: {labels:?}");
        assert!(labels.contains(&"xml".to_string()), "labels: {labels:?}");

        // 2) `render = ""` 行（第 6 行）→ 函数候选（普通函数 / Type::new / impl 方法）
        let labels =
            completion_labels(srv.handle(&pos_at(cfg_uri, 2, "textDocument/completion", 6, 11)));
        assert!(
            labels.contains(&"sql_parse".to_string()),
            "labels: {labels:?}"
        );
        assert!(
            labels.contains(&"Form::new".to_string()),
            "labels: {labels:?}"
        );

        // 3) `prefix = ""` 行（第 1 行）→ 内置前缀与已配置前缀占用提示
        open_at_reply(
            &mut srv,
            cfg_uri,
            2,
            "[[dsl]]\nprefix = \"sql\"\nbase = \"str\"\n",
        );
        let labels =
            completion_labels(srv.handle(&pos_at(cfg_uri, 3, "textDocument/completion", 1, 10)));
        assert!(labels.contains(&"xml".to_string()), "labels: {labels:?}");
        assert!(labels.contains(&"ui".to_string()), "labels: {labels:?}");
        assert!(labels.contains(&"sql".to_string()), "labels: {labels:?}");

        // 4) 节头补全 `[[` → dsl / dsl.node
        let cfg2 = "[[\n";
        open_at_reply(&mut srv, cfg_uri, 3, cfg2);
        let labels =
            completion_labels(srv.handle(&pos_at(cfg_uri, 4, "textDocument/completion", 0, 2)));
        assert!(labels.contains(&"dsl".to_string()), "labels: {labels:?}");
        assert!(
            labels.contains(&"dsl.node".to_string()),
            "labels: {labels:?}"
        );

        // 5) 键名补全：`[[dsl]]` 节内空行
        let cfg3 = "[[dsl]]\npr\n";
        open_at_reply(&mut srv, cfg_uri, 4, cfg3);
        let labels =
            completion_labels(srv.handle(&pos_at(cfg_uri, 5, "textDocument/completion", 1, 2)));
        assert!(labels.contains(&"prefix".to_string()), "labels: {labels:?}");

        // 6) `[[dsl.node]]` 节键名包含 `attrs`（属性白名单）
        let cfg4 = "[[dsl]]\nprefix = \"form\"\nbase = \"xml\"\n[[dsl.node]]\ntag = \"A\"\nrender = \"sql_parse\"\nat\n";
        open_at_reply(&mut srv, cfg_uri, 6, cfg4);
        let labels =
            completion_labels(srv.handle(&pos_at(cfg_uri, 7, "textDocument/completion", 6, 2)));
        assert!(labels.contains(&"attrs".to_string()), "labels: {labels:?}");
    }

    #[test]
    fn config_fn_candidates_scan_package_dir_without_open_documents() {
        // 只打开 lx.dsl.toml，不打开任何 .lx；候选来自同目录及其子目录的 .lx 文件。
        let mut files = std::collections::HashMap::new();
        files.insert(
            "/proj/main.lx".to_string(),
            "fn sql_parse(s: str): str { s }\nstruct Form { x: i64 }\nimpl Form { fn new(): Form { Form { x: 0 } } }\nfn main() {}\n"
                .to_string(),
        );
        files.insert(
            "/proj/sub/render.lx".to_string(),
            "fn sub_render(s: str): str { s }\nimpl Form {\n    fn build(): Form { Form { x: 1 } }\n}\n"
                .to_string(),
        );
        files.insert(
            "/other/outside.lx".to_string(),
            "fn outside_fn(s: str): str { s }\n".to_string(),
        );
        let mut srv = Server::with_resolver(Box::new(MemResolver(files)));
        let cfg_uri = "file:///proj/lx.dsl.toml";
        open_at_reply(
            &mut srv,
            cfg_uri,
            1,
            "[[dsl]]\nprefix = \"sql\"\nrender = \"\"\n",
        );
        let labels =
            completion_labels(srv.handle(&pos_at(cfg_uri, 1, "textDocument/completion", 2, 11)));
        assert!(
            labels.contains(&"sql_parse".to_string()),
            "同目录未打开的 main.lx 应提供候选：{labels:?}"
        );
        assert!(
            labels.contains(&"Form::new".to_string()),
            "同目录未打开的 main.lx 应提供 Form::new：{labels:?}"
        );
        assert!(
            labels.contains(&"sub_render".to_string()),
            "子目录 render.lx 应提供候选：{labels:?}"
        );
        assert!(
            labels.contains(&"Form::build".to_string()),
            "子目录 render.lx 应提供 impl 方法：{labels:?}"
        );
        assert!(
            !labels.contains(&"outside_fn".to_string()),
            "配置目录之外的 .lx 不应出现：{labels:?}"
        );
    }

    #[test]
    fn config_fn_candidates_include_workspace_root_from_initialize() {
        // 配置在子目录、工作区根另有所在：initialize 的 rootUri 通告后也扫描工作区根的 .lx。
        let mut files = std::collections::HashMap::new();
        files.insert(
            "/ws/cfg/lx.dsl.toml".to_string(),
            "[[dsl]]\nprefix = \"sql\"\nrender = \"\"\n".to_string(),
        );
        files.insert(
            "/ws/lib/widgets.lx".to_string(),
            "fn ws_render(s: str): str { s }\n".to_string(),
        );
        let mut srv = Server::with_resolver(Box::new(MemResolver(files)));
        let init = json_parse(
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"rootUri":"file:///ws"}}"#,
        )
        .unwrap();
        let _ = srv.handle(&init);
        let cfg_uri = "file:///ws/cfg/lx.dsl.toml";
        open_at_reply(
            &mut srv,
            cfg_uri,
            1,
            "[[dsl]]\nprefix = \"sql\"\nrender = \"\"\n",
        );
        let labels =
            completion_labels(srv.handle(&pos_at(cfg_uri, 2, "textDocument/completion", 2, 11)));
        assert!(
            labels.contains(&"ws_render".to_string()),
            "工作区根的 lib/widgets.lx 应提供候选：{labels:?}"
        );
    }

    #[test]
    fn config_fn_candidates_scan_fs_under_config_dir() {
        // FsResolver 真实目录：未打开的 .lx 被子目录扫描到；target/.git 目录跳过。
        let root = std::env::temp_dir().join(format!("lx_lsp_dsl_scan_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("sub")).unwrap();
        std::fs::create_dir_all(root.join("target")).unwrap();
        std::fs::write(
            root.join("lx.dsl.toml"),
            "[[dsl]]\nprefix = \"sql\"\nrender = \"\"\n",
        )
        .unwrap();
        std::fs::write(root.join("main.lx"), "fn fs_render(s: str): str { s }\n").unwrap();
        std::fs::write(
            root.join("sub/extra.lx"),
            "fn fs_sub_render(s: str): str { s }\nimpl W {\n    fn make(): W { W { x: 0 } }\n}\n",
        )
        .unwrap();
        std::fs::write(
            root.join("target/gen.lx"),
            "fn target_fn(s: str): str { s }\n",
        )
        .unwrap();
        let mut srv = Server::new();
        let cfg_uri = path_to_uri(&root.join("lx.dsl.toml").to_string_lossy());
        open_at_reply(
            &mut srv,
            &cfg_uri,
            1,
            "[[dsl]]\nprefix = \"sql\"\nrender = \"\"\n",
        );
        let labels =
            completion_labels(srv.handle(&pos_at(&cfg_uri, 1, "textDocument/completion", 2, 11)));
        assert!(
            labels.contains(&"fs_render".to_string()),
            "labels: {labels:?}"
        );
        assert!(
            labels.contains(&"fs_sub_render".to_string()),
            "子目录 .lx 应被扫描：{labels:?}"
        );
        assert!(
            labels.contains(&"W::make".to_string()),
            "子目录 impl 应被扫描：{labels:?}"
        );
        assert!(
            !labels.contains(&"target_fn".to_string()),
            "target/ 应跳过：{labels:?}"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn config_change_refreshes_open_lx_document_diagnostics() {
        let mut srv = Server::new();
        let cfg_uri = "file:///lx.dsl.toml";
        let lx_uri = "file:///t.lx";
        open_at_reply(
            &mut srv,
            cfg_uri,
            1,
            "[[dsl]]\nprefix = \"sql\"\nbase = \"str\"\n",
        );
        let rep = open_at_reply(&mut srv, lx_uri, 1, "fn main() {\n    let a = sql`x`\n}\n");
        let codes = cfg_diag_codes(&rep.notify);
        assert!(
            !codes.contains(&"LX0361".to_string()),
            "配置注册了 sql，不应报未注册：{codes:?}"
        );
        // 把配置里的 sql 改成别的前缀 → sql 未注册，已打开的 .lx 诊断刷新
        let rep = change_at(
            &mut srv,
            cfg_uri,
            2,
            "[[dsl]]\nprefix = \"sql2\"\nbase = \"str\"\n",
        );
        let codes = cfg_diag_codes(&rep.notify);
        assert!(
            codes.contains(&"LX0361".to_string()),
            "改配置后应联动报 LX0361：{codes:?}"
        );
        // 再改回来 → 诊断清除
        let rep = change_at(
            &mut srv,
            cfg_uri,
            3,
            "[[dsl]]\nprefix = \"sql\"\nbase = \"str\"\n",
        );
        let codes = cfg_diag_codes(&rep.notify);
        assert!(
            !codes.contains(&"LX0361".to_string()),
            "恢复配置后应清除 LX0361：{codes:?}"
        );
    }

    #[test]
    fn config_change_refreshes_submodule_scoped_document() {
        // 同包多模块：sub/tool.lx 用 sub/lx.dsl.toml 的 q；改 sub 配置要联动已打开的入口文档
        let mut files = std::collections::HashMap::new();
        files.insert(
            "/pkg/lx.dsl.toml".to_string(),
            "[[dsl]]\nprefix = \"sql\"\nbase = \"str\"\n".to_string(),
        );
        files.insert(
            "/pkg/sub/lx.dsl.toml".to_string(),
            "[[dsl]]\nprefix = \"q\"\nbase = \"str\"\n".to_string(),
        );
        files.insert(
            "/pkg/sub/tool.lx".to_string(),
            "pub fn ask(): str { q`select 1` }\n".to_string(),
        );
        let mut srv = Server::with_resolver(Box::new(MemResolver(files)));
        let main_uri = "file:///pkg/main.lx";
        let tool_uri = "file:///pkg/sub/tool.lx";
        let main_src =
            "use @sub::tool::ask;\nfn main() {\n    println(sql`root`)\n    println(ask())\n}\n";
        let rep = open_at_reply(&mut srv, main_uri, 1, main_src);
        let codes = codes_for(&rep.notify, main_uri).unwrap_or_default();
        assert!(
            !codes.contains(&"LX0361".to_string()),
            "子模块按其目录配置展开，不应报 LX0361：{codes:?}"
        );
        let tool_src = "pub fn ask(): str { q`select 1` }\n";
        let rep = open_at_reply(&mut srv, tool_uri, 1, tool_src);
        let codes = codes_for(&rep.notify, tool_uri).unwrap_or_default();
        assert!(
            !codes.contains(&"LX0361".to_string()),
            "子模块文档用 sub/lx.dsl.toml：{codes:?}"
        );
        let sub_cfg_uri = "file:///pkg/sub/lx.dsl.toml";
        open_at_reply(
            &mut srv,
            sub_cfg_uri,
            1,
            "[[dsl]]\nprefix = \"q\"\nbase = \"str\"\n",
        );
        // 把 sub 配置的 q 改成 q2 → 已打开的 sub/tool.lx 应联动报 LX0361
        let rep = change_at(
            &mut srv,
            sub_cfg_uri,
            2,
            "[[dsl]]\nprefix = \"q2\"\nbase = \"str\"\n",
        );
        let codes = codes_for(&rep.notify, tool_uri).unwrap_or_default();
        assert!(
            codes.contains(&"LX0361".to_string()),
            "改子模块配置后应联动该子模块文档报 LX0361：{codes:?}"
        );
        // 改回 q → 诊断清除
        let rep = change_at(
            &mut srv,
            sub_cfg_uri,
            3,
            "[[dsl]]\nprefix = \"q\"\nbase = \"str\"\n",
        );
        let codes = codes_for(&rep.notify, tool_uri).unwrap_or_default();
        assert!(
            !codes.contains(&"LX0361".to_string()),
            "恢复子模块配置后应清除 LX0361：{codes:?}"
        );
    }

    #[test]
    fn dependency_config_scopes_diagnostics_and_refreshes_entry() {
        // 真实目录：依赖包自带 lx.dsl.toml，入口与依赖各用各的配置；改依赖配置联动入口诊断
        let root = std::env::temp_dir().join(format!("lx_lsp_dsl_dep_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let app = root.join("app");
        let dep = root.join("dep");
        std::fs::create_dir_all(&app).unwrap();
        std::fs::create_dir_all(&dep).unwrap();
        std::fs::write(
            app.join("lx.toml"),
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[deps]\ndep = { path = \"../dep\", version = \"^0.1\" }\n",
        )
        .unwrap();
        std::fs::write(
            app.join("lx.dsl.toml"),
            "[[dsl]]\nprefix = \"sql\"\nbase = \"str\"\n",
        )
        .unwrap();
        let main_src =
            "use dep::render;\nfn main() {\n    println(sql`ok`)\n    println(render())\n}\n";
        std::fs::write(app.join("main.lx"), main_src).unwrap();
        std::fs::write(
            dep.join("lx.toml"),
            "[package]\nname = \"dep\"\nversion = \"0.1.0\"\n",
        )
        .unwrap();
        let dep_cfg = "[[dsl]]\nprefix = \"tag\"\nbase = \"str\"\nrender = \"wrap\"\n";
        std::fs::write(dep.join("lx.dsl.toml"), dep_cfg).unwrap();
        std::fs::write(
            dep.join("lib.lx"),
            "fn wrap(s: str): str { \"[\" + s + \"]\" }\npub fn render(): str {\n    tag`hi`\n}\n",
        )
        .unwrap();

        let mut srv = Server::new();
        let main_uri = path_to_uri(&app.join("main.lx").to_string_lossy());
        let rep = open_at_reply(&mut srv, &main_uri, 1, main_src);
        let codes = codes_for(&rep.notify, &main_uri).unwrap_or_default();
        assert!(
            !codes.iter().any(|c| c == "LX0361" || c == "LX0362"),
            "入口与依赖各自配置应展开成功：{codes:?}"
        );
        // 直接打开依赖文件同样用依赖包自己的配置
        let dep_uri = path_to_uri(&dep.join("lib.lx").to_string_lossy());
        let dep_src = std::fs::read_to_string(dep.join("lib.lx")).unwrap();
        let rep = open_at_reply(&mut srv, &dep_uri, 1, &dep_src);
        let codes = codes_for(&rep.notify, &dep_uri).unwrap_or_default();
        assert!(
            !codes.contains(&"LX0361".to_string()),
            "依赖文件应使用依赖包配置：{codes:?}"
        );
        // 改依赖配置去掉 tag → 已打开的依赖文档联动报 LX0361
        let cfg_uri = path_to_uri(&dep.join("lx.dsl.toml").to_string_lossy());
        open_at_reply(&mut srv, &cfg_uri, 1, dep_cfg);
        let rep = change_at(
            &mut srv,
            &cfg_uri,
            2,
            "[[dsl]]\nprefix = \"tag2\"\nbase = \"str\"\nrender = \"wrap\"\n",
        );
        let codes = codes_for(&rep.notify, &dep_uri).unwrap_or_default();
        assert!(
            codes.contains(&"LX0361".to_string()),
            "改依赖包配置后依赖文档应联动报 LX0361：{codes:?}"
        );
        // 入口文档的 sql 仍按入口配置，不因依赖配置变化报错
        let rep = open_at_reply(&mut srv, &main_uri, 2, main_src);
        let codes = codes_for(&rep.notify, &main_uri).unwrap_or_default();
        assert!(
            !codes.contains(&"LX0361".to_string()),
            "入口文档的 sql 应仍由入口配置生效：{codes:?}"
        );
        // 恢复配置后诊断清除
        let rep = change_at(&mut srv, &cfg_uri, 3, dep_cfg);
        let codes = codes_for(&rep.notify, &dep_uri).unwrap_or_default();
        assert!(
            !codes.contains(&"LX0361".to_string()),
            "恢复依赖配置后应清除 LX0361：{codes:?}"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    fn completion_kinds(rep: Reply) -> Vec<(String, i64)> {
        let resp = rep.response.expect("completion 应有 result");
        let Json::Arr(items) = resp.get("items").expect("items 应是数组") else {
            panic!("items 应是数组");
        };
        items
            .iter()
            .map(|it| {
                (
                    it.get("label")
                        .and_then(|l| l.as_str())
                        .unwrap_or("")
                        .to_string(),
                    it.get("kind").and_then(|k| k.as_i64()).unwrap_or(-1),
                )
            })
            .collect()
    }

    fn completion_with_context(uri: &str, id: i64, line: u32, ch: u32, trigger: &str) -> Json {
        let mut req = pos_at(uri, id, "textDocument/completion", line, ch);
        if let Json::Obj(kv) = &mut req {
            if let Some((_, params)) = kv.iter_mut().find(|(k, _)| k == "params") {
                if let Json::Obj(pkv) = params {
                    pkv.push((
                        "context".to_string(),
                        Json::obj(vec![
                            ("triggerKind", Json::num(2)),
                            ("triggerCharacter", Json::str(trigger)),
                        ]),
                    ));
                }
            }
        }
        req
    }

    #[test]
    fn completion_kinds_follow_completion_item_kind() {
        let mut srv = Server::new();
        open_src(
            &mut srv,
            "struct Form { x: i64 }\nenum Color { Red, Blue }\nfn sql_parse(s: str): str { s }\n",
        );
        // 光标放在第 0 行 0 列（空前括号），取全部候选
        let all = completion_kinds(srv.handle(&pos_request(43, "textDocument/completion", 0, 0)));
        let kind = |name: &str| all.iter().find(|(l, _)| l == name).map(|(_, k)| *k);
        assert_eq!(kind("Form"), Some(CK_STRUCT), "结构体应为 22：{all:?}");
        assert_eq!(kind("Color"), Some(CK_ENUM), "枚举应为 13：{all:?}");
        assert_eq!(kind("sql_parse"), Some(CK_FUNCTION), "函数应为 3：{all:?}");
        assert_eq!(kind("fn"), Some(CK_KEYWORD), "关键字应为 14：{all:?}");
        assert_eq!(kind("i32"), Some(CK_INTERFACE), "内建类型应为 8：{all:?}");
        assert_eq!(
            kind("println"),
            Some(CK_FUNCTION),
            "内建函数应为 3：{all:?}"
        );

        // 配置文档：键名与取值都用 CompletionItemKind（键名/取值 14，函数 3）
        let cfg_uri = "file:///proj/lx.dsl.toml";
        open_at_reply(
            &mut srv,
            cfg_uri,
            1,
            "[[dsl]]\nbase = \"\"\nrender = \"\"\n",
        );
        let kinds =
            completion_kinds(srv.handle(&pos_at(cfg_uri, 44, "textDocument/completion", 1, 9)));
        assert!(
            kinds.contains(&("str".to_string(), CK_KEYWORD)),
            "base 取值应为关键字 14：{kinds:?}"
        );
        let kinds =
            completion_kinds(srv.handle(&pos_at(cfg_uri, 45, "textDocument/completion", 2, 11)));
        assert!(
            kinds.contains(&("sql_parse".to_string(), CK_FUNCTION)),
            "render 候选应是函数 3：{kinds:?}"
        );
        let keys =
            completion_kinds(srv.handle(&pos_at(cfg_uri, 46, "textDocument/completion", 1, 0)));
        assert!(
            keys.contains(&("base".to_string(), CK_KEYWORD)),
            "键名应为关键字 14：{keys:?}"
        );
    }

    #[test]
    fn config_trigger_context_and_partial_headers() {
        let mut srv = Server::new();
        // `.lx` 文档：配置专用触发字符（引号/等号/[）不应弹关键字；冒号照常
        open_src(&mut srv, "fn main() { let s = \"abc\" }");
        let uri = "file:///t.lx";
        let labels = completion_labels(srv.handle(&completion_with_context(uri, 50, 0, 14, "=")));
        assert!(labels.is_empty(), "`=` 触发的 .lx 补全应为空：{labels:?}");
        let labels = completion_labels(srv.handle(&completion_with_context(uri, 51, 0, 0, ":")));
        assert!(!labels.is_empty(), "`:` 触发的 .lx 补全不应为空");

        // 配置文档：只敲一个 `[` 不应补出上一节的键名；`[[` 才给节头
        let cfg_uri = "file:///proj/lx.dsl.toml";
        open_at_reply(&mut srv, cfg_uri, 1, "[[dsl]]\n[");
        let labels =
            completion_labels(srv.handle(&completion_with_context(cfg_uri, 52, 1, 1, "[")));
        assert!(labels.is_empty(), "单 `[` 不应补键名：{labels:?}");
        open_at_reply(&mut srv, cfg_uri, 2, "[[");
        let labels =
            completion_labels(srv.handle(&completion_with_context(cfg_uri, 53, 0, 2, "[")));
        assert!(labels.contains(&"dsl".to_string()), "labels: {labels:?}");
        assert!(
            labels.contains(&"dsl.node".to_string()),
            "labels: {labels:?}"
        );
        // 节头前缀过滤：`[[dsl.n` 只留 dsl.node
        open_at_reply(&mut srv, cfg_uri, 3, "[[dsl.n");
        let labels =
            completion_labels(srv.handle(&pos_at(cfg_uri, 54, "textDocument/completion", 0, 7)));
        assert_eq!(labels, vec!["dsl.node".to_string()], "labels: {labels:?}");

        // 配置文档的 hover/definition/documentSymbol/references 安全返回空
        let hover = srv.handle(&pos_at(cfg_uri, 55, "textDocument/hover", 0, 2));
        assert_eq!(hover.response, Some(Json::Null));
        let def = srv.handle(&pos_at(cfg_uri, 56, "textDocument/definition", 0, 2));
        assert_eq!(def.response, Some(Json::Null));
        let syms = srv.handle(&pos_at(cfg_uri, 57, "textDocument/documentSymbol", 0, 0));
        assert_eq!(syms.response, Some(Json::Arr(Vec::new())));
        let refs = srv.handle(&pos_at(cfg_uri, 58, "textDocument/references", 0, 2));
        assert_eq!(refs.response, Some(Json::Arr(Vec::new())));
    }
}
