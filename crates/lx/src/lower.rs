//! 命名实参归一（设计稿 P1=B）：把 `f(name = v, gap~)` 这类调用改写成
//! 纯位置实参、且实参个数与形参表等长的普通调用。
//!
//! 归一由 sema 在类型检查时决定（`Checker::lowered`，键是调用点 `span.start`），
//! 本模块只做「按表改写」这一件纯机械的事：遍历整棵 AST，命中 key 的
//! `ExprKind::Call` 换掉 `args` 并清空 `labels`。把归一放在 sema 之后的好处是
//! 类型检查与诊断仍在原来的位置发生（`check` 与 `check_and_lower` 诊断一致），
//! 而 codegen 完全不必知道命名参数的存在。

use std::collections::HashMap;

/// 归一表键：表达式的 `(span.start, span.end)`。
/// 不能用单个 `span.start`——`a or b` 与左侧调用、`T?` 提升与外层表达式可能同起点，
/// 只按起点会把父节点的动作和子节点的动作互相覆盖。
pub type LowerKey = (usize, usize);

use crate::ast::*;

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
}

/// 从表里取出一个节点的归一动作，并剥掉可能叠在上面的 `Lift` 包装。
fn take_lowered(table: &mut HashMap<LowerKey, Lowered>, key: LowerKey) -> (bool, Option<Lowered>) {
    let mut lift = false;
    let mut cur = table.remove(&key);
    while let Some(Lowered::Lift(inner)) = cur {
        lift = true;
        cur = inner.map(|b| *b);
    }
    (lift, cur)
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
) {
    for item in &mut prog.items {
        lower_item(item, lowered, let_types);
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
        ExprKind::OrElse { operand, block } => {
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
        ExprKind::Block(b) | ExprKind::Loop(b) | ExprKind::TaskGroup { body: b } => {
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

fn walk_block_ro(b: &Block, on_expr: &mut impl FnMut(&Expr), on_stmt: &mut impl FnMut(&Stmt)) {
    for s in &b.stmts {
        on_stmt(s);
        match &s.kind {
            StmtKind::Let { init, .. } => walk_ro(init, on_expr, on_stmt),
            StmtKind::Defer(e) | StmtKind::ErrDefer(e) => walk_ro(e, on_expr, on_stmt),
            StmtKind::Assign { place, value, .. } => {
                walk_ro(place, on_expr, on_stmt);
                walk_ro(value, on_expr, on_stmt);
            }
            StmtKind::Return(e) | StmtKind::Break(e) => {
                if let Some(e) = e {
                    walk_ro(e, on_expr, on_stmt);
                }
            }
            StmtKind::Continue => {}
            StmtKind::While { cond, body } => {
                walk_ro(cond, on_expr, on_stmt);
                walk_block_ro(body, on_expr, on_stmt);
            }
            StmtKind::Loop(b) => walk_block_ro(b, on_expr, on_stmt),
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
        ExprKind::OrElse { operand, block } => {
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
        ExprKind::Block(b) | ExprKind::Loop(b) | ExprKind::TaskGroup { body: b } => {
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
            StmtKind::Return(e) | StmtKind::Break(e) => {
                if let Some(e) = e {
                    visit_expr_mut(e, f);
                }
            }
            StmtKind::Continue => {}
            StmtKind::While { cond, body } => {
                visit_expr_mut(cond, f);
                visit_block_mut(body, f);
            }
            StmtKind::Loop(b) => visit_block_mut(b, f),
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
) {
    match item {
        Item::Fn(f) => lower_fn(f, table, let_types),
        Item::Struct(s) => {
            for m in &mut s.methods {
                lower_fn(m, table, let_types);
            }
        }
        Item::Enum(_) | Item::Use(_) | Item::ExternType(_) => {}
        Item::Trait(t) => {
            for m in &mut t.methods {
                lower_sig(m, table, let_types);
            }
        }
        Item::Impl(i) => {
            for m in &mut i.methods {
                lower_fn(m, table, let_types);
            }
            for a in &mut i.assocs {
                lower_ty(&mut a.ty, table, let_types);
            }
        }
        Item::Mod(m) => {
            if let Some(items) = &mut m.items {
                for it in items {
                    lower_item(it, table, let_types);
                }
            }
        }
        Item::Const(c) => {
            lower_ty(&mut c.ty, table, let_types);
            lower_expr(&mut c.value, table, let_types);
        }
        Item::GlobalLet(g) => {
            if let Some(t) = &mut g.ty {
                lower_ty(t, table, let_types);
            }
            lower_expr(&mut g.value, table, let_types);
        }
        Item::TypeAlias(a) => lower_ty(&mut a.ty, table, let_types),
    }
}

fn lower_sig(
    sig: &mut FnSig,
    table: &mut HashMap<LowerKey, Lowered>,
    let_types: &HashMap<usize, Type>,
) {
    for p in &mut sig.params {
        lower_param(p, table, let_types);
    }
    if let Some(b) = &mut sig.body {
        lower_block(b, table, let_types);
    }
}

fn lower_fn(
    f: &mut FnDecl,
    table: &mut HashMap<LowerKey, Lowered>,
    let_types: &HashMap<usize, Type>,
) {
    for p in &mut f.params {
        lower_param(p, table, let_types);
    }
    if let Some(t) = &mut f.ret {
        lower_ty(t, table, let_types);
    }
    if let Some(b) = &mut f.body {
        lower_block(b, table, let_types);
    }
}

fn lower_param(
    p: &mut Param,
    table: &mut HashMap<LowerKey, Lowered>,
    let_types: &HashMap<usize, Type>,
) {
    if let Some(t) = &mut p.ty {
        lower_ty(t, table, let_types);
    }
    if let Some(d) = &mut p.default {
        lower_expr(d, table, let_types);
    }
}

fn lower_ty(
    t: &mut Type,
    table: &mut HashMap<LowerKey, Lowered>,
    let_types: &HashMap<usize, Type>,
) {
    match t {
        Type::Path { args, .. } => {
            for a in args {
                lower_ty(a, table, let_types);
            }
        }
        Type::Ref { inner, .. } => lower_ty(inner, table, let_types),
        Type::Array { elem, len } => {
            lower_ty(elem, table, let_types);
            lower_expr(len, table, let_types);
        }
        Type::Slice(inner) => lower_ty(inner, table, let_types),
        Type::Tuple(ts) => {
            for x in ts {
                lower_ty(x, table, let_types);
            }
        }
        Type::Fn { params, ret, .. } => {
            for x in params {
                lower_ty(x, table, let_types);
            }
            if let Some(r) = ret {
                lower_ty(r, table, let_types);
            }
        }
        Type::Dyn(parts) => {
            for part in parts {
                for a in &mut part.args {
                    lower_ty(a, table, let_types);
                }
                for (_, bt) in &mut part.bindings {
                    lower_ty(bt, table, let_types);
                }
            }
        }
        Type::Raise { base, err } => {
            lower_ty(base, table, let_types);
            if let RaiseAnn::Concrete(e) = err {
                lower_ty(e, table, let_types);
            }
        }
        Type::Never => {}
    }
}

fn lower_block(
    b: &mut Block,
    table: &mut HashMap<LowerKey, Lowered>,
    let_types: &HashMap<usize, Type>,
) {
    for s in &mut b.stmts {
        lower_stmt(s, table, let_types);
    }
}

fn lower_stmt(
    s: &mut Stmt,
    table: &mut HashMap<LowerKey, Lowered>,
    let_types: &HashMap<usize, Type>,
) {
    // 泛型函数作值且调用点已反推类型：把合成的 `fn(...)` 标注补到 `let` 上。
    if let Some(t) = let_types.get(&s.span.start) {
        if let StmtKind::Let { ty, .. } = &mut s.kind {
            if ty.is_none() {
                *ty = Some(t.clone());
            }
        }
    }
    match &mut s.kind {
        StmtKind::Let { pat, ty, init, .. } => {
            lower_pat(pat, table, let_types);
            if let Some(t) = ty {
                lower_ty(t, table, let_types);
            }
            lower_expr(init, table, let_types);
        }
        StmtKind::Defer(e) | StmtKind::ErrDefer(e) => lower_expr(e, table, let_types),
        StmtKind::Assign { place, value, .. } => {
            lower_expr(place, table, let_types);
            lower_expr(value, table, let_types);
        }
        StmtKind::Return(e) | StmtKind::Break(e) => {
            if let Some(e) = e {
                lower_expr(e, table, let_types);
            }
        }
        StmtKind::Continue => {}
        StmtKind::While { cond, body } => {
            lower_expr(cond, table, let_types);
            lower_block(body, table, let_types);
        }
        StmtKind::Loop(b) => lower_block(b, table, let_types),
        StmtKind::For {
            pat,
            index_pat,
            iter,
            body,
        } => {
            lower_pat(pat, table, let_types);
            if let Some(p) = index_pat {
                lower_pat(p, table, let_types);
            }
            lower_expr(iter, table, let_types);
            lower_block(body, table, let_types);
        }
        StmtKind::Expr { expr, .. } => lower_expr(expr, table, let_types),
    }
}

fn lower_pat(
    p: &mut Pat,
    table: &mut HashMap<LowerKey, Lowered>,
    let_types: &HashMap<usize, Type>,
) {
    match p {
        Pat::Literal(e) => lower_expr(e, table, let_types),
        Pat::Tuple(ps) | Pat::Or(ps) => {
            for x in ps {
                lower_pat(x, table, let_types);
            }
        }
        Pat::Array { items, .. } => {
            for x in items {
                lower_pat(x, table, let_types);
            }
        }
        Pat::Variant { fields, .. } => {
            if let Some(ps) = fields {
                for x in ps {
                    lower_pat(x, table, let_types);
                }
            }
        }
        Pat::Struct { fields, .. } => {
            for (_, x) in fields {
                lower_pat(x, table, let_types);
            }
        }
        Pat::JsonObject { fields, .. } => {
            for (_, _, x) in fields {
                lower_pat(x, table, let_types);
            }
        }
        Pat::As { pat, .. } => lower_pat(pat, table, let_types),
        Pat::With { pat, defaults } => {
            lower_pat(pat, table, let_types);
            for (_, e, _) in defaults {
                lower_expr(e, table, let_types);
            }
        }
        Pat::Wild | Pat::Binding(..) => {}
    }
}

fn lower_expr(
    e: &mut Expr,
    table: &mut HashMap<LowerKey, Lowered>,
    let_types: &HashMap<usize, Type>,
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
            lower_expr_node(cur, table, let_types);
        }
    }
}

fn lower_expr_node(
    e: &mut Expr,
    table: &mut HashMap<LowerKey, Lowered>,
    let_types: &HashMap<usize, Type>,
) {
    let key = (e.span.start, e.span.end);
    let (lift_flag, action) = take_lowered(table, key);
    // `or`：sema 已确定左侧基底；先递归归一下操作数/兜底块，再展开成普通 match
    if let (ExprKind::OrElse { .. }, Some(Lowered::OrBase(base))) = (&e.kind, &action) {
        let base = *base;
        let span = e.span;
        let kind = std::mem::replace(&mut e.kind, ExprKind::Tuple(Vec::new()));
        let ExprKind::OrElse {
            mut operand,
            mut block,
        } = kind
        else {
            unreachable!()
        };
        lower_expr(&mut operand, table, let_types);
        lower_block(&mut block, table, let_types);
        *e = desugar_or(*operand, block, base, span);
        if lift_flag {
            let inner = std::mem::replace(e, Expr::new(ExprKind::Bool(false), span));
            *e = wrap_some(inner);
        }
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
        | ExprKind::Await { base: expr } => lower_expr(expr, table, let_types),
        ExprKind::Binary { lhs, rhs, .. } => {
            lower_expr(lhs, table, let_types);
            lower_expr(rhs, table, let_types);
        }
        ExprKind::Index { base, index } => {
            lower_expr(base, table, let_types);
            lower_expr(index, table, let_types);
        }
        ExprKind::Slice { base, lo, hi, .. } => {
            lower_expr(base, table, let_types);
            if let Some(x) = lo {
                lower_expr(x, table, let_types);
            }
            if let Some(x) = hi {
                lower_expr(x, table, let_types);
            }
        }
        ExprKind::Field { base, .. } => lower_expr(base, table, let_types),
        ExprKind::OrElse { operand, block } => {
            lower_expr(operand, table, let_types);
            lower_block(block, table, let_types);
        }
        ExprKind::Catch {
            operand,
            block,
            bind: _,
        } => {
            lower_expr(operand, table, let_types);
            lower_block(block, table, let_types);
        }
        ExprKind::Tuple(xs) | ExprKind::Array(xs) => {
            for x in xs {
                lower_expr(x, table, let_types);
            }
        }
        ExprKind::ArrayRepeat { elem, count } => {
            lower_expr(elem, table, let_types);
            lower_expr(count, table, let_types);
        }
        ExprKind::Block(b) | ExprKind::Loop(b) | ExprKind::TaskGroup { body: b } => {
            lower_block(b, table, let_types)
        }
        ExprKind::If {
            cond,
            then_block,
            else_,
        } => {
            lower_expr(cond, table, let_types);
            lower_block(then_block, table, let_types);
            if let Some(x) = else_ {
                lower_expr(x, table, let_types);
            }
        }
        ExprKind::Match { scrutinee, arms } => {
            lower_expr(scrutinee, table, let_types);
            for arm in arms {
                lower_pat(&mut arm.pat, table, let_types);
                if let Some(g) = &mut arm.guard {
                    lower_expr(g, table, let_types);
                }
                lower_expr(&mut arm.body, table, let_types);
            }
        }
        ExprKind::Closure { params, ret, body } => {
            for p in params {
                lower_param(p, table, let_types);
            }
            if let Some(t) = ret {
                lower_ty(t, table, let_types);
            }
            match body {
                ClosureBody::Expr(x) => lower_expr(x, table, let_types),
                ClosureBody::Block(b) => lower_block(b, table, let_types),
            }
        }
        ExprKind::SpawnThread { body }
        | ExprKind::Spawn { body }
        | ExprKind::SpawnBlocking { body } => lower_expr(body, table, let_types),
        ExprKind::StructLit { fields, rest, .. } => {
            // P14=B：sema 已把缺字段从默认值补齐，替换 fields。
            match action {
                Some(Lowered::Fields(new_fields)) => {
                    *fields = new_fields;
                    for f in fields.iter_mut() {
                        if let Some(v) = &mut f.value {
                            lower_expr(v, table, let_types);
                        }
                    }
                }
                Some(Lowered::Args(_))
                | Some(Lowered::Block(_))
                | Some(Lowered::Lift(_))
                | Some(Lowered::OrBase(_)) => {
                    // 不应出现在 struct 字面量上；按原字段遍历兜底。
                    for f in fields.iter_mut() {
                        if let Some(v) = &mut f.value {
                            lower_expr(v, table, let_types);
                        }
                    }
                }
                None => {
                    for f in fields.iter_mut() {
                        if let Some(v) = &mut f.value {
                            lower_expr(v, table, let_types);
                        }
                    }
                }
            }
            if let Some(r) = rest {
                lower_expr(r, table, let_types);
            }
        }
        ExprKind::JsonObject(fields) => {
            for (_, v) in fields {
                lower_expr(v, table, let_types);
            }
        }
        ExprKind::Range { lo, hi, .. } => {
            if let Some(x) = lo {
                lower_expr(x, table, let_types);
            }
            if let Some(x) = hi {
                lower_expr(x, table, let_types);
            }
        }
        ExprKind::Call {
            callee,
            args,
            labels,
        } => {
            lower_expr(callee, table, let_types);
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
                        lower_expr(a, table, let_types);
                    }
                }
                Some(Lowered::Block(block)) => {
                    // 整点换成「先求值前参、再调用」的合成块。sema 已经把块里的
                    // 实参表归一好，这里不再向下遍历（遍历会撞上同一个 key）。
                    *e = *block;
                }
                Some(Lowered::Fields(_)) | Some(Lowered::Lift(_)) | Some(Lowered::OrBase(_)) => {
                    // 不应出现在调用点上；按原实参遍历兜底。
                    for a in args.iter_mut() {
                        lower_expr(a, table, let_types);
                    }
                }
                None => {
                    for a in args.iter_mut() {
                        lower_expr(a, table, let_types);
                    }
                }
            }
        }
    }
    if lift_flag {
        let span = e.span;
        let inner = std::mem::replace(e, Expr::new(ExprKind::Bool(false), span));
        *e = wrap_some(inner);
    }
}
