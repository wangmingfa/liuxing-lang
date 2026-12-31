//! DSL sigil 字面量展开（设计稿：`docs/design/流星语言DSL设计-v1.md`）。
//!
//! 流水线位置（§5.1）：
//! `parse_program` → lexer 识别 `prefix`...`` → parser 产出 `ExprKind::Dsl`
//! → `dsl::expand`（本文件，挂在 `normalize_lifecycle_methods` 之后、
//! `derive::expand` 之前）→ sema。
//!
//! v1 内置前缀（§7.1）：
//! - `xml`：按 §4.4 的 XML 子集解析成 `core::xml::XmlNode` 纯数据树；
//! - `ui`：阶段 2 的 UI 转换器，标签映射到用户侧自由函数 / 类型构造，
//!   属性按形参/字段名绑定并按声明类型决定值形态，子节点作 `children`/
//!   `content` 构造参数，片段保持 `Vec<T>` 多根形状。
//! - 其它前缀：报 `LX0361`。
//!
//! 展开期没有 sema 类型信息（§1.2）：语义完全由前缀名承载，展开产物是普通 AST；
//! `ui` 映射只读整份 `Program` 的声明 AST（§7.2，形参名/标签位/声明类型、
//! struct 字段、enum 变体）。
//! 临时绑定名带 `__` 前缀（`__dsl_N_a` / `__dsl_N_c`）：用户源码里写不出含
//! `__` 的标识符（lexer `LX0275`），因此展开产物不会和用户变量撞名。

use std::collections::HashMap;

use crate::ast::*;
use crate::diagnostics::{Diag, Span};
use crate::dslcfg::{DslBase, DslConfig, DslEntry, DslNode, DslScopes, Roots};
use crate::lexer::lex_at;
use crate::module::SourceMap;
use crate::parser::{
    parse_expr_tokens, parse_program_items_raw, template_expr_end, template_parts,
};

/// 全程序展开（无配置）：内置 `xml`/`ui` 可用，其它前缀报 `LX0361`。
pub fn expand(prog: Program, diags: &mut Vec<Diag>) -> Program {
    let cfg = DslConfig::default();
    expand_with_cfg(prog, diags, &cfg)
}

/// 全程序展开，按 `lx.dsl.toml` 的配置分派自定义前缀。
pub fn expand_with_cfg(prog: Program, diags: &mut Vec<Diag>, cfg: &DslConfig) -> Program {
    expand_impl(prog, diags, CfgLookup::Single(cfg), None)
}

/// 同 [`expand_with_cfg`]，但带当前 `SourceMap`：合成调用 span 按「源文件路径 +
/// 文件内偏移」编号，跨入口/文件表顺序保持稳定，前端缓存才能安全复用。
pub fn expand_with_cfg_map(
    prog: Program,
    diags: &mut Vec<Diag>,
    cfg: &DslConfig,
    map: &SourceMap,
) -> Program {
    expand_impl(prog, diags, CfgLookup::Single(cfg), Some(map))
}

/// 全程序展开，按多作用域配置分派：每个 DSL 字面量经 `map` 还原到所属源文件，
/// 取该文件自己的 `lx.dsl.toml` 配置（依赖包/子模块互不串用）。
pub fn expand_with_scopes(
    prog: Program,
    diags: &mut Vec<Diag>,
    scopes: &DslScopes,
    map: &SourceMap,
) -> Program {
    expand_impl(prog, diags, CfgLookup::Scoped { scopes, map }, Some(map))
}

fn expand_impl(
    prog: Program,
    diags: &mut Vec<Diag>,
    cfg: CfgLookup<'_>,
    map: Option<&SourceMap>,
) -> Program {
    let mut syms = collect_symbols(&prog.items);
    syms.pkg_prefixes = prog.pkg_prefixes.clone();
    let mut prog = prog;
    let mut cx = Ctx {
        diags,
        next: 0,
        syms: &syms,
        cfg,
        mod_path: Vec::new(),
        synth_seq: HashMap::new(),
        map,
    };
    for item in &mut prog.items {
        expand_item(item, &mut cx);
    }
    prog
}

/// 配置查找方式：单配置（md 块/单文件入口/测试）或按合并源码偏移查多作用域配置。
#[derive(Clone, Copy)]
enum CfgLookup<'s> {
    Single(&'s DslConfig),
    Scoped {
        scopes: &'s DslScopes,
        map: &'s SourceMap,
    },
}

impl<'s> CfgLookup<'s> {
    fn at(&self, offset: usize) -> &'s DslConfig {
        match self {
            CfgLookup::Single(cfg) => cfg,
            CfgLookup::Scoped { scopes, map } => {
                let (path, _) = map.origin(offset);
                scopes.config_at(path)
            }
        }
    }
}

struct Ctx<'d, 's> {
    diags: &'d mut Vec<Diag>,
    /// 全程序唯一的临时名编号，避免展开产物彼此撞名
    next: usize,
    /// 整份程序的声明符号表（`ui` 转换器用；xml 不用）
    syms: &'s Symbols,
    /// `lx.dsl.toml` 配置查找（单配置或按偏移多作用域）
    cfg: CfgLookup<'s>,
    /// 当前程序的源映射（有则用 path+文件内偏移生成稳定的合成 span）
    map: Option<&'s SourceMap>,
    /// 当前正在展开的模块路径（`ui` 标签/类型的解析视角）
    mod_path: Vec<String>,
    /// 同一源码位置上第几次合成调用（`build_call` 的占位 span 序号）。按源码偏移计数，
    /// 不依赖全程序展开顺序：不同入口/模块子集展开同一文件时得到相同 span，
    /// 前端缓存才能跨入口复用 sema 结果。
    synth_seq: HashMap<usize, usize>,
}

fn expand_item(item: &mut Item, cx: &mut Ctx) {
    match item {
        Item::Fn(f) => expand_fn(f, cx),
        Item::Struct(s) => {
            for m in &mut s.methods {
                expand_fn(m, cx);
            }
        }
        Item::Enum(_) | Item::Use(_) | Item::ExternType(_) | Item::TypeAlias(_) => {}
        Item::Trait(t) => {
            for m in &mut t.methods {
                for p in &mut m.params {
                    if let Some(d) = &mut p.default {
                        expand_expr_tree(d, cx);
                    }
                }
                if let Some(b) = &mut m.body {
                    expand_block(b, cx);
                }
            }
        }
        Item::Impl(i) => {
            for m in &mut i.methods {
                expand_fn(m, cx);
            }
        }
        Item::Mod(m) => {
            if let Some(items) = &mut m.items {
                cx.mod_path.push(m.name.clone());
                for it in items {
                    expand_item(it, cx);
                }
                cx.mod_path.pop();
            }
        }
        Item::Const(c) => expand_expr_tree(&mut c.value, cx),
        Item::GlobalLet(g) => expand_expr_tree(&mut g.value, cx),
    }
}

fn expand_fn(f: &mut FnDecl, cx: &mut Ctx) {
    for p in &mut f.params {
        if let Some(d) = &mut p.default {
            expand_expr_tree(d, cx);
        }
    }
    if let Some(b) = &mut f.body {
        expand_block(b, cx);
    }
}

fn expand_block(b: &mut Block, cx: &mut Ctx) {
    for s in &mut b.stmts {
        match &mut s.kind {
            StmtKind::Let { init, .. } => expand_expr_tree(init, cx),
            StmtKind::Defer(e) | StmtKind::ErrDefer(e) => expand_expr_tree(e, cx),
            StmtKind::Assign { place, value, .. } => {
                expand_expr_tree(place, cx);
                expand_expr_tree(value, cx);
            }
            StmtKind::Return(e) | StmtKind::Break { value: e, .. } => {
                if let Some(e) = e {
                    expand_expr_tree(e, cx);
                }
            }
            StmtKind::Continue { label: _ } => {}
            StmtKind::While { cond, body, .. } => {
                expand_expr_tree(cond, cx);
                expand_block(body, cx);
            }
            StmtKind::Loop { body: b, .. } => expand_block(b, cx),
            StmtKind::For { iter, body, .. } => {
                expand_expr_tree(iter, cx);
                expand_block(body, cx);
            }
            StmtKind::Expr { expr, .. } => expand_expr_tree(expr, cx),
        }
    }
}

/// 前序遍历一棵表达式树：遇到 `Dsl` 就地替换，然后继续下降进替换后的树
/// （`${...}` 里可以再嵌套 DSL，P11）。
fn expand_expr_tree(root: &mut Expr, cx: &mut Ctx) {
    crate::lower::visit_expr_mut(root, &mut |e| {
        if matches!(e.kind, ExprKind::Dsl { .. }) {
            let placeholder = Expr::new(ExprKind::Tuple(Vec::new()), e.span);
            let old = std::mem::replace(e, placeholder);
            *e = expand_one(old, cx);
        }
    });
}

fn unit_expr(span: Span) -> Expr {
    Expr::new(ExprKind::Block(Block { stmts: Vec::new() }), span)
}

fn expand_one(e: Expr, cx: &mut Ctx) -> Expr {
    let span = e.span;
    let ExprKind::Dsl {
        prefix,
        raw,
        content_start,
        raw_fence,
    } = e.kind
    else {
        return e;
    };
    match prefix.as_str() {
        "xml" => {
            if raw_fence {
                cx.diags.push(Diag::new(
                    "LX0362",
                    "原始反引号围栏只用于 `code` 基座 DSL，`xml` 请使用单反引号模板",
                    span,
                ));
                return unit_expr(span);
            }
            let mut p = XmlParser {
                raw: &raw,
                base: content_start,
                diags: cx.diags,
                i: 0,
                cx_next: &mut cx.next,
                prefix: "xml".to_string(),
                typed: false,
            };
            match p.parse_doc() {
                Ok(root) => p.expand_element(root, span),
                Err(()) => unit_expr(span),
            }
        }
        "ui" => {
            if raw_fence {
                cx.diags.push(Diag::new(
                    "LX0362",
                    "原始反引号围栏只用于 `code` 基座 DSL，`ui` 请使用单反引号模板",
                    span,
                ));
                return unit_expr(span);
            }
            expand_ui(&raw, content_start, span, cx)
        }
        "code" => expand_code_dsl(&raw, content_start, span, raw_fence, None, "lx", cx),
        _ => {
            let cfg = cx.cfg.at(span.start);
            if let Some(entry) = cfg.entry(&prefix) {
                match entry.base {
                    DslBase::Str => {
                        if raw_fence {
                            cx.diags.push(Diag::new(
                                "LX0362",
                                format!(
                                    "原始反引号围栏只用于 `code` 基座 DSL，`{}` 是 str 基座",
                                    entry.prefix
                                ),
                                span,
                            ));
                            return unit_expr(span);
                        }
                        expand_str_dsl(&raw, content_start, span, entry, cx)
                    }
                    DslBase::Xml => {
                        if raw_fence {
                            cx.diags.push(Diag::new(
                                "LX0362",
                                format!(
                                    "原始反引号围栏只用于 `code` 基座 DSL，`{}` 是 XML 基座",
                                    entry.prefix
                                ),
                                span,
                            ));
                            return unit_expr(span);
                        }
                        expand_cfg_xml(&raw, content_start, span, entry, cx)
                    }
                    DslBase::Code => expand_code_dsl(
                        &raw,
                        content_start,
                        span,
                        raw_fence,
                        entry.render.as_deref(),
                        &entry.language,
                        cx,
                    ),
                }
            } else {
                cx.diags.push(Diag::new(
                    "LX0361",
                    format!(
                        "未注册的 DSL 前缀 `{prefix}`；内置前缀目前只有 `xml`、`ui` 与 `code`，自定义前缀请在 `lx.dsl.toml` 里用 `[[dsl]]` + `prefix = \"{prefix}\"` 注册（若想要运行时 DSL，请直接调用函数并传字符串）"
                    ),
                    span,
                ));
                unit_expr(span)
            }
        }
    }
}

/// `base = "code"` / 内建 `code`：校验内嵌 lx 源码语法，并把去掉公共缩进后的文本
/// 作为字符串字面量产出；配置了 `render` 时再包一层调用。
fn expand_code_dsl(
    raw: &str,
    content_start: usize,
    span: Span,
    raw_fence: bool,
    render: Option<&str>,
    language: &str,
    cx: &mut Ctx,
) -> Expr {
    if !raw_fence {
        cx.diags.push(Diag::new(
            "LX0362",
            "code 基座 DSL 必须使用至少三个反引号的原始围栏，例如 code```...```",
            span,
        ));
        return unit_expr(span);
    }
    if language != "lx" {
        cx.diags.push(Diag::new(
            "LX0365",
            format!("未知的 code 基座语言后端 `{language}`"),
            span,
        ));
        return unit_expr(span);
    }
    // 只做语法检查：内嵌示例/片段常缺少 import 与上下文，不做类型/语义检查。
    if !raw.trim().is_empty() {
        let before = cx.diags.len();
        let toks = lex_at(raw, content_start, cx.diags);
        if cx.diags.len() == before {
            let _ = parse_program_items_raw(&toks, cx.diags);
        }
    }
    let text = code_text_value(raw);
    let expr = Expr::new(ExprKind::Str(text), span);
    match render {
        None => expr,
        Some(spec) => str_render_call(spec, expr, span),
    }
}

/// code 字面量的运行时文本：统一换行、去首尾空行，并移除所有非空行的公共缩进。
fn code_text_value(raw: &str) -> String {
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
    let body: Vec<&str> = lines
        .iter()
        .map(|l| l.strip_prefix(indent).unwrap_or(l))
        .collect();
    body.join("\n")
}

// ---------------------------------------------------------------------------
// XML 子集解析器 + 展开
// ---------------------------------------------------------------------------

#[derive(Clone)]
enum Seg {
    Text(String),
    Expr(Expr),
}

struct ParsedAttr {
    name: String,
    value: Vec<Seg>,
    /// 无值属性（`<toggle disabled/>`）：仅 `ui`/配置 XML 允许，展开期按 `bool` 绑成 `true`
    bare: bool,
    /// 属性 spread（`...${expr}` / `...{expr}`）：仅 struct 字面量目标支持
    spread: Option<Expr>,
    /// 属性名在宿主源码里的区间（`ui` 映射诊断定位用）
    span: Span,
}

enum Child {
    Element(Element),
    Text(Vec<Seg>),
    /// 子节点 spread（`...${expr}` / `...{expr}`）：`children: Vec<T>` 里按序列展开
    Spread(Expr),
}

struct Element {
    name: String,
    /// 标签名（不含 `<`）在宿主源码里的区间
    span: Span,
    attrs: Vec<ParsedAttr>,
    children: Vec<Child>,
}

struct XmlParser<'a, 'd> {
    raw: &'a str,
    /// `raw[0]` 在宿主源文件里的绝对字节偏移（用于诊断定位）
    base: usize,
    diags: &'d mut Vec<Diag>,
    i: usize,
    cx_next: &'d mut usize,
    /// 当前字面量的前缀名（`xml` / `ui` / 配置自定义前缀），只用于诊断文案
    prefix: String,
    /// `ui`/配置 XML 支持扩展形态（无值布尔属性、`{expr}`、spread、`::`/`@` 标签路径）；
    /// 内建 `xml` 保持严格 XML 子集
    typed: bool,
}

fn is_xml_ws(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\r')
}

fn has_single_colon(s: &str) -> bool {
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b':' {
            if i + 1 < b.len() && b[i + 1] == b':' {
                i += 2;
            } else if i > 0 && b[i - 1] == b':' {
                i += 1;
            } else {
                return true;
            }
        } else {
            i += 1;
        }
    }
    false
}

/// `ui`/配置 XML 标签名允许 `::` 模块路径与 `@` 包根前缀（如 `ui_kit::row` / `@row`）。
fn validate_typed_tag(name: &str) -> Result<(), String> {
    let parts: Vec<&str> = name.split("::").collect();
    let bad =
        || format!("标签名 `{name}` 不合法（模块路径用 `::`，路径段只允许字母、数字、`_`、`-`）");
    if parts.iter().any(|p| p.is_empty()) {
        return Err(bad());
    }
    for (i, p) in parts.iter().enumerate() {
        let body = if i == 0 {
            match p.strip_prefix('@') {
                Some(rest) => rest,
                None => *p,
            }
        } else {
            *p
        };
        if body.is_empty() {
            if i == 0 && *p == "@" && parts.len() > 1 {
                continue;
            }
            return Err(bad());
        }
        let first = body.chars().next().unwrap();
        if !(first.is_alphabetic() || first == '_') {
            return Err(bad());
        }
        if !body
            .chars()
            .all(|c| c.is_alphanumeric() || c == '_' || c == '-')
        {
            return Err(bad());
        }
    }
    Ok(())
}

fn push_text(segs: &mut Vec<Seg>, buf: &mut String) {
    if !buf.is_empty() {
        segs.push(Seg::Text(std::mem::take(buf)));
    }
}

impl<'a, 'd> XmlParser<'a, 'd> {
    fn span(&self, a: usize, b: usize) -> Span {
        Span::new(self.base + a, self.base + b)
    }

    fn err<T>(
        &mut self,
        code: &'static str,
        msg: impl Into<String>,
        a: usize,
        b: usize,
    ) -> Result<T, ()> {
        let sp = self.span(a, b);
        self.diags.push(Diag::new(code, msg, sp));
        Err(())
    }

    fn peek(&self) -> Option<char> {
        self.raw[self.i..].chars().next()
    }

    fn starts(&self, s: &str) -> bool {
        self.raw[self.i..].starts_with(s)
    }

    fn skip_ws(&mut self) {
        while let Some(c) = self.peek() {
            if is_xml_ws(c) {
                self.i += c.len_utf8();
            } else {
                break;
            }
        }
    }

    fn scan_name(&mut self) -> String {
        let start = self.i;
        let mut end = start;
        let mut first = true;
        while let Some(c) = self.raw[end..].chars().next() {
            let ok = if first {
                c.is_alphabetic() || c == '_' || (self.typed && c == '@')
            } else {
                c.is_alphanumeric() || matches!(c, '_' | '-' | '.' | ':')
            };
            if !ok {
                break;
            }
            first = false;
            end += c.len_utf8();
        }
        self.i = end;
        self.raw[start..end].to_string()
    }

    fn skip_comment(&mut self) -> Result<(), ()> {
        let start = self.i;
        if let Some(pos) = self.raw[self.i + 4..].find("-->") {
            self.i += 4 + pos + 3;
            Ok(())
        } else {
            self.i = self.raw.len();
            let msg = format!("{} 字面量注释 `<!--` 没有闭合", self.prefix);
            self.err("LX0362", msg, start, self.raw.len())
        }
    }

    fn decode_entity(&self) -> Option<(char, usize)> {
        let rest = &self.raw[self.i..];
        for (ent, ch) in [
            ("&lt;", '<'),
            ("&gt;", '>'),
            ("&amp;", '&'),
            ("&quot;", '"'),
            ("&apos;", '\''),
        ] {
            if rest.starts_with(ent) {
                return Some((ch, ent.len()));
            }
        }
        if !rest.starts_with("&#") {
            return None;
        }
        let semi = rest.find(';')?;
        if semi > 12 {
            return None;
        }
        let body = &rest[2..semi];
        let code = if let Some(hex) = body.strip_prefix('x').or_else(|| body.strip_prefix('X')) {
            if hex.is_empty() || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
                return None;
            }
            u32::from_str_radix(hex, 16).ok()?
        } else {
            if body.is_empty() || !body.chars().all(|c| c.is_ascii_digit()) {
                return None;
            }
            body.parse::<u32>().ok()?
        };
        let ch = char::from_u32(code)?;
        Some((ch, semi + 1))
    }

    fn parse_interp_at(
        &mut self,
        start: usize,
        expr_start: usize,
        label: &str,
    ) -> Result<Expr, ()> {
        let Some(end) = template_expr_end(self.raw, expr_start) else {
            let msg = format!("插值 `{label}` 没有闭合");
            return self.err("LX0362", msg, start, self.raw.len());
        };
        let fragment = &self.raw[expr_start..end];
        let trimmed = fragment.trim();
        if trimmed.is_empty() {
            let shown = format!("{label}}}");
            let msg = format!("插值 `{shown}` 不能为空");
            return self.err("LX0362", msg, start, end + 1);
        }
        let lead = fragment.len() - fragment.trim_start().len();
        let abs = self.base + expr_start + lead;
        let toks = lex_at(trimmed, abs, &mut *self.diags);
        let Some(expr) = parse_expr_tokens(&toks, self.diags) else {
            self.i = end + 1;
            return Err(());
        };
        self.i = end + 1;
        Ok(expr)
    }

    fn parse_interp(&mut self) -> Result<Expr, ()> {
        let start = self.i; // at '$'
        self.parse_interp_at(start, start + 2, "${")
    }

    /// `ui`/配置 XML 的 `{expr}` 形态（当前位置在 `{`）
    fn parse_brace_expr(&mut self) -> Result<Expr, ()> {
        let start = self.i;
        self.parse_interp_at(start, start + 1, "{")
    }

    fn parse_attr_value(
        &mut self,
        quote: char,
        attr: &str,
        open_at: usize,
    ) -> Result<Vec<Seg>, ()> {
        let mut segs: Vec<Seg> = Vec::new();
        let mut buf = String::new();
        while let Some(c) = self.peek() {
            if c == quote {
                self.i += c.len_utf8();
                push_text(&mut segs, &mut buf);
                return Ok(segs);
            }
            if c == '$' && self.starts("${") {
                push_text(&mut segs, &mut buf);
                let e = self.parse_interp()?;
                segs.push(Seg::Expr(e));
                continue;
            }
            if self.typed && c == '{' {
                push_text(&mut segs, &mut buf);
                let e = self.parse_brace_expr()?;
                segs.push(Seg::Expr(e));
                continue;
            }
            if c == '\\' && self.starts("\\`") {
                buf.push('`');
                self.i += 2;
                continue;
            }
            if c == '&' {
                if let Some((ch, len)) = self.decode_entity() {
                    buf.push(ch);
                    self.i += len;
                    continue;
                }
            }
            let len = c.len_utf8();
            buf.push(c);
            self.i += len;
        }
        let msg = format!("属性 `{attr}` 的值没有闭合");
        self.err("LX0362", msg, open_at, self.raw.len())
    }

    fn parse_text_node(&mut self) -> Result<Vec<Seg>, ()> {
        let mut segs: Vec<Seg> = Vec::new();
        let mut buf = String::new();
        while let Some(c) = self.peek() {
            if c == '<' {
                break;
            }
            if c == '$' && self.starts("${") {
                push_text(&mut segs, &mut buf);
                let e = self.parse_interp()?;
                segs.push(Seg::Expr(e));
                continue;
            }
            if self.typed && c == '{' {
                push_text(&mut segs, &mut buf);
                let e = self.parse_brace_expr()?;
                segs.push(Seg::Expr(e));
                continue;
            }
            if c == '\\' && self.starts("\\`") {
                buf.push('`');
                self.i += 2;
                continue;
            }
            if c == '&' {
                if let Some((ch, len)) = self.decode_entity() {
                    buf.push(ch);
                    self.i += len;
                    continue;
                }
            }
            let len = c.len_utf8();
            buf.push(c);
            self.i += len;
        }
        push_text(&mut segs, &mut buf);
        Ok(segs)
    }

    fn parse_doc(&mut self) -> Result<Element, ()> {
        let roots = self.parse_roots(false)?;
        let mut elems: Vec<Element> = roots
            .into_iter()
            .filter_map(|c| match c {
                Child::Element(e) => Some(e),
                Child::Text(_) | Child::Spread(_) => None,
            })
            .collect();
        match elems.len() {
            1 => Ok(elems.remove(0)),
            0 => self.err(
                "LX0363",
                format!(
                    "{} 字面量必须正好包含一个根元素（实际没有根元素）",
                    self.prefix
                ),
                0,
                self.raw.len(),
            ),
            n => {
                let hint = if self.prefix == "xml" {
                    "；多根片段请用 `ui` 前缀"
                } else {
                    "；多根片段请在 `lx.dsl.toml` 里把该前缀的 `roots` 设为 \"fragment\""
                };
                self.err(
                    "LX0363",
                    format!(
                        "{} 字面量只能有一个根元素（实际有 {n} 个）{hint}",
                        self.prefix
                    ),
                    0,
                    self.raw.len(),
                )
            }
        }
    }

    /// `ui` 前缀允许片段（P4）：零个或多个根元素/文本节点，全部按源顺序返回。
    fn parse_ui_doc(&mut self) -> Result<Vec<Child>, ()> {
        self.parse_roots(true)
    }

    /// 解析字面量顶层节点。`allow_text` 为真（`ui`）时根级文本也是合法片段节点。
    fn parse_roots(&mut self, allow_text: bool) -> Result<Vec<Child>, ()> {
        let mut roots: Vec<Element> = Vec::new();
        let mut out: Vec<Child> = Vec::new();
        loop {
            self.skip_ws();
            if self.i >= self.raw.len() {
                break;
            }
            if self.starts("<!--") {
                self.skip_comment()?;
                continue;
            }
            if self.starts("<![CDATA[") {
                let (a, b) = (self.i, (self.i + 9).min(self.raw.len()));
                return self.err("LX0364", "DSL 字面量不支持 CDATA", a, b);
            }
            if self.starts("<!DOCTYPE") || self.starts("<!") {
                let b = self.raw[self.i..]
                    .find('>')
                    .map(|p| self.i + p + 1)
                    .unwrap_or(self.raw.len());
                let a = self.i;
                return self.err("LX0364", "DSL 字面量不支持 DOCTYPE", a, b);
            }
            if self.starts("<?") {
                let b = self.raw[self.i..]
                    .find("?>")
                    .map(|p| self.i + p + 2)
                    .unwrap_or(self.raw.len());
                let a = self.i;
                return self.err("LX0364", "DSL 字面量不支持处理指令（`<?...?>`）", a, b);
            }
            if self.starts("</") {
                let a = self.i;
                return self.err(
                    "LX0362",
                    "多余的结束标签（没有对应的开始标签）",
                    a,
                    (a + 2).min(self.raw.len()),
                );
            }
            if allow_text && self.typed && (self.starts("...${") || self.starts("...{")) {
                self.i += 3;
                let e = if self.starts("${") {
                    self.parse_interp()?
                } else {
                    self.parse_brace_expr()?
                };
                out.push(Child::Spread(e));
                continue;
            }
            if self.peek() == Some('<') {
                let el = self.parse_element(false)?;
                if allow_text {
                    out.push(Child::Element(el));
                } else {
                    roots.push(el);
                }
                continue;
            }
            if allow_text {
                let segs = self.parse_text_node()?;
                let segs = normalize_text_segs(segs, false);
                if !segs.is_empty() {
                    out.push(Child::Text(segs));
                }
                continue;
            }
            // 根元素之外的非空白文本
            let start = self.i;
            while let Some(c) = self.peek() {
                if c == '<' {
                    break;
                }
                self.i += c.len_utf8();
            }
            let text = &self.raw[start..self.i];
            if text.chars().any(|c| !is_xml_ws(c)) {
                return self.err("LX0362", "根元素之外不能有文本", start, self.i);
            }
        }
        if allow_text {
            Ok(out)
        } else {
            Ok(roots.into_iter().map(Child::Element).collect())
        }
    }

    fn parse_element(&mut self, inherited_preserve: bool) -> Result<Element, ()> {
        let open_start = self.i;
        self.i += 1; // '<'
        let name_start = self.i;
        let name = self.scan_name();
        let name_span = self.span(name_start, self.i);
        if name.is_empty() {
            return self.err(
                "LX0362",
                "标签名为空（`<` 后需要标签名）",
                open_start,
                (open_start + 1).min(self.raw.len()),
            );
        }
        if self.typed {
            if has_single_colon(&name) {
                let msg = format!("不支持命名空间标签 `{name}`");
                return self.err("LX0364", msg, open_start, self.i);
            }
            if let Err(reason) = validate_typed_tag(&name) {
                return self.err("LX0362", reason, open_start, self.i);
            }
        } else if name.contains(':') {
            let msg = format!("不支持命名空间标签 `{name}`");
            return self.err("LX0364", msg, open_start, self.i);
        }
        let mut attrs: Vec<ParsedAttr> = Vec::new();
        let mut self_preserve = false;
        let self_closing;
        loop {
            self.skip_ws();
            if self.starts("/>") {
                self.i += 2;
                self_closing = true;
                break;
            }
            match self.peek() {
                Some('>') => {
                    self.i += 1;
                    self_closing = false;
                    break;
                }
                None => {
                    let msg = format!("开始标签 `<{name}>` 没有闭合（缺少 `>`）");
                    return self.err("LX0362", msg, open_start, self.raw.len());
                }
                _ => {}
            }
            if self.typed && self.starts("...") && !self.starts("....") {
                let spread_start = self.i;
                self.i += 3;
                self.skip_ws();
                let expr = if self.starts("${") {
                    self.parse_interp()?
                } else if self.peek() == Some('{') {
                    self.parse_brace_expr()?
                } else {
                    return self.err(
                        "LX0362",
                        "属性 spread 必须写成 `...${expr}` 或 `...{expr}`",
                        spread_start,
                        (spread_start + 3).min(self.raw.len()),
                    );
                };
                attrs.push(ParsedAttr {
                    name: String::new(),
                    value: Vec::new(),
                    bare: false,
                    spread: Some(expr),
                    span: self.span(spread_start, self.i),
                });
                continue;
            }
            let attr_start = self.i;
            let aname = self.scan_name();
            if aname.is_empty() {
                let msg = format!("标签 `<{name}>` 的属性名不合法");
                return self.err(
                    "LX0362",
                    msg,
                    attr_start,
                    (attr_start + 1).min(self.raw.len()),
                );
            }
            if aname.starts_with('@') {
                let msg = format!("标签 `<{name}>` 的属性名不合法");
                return self.err(
                    "LX0362",
                    msg,
                    attr_start,
                    (attr_start + 1).min(self.raw.len()),
                );
            }
            if aname == "xmlns"
                || aname.starts_with("xmlns:")
                || (aname.contains(':') && aname != "xml:space")
            {
                let msg = format!("不支持命名空间属性 `{aname}`");
                return self.err("LX0364", msg, attr_start, self.i);
            }
            let name_end = self.i;
            self.skip_ws();
            if self.peek() != Some('=') {
                if self.typed {
                    attrs.push(ParsedAttr {
                        name: aname,
                        value: Vec::new(),
                        bare: true,
                        spread: None,
                        span: self.span(attr_start, name_end),
                    });
                    continue;
                }
                let msg = format!("属性 `{aname}` 缺少 `=`");
                return self.err("LX0362", msg, attr_start, self.i);
            }
            self.i += 1;
            self.skip_ws();
            if self.typed && self.peek() == Some('{') {
                let e = self.parse_brace_expr()?;
                attrs.push(ParsedAttr {
                    name: aname,
                    value: vec![Seg::Expr(e)],
                    bare: false,
                    spread: None,
                    span: self.span(attr_start, self.i),
                });
                continue;
            }
            if self.typed && self.starts("${") {
                let e = self.parse_interp()?;
                attrs.push(ParsedAttr {
                    name: aname,
                    value: vec![Seg::Expr(e)],
                    bare: false,
                    spread: None,
                    span: self.span(attr_start, self.i),
                });
                continue;
            }
            let quote = match self.peek() {
                Some(q @ ('"' | '\'')) => q,
                _ => {
                    let msg = format!("属性 `{aname}` 的值必须用双引号或单引号包裹");
                    return self.err("LX0362", msg, attr_start, self.i);
                }
            };
            let val_start = self.i;
            self.i += 1;
            let value = self.parse_attr_value(quote, &aname, val_start)?;
            if aname == "xml:space"
                && value.len() == 1
                && matches!(&value[0], Seg::Text(t) if t == "preserve")
            {
                self_preserve = true;
            }
            attrs.push(ParsedAttr {
                name: aname,
                value,
                bare: false,
                spread: None,
                span: self.span(attr_start, self.i),
            });
        }
        let preserve = inherited_preserve || self_preserve;
        let mut children: Vec<Child> = Vec::new();
        if !self_closing {
            loop {
                if self.i >= self.raw.len() {
                    let msg = format!("标签 `<{name}>` 没有闭合（缺少 `</{name}>`）");
                    return self.err("LX0362", msg, open_start, open_start + 1);
                }
                if self.starts("</") {
                    let close_start = self.i;
                    self.i += 2;
                    let close = self.scan_name();
                    if close.is_empty() {
                        return self.err("LX0362", "结束标签缺少标签名", close_start, self.i);
                    }
                    if close != name {
                        let msg = format!("结束标签 `</{close}>` 与开始标签 `<{name}>` 不匹配");
                        return self.err("LX0362", msg, close_start, self.i);
                    }
                    self.skip_ws();
                    if self.peek() != Some('>') {
                        let msg = format!("结束标签 `</{close}>` 缺少 `>`");
                        return self.err("LX0362", msg, close_start, self.i);
                    }
                    self.i += 1;
                    break;
                }
                if self.starts("<!--") {
                    self.skip_comment()?;
                    continue;
                }
                if self.starts("<![CDATA[") {
                    let (a, b) = (self.i, (self.i + 9).min(self.raw.len()));
                    return self.err("LX0364", "DSL 字面量不支持 CDATA", a, b);
                }
                if self.starts("<!") {
                    let a = self.i;
                    let b = self.raw[self.i..]
                        .find('>')
                        .map(|p| self.i + p + 1)
                        .unwrap_or(self.raw.len());
                    return self.err("LX0364", "DSL 字面量不支持 DOCTYPE / 声明", a, b);
                }
                if self.starts("<?") {
                    let a = self.i;
                    let b = self.raw[self.i..]
                        .find("?>")
                        .map(|p| self.i + p + 2)
                        .unwrap_or(self.raw.len());
                    return self.err("LX0364", "DSL 字面量不支持处理指令（`<?...?>`）", a, b);
                }
                if self.typed {
                    let save = self.i;
                    self.skip_ws();
                    if self.starts("...${") || self.starts("...{") {
                        self.i += 3;
                        let e = if self.starts("${") {
                            self.parse_interp()?
                        } else {
                            self.parse_brace_expr()?
                        };
                        children.push(Child::Spread(e));
                        continue;
                    }
                    self.i = save;
                }
                if self.peek() == Some('<') {
                    let child = self.parse_element(preserve)?;
                    children.push(Child::Element(child));
                    continue;
                }
                let segs = self.parse_text_node()?;
                let segs = normalize_text_segs(segs, preserve);
                if !segs.is_empty() {
                    children.push(Child::Text(segs));
                }
            }
        }
        Ok(Element {
            name,
            span: name_span,
            attrs,
            children,
        })
    }

    // -- 展开 -------------------------------------------------------------

    fn next_temp(&mut self, kind: &str) -> String {
        let n = *self.cx_next;
        *self.cx_next += 1;
        format!("__dsl_{n}_{kind}")
    }

    fn expand_element(&mut self, el: Element, span: Span) -> Expr {
        let attrs_expr = if el.attrs.is_empty() {
            vec_new(span)
        } else {
            let tmp = self.next_temp("a");
            let items: Vec<Expr> = el
                .attrs
                .into_iter()
                .map(|a| {
                    let val = attr_value_expr(a.value, span);
                    Expr::new(ExprKind::Tuple(vec![str_expr(&a.name, span), val]), span)
                })
                .collect();
            vec_block(
                Type::Path {
                    path: vec!["Vec".to_string()],
                    args: vec![Type::Tuple(vec![
                        Type::Path {
                            path: vec!["str".to_string()],
                            args: vec![],
                        },
                        Type::Path {
                            path: vec!["str".to_string()],
                            args: vec![],
                        },
                    ])],
                },
                items,
                &tmp,
                span,
            )
        };
        let children_expr = if el.children.is_empty() {
            vec_new(span)
        } else {
            let tmp = self.next_temp("c");
            let mut items: Vec<Expr> = Vec::with_capacity(el.children.len());
            for c in el.children {
                match c {
                    Child::Element(child) => {
                        let inner = self.expand_element(child, span);
                        items.push(variant_call(
                            &["core", "xml", "XmlItem", "Element"],
                            vec![inner],
                            span,
                        ));
                    }
                    Child::Text(segs) => items.push(text_item_expr(segs, span)),
                    Child::Spread(_) => {}
                }
            }
            vec_block(
                Type::Path {
                    path: vec!["Vec".to_string()],
                    args: vec![Type::Path {
                        path: vec!["core".to_string(), "xml".to_string(), "XmlItem".to_string()],
                        args: vec![],
                    }],
                },
                items,
                &tmp,
                span,
            )
        };
        Expr::new(
            ExprKind::StructLit {
                path: vec!["core".to_string(), "xml".to_string(), "XmlNode".to_string()],
                fields: vec![
                    FieldInit {
                        name: "name".to_string(),
                        value: Some(str_expr(&el.name, span)),
                    },
                    FieldInit {
                        name: "attrs".to_string(),
                        value: Some(attrs_expr),
                    },
                    FieldInit {
                        name: "children".to_string(),
                        value: Some(children_expr),
                    },
                ],
                rest: None,
            },
            span,
        )
    }
}

fn normalize_text_segs(segs: Vec<Seg>, preserve: bool) -> Vec<Seg> {
    if preserve {
        return segs;
    }
    let mut segs: Vec<Seg> = segs;
    if let Some(Seg::Text(t)) = segs.first_mut() {
        *t = t.trim_start_matches(is_xml_ws).to_string();
    }
    if let Some(Seg::Text(t)) = segs.last_mut() {
        *t = t.trim_end_matches(is_xml_ws).to_string();
    }
    segs.retain(|s| !matches!(s, Seg::Text(t) if t.is_empty()));
    segs
}

// ---------------------------------------------------------------------------
// AST 构造辅助
// ---------------------------------------------------------------------------

fn str_expr(s: &str, span: Span) -> Expr {
    Expr::new(ExprKind::Str(s.to_string()), span)
}

fn path_expr(path: &[&str], span: Span) -> Expr {
    Expr::new(
        ExprKind::Path(path.iter().map(|s| s.to_string()).collect()),
        span,
    )
}

fn to_string_call(e: Expr, span: Span) -> Expr {
    // 合成调用的 span 不能与所在外层调用共用 `span.start`：sema 命名实参归一表
    // 按调用点 `span.start` 索引，否则 lower 会把外层归一实参错套到内层调用上。
    let inner = Span::new(span.end, span.end);
    Expr::new(
        ExprKind::Call {
            callee: Box::new(path_expr(&["to_string"], inner)),
            args: vec![e],
            labels: vec![None],
        },
        inner,
    )
}

fn variant_call(path: &[&str], args: Vec<Expr>, span: Span) -> Expr {
    let labels = vec![None; args.len()];
    Expr::new(
        ExprKind::Call {
            callee: Box::new(path_expr(path, span)),
            args,
            labels,
        },
        span,
    )
}

fn vec_new(span: Span) -> Expr {
    Expr::new(
        ExprKind::Call {
            callee: Box::new(path_expr(&["Vec", "new"], span)),
            args: vec![],
            labels: vec![],
        },
        span,
    )
}

/// 文本节点 → `XmlItem::Text(字符串拼接)`。`${expr}` 在文本位置按字符串形态
/// （`to_string(expr)`）参与拼接。
fn text_item_expr(segs: Vec<Seg>, span: Span) -> Expr {
    let mut parts: Vec<Expr> = Vec::new();
    for seg in segs {
        match seg {
            Seg::Text(t) => {
                if !t.is_empty() {
                    parts.push(str_expr(&t, span));
                }
            }
            Seg::Expr(e) => parts.push(to_string_call(e, span)),
        }
    }
    let string_expr = concat_parts(parts, span);
    variant_call(&["core", "xml", "XmlItem", "Text"], vec![string_expr], span)
}

/// 属性值：`XmlNode.attrs` 恒为 `(str, str)`，所以 `${expr}` 在属性位置
/// 也按字符串形态（`to_string(expr)`）参与拼接。（`ui` 前缀的值形态在阶段 2
/// 按目标形参/字段类型决定，与这里不同。）
fn attr_value_expr(segs: Vec<Seg>, span: Span) -> Expr {
    let mut parts: Vec<Expr> = Vec::new();
    for seg in segs {
        match seg {
            Seg::Text(t) => {
                if !t.is_empty() {
                    parts.push(str_expr(&t, span));
                }
            }
            Seg::Expr(e) => parts.push(to_string_call(e, span)),
        }
    }
    concat_parts(parts, span)
}

fn concat_parts(parts: Vec<Expr>, span: Span) -> Expr {
    let mut iter = parts.into_iter();
    let Some(mut acc) = iter.next() else {
        return str_expr("", span);
    };
    for p in iter {
        acc = Expr::new(
            ExprKind::Binary {
                op: BinOp::Add,
                lhs: Box::new(acc),
                rhs: Box::new(p),
            },
            span,
        );
    }
    acc
}

enum VecItem {
    Value(Expr),
    /// `...${expr}` 子/根 spread：`for v in expr { tmp.push(v) }`
    Spread {
        expr: Expr,
        var: String,
    },
}

fn vec_block(elem_ty: Type, items: Vec<Expr>, tmp: &str, span: Span) -> Expr {
    let items = items.into_iter().map(VecItem::Value).collect();
    vec_block_items(elem_ty, items, tmp, span)
}

fn vec_block_items(elem_ty: Type, items: Vec<VecItem>, tmp: &str, span: Span) -> Expr {
    // 合成节点的 span 不能与所在调用共用 `span.start`：sema 的命名实参归一表按
    // 调用点 `span.start` 索引，若内层 `Vec::new()` 与外部调用同起点，lower 会把
    // 外层的归一实参错套到 `Vec::new` 上。
    let inner = Span::new(span.end, span.end);
    let mut stmts: Vec<Stmt> = Vec::with_capacity(items.len() + 2);
    stmts.push(Stmt {
        kind: StmtKind::Let {
            pat: Pat::Binding(tmp.to_string(), inner),
            ty: Some(elem_ty),
            init: vec_new(inner),
            is_mut: true,
        },
        span,
    });
    let push_stmt = |arg: Expr| -> Stmt {
        let push = Expr::new(
            ExprKind::Call {
                callee: Box::new(Expr::new(
                    ExprKind::Field {
                        base: Box::new(path_expr(&[tmp], inner)),
                        name: "push".to_string(),
                    },
                    inner,
                )),
                args: vec![arg],
                labels: vec![None],
            },
            inner,
        );
        Stmt {
            kind: StmtKind::Expr {
                expr: push,
                semi: true,
            },
            span,
        }
    };
    for it in items {
        match it {
            VecItem::Value(it) => stmts.push(push_stmt(it)),
            VecItem::Spread { expr, var } => {
                let arg = path_expr(&[&var], inner);
                let body = Block {
                    stmts: vec![push_stmt(arg)],
                };
                stmts.push(Stmt {
                    kind: StmtKind::For {
                        label: None,
                        pat: Pat::Binding(var, inner),
                        index_pat: None,
                        iter: expr,
                        body,
                    },
                    span,
                });
            }
        }
    }
    stmts.push(Stmt {
        kind: StmtKind::Expr {
            expr: path_expr(&[tmp], inner),
            semi: false,
        },
        span,
    });
    Expr::new(ExprKind::Block(Block { stmts }), span)
}

// ---------------------------------------------------------------------------
// `ui` 转换器（阶段 2）：声明符号表 + 模块路径解析
// ---------------------------------------------------------------------------

#[derive(Clone)]
struct ParamInfo {
    name: String,
    label: bool,
    has_default: bool,
    ty: Option<Type>,
}

#[derive(Clone)]
struct FnMeta {
    params: Vec<ParamInfo>,
    ret: Option<Type>,
    /// 声明所在的模块路径（形参类型/返回类型的解析视角）
    owner_mod: Vec<String>,
}

#[derive(Clone)]
struct StructMeta {
    fields: Vec<(String, Type, Option<Box<Expr>>)>,
    owner_mod: Vec<String>,
}

#[derive(Clone)]
struct EnumMeta {
    variants: Vec<(String, bool)>,
    owner_mod: Vec<String>,
}

#[derive(Default)]
struct Symbols {
    fns: HashMap<String, FnMeta>,
    structs: HashMap<String, StructMeta>,
    enums: HashMap<String, EnumMeta>,
    /// (目标类型规范键, 方法名) → 元信息（只收无 self 的关联函数，供 `Type::new(...)`）
    methods: HashMap<(String, String), FnMeta>,
    /// 模块规范键 → `(绑定名, use 原始路径)`
    uses: HashMap<String, Vec<(String, Vec<String>)>>,
    /// 类型别名规范键（子标签返回类型检查时遇到别名跳过，交 sema 兜底）
    aliases: std::collections::HashSet<String>,
    /// 依赖包前缀（与 sema 的 `pkg_prefixes` 同口径，用于 `@`/包根解析）
    pkg_prefixes: Vec<String>,
}

fn key_join(mod_path: &[String], name: &str) -> String {
    if mod_path.is_empty() {
        name.to_string()
    } else {
        format!("{}::{name}", mod_path.join("::"))
    }
}

fn params_of(f: &FnDecl) -> Vec<ParamInfo> {
    f.params
        .iter()
        .filter(|p| p.self_kind.is_none())
        .map(|p| ParamInfo {
            name: p.name.clone().unwrap_or_default(),
            label: p.label,
            has_default: p.default.is_some(),
            ty: p.ty.clone(),
        })
        .collect()
}

fn collect_symbols(items: &[Item]) -> Symbols {
    fn pass1(items: &[Item], mod_path: &mut Vec<String>, syms: &mut Symbols) {
        for item in items {
            match item {
                Item::Fn(f) => {
                    syms.fns.insert(
                        key_join(mod_path, &f.name),
                        FnMeta {
                            params: params_of(f),
                            ret: f.ret.clone(),
                            owner_mod: mod_path.clone(),
                        },
                    );
                }
                Item::Struct(s) => {
                    syms.structs.insert(
                        key_join(mod_path, &s.name),
                        StructMeta {
                            fields: s
                                .fields
                                .iter()
                                .map(|x| (x.name.clone(), x.ty.clone(), x.default.clone()))
                                .collect(),
                            owner_mod: mod_path.clone(),
                        },
                    );
                }
                Item::Enum(e) => {
                    syms.enums.insert(
                        key_join(mod_path, &e.name),
                        EnumMeta {
                            variants: e
                                .variants
                                .iter()
                                .map(|v| (v.name.clone(), matches!(v.fields, VariantFields::Unit)))
                                .collect(),
                            owner_mod: mod_path.clone(),
                        },
                    );
                }
                Item::TypeAlias(a) => {
                    syms.aliases.insert(key_join(mod_path, &a.name));
                }
                Item::Mod(m) => {
                    mod_path.push(m.name.clone());
                    if let Some(inner) = &m.items {
                        pass1(inner, mod_path, syms);
                    }
                    mod_path.pop();
                }
                _ => {}
            }
        }
    }
    fn pass2(items: &[Item], mod_path: &mut Vec<String>, syms: &mut Symbols) {
        for item in items {
            match item {
                Item::Impl(b) => {
                    if let Type::Path { path, .. } = &b.target {
                        if let Some(key) = resolve_type_key(syms, mod_path, path, 0) {
                            for m in &b.methods {
                                if m.params.iter().any(|p| p.self_kind.is_some()) {
                                    continue;
                                }
                                syms.methods.insert(
                                    (key.clone(), m.name.clone()),
                                    FnMeta {
                                        params: params_of(m),
                                        ret: m.ret.clone(),
                                        owner_mod: mod_path.clone(),
                                    },
                                );
                            }
                        }
                    }
                }
                Item::Use(u) => {
                    let Some(last) = u.path.last() else {
                        continue;
                    };
                    let bind = u.alias.clone().unwrap_or_else(|| last.clone());
                    syms.uses
                        .entry(mod_path.join("::"))
                        .or_default()
                        .push((bind, u.path.clone()));
                }
                Item::Mod(m) => {
                    mod_path.push(m.name.clone());
                    if let Some(inner) = &m.items {
                        pass2(inner, mod_path, syms);
                    }
                    mod_path.pop();
                }
                _ => {}
            }
        }
    }
    let mut syms = Symbols::default();
    let mut mod_path = Vec::new();
    pass1(items, &mut mod_path, &mut syms);
    mod_path.clear();
    pass2(items, &mut mod_path, &mut syms);
    syms
}

fn pkg_root_len(syms: &Symbols, mod_path: &[String]) -> usize {
    let mut best = 0;
    for p in &syms.pkg_prefixes {
        let n = p.split("::").count();
        if n > best && n <= mod_path.len() && p.split("::").zip(mod_path).all(|(a, b)| a == b) {
            best = n;
        }
    }
    best
}

/// 与 sema 的 `path_keys` 同口径：`@` 指当前包的根（依赖包按 `pkg_prefixes` 包边界截断）。
fn path_candidates(
    syms: &Symbols,
    mod_path: &[String],
    path: &[String],
    depth: usize,
) -> Vec<String> {
    let Some(head) = path.first() else {
        return Vec::new();
    };
    let floor = pkg_root_len(syms, mod_path);
    match head.as_str() {
        "@" => {
            let mut v = mod_path[..floor].to_vec();
            v.extend_from_slice(&path[1..]);
            vec![v.join("::")]
        }
        "self" => {
            let mut v = mod_path.to_vec();
            v.extend_from_slice(&path[1..]);
            vec![v.join("::")]
        }
        "super" => {
            let n = path.iter().take_while(|s| s.as_str() == "super").count();
            let mut base = mod_path.to_vec();
            for _ in 0..n {
                if base.len() > floor {
                    base.pop();
                }
            }
            base.extend_from_slice(&path[n..]);
            vec![base.join("::")]
        }
        _ => {
            let mut out = Vec::new();
            for i in (floor..=mod_path.len()).rev() {
                let mut v = mod_path[..i].to_vec();
                v.extend_from_slice(path);
                out.push(v.join("::"));
            }
            if floor > 0 && matches!(head.as_str(), "core" | "Result" | "Option") {
                out.push(path.join("::"));
            }
            if path.len() == 1 {
                out.extend(use_candidates(syms, mod_path, head, depth + 1));
            }
            out
        }
    }
}

fn use_candidates(syms: &Symbols, mod_path: &[String], name: &str, depth: usize) -> Vec<String> {
    if depth > 8 {
        return Vec::new();
    }
    let floor = pkg_root_len(syms, mod_path);
    for i in (floor..=mod_path.len()).rev() {
        let mk = mod_path[..i].join("::");
        if let Some(list) = syms.uses.get(&mk) {
            for (bind, raw) in list {
                if bind == name {
                    return path_candidates(syms, &mod_path[..i], raw, depth + 1);
                }
            }
        }
    }
    Vec::new()
}

fn resolve_fn_key(syms: &Symbols, mod_path: &[String], name: &str) -> Option<(String, FnMeta)> {
    let path = vec![name.to_string()];
    resolve_fn_path(syms, mod_path, &path)
}

/// 解析函数路径（`name` 或 `mod::name`），按当前模块 + `use` 视角。
fn resolve_fn_path(
    syms: &Symbols,
    mod_path: &[String],
    path: &[String],
) -> Option<(String, FnMeta)> {
    for k in path_candidates(syms, mod_path, path, 0) {
        if let Some(m) = syms.fns.get(&k) {
            return Some((k, m.clone()));
        }
    }
    None
}

enum TypeHit {
    Struct(StructMeta),
    Enum(EnumMeta),
}

/// 按当前模块/`use` 视角解析类型；找不到时按「模块后缀唯一」兜底（同 sema）。
fn resolve_type(syms: &Symbols, mod_path: &[String], path: &[String]) -> Option<(String, TypeHit)> {
    let key = resolve_type_key(syms, mod_path, path, 0)?;
    if let Some(s) = syms.structs.get(&key) {
        return Some((key, TypeHit::Struct(s.clone())));
    }
    if let Some(e) = syms.enums.get(&key) {
        return Some((key, TypeHit::Enum(e.clone())));
    }
    None
}

fn resolve_type_key(
    syms: &Symbols,
    mod_path: &[String],
    path: &[String],
    depth: usize,
) -> Option<String> {
    let cands = path_candidates(syms, mod_path, path, depth);
    for k in &cands {
        if syms.structs.contains_key(k) || syms.enums.contains_key(k) {
            return Some(k.clone());
        }
    }
    if path.len() == 1 {
        let suffix = format!("::{}", path[0]);
        let mut hits = syms
            .structs
            .keys()
            .chain(syms.enums.keys())
            .filter(|k| k.ends_with(&suffix));
        let first = hits.next()?.clone();
        if hits.next().is_none() {
            return Some(first);
        }
    }
    None
}

fn path_expr_vec(path: Vec<String>, span: Span) -> Expr {
    Expr::new(ExprKind::Path(path), span)
}

/// 把规范键（`a::b::name`）写成从当前模块可见的相对路径
fn rel_path(cur_mod: &[String], key: &str) -> Vec<String> {
    if key == "core" || key.starts_with("core::") {
        return key.split("::").map(|s| s.to_string()).collect();
    }
    let segs: Vec<&str> = key.split("::").collect();
    if segs.is_empty() {
        return Vec::new();
    }
    let owner = &segs[..segs.len() - 1];
    let name = segs[segs.len() - 1];
    let mut common = 0;
    while common < cur_mod.len() && common < owner.len() && cur_mod[common] == owner[common] {
        common += 1;
    }
    let mut out = Vec::new();
    for _ in common..cur_mod.len() {
        out.push("super".to_string());
    }
    for s in &owner[common..] {
        out.push((*s).to_string());
    }
    out.push(name.to_string());
    out
}

fn is_int_ty_name(name: &str) -> bool {
    matches!(
        name,
        "i8" | "i16" | "i32" | "i64" | "u8" | "u16" | "u32" | "u64" | "isize" | "usize"
    )
}

fn is_builtin_ty_name(name: &str) -> bool {
    is_int_ty_name(name)
        || matches!(
            name,
            "f32"
                | "f64"
                | "bool"
                | "char"
                | "str"
                | "Vec"
                | "Iter"
                | "Map"
                | "Set"
                | "Option"
                | "Result"
                | "Ptr"
                | "FfiCallback"
                | "Range"
                | "Future"
                | "Self"
        )
}

fn single_expr(segs: &[Seg]) -> Option<Expr> {
    if segs.len() == 1 {
        if let Seg::Expr(e) = &segs[0] {
            return Some(e.clone());
        }
    }
    None
}

/// 文本拼接成 `str` 表达式：纯文本是字面量；纯 `${expr}` 保留原表达式；
/// 混合时 `${expr}` 走 `to_string(expr)` 拼接（同 xml 文本口径）。
fn segs_str_expr(segs: &[Seg], span: Span) -> Expr {
    if segs.len() == 1 {
        match &segs[0] {
            Seg::Text(t) => return str_expr(t, span),
            Seg::Expr(e) => return e.clone(),
        }
    }
    let mut parts: Vec<Expr> = Vec::new();
    for seg in segs {
        match seg {
            Seg::Text(t) => {
                if !t.is_empty() {
                    parts.push(str_expr(t, span));
                }
            }
            Seg::Expr(e) => parts.push(to_string_call(e.clone(), span)),
        }
    }
    concat_parts(parts, span)
}

fn to_snake(s: &str) -> String {
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if c.is_ascii_uppercase() {
            if i > 0 && !out.ends_with('_') {
                out.push('_');
            }
            out.push(c.to_ascii_lowercase());
        } else {
            out.push(c);
        }
    }
    out
}

struct UiCtx<'a> {
    syms: &'a Symbols,
    cur_mod: &'a [String],
    diags: &'a mut Vec<Diag>,
    next: &'a mut usize,
    /// 文本子节点映射到的函数（`ui` 为 `text`；配置 DSL 取 `text_render`）
    text_fn: &'a str,
    /// 当前 DSL 前缀（诊断文案用）
    prefix: &'a str,
    /// 配置 XML 基座的节点表；`None` 表示 `ui` 的自动标签映射
    cfg_nodes: Option<&'a [DslNode]>,
    /// 按源码偏移计数的合成调用序号（见 Ctx::synth_seq）
    synth_seq: &'a mut HashMap<usize, usize>,
    map: Option<&'a SourceMap>,
}

/// 子标签返回类型的期望（来自父标签 `children: Vec<T>` 的元素类型 `T`）。
struct ChildExpect {
    ty: Type,
    parent: String,
}

impl UiCtx<'_> {
    fn err(&mut self, span: Span, msg: impl Into<String>) {
        self.diags.push(Diag::new("LX0365", msg, span));
    }

    /// 带 `ui` 专属码的诊断（`LX0346`–`LX0352`，口径见设计稿 §8.3）。
    fn err_at(&mut self, code: &'static str, span: Span, msg: impl Into<String>) {
        self.diags.push(Diag::new(code, msg, span));
    }

    fn next_temp(&mut self, kind: &str) -> String {
        let n = *self.next;
        *self.next += 1;
        format!("__dsl_{n}_{kind}")
    }
}

/// 把声明处的类型改写成当前模块视角可解析的类型（相对路径 / `super::`）。
fn rel_ty(cx: &UiCtx, ty: &Type, owner_mod: &[String]) -> Type {
    match ty {
        Type::Path { path, args } => {
            let args: Vec<Type> = args.iter().map(|a| rel_ty(cx, a, owner_mod)).collect();
            if path.len() == 1 && is_builtin_ty_name(&path[0]) {
                return Type::Path {
                    path: path.clone(),
                    args,
                };
            }
            if let Some(key) = resolve_type_key(cx.syms, owner_mod, path, 0) {
                return Type::Path {
                    path: rel_path(cx.cur_mod, &key),
                    args,
                };
            }
            Type::Path {
                path: path.clone(),
                args,
            }
        }
        Type::Ref { mutable, inner } => Type::Ref {
            mutable: *mutable,
            inner: Box::new(rel_ty(cx, inner, owner_mod)),
        },
        Type::Array { elem, len } => Type::Array {
            elem: Box::new(rel_ty(cx, elem, owner_mod)),
            len: len.clone(),
        },
        Type::Slice(t) => Type::Slice(Box::new(rel_ty(cx, t, owner_mod))),
        Type::Tuple(ts) => Type::Tuple(ts.iter().map(|t| rel_ty(cx, t, owner_mod)).collect()),
        Type::Fn {
            is_mut,
            params,
            ret,
        } => Type::Fn {
            is_mut: *is_mut,
            params: params.iter().map(|t| rel_ty(cx, t, owner_mod)).collect(),
            ret: ret.as_ref().map(|r| Box::new(rel_ty(cx, r, owner_mod))),
        },
        other => other.clone(),
    }
}

fn is_str_ty(t: &Type) -> bool {
    matches!(t, Type::Path { path, args } if args.is_empty() && path.len() == 1 && path[0] == "str")
}

fn option_inner(t: &Type) -> Option<&Type> {
    if let Type::Path { path, args } = t {
        if args.len() == 1 && path.last().map(|s| s.as_str()) == Some("Option") {
            return Some(&args[0]);
        }
    }
    None
}

/// struct 字段缺省时按声明顺序补的常量（P14=B 未落地前的临时兜底）。
fn const_for_ty(cx: &mut UiCtx, ty: &Type, owner_mod: &[String], span: Span) -> Option<Expr> {
    match ty {
        Type::Path { path, args } => {
            let name = path.last().map(|s| s.as_str()).unwrap_or("");
            if path.len() == 1 && is_int_ty_name(name) {
                return Some(Expr::new(
                    ExprKind::Int {
                        raw: "0".to_string(),
                        suffix: None,
                    },
                    span,
                ));
            }
            if path.len() == 1 && matches!(name, "f32" | "f64") {
                return Some(Expr::new(
                    ExprKind::Float {
                        raw: "0.0".to_string(),
                        suffix: None,
                    },
                    span,
                ));
            }
            if path.len() == 1 && name == "bool" {
                return Some(Expr::new(ExprKind::Bool(false), span));
            }
            if path.len() == 1 && name == "str" {
                return Some(str_expr("", span));
            }
            if path.len() == 1 && name == "char" {
                return Some(Expr::new(ExprKind::Char('\0'), span));
            }
            if name == "Option"
                && args.len() == 1
                && path.last().map(|s| s.as_str()) == Some("Option")
            {
                return Some(path_expr(&["Option", "None"], span));
            }
            if path.len() == 1 && name == "Vec" && args.len() == 1 {
                let t = rel_ty(cx, ty, owner_mod);
                let tmp = cx.next_temp("d");
                return Some(vec_block(t, Vec::new(), &tmp, span));
            }
            let _ = path;
            None
        }
        Type::Ref {
            mutable: false,
            inner,
        } if is_str_ty(inner) => Some(Expr::new(
            ExprKind::Unary {
                op: UnOp::Ref,
                expr: Box::new(str_expr("", span)),
            },
            span,
        )),
        _ => None,
    }
}

fn is_bool_ty(t: &Type) -> bool {
    matches!(t, Type::Path { path, args } if args.is_empty() && path.len() == 1 && path[0] == "bool")
}

/// `&mut str` 属性的纯文本绑定目标：`value="self.name"` → `&mut self.name`。
fn binding_place_expr(segs: &[Seg], span: Span) -> Option<Expr> {
    if segs.len() != 1 {
        return None;
    }
    let Seg::Text(t) = &segs[0] else {
        return None;
    };
    let t = t.trim();
    if t.is_empty() {
        return None;
    }
    let valid_ident = |s: &str| {
        let mut chars = s.chars();
        matches!(chars.next(), Some(c) if c.is_alphabetic() || c == '_')
            && s.chars().all(|c| c.is_alphanumeric() || c == '_')
    };
    let mut parts = t.split('.');
    let first = parts.next()?;
    if !valid_ident(first) {
        return None;
    }
    let mut e = path_expr(&[first], span);
    for seg in parts {
        if !valid_ident(seg) {
            return None;
        }
        e = Expr::new(
            ExprKind::Field {
                base: Box::new(e),
                name: seg.to_string(),
            },
            span,
        );
    }
    Some(e)
}

/// 无值属性（`<toggle disabled/>`）按形参/字段类型绑定成 `true`（`Option<bool>` 包 `Some`）。
fn convert_bare_bool(cx: &mut UiCtx, ty: &Option<Type>, attr: &str, span: Span) -> Expr {
    let Some(ty) = ty else {
        cx.err_at(
            "LX0351",
            span,
            format!("无值属性 `{attr}` 需要 `bool` 声明类型，但目标形参/字段缺少类型标注"),
        );
        return unit_expr(span);
    };
    let inner = option_inner(ty).unwrap_or(ty);
    if is_bool_ty(inner) {
        // 可选 `Option<bool>` 只生成 `true`，由 sema 提升成 `Some(true)`。
        Expr::new(ExprKind::Bool(true), span)
    } else {
        cx.err_at(
            "LX0351",
            span,
            format!(
                "无值属性 `{attr}` 只能用于 `bool`（或 `Option<bool>`）类型的形参/字段，实际是 `{}`",
                ty.render()
            ),
        );
        unit_expr(span)
    }
}

/// 属性值 / 文本子节点按声明类型生成表达式（§5.4 第二步）。
fn convert_value(
    cx: &mut UiCtx,
    segs: &[Seg],
    ty: &Option<Type>,
    owner_mod: &[String],
    span: Span,
    attr: &str,
) -> Expr {
    let Some(ty) = ty else {
        return segs_str_expr(segs, span);
    };
    if let Some(inner) = option_inner(ty) {
        // 可选类型不再由 DSL 自动包 `Some`：按内层类型转换值，交给 sema 在
        // 期望类型 `T?` 处做单层提升（值本身已是 `T?` 时原样透传）。
        return convert_value(cx, segs, &Some(inner.clone()), owner_mod, span, attr);
    }
    match ty {
        Type::Ref { mutable, inner } if is_str_ty(inner) => {
            let base = if *mutable {
                match binding_place_expr(segs, span).or_else(|| single_expr(segs)) {
                    Some(e) => e,
                    None => {
                        cx.err_at(
                            "LX0352",
                            span,
                            format!(
                                "属性 `{attr}` 绑定到 `&mut str`，值必须是变量或字段路径（写 `{attr}={{s}}` / `{attr}=\"s\"`），不能是字面量文本"
                            ),
                        );
                        return unit_expr(span);
                    }
                }
            } else {
                segs_str_expr(segs, span)
            };
            let op = if *mutable { UnOp::RefMut } else { UnOp::Ref };
            Expr::new(
                ExprKind::Unary {
                    op,
                    expr: Box::new(base),
                },
                span,
            )
        }
        Type::Fn { .. } => {
            if let Some(e) = single_expr(segs) {
                return e;
            }
            let mut text = String::new();
            for s in segs {
                if let Seg::Text(t) = s {
                    text.push_str(t);
                }
            }
            let t = text.trim();
            let valid = !t.is_empty()
                && t.chars()
                    .next()
                    .map(|c| c.is_alphabetic() || c == '_')
                    .unwrap_or(false)
                && t.chars().all(|c| c.is_alphanumeric() || c == '_');
            if valid {
                return path_expr(&[t], span);
            }
            cx.err_at(
                "LX0351",
                span,
                format!(
                    "属性 `{attr}` 的值 `{t}` 不是合法的回调函数名（请用 `${{expr}}` 写闭包/函数）"
                ),
            );
            unit_expr(span)
        }
        Type::Path { path, args } => {
            let name = path.last().cloned().unwrap_or_default();
            if path.len() == 1 && is_int_ty_name(&name) {
                if let Some(e) = single_expr(segs) {
                    return e;
                }
                let mut text = String::new();
                for s in segs {
                    match s {
                        Seg::Text(t) => text.push_str(t),
                        Seg::Expr(_) => {
                            cx.err_at(
                                "LX0351",
                                span,
                                format!("属性 `{attr}` 期望整数（`{name}`），不能和文本拼接；请只写整数或 `${{expr}}`"),
                            );
                            return unit_expr(span);
                        }
                    }
                }
                let t = text.trim();
                if let Ok(v) = t.parse::<i64>() {
                    return Expr::new(
                        ExprKind::Int {
                            raw: v.to_string(),
                            suffix: None,
                        },
                        span,
                    );
                }
                cx.err_at(
                    "LX0351",
                    span,
                    format!("属性 `{attr}` 的值 `{t}` 不是整数（期望 `{name}`）"),
                );
                return unit_expr(span);
            }
            if path.len() == 1 && matches!(name.as_str(), "f32" | "f64") {
                if let Some(e) = single_expr(segs) {
                    return e;
                }
                let mut text = String::new();
                for s in segs {
                    match s {
                        Seg::Text(t) => text.push_str(t),
                        Seg::Expr(_) => {
                            cx.err_at(
                                "LX0351",
                                span,
                                format!("属性 `{attr}` 期望浮点（`{name}`），不能和文本拼接"),
                            );
                            return unit_expr(span);
                        }
                    }
                }
                let t = text.trim();
                if t.parse::<f64>().is_ok() {
                    let raw = if t.contains('.') || t.contains('e') || t.contains('E') {
                        t.to_string()
                    } else {
                        format!("{t}.0")
                    };
                    return Expr::new(ExprKind::Float { raw, suffix: None }, span);
                }
                cx.err_at(
                    "LX0351",
                    span,
                    format!("属性 `{attr}` 的值 `{t}` 不是浮点数（期望 `{name}`）"),
                );
                return unit_expr(span);
            }
            if path.len() == 1 && name == "bool" {
                if let Some(e) = single_expr(segs) {
                    return e;
                }
                let mut text = String::new();
                for s in segs {
                    if let Seg::Text(t) = s {
                        text.push_str(t);
                    }
                }
                let t = text.trim();
                let b = match t {
                    "true" => true,
                    "false" => false,
                    _ => {
                        cx.err_at(
                            "LX0351",
                            span,
                            format!("属性 `{attr}` 的值 `{t}` 不是 `true`/`false`（期望 `bool`）"),
                        );
                        return unit_expr(span);
                    }
                };
                return Expr::new(ExprKind::Bool(b), span);
            }
            if path.len() == 1 && name == "str" {
                return segs_str_expr(segs, span);
            }
            if path.len() == 1 && matches!(name.as_str(), "Vec" | "Iter" | "Map" | "Set") {
                if let Some(e) = single_expr(segs) {
                    return e;
                }
                cx.err_at(
                    "LX0351",
                    span,
                    format!("属性 `{attr}` 的类型 `{name}` 只能用 `${{expr}}` 传值"),
                );
                return unit_expr(span);
            }
            // 用户 enum：文本按变体名大小写不敏感匹配（`center` / `center-focus`）
            if let Some((ekey, TypeHit::Enum(emeta))) = resolve_type(cx.syms, owner_mod, path) {
                if let Some(e) = single_expr(segs) {
                    return e;
                }
                let mut text = String::new();
                for s in segs {
                    if let Seg::Text(t) = s {
                        text.push_str(t);
                    }
                }
                let norm: String = to_snake(text.trim())
                    .chars()
                    .filter(|c| *c != '_' && *c != '-')
                    .map(|c| c.to_ascii_lowercase())
                    .collect();
                for (vname, is_unit) in &emeta.variants {
                    let vn: String = vname
                        .chars()
                        .filter(|c| *c != '_' && *c != '-')
                        .map(|c| c.to_ascii_lowercase())
                        .collect();
                    if vn == norm {
                        if !*is_unit {
                            cx.err_at(
                                "LX0347",
                                span,
                                format!(
                                    "枚举 `{}` 的变体 `{vname}` 带载荷，属性 `{attr}` 请用 `${{expr}}` 构造",
                                    ekey
                                ),
                            );
                            return unit_expr(span);
                        }
                        let mut epath = rel_path(cx.cur_mod, &ekey);
                        epath.push(vname.clone());
                        return Expr::new(ExprKind::Path(epath), span);
                    }
                }
                cx.err_at(
                    "LX0347",
                    span,
                    format!(
                        "属性 `{attr}` 的值 `{}` 不是枚举 `{}` 的变体",
                        text.trim(),
                        ty.render()
                    ),
                );
                return unit_expr(span);
            }
            let _ = args;
            if let Some(e) = single_expr(segs) {
                return e;
            }
            cx.err_at(
                "LX0351",
                span,
                format!(
                    "属性 `{attr}` 的类型 `{}` 无法从字面量映射（请用 `${{expr}}`）",
                    ty.render()
                ),
            );
            unit_expr(span)
        }
        _ => {
            if let Some(e) = single_expr(segs) {
                return e;
            }
            cx.err_at(
                "LX0351",
                span,
                format!(
                    "属性 `{attr}` 的类型 `{}` 无法从字面量映射（请用 `${{expr}}`）",
                    ty.render()
                ),
            );
            unit_expr(span)
        }
    }
}

enum UiTarget {
    /// 小写标签映射到的自由函数
    Fn { path: Vec<String>, meta: FnMeta },
    /// 大写标签映射到的类型关联函数 `Type::new`
    Ctor { ty_key: String, meta: FnMeta },
    /// 大写标签在类型没有 `new` 时退化成结构体字面量
    StructLit { ty_key: String, meta: StructMeta },
    /// 用于报错的占位（诊断已由调用方给出）
    Error,
}

/// 标签名 → 路径段（`@ui_kit::row` → `["@", "ui_kit", "row"]`，与 lx 路径口径一致）。
fn tag_segments(tag: &str) -> Vec<String> {
    let mut out = Vec::new();
    for (i, part) in tag.split("::").enumerate() {
        if i == 0 {
            if let Some(rest) = part.strip_prefix('@') {
                out.push("@".to_string());
                if !rest.is_empty() {
                    out.push(rest.to_string());
                }
            } else {
                out.push(part.to_string());
            }
        } else {
            out.push(part.to_string());
        }
    }
    out
}

impl UiCtx<'_> {
    fn resolve_tag(&mut self, tag: &str, span: Span) -> UiTarget {
        let segs = tag_segments(tag);
        let last = segs.last().cloned().unwrap_or_default();
        if last
            .chars()
            .next()
            .map(|c| c.is_uppercase())
            .unwrap_or(false)
        {
            let Some(key) = resolve_type_key(self.syms, self.cur_mod, &segs, 0) else {
                self.err(
                    span,
                    format!("找不到类型 `{tag}`（`ui` 标签首字母大写时映射到同名类型的构造）"),
                );
                return UiTarget::Error;
            };
            if let Some(m) = self.syms.methods.get(&(key.clone(), "new".to_string())) {
                return UiTarget::Ctor {
                    ty_key: key,
                    meta: m.clone(),
                };
            }
            if let Some(s) = self.syms.structs.get(&key) {
                return UiTarget::StructLit {
                    ty_key: key,
                    meta: s.clone(),
                };
            }
            self.err(
                span,
                format!("类型 `{tag}` 没有关联函数 `new`，也不是 struct（无法按 `ui` 标签构造）"),
            );
            UiTarget::Error
        } else {
            let mut fn_segs = segs;
            if let Some(last) = fn_segs.last_mut() {
                *last = to_snake(&last.replace('-', "_"));
            }
            if let Some((key, meta)) = resolve_fn_path(self.syms, self.cur_mod, &fn_segs) {
                UiTarget::Fn {
                    path: rel_path(self.cur_mod, &key),
                    meta,
                }
            } else {
                let name = fn_segs.join("::");
                self.err(
                    span,
                    format!("找不到函数 `{name}`（`ui` 标签 `{tag}` 映射到自由函数）"),
                );
                UiTarget::Error
            }
        }
    }
}

/// 渲染目标产出的类型（返回类型 / 构造出来的类型），按当前模块视角。
fn target_ret_ty(cx: &UiCtx, target: &UiTarget) -> Option<Type> {
    match target {
        UiTarget::Fn { meta, .. } => meta.ret.clone().map(|t| rel_ty(cx, &t, &meta.owner_mod)),
        UiTarget::Ctor { ty_key, .. } | UiTarget::StructLit { ty_key, .. } => Some(Type::Path {
            path: rel_path(cx.cur_mod, ty_key),
            args: Vec::new(),
        }),
        UiTarget::Error => None,
    }
}

/// 配置里 `render` / `text_render` 的取值解析：`fn`、`mod::fn`、`Type::new`。
fn resolve_render(cx: &mut UiCtx, spec: &str, span: Span) -> UiTarget {
    let segs: Vec<String> = spec.split("::").map(|s| s.to_string()).collect();
    if segs.len() >= 2 && segs.last().map(|s| s.as_str()) == Some("new") {
        let ty_path = &segs[..segs.len() - 1];
        if let Some(key) = resolve_type_key(cx.syms, cx.cur_mod, ty_path, 0) {
            if let Some(m) = cx.syms.methods.get(&(key.clone(), "new".to_string())) {
                return UiTarget::Ctor {
                    ty_key: key,
                    meta: m.clone(),
                };
            }
        }
        cx.err(
            span,
            format!(
                "找不到关联函数 `{spec}`（配置的 `render` 可以写 `fn`、`mod::fn` 或 `Type::new`）"
            ),
        );
        return UiTarget::Error;
    }
    if let Some((key, meta)) = resolve_fn_path(cx.syms, cx.cur_mod, &segs) {
        return UiTarget::Fn {
            path: rel_path(cx.cur_mod, &key),
            meta,
        };
    }
    cx.err(
        span,
        format!("找不到函数 `{spec}`（配置的 `render`/`text_render` 必须指向当前可见的函数或 `Type::new`）"),
    );
    UiTarget::Error
}

/// 渲染目标解析：`ui` 走自动映射（标签名 → 函数/类型），配置 XML 走节点表白名单。
fn resolve_element_target(cx: &mut UiCtx, tag: &str, span: Span) -> UiTarget {
    if let Some(nodes) = cx.cfg_nodes {
        let prefix = cx.prefix;
        let Some(node) = nodes.iter().find(|n| n.tag == tag) else {
            cx.err(
                span,
                format!(
                    "标签 `<{tag}>` 不在 DSL `{prefix}` 的允许节点表中（请在 `lx.dsl.toml` 的 `[[dsl.node]]` 里登记 `tag` 与 `render`）"
                ),
            );
            return UiTarget::Error;
        };
        let spec = node.render.clone();
        return resolve_render(cx, &spec, span);
    }
    cx.resolve_tag(tag, span)
}

fn looks_like_type(cx: &UiCtx, t: &Type) -> bool {
    match t {
        Type::Path { path, args } => {
            let base_ok = if path.len() == 1 && is_builtin_ty_name(&path[0]) {
                true
            } else {
                let cands = path_candidates(cx.syms, cx.cur_mod, path, 0);
                if cands.iter().any(|k| cx.syms.aliases.contains(k)) {
                    return false;
                }
                resolve_type_key(cx.syms, cx.cur_mod, path, 0).is_some()
            };
            base_ok && args.iter().all(|a| looks_like_type(cx, a))
        }
        Type::Ref { inner, .. } | Type::Slice(inner) => looks_like_type(cx, inner),
        Type::Tuple(ts) => ts.iter().all(|t| looks_like_type(cx, t)),
        Type::Fn { params, ret, .. } => {
            params.iter().all(|t| looks_like_type(cx, t))
                && ret.as_ref().map_or(true, |r| looks_like_type(cx, r))
        }
        _ => false,
    }
}

fn ty_eq(a: &Type, b: &Type) -> bool {
    match (a, b) {
        (Type::Path { path: pa, args: aa }, Type::Path { path: pb, args: ab }) => {
            pa == pb && aa.len() == ab.len() && aa.iter().zip(ab).all(|(x, y)| ty_eq(x, y))
        }
        (
            Type::Ref {
                mutable: m1,
                inner: i1,
            },
            Type::Ref {
                mutable: m2,
                inner: i2,
            },
        ) => m1 == m2 && ty_eq(i1, i2),
        (Type::Slice(a), Type::Slice(b)) => ty_eq(a, b),
        (Type::Tuple(a), Type::Tuple(b)) => {
            a.len() == b.len() && a.iter().zip(b).all(|(x, y)| ty_eq(x, y))
        }
        (Type::Never, Type::Never) => true,
        _ => false,
    }
}

/// 比较子标签返回类型与父 `children: Vec<T>` 的元素类型；类型别名/泛型等判不了时跳过。
fn check_child_ret(cx: &mut UiCtx, span: Span, child_tag: &str, ret: &Type, exp: &ChildExpect) {
    if !looks_like_type(cx, ret) || !looks_like_type(cx, &exp.ty) {
        return;
    }
    if !ty_eq(ret, &exp.ty) {
        cx.err_at(
            "LX0349",
            span,
            format!(
                "`<{child_tag}>` 返回 `{}`，不能放进 `<{}>` 的 `children: Vec<{}>`",
                ret.render(),
                exp.parent,
                exp.ty.render()
            ),
        );
    }
}

fn build_call(
    cx: &mut UiCtx,
    callee: Vec<String>,
    args: Vec<(Option<String>, Expr)>,
    span: Span,
) -> Expr {
    let mut exprs = Vec::with_capacity(args.len());
    let mut labels = Vec::with_capacity(args.len());
    for (l, e) in args {
        labels.push(l);
        exprs.push(e);
    }
    // 合成调用点的占位 span：必须与源码 span 以及其它合成调用互不相同，
    // 否则 sema 按 `span.start` 索引的命名实参归一表/缓存会互相覆盖（lower 错套实参）。
    // 不能依赖全程序展开顺序的全局计数器：同一模板在不同入口（先生成哪些模块）
    // 展开时计数不同，前端缓存的 lowered 表会把别处调用的提升错套过来。
    // 以源码偏移为基、同偏移调用序号为低位，得到跨入口稳定的唯一 span。
    // 有 SourceMap 时用「文件路径 + 文件内偏移」做稳定键：不能用全局 span.start，
    // 那会随文件表顺序/前面文件长度变化；而合成 span 不在任何源文件区间内，
    // fcache 只能原样存其数值（path 为空），跨入口复用缓存时旧数值会套到别的调用上。
    let src_key = match cx.map {
        Some(sm) => {
            let (path, local) = sm.cache_span(span);
            if path.is_empty() {
                span.start
            } else {
                let mut h: u64 = 0xcbf2_9ce4_8422_2325;
                for &b in path
                    .as_bytes()
                    .iter()
                    .chain(local.start.to_le_bytes().iter())
                {
                    h ^= b as u64;
                    h = h.wrapping_mul(0x0100_0000_01b3);
                }
                h as usize
            }
        }
        None => span.start,
    };
    let n = {
        let e = cx.synth_seq.entry(src_key).or_insert(0);
        let n = *e;
        *e += 1;
        n
    };
    let base = (src_key % ((usize::MAX / 4) / 4096)).saturating_mul(4096);
    let p = usize::MAX / 2 + base + (n % 4096);
    let call_span = Span::new(p, p);
    Expr::new(
        ExprKind::Call {
            callee: Box::new(path_expr_vec(callee, call_span)),
            args: exprs,
            labels,
        },
        call_span,
    )
}

/// 生成 `text(content = …)`（文本节点在无 `content` 形参的标签里作子元素）
fn expand_ui_text(cx: &mut UiCtx, segs: Vec<Seg>, span: Span) -> Expr {
    let text_fn = cx.text_fn.to_string();
    let prefix = cx.prefix.to_string();
    let resolved = resolve_render(cx, &text_fn, span);
    let (key, meta) = match resolved {
        UiTarget::Fn { path, meta } => (path.join("::"), meta),
        UiTarget::Ctor { .. } => {
            cx.err(
                span,
                format!("文本渲染 `{text_fn}` 必须是普通函数，不能是 `Type::new`"),
            );
            return unit_expr(span);
        }
        _ => return unit_expr(span),
    };
    let _ = &prefix;
    let _ = &text_fn;
    let callee = rel_path(cx.cur_mod, &key);
    let labelled = meta.params.iter().any(|p| p.label);
    let mut slot = meta.params.iter().position(|p| p.name == "content");
    if slot.is_none() && meta.params.len() == 1 {
        slot = Some(0);
    }
    let Some(slot) = slot else {
        cx.err(
            span,
            format!("函数 `{text_fn}` 没有 `content` 形参，无法接收文本子节点"),
        );
        return build_call(cx, callee, Vec::new(), span);
    };
    if labelled {
        let p = &meta.params[slot];
        let v = convert_value(cx, &segs, &p.ty, &meta.owner_mod, span, &p.name);
        return build_call(cx, callee, vec![(Some(p.name.clone()), v)], span);
    }
    // 位置形状：必须给全所有形参
    let mut args = Vec::with_capacity(meta.params.len());
    for (i, p) in meta.params.iter().enumerate() {
        let ty = p.ty.clone().map(|t| rel_ty(cx, &t, &meta.owner_mod));
        if i == slot {
            let v = convert_value(cx, &segs, &ty, &meta.owner_mod, span, &p.name);
            args.push((None, v));
        } else if let Some(inner) = ty.as_ref().and_then(option_inner) {
            let _ = inner;
            args.push((None, path_expr(&["Option", "None"], span)));
        } else {
            cx.err(
                span,
                format!("函数 `{text_fn}` 的位置形参 `{}` 没有属性可绑定（请给 `{text_fn}` 的形参加 `~` 并使用默认值）", p.name),
            );
            args.push((None, unit_expr(span)));
        }
    }
    build_call(cx, callee, args, span)
}

/// 把属性名匹配到形参/字段下标（先精确，再把 `-` 归一成 `_`）
fn match_param_idx(params: &[ParamInfo], attr_name: &str) -> Option<usize> {
    if let Some(i) = params.iter().position(|p| p.name == attr_name) {
        return Some(i);
    }
    let norm = attr_name.replace('-', "_");
    params.iter().position(|p| p.name == norm)
}

/// 展开元素并返回（表达式, 渲染返回类型, 标签名, 标签 span）。
fn expand_ui_element_full(
    cx: &mut UiCtx,
    el: Element,
    span: Span,
) -> (Expr, Option<Type>, String, Span) {
    let name = el.name.clone();
    let tag_span = el.span;
    let attr_whitelist = cx
        .cfg_nodes
        .and_then(|nodes| nodes.iter().find(|n| n.tag == name))
        .and_then(|n| n.attrs.clone());
    let target = resolve_element_target(cx, &name, tag_span);
    let ty = target_ret_ty(cx, &target);
    let expr = expand_ui_target(cx, target, el, span, attr_whitelist.as_deref());
    (expr, ty, name, tag_span)
}

/// 配置节点 `attrs` 白名单校验；未配置白名单（`None`）时全部放行。
fn check_attr_whitelist(
    cx: &mut UiCtx,
    attr_whitelist: Option<&[String]>,
    tag: &str,
    attr_name: &str,
    span: Span,
) -> bool {
    let Some(allowed) = attr_whitelist else {
        return true;
    };
    let key = crate::dslcfg::attr_name_key(attr_name);
    if allowed
        .iter()
        .any(|a| crate::dslcfg::attr_name_key(a) == key)
    {
        return true;
    }
    let listed = if allowed.is_empty() {
        "该标签不允许任何属性".to_string()
    } else {
        format!("允许：{}", allowed.join("、"))
    };
    cx.err(
        span,
        format!("属性 `{attr_name}` 不在标签 `<{tag}>` 的属性白名单里（{listed}）"),
    );
    false
}

fn expand_ui_target(
    cx: &mut UiCtx,
    target: UiTarget,
    el: Element,
    span: Span,
    attr_whitelist: Option<&[String]>,
) -> Expr {
    let Element {
        name: tag_name,
        span: tag_span,
        attrs,
        children,
    } = el;

    match target {
        UiTarget::Error => {
            // 目标已报错；仍尽量检查子节点里的嵌套标签，避免只报第一处
            for c in children {
                if let Child::Element(ch) = c {
                    let _ = expand_ui_element_full(cx, ch, span);
                }
            }
            unit_expr(tag_span)
        }
        UiTarget::StructLit { ty_key, meta } => {
            let fields: Vec<ParamInfo> = meta
                .fields
                .iter()
                .map(|(n, t, _)| ParamInfo {
                    name: n.clone(),
                    label: false,
                    has_default: false,
                    ty: Some(t.clone()),
                })
                .collect();
            let mut used = vec![false; fields.len()];
            let mut values: Vec<Option<Expr>> = vec![None; fields.len()];
            let mut spread: Option<(Expr, Span)> = None;
            for a in attrs {
                if let Some(expr) = a.spread {
                    if spread.is_some() {
                        cx.err(a.span, "属性 spread（`...`）只能出现一次");
                    } else {
                        spread = Some((expr, a.span));
                    }
                    continue;
                }
                if !check_attr_whitelist(cx, attr_whitelist, &tag_name, &a.name, a.span) {
                    continue;
                }
                let Some(idx) = match_param_idx(&fields, &a.name) else {
                    if a.name.starts_with("on_") {
                        cx.err_at(
                            "LX0348",
                            a.span,
                            format!(
                                "类型 `{}` 没有事件字段 `{}`（未知的 `on_*` 事件属性）",
                                ty_key, a.name
                            ),
                        );
                    } else {
                        cx.err_at(
                            "LX0346",
                            a.span,
                            format!("类型 `{}` 没有字段 `{}`（未知属性）", ty_key, a.name),
                        );
                    }
                    continue;
                };
                if used[idx] {
                    cx.err(a.span, format!("字段 `{}` 被重复提供", fields[idx].name));
                    continue;
                }
                used[idx] = true;
                let fty = fields[idx]
                    .ty
                    .clone()
                    .map(|t| rel_ty(cx, &t, &meta.owner_mod));
                if a.bare {
                    values[idx] = Some(convert_bare_bool(cx, &fty, &a.name, a.span));
                    continue;
                }
                values[idx] = Some(convert_value(
                    cx,
                    &a.value,
                    &fty,
                    &meta.owner_mod,
                    a.span,
                    &a.name,
                ));
            }
            let has_rest = spread.is_some();
            let mut inits: Vec<FieldInit> = Vec::with_capacity(fields.len());
            for (i, p) in fields.iter().enumerate() {
                let fty = p.ty.clone().map(|t| rel_ty(cx, &t, &meta.owner_mod));
                let v = match values[i].take() {
                    Some(v) => v,
                    None if has_rest => continue,
                    None => {
                        // P14=B：优先用字段声明的默认值；无默认值时回退常量兜底（P14=C）。
                        let default_expr = meta.fields[i].2.clone();
                        match default_expr {
                            Some(d) => *d,
                            None => match fty
                                .as_ref()
                                .and_then(|t| const_for_ty(cx, t, &meta.owner_mod, tag_span))
                            {
                                Some(v) => v,
                                None => {
                                    cx.err(
                                        tag_span,
                                        format!(
                                            "类型 `{}` 的字段 `{}` 缺少属性，且该字段类型无法按声明补常量（P14=B 字段默认值未落地）",
                                            ty_key, p.name
                                        ),
                                    );
                                    unit_expr(tag_span)
                                }
                            },
                        }
                    }
                };
                inits.push(FieldInit {
                    name: p.name.clone(),
                    value: Some(v),
                });
            }
            // 子节点不能传给 struct 字面量；只检查子节点是否可展开
            if !children.is_empty() {
                cx.err(
                    tag_span,
                    format!("类型 `{}` 是 struct 字面量目标，不接受子节点", ty_key),
                );
            }
            Expr::new(
                ExprKind::StructLit {
                    path: rel_path(cx.cur_mod, &ty_key),
                    fields: inits,
                    rest: spread.map(|(e, _)| Box::new(e)),
                },
                tag_span,
            )
        }
        UiTarget::Fn { path, meta } => expand_ui_call(
            cx,
            &path,
            &meta,
            attrs,
            children,
            tag_span,
            &tag_name,
            attr_whitelist,
        ),
        UiTarget::Ctor { ty_key, meta } => {
            let mut path = rel_path(cx.cur_mod, &ty_key);
            path.push("new".to_string());
            expand_ui_call(
                cx,
                &path,
                &meta,
                attrs,
                children,
                tag_span,
                &tag_name,
                attr_whitelist,
            )
        }
    }
}

fn expand_ui_call(
    cx: &mut UiCtx,
    path: &[String],
    meta: &FnMeta,
    attrs: Vec<ParsedAttr>,
    children: Vec<Child>,
    tag_span: Span,
    parent_tag: &str,
    attr_whitelist: Option<&[String]>,
) -> Expr {
    let path = path.to_vec();
    {
        {
            let params = &meta.params;
            let labelled = params.iter().any(|p| p.label);
            let mut values: Vec<Option<Expr>> = vec![None; params.len()];
            let mut attr_present: Vec<bool> = vec![false; params.len()];
            let mut children_param: Option<usize> =
                params.iter().position(|p| p.name == "children");
            let content_param: Option<usize> = params.iter().position(|p| p.name == "content");
            let mut content_expr: Option<Expr> = None;
            let mut spread: Option<(Expr, Span)> = None;

            for a in attrs {
                if let Some(expr) = a.spread {
                    if spread.is_some() {
                        cx.err(a.span, "属性 spread（`...`）只能出现一次");
                    } else {
                        spread = Some((expr, a.span));
                    }
                    continue;
                }
                if !check_attr_whitelist(cx, attr_whitelist, parent_tag, &a.name, a.span) {
                    continue;
                }
                let Some(idx) = match_param_idx(params, &a.name) else {
                    if a.name.starts_with("on_") {
                        cx.err_at(
                            "LX0348",
                            a.span,
                            format!(
                                "目标 `{}` 没有名为 `{}` 的事件形参（未知的 `on_*` 事件属性）",
                                path_simple(&path),
                                a.name
                            ),
                        );
                    } else {
                        cx.err_at(
                            "LX0346",
                            a.span,
                            format!(
                                "目标 `{}` 没有名为 `{}` 的形参（未知属性）",
                                path_simple(&path),
                                a.name
                            ),
                        );
                    }
                    continue;
                };
                if attr_present[idx] {
                    cx.err(
                        a.span,
                        format!("形参 `{}` 被重复提供（属性重复）", params[idx].name),
                    );
                    continue;
                }
                attr_present[idx] = true;
                if Some(idx) == children_param {
                    // `<x children="${vec}">` 直接绑定
                    children_param = Some(idx);
                }
                let pty = params[idx]
                    .ty
                    .clone()
                    .map(|t| rel_ty(cx, &t, &meta.owner_mod));
                if a.bare {
                    let v = convert_bare_bool(cx, &pty, &a.name, a.span);
                    if Some(idx) == content_param {
                        content_expr = Some(v);
                    } else {
                        values[idx] = Some(v);
                    }
                    continue;
                }
                let v = if Some(idx) == content_param {
                    None
                } else {
                    Some(convert_value(
                        cx,
                        &a.value,
                        &pty,
                        &meta.owner_mod,
                        a.span,
                        &a.name,
                    ))
                };
                if Some(idx) == content_param {
                    // 属性形式的 content 作为文本内容，与文本子节点合并
                    let segs = a.value.clone();
                    content_expr = Some(labelled_or_pos_value(
                        cx,
                        &segs,
                        &pty,
                        &meta.owner_mod,
                        a.span,
                        &a.name,
                    ));
                } else {
                    values[idx] = v;
                }
            }
            if let Some((_, sp)) = spread {
                cx.err(
                    sp,
                    format!(
                        "目标 `{}` 不支持属性 spread（只有 struct 字面量目标支持 `...${{base}}`）",
                        path_simple(&path)
                    ),
                );
            }

            // 子节点期望类型：`children: Vec<T>` 的元素类型 `T`
            let child_expect: Option<ChildExpect> = children_param.and_then(|cidx| {
                let pty = params[cidx]
                    .ty
                    .clone()
                    .map(|t| rel_ty(cx, &t, &meta.owner_mod))?;
                match pty {
                    Type::Path { ref path, ref args }
                        if path.last().map(|s| s.as_str()) == Some("Vec") && args.len() == 1 =>
                    {
                        Some(ChildExpect {
                            ty: args[0].clone(),
                            parent: parent_tag.to_string(),
                        })
                    }
                    _ => None,
                }
            });

            // 子节点处理
            let mut child_items: Vec<VecItem> = Vec::new();
            let mut text_segs: Vec<Vec<Seg>> = Vec::new();
            let mut had_elem_child = false;
            for c in children {
                match c {
                    Child::Element(ch) => {
                        had_elem_child = true;
                        let (expr, cty, cname, cspan) = expand_ui_element_full(cx, ch, tag_span);
                        if let (Some(exp), Some(rt)) = (&child_expect, &cty) {
                            check_child_ret(cx, cspan, &cname, rt, exp);
                        }
                        child_items.push(VecItem::Value(expr));
                    }
                    Child::Spread(e) => {
                        had_elem_child = true;
                        let var = cx.next_temp("i");
                        child_items.push(VecItem::Spread { expr: e, var });
                    }
                    Child::Text(segs) => {
                        if content_param.is_some() {
                            text_segs.push(segs);
                        } else {
                            // 文本子节点作为 `text(...)` 子元素，保持顺序
                            let txt_span = tag_span;
                            let text_fn = cx.text_fn.to_string();
                            let prefix = cx.prefix.to_string();
                            let cfg_nodes = cx.cfg_nodes;
                            let mut tcx = UiCtx {
                                syms: cx.syms,
                                cur_mod: cx.cur_mod,
                                diags: cx.diags,
                                next: cx.next,
                                text_fn: &text_fn,
                                prefix: &prefix,
                                cfg_nodes,
                                synth_seq: &mut cx.synth_seq,
                                map: cx.map,
                            };
                            let resolved = resolve_render(&mut tcx, &text_fn, txt_span);
                            let tty = target_ret_ty(&tcx, &resolved);
                            // 没有 `content` 形参的父元素：文本子节点按 `text_render` 展开成子元素，
                            // 放进 `children`；有 `content` 的父元素在下方合并进 content，不走这里。
                            let mut tcx = UiCtx {
                                syms: cx.syms,
                                cur_mod: cx.cur_mod,
                                diags: cx.diags,
                                next: cx.next,
                                text_fn: &text_fn,
                                prefix: &prefix,
                                cfg_nodes,
                                synth_seq: &mut cx.synth_seq,
                                map: cx.map,
                            };
                            let texpr = expand_ui_text(&mut tcx, segs, txt_span);
                            if let (Some(exp), Some(rt)) = (&child_expect, &tty) {
                                check_child_ret(&mut tcx, txt_span, &text_fn, &rt, exp);
                            }
                            child_items.push(VecItem::Value(texpr));
                        }
                    }
                }
            }
            if let Some(cidx) = content_param {
                if content_expr.is_none() && !text_segs.is_empty() {
                    let mut merged: Vec<Seg> = Vec::new();
                    for mut segs in text_segs {
                        merged.append(&mut segs);
                    }
                    let pty = params[cidx]
                        .ty
                        .clone()
                        .map(|t| rel_ty(cx, &t, &meta.owner_mod));
                    content_expr = Some(labelled_or_pos_value(
                        cx,
                        &merged,
                        &pty,
                        &meta.owner_mod,
                        tag_span,
                        "content",
                    ));
                } else if content_expr.is_some() && !text_segs.is_empty() {
                    cx.err(
                        tag_span,
                        format!(
                            "目标 `{}` 的 `content` 同时来自属性和文本子节点",
                            path_simple(&path)
                        ),
                    );
                }
                if let Some(v) = content_expr.take() {
                    if values[cidx].is_none() {
                        attr_present[cidx] = true;
                        values[cidx] = Some(v);
                    }
                }
            }

            if !child_items.is_empty() || had_elem_child {
                match children_param {
                    None => {
                        cx.err(
                            tag_span,
                            format!(
                                "目标 `{}` 没有 `children` 形参，不能接收元素子节点",
                                path_simple(&path)
                            ),
                        );
                    }
                    Some(cidx) => {
                        if values[cidx].is_none() && !attr_present[cidx] {
                            let pty = params[cidx]
                                .ty
                                .clone()
                                .map(|t| rel_ty(cx, &t, &meta.owner_mod));
                            let v = match pty {
                                Some(vec_ty) if matches!(&vec_ty, Type::Path { path, args } if path.last().map(|s| s.as_str()) == Some("Vec") && args.len() == 1) =>
                                {
                                    let tmp = cx.next_temp("c");
                                    vec_block_items(vec_ty, child_items, &tmp, tag_span)
                                }
                                Some(vec_ty) => {
                                    cx.err_at(
                                        "LX0349",
                                        tag_span,
                                        format!(
                                            "目标 `{}` 的 `children` 形参类型必须是 `Vec<T>`，实际是 `{}`",
                                            path_simple(&path),
                                            vec_ty.render()
                                        ),
                                    );
                                    vec_new(tag_span)
                                }
                                None => {
                                    cx.err_at(
                                        "LX0349",
                                        tag_span,
                                        format!(
                                            "目标 `{}` 的 `children` 形参缺少类型标注，无法构造 Vec",
                                            path_simple(&path)
                                        ),
                                    );
                                    vec_new(tag_span)
                                }
                            };
                            values[cidx] = Some(v);
                        }
                    }
                }
            }

            if labelled {
                let mut args: Vec<(Option<String>, Expr)> = Vec::new();
                for (i, p) in params.iter().enumerate() {
                    if let Some(v) = values[i].take() {
                        args.push((Some(p.name.clone()), v));
                    }
                    // 缺属性：不写实参，走形参默认值 / `T?` 的 None（P14=A）
                }
                build_call(cx, path, args, tag_span)
            } else {
                let mut args: Vec<(Option<String>, Expr)> = Vec::new();
                for (i, p) in params.iter().enumerate() {
                    if let Some(v) = values[i].take() {
                        args.push((None, v));
                        continue;
                    }
                    let pty = p.ty.clone().map(|t| rel_ty(cx, &t, &meta.owner_mod));
                    if pty.as_ref().and_then(option_inner).is_some() {
                        args.push((None, path_expr(&["Option", "None"], tag_span)));
                    } else {
                        cx.err(
                            tag_span,
                            format!(
                                "目标 `{}` 的形参 `{}` 没有 `~`（位置形状），缺属性无法走默认值；请给该形参加 `~` 并提供默认值，或补上对应属性",
                                path_simple(&path),
                                p.name
                            ),
                        );
                        args.push((None, unit_expr(tag_span)));
                    }
                }
                build_call(cx, path, args, tag_span)
            }
        }
    }
}

fn labelled_or_pos_value(
    cx: &mut UiCtx,
    segs: &[Seg],
    ty: &Option<Type>,
    owner_mod: &[String],
    span: Span,
    attr: &str,
) -> Expr {
    convert_value(cx, segs, ty, owner_mod, span, attr)
}

fn path_simple(path: &[String]) -> String {
    path.iter()
        .filter(|s| s.as_str() != "super")
        .cloned()
        .collect::<Vec<_>>()
        .join("::")
}

fn expand_ui(raw: &str, base: usize, span: Span, cx: &mut Ctx) -> Expr {
    let mut parser = XmlParser {
        raw,
        base,
        diags: cx.diags,
        i: 0,
        cx_next: &mut cx.next,
        prefix: "ui".to_string(),
        typed: true,
    };
    let roots = match parser.parse_ui_doc() {
        Ok(r) => r,
        Err(()) => return unit_expr(span),
    };
    if roots.is_empty() {
        // 空片段展开为无类型标注的 `Vec::new()`，元素类型交给 sema 从上下文推断
        // （`let xs: Vec<T> = ui``;`、函数实参、返回位置）；无上下文时由 sema 报错。
        return vec_new(Span::new(span.end, span.end));
    }
    let mut ucx = UiCtx {
        syms: cx.syms,
        cur_mod: &cx.mod_path,
        diags: cx.diags,
        next: &mut cx.next,
        text_fn: "text",
        prefix: "ui",
        cfg_nodes: None,
        synth_seq: &mut cx.synth_seq,
        map: cx.map,
    };
    let root_count = roots.len();
    if root_count == 1 {
        if let Child::Spread(e) = &roots[0] {
            return e.clone();
        }
    }
    let mut items: Vec<VecItem> = Vec::with_capacity(root_count);
    let mut elem_ty: Option<Type> = None;
    let elem_expect: Option<ChildExpect> = None;
    let mut had_non_spread = false;
    for root in roots {
        match root {
            Child::Element(el) => {
                had_non_spread = true;
                let (expr, ty, name, tag_span) = expand_ui_element_full(&mut ucx, el, span);
                if let (Some(exp), Some(rt)) = (&elem_expect, &ty) {
                    check_child_ret(&mut ucx, tag_span, &name, rt, exp);
                }
                if elem_ty.is_none() {
                    elem_ty = ty;
                }
                items.push(VecItem::Value(expr));
            }
            Child::Spread(e) => {
                let var = ucx.next_temp("i");
                items.push(VecItem::Spread { expr: e, var });
            }
            Child::Text(segs) => {
                had_non_spread = true;
                if elem_ty.is_none() {
                    if let Some((key, meta)) = resolve_fn_key(ucx.syms, ucx.cur_mod, "text") {
                        let _ = key;
                        elem_ty = meta.ret.clone().map(|r| rel_ty(&ucx, &r, &meta.owner_mod));
                    }
                }
                let expr = expand_ui_text(&mut ucx, segs, span);
                items.push(VecItem::Value(expr));
            }
        }
    }
    let Some(ty) = elem_ty else {
        if !had_non_spread && root_count > 1 {
            ucx.err(
                span,
                "`ui` 片段里有多个 spread 根节点时，至少还要有一个标签或文本根节点来确定 `Vec<T>` 的元素类型",
            );
        }
        return unit_expr(span);
    };
    let vec_ty = Type::Path {
        path: vec!["Vec".to_string()],
        args: vec![ty],
    };
    let tmp = ucx.next_temp("v");
    vec_block_items(vec_ty, items, &tmp, span)
}

// ---------------------------------------------------------------------------
// `lx.dsl.toml` 配置驱动的自定义 DSL
// ---------------------------------------------------------------------------

/// 把展开出的值包进 `render(spec)` 调用。
fn str_render_call(spec: &str, expr: Expr, span: Span) -> Expr {
    let callee: Vec<String> = spec.split("::").map(|s| s.to_string()).collect();
    Expr::new(
        ExprKind::Call {
            callee: Box::new(Expr::new(ExprKind::Path(callee), span)),
            args: vec![expr],
            labels: vec![None],
        },
        span,
    )
}

/// 按顶层分隔符 `sep` 切分 `roots = "fragment"` 的原文：跳过 `${...}` 内部与
/// 反斜杠转义（`\` + `sep` 表示字面量 `sep`），返回去掉首尾空白后的非空段区间。
fn split_str_fragments(raw: &str, sep: &str) -> Vec<(usize, usize)> {
    let mut out: Vec<(usize, usize)> = Vec::new();
    let bytes = raw.as_bytes();
    let push_seg = |out: &mut Vec<(usize, usize)>, a: usize, b: usize| {
        let seg = &raw[a..b];
        let trimmed = seg.trim();
        if !trimmed.is_empty() {
            let lead = seg.len() - seg.trim_start().len();
            out.push((a + lead, a + lead + trimmed.len()));
        }
    };
    let mut i = 0usize;
    let mut seg_start = 0usize;
    while i < raw.len() {
        if bytes[i] == b'\\' {
            if i + 1 < raw.len() {
                let next = raw[i + 1..].chars().next().unwrap();
                if matches!(next, '`' | '$' | '\\') {
                    i += 1 + next.len_utf8();
                    continue;
                }
                if raw[i + 1..].starts_with(sep) {
                    i += 1 + sep.len();
                    continue;
                }
                i += 1 + next.len_utf8();
                continue;
            }
            i += 1;
            continue;
        }
        if bytes[i] == b'$' && i + 1 < raw.len() && bytes[i + 1] == b'{' {
            if let Some(end) = template_expr_end(raw, i + 2) {
                i = end + 1;
                continue;
            }
            // 未闭合的插值：留给 template_parts 报 LX1009，这里不再按 `sep` 切分
            break;
        }
        if raw[i..].starts_with(sep) {
            push_seg(&mut out, seg_start, i);
            i += sep.len();
            seg_start = i;
            continue;
        }
        let (_, len) = raw[i..].chars().next().map(|c| (c, c.len_utf8())).unwrap();
        i += len;
    }
    push_seg(&mut out, seg_start, raw.len());
    out
}

/// `base = "str"`：字面量按普通模板语义拼成 `str`（不做内容校验），
/// 配置了 `render` 时把拼好的字符串交给该函数。
/// `roots = "fragment"` 时按 `sep` 切分顶层根，每段如上渲染后组装成 `Vec<T>`。
fn expand_str_dsl(
    raw: &str,
    content_start: usize,
    span: Span,
    entry: &DslEntry,
    cx: &mut Ctx,
) -> Expr {
    match entry.roots {
        Roots::Single => {
            let Some(expr) = template_parts(raw, content_start, span, false, None, cx.diags) else {
                return unit_expr(span);
            };
            match &entry.render {
                None => expr,
                Some(spec) => str_render_call(spec, expr, span),
            }
        }
        Roots::Fragment => {
            let Some(sep) = entry.sep.as_deref() else {
                return unit_expr(span);
            };
            let segs = split_str_fragments(raw, sep);
            if segs.is_empty() {
                cx.diags.push(Diag::new(
                    "LX0365",
                    format!(
                        "`{}` 片段为空：按 `sep` 切分后没有非空片段，无法确定 `Vec<T>` 的元素类型（至少写一个非空根片段）",
                        entry.prefix
                    ),
                    span,
                ));
                return unit_expr(span);
            }
            let mut ucx = UiCtx {
                syms: cx.syms,
                cur_mod: &cx.mod_path,
                diags: cx.diags,
                next: &mut cx.next,
                text_fn: &entry.text_render,
                prefix: &entry.prefix,
                cfg_nodes: None,
                synth_seq: &mut cx.synth_seq,
                map: cx.map,
            };
            let elem_ty = match &entry.render {
                None => Type::Path {
                    path: vec!["str".to_string()],
                    args: Vec::new(),
                },
                Some(spec) => {
                    let target = resolve_render(&mut ucx, spec, span);
                    match target_ret_ty(&ucx, &target) {
                        Some(t) => t,
                        None => {
                            if !matches!(target, UiTarget::Error) {
                                ucx.err(
                                    span,
                                    format!(
                                        "`render` 函数 `{spec}` 没有返回类型，无法确定 `Vec<T>` 的元素类型"
                                    ),
                                );
                            }
                            return unit_expr(span);
                        }
                    }
                }
            };
            let mut items: Vec<VecItem> = Vec::with_capacity(segs.len());
            for (a, b) in segs {
                let part = &raw[a..b];
                let Some(expr) =
                    template_parts(part, content_start + a, span, false, Some(sep), ucx.diags)
                else {
                    return unit_expr(span);
                };
                let value = match &entry.render {
                    None => expr,
                    Some(spec) => str_render_call(spec, expr, span),
                };
                items.push(VecItem::Value(value));
            }
            let vec_ty = Type::Path {
                path: vec!["Vec".to_string()],
                args: vec![elem_ty],
            };
            let tmp = ucx.next_temp("v");
            vec_block_items(vec_ty, items, &tmp, span)
        }
    }
}

/// `base = "xml"`：按内建 XML 子集解析，标签必须登记在 `[[dsl.node]]`，
/// 渲染函数与子节点类型检查复用 `ui` 的展开引擎。
fn expand_cfg_xml(
    raw: &str,
    content_start: usize,
    span: Span,
    entry: &DslEntry,
    cx: &mut Ctx,
) -> Expr {
    let mut parser = XmlParser {
        raw,
        base: content_start,
        diags: cx.diags,
        i: 0,
        cx_next: &mut cx.next,
        prefix: entry.prefix.clone(),
        typed: false,
    };
    match entry.roots {
        Roots::Single => {
            let root = match parser.parse_doc() {
                Ok(r) => r,
                Err(()) => return unit_expr(span),
            };
            drop(parser);
            let mut ucx = UiCtx {
                syms: cx.syms,
                cur_mod: &cx.mod_path,
                diags: cx.diags,
                next: &mut cx.next,
                text_fn: &entry.text_render,
                prefix: &entry.prefix,
                cfg_nodes: Some(&entry.nodes),
                synth_seq: &mut cx.synth_seq,
                map: cx.map,
            };
            let attr_whitelist = ucx
                .cfg_nodes
                .and_then(|nodes| nodes.iter().find(|n| n.tag == root.name))
                .and_then(|n| n.attrs.clone());
            let target = resolve_element_target(&mut ucx, &root.name, root.span);
            expand_ui_target(&mut ucx, target, root, span, attr_whitelist.as_deref())
        }
        Roots::Fragment => {
            let roots = match parser.parse_ui_doc() {
                Ok(r) => r,
                Err(()) => return unit_expr(span),
            };
            drop(parser);
            if roots.is_empty() {
                // 空片段同 `ui`：展开为无类型标注的 `Vec::new()`，元素类型交 sema 从上下文推断。
                return vec_new(Span::new(span.end, span.end));
            }
            let mut ucx = UiCtx {
                syms: cx.syms,
                cur_mod: &cx.mod_path,
                diags: cx.diags,
                next: &mut cx.next,
                text_fn: &entry.text_render,
                prefix: &entry.prefix,
                cfg_nodes: Some(&entry.nodes),
                synth_seq: &mut cx.synth_seq,
                map: cx.map,
            };
            let root_count = roots.len();
            if root_count == 1 {
                if let Child::Spread(e) = &roots[0] {
                    return e.clone();
                }
            }
            let mut items: Vec<VecItem> = Vec::with_capacity(root_count);
            let mut elem_ty: Option<Type> = None;
            let mut had_non_spread = false;
            for root in roots {
                match root {
                    Child::Element(el) => {
                        had_non_spread = true;
                        let (expr, ty, _, _) = expand_ui_element_full(&mut ucx, el, span);
                        if elem_ty.is_none() {
                            elem_ty = ty;
                        }
                        items.push(VecItem::Value(expr));
                    }
                    Child::Spread(e) => {
                        let var = ucx.next_temp("i");
                        items.push(VecItem::Spread { expr: e, var });
                    }
                    Child::Text(segs) => {
                        had_non_spread = true;
                        if elem_ty.is_none() {
                            let spec = entry.text_render.clone();
                            let resolved = resolve_render(&mut ucx, &spec, span);
                            elem_ty = target_ret_ty(&ucx, &resolved);
                        }
                        let expr = expand_ui_text(&mut ucx, segs, span);
                        items.push(VecItem::Value(expr));
                    }
                }
            }
            let Some(ty) = elem_ty else {
                if !had_non_spread && root_count > 1 {
                    ucx.err(
                        span,
                        format!(
                            "`{}` 片段里有多个 spread 根节点时，至少还要有一个标签或文本根节点来确定 `Vec<T>` 的元素类型",
                            entry.prefix
                        ),
                    );
                }
                return unit_expr(span);
            };
            let vec_ty = Type::Path {
                path: vec!["Vec".to_string()],
                args: vec![ty],
            };
            let tmp = ucx.next_temp("v");
            vec_block_items(vec_ty, items, &tmp, span)
        }
    }
}
