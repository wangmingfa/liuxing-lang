//! `#[derive(Eq, Ord, Display, Hash, Json, Hot)]` 的声明期展开。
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
                    let generic = !s.generics.is_empty();
                    let tuple = is_tuple_struct(&s.fields);
                    for tr in &derives {
                        // 泛型具名 / 元组结构体的 Eq、Hash 按字段递归生成并带出参数界限；
                        // 其余派生（Display/Ord/Json/Hot）的 v1 边界保持不变。
                        match tr.as_str() {
                            "Eq" => impls.push(eq_impl_struct(&s)),
                            "Hash" => impls.push(hash_impl_struct(&s)),
                            "Display" if generic => {
                                push_generic_derive_diag(diags, &s.name, tr, s.span)
                            }
                            "Ord" if generic => {
                                push_generic_derive_diag(diags, &s.name, tr, s.span)
                            }
                            "Json" if generic => {
                                push_generic_derive_diag(diags, &s.name, tr, s.span)
                            }
                            "Hot" if generic => {
                                push_generic_derive_diag(diags, &s.name, tr, s.span)
                            }
                            "Display" if tuple => push_tuple_derive_diag(diags, &s.name, s.span),
                            "Ord" if tuple => push_tuple_derive_diag(diags, &s.name, s.span),
                            "Json" if tuple => push_tuple_derive_diag(diags, &s.name, s.span),
                            "Hot" if tuple => push_tuple_derive_diag(diags, &s.name, s.span),
                            "Display" => impls.push(display_impl_struct(&s)),
                            "Ord" => impls.push(ord_impl(&s.name)),
                            "Json" => {
                                if let Some(item) = json_impl_struct(&s, diags) {
                                    impls.push(item);
                                }
                            }
                            "Hot" => {
                                if let Some(items) = hot_impl_struct(&s, diags) {
                                    impls.extend(items);
                                }
                            }
                            _ => {}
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
                    let generic = !e.generics.is_empty();
                    for tr in &derives {
                        match tr.as_str() {
                            "Eq" => impls.push(eq_impl_enum(&e)),
                            "Hash" => impls.push(hash_impl_enum(&e)),
                            "Display" if generic => {
                                push_generic_derive_diag(diags, &e.name, tr, e.span)
                            }
                            "Json" if generic => {
                                push_generic_derive_diag(diags, &e.name, tr, e.span)
                            }
                            "Hot" if generic => {
                                push_generic_derive_diag(diags, &e.name, tr, e.span)
                            }
                            "Ord" if generic => {
                                push_generic_derive_diag(diags, &e.name, tr, e.span)
                            }
                            "Display" => impls.push(display_impl_enum(&e)),
                            "Json" => {
                                if let Some(item) = json_impl_enum(&e, diags) {
                                    impls.push(item);
                                }
                            }
                            "Hot" => {
                                if let Some(items) = hot_impl_enum(&e, diags) {
                                    impls.extend(items);
                                }
                            }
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

fn push_generic_derive_diag(diags: &mut Vec<Diag>, name: &str, tr: &str, span: Span) {
    diags.push(Diag::new(
        "LX0311",
        format!(
            "`#[derive(...)]` v1 暂不支持带泛型参数的类型 `{name}` 派生 `{tr}`；请手写 impl（Eq / Hash 除外）"
        ),
        span,
    ));
}

fn push_tuple_derive_diag(diags: &mut Vec<Diag>, name: &str, span: Span) {
    diags.push(Diag::new(
        "LX0311",
        format!(
            "`#[derive(...)]` v1 暂不支持元组结构体 `{name}` 派生该 trait；请改用具名字段或手写 impl（Eq / Hash 除外）"
        ),
        span,
    ));
}

/// 收集 `#[derive(...)]` 里的 trait 名（保持书写顺序）。未知 / 重复的派生 trait
/// 报 `LX0310` 并返回空列表（这一档的 derive 全部不展开，避免连带报错）。
fn collect_derives(attrs: &[Attr], diags: &mut Vec<Diag>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut ok = true;
    for a in attrs.iter().filter(|a| a.name == "derive") {
        for arg in &a.args {
            if !matches!(
                arg.as_str(),
                "Eq" | "Ord" | "Display" | "Hash" | "Json" | "Hot"
            ) {
                diags.push(Diag::new(
                    "LX0310",
                    format!("未知的派生 trait `{arg}`；目前只支持 `Eq`、`Ord`、`Display`、`Hash`、`Json`、`Hot`"),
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

fn type_path_args(name: &str, generics: &[GenericParam]) -> Type {
    Type::Path {
        path: vec![name.to_string()],
        args: generics.iter().map(|g| type_path(&g.name)).collect(),
    }
}

fn impl_block(name: &str, trait_name: &str, methods: Vec<FnDecl>) -> Item {
    impl_block_generic(name, &[], trait_name, methods)
}

/// 生成 `impl<...> Trait for Name<...>`；泛型参数的界限并入派生 trait 本身，
/// 让逐字段递归调用（`==`、`.hash`）在泛型方法体里可解析。
fn impl_block_generic(
    name: &str,
    generics: &[GenericParam],
    trait_name: &str,
    methods: Vec<FnDecl>,
) -> Item {
    let mut gs: Vec<GenericParam> = generics.to_vec();
    for g in &mut gs {
        let has = g
            .bounds
            .iter()
            .any(|b| b.path.last().map(String::as_str) == Some(trait_name));
        if !has {
            g.bounds.push(TraitRef {
                path: vec![trait_name.to_string()],
                args: Vec::new(),
            });
        }
    }
    Item::Impl(ImplBlock {
        span: Span::default(),
        generics: gs.clone(),
        target: type_path_args(name, &gs),
        trait_path: Some(TraitRef {
            path: vec![trait_name.to_string()],
            args: Vec::new(),
        }),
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
        ty_span: None,
        span: Span::default(),
        label: false,
        optional: false,
        default: None,
    }
}

fn other_param_ty(ty: Type) -> Param {
    Param {
        name: Some("other".to_string()),
        self_kind: None,
        is_mut: false,
        ty: Some(Type::Ref {
            mutable: false,
            inner: Box::new(ty),
        }),
        ty_span: None,
        span: Span::default(),
        label: false,
        optional: false,
        default: None,
    }
}

fn other_param(type_name: &str) -> Param {
    other_param_ty(type_path(type_name))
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
        ret_span: None,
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
    let target = type_path_args(&s.name, &s.generics);
    let m = method(
        "eq",
        vec![self_param(), other_param_ty(target)],
        type_path("bool"),
        body,
        s.span,
    );
    impl_block_generic(&s.name, &s.generics, "Eq", vec![m])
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
    let target = type_path_args(&e.name, &e.generics);
    let m = method(
        "eq",
        vec![self_param(), other_param_ty(target)],
        type_path("bool"),
        body,
        e.span,
    );
    impl_block_generic(&e.name, &e.generics, "Eq", vec![m])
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
        ty_span: None,
        span: Span::default(),
        label: false,
        optional: false,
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
    impl_block_generic(&s.name, &s.generics, "Hash", vec![m])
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
    impl_block_generic(&e.name, &e.generics, "Hash", vec![m])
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

// ---------------------------------------------------------------------------
// Json：JSON 序列化 / 反序列化（v1.4）
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
enum JsonTy {
    Bool,
    I8,
    I16,
    I32,
    I64,
    Isize,
    U8,
    U16,
    U32,
    U64,
    Usize,
    F32,
    F64,
    Str,
    Json,
    Option(Box<JsonTy>),
    Vec(Box<JsonTy>),
    Named(String),
}

impl JsonTy {
    fn from_ast(ty: &Type) -> Result<JsonTy, String> {
        match ty {
            Type::Path { path, args } => {
                let last = path.last().map(String::as_str).unwrap_or("");
                if path.len() == 1 && last == "Option" {
                    if args.len() == 1 {
                        return Ok(JsonTy::Option(Box::new(JsonTy::from_ast(&args[0])?)));
                    }
                    return Err(format!("`{}` 需要且只能有一个类型实参", ty.render()));
                }
                if path.len() == 1 && last == "Vec" {
                    if args.len() == 1 {
                        return Ok(JsonTy::Vec(Box::new(JsonTy::from_ast(&args[0])?)));
                    }
                    return Err(format!("`{}` 需要且只能有一个类型实参", ty.render()));
                }
                if !args.is_empty() {
                    return Err(format!("泛型类型 `{}` 不受支持", ty.render()));
                }
                let full = path.join("::");
                let rendered = ty.render();
                Ok(match full.as_str() {
                    "bool" => JsonTy::Bool,
                    "i8" => JsonTy::I8,
                    "i16" => JsonTy::I16,
                    "i32" => JsonTy::I32,
                    "i64" => JsonTy::I64,
                    "isize" => JsonTy::Isize,
                    "u8" => JsonTy::U8,
                    "u16" => JsonTy::U16,
                    "u32" => JsonTy::U32,
                    "u64" => JsonTy::U64,
                    "usize" => JsonTy::Usize,
                    "f32" => JsonTy::F32,
                    "f64" => JsonTy::F64,
                    "str" => JsonTy::Str,
                    "Json" | "core::json::Json" => JsonTy::Json,
                    "char" | "i128" | "u128" => {
                        return Err(format!("类型 `{}` 不受 Json 派生支持", ty.render()));
                    }
                    _ => JsonTy::Named(rendered),
                })
            }
            _ => Err(format!("`{}` 不受支持", ty.render())),
        }
    }

    fn lx_type(&self) -> String {
        match self {
            JsonTy::Bool => "bool".to_string(),
            JsonTy::I8 => "i8".to_string(),
            JsonTy::I16 => "i16".to_string(),
            JsonTy::I32 => "i32".to_string(),
            JsonTy::I64 => "i64".to_string(),
            JsonTy::Isize => "isize".to_string(),
            JsonTy::U8 => "u8".to_string(),
            JsonTy::U16 => "u16".to_string(),
            JsonTy::U32 => "u32".to_string(),
            JsonTy::U64 => "u64".to_string(),
            JsonTy::Usize => "usize".to_string(),
            JsonTy::F32 => "f32".to_string(),
            JsonTy::F64 => "f64".to_string(),
            JsonTy::Str => "str".to_string(),
            JsonTy::Json => "core::json::Json".to_string(),
            JsonTy::Option(inner) => {
                let t = inner.lx_type();
                if t.ends_with('?') {
                    format!("({t})?")
                } else {
                    format!("{t}?")
                }
            }
            JsonTy::Vec(inner) => format!("Vec<{}>", inner.lx_type()),
            JsonTy::Named(name) => name.clone(),
        }
    }

    fn decode_helper(&self) -> Option<&'static str> {
        Some(match self {
            JsonTy::Bool => "decode_bool",
            JsonTy::I8 => "decode_i8",
            JsonTy::I16 => "decode_i16",
            JsonTy::I32 => "decode_i32",
            JsonTy::I64 => "decode_i64",
            JsonTy::Isize => "decode_isize",
            JsonTy::U8 => "decode_u8",
            JsonTy::U16 => "decode_u16",
            JsonTy::U32 => "decode_u32",
            JsonTy::U64 => "decode_u64",
            JsonTy::Usize => "decode_usize",
            JsonTy::F32 => "decode_f32",
            JsonTy::F64 => "decode_f64",
            JsonTy::Str => "decode_str",
            _ => return None,
        })
    }
}

struct JsonGen {
    next: usize,
}

impl JsonGen {
    fn new() -> JsonGen {
        JsonGen { next: 0 }
    }

    fn fresh(&mut self, base: &str) -> String {
        let id = self.next;
        self.next += 1;
        format!("__lx_{base}_{id}")
    }

    /// 生成把 `val`（类型 T 的值位置表达式）编码成 `core::json::Json` 的表达式。
    fn encode(&mut self, ty: &JsonTy, val: &str) -> String {
        if let Some(inner) = ty_opt(ty) {
            let b = self.fresh("some");
            let inner_expr = self.encode(inner, &b);
            return format!(
                "match &{val} {{\n    Some({b}) => {inner_expr},\n    None => core::json::Json::Null\n}}"
            );
        }
        if let Some(inner) = ty_vec(ty) {
            let arr = self.fresh("arr");
            let i = self.fresh("i");
            let elem = format!("{val}[{i}]");
            let push = self.encode(inner, &elem);
            return format!(
                "{{\n    let mut {arr}: Vec<core::json::Json> = Vec::new()\n    let mut {i}: usize = 0\n    while {i} < {val}.len() {{\n        {arr}.push({push})\n        {i} = {i} + 1\n    }}\n    core::json::Json::Array({arr})\n}}"
            );
        }
        match ty {
            JsonTy::Bool => format!("core::json::Json::Bool({val})"),
            JsonTy::Str => format!("core::json::Json::Str({val})"),
            JsonTy::I8 | JsonTy::I16 | JsonTy::I32 | JsonTy::I64 | JsonTy::Isize => {
                format!("core::json::number_i64(({val}) as i64)")
            }
            JsonTy::U8 | JsonTy::U16 | JsonTy::U32 | JsonTy::U64 | JsonTy::Usize => {
                format!("core::json::number_u64(({val}) as u64)")
            }
            JsonTy::F32 | JsonTy::F64 => format!("core::json::number_f64(({val}) as f64)"),
            JsonTy::Json => format!("core::json::clone_json(&{val})"),
            JsonTy::Named(_) => format!("{val}.to_json()"),
            JsonTy::Option(_) | JsonTy::Vec(_) => unreachable!(),
        }
    }

    /// 生成把 `val`（`&Json` 表达式）解码为 T 的表达式；失败时 `return Err`。
    fn decode(&mut self, ty: &JsonTy, val: &str, path: &str) -> String {
        if let Some(inner) = ty_opt(ty) {
            let inner_expr = self.decode(inner, val, path);
            return format!(
                "match {val} {{\n    core::json::Json::Null => None,\n    _ => Some({inner_expr})\n}}"
            );
        }
        if let Some(inner) = ty_vec(ty) {
            let arr = self.fresh("items");
            let out = self.fresh("out");
            let i = self.fresh("i");
            let ep = self.fresh("ep");
            let el = self.fresh("el");
            let elem_val = format!("&{arr}[{i}]");
            let elem_expr = self.decode(inner, &elem_val, &ep);
            let inner_ty = inner.lx_type();
            return format!(
                "{{\n    match {val} {{\n        core::json::Json::Array({arr}) => {{\n            let mut {out}: Vec<{inner_ty}> = Vec::new()\n            let mut {i}: usize = 0\n            while {i} < {arr}.len() {{\n                let {ep}: str = {path} + \"[\" + to_string({i}) + \"]\"\n                let {el}: {inner_ty} = {elem_expr}\n                {out}.push({el})\n                {i} = {i} + 1\n            }}\n            {out}\n        }},\n        _ => {{ raise core::json::decode_error({path}, \"期望数组\") }}\n    }}\n}}"
            );
        }
        if let JsonTy::Json = ty {
            return format!("core::json::clone_json({val})");
        }
        if let JsonTy::Named(name) = ty {
            let d = self.fresh("d");
            let e = self.fresh("e");
            let _ = (d, e);
            return format!("{name}::from_json_at({val}, {path}) or {{ raise e }}");
        }
        let helper = ty.decode_helper().expect("scalar helper");
        let d = self.fresh("d");
        let e = self.fresh("e");
        let _ = (d, e);
        format!("core::json::{helper}({val}, {path}) or {{ raise e }}")
    }
}

fn ty_opt(ty: &JsonTy) -> Option<&JsonTy> {
    match ty {
        JsonTy::Option(inner) => Some(inner),
        _ => None,
    }
}

fn ty_vec(ty: &JsonTy) -> Option<&JsonTy> {
    match ty {
        JsonTy::Vec(inner) => Some(inner),
        _ => None,
    }
}

/// 用合成源码生成 `impl T { to_json / from_json / from_json_at }`。
/// 所有合成 token 的 span 统一指向原类型声明，诊断不会落到虚拟源码上。
fn json_impl_from_source(
    name: &str,
    span: Span,
    to_json_body: &str,
    from_json_at_body: &str,
    diags: &mut Vec<Diag>,
) -> Option<Item> {
    let src = format!(
        "impl {name} {{\n    fn to_json(&self): core::json::Json {{\n{to_json_body}    }}\n    fn from_json(__lx_j: &core::json::Json): {name} raise core::json::JsonDecodeError {{\n        return {name}::from_json_at(__lx_j, \"$\") or {{ raise e }}\n    }}\n    fn from_json_at(__lx_v: &core::json::Json, __lx_path: str): {name} raise core::json::JsonDecodeError {{\n{from_json_at_body}    }}\n}}\n"
    );
    let mut toks = crate::lexer::lex(&src, &mut Vec::new());
    // 合成 token 的起点统一指向原类型声明，但每个 token 给一个唯一的 end：
    // sema / lower / fcache 有多张表以 span 为键（raise_sites、lowered、
    // 自动提升等），若所有合成 token 共用同一 span，同一段派生代码里多个
    // 调用/`or` 会互相覆盖，导致把普通调用误包 Try、`or` 只展开一次等。
    for (i, t) in toks.iter_mut().enumerate() {
        t.span = Span::new(span.start, span.end.saturating_add(i));
    }
    let mut items = crate::parser::parse_program_no_derive(&toks, diags).items;
    items.pop()
}

fn json_impl_struct(s: &StructDecl, diags: &mut Vec<Diag>) -> Option<Item> {
    let mut fields: Vec<(String, JsonTy)> = Vec::new();
    let mut ok = true;
    for f in &s.fields {
        match JsonTy::from_ast(&f.ty) {
            Ok(ty) => fields.push((f.name.clone(), ty)),
            Err(msg) => {
                diags.push(Diag::new(
                    "LX0311",
                    format!(
                        "`#[derive(Json)]` 不支持字段 `{}.{}` 的类型：{msg}；支持 bool/整数/浮点/str/Json/Option/Vec 及已派生 Json 的具名类型",
                        s.name, f.name
                    ),
                    s.span,
                ));
                ok = false;
            }
        }
    }
    if !ok {
        return None;
    }
    let mut g = JsonGen::new();
    let mut enc = String::new();
    enc.push_str("        let mut __lx_pairs: Vec<(str, core::json::Json)> = Vec::new()\n");
    for (fname, ty) in &fields {
        let expr = g.encode(ty, &format!("self.{fname}"));
        let v = g.fresh("val");
        enc.push_str(&format!(
            "        let {v}: core::json::Json = {expr}\n        __lx_pairs.push((\"{fname}\", {v}))\n"
        ));
    }
    enc.push_str("        return core::json::Json::Object(__lx_pairs)\n");

    let mut init = String::new();
    let mut dec = String::new();
    dec.push_str("        match __lx_v {\n            core::json::Json::Object(_) => {\n");
    for (fname, ty) in &fields {
        let p = g.fresh("p");
        let fv = g.fresh("fv");
        let field = g.fresh("f");
        let tyname = ty.lx_type();
        let expr = g.decode(ty, &fv, &p);
        let missing = if matches!(ty, JsonTy::Option(_)) {
            "None".to_string()
        } else {
            format!("{{ raise core::json::decode_error({p}, \"缺少字段\") }}")
        };
        dec.push_str(&format!(
            "                let {p}: str = __lx_path + \".{fname}\"\n                let {field}: {tyname} = match __lx_v.get(\"{fname}\") {{\n                    Some({fv}) => {expr},\n                    None => {missing}\n                }}\n"
        ));
        init.push_str(&format!("{fname}: {field}, "));
    }
    dec.push_str(&format!(
        "                return {} {{ {init}}}\n            }},\n            _ => {{ raise core::json::decode_error(__lx_path, \"期望对象\") }}\n        }}\n",
        s.name
    ));
    json_impl_from_source(&s.name, s.span, &enc, &dec, diags)
}

enum JsonVariant {
    Unit,
    Tuple(Vec<JsonTy>),
    Struct(Vec<(String, JsonTy)>),
}

fn json_impl_enum(e: &EnumDecl, diags: &mut Vec<Diag>) -> Option<Item> {
    let mut variants: Vec<(String, JsonVariant)> = Vec::new();
    let mut ok = true;
    for v in &e.variants {
        match &v.fields {
            VariantFields::Unit => variants.push((v.name.clone(), JsonVariant::Unit)),
            VariantFields::Tuple(ts) => {
                let mut tys = Vec::new();
                for (idx, t) in ts.iter().enumerate() {
                    match JsonTy::from_ast(t) {
                        Ok(ty) => tys.push(ty),
                        Err(msg) => {
                            diags.push(Diag::new(
                                "LX0311",
                                format!(
                                    "`#[derive(Json)]` 不支持变体 `{}::{}` 第 {idx} 个载荷的类型：{msg}；支持 bool/整数/浮点/str/Json/Option/Vec 及已派生 Json 的具名类型",
                                    e.name, v.name
                                ),
                                e.span,
                            ));
                            ok = false;
                        }
                    }
                }
                variants.push((v.name.clone(), JsonVariant::Tuple(tys)));
            }
            VariantFields::Struct(fs) => {
                let mut tys = Vec::new();
                for f in fs {
                    match JsonTy::from_ast(&f.ty) {
                        Ok(ty) => tys.push((f.name.clone(), ty)),
                        Err(msg) => {
                            diags.push(Diag::new(
                                "LX0311",
                                format!(
                                    "`#[derive(Json)]` 不支持变体 `{}::{}` 字段 `{}` 的类型：{msg}；支持 bool/整数/浮点/str/Json/Option/Vec 及已派生 Json 的具名类型",
                                    e.name, v.name, f.name
                                ),
                                e.span,
                            ));
                            ok = false;
                        }
                    }
                }
                variants.push((v.name.clone(), JsonVariant::Struct(tys)));
            }
        }
    }
    if !ok {
        return None;
    }
    let mut g = JsonGen::new();
    // to_json
    let mut enc = String::new();
    enc.push_str("        let __lx_out: core::json::Json = match *self {\n");
    for (vname, v) in &variants {
        match v {
            JsonVariant::Unit => {
                enc.push_str(&format!(
                    "            {}::{vname} => core::json::Json::Str(\"{vname}\"),\n",
                    e.name
                ));
            }
            JsonVariant::Tuple(ts) if ts.is_empty() => {
                enc.push_str(&format!(
                    "            {}::{vname}() => core::json::Json::Str(\"{vname}\"),\n",
                    e.name
                ));
            }
            JsonVariant::Struct(fs) if fs.is_empty() => {
                enc.push_str(&format!(
                    "            {}::{vname} {{}} => core::json::Json::Str(\"{vname}\"),\n",
                    e.name
                ));
            }
            JsonVariant::Tuple(ts) => {
                let names: Vec<String> = (0..ts.len()).map(|_| g.fresh("p")).collect();
                let pat = format!("{}::{vname}({})", e.name, names.join(", "));
                let payload = if ts.len() == 1 {
                    g.encode(&ts[0], &names[0])
                } else {
                    let arr = g.fresh("arr");
                    let mut body = format!(
                        "{{\n                let mut {arr}: Vec<core::json::Json> = Vec::new()\n"
                    );
                    for (idx, ty) in ts.iter().enumerate() {
                        let expr = g.encode(ty, &names[idx]);
                        body.push_str(&format!("                {arr}.push({expr})\n"));
                    }
                    body.push_str(&format!(
                        "                core::json::Json::Array({arr})\n            }}"
                    ));
                    body
                };
                let outer = g.fresh("pairs");
                enc.push_str(&format!(
                    "            {pat} => {{\n                let mut {outer}: Vec<(str, core::json::Json)> = Vec::new()\n                {outer}.push((\"{vname}\", {payload}))\n                core::json::Json::Object({outer})\n            }},\n"
                ));
            }
            JsonVariant::Struct(fs) => {
                let names: Vec<String> = (0..fs.len()).map(|_| g.fresh("p")).collect();
                let pat_fields: Vec<String> = fs
                    .iter()
                    .zip(&names)
                    .map(|((fname, _), n)| format!("{fname}: {n}"))
                    .collect();
                let pat = format!("{}::{vname} {{ {} }}", e.name, pat_fields.join(", "));
                let inner = g.fresh("in");
                let outer = g.fresh("pairs");
                let mut body = format!(
                    "{{\n                let mut {inner}: Vec<(str, core::json::Json)> = Vec::new()\n"
                );
                for (idx, (fname, ty)) in fs.iter().enumerate() {
                    let expr = g.encode(ty, &names[idx]);
                    body.push_str(&format!(
                        "                {inner}.push((\"{fname}\", {expr}))\n"
                    ));
                }
                body.push_str(&format!(
                    "                let mut {outer}: Vec<(str, core::json::Json)> = Vec::new()\n                {outer}.push((\"{vname}\", core::json::Json::Object({inner})))\n                core::json::Json::Object({outer})\n            }}"
                ));
                enc.push_str(&format!("            {pat} => {body},\n"));
            }
        }
    }
    enc.push_str("        }\n        return __lx_out\n");

    // from_json_at
    let mut dec = String::new();
    dec.push_str("        match __lx_v {\n            core::json::Json::Str(__lx_tag) => {\n                match __lx_tag {\n");
    for (vname, v) in &variants {
        let ctor = match v {
            JsonVariant::Unit => format!("{}::{vname}", e.name),
            JsonVariant::Tuple(ts) if ts.is_empty() => format!("{}::{vname}()", e.name),
            JsonVariant::Struct(fs) if fs.is_empty() => format!("{}::{vname} {{}}", e.name),
            _ => continue,
        };
        dec.push_str(&format!(
            "                    \"{vname}\" => {{ return {ctor} }},\n"
        ));
    }
    dec.push_str("                    _ => { raise core::json::decode_error(__lx_path, \"未知枚举变体\") }\n                }\n            },\n");
    dec.push_str("            core::json::Json::Object(__lx_pairs) => {\n                if __lx_pairs.len() != 1 {\n                    raise core::json::decode_error(__lx_path, \"期望单键对象\")\n                }\n                let __lx_pair = &__lx_pairs[0]\n                let __lx_tag: str = __lx_pair.0\n                let __lx_payload: &core::json::Json = &__lx_pair.1\n                match __lx_tag {\n");
    for (vname, v) in &variants {
        match v {
            JsonVariant::Unit => continue,
            JsonVariant::Tuple(ts) if ts.is_empty() => continue,
            JsonVariant::Struct(fs) if fs.is_empty() => continue,
            JsonVariant::Tuple(ts) if ts.len() == 1 => {
                let p = g.fresh("p");
                let d = g.fresh("f");
                let expr = g.decode(&ts[0], "__lx_payload", &p);
                let tyname = ts[0].lx_type();
                dec.push_str(&format!(
                    "                    \"{vname}\" => {{\n                        let {p}: str = __lx_path + \".{vname}\"\n                        let {d}: {tyname} = {expr}\n                        return {}::{vname}({d})\n                    }},\n",
                    e.name
                ));
            }
            JsonVariant::Tuple(ts) => {
                let p = g.fresh("p");
                let arr = g.fresh("items");
                let mut lines = format!(
                    "                    \"{vname}\" => {{\n                        let {p}: str = __lx_path + \".{vname}\"\n                        match __lx_payload {{\n                            core::json::Json::Array({arr}) => {{\n                                if {arr}.len() != {} {{\n                                    raise core::json::decode_error({p}, \"期望 {} 个元素的数组\")\n                                }}\n",
                    ts.len(),
                    ts.len()
                );
                let mut el_names = Vec::new();
                for (idx, ty) in ts.iter().enumerate() {
                    let ep = g.fresh("ep");
                    let el = g.fresh("el");
                    let tyname = ty.lx_type();
                    let expr = g.decode(ty, &format!("&{arr}[{idx}]"), &ep);
                    lines.push_str(&format!(
                        "                                let {ep}: str = {p} + \"[{idx}]\"\n                                let {el}: {tyname} = {expr}\n"
                    ));
                    el_names.push(el);
                }
                lines.push_str(&format!(
                    "                                return {}::{vname}({})\n                            }},\n                            _ => {{ raise core::json::decode_error({p}, \"期望数组\") }}\n                        }}\n                    }},\n",
                    e.name,
                    el_names.join(", ")
                ));
                dec.push_str(&lines);
            }
            JsonVariant::Struct(fs) => {
                let p = g.fresh("p");
                let mut lines = format!(
                    "                    \"{vname}\" => {{\n                        let {p}: str = __lx_path + \".{vname}\"\n                        match __lx_payload {{\n                            core::json::Json::Object(_) => {{\n"
                );
                let mut init = String::new();
                for (fname, ty) in fs {
                    let fp = g.fresh("fp");
                    let fv = g.fresh("fv");
                    let field = g.fresh("f");
                    let tyname = ty.lx_type();
                    let expr = g.decode(ty, &fv, &fp);
                    let missing = if matches!(ty, JsonTy::Option(_)) {
                        "None".to_string()
                    } else {
                        format!("{{ raise core::json::decode_error({fp}, \"缺少字段\") }}")
                    };
                    lines.push_str(&format!(
                        "                                let {fp}: str = {p} + \".{fname}\"\n                                let {field}: {tyname} = match __lx_payload.get(\"{fname}\") {{\n                                    Some({fv}) => {expr},\n                                    None => {missing}\n                                }}\n"
                    ));
                    init.push_str(&format!("{fname}: {field}, "));
                }
                lines.push_str(&format!(
                    "                                return {}::{vname} {{ {init}}}\n                            }},\n                            _ => {{ raise core::json::decode_error({p}, \"期望对象\") }}\n                        }}\n                    }},\n",
                    e.name
                ));
                dec.push_str(&lines);
            }
        }
    }
    dec.push_str("                    _ => { raise core::json::decode_error(__lx_path, \"未知枚举变体\") }\n                }\n            },\n            _ => { raise core::json::decode_error(__lx_path, \"期望枚举标记（字符串或单键对象）\") }\n        }\n");
    json_impl_from_source(&e.name, e.span, &enc, &dec, diags)
}

// ---------------------------------------------------------------------------
// Hot：lx::hot 快照自动编解码（v1）
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
enum HotTy {
    Bool,
    I8,
    I16,
    I32,
    I64,
    Isize,
    U8,
    U16,
    U32,
    U64,
    Usize,
    F32,
    F64,
    Char,
    Str,
    ResourceId,
    Option(Box<HotTy>),
    Vec(Box<HotTy>),
    Bytes,
    Set(Box<HotTy>),
    Map(Box<HotTy>, Box<HotTy>),
    Tuple(Vec<HotTy>),
    Named(String),
}

impl HotTy {
    fn from_ast(ty: &Type) -> Result<HotTy, String> {
        match ty {
            Type::Path { path, args } => {
                let last = path.last().map(String::as_str).unwrap_or("");
                if path.len() == 1 && (last == "Option" || last == "Vec" || last == "Set") {
                    if args.len() == 1 {
                        let inner = HotTy::from_ast(&args[0])?;
                        return Ok(match last {
                            "Option" => HotTy::Option(Box::new(inner)),
                            "Vec" => {
                                if matches!(inner, HotTy::U8) {
                                    HotTy::Bytes
                                } else {
                                    HotTy::Vec(Box::new(inner))
                                }
                            }
                            _ => HotTy::Set(Box::new(inner)),
                        });
                    }
                    return Err(format!("`{}` 需要且只能有一个类型实参", ty.render()));
                }
                if path.len() == 1 && last == "Map" {
                    if args.len() == 2 {
                        return Ok(HotTy::Map(
                            Box::new(HotTy::from_ast(&args[0])?),
                            Box::new(HotTy::from_ast(&args[1])?),
                        ));
                    }
                    return Err(format!("`{}` 需要且只能有两个类型实参", ty.render()));
                }
                if !args.is_empty() {
                    return Err(format!("泛型类型 `{}` 不受支持", ty.render()));
                }
                let full = path.join("::");
                let rendered = ty.render();
                Ok(match full.as_str() {
                    "bool" => HotTy::Bool,
                    "i8" => HotTy::I8,
                    "i16" => HotTy::I16,
                    "i32" => HotTy::I32,
                    "i64" => HotTy::I64,
                    "isize" => HotTy::Isize,
                    "u8" => HotTy::U8,
                    "u16" => HotTy::U16,
                    "u32" => HotTy::U32,
                    "u64" => HotTy::U64,
                    "usize" => HotTy::Usize,
                    "f32" => HotTy::F32,
                    "f64" => HotTy::F64,
                    "char" => HotTy::Char,
                    "str" => HotTy::Str,
                    "ResourceId" | "lx::hot::ResourceId" | "core::hot::ResourceId" => {
                        HotTy::ResourceId
                    }
                    _ => HotTy::Named(rendered),
                })
            }
            Type::Tuple(items) => {
                if items.is_empty() {
                    return Err("不支持空元组类型 `()`".to_string());
                }
                let mut elems = Vec::new();
                for item in items {
                    elems.push(HotTy::from_ast(item)?);
                }
                Ok(HotTy::Tuple(elems))
            }
            _ => Err(format!("`{}` 不受支持", ty.render())),
        }
    }

    fn lx_type(&self) -> String {
        match self {
            HotTy::Bool => "bool".to_string(),
            HotTy::I8 => "i8".to_string(),
            HotTy::I16 => "i16".to_string(),
            HotTy::I32 => "i32".to_string(),
            HotTy::I64 => "i64".to_string(),
            HotTy::Isize => "isize".to_string(),
            HotTy::U8 => "u8".to_string(),
            HotTy::U16 => "u16".to_string(),
            HotTy::U32 => "u32".to_string(),
            HotTy::U64 => "u64".to_string(),
            HotTy::Usize => "usize".to_string(),
            HotTy::F32 => "f32".to_string(),
            HotTy::F64 => "f64".to_string(),
            HotTy::Char => "char".to_string(),
            HotTy::Str => "str".to_string(),
            HotTy::ResourceId => "lx::hot::ResourceId".to_string(),
            HotTy::Option(inner) => {
                let t = inner.lx_type();
                if t.ends_with('?') {
                    format!("({t})?")
                } else {
                    format!("{t}?")
                }
            }
            HotTy::Vec(inner) => format!("Vec<{}>", inner.lx_type()),
            HotTy::Bytes => "Vec<u8>".to_string(),
            HotTy::Set(inner) => format!("Set<{}>", inner.lx_type()),
            HotTy::Map(k, v) => format!("Map<{}, {}>", k.lx_type(), v.lx_type()),
            HotTy::Tuple(items) => {
                let inner: Vec<String> = items.iter().map(|t| t.lx_type()).collect();
                format!("({})", inner.join(", "))
            }
            HotTy::Named(name) => name.clone(),
        }
    }

    fn missing_default(&self) -> Option<String> {
        Some(match self {
            HotTy::Bool => "false".to_string(),
            HotTy::I8
            | HotTy::I16
            | HotTy::I32
            | HotTy::I64
            | HotTy::Isize
            | HotTy::U8
            | HotTy::U16
            | HotTy::U32
            | HotTy::U64
            | HotTy::Usize => "0".to_string(),
            HotTy::F32 | HotTy::F64 => "0.0".to_string(),
            HotTy::Char => "'\\0'".to_string(),
            HotTy::Str => "\"\"".to_string(),
            HotTy::ResourceId => "lx::hot::ResourceId::new(0)".to_string(),
            HotTy::Option(_) => "None".to_string(),
            HotTy::Vec(_) | HotTy::Bytes => "Vec::new()".to_string(),
            HotTy::Set(_) => "Set::new()".to_string(),
            HotTy::Map(_, _) => "Map::new()".to_string(),
            HotTy::Tuple(_) | HotTy::Named(_) => return None,
        })
    }
}

struct HotGen {
    next: usize,
}

impl HotGen {
    fn new() -> HotGen {
        HotGen { next: 0 }
    }

    fn fresh(&mut self, base: &str) -> String {
        let id = self.next;
        self.next += 1;
        format!("lxh_{base}_{id}")
    }

    fn encode(&mut self, ty: &HotTy, val: &str) -> String {
        match ty {
            HotTy::Bool => format!("lx::hot::Encoder::from_bool({val})"),
            HotTy::I8 | HotTy::I16 | HotTy::I32 | HotTy::I64 | HotTy::Isize => {
                format!("lx::hot::Encoder::from_i64(({val}) as i64)")
            }
            HotTy::U8 | HotTy::U16 | HotTy::U32 | HotTy::U64 | HotTy::Usize => {
                format!("lx::hot::Encoder::from_u64(({val}) as u64)")
            }
            HotTy::F32 => format!("lx::hot::Encoder::from_f32({val})"),
            HotTy::F64 => format!("lx::hot::Encoder::from_f64({val})"),
            HotTy::Char => format!("lx::hot::Encoder::from_u64((({val} as u32) as u64))"),
            HotTy::Str => format!("lx::hot::Encoder::from_str({val})"),
            HotTy::ResourceId => format!("lx::hot::Encoder::from_u64({val}.id())"),
            HotTy::Option(inner) => {
                let b = self.fresh("some");
                let inner_expr = self.encode(inner, &b);
                format!(
                    "match &{val} {{\n    Some({b}) => lx::hot::Encoder::some({inner_expr}),\n    None => lx::hot::Encoder::none()\n}}"
                )
            }
            HotTy::Bytes => format!("lx::hot::Encoder::from_bytes(&{val}[..])"),
            HotTy::Vec(inner) => {
                let out = self.fresh("vec");
                let i = self.fresh("i");
                let elem = format!("{val}[{i}]");
                let push = self.encode(inner, &elem);
                format!(
                    "{{\n    let mut {out} = lx::hot::Encoder::seq()\n    let mut {i}: usize = 0\n    while {i} < {val}.len() {{\n        let lxh_e = {push}\n        {out}.push_value(lxh_e)\n        {i} = {i} + 1\n    }}\n    {out}\n}}"
                )
            }
            HotTy::Set(inner) => {
                let out = self.fresh("set");
                let x = self.fresh("x");
                let inner_expr = self.encode(inner, &x);
                format!(
                    "{{\n    let mut {out} = lx::hot::Encoder::set()\n    for {x} in {val}.iter() {{\n        let lxh_e = {inner_expr}\n        {out}.push_value(lxh_e)\n    }}\n    {out}\n}}"
                )
            }
            HotTy::Map(kty, vty) => {
                let out = self.fresh("map");
                let p = self.fresh("p");
                let kx = self.encode(kty, &format!("{p}.0"));
                let vx = self.encode(vty, &format!("{p}.1"));
                format!(
                    "{{\n    let mut {out} = lx::hot::Encoder::map()\n    for {p} in {val}.pairs() {{\n        let lxh_k = {kx}\n        let lxh_v = {vx}\n        {out}.put_entry(lxh_k, lxh_v)\n    }}\n    {out}\n}}"
                )
            }
            HotTy::Tuple(items) => {
                let out = self.fresh("tup");
                let tupv = self.fresh("tupv");
                let mut body = format!(
                    "{{\n    let {tupv} = &{val}\n    let mut {out} = lx::hot::Encoder::seq()\n"
                );
                for (idx, item) in items.iter().enumerate() {
                    let elem = self.encode(item, &format!("{tupv}.{idx}"));
                    let ev = self.fresh("te");
                    body.push_str(&format!(
                        "    let {ev} = {elem}\n    {out}.push_value({ev})\n"
                    ));
                }
                body.push_str(&format!("    {out}\n}}"));
                body
            }
            HotTy::Named(_) => format!("{val}.lx_hot_encode()"),
        }
    }

    fn decode(&mut self, ty: &HotTy, val: &str) -> String {
        let v = if val.starts_with('&') {
            format!("({val})")
        } else {
            format!("(&{val})")
        };
        match ty {
            HotTy::Bool => format!("{v}.as_bool() or {{ raise e }}"),
            HotTy::I8 => format!("(({v}.as_i64() or {{ raise e }}) as i8)"),
            HotTy::I16 => format!("(({v}.as_i64() or {{ raise e }}) as i16)"),
            HotTy::I32 => format!("(({v}.as_i64() or {{ raise e }}) as i32)"),
            HotTy::I64 => format!("({v}.as_i64() or {{ raise e }})"),
            HotTy::Isize => format!("(({v}.as_i64() or {{ raise e }}) as isize)"),
            HotTy::U8 => format!("(({v}.as_u64() or {{ raise e }}) as u8)"),
            HotTy::U16 => format!("(({v}.as_u64() or {{ raise e }}) as u16)"),
            HotTy::U32 => format!("(({v}.as_u64() or {{ raise e }}) as u32)"),
            HotTy::U64 => format!("({v}.as_u64() or {{ raise e }})"),
            HotTy::Usize => format!("(({v}.as_u64() or {{ raise e }}) as usize)"),
            HotTy::F32 => format!("{v}.as_f32() or {{ raise e }}"),
            HotTy::F64 => format!("{v}.as_f64() or {{ raise e }}"),
            HotTy::Char => format!("((({v}.as_u64() or {{ raise e }}) as u32) as char)"),
            HotTy::Str => format!("{v}.as_str() or {{ raise e }}"),
            HotTy::ResourceId => {
                format!("lx::hot::ResourceId::new({v}.as_u64() or {{ raise e }})")
            }
            HotTy::Option(inner) => {
                let d = self.fresh("opt");
                let some = self.fresh("some");
                let inner_d = self.fresh("id");
                let inner_e = self.decode(inner, &format!("&{inner_d}"));
                format!(
                    "{{\n    let {d} = {v}\n    let {some} = {d}.option_some() or {{ raise e }}\n    if {some} {{\n        let {inner_d} = {d}.option_value() or {{ raise e }}\n        Some({inner_e})\n    }} else {{\n        None\n    }}\n}}"
                )
            }
            HotTy::Bytes => format!("{v}.as_bytes() or {{ raise e }}"),
            HotTy::Vec(inner) => {
                let out = self.fresh("vec");
                let n = self.fresh("n");
                let i = self.fresh("i");
                let d = self.fresh("item");
                let inner_e = self.decode(inner, &format!("&{d}"));
                let inner_ty = inner.lx_type();
                format!(
                    "{{\n    {v}.expect_kind(lx::hot::TAG_SEQ, \"seq\") or {{ raise e }}\n    let {n} = {v}.len() or {{ raise e }}\n    let mut {out}: Vec<{inner_ty}> = Vec::new()\n    let mut {i}: usize = 0\n    while {i} < {n} {{\n        let {d} = {v}.index({i}) or {{ raise e }}\n        let lxh_item: {inner_ty} = {inner_e}\n        {out}.push(lxh_item)\n        {i} = {i} + 1\n    }}\n    {out}\n}}"
                )
            }
            HotTy::Set(inner) => {
                let out = self.fresh("set");
                let n = self.fresh("n");
                let i = self.fresh("i");
                let d = self.fresh("item");
                let inner_e = self.decode(inner, &format!("&{d}"));
                let inner_ty = inner.lx_type();
                format!(
                    "{{\n    {v}.expect_kind(lx::hot::TAG_SET, \"set\") or {{ raise e }}\n    let {n} = {v}.len() or {{ raise e }}\n    let mut {out}: Set<{inner_ty}> = Set::new()\n    let mut {i}: usize = 0\n    while {i} < {n} {{\n        let {d} = {v}.index({i}) or {{ raise e }}\n        let lxh_item: {inner_ty} = {inner_e}\n        let lxh_added = {out}.insert(lxh_item)\n        {i} = {i} + 1\n    }}\n    {out}\n}}"
                )
            }
            HotTy::Map(kty, vty) => {
                let out = self.fresh("map");
                let n = self.fresh("n");
                let i = self.fresh("i");
                let kd = self.fresh("k");
                let vd = self.fresh("v");
                let ke = self.decode(kty, &format!("&{kd}"));
                let ve = self.decode(vty, &format!("&{vd}"));
                let kt = kty.lx_type();
                let vt = vty.lx_type();
                format!(
                    "{{\n    {v}.expect_kind(lx::hot::TAG_MAP, \"map\") or {{ raise e }}\n    let {n} = {v}.len() or {{ raise e }}\n    let mut {out}: Map<{kt}, {vt}> = Map::new()\n    let mut {i}: usize = 0\n    while {i} < {n} {{\n        let ({kd}, {vd}) = {v}.entry({i}) or {{ raise e }}\n        let lxh_key: {kt} = {ke}\n        let lxh_val: {vt} = {ve}\n        let lxh_old = {out}.insert(lxh_key, lxh_val)\n        {i} = {i} + 1\n    }}\n    {out}\n}}"
                )
            }
            HotTy::Tuple(items) => {
                let n = self.fresh("n");
                let mut body = format!(
                    "{{\n    {v}.expect_kind(lx::hot::TAG_SEQ, \"tuple\") or {{ raise e }}\n    let {n} = {v}.len() or {{ raise e }}\n    if {n} != {}usize {{\n        raise lx::hot::HotError::new(\"hot: 元组长度不匹配\")\n    }}\n",
                    items.len()
                );
                let mut vars = Vec::new();
                for (idx, item) in items.iter().enumerate() {
                    let d = self.fresh("td");
                    let elem_e = self.decode(item, &format!("&{d}"));
                    let elem_ty = item.lx_type();
                    let var = self.fresh("tv");
                    body.push_str(&format!(
                        "    let {d} = {v}.index({idx}) or {{ raise e }}\n    let {var}: {elem_ty} = {elem_e}\n"
                    ));
                    vars.push(var);
                }
                body.push_str(&format!("    ({})\n}}", vars.join(", ")));
                body
            }
            HotTy::Named(name) => format!("{name}::lx_hot_decode({v}) or {{ raise e }}"),
        }
    }
}

fn hot_impl_from_source(
    name: &str,
    span: Span,
    encode_body: &str,
    decode_body: &str,
    diags: &mut Vec<Diag>,
) -> Option<Vec<Item>> {
    let src = format!(
        "impl {name} {{\n    fn lx_hot_encode(&self): lx::hot::Encoder {{\n{encode_body}    }}\n    fn lx_hot_decode(lxh_d: &lx::hot::Decoder): {name} raise lx::hot::HotError {{\n{decode_body}    }}\n    fn lx_hot_to_bytes(&self): Vec<u8> {{\n        return lx::hot::encode_snapshot(self.lx_hot_encode().to_bytes())\n    }}\n    fn lx_hot_from_bytes(lxh_raw: &[u8]): {name} raise lx::hot::HotError {{\n        let lxh_val = lx::hot::decode_snapshot(lxh_raw) or {{ raise e }}\n        let lxh_d = lx::hot::Decoder::new(&lxh_val[..]) or {{ raise e }}\n        return {name}::lx_hot_decode(&lxh_d) or {{ raise e }}\n    }}\n}}\nimpl lx::hot::HotState for {name} {{\n    fn hot_to_snapshot(&self): Vec<u8> {{\n        return self.lx_hot_to_bytes()\n    }}\n    fn hot_restore(&mut self, lxh_raw: &[u8]): bool {{\n        let lxh_new = {name}::lx_hot_from_bytes(lxh_raw) or {{ return false }}\n        *self = lxh_new\n        return true\n    }}\n}}\n"
    );
    let mut toks = crate::lexer::lex(&src, &mut Vec::new());
    for (i, t) in toks.iter_mut().enumerate() {
        t.span = Span::new(span.start, span.end.saturating_add(i));
    }
    let items = crate::parser::parse_program_no_derive(&toks, diags).items;
    if items.is_empty() {
        return None;
    }
    Some(items)
}

fn hot_impl_struct(s: &StructDecl, diags: &mut Vec<Diag>) -> Option<Vec<Item>> {
    let mut fields: Vec<(String, HotTy)> = Vec::new();
    let mut ok = true;
    for f in &s.fields {
        match HotTy::from_ast(&f.ty) {
            Ok(ty) => fields.push((f.name.clone(), ty)),
            Err(msg) => {
                diags.push(Diag::new(
                    "LX0311",
                    format!(
                        "`#[derive(Hot)]` 不支持字段 `{}.{}` 的类型：{msg}；支持 bool/整数/浮点/str/ResourceId/Option/Vec/Set/Map 及已派生 Hot 的具名类型",
                        s.name, f.name
                    ),
                    s.span,
                ));
                ok = false;
            }
        }
    }
    if !ok {
        return None;
    }
    let mut g = HotGen::new();
    let mut enc = String::new();
    enc.push_str("        let mut lxh_e = lx::hot::Encoder::object()\n");
    for (fname, ty) in &fields {
        let expr = g.encode(ty, &format!("self.{fname}"));
        let v = g.fresh("val");
        enc.push_str(&format!(
            "        let {v}: lx::hot::Encoder = {expr}\n        lxh_e.put_value(\"{fname}\", {v})\n"
        ));
    }
    enc.push_str("        return lxh_e\n");

    let mut dec = String::new();
    dec.push_str("        lxh_d.expect_kind(lx::hot::TAG_OBJECT, \"object\") or { raise e }\n");
    let mut init = String::new();
    for (fname, ty) in &fields {
        let fd = g.fresh("fd");
        let dv = g.fresh("dv");
        let fv = g.fresh("fv");
        let tyname = ty.lx_type();
        let expr = g.decode(ty, &fv);
        let missing = match ty.missing_default() {
            Some(d) => d,
            None => format!(
                "{{ raise lx::hot::HotError::new(\"hot: 缺少字段 {}.{fname}\") }}",
                s.name
            ),
        };
        dec.push_str(&format!(
            "        let {fd} = lxh_d.field(\"{fname}\") or {{ raise e }}\n        let {dv}: {tyname} = match {fd} {{\n            Some({fv}) => {expr},\n            None => {missing}\n        }}\n"
        ));
        init.push_str(&format!("{fname}: {dv}, "));
    }
    dec.push_str(&format!("        return {} {{ {init}}}\n", s.name));
    hot_impl_from_source(&s.name, s.span, &enc, &dec, diags)
}

enum HotVariant {
    Unit,
    Tuple(Vec<HotTy>),
    Struct(Vec<(String, HotTy)>),
}

fn hot_impl_enum(e: &EnumDecl, diags: &mut Vec<Diag>) -> Option<Vec<Item>> {
    let mut variants: Vec<(String, HotVariant)> = Vec::new();
    let mut ok = true;
    for v in &e.variants {
        match &v.fields {
            VariantFields::Unit => variants.push((v.name.clone(), HotVariant::Unit)),
            VariantFields::Tuple(ts) => {
                let mut tys = Vec::new();
                for (idx, t) in ts.iter().enumerate() {
                    match HotTy::from_ast(t) {
                        Ok(ty) => tys.push(ty),
                        Err(msg) => {
                            diags.push(Diag::new(
                                "LX0311",
                                format!(
                                    "`#[derive(Hot)]` 不支持变体 `{}::{}` 第 {idx} 个载荷的类型：{msg}",
                                    e.name, v.name
                                ),
                                e.span,
                            ));
                            ok = false;
                        }
                    }
                }
                variants.push((v.name.clone(), HotVariant::Tuple(tys)));
            }
            VariantFields::Struct(fs) => {
                let mut tys = Vec::new();
                for f in fs {
                    match HotTy::from_ast(&f.ty) {
                        Ok(ty) => tys.push((f.name.clone(), ty)),
                        Err(msg) => {
                            diags.push(Diag::new(
                                "LX0311",
                                format!(
                                    "`#[derive(Hot)]` 不支持变体 `{}::{}` 字段 `{}` 的类型：{msg}",
                                    e.name, v.name, f.name
                                ),
                                e.span,
                            ));
                            ok = false;
                        }
                    }
                }
                variants.push((v.name.clone(), HotVariant::Struct(tys)));
            }
        }
    }
    if !ok {
        return None;
    }
    let mut g = HotGen::new();
    let mut enc = String::new();
    enc.push_str("        return match *self {\n");
    for (vname, v) in &variants {
        match v {
            HotVariant::Unit => {
                enc.push_str(&format!(
                    "            {}::{vname} => lx::hot::Encoder::variant(\"{vname}\", lx::hot::Encoder::null()),\n",
                    e.name
                ));
            }
            HotVariant::Tuple(ts) if ts.is_empty() => {
                enc.push_str(&format!(
                    "            {}::{vname}() => lx::hot::Encoder::variant(\"{vname}\", lx::hot::Encoder::null()),\n",
                    e.name
                ));
            }
            HotVariant::Struct(fs) if fs.is_empty() => {
                enc.push_str(&format!(
                    "            {}::{vname} {{}} => lx::hot::Encoder::variant(\"{vname}\", lx::hot::Encoder::null()),\n",
                    e.name
                ));
            }
            HotVariant::Tuple(ts) => {
                let names: Vec<String> = (0..ts.len()).map(|_| g.fresh("p")).collect();
                let pat = format!("{}::{vname}({})", e.name, names.join(", "));
                let pl = g.fresh("pl");
                let mut body =
                    format!("{{\n                let mut {pl} = lx::hot::Encoder::seq()\n");
                for (idx, ty) in ts.iter().enumerate() {
                    let expr = g.encode(ty, &names[idx]);
                    let x = g.fresh("x");
                    body.push_str(&format!(
                        "                let {x}: lx::hot::Encoder = {expr}\n                {pl}.push_value({x})\n"
                    ));
                }
                body.push_str(&format!(
                    "                lx::hot::Encoder::variant(\"{vname}\", {pl})\n            }}"
                ));
                enc.push_str(&format!("            {pat} => {body},\n"));
            }
            HotVariant::Struct(fs) => {
                let names: Vec<String> = (0..fs.len()).map(|_| g.fresh("p")).collect();
                let pat_fields: Vec<String> = fs
                    .iter()
                    .zip(&names)
                    .map(|((fname, _), n)| format!("{fname}: {n}"))
                    .collect();
                let pat = format!("{}::{vname} {{ {} }}", e.name, pat_fields.join(", "));
                let pl = g.fresh("pl");
                let mut body =
                    format!("{{\n                let mut {pl} = lx::hot::Encoder::object()\n");
                for (idx, (fname, ty)) in fs.iter().enumerate() {
                    let expr = g.encode(ty, &names[idx]);
                    let x = g.fresh("x");
                    body.push_str(&format!(
                        "                let {x}: lx::hot::Encoder = {expr}\n                {pl}.put_value(\"{fname}\", {x})\n"
                    ));
                }
                body.push_str(&format!(
                    "                lx::hot::Encoder::variant(\"{vname}\", {pl})\n            }}"
                ));
                enc.push_str(&format!("            {pat} => {body},\n"));
            }
        }
    }
    enc.push_str("        }\n");

    let mut dec = String::new();
    let vn = g.fresh("vn");
    let pl = g.fresh("pl");
    dec.push_str(&format!(
        "        let {vn} = lxh_d.variant_name() or {{ raise e }}\n        let {pl} = lxh_d.variant_payload() or {{ raise e }}\n"
    ));
    let mut first = true;
    for (vname, v) in &variants {
        let kw = if first { "if" } else { "else if" };
        first = false;
        dec.push_str(&format!("        {kw} {vn} == \"{vname}\" {{\n"));
        match v {
            HotVariant::Unit => {
                dec.push_str(&format!("            return {}::{vname}\n", e.name));
            }
            HotVariant::Tuple(ts) if ts.is_empty() => {
                dec.push_str(&format!("            return {}::{vname}()\n", e.name));
            }
            HotVariant::Struct(fs) if fs.is_empty() => {
                dec.push_str(&format!("            return {}::{vname} {{}}\n", e.name));
            }
            HotVariant::Tuple(ts) => {
                dec.push_str(&format!(
                    "            {pl}.expect_kind(lx::hot::TAG_SEQ, \"seq\") or {{ raise e }}\n            let lxh_n = {pl}.len() or {{ raise e }}\n            if lxh_n != {} {{\n                raise lx::hot::HotError::new(\"hot: 枚举变体 {vname} 载荷个数不匹配\")\n            }}\n",
                    ts.len()
                ));
                let mut vals = Vec::new();
                for (idx, ty) in ts.iter().enumerate() {
                    let d = g.fresh("f");
                    let v = g.fresh("v");
                    let tyname = ty.lx_type();
                    let expr = g.decode(ty, &d);
                    dec.push_str(&format!(
                        "            let {d} = {pl}.index({idx}) or {{ raise e }}\n            let {v}: {tyname} = {expr}\n"
                    ));
                    vals.push(v);
                }
                dec.push_str(&format!(
                    "            return {}::{vname}({})\n",
                    e.name,
                    vals.join(", ")
                ));
            }
            HotVariant::Struct(fs) => {
                dec.push_str(&format!(
                    "            {pl}.expect_kind(lx::hot::TAG_OBJECT, \"object\") or {{ raise e }}\n"
                ));
                let mut vals = Vec::new();
                for (fname, ty) in fs {
                    let fd = g.fresh("fd");
                    let dv = g.fresh("dv");
                    let fv = g.fresh("fv");
                    let tyname = ty.lx_type();
                    let expr = g.decode(ty, &fv);
                    let missing = match ty.missing_default() {
                        Some(d) => d,
                        None => format!(
                            "{{ raise lx::hot::HotError::new(\"hot: 缺少字段 {}.{fname}\") }}",
                            e.name
                        ),
                    };
                    dec.push_str(&format!(
                        "            let {fd} = {pl}.field(\"{fname}\") or {{ raise e }}\n            let {dv}: {tyname} = match {fd} {{\n                Some({fv}) => {expr},\n                None => {missing}\n            }}\n"
                    ));
                    vals.push(format!("{fname}: {dv}"));
                }
                dec.push_str(&format!(
                    "            return {}::{vname} {{ {} }}\n",
                    e.name,
                    vals.join(", ")
                ));
            }
        }
        dec.push_str("        }\n");
    }
    dec.push_str("        raise lx::hot::HotError::new(\"hot: 未知枚举变体 \" + ");
    dec.push_str(&vn);
    dec.push_str(")\n");
    hot_impl_from_source(&e.name, e.span, &enc, &dec, diags)
}
