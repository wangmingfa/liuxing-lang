//! 可寻址全局量：初始化依赖分析与拓扑顺序。
//!
//! 改名（`modnames::rename_program`）之后，顶层全局的名字和初值里的引用都是
//! 单段 mangle 名，因此这里可以直接按 AST 里的路径名建依赖图。闭包体不在
//! 初始化期执行，扫描时跳过；间接调用（初始化期调用函数又访问别的全局）
//! 由运行时的 initialized 标志兜底，不靠静态分析。

use crate::ast::{Block, Expr, ExprKind, Item, StmtKind};
use std::collections::HashMap;

/// 拓扑排序结果：`order` 是全局在入参切片中的下标，保证被依赖者在前；
/// `cycles` 每个元素是一条环上的组成员下标（按 DFS 发现顺序）。
pub struct InitOrder {
    pub order: Vec<usize>,
    pub cycles: Vec<Vec<usize>>,
}

/// 对 `globals`（名字，初值表达式）做稳定拓扑排序。
///
/// 平级时保持声明顺序；有环也仍返回包含全部下标的顺序（调用方可在报错后
/// 继续做类型检查，避免连锁的“未知类型”噪声）。
pub fn init_order(globals: &[(&str, &Expr)]) -> InitOrder {
    let index: HashMap<&str, usize> = globals
        .iter()
        .enumerate()
        .map(|(i, (name, _))| (*name, i))
        .collect();
    let mut deps: Vec<Vec<usize>> = vec![Vec::new(); globals.len()];
    for (i, (_, expr)) in globals.iter().enumerate() {
        let mut names = Vec::new();
        collect_refs_expr(expr, &mut names);
        let mut ds: Vec<usize> = Vec::new();
        for n in names {
            if let Some(&j) = index.get(n.as_str()) {
                if j != i && !ds.contains(&j) {
                    ds.push(j);
                }
            }
        }
        ds.sort_unstable();
        deps[i] = ds;
    }

    let n = globals.len();
    let mut color = vec![0u8; n]; // 0 未访问，1 正在栈上，2 完成
    let mut order = Vec::with_capacity(n);
    let mut cycles: Vec<Vec<usize>> = Vec::new();
    for start in 0..n {
        if color[start] != 0 {
            continue;
        }
        // 显式栈，避免深依赖链上递归过深：帧 = (节点，下一个依赖位置)
        let mut stack: Vec<(usize, usize)> = vec![(start, 0)];
        color[start] = 1;
        while let Some(&mut (u, ref mut next)) = stack.last_mut() {
            if *next < deps[u].len() {
                let v = deps[u][*next];
                *next += 1;
                match color[v] {
                    0 => {
                        color[v] = 1;
                        stack.push((v, 0));
                    }
                    1 => {
                        // u -> v 回边：从栈上截出 v..u 的环
                        let mut cyc = Vec::new();
                        if let Some(pos) = stack.iter().position(|&(x, _)| x == v) {
                            for &(x, _) in &stack[pos..] {
                                cyc.push(x);
                            }
                        }
                        if cyc.is_empty() {
                            cyc.push(v);
                        }
                        let key: Vec<usize> = {
                            let mut k = cyc.clone();
                            k.sort_unstable();
                            k
                        };
                        if !cycles.iter().any(|c| {
                            let mut c2 = c.clone();
                            c2.sort_unstable();
                            c2 == key
                        }) {
                            cycles.push(cyc);
                        }
                    }
                    _ => {}
                }
            } else {
                stack.pop();
                color[u] = 2;
                order.push(u);
            }
        }
    }
    InitOrder { order, cycles }
}

/// 从程序里按声明顺序提取 GlobalLet（已改名程序是顶层平铺列表）。
pub fn global_exprs(prog: &crate::ast::Program) -> Vec<(String, Expr)> {
    let mut out = Vec::new();
    for item in &prog.items {
        if let Item::GlobalLet(g) = item {
            out.push((g.name.clone(), g.value.clone()));
        }
    }
    out
}

fn collect_refs_expr(e: &Expr, out: &mut Vec<String>) {
    match &e.kind {
        ExprKind::Path(p) if p.len() == 1 => out.push(p[0].clone()),
        ExprKind::Path(_)
        | ExprKind::GenericPath { .. }
        | ExprKind::Int { .. }
        | ExprKind::Float { .. }
        | ExprKind::Str(_)
        | ExprKind::Char(_)
        | ExprKind::Byte(_)
        | ExprKind::Bool(_)
        | ExprKind::SelfExpr => {}
        ExprKind::Unary { expr, .. }
        | ExprKind::Try(expr)
        | ExprKind::Cast { expr, .. }
        | ExprKind::Group(expr)
        | ExprKind::Await { base: expr } => collect_refs_expr(expr, out),
        ExprKind::Binary { lhs, rhs, .. } => {
            collect_refs_expr(lhs, out);
            collect_refs_expr(rhs, out);
        }
        ExprKind::Call { callee, args, .. } => {
            collect_refs_expr(callee, out);
            for a in args {
                collect_refs_expr(a, out);
            }
        }
        ExprKind::Index { base, index } => {
            collect_refs_expr(base, out);
            collect_refs_expr(index, out);
        }
        ExprKind::Slice { base, lo, hi, .. } => {
            collect_refs_expr(base, out);
            if let Some(l) = lo {
                collect_refs_expr(l, out);
            }
            if let Some(h) = hi {
                collect_refs_expr(h, out);
            }
        }
        ExprKind::Field { base, .. } => collect_refs_expr(base, out),
        ExprKind::OrElse { operand, block, .. } => {
            collect_refs_expr(operand, out);
            collect_refs_block(block, out);
        }
        ExprKind::Catch { operand, block, .. } => {
            collect_refs_expr(operand, out);
            collect_refs_block(block, out);
        }
        ExprKind::Tuple(items) | ExprKind::Array(items) => {
            for i in items {
                collect_refs_expr(i, out);
            }
        }
        ExprKind::JsonObject(fields) => {
            for (_, v) in fields {
                collect_refs_expr(v, out);
            }
        }
        ExprKind::ArrayRepeat { elem, count } => {
            collect_refs_expr(elem, out);
            collect_refs_expr(count, out);
        }
        ExprKind::Block(b) | ExprKind::Loop { body: b, .. } => collect_refs_block(b, out),
        ExprKind::If {
            cond,
            then_block,
            else_,
        } => {
            collect_refs_expr(cond, out);
            collect_refs_block(then_block, out);
            if let Some(e) = else_ {
                collect_refs_expr(e, out);
            }
        }
        ExprKind::Match { scrutinee, arms } => {
            collect_refs_expr(scrutinee, out);
            for a in arms {
                collect_refs_expr(&a.body, out);
            }
        }
        // 闭包体 / 并发任务体延迟执行，不是初始化期依赖：跳过 body。
        ExprKind::Closure { .. }
        | ExprKind::SpawnThread { .. }
        | ExprKind::Spawn { .. }
        | ExprKind::SpawnBlocking { .. } => {}
        ExprKind::TaskGroup { body } => collect_refs_block(body, out),
        ExprKind::StructLit { fields, rest, .. } => {
            for f in fields {
                if let Some(v) = &f.value {
                    collect_refs_expr(v, out);
                }
            }
            if let Some(r) = rest {
                collect_refs_expr(r, out);
            }
        }
        ExprKind::Range { lo, hi, .. } => {
            if let Some(l) = lo {
                collect_refs_expr(l, out);
            }
            if let Some(h) = hi {
                collect_refs_expr(h, out);
            }
        }
        ExprKind::Dsl { .. } => {}
        ExprKind::Raise(inner) => collect_refs_expr(inner, out),
    }
}

fn collect_refs_block(b: &Block, out: &mut Vec<String>) {
    for st in &b.stmts {
        match &st.kind {
            StmtKind::Let { init, .. } => collect_refs_expr(init, out),
            StmtKind::Assign { place, value, .. } => {
                collect_refs_expr(place, out);
                collect_refs_expr(value, out);
            }
            StmtKind::Return(Some(e)) | StmtKind::Defer(e) | StmtKind::ErrDefer(e) => {
                collect_refs_expr(e, out)
            }
            StmtKind::While { cond, body, .. } => {
                collect_refs_expr(cond, out);
                collect_refs_block(body, out);
            }
            StmtKind::Loop { body, .. } => collect_refs_block(body, out),
            StmtKind::For { iter, body, .. } => {
                collect_refs_expr(iter, out);
                collect_refs_block(body, out);
            }
            StmtKind::Expr { expr, .. } => collect_refs_expr(expr, out),
            StmtKind::Break { value: Some(e), .. } => collect_refs_expr(e, out),
            _ => {}
        }
    }
}
