//! `#[derive(Eq, Ord, Display)]` 的声明期展开。
//!
//! 在解析出口（`lower_struct_methods` / `normalize_lifecycle_methods` 之后）把
//! 类型上的 derive 属性展开成等价的 `impl` 块（`derived: true`），后续 sema /
//! codegen 完全按普通 `impl` 处理：
//!
//! - `Display`：生成 `fn to_string(&self): str`，按字段 / 变体拼出默认格式；
//! - `Eq`：生成 `fn eq(&self, other: &T): bool`，逐字段 / 逐变体比较；
//! - `Ord`：生成空体 `impl Ord for T {}`（比较函数由 codegen 按字段声明顺序生成）。
//!
//! v1 只支持非泛型的具名字段 `struct` 与 `enum`；`Ord` 只支持 `struct`。
//! 默认 `Display` 格式（口径写进 SPEC §3.1 与教程 12 章）：
//! - 具名字段 struct：`Point { x: 1, y: 2 }`（零字段为 `Point`）；
//! - 枚举：`E::A`、`E::B(1, hi)`、`E::C { x: 1, y: hi }`（零字段变体不带括号）。

use crate::ast::*;
use crate::diagnostics::{Diag, Span};

/// 把整个程序里的 derive 属性展开成 `impl` 块；递归处理嵌套 `mod`。
pub fn expand(prog: Program, diags: &mut Vec<Diag>) -> Program {
    Program {
        items: expand_items(prog.items, diags),
        pkg_deps: prog.pkg_deps,
        pkg_prefixes: prog.pkg_prefixes,
    }
}

fn expand_items(items: Vec<Item>, diags: &mut Vec<Diag>) -> Vec<Item> {
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        match item {
            Item::Struct(s) => {
                let mut impls = Vec::new();
                let derives = collect_derives(&s.attrs, diags);
                if !derives.is_empty() {
                    if !s.generics.is_empty() {
                        diags.push(Diag::new(
                            "LX0311",
                            format!(
                                "`#[derive(...)]` v1 暂不支持带泛型参数的类型 `{}`；请手写 impl",
                                s.name
                            ),
                            s.span,
                        ));
                    } else if is_tuple_struct(&s.fields) {
                        diags.push(Diag::new(
                            "LX0311",
                            format!(
                                "`#[derive(...)]` v1 暂不支持元组结构体 `{}`；请改用具名字段或手写 impl",
                                s.name
                            ),
                            s.span,
                        ));
                    } else {
                        for tr in &derives {
                            match tr.as_str() {
                                "Display" => impls.push(display_impl_struct(&s)),
                                "Eq" => impls.push(eq_impl_struct(&s)),
                                "Ord" => impls.push(ord_impl(&s.name)),
                                "Hash" => impls.push(hash_impl_struct(&s)),
                                _ => {}
                            }
                        }
                    }
                }
                out.push(Item::Struct(s));
                out.extend(impls);
            }
            Item::Enum(e) => {
                let mut impls = Vec::new();
                let derives = collect_derives(&e.attrs, diags);
                if !derives.is_empty() {
                    if !e.generics.is_empty() {
                        diags.push(Diag::new(
                            "LX0311",
                            format!(
                                "`#[derive(...)]` v1 暂不支持带泛型参数的类型 `{}`；请手写 impl",
                                e.name
                            ),
                            e.span,
                        ));
                    } else {
                        for tr in &derives {
                            match tr.as_str() {
                                "Display" => impls.push(display_impl_enum(&e)),
                                "Eq" => impls.push(eq_impl_enum(&e)),
                                "Hash" => impls.push(hash_impl_enum(&e)),
                                "Ord" => diags.push(Diag::new(
                                    "LX0249",
                                    format!(
                                        "`#[derive(Ord)]` 只能用在 struct 上：enum `{}` 的序 v1 未定义",
                                        e.name
                                    ),
                                    e.span,
                                )),
                                _ => {}
                            }
                        }
                    }
                }
                out.push(Item::Enum(e));
                out.extend(impls);
            }
            Item::Mod(m) => {
                let inner = m.items.map(|its| expand_items(its, diags));
                out.push(Item::Mod(ModDecl {
                    span: m.span,
                    name: m.name,
                    items: inner,
                }));
            }
            other => out.push(other),
        }
    }
    out
}

/// 收集 `#[derive(...)]` 里的 trait 名（保持书写顺序）。未知 / 重复的派生 trait
/// 报 `LX0310` 并返回空列表（这一档的 derive 全部不展开，避免连带报错）。
fn collect_derives(attrs: &[Attr], diags: &mut Vec<Diag>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut ok = true;
    for a in attrs.iter().filter(|a| a.name == "derive") {
        for arg in &a.args {
            if !matches!(arg.as_str(), "Eq" | "Ord" | "Display" | "Hash") {
                diags.push(Diag::new(
                    "LX0310",
                    format!("未知的派生 trait `{arg}`；目前只支持 `Eq`、`Ord`、`Display`、`Hash`"),
                    a.span,
                ));
                ok = false;
                continue;
            }
            if out.contains(arg) {
                diags.push(Diag::new(
                    "LX0310",
                    format!("重复的派生 trait `{arg}`"),
                    a.span,
                ));
                ok = false;
                continue;
            }
            out.push(arg.clone());
        }
    }
    if ok { out } else { Vec::new() }
}

/// 解析器把元组结构体的位置字段命名为 `"0"`、`"1"`……（具名字段不可能是纯数字）。
fn is_tuple_struct(fields: &[FieldDecl]) -> bool {
    !fields.is_empty()
        && fields
            .iter()
            .enumerate()
            .all(|(i, f)| f.name == i.to_string())
}

// ---------------------------------------------------------------------------
// 构造 impl / 方法
// ---------------------------------------------------------------------------

fn type_path(name: &str) -> Type {
    Type::Path {
        path: vec![name.to_string()],
        args: Vec::new(),
    }
}

fn impl_block(name: &str, trait_name: &str, methods: Vec<FnDecl>) -> Item {
    Item::Impl(ImplBlock {
        generics: Vec::new(),
        target: type_path(name),
        trait_path: Some(vec![trait_name.to_string()]),
        methods,
        derived: true,
        assocs: Vec::new(),
    })
}

fn self_param() -> Param {
    Param {
        name: None,
        self_kind: Some(SelfKind::Ref),
        is_mut: false,
        ty: None,
        span: Span::default(),
        label: false,
        default: None,
    }
}

fn other_param(type_name: &str) -> Param {
    Param {
        name: Some("other".to_string()),
        self_kind: None,
        is_mut: false,
        ty: Some(Type::Ref {
            mutable: false,
            inner: Box::new(type_path(type_name)),
        }),
        span: Span::default(),
        label: false,
        default: None,
    }
}

fn method(name: &str, params: Vec<Param>, ret: Type, body: Expr, span: Span) -> FnDecl {
    FnDecl {
        span,
        is_pub: false,
        is_async: false,
        is_blocking: false,
        attrs: Vec::new(),
        name: name.to_string(),
        generics: Vec::new(),
        params,
        ret: Some(ret),
        is_extern: false,
        is_variadic: false,
        body: Some(Block {
            stmts: vec![Stmt {
                kind: StmtKind::Expr {
                    expr: body,
                    semi: false,
                },
                span,
            }],
        }),
    }
}

fn display_impl_struct(s: &StructDecl) -> Item {
    let body = struct_display_expr(&s.name, &s.fields, s.span);
    let m = method(
        "to_string",
        vec![self_param()],
        type_path("str"),
        body,
        s.span,
    );
    impl_block(&s.name, "Display", vec![m])
}

fn eq_impl_struct(s: &StructDecl) -> Item {
    let body = struct_eq_expr(&s.fields, s.span);
    let m = method(
        "eq",
        vec![self_param(), other_param(&s.name)],
        type_path("bool"),
        body,
        s.span,
    );
    impl_block(&s.name, "Eq", vec![m])
}

fn ord_impl(name: &str) -> Item {
    impl_block(name, "Ord", Vec::new())
}

fn display_impl_enum(e: &EnumDecl) -> Item {
    let body = enum_display_expr(e);
    let m = method(
        "to_string",
        vec![self_param()],
        type_path("str"),
        body,
        e.span,
    );
    impl_block(&e.name, "Display", vec![m])
}

fn eq_impl_enum(e: &EnumDecl) -> Item {
    let body = enum_eq_expr(e);
    let m = method(
        "eq",
        vec![self_param(), other_param(&e.name)],
        type_path("bool"),
        body,
        e.span,
    );
    impl_block(&e.name, "Eq", vec![m])
}

// ---------------------------------------------------------------------------
// Hash：按字段顺序链式混合（Map/Set 键设计 v1 §6）
// ---------------------------------------------------------------------------

/// seed 形参：`fn hash(&self, seed: u64): u64`。
fn seed_param() -> Param {
    Param {
        name: Some("seed".to_string()),
        self_kind: None,
        is_mut: false,
        ty: Some(type_path("u64")),
        span: Span::default(),
        label: false,
        default: None,
    }
}

/// `recv.hash(seed)`：方法调用。
fn hash_call(recv: Expr, seed: Expr, span: Span) -> Expr {
    Expr::new(
        ExprKind::Call {
            callee: Box::new(Expr::new(
                ExprKind::Field {
                    base: Box::new(recv),
                    name: "hash".to_string(),
                },
                span,
            )),
            args: vec![seed],
            labels: vec![None],
        },
        span,
    )
}

/// 若干接收者按顺序链式混合：后一个的哈希以先前的结果为 seed。
///
/// `Point { x, y }` → `self.y.hash(self.x.hash(seed))`。
/// 链式而不是异或：异或会把两个相等的字段抵消（`x == y` 时哈希塌成 0），
/// 链式还保住了字段顺序。
fn hash_chain(recvs: Vec<Expr>, seed: Expr, span: Span) -> Expr {
    let mut acc = seed;
    for r in recvs {
        acc = hash_call(r, acc, span);
    }
    acc
}

/// 整数字面量（变体序号用）。
fn int_expr(v: i64, span: Span) -> Expr {
    Expr::new(
        ExprKind::Int {
            raw: v.to_string(),
            suffix: None,
        },
        span,
    )
}

fn hash_impl_struct(s: &StructDecl) -> Item {
    let body = struct_hash_expr(&s.fields, s.span);
    let m = method(
        "hash",
        vec![self_param(), seed_param()],
        type_path("u64"),
        body,
        s.span,
    );
    impl_block(&s.name, "Hash", vec![m])
}

fn hash_impl_enum(e: &EnumDecl) -> Item {
    let body = enum_hash_expr(e);
    let m = method(
        "hash",
        vec![self_param(), seed_param()],
        type_path("u64"),
        body,
        e.span,
    );
    impl_block(&e.name, "Hash", vec![m])
}

/// struct 的哈希：字段按声明顺序链式混合；零字段就是 seed 本身。
fn struct_hash_expr(fields: &[FieldDecl], span: Span) -> Expr {
    let recvs: Vec<Expr> = fields
        .iter()
        .map(|f| field_of(self_expr(span), &f.name, span))
        .collect();
    hash_chain(recvs, binding_expr("seed", span), span)
}

/// enum 的哈希：变体序号混进 seed，载荷按声明顺序链式混合。
///
/// 序号保证不同变体的 seed 不同——否则 `E::A` 与 `E::B` 可能撞成同一个哈希。
fn enum_hash_expr(e: &EnumDecl) -> Expr {
    let span = e.span;
    if e.variants.is_empty() {
        return binding_expr("seed", span);
    }
    let scrutinee = Expr::new(
        ExprKind::Unary {
            op: UnOp::Deref,
            expr: Box::new(self_expr(span)),
        },
        span,
    );
    let mut arms = Vec::new();
    for (idx, v) in e.variants.iter().enumerate() {
        let seed = Expr::new(
            ExprKind::Binary {
                op: BinOp::BitXor,
                lhs: Box::new(binding_expr("seed", span)),
                rhs: Box::new(int_expr(idx as i64, span)),
            },
            span,
        );
        let recvs: Vec<Expr> = match &v.fields {
            VariantFields::Unit => Vec::new(),
            VariantFields::Tuple(ts) => (0..ts.len())
                .map(|i| binding_expr(&format!("p{i}"), span))
                .collect(),
            VariantFields::Struct(fs) => (0..fs.len())
                .map(|i| binding_expr(&format!("p{i}"), span))
                .collect(),
        };
        arms.push(MatchArm {
            pat: variant_pat(&e.name, v, "p"),
            guard: None,
            body: hash_chain(recvs, seed, span),
            span,
        });
    }
    Expr::new(
        ExprKind::Match {
            scrutinee: Box::new(scrutinee),
            arms,
        },
        span,
    )
}

// ---------------------------------------------------------------------------
// Display 默认格式的表达式
// ---------------------------------------------------------------------------

fn str_expr(s: String, span: Span) -> Expr {
    Expr::new(ExprKind::Str(s), span)
}

fn self_expr(span: Span) -> Expr {
    Expr::new(ExprKind::SelfExpr, span)
}

fn other_expr(span: Span) -> Expr {
    Expr::new(ExprKind::Path(vec!["other".to_string()]), span)
}

fn binding_expr(name: &str, span: Span) -> Expr {
    Expr::new(ExprKind::Path(vec![name.to_string()]), span)
}

fn field_of(base: Expr, name: &str, span: Span) -> Expr {
    Expr::new(
        ExprKind::Field {
            base: Box::new(base),
            name: name.to_string(),
        },
        span,
    )
}

fn to_string_call(arg: Expr, span: Span) -> Expr {
    Expr::new(
        ExprKind::Call {
            callee: Box::new(Expr::new(
                ExprKind::Path(vec!["to_string".to_string()]),
                span,
            )),
            args: vec![arg],
            labels: vec![None],
        },
        span,
    )
}

/// `a + b + c`：字符串拼接。
fn concat(parts: Vec<Expr>, span: Span) -> Expr {
    let mut iter = parts.into_iter();
    let mut acc = iter.next().unwrap_or_else(|| str_expr(String::new(), span));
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

/// 具名字段 struct 的默认格式：`Point { x: 1, y: 2 }`，零字段为 `Point`。
fn struct_display_expr(name: &str, fields: &[FieldDecl], span: Span) -> Expr {
    if fields.is_empty() {
        return str_expr(name.to_string(), span);
    }
    let mut parts = vec![str_expr(format!("{name} {{ "), span)];
    for (i, f) in fields.iter().enumerate() {
        if i > 0 {
            parts.push(str_expr(", ".to_string(), span));
        }
        parts.push(str_expr(format!("{}: ", f.name), span));
        parts.push(to_string_call(
            field_of(self_expr(span), &f.name, span),
            span,
        ));
    }
    parts.push(str_expr(" }".to_string(), span));
    concat(parts, span)
}

/// 枚举的 `to_string`：`match *self { E::A => "E::A", … }`。
fn enum_display_expr(e: &EnumDecl) -> Expr {
    let span = e.span;
    if e.variants.is_empty() {
        return str_expr(e.name.clone(), span);
    }
    let scrutinee = Expr::new(
        ExprKind::Unary {
            op: UnOp::Deref,
            expr: Box::new(self_expr(span)),
        },
        span,
    );
    let mut arms = Vec::new();
    for v in &e.variants {
        let (pat, body) = match &v.fields {
            VariantFields::Unit => (
                Pat::Variant {
                    path: vec![e.name.clone(), v.name.clone()],
                    fields: None,
                    rest: false,
                },
                str_expr(format!("{}::{}", e.name, v.name), span),
            ),
            VariantFields::Tuple(ts) => {
                if ts.is_empty() {
                    (
                        Pat::Variant {
                            path: vec![e.name.clone(), v.name.clone()],
                            fields: Some(Vec::new()),
                            rest: false,
                        },
                        str_expr(format!("{}::{}()", e.name, v.name), span),
                    )
                } else {
                    let names: Vec<String> = (0..ts.len()).map(|i| format!("p{i}")).collect();
                    let pat = Pat::Variant {
                        path: vec![e.name.clone(), v.name.clone()],
                        fields: Some(
                            names
                                .iter()
                                .map(|n| Pat::Binding(n.clone(), Span::default()))
                                .collect(),
                        ),
                        rest: false,
                    };
                    let mut parts = vec![str_expr(format!("{}::{}(", e.name, v.name), span)];
                    for (i, n) in names.iter().enumerate() {
                        if i > 0 {
                            parts.push(str_expr(", ".to_string(), span));
                        }
                        parts.push(to_string_call(binding_expr(n, span), span));
                    }
                    parts.push(str_expr(")".to_string(), span));
                    (pat, concat(parts, span))
                }
            }
            VariantFields::Struct(fs) => {
                if fs.is_empty() {
                    (
                        Pat::Struct {
                            path: vec![e.name.clone(), v.name.clone()],
                            fields: Vec::new(),
                            rest: false,
                        },
                        str_expr(format!("{}::{}", e.name, v.name), span),
                    )
                } else {
                    let names: Vec<String> = (0..fs.len()).map(|i| format!("p{i}")).collect();
                    let pat = Pat::Struct {
                        path: vec![e.name.clone(), v.name.clone()],
                        fields: fs
                            .iter()
                            .zip(&names)
                            .map(|(f, n)| {
                                (f.name.clone(), Pat::Binding(n.clone(), Span::default()))
                            })
                            .collect(),
                        rest: false,
                    };
                    let mut parts = vec![str_expr(format!("{}::{} {{ ", e.name, v.name), span)];
                    for (i, (f, n)) in fs.iter().zip(&names).enumerate() {
                        if i > 0 {
                            parts.push(str_expr(", ".to_string(), span));
                        }
                        parts.push(str_expr(format!("{}: ", f.name), span));
                        parts.push(to_string_call(binding_expr(n, span), span));
                    }
                    parts.push(str_expr(" }".to_string(), span));
                    (pat, concat(parts, span))
                }
            }
        };
        arms.push(MatchArm {
            pat,
            guard: None,
            body,
            span,
        });
    }
    Expr::new(
        ExprKind::Match {
            scrutinee: Box::new(scrutinee),
            arms,
        },
        span,
    )
}

// ---------------------------------------------------------------------------
// Eq 的表达式：逐字段 `==`，枚举用 `match *self` + 内层 `match *other`
// ---------------------------------------------------------------------------

fn bool_expr(b: bool, span: Span) -> Expr {
    Expr::new(ExprKind::Bool(b), span)
}

fn eq_pair(lhs: Expr, rhs: Expr, span: Span) -> Expr {
    Expr::new(
        ExprKind::Binary {
            op: BinOp::Eq,
            lhs: Box::new(lhs),
            rhs: Box::new(rhs),
        },
        span,
    )
}

/// 若干等式用 `&&` 连起来；空列表得 `true`。
fn all_of(mut parts: Vec<Expr>, span: Span) -> Expr {
    let mut iter = parts.drain(..);
    let mut acc = iter.next().unwrap_or_else(|| bool_expr(true, span));
    for p in iter {
        acc = Expr::new(
            ExprKind::Binary {
                op: BinOp::And,
                lhs: Box::new(acc),
                rhs: Box::new(p),
            },
            span,
        );
    }
    acc
}

fn struct_eq_expr(fields: &[FieldDecl], span: Span) -> Expr {
    let parts: Vec<Expr> = fields
        .iter()
        .map(|f| {
            eq_pair(
                field_of(self_expr(span), &f.name, span),
                field_of(other_expr(span), &f.name, span),
                span,
            )
        })
        .collect();
    if parts.is_empty() {
        bool_expr(true, span)
    } else {
        all_of(parts, span)
    }
}

/// 一个变体的模式：外层用 `p0..` 绑定，内层用 `q0..` 绑定。
fn variant_pat(enum_name: &str, v: &VariantDecl, prefix: &str) -> Pat {
    match &v.fields {
        VariantFields::Unit => Pat::Variant {
            path: vec![enum_name.to_string(), v.name.clone()],
            fields: None,
            rest: false,
        },
        VariantFields::Tuple(ts) => Pat::Variant {
            path: vec![enum_name.to_string(), v.name.clone()],
            fields: Some(
                (0..ts.len())
                    .map(|i| Pat::Binding(format!("{prefix}{i}"), Span::default()))
                    .collect(),
            ),
            rest: false,
        },
        VariantFields::Struct(fs) => Pat::Struct {
            path: vec![enum_name.to_string(), v.name.clone()],
            fields: fs
                .iter()
                .enumerate()
                .map(|(i, f)| {
                    (
                        f.name.clone(),
                        Pat::Binding(format!("{prefix}{i}"), Span::default()),
                    )
                })
                .collect(),
            rest: false,
        },
    }
}

fn field_count(v: &VariantDecl) -> usize {
    match &v.fields {
        VariantFields::Unit => 0,
        VariantFields::Tuple(ts) => ts.len(),
        VariantFields::Struct(fs) => fs.len(),
    }
}

fn enum_eq_expr(e: &EnumDecl) -> Expr {
    let span = e.span;
    if e.variants.is_empty() {
        return bool_expr(true, span);
    }
    let outer_scrut = Expr::new(
        ExprKind::Unary {
            op: UnOp::Deref,
            expr: Box::new(self_expr(span)),
        },
        span,
    );
    let mut outer_arms = Vec::new();
    for v in &e.variants {
        let inner_scrut = Expr::new(
            ExprKind::Unary {
                op: UnOp::Deref,
                expr: Box::new(other_expr(span)),
            },
            span,
        );
        let cmp_parts: Vec<Expr> = (0..field_count(v))
            .map(|i| {
                eq_pair(
                    binding_expr(&format!("p{i}"), span),
                    binding_expr(&format!("q{i}"), span),
                    span,
                )
            })
            .collect();
        let inner_match = Expr::new(
            ExprKind::Match {
                scrutinee: Box::new(inner_scrut),
                arms: vec![
                    MatchArm {
                        pat: variant_pat(&e.name, v, "q"),
                        guard: None,
                        body: all_of(cmp_parts, span),
                        span,
                    },
                    MatchArm {
                        pat: Pat::Wild,
                        guard: None,
                        body: bool_expr(false, span),
                        span,
                    },
                ],
            },
            span,
        );
        outer_arms.push(MatchArm {
            pat: variant_pat(&e.name, v, "p"),
            guard: None,
            body: inner_match,
            span,
        });
    }
    Expr::new(
        ExprKind::Match {
            scrutinee: Box::new(outer_scrut),
            arms: outer_arms,
        },
        span,
    )
}
