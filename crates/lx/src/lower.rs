//! 命名实参归一（设计稿 P1=B）：把 `f(name = v, gap~)` 这类调用改写成
//! 纯位置实参、且实参个数与形参表等长的普通调用。
//!
//! 归一由 sema 在类型检查时决定（`Checker::lowered`，键是调用点 `span.start`），
//! 本模块只做「按表改写」这一件纯机械的事：遍历整棵 AST，命中 key 的
//! `ExprKind::Call` 换掉 `args` 并清空 `labels`。把归一放在 sema 之后的好处是
//! 类型检查与诊断仍在原来的位置发生（`check` 与 `check_and_lower` 诊断一致），
//! 而 codegen 完全不必知道命名参数的存在。

use std::collections::{HashMap, HashSet};

/// 归一表键：表达式的 `(span.start, span.end)`。
/// 不能用单个 `span.start`——`a or b` 与左侧调用、`T?` 提升与外层表达式可能同起点，
/// 只按起点会把父节点的动作和子节点的动作互相覆盖。
pub type LowerKey = (usize, usize);

use crate::ast::*;
use crate::diagnostics::Span;
use crate::sema::{PolyCall, PolyClosure, Ty};

/// 一个调用点或结构体字面量的归一结果。
#[derive(Debug, Clone)]
pub enum Lowered {
    /// 只换实参表：标签已按声明顺序排好，缺省实参已补齐。
    Args(Vec<Expr>),
    /// 默认值引用了前参：整个调用点换成「先 `let` 承接前参、再调用」的合成块。
    Block(Box<Expr>),
    /// struct 字面量：缺字段已从默认值补齐，替换 `fields`。
    Fields(Vec<FieldInit>),
    /// 期望类型是 `T?` 而表达式类型是 `T`：把该节点包成 `Option::Some(<原节点>)`。
    /// 可与 `Args`/`Block`/`Fields` 叠加（`Lift(Some(inner))`）。
    Lift(Option<Box<Lowered>>),
    /// `expr or ...`：sema 已判定左侧是 `Result` 还是可选值，lower 阶段直接展开成
    /// `match`，避免 codegen 再靠 `peek_ty` 反推（方法调用等左侧表达式无类型实参）。
    OrBase(OrBase),
    /// 错误路径 v2 的 `fallible or { … }`：操作数带 `Raise(E)` 效应，lower 先把
    /// 操作数降级成内部 `Result<T,E>` 再 match；`lift=true` 表示期待 `T?`，
    /// ok 臂需要包一层 `Option::Some`（兜底臂已按 `T?` 检查）。
    RaiseOr { lift: bool },
    /// 纯函数值传入期待具体 `fn(...): R raise E` 的位置：lower 包一层
    /// 适配闭包「调用原函数并把成功值包成 `Result::Ok`」，避免 C 层按
    /// Result 返回约定误读纯函数返回值。`inner` 叠加同一节点已有的归一动作。
    RaiseAdapter {
        params: Vec<Type>,
        ret: Type,
        err_ty: Type,
        inner: Option<Box<Lowered>>,
    },
    /// 方法调用选定了 trait 实例：把 trait 实例键附到被调 `Field` 名字上，
    /// codegen 据此按完整 trait 实参查方法表与生成符号。
    MethodTrait {
        trait_key: String,
        inner: Option<Box<Lowered>>,
    },
}

/// 方法调用 AST 名字里的 trait 实例分隔符（源码标识符不可能含控制字符）。
pub const METHOD_TRAIT_SEP: char = '\u{1f}';

pub fn encode_method_name(name: &str, trait_key: &str) -> String {
    format!("{name}{METHOD_TRAIT_SEP}{trait_key}")
}

pub fn split_method_name(raw: &str) -> (&str, Option<&str>) {
    match raw.split_once(METHOD_TRAIT_SEP) {
        Some((n, t)) => (n, Some(t)),
        None => (raw, None),
    }
}

/// 递归定位指定 span 的方法调用并把 trait 实例键写进被调字段名。
pub fn encode_method_callee_in_expr(e: &mut Expr, span: Span, trait_key: &str) {
    match &mut e.kind {
        ExprKind::Call { callee, .. } if e.span.start == span.start && e.span.end == span.end => {
            if let ExprKind::Field { name, .. } = &mut callee.kind {
                if !name.contains(METHOD_TRAIT_SEP) {
                    *name = encode_method_name(name, trait_key);
                }
            }
        }
        ExprKind::Block(b) => {
            for st in &mut b.stmts {
                match &mut st.kind {
                    StmtKind::Expr { expr, .. } => {
                        encode_method_callee_in_expr(expr, span, trait_key)
                    }
                    _ => {}
                }
            }
        }
        _ => {}
    }
}

/// 从表里取出一个节点的归一动作，并剥掉可能叠在上面的 `Lift` / `MethodTrait` 包装。
fn take_lowered(
    table: &mut HashMap<LowerKey, Lowered>,
    key: LowerKey,
) -> (bool, Option<String>, Option<Lowered>) {
    let mut lift = false;
    let mut trait_key = None;
    let mut cur = table.remove(&key);
    loop {
        match cur {
            Some(Lowered::Lift(inner)) => {
                lift = true;
                cur = inner.map(|b| *b);
            }
            Some(Lowered::MethodTrait {
                trait_key: tk,
                inner,
            }) => {
                trait_key = Some(tk);
                cur = inner.map(|b| *b);
            }
            other => {
                cur = other;
                break;
            }
        }
    }
    (lift, trait_key, cur)
}

fn is_lifted(table: &HashMap<LowerKey, Lowered>, key: LowerKey) -> bool {
    matches!(table.get(&key), Some(Lowered::Lift(_)))
}

fn wrap_some(e: Expr) -> Expr {
    let span = e.span;
    Expr::new(
        ExprKind::Call {
            callee: Box::new(Expr::new(
                ExprKind::Path(vec!["Option".to_string(), "Some".to_string()]),
                span,
            )),
            args: vec![e],
            labels: vec![None],
        },
        span,
    )
}

/// 按 sema 给出的归一表改写整棵程序的调用点。
///
/// 表按 `span.start` 索引；命中即从表里摘掉，避免「合成块里的调用点与原调用点
/// 同 span」造成的自递归。
pub fn lower_calls(
    prog: &mut Program,
    lowered: &mut HashMap<LowerKey, Lowered>,
    let_types: &HashMap<usize, Type>,
    raise_sites: &HashMap<LowerKey, Ty>,
) {
    for item in &mut prog.items {
        lower_item(item, lowered, let_types, raise_sites);
    }
}

// ──────────────────────────────────────────────────────────────────────────
// 错误路径 v2：`T raise E` 表面语法降级到内部 Result / `?`。
// ──────────────────────────────────────────────────────────────────────────

fn result_ty(base: Type, err: Type) -> Type {
    Type::Path {
        path: vec!["Result".to_string()],
        args: vec![base, err],
    }
}

fn result_ctor(ctor: &str, value: Expr, span: Span) -> Expr {
    Expr::new(
        ExprKind::Call {
            callee: Box::new(Expr::new(
                ExprKind::Path(vec!["Result".to_string(), ctor.to_string()]),
                span,
            )),
            args: vec![value],
            labels: vec![None],
        },
        span,
    )
}

fn wrap_result_ok(value: Expr, span: Span) -> Expr {
    result_ctor("Ok", value, span)
}

fn unit_expr(span: Span) -> Expr {
    Expr::new(ExprKind::Tuple(Vec::new()), span)
}

/// 把任意类型里的 `T raise E` 改写成内部 `Result<T, E>`。
fn rewrite_raise_ty(t: &mut Type) {
    match t {
        Type::Raise { base, err } => {
            rewrite_raise_ty(base);
            match err {
                RaiseAnn::Concrete(e) => {
                    rewrite_raise_ty(e);
                    let b = std::mem::replace(&mut **base, Type::Never);
                    let e = std::mem::replace(&mut **e, Type::Never);
                    *t = result_ty(b, e);
                }
                RaiseAnn::Poly => {}
            }
        }
        Type::Path { args, .. } => {
            for a in args.iter_mut() {
                rewrite_raise_ty(a);
            }
        }
        Type::Ref { inner, .. } => rewrite_raise_ty(inner),
        Type::Array { elem, len } => {
            rewrite_raise_ty(elem);
            // len 是表达式，类型不在其中（不需要降级）
            let _ = len;
        }
        Type::Slice(inner) => rewrite_raise_ty(inner),
        Type::Tuple(ts) => {
            for x in ts.iter_mut() {
                rewrite_raise_ty(x);
            }
        }
        Type::Fn { params, ret, .. } => {
            for p in params.iter_mut() {
                rewrite_raise_ty(p);
            }
            if let Some(r) = ret {
                rewrite_raise_ty(r);
            }
        }
        Type::Dyn(parts) => {
            for part in parts.iter_mut() {
                for a in part.args.iter_mut() {
                    rewrite_raise_ty(a);
                }
                for (_, bt) in part.bindings.iter_mut() {
                    rewrite_raise_ty(bt);
                }
            }
        }
        Type::Never => {}
    }
}

fn type_has_poly_ast_lower(t: &Type) -> bool {
    match t {
        Type::Raise { base, err } => {
            matches!(err, RaiseAnn::Poly)
                || type_has_poly_ast_lower(base)
                || matches!(err, RaiseAnn::Concrete(e) if type_has_poly_ast_lower(e))
        }
        Type::Path { args, .. } => args.iter().any(type_has_poly_ast_lower),
        Type::Ref { inner, .. } => type_has_poly_ast_lower(inner),
        Type::Array { elem, .. } => type_has_poly_ast_lower(elem),
        Type::Slice(inner) => type_has_poly_ast_lower(inner),
        Type::Tuple(ts) => ts.iter().any(type_has_poly_ast_lower),
        Type::Fn { params, ret, .. } => {
            params.iter().any(type_has_poly_ast_lower)
                || ret.as_deref().is_some_and(type_has_poly_ast_lower)
        }
        Type::Dyn(parts) => parts.iter().any(|p| {
            p.args.iter().any(type_has_poly_ast_lower)
                || p.bindings.iter().any(|(_, t)| type_has_poly_ast_lower(t))
        }),
        Type::Never => false,
    }
}

fn fn_raise_flag(ret: &Option<Type>) -> bool {
    matches!(
        ret,
        Some(Type::Raise {
            err: RaiseAnn::Concrete(_),
            ..
        })
    )
}

fn rewrite_params(params: &mut [Param]) {
    for p in params.iter_mut() {
        if let Some(t) = &mut p.ty {
            rewrite_raise_ty(t);
        }
    }
}

fn rewrite_block_tail(b: &mut Block, raise_fn: bool, span: Span) {
    if !raise_fn {
        return;
    }
    let has_value_tail = matches!(
        b.stmts.last().map(|s| &s.kind),
        Some(StmtKind::Expr { semi: false, .. })
    );
    if has_value_tail {
        if let Some(Stmt {
            kind: StmtKind::Expr { expr, .. },
            ..
        }) = b.stmts.last_mut()
        {
            let old = std::mem::replace(expr, unit_expr(span));
            *expr = wrap_result_ok(old, span);
        }
        return;
    }
    let diverges = matches!(
        b.stmts.last().map(|s| &s.kind),
        Some(
            StmtKind::Return(_)
                | StmtKind::Break { value: _, .. }
                | StmtKind::Continue { label: _ }
        )
    );
    if !diverges {
        let sp = b.stmts.last().map(|s| s.span).unwrap_or(span);
        b.stmts.push(Stmt {
            kind: StmtKind::Expr {
                expr: wrap_result_ok(unit_expr(sp), sp),
                semi: false,
            },
            span: sp,
        });
    }
}

/// 降级一个表达式：`raise e` → `Try(Result::Err(e))`；自动上抛调用点 → `Try(call)`。
/// `raise_fn` 表示当前是否处于带 `raise` 的函数/闭包体内（决定 return 是否包 Ok）。
fn transform_raise_expr(e: &mut Expr, raise_sites: &HashMap<LowerKey, Ty>, raise_fn: bool) {
    if let ExprKind::Raise(inner) = &mut e.kind {
        transform_raise_expr(inner, raise_sites, raise_fn);
        let span = e.span;
        let old = std::mem::replace(e, Expr::new(ExprKind::Tuple(Vec::new()), span));
        let ExprKind::Raise(inner) = old.kind else {
            unreachable!()
        };
        let err_call = result_ctor("Err", *inner, span);
        *e = Expr::new(ExprKind::Try(Box::new(err_call)), span);
        return;
    }
    match &mut e.kind {
        ExprKind::Int { .. }
        | ExprKind::Float { .. }
        | ExprKind::Str(_)
        | ExprKind::Char(_)
        | ExprKind::Byte(_)
        | ExprKind::Bool(_)
        | ExprKind::Path(_)
        | ExprKind::GenericPath { .. }
        | ExprKind::SelfExpr
        | ExprKind::Dsl { .. } => {}
        ExprKind::Unary { expr, .. }
        | ExprKind::Try(expr)
        | ExprKind::Cast { expr, .. }
        | ExprKind::Group(expr)
        | ExprKind::Await { base: expr } => {
            transform_raise_expr(expr, raise_sites, raise_fn);
            if let ExprKind::Cast { ty, .. } = &mut e.kind {
                rewrite_raise_ty(ty);
            }
        }
        ExprKind::Binary { lhs, rhs, .. } => {
            transform_raise_expr(lhs, raise_sites, raise_fn);
            transform_raise_expr(rhs, raise_sites, raise_fn);
        }
        ExprKind::Index { base, index } => {
            transform_raise_expr(base, raise_sites, raise_fn);
            transform_raise_expr(index, raise_sites, raise_fn);
        }
        ExprKind::Slice { base, lo, hi, .. } => {
            transform_raise_expr(base, raise_sites, raise_fn);
            if let Some(x) = lo {
                transform_raise_expr(x, raise_sites, raise_fn);
            }
            if let Some(x) = hi {
                transform_raise_expr(x, raise_sites, raise_fn);
            }
        }
        ExprKind::Field { base, .. } => transform_raise_expr(base, raise_sites, raise_fn),
        ExprKind::OrElse { operand, block, .. } => {
            transform_raise_expr(operand, raise_sites, raise_fn);
            transform_raise_block(block, raise_sites, raise_fn, false, false);
        }
        ExprKind::Catch {
            operand,
            block,
            bind: _,
        } => {
            transform_raise_expr(operand, raise_sites, raise_fn);
            transform_raise_block(block, raise_sites, raise_fn, false, false);
        }
        ExprKind::Tuple(xs) | ExprKind::Array(xs) => {
            for x in xs.iter_mut() {
                transform_raise_expr(x, raise_sites, raise_fn);
            }
        }
        ExprKind::ArrayRepeat { elem, count } => {
            transform_raise_expr(elem, raise_sites, raise_fn);
            transform_raise_expr(count, raise_sites, raise_fn);
        }
        ExprKind::Block(b) | ExprKind::Loop { body: b, .. } | ExprKind::TaskGroup { body: b } => {
            transform_raise_block(b, raise_sites, raise_fn, false, false)
        }
        ExprKind::If {
            cond,
            then_block,
            else_,
        } => {
            transform_raise_expr(cond, raise_sites, raise_fn);
            transform_raise_block(then_block, raise_sites, raise_fn, false, false);
            if let Some(x) = else_ {
                transform_raise_expr(x, raise_sites, raise_fn);
            }
        }
        ExprKind::Match { scrutinee, arms } => {
            transform_raise_expr(scrutinee, raise_sites, raise_fn);
            for arm in arms.iter_mut() {
                if let Some(g) = &mut arm.guard {
                    transform_raise_expr(g, raise_sites, raise_fn);
                }
                transform_raise_expr(&mut arm.body, raise_sites, raise_fn);
            }
        }
        ExprKind::Closure { params, ret, body } => {
            rewrite_params(params);
            let has_raise = fn_raise_flag(ret);
            if let Some(t) = ret {
                rewrite_raise_ty(t);
            }
            match body {
                ClosureBody::Expr(x) => {
                    transform_raise_expr(x, raise_sites, has_raise);
                    if has_raise {
                        let sp = x.span;
                        let old = std::mem::replace(&mut **x, unit_expr(sp));
                        **x = wrap_result_ok(old, sp);
                    }
                }
                ClosureBody::Block(b) => {
                    transform_raise_block(b, raise_sites, has_raise, true, has_raise)
                }
            }
        }
        ExprKind::SpawnThread { body }
        | ExprKind::Spawn { body }
        | ExprKind::SpawnBlocking { body } => transform_raise_expr(body, raise_sites, raise_fn),
        ExprKind::StructLit { fields, rest, .. } => {
            for f in fields.iter_mut() {
                if let Some(v) = &mut f.value {
                    transform_raise_expr(v, raise_sites, raise_fn);
                }
            }
            if let Some(r) = rest {
                transform_raise_expr(r, raise_sites, raise_fn);
            }
        }
        ExprKind::JsonObject(fields) => {
            for (_, v) in fields.iter_mut() {
                transform_raise_expr(v, raise_sites, raise_fn);
            }
        }
        ExprKind::Range { lo, hi, .. } => {
            if let Some(x) = lo {
                transform_raise_expr(x, raise_sites, raise_fn);
            }
            if let Some(x) = hi {
                transform_raise_expr(x, raise_sites, raise_fn);
            }
        }
        ExprKind::Call { callee, args, .. } => {
            transform_raise_expr(callee, raise_sites, raise_fn);
            for a in args.iter_mut() {
                transform_raise_expr(a, raise_sites, raise_fn);
            }
        }
        ExprKind::Raise(_) => unreachable!(),
    }
    // 自动上抛：只包「调用节点」本身。`or` 操作数的根节点已被改成 MAX span。
    if matches!(e.kind, ExprKind::Call { .. } | ExprKind::Await { .. })
        && raise_sites.contains_key(&(e.span.start, e.span.end))
    {
        let span = e.span;
        let old = std::mem::replace(e, Expr::new(ExprKind::Tuple(Vec::new()), span));
        *e = Expr::new(ExprKind::Try(Box::new(old)), span);
    }
}

fn transform_raise_block(
    b: &mut Block,
    raise_sites: &HashMap<LowerKey, Ty>,
    raise_fn: bool,
    is_fn_body: bool,
    wrap_tail: bool,
) {
    for s in b.stmts.iter_mut() {
        transform_raise_stmt(s, raise_sites, raise_fn);
    }
    if is_fn_body && wrap_tail {
        rewrite_block_tail(b, true, Span::default());
    }
}

fn transform_raise_stmt(s: &mut Stmt, raise_sites: &HashMap<LowerKey, Ty>, raise_fn: bool) {
    let span = s.span;
    match &mut s.kind {
        StmtKind::Let { ty, init, .. } => {
            if let Some(t) = ty {
                rewrite_raise_ty(t);
            }
            transform_raise_expr(init, raise_sites, raise_fn);
        }
        StmtKind::Defer(e) | StmtKind::ErrDefer(e) => {
            // `defer cleanup()` 的错误进清理报告、不从函数早退：根调用不得包 `Try`。
            let sp = e.span;
            e.span.start = usize::MAX;
            e.span.end = usize::MAX;
            transform_raise_expr(e, raise_sites, raise_fn);
            e.span = sp;
        }
        StmtKind::Assign { place, value, .. } => {
            transform_raise_expr(place, raise_sites, raise_fn);
            transform_raise_expr(value, raise_sites, raise_fn);
        }
        StmtKind::Return(e) => {
            if let Some(x) = e {
                transform_raise_expr(x, raise_sites, raise_fn);
                if raise_fn {
                    let sp = x.span;
                    let old = std::mem::replace(x, unit_expr(sp));
                    *x = wrap_result_ok(old, sp);
                }
            } else if raise_fn {
                *e = Some(wrap_result_ok(unit_expr(span), span));
            }
        }
        StmtKind::Break { value: e, .. } => {
            if let Some(x) = e {
                transform_raise_expr(x, raise_sites, raise_fn);
            }
        }
        StmtKind::Continue { label: _ } => {}
        StmtKind::While { cond, body, .. } => {
            transform_raise_expr(cond, raise_sites, raise_fn);
            transform_raise_block(body, raise_sites, raise_fn, false, false);
        }
        StmtKind::Loop { body: b, .. } => {
            transform_raise_block(b, raise_sites, raise_fn, false, false)
        }
        StmtKind::For { iter, body, .. } => {
            transform_raise_expr(iter, raise_sites, raise_fn);
            transform_raise_block(body, raise_sites, raise_fn, false, false);
        }
        StmtKind::Expr { expr, .. } => transform_raise_expr(expr, raise_sites, raise_fn),
    }
}

fn lower_raise_fn(
    f: &mut FnDecl,
    raise_sites: &HashMap<LowerKey, Ty>,
    overrides: &HashMap<String, HashMap<LowerKey, Ty>>,
) {
    let sites = overrides.get(&f.name).unwrap_or(raise_sites);
    let has_raise = fn_raise_flag(&f.ret);
    rewrite_params(&mut f.params);
    if let Some(t) = &mut f.ret {
        rewrite_raise_ty(t);
    }
    if let Some(b) = &mut f.body {
        transform_raise_block(b, sites, has_raise, true, has_raise);
    }
}

fn lower_raise_sig(
    sig: &mut FnSig,
    raise_sites: &HashMap<LowerKey, Ty>,
    overrides: &HashMap<String, HashMap<LowerKey, Ty>>,
) {
    let sites = overrides.get(&sig.name).unwrap_or(raise_sites);
    let has_raise = fn_raise_flag(&sig.ret);
    rewrite_params(&mut sig.params);
    if let Some(t) = &mut sig.ret {
        rewrite_raise_ty(t);
    }
    if let Some(b) = &mut sig.body {
        transform_raise_block(b, sites, has_raise, true, has_raise);
    }
}

fn lower_raise_model_impl(
    prog: &mut Program,
    raise_sites: &HashMap<LowerKey, Ty>,
    overrides: &HashMap<String, HashMap<LowerKey, Ty>>,
) {
    for item in &mut prog.items {
        lower_raise_item(item, raise_sites, overrides);
    }
}

/// 按调用点解析出的 α 把 `raise?` 声明克隆成具体实例。
/// `effect = None` → 纯实例（所有 `raise?` 折叠为纯类型）；
/// `Some(E)` → `T raise E` 实例（`raise?` 替换成 `raise E`）。
pub(crate) fn resolve_poly_ast_ty_pub(t: &mut Type, effect: &Option<Ty>) {
    resolve_poly_ast_ty(t, effect);
}

fn resolve_poly_ast_ty(t: &mut Type, effect: &Option<Ty>) {
    match t {
        Type::Raise { base, err } => {
            if matches!(err, RaiseAnn::Poly) {
                resolve_poly_ast_ty(base, effect);
                match effect {
                    None => {
                        let b = std::mem::replace(&mut **base, Type::Never);
                        *t = b;
                    }
                    Some(et) => {
                        if let Some(ast) = crate::sema::ty_to_ast(et) {
                            *err = RaiseAnn::Concrete(Box::new(ast));
                        }
                    }
                }
                return;
            }
            if let RaiseAnn::Concrete(e) = err {
                resolve_poly_ast_ty(base, effect);
                resolve_poly_ast_ty(e, effect);
            }
        }
        Type::Path { args, .. } => {
            for a in args.iter_mut() {
                resolve_poly_ast_ty(a, effect);
            }
        }
        Type::Ref { inner, .. } => resolve_poly_ast_ty(inner, effect),
        Type::Array { elem, .. } => resolve_poly_ast_ty(elem, effect),
        Type::Slice(inner) => resolve_poly_ast_ty(inner, effect),
        Type::Tuple(ts) => {
            for x in ts.iter_mut() {
                resolve_poly_ast_ty(x, effect);
            }
        }
        Type::Fn { params, ret, .. } => {
            for p in params.iter_mut() {
                resolve_poly_ast_ty(p, effect);
            }
            if let Some(r) = ret {
                resolve_poly_ast_ty(r, effect);
            }
        }
        Type::Dyn(parts) => {
            for part in parts.iter_mut() {
                for a in part.args.iter_mut() {
                    resolve_poly_ast_ty(a, effect);
                }
                for (_, bt) in part.bindings.iter_mut() {
                    resolve_poly_ast_ty(bt, effect);
                }
            }
        }
        Type::Never => {}
    }
}

/// 非泛型函数类型别名 → 定义体。`raise?` 别名在 sema 侧允许出现在函数形参回调与
/// 结构体字段里；lower 阶段需要看穿别名才能识别/克隆多态声明与具体化字段。
pub(crate) type PolyAliasMap = HashMap<String, Type>;

fn lookup_poly_alias<'a>(aliases: &'a PolyAliasMap, path: &[String]) -> Option<&'a Type> {
    if path.is_empty() {
        return None;
    }
    aliases
        .get(&path.join("::"))
        .or_else(|| path.last().and_then(|n| aliases.get(n)))
}

/// 把 `raise?` 函数类型别名在类型 AST 里就地展开（只在 sema 白名单允许的槽位调用）。
pub(crate) fn expand_poly_alias_ty(t: &mut Type, aliases: &PolyAliasMap) {
    fn go(t: &mut Type, aliases: &PolyAliasMap, depth: usize) {
        if depth > 16 {
            return;
        }
        match t {
            Type::Path { path, args } => {
                if args.is_empty()
                    && let Some(body) = lookup_poly_alias(aliases, path)
                {
                    let mut rep = body.clone();
                    go(&mut rep, aliases, depth + 1);
                    *t = rep;
                    return;
                }
                for a in args.iter_mut() {
                    go(a, aliases, depth + 1);
                }
            }
            Type::Raise { base, err } => {
                go(base, aliases, depth + 1);
                if let RaiseAnn::Concrete(e) = err {
                    go(e, aliases, depth + 1);
                }
            }
            Type::Ref { inner, .. } => go(inner, aliases, depth + 1),
            Type::Array { elem, .. } => go(elem, aliases, depth + 1),
            Type::Slice(inner) => go(inner, aliases, depth + 1),
            Type::Tuple(ts) => {
                for x in ts.iter_mut() {
                    go(x, aliases, depth + 1);
                }
            }
            Type::Fn { params, ret, .. } => {
                for p in params.iter_mut() {
                    go(p, aliases, depth + 1);
                }
                if let Some(r) = ret {
                    go(r, aliases, depth + 1);
                }
            }
            Type::Dyn(parts) => {
                for part in parts.iter_mut() {
                    for a in part.args.iter_mut() {
                        go(a, aliases, depth + 1);
                    }
                    for (_, bt) in part.bindings.iter_mut() {
                        go(bt, aliases, depth + 1);
                    }
                }
            }
            Type::Never => {}
        }
    }
    go(t, aliases, 0)
}

fn ty_has_poly_with_aliases(t: &Type, aliases: &PolyAliasMap, depth: usize) -> bool {
    if depth > 16 {
        return false;
    }
    match t {
        Type::Raise { base, err } => {
            matches!(err, RaiseAnn::Poly)
                || ty_has_poly_with_aliases(base, aliases, depth + 1)
                || matches!(err, RaiseAnn::Concrete(e) if ty_has_poly_with_aliases(e, aliases, depth + 1))
        }
        Type::Path { path, args } => {
            if args.is_empty()
                && let Some(body) = lookup_poly_alias(aliases, path)
            {
                return ty_has_poly_with_aliases(body, aliases, depth + 1);
            }
            args.iter()
                .any(|a| ty_has_poly_with_aliases(a, aliases, depth + 1))
        }
        Type::Ref { inner, .. } => ty_has_poly_with_aliases(inner, aliases, depth + 1),
        Type::Array { elem, .. } => ty_has_poly_with_aliases(elem, aliases, depth + 1),
        Type::Slice(inner) => ty_has_poly_with_aliases(inner, aliases, depth + 1),
        Type::Tuple(ts) => ts
            .iter()
            .any(|x| ty_has_poly_with_aliases(x, aliases, depth + 1)),
        Type::Fn { params, ret, .. } => {
            params
                .iter()
                .any(|p| ty_has_poly_with_aliases(p, aliases, depth + 1))
                || ret
                    .as_ref()
                    .is_some_and(|r| ty_has_poly_with_aliases(r, aliases, depth + 1))
        }
        Type::Dyn(parts) => parts.iter().any(|p| {
            p.args
                .iter()
                .any(|a| ty_has_poly_with_aliases(a, aliases, depth + 1))
                || p.bindings
                    .iter()
                    .any(|(_, bt)| ty_has_poly_with_aliases(bt, aliases, depth + 1))
        }),
        Type::Never => false,
    }
}

fn decl_has_poly(f: &FnDecl, aliases: &PolyAliasMap) -> bool {
    f.ret
        .as_ref()
        .is_some_and(|t| ty_has_poly_with_aliases(t, aliases, 0))
        || f.params.iter().any(|p| {
            p.ty.as_ref()
                .is_some_and(|t| ty_has_poly_with_aliases(t, aliases, 0))
        })
}

#[derive(Clone)]
enum ClonePlace {
    Root,
    Impl((usize, usize)),
    Struct((usize, usize)),
    Mod((usize, usize)),
}

pub struct PendingClone {
    place: ClonePlace,
    decl: FnDecl,
    sites: HashMap<LowerKey, Ty>,
}

/// lower 阶段的多态实例化产物：调用点改名 + 待插入克隆 + 每个克隆的 raise_sites。
pub struct PolyPlan {
    pending: Vec<PendingClone>,
    overrides: HashMap<String, HashMap<LowerKey, Ty>>,
}

fn effect_key(eff: &Option<Ty>) -> String {
    match eff {
        None => "pure".to_string(),
        Some(t) => format!("raise:{}", t.render()),
    }
}

fn clone_fn_decl(
    orig: &FnDecl,
    name: String,
    effect: &Option<Ty>,
    aliases: &PolyAliasMap,
) -> FnDecl {
    let mut d = orig.clone();
    d.name = name;
    if let Some(t) = &mut d.ret {
        expand_poly_alias_ty(t, aliases);
        resolve_poly_ast_ty(t, effect);
    }
    for p in d.params.iter_mut() {
        if let Some(t) = &mut p.ty {
            expand_poly_alias_ty(t, aliases);
            resolve_poly_ast_ty(t, effect);
        }
    }
    d
}

fn resolve_poly_ast_ty_opt(t: &mut Option<Type>, effect: &Option<Ty>) {
    if let Some(x) = t {
        resolve_poly_ast_ty(x, effect);
    }
}

fn rewrite_callee_name(callee: &mut Expr, name: &str) {
    match &mut callee.kind {
        ExprKind::Path(p) => {
            if let Some(last) = p.last_mut() {
                *last = name.to_string();
            }
        }
        ExprKind::GenericPath { path, .. } => {
            if let Some(last) = path.last_mut() {
                *last = name.to_string();
            }
        }
        ExprKind::Field { name: n, .. } => {
            *n = name.to_string();
        }
        _ => {}
    }
}

fn rewrite_poly_calls_in_expr(
    e: &mut Expr,
    poly_calls: &HashMap<LowerKey, PolyCall>,
    names: &HashMap<((usize, usize), String), String>,
) {
    if let ExprKind::Call { callee, .. } = &mut e.kind {
        let key = (e.span.start, e.span.end);
        if let Some(call) = poly_calls.get(&key) {
            let ek = effect_key(&call.effect);
            if let Some(new_name) = names.get(&(call.decl_key, ek)) {
                rewrite_callee_name(callee, new_name);
            }
        }
    }
    visit_expr_mut(e, &mut |ex| {
        if let ExprKind::Call { callee, .. } = &mut ex.kind {
            let key = (ex.span.start, ex.span.end);
            if let Some(call) = poly_calls.get(&key) {
                let ek = effect_key(&call.effect);
                if let Some(new_name) = names.get(&(call.decl_key, ek)) {
                    rewrite_callee_name(callee, new_name);
                }
            }
        }
    });
}

fn rewrite_poly_calls_in_block(
    b: &mut Block,
    poly_calls: &HashMap<LowerKey, PolyCall>,
    names: &HashMap<((usize, usize), String), String>,
) {
    for s in b.stmts.iter_mut() {
        match &mut s.kind {
            StmtKind::Let { init, .. } => rewrite_poly_calls_in_expr(init, poly_calls, names),
            StmtKind::Defer(e) | StmtKind::ErrDefer(e) => {
                rewrite_poly_calls_in_expr(e, poly_calls, names)
            }
            StmtKind::Assign { place, value, .. } => {
                rewrite_poly_calls_in_expr(place, poly_calls, names);
                rewrite_poly_calls_in_expr(value, poly_calls, names);
            }
            StmtKind::Return(e) | StmtKind::Break { value: e, .. } => {
                if let Some(e) = e {
                    rewrite_poly_calls_in_expr(e, poly_calls, names);
                }
            }
            StmtKind::Expr { expr, .. } => rewrite_poly_calls_in_expr(expr, poly_calls, names),
            StmtKind::While { cond, body, .. } => {
                rewrite_poly_calls_in_expr(cond, poly_calls, names);
                rewrite_poly_calls_in_block(body, poly_calls, names);
            }
            StmtKind::Loop { body: b, .. } => rewrite_poly_calls_in_block(b, poly_calls, names),
            StmtKind::For { iter, body, .. } => {
                rewrite_poly_calls_in_expr(iter, poly_calls, names);
                rewrite_poly_calls_in_block(body, poly_calls, names);
            }
            StmtKind::Continue { label: _ } => {}
        }
    }
}

fn rewrite_poly_calls_in_fn(
    f: &mut FnDecl,
    poly_calls: &HashMap<LowerKey, PolyCall>,
    names: &HashMap<((usize, usize), String), String>,
) {
    if let Some(b) = &mut f.body {
        rewrite_poly_calls_in_block(b, poly_calls, names);
    }
}

fn rewrite_poly_calls_in_items(
    items: &mut Vec<Item>,
    poly_calls: &HashMap<LowerKey, PolyCall>,
    names: &HashMap<((usize, usize), String), String>,
) {
    for it in items.iter_mut() {
        match it {
            Item::Fn(f) => rewrite_poly_calls_in_fn(f, poly_calls, names),
            Item::Struct(s) => {
                for m in &mut s.methods {
                    rewrite_poly_calls_in_fn(m, poly_calls, names);
                }
            }
            Item::Impl(i) => {
                for m in &mut i.methods {
                    rewrite_poly_calls_in_fn(m, poly_calls, names);
                }
            }
            Item::Mod(m) => {
                if let Some(items) = &mut m.items {
                    rewrite_poly_calls_in_items(items, poly_calls, names);
                }
            }
            _ => {}
        }
    }
}

/// 收集声明、生成克隆计划、改写调用点、从原 AST 移除 `raise?` 原声明。
/// 必须在 `lower_calls` 之前调用（`or` 展开会把操作数 span 改成合成值）。
pub fn prepare_poly(
    prog: &mut Program,
    poly_calls: &HashMap<LowerKey, PolyCall>,
    poly_invokes: &HashMap<(usize, usize), HashSet<LowerKey>>,
    raise_sites: &HashMap<LowerKey, Ty>,
    poly_aliases: &PolyAliasMap,
) -> PolyPlan {
    fn scan_items(
        items: &[Item],
        place: ClonePlace,
        out: &mut Vec<((usize, usize), String, FnDecl, ClonePlace)>,
        poly_aliases: &PolyAliasMap,
    ) {
        for it in items {
            match it {
                Item::Fn(f) if decl_has_poly(f, poly_aliases) => {
                    out.push((
                        (f.span.start, f.span.end),
                        f.name.clone(),
                        f.clone(),
                        place.clone(),
                    ));
                }
                Item::Struct(s) => {
                    for m in &s.methods {
                        if decl_has_poly(m, poly_aliases) {
                            out.push((
                                (m.span.start, m.span.end),
                                m.name.clone(),
                                m.clone(),
                                ClonePlace::Struct((s.span.start, s.span.end)),
                            ));
                        }
                    }
                }
                Item::Impl(i) => {
                    for m in &i.methods {
                        if decl_has_poly(m, poly_aliases) {
                            out.push((
                                (m.span.start, m.span.end),
                                m.name.clone(),
                                m.clone(),
                                ClonePlace::Impl((i.span.start, i.span.end)),
                            ));
                        }
                    }
                }
                Item::Mod(m) => {
                    if let Some(items) = &m.items {
                        scan_items(
                            items,
                            ClonePlace::Mod((m.span.start, m.span.end)),
                            out,
                            poly_aliases,
                        );
                    }
                }
                _ => {}
            }
        }
    }
    let mut found = Vec::new();
    scan_items(&prog.items, ClonePlace::Root, &mut found, poly_aliases);
    let decl_map: HashMap<(usize, usize), (String, FnDecl, ClonePlace)> = found
        .into_iter()
        .map(|(k, n, f, p)| (k, (n, f, p)))
        .collect();

    let mut names: HashMap<((usize, usize), String), String> = HashMap::new();
    let mut pending: Vec<PendingClone> = Vec::new();
    let mut overrides: HashMap<String, HashMap<LowerKey, Ty>> = HashMap::new();
    let mut counter = 0usize;
    for call in poly_calls.values() {
        let Some((orig_name, orig_decl, place)) = decl_map.get(&call.decl_key) else {
            continue;
        };
        let ek = effect_key(&call.effect);
        if names.contains_key(&(call.decl_key, ek.clone())) {
            continue;
        }
        // 合法标识符且全局唯一
        let cname = format!("{orig_name}__lxpoly_{counter}");
        counter += 1;
        names.insert((call.decl_key, ek), cname.clone());
        let sites = match &call.effect {
            None => HashMap::new(),
            Some(_) => {
                let mut m = raise_sites.clone();
                if let Some(inv) = poly_invokes.get(&call.decl_key) {
                    for k in inv {
                        m.insert(*k, Ty::Unit);
                    }
                }
                m
            }
        };
        let decl = clone_fn_decl(orig_decl, cname.clone(), &call.effect, poly_aliases);
        pending.push(PendingClone {
            place: place.clone(),
            decl,
            sites: sites.clone(),
        });
        overrides.insert(cname, sites);
    }
    // 调用点改名
    rewrite_poly_calls_in_items(&mut prog.items, poly_calls, &names);
    // 移除原多态声明（所有 clone 已生成；未调用的也移除，避免 codegen 遇到 raise?）
    remove_poly_decls(&mut prog.items, poly_aliases);
    PolyPlan { pending, overrides }
}

fn remove_poly_decls(items: &mut Vec<Item>, aliases: &PolyAliasMap) {
    let mut out = Vec::with_capacity(items.len());
    for mut it in items.drain(..) {
        match &mut it {
            Item::Fn(f) if decl_has_poly(f, aliases) => {}
            Item::Struct(s) => {
                s.methods.retain(|m| !decl_has_poly(m, aliases));
                out.push(it);
            }
            Item::Impl(i) => {
                i.methods.retain(|m| !decl_has_poly(m, aliases));
                out.push(it);
            }
            Item::Mod(m) => {
                if let Some(inner) = &mut m.items {
                    remove_poly_decls(inner, aliases);
                }
                out.push(it);
            }
            _ => out.push(it),
        }
    }
    *items = out;
}

fn insert_pending_clones(items: &mut Vec<Item>, pending: &mut Vec<PendingClone>) {
    let mut root = Vec::new();
    for i in 0..pending.len() {
        match &pending[i].place {
            ClonePlace::Root => root.push(i),
            _ => {}
        }
    }
    // 逆序插到根末尾（顺序不敏感）
    for idx in root.into_iter().rev() {
        let p = pending.swap_remove(idx);
        items.push(Item::Fn(p.decl));
    }
    // 原来的索引因 swap_remove 变了，重新按 place 扫描处理嵌套容器
    let mut remaining = std::mem::take(pending);
    fn place_into(items: &mut Vec<Item>, p: PendingClone) -> bool {
        match p.place {
            ClonePlace::Impl(key) => {
                for it in items.iter_mut() {
                    match it {
                        Item::Impl(i) if (i.span.start, i.span.end) == key => {
                            i.methods.push(p.decl);
                            return true;
                        }
                        Item::Mod(m) => {
                            if let Some(inner) = &mut m.items {
                                if place_into(
                                    inner,
                                    PendingClone {
                                        place: p.place.clone(),
                                        decl: p.decl.clone(),
                                        sites: p.sites.clone(),
                                    },
                                ) {
                                    return true;
                                }
                            }
                        }
                        _ => {}
                    }
                }
                false
            }
            ClonePlace::Struct(key) => {
                for it in items.iter_mut() {
                    match it {
                        Item::Struct(s) if (s.span.start, s.span.end) == key => {
                            s.methods.push(p.decl);
                            return true;
                        }
                        Item::Mod(m) => {
                            if let Some(inner) = &mut m.items {
                                if place_into(
                                    inner,
                                    PendingClone {
                                        place: p.place.clone(),
                                        decl: p.decl.clone(),
                                        sites: p.sites.clone(),
                                    },
                                ) {
                                    return true;
                                }
                            }
                        }
                        _ => {}
                    }
                }
                false
            }
            ClonePlace::Mod(key) => {
                for it in items.iter_mut() {
                    if let Item::Mod(m) = it
                        && (m.span.start, m.span.end) == key
                        && let Some(inner) = &mut m.items
                    {
                        inner.push(Item::Fn(p.decl));
                        return true;
                    }
                }
                false
            }
            ClonePlace::Root => {
                items.push(Item::Fn(p.decl));
                true
            }
        }
    }
    for p in remaining.drain(..) {
        let _ = place_into(items, p);
    }
    shared_clone_insert_tail(items);
}

fn shared_clone_insert_tail(_items: &mut Vec<Item>) {}

fn apply_poly_closures_expr(e: &mut Expr, poly_closures: &HashMap<(usize, usize), PolyClosure>) {
    visit_expr_mut(e, &mut |ex| {
        if let ExprKind::Closure { ret, .. } = &mut ex.kind {
            let key = (ex.span.start, ex.span.end);
            if let Some(c) = poly_closures.get(&key)
                && !matches!(
                    ret,
                    Some(Type::Raise {
                        err: RaiseAnn::Concrete(_),
                        ..
                    })
                )
                && let (Some(base), Some(err)) = (
                    crate::sema::ty_to_ast(&c.base),
                    crate::sema::ty_to_ast(&c.err),
                )
            {
                *ret = Some(Type::Raise {
                    base: Box::new(base),
                    err: RaiseAnn::Concrete(Box::new(err)),
                });
            }
        }
    });
}

fn apply_closure_param_types_expr(
    e: &mut Expr,
    closure_param_types: &HashMap<(usize, usize), Vec<Option<Type>>>,
) {
    visit_expr_mut(e, &mut |ex| {
        if let ExprKind::Closure { params, .. } = &mut ex.kind {
            let key = (ex.span.start, ex.span.end);
            if let Some(anns) = closure_param_types.get(&key) {
                for (p, ann) in params.iter_mut().zip(anns.iter()) {
                    if p.ty.is_none()
                        && let Some(t) = ann
                    {
                        p.ty = Some(t.clone());
                    }
                }
            }
        }
    });
}

fn apply_closure_param_types_block(
    b: &mut Block,
    closure_param_types: &HashMap<(usize, usize), Vec<Option<Type>>>,
) {
    for s in b.stmts.iter_mut() {
        match &mut s.kind {
            StmtKind::Let { init, .. } => apply_closure_param_types_expr(init, closure_param_types),
            StmtKind::Defer(e) | StmtKind::ErrDefer(e) => {
                apply_closure_param_types_expr(e, closure_param_types)
            }
            StmtKind::Assign { place, value, .. } => {
                apply_closure_param_types_expr(place, closure_param_types);
                apply_closure_param_types_expr(value, closure_param_types);
            }
            StmtKind::Return(e) | StmtKind::Break { value: e, .. } => {
                if let Some(e) = e {
                    apply_closure_param_types_expr(e, closure_param_types);
                }
            }
            StmtKind::Expr { expr, .. } => {
                apply_closure_param_types_expr(expr, closure_param_types)
            }
            StmtKind::While { cond, body, .. } => {
                apply_closure_param_types_expr(cond, closure_param_types);
                apply_closure_param_types_block(body, closure_param_types);
            }
            StmtKind::Loop { body: b, .. } => {
                apply_closure_param_types_block(b, closure_param_types)
            }
            StmtKind::For { iter, body, .. } => {
                apply_closure_param_types_expr(iter, closure_param_types);
                apply_closure_param_types_block(body, closure_param_types);
            }
            StmtKind::Continue { label: _ } => {}
        }
    }
}

fn apply_closure_param_types_items(
    items: &mut Vec<Item>,
    closure_param_types: &HashMap<(usize, usize), Vec<Option<Type>>>,
) {
    for it in items.iter_mut() {
        match it {
            Item::Fn(f) => {
                if let Some(b) = &mut f.body {
                    apply_closure_param_types_block(b, closure_param_types);
                }
            }
            Item::Struct(s) => {
                for m in &mut s.methods {
                    if let Some(b) = &mut m.body {
                        apply_closure_param_types_block(b, closure_param_types);
                    }
                }
            }
            Item::Impl(i) => {
                for m in &mut i.methods {
                    if let Some(b) = &mut m.body {
                        apply_closure_param_types_block(b, closure_param_types);
                    }
                }
            }
            Item::Mod(m) => {
                if let Some(inner) = &mut m.items {
                    apply_closure_param_types_items(inner, closure_param_types);
                }
            }
            _ => {}
        }
    }
}

fn apply_poly_closures_block(b: &mut Block, poly_closures: &HashMap<(usize, usize), PolyClosure>) {
    for s in b.stmts.iter_mut() {
        match &mut s.kind {
            StmtKind::Let { init, .. } => apply_poly_closures_expr(init, poly_closures),
            StmtKind::Defer(e) | StmtKind::ErrDefer(e) => {
                apply_poly_closures_expr(e, poly_closures)
            }
            StmtKind::Assign { place, value, .. } => {
                apply_poly_closures_expr(place, poly_closures);
                apply_poly_closures_expr(value, poly_closures);
            }
            StmtKind::Return(e) | StmtKind::Break { value: e, .. } => {
                if let Some(e) = e {
                    apply_poly_closures_expr(e, poly_closures);
                }
            }
            StmtKind::Expr { expr, .. } => apply_poly_closures_expr(expr, poly_closures),
            StmtKind::While { cond, body, .. } => {
                apply_poly_closures_expr(cond, poly_closures);
                apply_poly_closures_block(body, poly_closures);
            }
            StmtKind::Loop { body: b, .. } => apply_poly_closures_block(b, poly_closures),
            StmtKind::For { iter, body, .. } => {
                apply_poly_closures_expr(iter, poly_closures);
                apply_poly_closures_block(body, poly_closures);
            }
            StmtKind::Continue { label: _ } => {}
        }
    }
}

fn apply_poly_closures_items(
    items: &mut Vec<Item>,
    poly_closures: &HashMap<(usize, usize), PolyClosure>,
) {
    for it in items.iter_mut() {
        match it {
            Item::Fn(f) => {
                if let Some(b) = &mut f.body {
                    apply_poly_closures_block(b, poly_closures);
                }
            }
            Item::Struct(s) => {
                for m in &mut s.methods {
                    if let Some(b) = &mut m.body {
                        apply_poly_closures_block(b, poly_closures);
                    }
                }
            }
            Item::Impl(i) => {
                for m in &mut i.methods {
                    if let Some(b) = &mut m.body {
                        apply_poly_closures_block(b, poly_closures);
                    }
                }
            }
            Item::Mod(m) => {
                if let Some(inner) = &mut m.items {
                    apply_poly_closures_items(inner, poly_closures);
                }
            }
            _ => {}
        }
    }
}

pub fn lower_raise_model(
    prog: &mut Program,
    raise_sites: &HashMap<LowerKey, Ty>,
    mut plan: PolyPlan,
    poly_closures: &HashMap<(usize, usize), PolyClosure>,
    closure_param_types: &HashMap<(usize, usize), Vec<Option<Type>>>,
) {
    insert_pending_clones(&mut prog.items, &mut plan.pending);
    apply_closure_param_types_items(&mut prog.items, closure_param_types);
    apply_poly_closures_items(&mut prog.items, poly_closures);
    lower_raise_model_impl(prog, raise_sites, &plan.overrides);
}

fn lower_raise_item(
    item: &mut Item,
    raise_sites: &HashMap<LowerKey, Ty>,
    overrides: &HashMap<String, HashMap<LowerKey, Ty>>,
) {
    match item {
        Item::Fn(f) => lower_raise_fn(f, raise_sites, overrides),
        Item::Struct(s) => {
            for field in &mut s.fields {
                rewrite_raise_ty(&mut field.ty);
            }
            for m in &mut s.methods {
                lower_raise_fn(m, raise_sites, overrides);
            }
        }
        Item::Enum(e) => {
            for v in &mut e.variants {
                match &mut v.fields {
                    VariantFields::Unit => {}
                    VariantFields::Tuple(ts) => {
                        for t in ts.iter_mut() {
                            rewrite_raise_ty(t);
                        }
                    }
                    VariantFields::Struct(fs) => {
                        for f in fs.iter_mut() {
                            rewrite_raise_ty(&mut f.ty);
                        }
                    }
                }
            }
        }
        Item::Trait(t) => {
            for m in &mut t.methods {
                lower_raise_sig(m, raise_sites, overrides);
            }
        }
        Item::Impl(i) => {
            for m in &mut i.methods {
                lower_raise_fn(m, raise_sites, overrides);
            }
            for a in &mut i.assocs {
                rewrite_raise_ty(&mut a.ty);
            }
        }
        Item::Mod(m) => {
            if let Some(items) = &mut m.items {
                for it in items.iter_mut() {
                    lower_raise_item(it, raise_sites, overrides);
                }
            }
        }
        Item::Const(c) => {
            rewrite_raise_ty(&mut c.ty);
            transform_raise_expr(&mut c.value, raise_sites, false);
        }
        Item::GlobalLet(g) => {
            if let Some(t) = &mut g.ty {
                rewrite_raise_ty(t);
            }
            transform_raise_expr(&mut g.value, raise_sites, false);
        }
        Item::TypeAlias(a) => rewrite_raise_ty(&mut a.ty),
        Item::Use(_) | Item::ExternType(_) => {}
    }
}

/// 表达式树的只读前序遍历：同时回调「每个表达式」与「每条语句」。
///
/// sema 用它做 P3 的默认值扫描——既要找 `Path` 引用，也要在嵌套块里找
/// `return` / `defer` 这类不允许出现的语句。
pub fn walk_ro(e: &Expr, on_expr: &mut impl FnMut(&Expr), on_stmt: &mut impl FnMut(&Stmt)) {
    on_expr(e);
    match &e.kind {
        ExprKind::Int { .. }
        | ExprKind::Float { .. }
        | ExprKind::Str(_)
        | ExprKind::Char(_)
        | ExprKind::Byte(_)
        | ExprKind::Bool(_)
        | ExprKind::Path(_)
        | ExprKind::GenericPath { .. }
        | ExprKind::SelfExpr
        | ExprKind::Dsl { .. } => {}
        ExprKind::Unary { expr, .. }
        | ExprKind::Try(expr)
        | ExprKind::Raise(expr)
        | ExprKind::Cast { expr, .. }
        | ExprKind::Group(expr)
        | ExprKind::Await { base: expr } => walk_ro(expr, on_expr, on_stmt),
        ExprKind::Binary { lhs, rhs, .. } => {
            walk_ro(lhs, on_expr, on_stmt);
            walk_ro(rhs, on_expr, on_stmt);
        }
        ExprKind::Call { callee, args, .. } => {
            walk_ro(callee, on_expr, on_stmt);
            for a in args {
                walk_ro(a, on_expr, on_stmt);
            }
        }
        ExprKind::Index { base, index } => {
            walk_ro(base, on_expr, on_stmt);
            walk_ro(index, on_expr, on_stmt);
        }
        ExprKind::Slice { base, lo, hi, .. } => {
            walk_ro(base, on_expr, on_stmt);
            if let Some(x) = lo {
                walk_ro(x, on_expr, on_stmt);
            }
            if let Some(x) = hi {
                walk_ro(x, on_expr, on_stmt);
            }
        }
        ExprKind::Field { base, .. } => walk_ro(base, on_expr, on_stmt),
        ExprKind::OrElse { operand, block, .. } => {
            walk_ro(operand, on_expr, on_stmt);
            walk_block_ro(block, on_expr, on_stmt);
        }
        ExprKind::Catch { operand, block, .. } => {
            walk_ro(operand, on_expr, on_stmt);
            walk_block_ro(block, on_expr, on_stmt);
        }
        ExprKind::Tuple(xs) | ExprKind::Array(xs) => {
            for x in xs {
                walk_ro(x, on_expr, on_stmt);
            }
        }
        ExprKind::ArrayRepeat { elem, count } => {
            walk_ro(elem, on_expr, on_stmt);
            walk_ro(count, on_expr, on_stmt);
        }
        ExprKind::Block(b) | ExprKind::Loop { body: b, .. } | ExprKind::TaskGroup { body: b } => {
            walk_block_ro(b, on_expr, on_stmt)
        }
        ExprKind::If {
            cond,
            then_block,
            else_,
        } => {
            walk_ro(cond, on_expr, on_stmt);
            walk_block_ro(then_block, on_expr, on_stmt);
            if let Some(x) = else_ {
                walk_ro(x, on_expr, on_stmt);
            }
        }
        ExprKind::Match { scrutinee, arms } => {
            walk_ro(scrutinee, on_expr, on_stmt);
            for arm in arms {
                if let Some(g) = &arm.guard {
                    walk_ro(g, on_expr, on_stmt);
                }
                walk_ro(&arm.body, on_expr, on_stmt);
            }
        }
        ExprKind::Closure { params, body, .. } => {
            for p in params {
                if let Some(d) = &p.default {
                    walk_ro(d, on_expr, on_stmt);
                }
            }
            match body {
                ClosureBody::Expr(x) => walk_ro(x, on_expr, on_stmt),
                ClosureBody::Block(b) => walk_block_ro(b, on_expr, on_stmt),
            }
        }
        ExprKind::SpawnThread { body }
        | ExprKind::Spawn { body }
        | ExprKind::SpawnBlocking { body } => walk_ro(body, on_expr, on_stmt),
        ExprKind::StructLit { fields, rest, .. } => {
            for fi in fields {
                if let Some(v) = &fi.value {
                    walk_ro(v, on_expr, on_stmt);
                }
            }
            if let Some(r) = rest {
                walk_ro(r, on_expr, on_stmt);
            }
        }
        ExprKind::JsonObject(fields) => {
            for (_, v) in fields {
                walk_ro(v, on_expr, on_stmt);
            }
        }
        ExprKind::Range { lo, hi, .. } => {
            if let Some(x) = lo {
                walk_ro(x, on_expr, on_stmt);
            }
            if let Some(x) = hi {
                walk_ro(x, on_expr, on_stmt);
            }
        }
    }
}

pub fn walk_block_ro(b: &Block, on_expr: &mut impl FnMut(&Expr), on_stmt: &mut impl FnMut(&Stmt)) {
    for s in &b.stmts {
        on_stmt(s);
        match &s.kind {
            StmtKind::Let { init, .. } => walk_ro(init, on_expr, on_stmt),
            StmtKind::Defer(e) | StmtKind::ErrDefer(e) => walk_ro(e, on_expr, on_stmt),
            StmtKind::Assign { place, value, .. } => {
                walk_ro(place, on_expr, on_stmt);
                walk_ro(value, on_expr, on_stmt);
            }
            StmtKind::Return(e) | StmtKind::Break { value: e, .. } => {
                if let Some(e) = e {
                    walk_ro(e, on_expr, on_stmt);
                }
            }
            StmtKind::Continue { label: _ } => {}
            StmtKind::While { cond, body, .. } => {
                walk_ro(cond, on_expr, on_stmt);
                walk_block_ro(body, on_expr, on_stmt);
            }
            StmtKind::Loop { body: b, .. } => walk_block_ro(b, on_expr, on_stmt),
            StmtKind::For { iter, body, .. } => {
                walk_ro(iter, on_expr, on_stmt);
                walk_block_ro(body, on_expr, on_stmt);
            }
            StmtKind::Expr { expr, .. } => walk_ro(expr, on_expr, on_stmt),
        }
    }
}

/// 表达式树的可变前序遍历（sema 用它把默认值里的形参引用换成承接变量）。
pub fn visit_expr_mut(e: &mut Expr, f: &mut impl FnMut(&mut Expr)) {
    f(e);
    match &mut e.kind {
        ExprKind::Int { .. }
        | ExprKind::Float { .. }
        | ExprKind::Str(_)
        | ExprKind::Char(_)
        | ExprKind::Byte(_)
        | ExprKind::Bool(_)
        | ExprKind::Path(_)
        | ExprKind::GenericPath { .. }
        | ExprKind::SelfExpr
        | ExprKind::Dsl { .. } => {}
        ExprKind::Unary { expr, .. }
        | ExprKind::Try(expr)
        | ExprKind::Raise(expr)
        | ExprKind::Cast { expr, .. }
        | ExprKind::Group(expr)
        | ExprKind::Await { base: expr } => visit_expr_mut(expr, f),
        ExprKind::Binary { lhs, rhs, .. } => {
            visit_expr_mut(lhs, f);
            visit_expr_mut(rhs, f);
        }
        ExprKind::Call {
            callee,
            args,
            labels: _,
        } => {
            visit_expr_mut(callee, f);
            for a in args {
                visit_expr_mut(a, f);
            }
        }
        ExprKind::Index { base, index } => {
            visit_expr_mut(base, f);
            visit_expr_mut(index, f);
        }
        ExprKind::Slice { base, lo, hi, .. } => {
            visit_expr_mut(base, f);
            if let Some(x) = lo {
                visit_expr_mut(x, f);
            }
            if let Some(x) = hi {
                visit_expr_mut(x, f);
            }
        }
        ExprKind::Field { base, .. } => visit_expr_mut(base, f),
        ExprKind::OrElse { operand, block, .. } => {
            visit_expr_mut(operand, f);
            visit_block_mut(block, f);
        }
        ExprKind::Catch { operand, block, .. } => {
            visit_expr_mut(operand, f);
            visit_block_mut(block, f);
        }
        ExprKind::Tuple(xs) | ExprKind::Array(xs) => {
            for x in xs {
                visit_expr_mut(x, f);
            }
        }
        ExprKind::ArrayRepeat { elem, count } => {
            visit_expr_mut(elem, f);
            visit_expr_mut(count, f);
        }
        ExprKind::Block(b) | ExprKind::Loop { body: b, .. } | ExprKind::TaskGroup { body: b } => {
            visit_block_mut(b, f)
        }
        ExprKind::If {
            cond,
            then_block,
            else_,
        } => {
            visit_expr_mut(cond, f);
            visit_block_mut(then_block, f);
            if let Some(x) = else_ {
                visit_expr_mut(x, f);
            }
        }
        ExprKind::Match { scrutinee, arms } => {
            visit_expr_mut(scrutinee, f);
            for arm in arms {
                if let Some(g) = &mut arm.guard {
                    visit_expr_mut(g, f);
                }
                visit_expr_mut(&mut arm.body, f);
            }
        }
        ExprKind::Closure { params, body, .. } => {
            for p in params {
                if let Some(d) = &mut p.default {
                    visit_expr_mut(d, f);
                }
            }
            match body {
                ClosureBody::Expr(x) => visit_expr_mut(x, f),
                ClosureBody::Block(b) => visit_block_mut(b, f),
            }
        }
        ExprKind::SpawnThread { body }
        | ExprKind::Spawn { body }
        | ExprKind::SpawnBlocking { body } => visit_expr_mut(body, f),
        ExprKind::StructLit { fields, rest, .. } => {
            for fi in fields {
                if let Some(v) = &mut fi.value {
                    visit_expr_mut(v, f);
                }
            }
            if let Some(r) = rest {
                visit_expr_mut(r, f);
            }
        }
        ExprKind::JsonObject(fields) => {
            for (_, v) in fields {
                visit_expr_mut(v, f);
            }
        }
        ExprKind::Range { lo, hi, .. } => {
            if let Some(x) = lo {
                visit_expr_mut(x, f);
            }
            if let Some(x) = hi {
                visit_expr_mut(x, f);
            }
        }
    }
}

fn visit_block_mut(b: &mut Block, f: &mut impl FnMut(&mut Expr)) {
    for s in &mut b.stmts {
        match &mut s.kind {
            StmtKind::Let { init, .. } => visit_expr_mut(init, f),
            StmtKind::Defer(e) | StmtKind::ErrDefer(e) => visit_expr_mut(e, f),
            StmtKind::Assign { place, value, .. } => {
                visit_expr_mut(place, f);
                visit_expr_mut(value, f);
            }
            StmtKind::Return(e) | StmtKind::Break { value: e, .. } => {
                if let Some(e) = e {
                    visit_expr_mut(e, f);
                }
            }
            StmtKind::Continue { label: _ } => {}
            StmtKind::While { cond, body, .. } => {
                visit_expr_mut(cond, f);
                visit_block_mut(body, f);
            }
            StmtKind::Loop { body: b, .. } => visit_block_mut(b, f),
            StmtKind::For { iter, body, .. } => {
                visit_expr_mut(iter, f);
                visit_block_mut(body, f);
            }
            StmtKind::Expr { expr, .. } => visit_expr_mut(expr, f),
        }
    }
}

fn lower_item(
    item: &mut Item,
    table: &mut HashMap<LowerKey, Lowered>,
    let_types: &HashMap<usize, Type>,
    raise_sites: &HashMap<LowerKey, Ty>,
) {
    match item {
        Item::Fn(f) => lower_fn(f, table, let_types, raise_sites),
        Item::Struct(s) => {
            for m in &mut s.methods {
                lower_fn(m, table, let_types, raise_sites);
            }
        }
        Item::Enum(_) | Item::Use(_) | Item::ExternType(_) => {}
        Item::Trait(t) => {
            for m in &mut t.methods {
                lower_sig(m, table, let_types, raise_sites);
            }
        }
        Item::Impl(i) => {
            for m in &mut i.methods {
                lower_fn(m, table, let_types, raise_sites);
            }
            for a in &mut i.assocs {
                lower_ty(&mut a.ty, table, let_types, raise_sites);
            }
        }
        Item::Mod(m) => {
            if let Some(items) = &mut m.items {
                for it in items {
                    lower_item(it, table, let_types, raise_sites);
                }
            }
        }
        Item::Const(c) => {
            lower_ty(&mut c.ty, table, let_types, raise_sites);
            lower_expr(&mut c.value, table, let_types, raise_sites);
        }
        Item::GlobalLet(g) => {
            if let Some(t) = &mut g.ty {
                lower_ty(t, table, let_types, raise_sites);
            }
            lower_expr(&mut g.value, table, let_types, raise_sites);
        }
        Item::TypeAlias(a) => lower_ty(&mut a.ty, table, let_types, raise_sites),
    }
}

fn lower_sig(
    sig: &mut FnSig,
    table: &mut HashMap<LowerKey, Lowered>,
    let_types: &HashMap<usize, Type>,
    raise_sites: &HashMap<LowerKey, Ty>,
) {
    for p in &mut sig.params {
        lower_param(p, table, let_types, raise_sites);
    }
    if let Some(b) = &mut sig.body {
        lower_block(b, table, let_types, raise_sites);
    }
}

fn lower_fn(
    f: &mut FnDecl,
    table: &mut HashMap<LowerKey, Lowered>,
    let_types: &HashMap<usize, Type>,
    raise_sites: &HashMap<LowerKey, Ty>,
) {
    for p in &mut f.params {
        lower_param(p, table, let_types, raise_sites);
    }
    if let Some(t) = &mut f.ret {
        lower_ty(t, table, let_types, raise_sites);
    }
    if let Some(b) = &mut f.body {
        lower_block(b, table, let_types, raise_sites);
    }
}

fn lower_param(
    p: &mut Param,
    table: &mut HashMap<LowerKey, Lowered>,
    let_types: &HashMap<usize, Type>,
    raise_sites: &HashMap<LowerKey, Ty>,
) {
    if let Some(t) = &mut p.ty {
        lower_ty(t, table, let_types, raise_sites);
    }
    if let Some(d) = &mut p.default {
        lower_expr(d, table, let_types, raise_sites);
    }
}

fn lower_ty(
    t: &mut Type,
    table: &mut HashMap<LowerKey, Lowered>,
    let_types: &HashMap<usize, Type>,
    raise_sites: &HashMap<LowerKey, Ty>,
) {
    match t {
        Type::Path { args, .. } => {
            for a in args {
                lower_ty(a, table, let_types, raise_sites);
            }
        }
        Type::Ref { inner, .. } => lower_ty(inner, table, let_types, raise_sites),
        Type::Array { elem, len } => {
            lower_ty(elem, table, let_types, raise_sites);
            lower_expr(len, table, let_types, raise_sites);
        }
        Type::Slice(inner) => lower_ty(inner, table, let_types, raise_sites),
        Type::Tuple(ts) => {
            for x in ts {
                lower_ty(x, table, let_types, raise_sites);
            }
        }
        Type::Fn { params, ret, .. } => {
            for x in params {
                lower_ty(x, table, let_types, raise_sites);
            }
            if let Some(r) = ret {
                lower_ty(r, table, let_types, raise_sites);
            }
        }
        Type::Dyn(parts) => {
            for part in parts {
                for a in &mut part.args {
                    lower_ty(a, table, let_types, raise_sites);
                }
                for (_, bt) in &mut part.bindings {
                    lower_ty(bt, table, let_types, raise_sites);
                }
            }
        }
        Type::Raise { base, err } => {
            lower_ty(base, table, let_types, raise_sites);
            if let RaiseAnn::Concrete(e) = err {
                lower_ty(e, table, let_types, raise_sites);
            }
        }
        Type::Never => {}
    }
}

fn lower_block(
    b: &mut Block,
    table: &mut HashMap<LowerKey, Lowered>,
    let_types: &HashMap<usize, Type>,
    raise_sites: &HashMap<LowerKey, Ty>,
) {
    for s in &mut b.stmts {
        lower_stmt(s, table, let_types, raise_sites);
    }
}

fn lower_stmt(
    s: &mut Stmt,
    table: &mut HashMap<LowerKey, Lowered>,
    let_types: &HashMap<usize, Type>,
    raise_sites: &HashMap<LowerKey, Ty>,
) {
    // 泛型函数作值且调用点已反推类型：把合成的 `fn(...)` 标注补到 `let` 上。
    if let Some(t) = let_types.get(&s.span.start) {
        if let StmtKind::Let { ty, .. } = &mut s.kind {
            // 局部 `raise?` 注解具体化后要覆盖原标注；泛型函数值仍是补空标注。
            if ty.is_none() || ty.as_ref().is_some_and(type_has_poly_ast_lower) {
                *ty = Some(t.clone());
            }
        }
    }
    match &mut s.kind {
        StmtKind::Let { pat, ty, init, .. } => {
            lower_pat(pat, table, let_types, raise_sites);
            if let Some(t) = ty {
                lower_ty(t, table, let_types, raise_sites);
            }
            lower_expr(init, table, let_types, raise_sites);
        }
        StmtKind::Defer(e) | StmtKind::ErrDefer(e) => lower_expr(e, table, let_types, raise_sites),
        StmtKind::Assign { place, value, .. } => {
            lower_expr(place, table, let_types, raise_sites);
            lower_expr(value, table, let_types, raise_sites);
        }
        StmtKind::Return(e) | StmtKind::Break { value: e, .. } => {
            if let Some(e) = e {
                lower_expr(e, table, let_types, raise_sites);
            }
        }
        StmtKind::Continue { label: _ } => {}
        StmtKind::While { cond, body, .. } => {
            lower_expr(cond, table, let_types, raise_sites);
            lower_block(body, table, let_types, raise_sites);
        }
        StmtKind::Loop { body: b, .. } => lower_block(b, table, let_types, raise_sites),
        StmtKind::For {
            pat,
            index_pat,
            iter,
            body,
            label: _,
        } => {
            lower_pat(pat, table, let_types, raise_sites);
            if let Some(p) = index_pat {
                lower_pat(p, table, let_types, raise_sites);
            }
            lower_expr(iter, table, let_types, raise_sites);
            lower_block(body, table, let_types, raise_sites);
        }
        StmtKind::Expr { expr, .. } => lower_expr(expr, table, let_types, raise_sites),
    }
}

fn lower_pat(
    p: &mut Pat,
    table: &mut HashMap<LowerKey, Lowered>,
    let_types: &HashMap<usize, Type>,
    raise_sites: &HashMap<LowerKey, Ty>,
) {
    match p {
        Pat::Literal(e) => lower_expr(e, table, let_types, raise_sites),
        Pat::Range { lo, hi, .. } => {
            if let Some(x) = lo {
                lower_expr(x, table, let_types, raise_sites);
            }
            if let Some(x) = hi {
                lower_expr(x, table, let_types, raise_sites);
            }
        }
        Pat::Tuple(ps) | Pat::Or(ps) => {
            for x in ps {
                lower_pat(x, table, let_types, raise_sites);
            }
        }
        Pat::Array { items, .. } => {
            for x in items {
                lower_pat(x, table, let_types, raise_sites);
            }
        }
        Pat::Variant { fields, .. } => {
            if let Some(ps) = fields {
                for x in ps {
                    lower_pat(x, table, let_types, raise_sites);
                }
            }
        }
        Pat::Struct { fields, .. } => {
            for (_, x) in fields {
                lower_pat(x, table, let_types, raise_sites);
            }
        }
        Pat::JsonObject { fields, .. } => {
            for (_, _, x) in fields {
                lower_pat(x, table, let_types, raise_sites);
            }
        }
        Pat::As { pat, .. } => lower_pat(pat, table, let_types, raise_sites),
        Pat::With { pat, defaults } => {
            lower_pat(pat, table, let_types, raise_sites);
            for (_, e, _) in defaults {
                lower_expr(e, table, let_types, raise_sites);
            }
        }
        Pat::Wild | Pat::Binding(..) => {}
    }
}

fn lower_expr(
    e: &mut Expr,
    table: &mut HashMap<LowerKey, Lowered>,
    let_types: &HashMap<usize, Type>,
    raise_sites: &HashMap<LowerKey, Ty>,
) {
    // 左结合二元链（`x + x + ...`）会叠出很深的 AST；用显式工作栈按前序
    // （先左后右）走 Binary 节点，避免递归 `lower_expr` 在 1MB 工作线程栈上
    // 溢出。非 Binary 节点仍复用 lower_expr_node，保持原有语义与遍历顺序。
    let mut stack: Vec<&mut Expr> = vec![e];
    while let Some(cur) = stack.pop() {
        if matches!(cur.kind, ExprKind::Binary { .. })
            && !is_lifted(table, (cur.span.start, cur.span.end))
        {
            let ExprKind::Binary { lhs, rhs, .. } = &mut cur.kind else {
                unreachable!()
            };
            stack.push(rhs);
            stack.push(lhs);
        } else {
            lower_expr_node(cur, table, let_types, raise_sites);
        }
    }
}

fn route_break_fallback(fallback: &Block, span: Span) -> Expr {
    Expr::new(
        ExprKind::Block(Block {
            stmts: vec![Stmt {
                kind: StmtKind::Break {
                    label: None,
                    value: Some(Expr::new(ExprKind::Block(fallback.clone()), span)),
                },
                span,
            }],
        }),
        span,
    )
}

fn route_result_match(mut scrutinee: Expr, fallback: &Block, span: Span) -> Expr {
    let sspan = Span::default();
    scrutinee.span.start = usize::MAX;
    scrutinee.span.end = usize::MAX;
    let ok_pat = Pat::Variant {
        path: vec!["Result".to_string(), "Ok".to_string()],
        fields: Some(vec![Pat::Binding("__or_ok".into(), sspan)]),
        rest: false,
    };
    let ok_body = Expr::new(ExprKind::Path(vec!["__or_ok".into()]), span);
    let err_pat = Pat::Variant {
        path: vec!["Result".to_string(), "Err".to_string()],
        fields: Some(vec![Pat::Binding("e".into(), sspan)]),
        rest: false,
    };
    let err_body = route_break_fallback(fallback, span);
    Expr::new(
        ExprKind::Match {
            scrutinee: Box::new(scrutinee),
            arms: vec![
                MatchArm {
                    pat: ok_pat,
                    guard: None,
                    body: ok_body,
                    span,
                },
                MatchArm {
                    pat: err_pat,
                    guard: None,
                    body: err_body,
                    span,
                },
            ],
        },
        span,
    )
}

/// 复合 `or` 操作数的局部错误路由：递归把其中所有尚未被内部 `or` 消费的
/// 可失败调用/`.await`/`raise` 改成「失败就 `break` 到外层兜底块」。
/// 已展开的内部 `or` 根调用 span 为 `usize::MAX`，不会被再次路由；它的兜底块
/// 里继续向外冒的错误则照常路由到外层兜底块。
fn route_raise_or_expr(e: &mut Expr, fallback: &Block, raise_sites: &HashMap<LowerKey, Ty>) {
    let span = e.span;
    let key = (span.start, span.end);
    let is_fallible_call = matches!(e.kind, ExprKind::Call { .. } | ExprKind::Await { .. })
        && raise_sites.contains_key(&key);
    match &mut e.kind {
        ExprKind::Raise(inner) => {
            route_raise_or_expr(inner, fallback, raise_sites);
            let old = std::mem::replace(e, unit_expr(span));
            let ExprKind::Raise(inner) = old.kind else {
                unreachable!();
            };
            let sspan = Span::default();
            let let_stmt = Stmt {
                kind: StmtKind::Let {
                    pat: Pat::Binding("e".into(), sspan),
                    ty: None,
                    init: *inner,
                    is_mut: false,
                },
                span,
            };
            let brk = Stmt {
                kind: StmtKind::Break {
                    label: None,
                    value: Some(Expr::new(ExprKind::Block(fallback.clone()), span)),
                },
                span,
            };
            *e = Expr::new(
                ExprKind::Block(Block {
                    stmts: vec![let_stmt, brk],
                }),
                span,
            );
            return;
        }
        ExprKind::Int { .. }
        | ExprKind::Float { .. }
        | ExprKind::Str(_)
        | ExprKind::Char(_)
        | ExprKind::Byte(_)
        | ExprKind::Bool(_)
        | ExprKind::Path(_)
        | ExprKind::GenericPath { .. }
        | ExprKind::SelfExpr
        | ExprKind::Dsl { .. } => {}
        ExprKind::Unary { expr, .. }
        | ExprKind::Try(expr)
        | ExprKind::Cast { expr, .. }
        | ExprKind::Group(expr) => route_raise_or_expr(expr, fallback, raise_sites),
        ExprKind::Await { base } => route_raise_or_expr(base, fallback, raise_sites),
        ExprKind::Binary { lhs, rhs, .. } => {
            route_raise_or_expr(lhs, fallback, raise_sites);
            route_raise_or_expr(rhs, fallback, raise_sites);
        }
        ExprKind::Index { base, index } => {
            route_raise_or_expr(base, fallback, raise_sites);
            route_raise_or_expr(index, fallback, raise_sites);
        }
        ExprKind::Slice { base, lo, hi, .. } => {
            route_raise_or_expr(base, fallback, raise_sites);
            if let Some(x) = lo {
                route_raise_or_expr(x, fallback, raise_sites);
            }
            if let Some(x) = hi {
                route_raise_or_expr(x, fallback, raise_sites);
            }
        }
        ExprKind::Field { base, .. } => route_raise_or_expr(base, fallback, raise_sites),
        ExprKind::Call { callee, args, .. } => {
            route_raise_or_expr(callee, fallback, raise_sites);
            for a in args.iter_mut() {
                route_raise_or_expr(a, fallback, raise_sites);
            }
        }
        ExprKind::OrElse { operand, block, .. } => {
            route_raise_or_expr(operand, fallback, raise_sites);
            route_raise_or_block(block, fallback, raise_sites);
        }
        ExprKind::Catch { operand, block, .. } => {
            route_raise_or_expr(operand, fallback, raise_sites);
            route_raise_or_block(block, fallback, raise_sites);
        }
        ExprKind::Tuple(xs) | ExprKind::Array(xs) => {
            for x in xs.iter_mut() {
                route_raise_or_expr(x, fallback, raise_sites);
            }
        }
        ExprKind::ArrayRepeat { elem, count } => {
            route_raise_or_expr(elem, fallback, raise_sites);
            route_raise_or_expr(count, fallback, raise_sites);
        }
        ExprKind::Block(b) | ExprKind::Loop { body: b, .. } | ExprKind::TaskGroup { body: b } => {
            route_raise_or_block(b, fallback, raise_sites)
        }
        ExprKind::If {
            cond,
            then_block,
            else_,
        } => {
            route_raise_or_expr(cond, fallback, raise_sites);
            route_raise_or_block(then_block, fallback, raise_sites);
            if let Some(x) = else_ {
                route_raise_or_expr(x, fallback, raise_sites);
            }
        }
        ExprKind::Match { scrutinee, arms } => {
            route_raise_or_expr(scrutinee, fallback, raise_sites);
            for arm in arms.iter_mut() {
                if let Some(g) = &mut arm.guard {
                    route_raise_or_expr(g, fallback, raise_sites);
                }
                route_raise_or_expr(&mut arm.body, fallback, raise_sites);
            }
        }
        // 闭包/并发任务体是独立函数边界：内部 raise 由闭包自己降级，不能被
        // 外层 `or` 当成当前表达式的早退点。
        ExprKind::Closure { .. }
        | ExprKind::SpawnThread { .. }
        | ExprKind::Spawn { .. }
        | ExprKind::SpawnBlocking { .. } => {}
        ExprKind::StructLit { fields, rest, .. } => {
            for f in fields.iter_mut() {
                if let Some(v) = &mut f.value {
                    route_raise_or_expr(v, fallback, raise_sites);
                }
            }
            if let Some(r) = rest {
                route_raise_or_expr(r, fallback, raise_sites);
            }
        }
        ExprKind::JsonObject(fields) => {
            for (_, v) in fields.iter_mut() {
                route_raise_or_expr(v, fallback, raise_sites);
            }
        }
        ExprKind::Range { lo, hi, .. } => {
            if let Some(x) = lo {
                route_raise_or_expr(x, fallback, raise_sites);
            }
            if let Some(x) = hi {
                route_raise_or_expr(x, fallback, raise_sites);
            }
        }
    }
    if is_fallible_call {
        let old = std::mem::replace(e, unit_expr(span));
        *e = route_result_match(old, fallback, span);
    }
}

fn route_raise_or_block(b: &mut Block, fallback: &Block, raise_sites: &HashMap<LowerKey, Ty>) {
    for s in b.stmts.iter_mut() {
        let span = s.span;
        match &mut s.kind {
            StmtKind::Let { init, .. } => route_raise_or_expr(init, fallback, raise_sites),
            StmtKind::Defer(_) | StmtKind::ErrDefer(_) => {}
            StmtKind::Assign { place, value, .. } => {
                route_raise_or_expr(place, fallback, raise_sites);
                route_raise_or_expr(value, fallback, raise_sites);
            }
            StmtKind::Return(e) | StmtKind::Break { value: e, .. } => {
                if let Some(x) = e {
                    route_raise_or_expr(x, fallback, raise_sites);
                }
            }
            StmtKind::Continue { label: _ } => {}
            StmtKind::While { cond, body, .. } => {
                route_raise_or_expr(cond, fallback, raise_sites);
                route_raise_or_block(body, fallback, raise_sites);
            }
            StmtKind::Loop { body, .. } => route_raise_or_block(body, fallback, raise_sites),
            StmtKind::For { iter, body, .. } => {
                route_raise_or_expr(iter, fallback, raise_sites);
                route_raise_or_block(body, fallback, raise_sites);
            }
            StmtKind::Expr { expr, .. } => route_raise_or_expr(expr, fallback, raise_sites),
        }
        let _ = span;
    }
}

fn lower_expr_node(
    e: &mut Expr,
    table: &mut HashMap<LowerKey, Lowered>,
    let_types: &HashMap<usize, Type>,
    raise_sites: &HashMap<LowerKey, Ty>,
) {
    let key = (e.span.start, e.span.end);
    let (lift_flag, trait_key, action) = take_lowered(table, key);
    // 纯函数 → `fn(...): R raise E` 的适配闭包：先把同节点已有动作（Args 等）落下去，
    // 再把原表达式包成 `{ let __cb = <原表达式>; (参数...) : R raise E => __cb(参数...) }`。
    if let Some(Lowered::RaiseAdapter {
        params,
        ret,
        err_ty,
        inner,
    }) = action
    {
        if let Some(inner) = inner {
            table.insert(key, *inner);
            lower_expr_node(e, table, let_types, raise_sites);
        }
        let span = e.span;
        // 纯闭包字面量直接补上具体 `raise E` 返回标注：lower_raise_model 会把
        // 纯体尾包成 `Ok(...)`，无需再套适配闭包/捕获外层临时量。
        if let ExprKind::Closure {
            params: cps,
            ret: cret,
            ..
        } = &mut e.kind
        {
            for (cp, t) in cps.iter_mut().zip(params.iter()) {
                if cp.ty.is_none() {
                    cp.ty = Some(t.clone());
                }
            }
            if !matches!(
                cret,
                Some(Type::Raise {
                    err: RaiseAnn::Concrete(_),
                    ..
                })
            ) {
                *cret = Some(Type::Raise {
                    base: Box::new(ret),
                    err: RaiseAnn::Concrete(Box::new(err_ty)),
                });
            }
            return;
        }
        let cb_name = format!("__lx_ra_cb_{}_{}", span.start, span.end);
        let orig = std::mem::replace(e, Expr::new(ExprKind::Tuple(Vec::new()), span));
        let mut closure_params = Vec::with_capacity(params.len());
        let mut call_args = Vec::with_capacity(params.len());
        for (i, pty) in params.into_iter().enumerate() {
            let pname = format!("__lx_ra_a{i}");
            closure_params.push(Param {
                name: Some(pname.clone()),
                self_kind: None,
                is_mut: false,
                ty: Some(pty),
                ty_span: None,
                span,
                label: false,
                optional: false,
                default: None,
            });
            call_args.push(Expr::new(ExprKind::Path(vec![pname]), span));
        }
        let call = Expr::new(
            ExprKind::Call {
                callee: Box::new(Expr::new(ExprKind::Path(vec![cb_name.clone()]), span)),
                args: call_args,
                labels: vec![None; closure_params.len()],
            },
            span,
        );
        let adapter_closure = Expr::new(
            ExprKind::Closure {
                params: closure_params,
                ret: Some(Type::Raise {
                    base: Box::new(ret),
                    err: RaiseAnn::Concrete(Box::new(err_ty)),
                }),
                body: ClosureBody::Expr(Box::new(call)),
            },
            span,
        );
        let lets = Stmt {
            kind: StmtKind::Let {
                pat: Pat::Binding(cb_name, span),
                ty: None,
                init: orig,
                is_mut: false,
            },
            span,
        };
        let ret_stmt = Stmt {
            kind: StmtKind::Expr {
                expr: adapter_closure,
                semi: false,
            },
            span,
        };
        *e = Expr::new(
            ExprKind::Block(Block {
                stmts: vec![lets, ret_stmt],
            }),
            span,
        );
        return;
    }
    // `or`：sema 已确定左侧基底；先递归归一下操作数/兜底块，再展开成普通 match
    if let (ExprKind::OrElse { .. }, Some(Lowered::OrBase(base))) = (&e.kind, &action) {
        let base = *base;
        let span = e.span;
        let kind = std::mem::replace(&mut e.kind, ExprKind::Tuple(Vec::new()));
        let ExprKind::OrElse {
            mut operand,
            mut block,
            ..
        } = kind
        else {
            unreachable!()
        };
        lower_expr(&mut operand, table, let_types, raise_sites);
        lower_block(&mut block, table, let_types, raise_sites);
        *e = desugar_or(*operand, block, base, span);
        if lift_flag {
            let inner = std::mem::replace(e, Expr::new(ExprKind::Bool(false), span));
            *e = wrap_some(inner);
        }
        return;
    }
    // 错误路径 v2 的 `fallible or { … }`：操作数已按内部 Result 降级，展开成
    // `match operand { Result::Ok(__or_ok) => __or_ok / Some(__or_ok), Result::Err(e) => block }`。
    // 给操作数根节点换成合成 span，避免后续 raise 降级把它再包一层 `?`。
    if let (ExprKind::OrElse { .. }, Some(Lowered::RaiseOr { lift })) = (&e.kind, &action) {
        let lift = *lift;
        let span = e.span;
        let kind = std::mem::replace(&mut e.kind, ExprKind::Tuple(Vec::new()));
        let ExprKind::OrElse {
            mut operand,
            mut block,
            ..
        } = kind
        else {
            unreachable!()
        };
        let root_direct = matches!(operand.kind, ExprKind::Call { .. } | ExprKind::Await { .. })
            && raise_sites.contains_key(&(operand.span.start, operand.span.end));
        lower_expr(&mut operand, table, let_types, raise_sites);
        lower_block(&mut block, table, let_types, raise_sites);
        if root_direct {
            operand.span.start = usize::MAX;
            operand.span.end = usize::MAX;
            let mut m = desugar_or(*operand, block, OrBase::Result, span);
            if lift {
                if let ExprKind::Match { arms, .. } = &mut m.kind {
                    if let Some(first) = arms.first_mut() {
                        let body = std::mem::replace(
                            &mut first.body,
                            Expr::new(ExprKind::Tuple(Vec::new()), span),
                        );
                        first.body = wrap_some(body);
                    }
                }
            }
            *e = m;
            return;
        }
        // 复合操作数：把操作数内每个可失败叶子就地路由到兜底块（短路语义等价于
        // `loop { break <操作数> }`，错误叶子 `break <兜底块>`）。这样 GCC/Clang
        // 都走同一条路径，不依赖函数返回类型，也不会漏掉左右子表达式的求值顺序。
        route_raise_or_expr(&mut operand, &block, raise_sites);
        let brk_val = if lift { wrap_some(*operand) } else { *operand };
        let body = Block {
            stmts: vec![Stmt {
                kind: StmtKind::Break {
                    label: None,
                    value: Some(brk_val),
                },
                span,
            }],
        };
        *e = Expr::new(ExprKind::Loop { label: None, body }, span);
        return;
    }
    match &mut e.kind {
        ExprKind::Int { .. }
        | ExprKind::Float { .. }
        | ExprKind::Str(_)
        | ExprKind::Char(_)
        | ExprKind::Byte(_)
        | ExprKind::Bool(_)
        | ExprKind::Path(_)
        | ExprKind::GenericPath { .. }
        | ExprKind::SelfExpr
        | ExprKind::Dsl { .. } => {}
        ExprKind::Unary { expr, .. }
        | ExprKind::Try(expr)
        | ExprKind::Raise(expr)
        | ExprKind::Cast { expr, .. }
        | ExprKind::Group(expr)
        | ExprKind::Await { base: expr } => lower_expr(expr, table, let_types, raise_sites),
        ExprKind::Binary { lhs, rhs, .. } => {
            lower_expr(lhs, table, let_types, raise_sites);
            lower_expr(rhs, table, let_types, raise_sites);
        }
        ExprKind::Index { base, index } => {
            lower_expr(base, table, let_types, raise_sites);
            lower_expr(index, table, let_types, raise_sites);
        }
        ExprKind::Slice { base, lo, hi, .. } => {
            lower_expr(base, table, let_types, raise_sites);
            if let Some(x) = lo {
                lower_expr(x, table, let_types, raise_sites);
            }
            if let Some(x) = hi {
                lower_expr(x, table, let_types, raise_sites);
            }
        }
        ExprKind::Field { base, .. } => lower_expr(base, table, let_types, raise_sites),
        ExprKind::OrElse { operand, block, .. } => {
            lower_expr(operand, table, let_types, raise_sites);
            lower_block(block, table, let_types, raise_sites);
        }
        ExprKind::Catch {
            operand,
            block,
            bind: _,
        } => {
            lower_expr(operand, table, let_types, raise_sites);
            lower_block(block, table, let_types, raise_sites);
        }
        ExprKind::Tuple(xs) | ExprKind::Array(xs) => {
            for x in xs {
                lower_expr(x, table, let_types, raise_sites);
            }
        }
        ExprKind::ArrayRepeat { elem, count } => {
            lower_expr(elem, table, let_types, raise_sites);
            lower_expr(count, table, let_types, raise_sites);
        }
        ExprKind::Block(b) | ExprKind::Loop { body: b, .. } | ExprKind::TaskGroup { body: b } => {
            lower_block(b, table, let_types, raise_sites)
        }
        ExprKind::If {
            cond,
            then_block,
            else_,
        } => {
            lower_expr(cond, table, let_types, raise_sites);
            lower_block(then_block, table, let_types, raise_sites);
            if let Some(x) = else_ {
                lower_expr(x, table, let_types, raise_sites);
            }
        }
        ExprKind::Match { scrutinee, arms } => {
            lower_expr(scrutinee, table, let_types, raise_sites);
            for arm in arms {
                lower_pat(&mut arm.pat, table, let_types, raise_sites);
                if let Some(g) = &mut arm.guard {
                    lower_expr(g, table, let_types, raise_sites);
                }
                lower_expr(&mut arm.body, table, let_types, raise_sites);
            }
        }
        ExprKind::Closure { params, ret, body } => {
            for p in params {
                lower_param(p, table, let_types, raise_sites);
            }
            if let Some(t) = ret {
                lower_ty(t, table, let_types, raise_sites);
            }
            match body {
                ClosureBody::Expr(x) => lower_expr(x, table, let_types, raise_sites),
                ClosureBody::Block(b) => lower_block(b, table, let_types, raise_sites),
            }
        }
        ExprKind::SpawnThread { body }
        | ExprKind::Spawn { body }
        | ExprKind::SpawnBlocking { body } => lower_expr(body, table, let_types, raise_sites),
        ExprKind::StructLit { fields, rest, .. } => {
            // P14=B：sema 已把缺字段从默认值补齐，替换 fields。
            match action {
                Some(Lowered::Fields(new_fields)) => {
                    *fields = new_fields;
                    for f in fields.iter_mut() {
                        if let Some(v) = &mut f.value {
                            lower_expr(v, table, let_types, raise_sites);
                        }
                    }
                }
                Some(Lowered::Args(_))
                | Some(Lowered::Block(_))
                | Some(Lowered::Lift(_))
                | Some(Lowered::OrBase(_))
                | Some(Lowered::RaiseOr { .. })
                | Some(Lowered::RaiseAdapter { .. })
                | Some(Lowered::MethodTrait { .. }) => {
                    // 不应出现在 struct 字面量上；按原字段遍历兜底。
                    for f in fields.iter_mut() {
                        if let Some(v) = &mut f.value {
                            lower_expr(v, table, let_types, raise_sites);
                        }
                    }
                }
                None => {
                    for f in fields.iter_mut() {
                        if let Some(v) = &mut f.value {
                            lower_expr(v, table, let_types, raise_sites);
                        }
                    }
                }
            }
            if let Some(r) = rest {
                lower_expr(r, table, let_types, raise_sites);
            }
        }
        ExprKind::JsonObject(fields) => {
            for (_, v) in fields {
                lower_expr(v, table, let_types, raise_sites);
            }
        }
        ExprKind::Range { lo, hi, .. } => {
            if let Some(x) = lo {
                lower_expr(x, table, let_types, raise_sites);
            }
            if let Some(x) = hi {
                lower_expr(x, table, let_types, raise_sites);
            }
        }
        ExprKind::Call {
            callee,
            args,
            labels,
        } => {
            lower_expr(callee, table, let_types, raise_sites);
            // 先查本调用点是否有归一结果，再遍历实参：`Lowered::Args` 会用 sema
            // 产出的新实参表替换 `args`（其中是原实参/注入默认值的克隆，span 不变）。
            // 若先遍历旧 args 再遍历新 args，嵌套调用点的表项会在第一次被摘掉，
            // 第二次克隆体就永远配不上——嵌套的命名调用会漏归一。
            match action {
                Some(Lowered::Args(new_args)) => {
                    *args = new_args;
                    *labels = vec![None; args.len()];
                    // 实参与补进来的默认值里也可能有需要归一的调用，只遍历这一次
                    for a in args.iter_mut() {
                        lower_expr(a, table, let_types, raise_sites);
                    }
                }
                Some(Lowered::Block(block)) => {
                    // 整点换成「先求值前参、再调用」的合成块。sema 已经把块里的
                    // 实参表归一好，这里不再向下遍历（遍历会撞上同一个 key）。
                    *e = *block;
                }
                Some(Lowered::Fields(_))
                | Some(Lowered::Lift(_))
                | Some(Lowered::OrBase(_))
                | Some(Lowered::RaiseOr { .. })
                | Some(Lowered::RaiseAdapter { .. })
                | Some(Lowered::MethodTrait { .. }) => {
                    // 不应出现在调用点上；按原实参遍历兜底。
                    for a in args.iter_mut() {
                        lower_expr(a, table, let_types, raise_sites);
                    }
                }
                None => {
                    for a in args.iter_mut() {
                        lower_expr(a, table, let_types, raise_sites);
                    }
                }
            }
        }
    }
    if let Some(tk) = trait_key {
        let span = e.span;
        encode_method_callee_in_expr(e, span, &tk);
    }
    if lift_flag {
        let span = e.span;
        let inner = std::mem::replace(e, Expr::new(ExprKind::Bool(false), span));
        *e = wrap_some(inner);
    }
}
