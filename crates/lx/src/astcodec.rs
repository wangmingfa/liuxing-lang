//! 前端缓存用的 AST 二进制编解码（无外部依赖）。
//!
//! 只覆盖 sema 缓存需要落盘的表达式/类型子树（`Lowered`、`inferred_let_types`），
//! 以及接口指纹需要序列化的声明签名。`span` 会经 `SourceMap` 转成（原路径，局部
//! 偏移），所以其它模块改动导致展开偏移变化后，缓存结果仍能还原到正确位置。
//! 接口指纹模式（`spans = None`）完全不写 span，也不受空白/注释移动影响。

use crate::ast::*;
use crate::diagnostics::Span;
use crate::lower::Lowered;
use crate::module::SourceMap;

pub struct Enc<'a> {
    pub buf: Vec<u8>,
    spans: Option<&'a SourceMap>,
    /// 根文件直接项的 span 基准：`(根文件路径, 该项在根文件内的起始偏移)`。
    /// 命中时根文件 chunk 的 span 一律减去该基准再落盘，项在文件里整体上下移动
    /// 也能复用缓存；写了基准的编码必须用同一基准解码（见 `Dec::with_span_base`）。
    span_base: Option<(&'a str, usize)>,
}

impl<'a> Enc<'a> {
    pub fn new(spans: Option<&'a SourceMap>) -> Self {
        Enc {
            buf: Vec::new(),
            spans,
            span_base: None,
        }
    }

    /// 以 `path` 文件内 `base` 偏移为起点的项为单位写 span（相对基准编码）。
    pub fn with_span_base(mut self, path: &'a str, base: usize) -> Self {
        self.span_base = Some((path, base));
        self
    }

    pub fn u8(&mut self, v: u8) {
        self.buf.push(v);
    }

    pub fn u64(&mut self, v: u64) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }

    pub fn usize(&mut self, v: usize) {
        self.u64(v as u64);
    }

    pub fn bool(&mut self, v: bool) {
        self.u8(v as u8);
    }

    pub fn char(&mut self, c: char) {
        self.u64(c as u64);
    }

    pub fn str(&mut self, s: &str) {
        self.usize(s.len());
        self.buf.extend_from_slice(s.as_bytes());
    }

    pub fn opt_str(&mut self, s: &Option<String>) {
        match s {
            Some(v) => {
                self.u8(1);
                self.str(v);
            }
            None => self.u8(0),
        }
    }

    pub fn vec<T>(&mut self, xs: &[T], mut f: impl FnMut(&mut Self, &T)) {
        self.usize(xs.len());
        for x in xs {
            f(self, x);
        }
    }

    pub fn span(&mut self, sp: Span) {
        let Some(sm) = self.spans else { return };
        let (path, local) = sm.cache_span(sp);
        let local = match self.span_base {
            Some((base_path, base)) if path == base_path => {
                let s = local.start.saturating_sub(base);
                let e = local.end.saturating_sub(base).max(s);
                Span::new(s, e)
            }
            _ => local,
        };
        self.str(path);
        self.usize(local.start);
        self.usize(local.end);
    }

    pub fn path(&mut self, p: &[String]) {
        self.vec(p, |e, s| e.str(s));
    }

    pub fn opt<T>(&mut self, x: &Option<T>, mut f: impl FnMut(&mut Self, &T)) {
        match x {
            Some(v) => {
                self.u8(1);
                f(self, v);
            }
            None => self.u8(0),
        }
    }

    pub fn span_vec(&mut self, v: &[(String, Vec<String>)]) {
        self.vec(v, |e, (k, xs)| {
            e.str(k);
            e.vec(xs, |e, s| e.str(s));
        });
    }

    pub fn lowered(&mut self, l: &Lowered) {
        match l {
            Lowered::Args(xs) => {
                self.u8(0);
                self.vec(xs, |e, x| e.expr(x));
            }
            Lowered::Block(b) => {
                self.u8(1);
                self.expr(b);
            }
            Lowered::Fields(fs) => {
                self.u8(2);
                self.vec(fs, |e, f| e.field_init(f));
            }
            Lowered::Lift(inner) => {
                self.u8(3);
                self.opt(inner, |e, x| e.lowered(x));
            }
            Lowered::OrBase(OrBase::Result) => self.u8(4),
            Lowered::OrBase(OrBase::Option) => self.u8(5),
            Lowered::RaiseOr { lift } => {
                self.u8(6);
                self.bool(*lift);
            }
            Lowered::RaiseAdapter {
                params,
                ret,
                err_ty,
                inner,
            } => {
                self.u8(7);
                self.vec(params, |e, t| e.ty(t));
                self.ty(ret);
                self.ty(err_ty);
                self.opt(inner, |e, x| e.lowered(x));
            }
            Lowered::MethodTrait { trait_key, inner } => {
                self.u8(8);
                self.str(trait_key);
                self.opt(inner, |e, x| e.lowered(x));
            }
        }
    }

    pub fn field_init(&mut self, f: &FieldInit) {
        self.str(&f.name);
        self.opt(&f.value, |e, v| e.expr(v));
    }

    fn eff(&mut self, e: &crate::sema::Eff) {
        match e {
            crate::sema::Eff::Pure => self.u8(0),
            crate::sema::Eff::Raise(t) => {
                self.u8(1);
                self.tm_ty(t);
            }
            crate::sema::Eff::Poly => self.u8(2),
        }
    }

    pub fn tm_ty(&mut self, t: &crate::sema::Ty) {
        use crate::sema::{FloatTy as F, IntTy as I, Ty as T};
        match t {
            T::Unit => self.u8(0),
            T::Never => self.u8(1),
            T::Bool => self.u8(2),
            T::Char => self.u8(3),
            T::Int(k) => {
                self.u8(4);
                self.u8(match k {
                    I::I8 => 0,
                    I::I16 => 1,
                    I::I32 => 2,
                    I::I64 => 3,
                    I::Isize => 4,
                    I::U8 => 5,
                    I::U16 => 6,
                    I::U32 => 7,
                    I::U64 => 8,
                    I::Usize => 9,
                });
            }
            T::Float(k) => {
                self.u8(5);
                self.u8(match k {
                    F::F32 => 0,
                    F::F64 => 1,
                });
            }
            T::Str => self.u8(6),
            T::Named { name, args } => {
                self.u8(7);
                self.str(name);
                self.vec(args, |e, t| e.tm_ty(t));
            }
            T::Ref { mutable, inner } => {
                self.u8(8);
                self.bool(*mutable);
                self.tm_ty(inner);
            }
            T::Ptr(inner) => {
                self.u8(9);
                self.tm_ty(inner);
            }
            T::Array(inner, n) => {
                self.u8(10);
                self.tm_ty(inner);
                self.usize(*n);
            }
            T::Slice(inner) => {
                self.u8(11);
                self.tm_ty(inner);
            }
            T::Tuple(xs) => {
                self.u8(12);
                self.vec(xs, |e, t| e.tm_ty(t));
            }
            T::Fn {
                is_mut,
                params,
                ret,
                err,
            } => {
                self.u8(13);
                self.bool(*is_mut);
                self.vec(params, |e, t| e.tm_ty(t));
                self.tm_ty(ret);
                self.eff(err);
            }
            T::Param(name) => {
                self.u8(14);
                self.str(name);
            }
            T::Projection {
                param,
                trait_name,
                assoc,
            } => {
                self.u8(15);
                self.tm_ty(param);
                self.str(trait_name);
                self.str(assoc);
            }
            T::Future(inner) => {
                self.u8(16);
                self.tm_ty(inner);
            }
            T::Dyn {
                trait_name,
                trait_args,
                bindings,
                parts,
            } => {
                self.u8(17);
                self.str(trait_name);
                self.vec(trait_args, |e, t| e.tm_ty(t));
                self.vec(bindings, |e, (k, t)| {
                    e.str(k);
                    e.tm_ty(t);
                });
                self.vec(parts, |e, (k, ts)| {
                    e.str(k);
                    e.vec(ts, |e, t| e.tm_ty(t));
                });
            }
            T::Error => self.u8(18),
        }
    }

    pub fn opt_expr(&mut self, x: &Option<Box<Expr>>) {
        match x {
            Some(v) => {
                self.u8(1);
                self.expr(v);
            }
            None => self.u8(0),
        }
    }

    pub fn opt_expr_plain(&mut self, x: &Option<Expr>) {
        match x {
            Some(v) => {
                self.u8(1);
                self.expr(v);
            }
            None => self.u8(0),
        }
    }

    pub fn block(&mut self, b: &Block) {
        self.vec(&b.stmts, |e, s| e.stmt(s));
    }

    pub fn stmt(&mut self, s: &Stmt) {
        self.span(s.span);
        match &s.kind {
            StmtKind::Let {
                pat,
                ty,
                init,
                is_mut,
            } => {
                self.u8(0);
                self.pat(pat);
                self.opt(ty, |e, t| e.ty(t));
                self.expr(init);
                self.bool(*is_mut);
            }
            StmtKind::Defer(x) => {
                self.u8(1);
                self.expr(x);
            }
            StmtKind::ErrDefer(x) => {
                self.u8(2);
                self.expr(x);
            }
            StmtKind::Assign { place, op, value } => {
                self.u8(3);
                self.expr(place);
                self.u8(match op {
                    AssignOp::Assign => 0,
                    AssignOp::Add => 1,
                    AssignOp::Sub => 2,
                    AssignOp::Mul => 3,
                    AssignOp::Div => 4,
                });
                self.expr(value);
            }
            StmtKind::Return(x) => {
                self.u8(4);
                self.opt_expr_plain(x);
            }
            StmtKind::Break { label, value } => {
                self.u8(5);
                self.opt_str(label);
                self.opt_expr_plain(value);
            }
            StmtKind::Continue { label } => {
                self.u8(6);
                self.opt_str(label);
            }
            StmtKind::While { label, cond, body } => {
                self.u8(7);
                self.opt_str(label);
                self.expr(cond);
                self.block(body);
            }
            StmtKind::Loop { label, body } => {
                self.u8(8);
                self.opt_str(label);
                self.block(body);
            }
            StmtKind::For {
                label,
                pat,
                index_pat,
                iter,
                body,
            } => {
                self.u8(9);
                self.opt_str(label);
                self.pat(pat);
                self.opt(index_pat, |e, p| e.pat(p));
                self.expr(iter);
                self.block(body);
            }
            StmtKind::Expr { expr, semi } => {
                self.u8(10);
                self.expr(expr);
                self.bool(*semi);
            }
        }
    }

    pub fn pat(&mut self, p: &Pat) {
        match p {
            Pat::Wild => self.u8(0),
            Pat::Binding(n, sp) => {
                self.u8(1);
                self.str(n);
                self.span(*sp);
            }
            Pat::Literal(x) => {
                self.u8(2);
                self.expr(x);
            }
            Pat::Range {
                lo,
                hi,
                inclusive,
                span,
            } => {
                self.u8(11);
                self.opt(lo, |e, x| e.expr(x));
                self.opt(hi, |e, x| e.expr(x));
                self.u8(if *inclusive { 1 } else { 0 });
                self.span(*span);
            }
            Pat::Tuple(ps) => {
                self.u8(3);
                self.vec(ps, |e, p| e.pat(p));
            }
            Pat::Struct { path, fields, rest } => {
                self.u8(4);
                self.path(path);
                self.vec(fields, |e, (n, p)| {
                    e.str(n);
                    e.pat(p);
                });
                self.bool(*rest);
            }
            Pat::Variant { path, fields, rest } => {
                self.u8(5);
                self.path(path);
                self.opt(fields, |e, ps| e.vec(ps, |e, p| e.pat(p)));
                self.bool(*rest);
            }
            Pat::Or(ps) => {
                self.u8(6);
                self.vec(ps, |e, p| e.pat(p));
            }
            Pat::Array {
                items,
                rest,
                rest_name,
            } => {
                self.u8(7);
                self.vec(items, |e, p| e.pat(p));
                self.opt(rest, |e, n| e.usize(*n));
                self.opt(rest_name, |e, (n, sp)| {
                    e.str(n);
                    e.span(*sp);
                });
            }
            Pat::JsonObject { fields, rest } => {
                self.u8(8);
                self.vec(fields, |e, (k, opt, p)| {
                    match k {
                        JsonPatKey::Str(s) => {
                            e.u8(0);
                            e.str(s);
                        }
                        JsonPatKey::Path(path, sp) => {
                            e.u8(1);
                            e.path(path);
                            e.span(*sp);
                        }
                    }
                    e.bool(*opt);
                    e.pat(p);
                });
                self.bool(*rest);
            }
            Pat::As { pat, name, span } => {
                self.u8(9);
                self.pat(pat);
                self.str(name);
                self.span(*span);
            }
            Pat::With { pat, defaults } => {
                self.u8(10);
                self.pat(pat);
                self.vec(defaults, |e, (n, x, sp)| {
                    e.str(n);
                    e.expr(x);
                    e.span(*sp);
                });
            }
        }
    }

    pub fn ty(&mut self, t: &Type) {
        match t {
            Type::Path { path, args } => {
                self.u8(0);
                self.path(path);
                self.vec(args, |e, t| e.ty(t));
            }
            Type::Ref { mutable, inner } => {
                self.u8(1);
                self.bool(*mutable);
                self.ty(inner);
            }
            Type::Array { elem, len } => {
                self.u8(2);
                self.ty(elem);
                self.expr(len);
            }
            Type::Slice(x) => {
                self.u8(3);
                self.ty(x);
            }
            Type::Tuple(xs) => {
                self.u8(4);
                self.vec(xs, |e, t| e.ty(t));
            }
            Type::Fn {
                is_mut,
                params,
                ret,
            } => {
                self.u8(5);
                self.bool(*is_mut);
                self.vec(params, |e, t| e.ty(t));
                self.opt(ret, |e, t| e.ty(t));
            }
            Type::Dyn(xs) => {
                self.u8(6);
                self.vec(xs, |e, d| {
                    e.path(&d.path);
                    e.vec(&d.args, |e, t| e.ty(t));
                    e.vec(&d.bindings, |e, (n, t)| {
                        e.str(n);
                        e.ty(t);
                    });
                });
            }
            Type::Never => self.u8(7),
            Type::Raise { base, err } => {
                self.u8(8);
                self.ty(base);
                match err {
                    RaiseAnn::Concrete(t) => {
                        self.u8(1);
                        self.ty(t);
                    }
                    RaiseAnn::Poly => self.u8(0),
                }
            }
        }
    }

    pub fn param(&mut self, p: &Param) {
        self.opt_str(&p.name);
        self.opt(&p.self_kind, |e, k| e.u8(*k as u8));
        self.bool(p.is_mut);
        self.opt(&p.ty, |e, t| e.ty(t));
        self.opt(&p.ty_span, |e, sp| e.span(*sp));
        self.span(p.span);
        self.bool(p.label);
        self.bool(p.optional);
        self.opt(&p.default, |e, x| e.expr(x));
    }

    pub fn match_arm(&mut self, a: &MatchArm) {
        self.pat(&a.pat);
        self.opt(&a.guard, |e, x| e.expr(x));
        self.expr(&a.body);
        self.span(a.span);
    }

    pub fn expr(&mut self, e: &Expr) {
        self.span(e.span);
        match &e.kind {
            ExprKind::Int { raw, suffix } => {
                self.u8(0);
                self.str(raw);
                self.opt_str(suffix);
            }
            ExprKind::Float { raw, suffix } => {
                self.u8(1);
                self.str(raw);
                self.opt_str(suffix);
            }
            ExprKind::Str(s) => {
                self.u8(2);
                self.str(s);
            }
            ExprKind::Char(c) => {
                self.u8(3);
                self.char(*c);
            }
            ExprKind::Byte(b) => {
                self.u8(4);
                self.u8(*b);
            }
            ExprKind::Bool(b) => {
                self.u8(5);
                self.bool(*b);
            }
            ExprKind::Path(p) => {
                self.u8(6);
                self.path(p);
            }
            ExprKind::GenericPath { path, args } => {
                self.u8(7);
                self.path(path);
                self.vec(args, |e, t| e.ty(t));
            }
            ExprKind::SelfExpr => self.u8(8),
            ExprKind::Unary { op, expr } => {
                self.u8(9);
                self.u8(match op {
                    UnOp::Neg => 0,
                    UnOp::Not => 1,
                    UnOp::Ref => 2,
                    UnOp::RefMut => 3,
                    UnOp::Deref => 4,
                });
                self.expr(expr);
            }
            ExprKind::Binary { op, lhs, rhs } => {
                self.u8(10);
                self.u8(match op {
                    BinOp::Add => 0,
                    BinOp::Sub => 1,
                    BinOp::Mul => 2,
                    BinOp::Div => 3,
                    BinOp::Rem => 4,
                    BinOp::Eq => 5,
                    BinOp::Ne => 6,
                    BinOp::Lt => 7,
                    BinOp::Le => 8,
                    BinOp::Gt => 9,
                    BinOp::Ge => 10,
                    BinOp::And => 11,
                    BinOp::Or => 12,
                    BinOp::BitOr => 13,
                    BinOp::BitXor => 14,
                    BinOp::BitAnd => 15,
                    BinOp::Shl => 16,
                    BinOp::Shr => 17,
                });
                self.expr(lhs);
                self.expr(rhs);
            }
            ExprKind::Call {
                callee,
                args,
                labels,
            } => {
                self.u8(11);
                self.expr(callee);
                self.vec(args, |e, x| e.expr(x));
                self.vec(labels, |e, l| e.opt_str(l));
            }
            ExprKind::Index { base, index } => {
                self.u8(12);
                self.expr(base);
                self.expr(index);
            }
            ExprKind::Slice {
                base,
                lo,
                hi,
                inclusive,
            } => {
                self.u8(13);
                self.expr(base);
                self.opt_expr(lo);
                self.opt_expr(hi);
                self.bool(*inclusive);
            }
            ExprKind::Field { base, name } => {
                self.u8(14);
                self.expr(base);
                self.str(name);
            }
            ExprKind::Try(x) => {
                self.u8(15);
                self.expr(x);
            }
            ExprKind::OrElse {
                operand,
                block,
                bare,
            } => {
                self.u8(16);
                self.expr(operand);
                self.block(block);
                self.u8(if *bare { 1 } else { 0 });
            }
            ExprKind::Catch {
                operand,
                bind,
                block,
            } => {
                self.u8(17);
                self.expr(operand);
                self.opt_str(bind);
                self.block(block);
            }
            ExprKind::Cast { expr, ty } => {
                self.u8(18);
                self.expr(expr);
                self.ty(ty);
            }
            ExprKind::Tuple(xs) => {
                self.u8(19);
                self.vec(xs, |e, x| e.expr(x));
            }
            ExprKind::Array(xs) => {
                self.u8(20);
                self.vec(xs, |e, x| e.expr(x));
            }
            ExprKind::JsonObject(xs) => {
                self.u8(21);
                self.vec(xs, |e, (k, v)| {
                    e.str(k);
                    e.expr(v);
                });
            }
            ExprKind::ArrayRepeat { elem, count } => {
                self.u8(22);
                self.expr(elem);
                self.expr(count);
            }
            ExprKind::Block(b) => {
                self.u8(23);
                self.block(b);
            }
            ExprKind::Loop { label, body } => {
                self.u8(24);
                self.opt_str(label);
                self.block(body);
            }
            ExprKind::If {
                cond,
                then_block,
                else_,
            } => {
                self.u8(25);
                self.expr(cond);
                self.block(then_block);
                self.opt_expr(else_);
            }
            ExprKind::Match { scrutinee, arms } => {
                self.u8(26);
                self.expr(scrutinee);
                self.vec(arms, |e, a| e.match_arm(a));
            }
            ExprKind::Closure { params, ret, body } => {
                self.u8(27);
                self.vec(params, |e, p| e.param(p));
                self.opt(ret, |e, t| e.ty(t));
                match body {
                    ClosureBody::Expr(x) => {
                        self.u8(0);
                        self.expr(x);
                    }
                    ClosureBody::Block(b) => {
                        self.u8(1);
                        self.block(b);
                    }
                }
            }
            ExprKind::SpawnThread { body } => {
                self.u8(28);
                self.expr(body);
            }
            ExprKind::Spawn { body } => {
                self.u8(29);
                self.expr(body);
            }
            ExprKind::SpawnBlocking { body } => {
                self.u8(30);
                self.expr(body);
            }
            ExprKind::TaskGroup { body } => {
                self.u8(31);
                self.block(body);
            }
            ExprKind::Await { base } => {
                self.u8(32);
                self.expr(base);
            }
            ExprKind::StructLit { path, fields, rest } => {
                self.u8(33);
                self.path(path);
                self.vec(fields, |e, f| e.field_init(f));
                self.opt_expr(rest);
            }
            ExprKind::Range { lo, hi, inclusive } => {
                self.u8(34);
                self.opt_expr(lo);
                self.opt_expr(hi);
                self.bool(*inclusive);
            }
            ExprKind::Group(x) => {
                self.u8(35);
                self.expr(x);
            }
            ExprKind::Dsl {
                prefix,
                raw,
                content_start,
                raw_fence,
            } => {
                self.u8(36);
                self.str(prefix);
                self.str(raw);
                // `content_start` 是展开源码里的绝对偏移；解析缓存按文件复用，
                // 必须存成相对表达式起点的位移，命中时再按当前展开坐标还原。
                self.usize(content_start.saturating_sub(e.span.start));
                self.bool(*raw_fence);
            }
            ExprKind::Raise(x) => {
                self.u8(37);
                self.expr(x);
            }
        }
    }

    pub fn attr_decl(&mut self, a: &Attr) {
        self.span(a.span);
        self.str(&a.name);
        self.vec(&a.args, |e, s| e.str(s));
        self.vec(&a.kv, |e, (k, v)| {
            e.str(k);
            match v {
                FfiVal::Str(s) => {
                    e.u8(0);
                    e.str(s);
                }
                FfiVal::List(xs) => {
                    e.u8(1);
                    e.vec(xs, |e, s| e.str(s));
                }
            }
        });
    }

    pub fn attrs_decl(&mut self, attrs: &[Attr]) {
        self.vec(attrs, |e, a| e.attr_decl(a));
    }

    pub fn generics_decl(&mut self, gs: &[GenericParam]) {
        self.vec(gs, |e, g| {
            e.str(&g.name);
            e.vec(&g.bounds, |e, tr| e.trait_ref_decl(tr));
        });
    }

    pub fn trait_ref_decl(&mut self, tr: &TraitRef) {
        self.path(&tr.path);
        self.vec(&tr.args, |e, t| e.ty(t));
    }

    pub fn field_decl(&mut self, f: &FieldDecl) {
        self.bool(f.is_pub);
        self.str(&f.name);
        self.ty(&f.ty);
        self.bool(f.label);
        self.opt(&f.default, |e, x| e.expr(x));
    }

    pub fn fields_decl(&mut self, fs: &[FieldDecl]) {
        self.vec(fs, |e, f| e.field_decl(f));
    }

    pub fn fn_decl(&mut self, f: &FnDecl) {
        self.span(f.span);
        self.bool(f.is_pub);
        self.bool(f.is_async);
        self.bool(f.is_blocking);
        self.attrs_decl(&f.attrs);
        self.str(&f.name);
        self.generics_decl(&f.generics);
        self.vec(&f.params, |e, p| e.param(p));
        self.opt(&f.ret, |e, t| e.ty(t));
        self.opt(&f.ret_span, |e, sp| e.span(*sp));
        self.bool(f.is_extern);
        self.bool(f.is_variadic);
        self.opt(&f.body, |e, b| e.block(b));
    }

    pub fn fn_sig_decl(&mut self, f: &FnSig) {
        self.span(f.span);
        self.str(&f.name);
        self.generics_decl(&f.generics);
        self.bool(f.is_async);
        self.bool(f.is_blocking);
        self.vec(&f.params, |e, p| e.param(p));
        self.opt(&f.ret, |e, t| e.ty(t));
        self.opt(&f.body, |e, b| e.block(b));
    }

    fn assoc_decl(&mut self, a: &AssocDecl) {
        self.str(&a.name);
        self.opt(&a.default, |e, t| e.ty(t));
        self.vec(&a.bounds, |e, tr| e.trait_ref_decl(tr));
    }

    fn assoc_binding(&mut self, a: &AssocBinding) {
        self.str(&a.name);
        self.ty(&a.ty);
    }

    fn variant_fields(&mut self, vf: &VariantFields) {
        match vf {
            VariantFields::Unit => self.u8(0),
            VariantFields::Tuple(ts) => {
                self.u8(1);
                self.vec(ts, |e, t| e.ty(t));
            }
            VariantFields::Struct(fs) => {
                self.u8(2);
                self.fields_decl(fs);
            }
        }
    }

    pub fn item(&mut self, item: &Item) {
        match item {
            Item::Fn(f) => {
                self.u8(0);
                self.fn_decl(f);
            }
            Item::Struct(s) => {
                self.u8(1);
                self.span(s.span);
                self.attrs_decl(&s.attrs);
                self.bool(s.is_pub);
                self.bool(s.is_copy);
                self.bool(s.is_unsafe_share);
                self.str(&s.name);
                self.generics_decl(&s.generics);
                self.fields_decl(&s.fields);
                self.vec(&s.methods, |e, m| e.fn_decl(m));
            }
            Item::Enum(e) => {
                self.u8(2);
                self.span(e.span);
                self.attrs_decl(&e.attrs);
                self.bool(e.is_pub);
                self.bool(e.is_copy);
                self.bool(e.is_unsafe_share);
                self.str(&e.name);
                self.generics_decl(&e.generics);
                self.vec(&e.variants, |e, v| {
                    e.str(&v.name);
                    e.variant_fields(&v.fields);
                });
            }
            Item::Trait(t) => {
                self.u8(3);
                self.span(t.span);
                self.bool(t.is_pub);
                self.str(&t.name);
                self.generics_decl(&t.generics);
                self.vec(&t.supers, |e, tr| e.trait_ref_decl(tr));
                self.vec(&t.methods, |e, m| e.fn_sig_decl(m));
                self.vec(&t.assocs, |e, a| e.assoc_decl(a));
            }
            Item::Impl(b) => {
                self.u8(4);
                self.span(b.span);
                self.generics_decl(&b.generics);
                self.ty(&b.target);
                self.opt(&b.trait_path, |e, tr| e.trait_ref_decl(tr));
                self.vec(&b.methods, |e, m| e.fn_decl(m));
                self.bool(b.derived);
                self.vec(&b.assocs, |e, a| e.assoc_binding(a));
            }
            Item::Mod(m) => {
                self.u8(5);
                self.span(m.span);
                self.str(&m.name);
                self.opt(&m.items, |e, items| e.items(items));
            }
            Item::Use(u) => {
                self.u8(6);
                self.span(u.span);
                self.bool(u.is_pub);
                self.path(&u.path);
                self.opt_str(&u.alias);
            }
            Item::Const(c) => {
                self.u8(7);
                self.span(c.span);
                self.bool(c.is_pub);
                self.str(&c.name);
                self.ty(&c.ty);
                self.expr(&c.value);
            }
            Item::GlobalLet(g) => {
                self.u8(8);
                self.span(g.span);
                self.bool(g.is_pub);
                self.bool(g.is_mut);
                self.str(&g.name);
                self.opt(&g.ty, |e, t| e.ty(t));
                self.expr(&g.value);
            }
            Item::TypeAlias(t) => {
                self.u8(9);
                self.span(t.span);
                self.bool(t.is_pub);
                self.str(&t.name);
                self.generics_decl(&t.generics);
                self.ty(&t.ty);
            }
            Item::ExternType(t) => {
                self.u8(10);
                self.span(t.span);
                self.bool(t.is_pub);
                self.str(&t.name);
                self.generics_decl(&t.generics);
            }
        }
    }

    pub fn items(&mut self, xs: &[Item]) {
        self.vec(xs, |e, it| e.item(it));
    }
}

pub struct Dec<'a> {
    data: &'a [u8],
    pos: usize,
    sm: &'a SourceMap,
    /// 与 `Enc::with_span_base` 对应的解码基准：根文件 chunk 的相对 span 加回 `base`。
    span_base: Option<(&'a str, usize)>,
}

impl<'a> Dec<'a> {
    pub fn new(data: &'a [u8], sm: &'a SourceMap) -> Self {
        Dec {
            data,
            pos: 0,
            sm,
            span_base: None,
        }
    }

    pub fn with_span_base(mut self, path: &'a str, base: usize) -> Self {
        self.span_base = Some((path, base));
        self
    }

    pub fn done(&self) -> bool {
        self.pos == self.data.len()
    }

    pub fn u8(&mut self) -> Option<u8> {
        let b = *self.data.get(self.pos)?;
        self.pos += 1;
        Some(b)
    }

    pub fn u64(&mut self) -> Option<u64> {
        let bytes = self.data.get(self.pos..self.pos.checked_add(8)?)?;
        self.pos += 8;
        Some(u64::from_le_bytes(bytes.try_into().ok()?))
    }

    pub fn usize(&mut self) -> Option<usize> {
        usize::try_from(self.u64()?).ok()
    }

    pub fn bool(&mut self) -> Option<bool> {
        Some(self.u8()? != 0)
    }

    pub fn char(&mut self) -> Option<char> {
        char::from_u32(u32::try_from(self.u64()?).ok()?)
    }

    pub fn str(&mut self) -> Option<String> {
        let n = self.usize()?;
        let bytes = self.data.get(self.pos..self.pos.checked_add(n)?)?;
        self.pos += n;
        String::from_utf8(bytes.to_vec()).ok()
    }

    fn eff(&mut self) -> Option<crate::sema::Eff> {
        match self.u8()? {
            0 => Some(crate::sema::Eff::Pure),
            1 => Some(crate::sema::Eff::Raise(Box::new(self.tm_ty()?))),
            2 => Some(crate::sema::Eff::Poly),
            _ => None,
        }
    }

    pub fn tm_ty(&mut self) -> Option<crate::sema::Ty> {
        use crate::sema::{FloatTy as F, IntTy as I, Ty as T};
        let tag = self.u8()?;
        Some(match tag {
            0 => T::Unit,
            1 => T::Never,
            2 => T::Bool,
            3 => T::Char,
            4 => T::Int(match self.u8()? {
                0 => I::I8,
                1 => I::I16,
                2 => I::I32,
                3 => I::I64,
                4 => I::Isize,
                5 => I::U8,
                6 => I::U16,
                7 => I::U32,
                8 => I::U64,
                9 => I::Usize,
                _ => return None,
            }),
            5 => T::Float(match self.u8()? {
                0 => F::F32,
                1 => F::F64,
                _ => return None,
            }),
            6 => T::Str,
            7 => T::Named {
                name: self.str()?,
                args: self.vec(|d| d.tm_ty())?,
            },
            8 => T::Ref {
                mutable: self.bool()?,
                inner: Box::new(self.tm_ty()?),
            },
            9 => T::Ptr(Box::new(self.tm_ty()?)),
            10 => T::Array(Box::new(self.tm_ty()?), self.usize()?),
            11 => T::Slice(Box::new(self.tm_ty()?)),
            12 => T::Tuple(self.vec(|d| d.tm_ty())?),
            13 => T::Fn {
                is_mut: self.bool()?,
                params: self.vec(|d| d.tm_ty())?,
                ret: Box::new(self.tm_ty()?),
                err: self.eff()?,
            },
            14 => T::Param(self.str()?),
            15 => T::Projection {
                param: Box::new(self.tm_ty()?),
                trait_name: self.str()?,
                assoc: self.str()?,
            },
            16 => T::Future(Box::new(self.tm_ty()?)),
            17 => T::Dyn {
                trait_name: self.str()?,
                trait_args: self.vec(|d| d.tm_ty())?,
                bindings: self.vec(|d| Some((d.str()?, d.tm_ty()?)))?,
                parts: self.vec(|d| Some((d.str()?, d.vec(|d| d.tm_ty())?)))?,
            },
            18 => T::Error,
            _ => return None,
        })
    }

    pub fn opt_str(&mut self) -> Option<Option<String>> {
        Some(match self.u8()? {
            0 => None,
            1 => Some(self.str()?),
            _ => return None,
        })
    }

    pub fn span(&mut self) -> Option<Span> {
        let path = self.str()?;
        let mut s = self.usize()?;
        let mut e = self.usize()?;
        if let Some((base_path, base)) = self.span_base {
            if path == base_path {
                s = s.saturating_add(base);
                e = e.saturating_add(base);
            }
        }
        Some(self.sm.restore_span(&path, Span::new(s, e)))
    }

    pub fn path(&mut self) -> Option<Vec<String>> {
        let n = self.usize()?;
        let mut out = Vec::with_capacity(n);
        for _ in 0..n {
            out.push(self.str()?);
        }
        Some(out)
    }

    pub fn opt<T>(&mut self, mut f: impl FnMut(&mut Self) -> Option<T>) -> Option<Option<T>> {
        Some(match self.u8()? {
            0 => None,
            1 => Some(f(self)?),
            _ => return None,
        })
    }

    pub fn vec<T>(&mut self, mut f: impl FnMut(&mut Self) -> Option<T>) -> Option<Vec<T>> {
        let n = self.usize()?;
        let mut out = Vec::with_capacity(n.min(1 << 20));
        for _ in 0..n {
            out.push(f(self)?);
        }
        Some(out)
    }

    pub fn lowered(&mut self) -> Option<Lowered> {
        Some(match self.u8()? {
            0 => Lowered::Args(self.vec(|d| d.expr())?),
            1 => Lowered::Block(Box::new(self.expr()?)),
            2 => Lowered::Fields(self.vec(|d| d.field_init())?),
            3 => Lowered::Lift(self.opt(|d| Some(Box::new(d.lowered()?)))?),
            4 => Lowered::OrBase(OrBase::Result),
            5 => Lowered::OrBase(OrBase::Option),
            6 => Lowered::RaiseOr { lift: self.bool()? },
            7 => Lowered::RaiseAdapter {
                params: self.vec(|d| Some(d.ty()?))?,
                ret: self.ty()?,
                err_ty: self.ty()?,
                inner: self.opt(|d| Some(Box::new(d.lowered()?)))?,
            },
            8 => Lowered::MethodTrait {
                trait_key: self.str()?,
                inner: self.opt(|d| Some(Box::new(d.lowered()?)))?,
            },
            _ => return None,
        })
    }

    pub fn field_init(&mut self) -> Option<FieldInit> {
        let name = self.str()?;
        let value = self.opt(|d| d.expr())?;
        Some(FieldInit { name, value })
    }

    pub fn opt_expr(&mut self) -> Option<Option<Box<Expr>>> {
        Some(match self.u8()? {
            0 => None,
            1 => Some(Box::new(self.expr()?)),
            _ => return None,
        })
    }

    pub fn block(&mut self) -> Option<Block> {
        Some(Block {
            stmts: self.vec(|d| d.stmt())?,
        })
    }

    pub fn stmt(&mut self) -> Option<Stmt> {
        let span = self.span()?;
        let kind = match self.u8()? {
            0 => {
                let pat = self.pat()?;
                let ty = self.opt(|d| d.ty())?;
                let init = self.expr()?;
                let is_mut = self.bool()?;
                StmtKind::Let {
                    pat,
                    ty,
                    init,
                    is_mut,
                }
            }
            1 => StmtKind::Defer(self.expr()?),
            2 => StmtKind::ErrDefer(self.expr()?),
            3 => {
                let place = self.expr()?;
                let op = match self.u8()? {
                    0 => AssignOp::Assign,
                    1 => AssignOp::Add,
                    2 => AssignOp::Sub,
                    3 => AssignOp::Mul,
                    4 => AssignOp::Div,
                    _ => return None,
                };
                let value = self.expr()?;
                StmtKind::Assign { place, op, value }
            }
            4 => StmtKind::Return(self.opt(|d| d.expr())?),
            5 => StmtKind::Break {
                label: self.opt_str()?,
                value: self.opt(|d| d.expr())?,
            },
            6 => StmtKind::Continue {
                label: self.opt_str()?,
            },
            7 => StmtKind::While {
                label: self.opt_str()?,
                cond: self.expr()?,
                body: self.block()?,
            },
            8 => StmtKind::Loop {
                label: self.opt_str()?,
                body: self.block()?,
            },
            9 => StmtKind::For {
                label: self.opt_str()?,
                pat: self.pat()?,
                index_pat: self.opt(|d| d.pat())?,
                iter: self.expr()?,
                body: self.block()?,
            },
            10 => StmtKind::Expr {
                expr: self.expr()?,
                semi: self.bool()?,
            },
            _ => return None,
        };
        Some(Stmt { kind, span })
    }

    pub fn pat(&mut self) -> Option<Pat> {
        Some(match self.u8()? {
            0 => Pat::Wild,
            1 => Pat::Binding(self.str()?, self.span()?),
            2 => Pat::Literal(Box::new(self.expr()?)),
            3 => Pat::Tuple(self.vec(|d| d.pat())?),
            4 => Pat::Struct {
                path: self.path()?,
                fields: self.vec(|d| Some((d.str()?, d.pat()?)))?,
                rest: self.bool()?,
            },
            5 => Pat::Variant {
                path: self.path()?,
                fields: self.opt(|d| d.vec(|d| d.pat()))?,
                rest: self.bool()?,
            },
            6 => Pat::Or(self.vec(|d| d.pat())?),
            7 => Pat::Array {
                items: self.vec(|d| d.pat())?,
                rest: self.opt(|d| d.usize())?,
                rest_name: self.opt(|d| Some((d.str()?, d.span()?)))?,
            },
            8 => Pat::JsonObject {
                fields: self.vec(|d| {
                    let key = match d.u8()? {
                        0 => JsonPatKey::Str(d.str()?),
                        1 => JsonPatKey::Path(d.path()?, d.span()?),
                        _ => return None,
                    };
                    let opt = d.bool()?;
                    let p = d.pat()?;
                    Some((key, opt, p))
                })?,
                rest: self.bool()?,
            },
            9 => Pat::As {
                pat: Box::new(self.pat()?),
                name: self.str()?,
                span: self.span()?,
            },
            10 => Pat::With {
                pat: Box::new(self.pat()?),
                defaults: self.vec(|d| Some((d.str()?, d.expr()?, d.span()?)))?,
            },
            11 => Pat::Range {
                lo: self.opt(|d| Some(Box::new(d.expr()?)))?,
                hi: self.opt(|d| Some(Box::new(d.expr()?)))?,
                inclusive: self.u8()? != 0,
                span: self.span()?,
            },
            _ => return None,
        })
    }

    pub fn ty(&mut self) -> Option<Type> {
        Some(match self.u8()? {
            0 => Type::Path {
                path: self.path()?,
                args: self.vec(|d| d.ty())?,
            },
            1 => Type::Ref {
                mutable: self.bool()?,
                inner: Box::new(self.ty()?),
            },
            2 => Type::Array {
                elem: Box::new(self.ty()?),
                len: Box::new(self.expr()?),
            },
            3 => Type::Slice(Box::new(self.ty()?)),
            4 => Type::Tuple(self.vec(|d| d.ty())?),
            5 => Type::Fn {
                is_mut: self.bool()?,
                params: self.vec(|d| d.ty())?,
                ret: self.opt(|d| Some(Box::new(d.ty()?)))?,
            },
            6 => Type::Dyn(self.vec(|d| {
                Some(DynTrait {
                    path: d.path()?,
                    args: d.vec(|d| d.ty())?,
                    bindings: d.vec(|d| Some((d.str()?, d.ty()?)))?,
                })
            })?),
            7 => Type::Never,
            8 => {
                let base = Box::new(self.ty()?);
                let err = match self.u8()? {
                    0 => RaiseAnn::Poly,
                    1 => RaiseAnn::Concrete(Box::new(self.ty()?)),
                    _ => return None,
                };
                Type::Raise { base, err }
            }
            _ => return None,
        })
    }

    pub fn param(&mut self) -> Option<Param> {
        let name = self.opt_str()?;
        let self_kind = self.opt(|d| {
            Some(match d.u8()? {
                0 => SelfKind::Value,
                1 => SelfKind::Ref,
                2 => SelfKind::RefMut,
                3 => SelfKind::Static,
                _ => return None,
            })
        })?;
        let is_mut = self.bool()?;
        let ty = self.opt(|d| d.ty())?;
        let ty_span = self.opt(|d| d.span())?;
        let span = self.span()?;
        let label = self.bool()?;
        let optional = self.bool()?;
        let default = self.opt(|d| Some(Box::new(d.expr()?)))?;
        Some(Param {
            name,
            self_kind,
            is_mut,
            ty,
            ty_span,
            span,
            label,
            optional,
            default,
        })
    }

    pub fn match_arm(&mut self) -> Option<MatchArm> {
        Some(MatchArm {
            pat: self.pat()?,
            guard: self.opt(|d| d.expr())?,
            body: self.expr()?,
            span: self.span()?,
        })
    }

    pub fn expr(&mut self) -> Option<Expr> {
        let span = self.span()?;
        let kind = match self.u8()? {
            0 => ExprKind::Int {
                raw: self.str()?,
                suffix: self.opt_str()?,
            },
            1 => ExprKind::Float {
                raw: self.str()?,
                suffix: self.opt_str()?,
            },
            2 => ExprKind::Str(self.str()?),
            3 => ExprKind::Char(self.char()?),
            4 => ExprKind::Byte(self.u8()?),
            5 => ExprKind::Bool(self.bool()?),
            6 => ExprKind::Path(self.path()?),
            7 => ExprKind::GenericPath {
                path: self.path()?,
                args: self.vec(|d| d.ty())?,
            },
            8 => ExprKind::SelfExpr,
            9 => ExprKind::Unary {
                op: match self.u8()? {
                    0 => UnOp::Neg,
                    1 => UnOp::Not,
                    2 => UnOp::Ref,
                    3 => UnOp::RefMut,
                    4 => UnOp::Deref,
                    _ => return None,
                },
                expr: Box::new(self.expr()?),
            },
            10 => ExprKind::Binary {
                op: match self.u8()? {
                    0 => BinOp::Add,
                    1 => BinOp::Sub,
                    2 => BinOp::Mul,
                    3 => BinOp::Div,
                    4 => BinOp::Rem,
                    5 => BinOp::Eq,
                    6 => BinOp::Ne,
                    7 => BinOp::Lt,
                    8 => BinOp::Le,
                    9 => BinOp::Gt,
                    10 => BinOp::Ge,
                    11 => BinOp::And,
                    12 => BinOp::Or,
                    13 => BinOp::BitOr,
                    14 => BinOp::BitXor,
                    15 => BinOp::BitAnd,
                    16 => BinOp::Shl,
                    17 => BinOp::Shr,
                    _ => return None,
                },
                lhs: Box::new(self.expr()?),
                rhs: Box::new(self.expr()?),
            },
            11 => ExprKind::Call {
                callee: Box::new(self.expr()?),
                args: self.vec(|d| d.expr())?,
                labels: self.vec(|d| d.opt_str())?,
            },
            12 => ExprKind::Index {
                base: Box::new(self.expr()?),
                index: Box::new(self.expr()?),
            },
            13 => ExprKind::Slice {
                base: Box::new(self.expr()?),
                lo: self.opt_expr()?,
                hi: self.opt_expr()?,
                inclusive: self.bool()?,
            },
            14 => ExprKind::Field {
                base: Box::new(self.expr()?),
                name: self.str()?,
            },
            15 => ExprKind::Try(Box::new(self.expr()?)),
            16 => ExprKind::OrElse {
                operand: Box::new(self.expr()?),
                block: self.block()?,
                bare: self.u8()? != 0,
            },
            17 => ExprKind::Catch {
                operand: Box::new(self.expr()?),
                bind: self.opt_str()?,
                block: self.block()?,
            },
            18 => ExprKind::Cast {
                expr: Box::new(self.expr()?),
                ty: self.ty()?,
            },
            19 => ExprKind::Tuple(self.vec(|d| d.expr())?),
            20 => ExprKind::Array(self.vec(|d| d.expr())?),
            21 => ExprKind::JsonObject(self.vec(|d| Some((d.str()?, d.expr()?)))?),
            22 => ExprKind::ArrayRepeat {
                elem: Box::new(self.expr()?),
                count: Box::new(self.expr()?),
            },
            23 => ExprKind::Block(self.block()?),
            24 => ExprKind::Loop {
                label: self.opt_str()?,
                body: self.block()?,
            },
            25 => ExprKind::If {
                cond: Box::new(self.expr()?),
                then_block: self.block()?,
                else_: self.opt_expr()?,
            },
            26 => ExprKind::Match {
                scrutinee: Box::new(self.expr()?),
                arms: self.vec(|d| d.match_arm())?,
            },
            27 => ExprKind::Closure {
                params: self.vec(|d| d.param())?,
                ret: self.opt(|d| d.ty())?,
                body: match self.u8()? {
                    0 => ClosureBody::Expr(Box::new(self.expr()?)),
                    1 => ClosureBody::Block(self.block()?),
                    _ => return None,
                },
            },
            28 => ExprKind::SpawnThread {
                body: Box::new(self.expr()?),
            },
            29 => ExprKind::Spawn {
                body: Box::new(self.expr()?),
            },
            30 => ExprKind::SpawnBlocking {
                body: Box::new(self.expr()?),
            },
            31 => ExprKind::TaskGroup {
                body: self.block()?,
            },
            32 => ExprKind::Await {
                base: Box::new(self.expr()?),
            },
            33 => ExprKind::StructLit {
                path: self.path()?,
                fields: self.vec(|d| d.field_init())?,
                rest: self.opt_expr()?,
            },
            34 => ExprKind::Range {
                lo: self.opt_expr()?,
                hi: self.opt_expr()?,
                inclusive: self.bool()?,
            },
            35 => ExprKind::Group(Box::new(self.expr()?)),
            36 => ExprKind::Dsl {
                prefix: self.str()?,
                raw: self.str()?,
                content_start: span.start.saturating_add(self.usize()?),
                raw_fence: self.bool()?,
            },
            37 => ExprKind::Raise(Box::new(self.expr()?)),
            _ => return None,
        };
        Some(Expr { kind, span })
    }

    pub fn attr_decl(&mut self) -> Option<Attr> {
        Some(Attr {
            span: self.span()?,
            name: self.str()?,
            args: self.vec(|d| d.str())?,
            kv: self.vec(|d| {
                let k = d.str()?;
                let v = match d.u8()? {
                    0 => FfiVal::Str(d.str()?),
                    1 => FfiVal::List(d.vec(|d| d.str())?),
                    _ => return None,
                };
                Some((k, v))
            })?,
        })
    }

    pub fn attrs_decl(&mut self) -> Option<Vec<Attr>> {
        self.vec(|d| d.attr_decl())
    }

    pub fn generics_decl(&mut self) -> Option<Vec<GenericParam>> {
        self.vec(|d| {
            Some(GenericParam {
                name: d.str()?,
                bounds: d.vec(|d| d.trait_ref_decl())?,
            })
        })
    }

    pub fn trait_ref_decl(&mut self) -> Option<TraitRef> {
        Some(TraitRef {
            path: self.path()?,
            args: self.vec(|d| d.ty())?,
        })
    }

    pub fn field_decl(&mut self) -> Option<FieldDecl> {
        Some(FieldDecl {
            is_pub: self.bool()?,
            name: self.str()?,
            ty: self.ty()?,
            label: self.bool()?,
            default: self.opt(|d| Some(Box::new(d.expr()?)))?,
        })
    }

    pub fn fields_decl(&mut self) -> Option<Vec<FieldDecl>> {
        self.vec(|d| d.field_decl())
    }

    pub fn fn_decl(&mut self) -> Option<FnDecl> {
        Some(FnDecl {
            span: self.span()?,
            is_pub: self.bool()?,
            is_async: self.bool()?,
            is_blocking: self.bool()?,
            attrs: self.attrs_decl()?,
            name: self.str()?,
            generics: self.generics_decl()?,
            params: self.vec(|d| d.param())?,
            ret: self.opt(|d| d.ty())?,
            ret_span: self.opt(|d| d.span())?,
            is_extern: self.bool()?,
            is_variadic: self.bool()?,
            body: self.opt(|d| d.block())?,
        })
    }

    pub fn fn_sig_decl(&mut self) -> Option<FnSig> {
        Some(FnSig {
            span: self.span()?,
            name: self.str()?,
            generics: self.generics_decl()?,
            is_async: self.bool()?,
            is_blocking: self.bool()?,
            params: self.vec(|d| d.param())?,
            ret: self.opt(|d| d.ty())?,
            body: self.opt(|d| d.block())?,
        })
    }

    fn assoc_decl(&mut self) -> Option<AssocDecl> {
        Some(AssocDecl {
            name: self.str()?,
            default: self.opt(|d| d.ty())?,
            bounds: self.vec(|d| d.trait_ref_decl())?,
        })
    }

    fn assoc_binding(&mut self) -> Option<AssocBinding> {
        Some(AssocBinding {
            name: self.str()?,
            ty: self.ty()?,
        })
    }

    fn variant_fields(&mut self) -> Option<VariantFields> {
        Some(match self.u8()? {
            0 => VariantFields::Unit,
            1 => VariantFields::Tuple(self.vec(|d| d.ty())?),
            2 => VariantFields::Struct(self.fields_decl()?),
            _ => return None,
        })
    }

    pub fn item(&mut self) -> Option<Item> {
        Some(match self.u8()? {
            0 => Item::Fn(self.fn_decl()?),
            1 => Item::Struct(StructDecl {
                span: self.span()?,
                attrs: self.attrs_decl()?,
                is_pub: self.bool()?,
                is_copy: self.bool()?,
                is_unsafe_share: self.bool()?,
                name: self.str()?,
                generics: self.generics_decl()?,
                fields: self.fields_decl()?,
                methods: self.vec(|d| d.fn_decl())?,
            }),
            2 => Item::Enum(EnumDecl {
                span: self.span()?,
                attrs: self.attrs_decl()?,
                is_pub: self.bool()?,
                is_copy: self.bool()?,
                is_unsafe_share: self.bool()?,
                name: self.str()?,
                generics: self.generics_decl()?,
                variants: self.vec(|d| {
                    Some(VariantDecl {
                        name: d.str()?,
                        fields: d.variant_fields()?,
                    })
                })?,
            }),
            3 => Item::Trait(TraitDecl {
                span: self.span()?,
                is_pub: self.bool()?,
                name: self.str()?,
                generics: self.generics_decl()?,
                supers: self.vec(|d| d.trait_ref_decl())?,
                methods: self.vec(|d| d.fn_sig_decl())?,
                assocs: self.vec(|d| d.assoc_decl())?,
            }),
            4 => Item::Impl(ImplBlock {
                span: self.span()?,
                generics: self.generics_decl()?,
                target: self.ty()?,
                trait_path: self.opt(|d| d.trait_ref_decl())?,
                methods: self.vec(|d| d.fn_decl())?,
                derived: self.bool()?,
                assocs: self.vec(|d| d.assoc_binding())?,
            }),
            5 => Item::Mod(ModDecl {
                span: self.span()?,
                name: self.str()?,
                items: self.opt(|d| d.items())?,
            }),
            6 => Item::Use(UseDecl {
                span: self.span()?,
                is_pub: self.bool()?,
                path: self.path()?,
                alias: self.opt_str()?,
            }),
            7 => Item::Const(ConstDecl {
                span: self.span()?,
                is_pub: self.bool()?,
                name: self.str()?,
                ty: self.ty()?,
                value: self.expr()?,
            }),
            8 => Item::GlobalLet(GlobalLet {
                span: self.span()?,
                is_pub: self.bool()?,
                is_mut: self.bool()?,
                name: self.str()?,
                ty: self.opt(|d| d.ty())?,
                value: self.expr()?,
            }),
            9 => Item::TypeAlias(TypeAliasDecl {
                span: self.span()?,
                is_pub: self.bool()?,
                name: self.str()?,
                generics: self.generics_decl()?,
                ty: self.ty()?,
            }),
            10 => Item::ExternType(ExternTypeDecl {
                span: self.span()?,
                is_pub: self.bool()?,
                name: self.str()?,
                generics: self.generics_decl()?,
            }),
            _ => return None,
        })
    }

    pub fn items(&mut self) -> Option<Vec<Item>> {
        self.vec(|d| d.item())
    }
}
