//! DSL sigil 字面量展开（设计稿：`docs/design/流星语言DSL设计-v1.md`）。
//!
//! 流水线位置（§5.1）：
//! `parse_program` → lexer 识别 `prefix`...`` → parser 产出 `ExprKind::Dsl`
//! → `dsl::expand`（本文件，挂在 `normalize_lifecycle_methods` 之后、
//! `derive::expand` 之前）→ sema。
//!
//! v1 内置前缀（§7.1）：
//! - `xml`：按 §4.4 的 XML 子集解析成 `core::xml::XmlNode` 纯数据树；
//! - 其它前缀（含阶段 2 才实现的 `ui`）：报 `LX0361`。
//!
//! 展开期没有类型信息（§1.2）：语义完全由前缀名承载，展开产物是普通 AST。
//! 临时绑定名带 `__` 前缀（`__dsl_N_a` / `__dsl_N_c`）：用户源码里写不出含
//! `__` 的标识符（lexer `LX0275`），因此展开产物不会和用户变量撞名。

use crate::ast::*;
use crate::diagnostics::{Diag, Span};
use crate::lexer::lex_at;
use crate::parser::{parse_expr_tokens, template_expr_end};

/// 全程序展开：把每个 `ExprKind::Dsl` 替换成对应前缀的展开产物。
pub fn expand(prog: Program, diags: &mut Vec<Diag>) -> Program {
    let mut cx = Ctx { diags, next: 0 };
    let mut prog = prog;
    for item in &mut prog.items {
        expand_item(item, &mut cx);
    }
    prog
}

struct Ctx<'d> {
    diags: &'d mut Vec<Diag>,
    /// 全程序唯一的临时名编号，避免展开产物彼此撞名
    next: usize,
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
                for it in items {
                    expand_item(it, cx);
                }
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
    if prefix != "xml" {
        cx.diags.push(Diag::new(
            "LX0361",
            format!(
                "未注册的 DSL 前缀 `{prefix}`；内置前缀目前只有 `xml`（若想要运行时 DSL，请直接调用函数并传字符串）"
            ),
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
    };
    match p.parse_doc() {
        Ok(root) => p.expand_element(root, span),
        Err(()) => unit_expr(span),
    }
}

// ---------------------------------------------------------------------------
// XML 子集解析器 + 展开
// ---------------------------------------------------------------------------

enum Seg {
    Text(String),
    Expr(Expr),
}

struct ParsedAttr {
    name: String,
    value: Vec<Seg>,
}

enum Child {
    Element(Element),
    Text(Vec<Seg>),
}

struct Element {
    name: String,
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
            self.err("LX0362", "XML 注释 `<!--` 没有闭合", start, self.raw.len())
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
        let mut roots: Vec<Element> = Vec::new();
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
                return self.err("LX0364", "xml 字面量不支持 CDATA", a, b);
            }
            if self.starts("<!DOCTYPE") || self.starts("<!") {
                let b = self.raw[self.i..]
                    .find('>')
                    .map(|p| self.i + p + 1)
                    .unwrap_or(self.raw.len());
                let a = self.i;
                return self.err("LX0364", "xml 字面量不支持 DOCTYPE", a, b);
            }
            if self.starts("<?") {
                let b = self.raw[self.i..]
                    .find("?>")
                    .map(|p| self.i + p + 2)
                    .unwrap_or(self.raw.len());
                let a = self.i;
                return self.err("LX0364", "xml 字面量不支持处理指令（`<?...?>`）", a, b);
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
                roots.push(el);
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
        match roots.len() {
            1 => Ok(roots.remove(0)),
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

    fn parse_element(&mut self, inherited_preserve: bool) -> Result<Element, ()> {
        let open_start = self.i;
        self.i += 1; // '<'
        let name = self.scan_name();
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
            attrs.push(ParsedAttr { name: aname, value });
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
                    return self.err("LX0364", "xml 字面量不支持 CDATA", a, b);
                }
                if self.starts("<!") {
                    let a = self.i;
                    let b = self.raw[self.i..]
                        .find('>')
                        .map(|p| self.i + p + 1)
                        .unwrap_or(self.raw.len());
                    return self.err("LX0364", "xml 字面量不支持 DOCTYPE / 声明", a, b);
                }
                if self.starts("<?") {
                    let a = self.i;
                    let b = self.raw[self.i..]
                        .find("?>")
                        .map(|p| self.i + p + 2)
                        .unwrap_or(self.raw.len());
                    return self.err("LX0364", "xml 字面量不支持处理指令（`<?...?>`）", a, b);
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
    Expr::new(
        ExprKind::Call {
            callee: Box::new(path_expr(&["to_string"], span)),
            args: vec![e],
            labels: vec![None],
        },
        span,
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
    let mut stmts: Vec<Stmt> = Vec::with_capacity(items.len() + 2);
    stmts.push(Stmt {
        kind: StmtKind::Let {
            pat: Pat::Binding(tmp.to_string(), span),
            ty: Some(elem_ty),
            init: vec_new(span),
            is_mut: true,
        },
        span,
    });
    for it in items {
        let push = Expr::new(
            ExprKind::Call {
                callee: Box::new(Expr::new(
                    ExprKind::Field {
                        base: Box::new(path_expr(&[tmp], span)),
                        name: "push".to_string(),
                    },
                    span,
                )),
                args: vec![it],
                labels: vec![None],
            },
            span,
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
            expr: path_expr(&[tmp], span),
            semi: false,
        },
        span,
    });
    Expr::new(ExprKind::Block(Block { stmts }), span)
}
