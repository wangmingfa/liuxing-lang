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
use crate::lexer::lex_at;
use crate::parser::{parse_expr_tokens, template_expr_end};

/// 全程序展开：把每个 `ExprKind::Dsl` 替换成对应前缀的展开产物。
pub fn expand(prog: Program, diags: &mut Vec<Diag>) -> Program {
    let syms = collect_symbols(&prog.items);
    let mut prog = prog;
    let mut cx = Ctx {
        diags,
        next: 0,
        syms: &syms,
        mod_path: Vec::new(),
    };
    for item in &mut prog.items {
        expand_item(item, &mut cx);
    }
    prog
}

struct Ctx<'d, 's> {
    diags: &'d mut Vec<Diag>,
    /// 全程序唯一的临时名编号，避免展开产物彼此撞名
    next: usize,
    /// 整份程序的声明符号表（`ui` 转换器用；xml 不用）
    syms: &'s Symbols,
    /// 当前正在展开的模块路径（`ui` 标签/类型的解析视角）
    mod_path: Vec<String>,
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
            StmtKind::Return(e) | StmtKind::Break(e) => {
                if let Some(e) = e {
                    expand_expr_tree(e, cx);
                }
            }
            StmtKind::Continue => {}
            StmtKind::While { cond, body } => {
                expand_expr_tree(cond, cx);
                expand_block(body, cx);
            }
            StmtKind::Loop(b) => expand_block(b, cx),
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
    } = e.kind
    else {
        return e;
    };
    match prefix.as_str() {
        "xml" => {
            let mut p = XmlParser {
                raw: &raw,
                base: content_start,
                diags: cx.diags,
                i: 0,
                cx_next: &mut cx.next,
                prefix: "xml",
            };
            match p.parse_doc() {
                Ok(root) => p.expand_element(root, span),
                Err(()) => unit_expr(span),
            }
        }
        "ui" => expand_ui(&raw, content_start, span, cx),
        _ => {
            cx.diags.push(Diag::new(
                "LX0361",
                format!(
                    "未注册的 DSL 前缀 `{prefix}`；内置前缀目前只有 `xml` 与 `ui`（若想要运行时 DSL，请直接调用函数并传字符串）"
                ),
                span,
            ));
            unit_expr(span)
        }
    }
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
    /// 属性名在宿主源码里的区间（`ui` 映射诊断定位用）
    span: Span,
}

enum Child {
    Element(Element),
    Text(Vec<Seg>),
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
    /// 当前字面量的前缀名（`xml` / `ui`），只用于诊断文案
    prefix: &'static str,
}

fn is_xml_ws(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\r')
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
                c.is_alphabetic() || c == '_'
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

    fn parse_interp(&mut self) -> Result<Expr, ()> {
        let start = self.i; // at '$'
        let expr_start = self.i + 2;
        let Some(end) = template_expr_end(self.raw, expr_start) else {
            return self.err("LX0362", "插值 `${` 没有闭合", start, self.raw.len());
        };
        let fragment = &self.raw[expr_start..end];
        let trimmed = fragment.trim();
        if trimmed.is_empty() {
            return self.err("LX0362", "插值 `${}` 不能为空", start, end + 1);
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
                Child::Text(_) => None,
            })
            .collect();
        match elems.len() {
            1 => Ok(elems.remove(0)),
            0 => self.err(
                "LX0363",
                "xml 字面量必须正好包含一个根元素（实际没有根元素）",
                0,
                self.raw.len(),
            ),
            n => self.err(
                "LX0363",
                format!("xml 字面量只能有一个根元素（实际有 {n} 个）；多根片段请用 `ui` 前缀"),
                0,
                self.raw.len(),
            ),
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
        if name.contains(':') {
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
            if aname == "xmlns"
                || aname.starts_with("xmlns:")
                || (aname.contains(':') && aname != "xml:space")
            {
                let msg = format!("不支持命名空间属性 `{aname}`");
                return self.err("LX0364", msg, attr_start, self.i);
            }
            self.skip_ws();
            if self.peek() != Some('=') {
                let msg = format!("属性 `{aname}` 缺少 `=`");
                return self.err("LX0362", msg, attr_start, self.i);
            }
            self.i += 1;
            self.skip_ws();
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

fn vec_block(elem_ty: Type, items: Vec<Expr>, tmp: &str, span: Span) -> Expr {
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
    for it in items {
        let push = Expr::new(
            ExprKind::Call {
                callee: Box::new(Expr::new(
                    ExprKind::Field {
                        base: Box::new(path_expr(&[tmp], inner)),
                        name: "push".to_string(),
                    },
                    inner,
                )),
                args: vec![it],
                labels: vec![None],
            },
            inner,
        );
        stmts.push(Stmt {
            kind: StmtKind::Expr {
                expr: push,
                semi: true,
            },
            span,
        });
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
    fields: Vec<(String, Type)>,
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
                                .map(|x| (x.name.clone(), x.ty.clone()))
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

/// 与 sema 的 `path_keys` 同口径（DSL 展开期没有 `pkg_prefixes`，`@` 指根）。
fn path_candidates(
    syms: &Symbols,
    mod_path: &[String],
    path: &[String],
    depth: usize,
) -> Vec<String> {
    let Some(head) = path.first() else {
        return Vec::new();
    };
    match head.as_str() {
        "@" => vec![path[1..].join("::")],
        "self" => {
            let mut v = mod_path.to_vec();
            v.extend_from_slice(&path[1..]);
            vec![v.join("::")]
        }
        "super" => {
            let n = path.iter().take_while(|s| s.as_str() == "super").count();
            let mut base = mod_path.to_vec();
            for _ in 0..n {
                base.pop();
            }
            base.extend_from_slice(&path[n..]);
            vec![base.join("::")]
        }
        _ => {
            let mut out = Vec::new();
            for i in (0..=mod_path.len()).rev() {
                let mut v = mod_path[..i].to_vec();
                v.extend_from_slice(path);
                out.push(v.join("::"));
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
    for i in (0..=mod_path.len()).rev() {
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
    for k in path_candidates(syms, mod_path, &path, 0) {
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
}

impl UiCtx<'_> {
    fn err(&mut self, span: Span, msg: impl Into<String>) {
        self.diags.push(Diag::new("LX0365", msg, span));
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
                return Some(Expr::new(ExprKind::Float("0.0".to_string()), span));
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
        let v = convert_value(cx, segs, &Some(inner.clone()), owner_mod, span, attr);
        let ispan = Span::new(span.end, span.end);
        return variant_call(&["Option", "Some"], vec![v], ispan);
    }
    match ty {
        Type::Ref { mutable, inner } if is_str_ty(inner) => {
            let base = segs_str_expr(segs, span);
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
            cx.err(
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
                            cx.err(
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
                cx.err(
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
                            cx.err(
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
                    return Expr::new(ExprKind::Float(raw), span);
                }
                cx.err(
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
                        cx.err(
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
                cx.err(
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
                            cx.err(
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
                cx.err(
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
            cx.err(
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
            cx.err(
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

impl UiCtx<'_> {
    fn resolve_tag(&mut self, tag: &str, span: Span) -> UiTarget {
        if tag
            .chars()
            .next()
            .map(|c| c.is_uppercase())
            .unwrap_or(false)
        {
            let path = vec![tag.to_string()];
            let Some(key) = resolve_type_key(self.syms, self.cur_mod, &path, 0) else {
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
            let name = to_snake(&tag.replace('-', "_"));
            if let Some((key, meta)) = resolve_fn_key(self.syms, self.cur_mod, &name) {
                UiTarget::Fn {
                    path: rel_path(self.cur_mod, &key),
                    meta,
                }
            } else {
                self.err(
                    span,
                    format!("找不到函数 `{name}`（`ui` 标签 `{tag}` 映射到自由函数）"),
                );
                UiTarget::Error
            }
        }
    }

    fn target_ty(&self, target: &UiTarget) -> Option<Type> {
        match target {
            UiTarget::Fn { meta, .. } => {
                meta.ret.clone().map(|t| rel_ty(self, &t, &meta.owner_mod))
            }
            UiTarget::Ctor { ty_key, .. } => Some(Type::Path {
                path: rel_path(self.cur_mod, ty_key),
                args: Vec::new(),
            }),
            UiTarget::StructLit { ty_key, .. } => Some(Type::Path {
                path: rel_path(self.cur_mod, ty_key),
                args: Vec::new(),
            }),
            UiTarget::Error => None,
        }
    }
}

fn build_call(
    _cx: &UiCtx,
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
    Expr::new(
        ExprKind::Call {
            callee: Box::new(path_expr_vec(callee, span)),
            args: exprs,
            labels,
        },
        span,
    )
}

/// 生成 `text(content = …)`（文本节点在无 `content` 形参的标签里作子元素）
fn expand_ui_text(cx: &mut UiCtx, segs: Vec<Seg>, span: Span) -> Expr {
    let Some((key, meta)) = resolve_fn_key(cx.syms, cx.cur_mod, "text") else {
        cx.err(
            span,
            "找不到函数 `text`（`ui` 文本子节点映射到 `text(content = …)`；请在作用域内定义 `text` 或给目标加上 `content` 形参）",
        );
        return unit_expr(span);
    };
    let callee = rel_path(cx.cur_mod, &key);
    let labelled = meta.params.iter().any(|p| p.label);
    let mut slot = meta.params.iter().position(|p| p.name == "content");
    if slot.is_none() && meta.params.len() == 1 {
        slot = Some(0);
    }
    let Some(slot) = slot else {
        cx.err(span, "函数 `text` 没有 `content` 形参，无法接收文本子节点");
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
                format!("函数 `text` 的位置形参 `{}` 没有属性可绑定（请给 `text` 的形参加 `~` 并使用默认值）", p.name),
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

fn expand_ui_element(cx: &mut UiCtx, el: Element, span: Span) -> Expr {
    let target = cx.resolve_tag(&el.name, el.span);
    expand_ui_target(cx, target, el, span)
}

fn expand_ui_target(cx: &mut UiCtx, target: UiTarget, el: Element, span: Span) -> Expr {
    let Element {
        name: _,
        span: tag_span,
        attrs,
        children,
    } = el;

    match target {
        UiTarget::Error => {
            // 目标已报错；仍尽量检查子节点里的嵌套标签，避免只报第一处
            for c in children {
                if let Child::Element(ch) = c {
                    let _ = expand_ui_element(cx, ch, span);
                }
            }
            unit_expr(tag_span)
        }
        UiTarget::StructLit { ty_key, meta } => {
            let fields: Vec<ParamInfo> = meta
                .fields
                .iter()
                .map(|(n, t)| ParamInfo {
                    name: n.clone(),
                    label: false,
                    has_default: false,
                    ty: Some(t.clone()),
                })
                .collect();
            let mut used = vec![false; fields.len()];
            let mut values: Vec<Option<Expr>> = vec![None; fields.len()];
            for a in attrs {
                let Some(idx) = match_param_idx(&fields, &a.name) else {
                    cx.err(a.span, format!("类型 `{}` 没有字段 `{}`", ty_key, a.name));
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
                values[idx] = Some(convert_value(
                    cx,
                    &a.value,
                    &fty,
                    &meta.owner_mod,
                    a.span,
                    &a.name,
                ));
            }
            let mut inits: Vec<FieldInit> = Vec::with_capacity(fields.len());
            for (i, p) in fields.iter().enumerate() {
                let fty = p.ty.clone().map(|t| rel_ty(cx, &t, &meta.owner_mod));
                let v = match values[i].take() {
                    Some(v) => v,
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
                    rest: None,
                },
                tag_span,
            )
        }
        UiTarget::Fn { path, meta } => expand_ui_call(cx, &path, &meta, attrs, children, tag_span),
        UiTarget::Ctor { ty_key, meta } => {
            let mut path = rel_path(cx.cur_mod, &ty_key);
            path.push("new".to_string());
            expand_ui_call(cx, &path, &meta, attrs, children, tag_span)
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

            for a in attrs {
                let Some(idx) = match_param_idx(params, &a.name) else {
                    cx.err(
                        a.span,
                        format!(
                            "目标 `{}` 没有名为 `{}` 的形参（未知属性）",
                            path_simple(&path),
                            a.name
                        ),
                    );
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

            // 子节点处理
            let mut child_items: Vec<Expr> = Vec::new();
            let mut text_segs: Vec<Vec<Seg>> = Vec::new();
            let mut had_elem_child = false;
            for c in children {
                match c {
                    Child::Element(ch) => {
                        had_elem_child = true;
                        child_items.push(expand_ui_element(cx, ch, tag_span));
                    }
                    Child::Text(segs) => {
                        if content_param.is_some() {
                            text_segs.push(segs);
                        } else {
                            // 文本子节点作为 `text(...)` 子元素，保持顺序
                            let txt_span = tag_span;
                            let mut tcx = UiCtx {
                                syms: cx.syms,
                                cur_mod: cx.cur_mod,
                                diags: cx.diags,
                                next: cx.next,
                            };
                            child_items.push(expand_ui_text(&mut tcx, segs, txt_span));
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
                                    vec_block(vec_ty, child_items, &tmp, tag_span)
                                }
                                Some(vec_ty) => {
                                    cx.err(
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
                                    cx.err(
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
        prefix: "ui",
    };
    let roots = match parser.parse_ui_doc() {
        Ok(r) => r,
        Err(()) => return unit_expr(span),
    };
    if roots.is_empty() {
        cx.diags.push(Diag::new(
            "LX0365",
            "`ui` 片段为空：无法确定 `Vec<T>` 的元素类型（至少写一个标签或文本节点）",
            span,
        ));
        return unit_expr(span);
    }
    let mut ucx = UiCtx {
        syms: cx.syms,
        cur_mod: &cx.mod_path,
        diags: cx.diags,
        next: &mut cx.next,
    };
    let mut items: Vec<Expr> = Vec::with_capacity(roots.len());
    let mut elem_ty: Option<Type> = None;
    for root in roots {
        match root {
            Child::Element(el) => {
                let target = ucx.resolve_tag(&el.name, el.span);
                let ty = match &target {
                    UiTarget::Error => None,
                    UiTarget::Fn { meta, .. } => {
                        meta.ret.clone().map(|r| rel_ty(&ucx, &r, &meta.owner_mod))
                    }
                    UiTarget::Ctor { ty_key, .. } | UiTarget::StructLit { ty_key, .. } => {
                        Some(Type::Path {
                            path: rel_path(ucx.cur_mod, ty_key),
                            args: Vec::new(),
                        })
                    }
                };
                let expr = expand_ui_target(&mut ucx, target, el, span);
                if elem_ty.is_none() {
                    elem_ty = ty;
                }
                items.push(expr);
            }
            Child::Text(segs) => {
                if elem_ty.is_none() {
                    if let Some((key, meta)) = resolve_fn_key(ucx.syms, ucx.cur_mod, "text") {
                        let _ = key;
                        elem_ty = meta.ret.clone().map(|r| rel_ty(&ucx, &r, &meta.owner_mod));
                    }
                }
                let expr = expand_ui_text(&mut ucx, segs, span);
                items.push(expr);
            }
        }
    }
    let Some(ty) = elem_ty else {
        return unit_expr(span);
    };
    let vec_ty = Type::Path {
        path: vec!["Vec".to_string()],
        args: vec![ty],
    };
    let tmp = ucx.next_temp("v");
    vec_block(vec_ty, items, &tmp, span)
}
