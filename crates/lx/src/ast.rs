//! AST 定义与树状打印（供 `lx check --dump-ast` 使用）。
//!
//! AST 刻意保持「语法形状」，不做名字解析与类型标注；
//! 语义阶段（类型检查、借用检查）会在此基础上另建 HIR。

use crate::diagnostics::Span;

pub type Path = Vec<String>;

#[derive(Debug, Clone, Default)]
pub struct Program {
    pub items: Vec<Item>,
    /// 依赖别名（来自 `lx.toml [deps]`）。语义分析与改名器靠它判断
    /// 「路径首段是别的包」：`@`/裸名向上查找到包边界为止。
    pub pkg_deps: Vec<String>,
    /// C15：所有依赖包的键前缀（`json`、`json::text`）。语义分析/改名器据此判断
    /// 「当前模块属于哪个包」，`@` 与 `super::` 的上界、裸名向上查找的边界都按它算。
    pub pkg_prefixes: Vec<String>,
}

#[derive(Debug, Clone)]
pub enum Item {
    Fn(FnDecl),
    Struct(StructDecl),
    Enum(EnumDecl),
    Trait(TraitDecl),
    Impl(ImplBlock),
    Mod(ModDecl),
    Use(UseDecl),
    Const(ConstDecl),
    GlobalLet(GlobalLet),
    /// `type Name = fn(...): Ret;` —— 目前只支持函数类型别名（纯书写别名，不挂 `impl`）
    TypeAlias(TypeAliasDecl),
    /// `extern type Name;`：外部不透明类型，只能出现在 `Ptr<Name>` 里作类型标记
    ExternType(ExternTypeDecl),
}

#[derive(Debug, Clone)]
pub struct ExternTypeDecl {
    pub span: Span,
    pub is_pub: bool,
    pub name: String,
    /// 仅作类型标记的泛型参数（`extern type Handle<T>;` 里写 `Ptr<Handle<i32>>`）
    pub generics: Vec<GenericParam>,
}

#[derive(Debug, Clone)]
pub struct FnDecl {
    pub span: Span,
    pub is_pub: bool,
    /// `async fn`：v1.1 第 16 章的语法入口。除 `drop` 定义检查（E0201）外尚未实现。
    pub is_async: bool,
    /// `blocking fn`：§17.5 API 侧阻塞标注。drop 内调用报 E0214，
    /// async 上下文调用报 E0520（框架，待异步接线）。
    pub is_blocking: bool,
    /// `#[test]` 等属性；目前只支持 `#[test]`。
    pub attrs: Vec<Attr>,
    pub name: String,
    pub generics: Vec<GenericParam>,
    pub params: Vec<Param>,
    pub ret: Option<Type>,
    /// 返回类型在源码中的位置（诊断定位到类型本身；无显式返回类型为 None）。
    pub ret_span: Option<Span>,
    /// `extern fn` 的外部函数声明：无函数体（FFI 稿 v1.2，P1=A）。
    /// 为 true 时 `body` 必为 `None`，且只能出现在顶层。
    pub is_extern: bool,
    /// `extern fn f(a: i32, ...)`：C 变参声明（阶段 5）
    pub is_variadic: bool,
    /// 函数体；`extern fn` 为 `None`（对齐 `Method.body` 的同类处理）。
    pub body: Option<Block>,
}

#[derive(Debug, Clone)]
pub struct Attr {
    pub span: Span,
    pub name: String,
    /// 属性参数；目前只有 `#[derive(Eq, Ord, Display)]` 使用，
    /// 其它属性（`#[test]` 等）恒为空。
    pub args: Vec<String>,
    /// `#[ffi(...)]` 的键值实参（FFI 稿 v1.2 阶段 1b）。保留标量/列表两种
    /// 书写形态：`symbol = "abs"` 是 `FfiVal::Str`，`borrow = ["s"]` 是
    /// `FfiVal::List`，由语义层按每个键的约定分别校验（`symbol` 只收标量，
    /// `borrow`/`owned` 只收列表）。其它属性恒为空。
    pub kv: Vec<(String, FfiVal)>,
}

/// `#[ffi(...)]` 的一个实参值：字符串标量或字符串列表。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FfiVal {
    Str(String),
    List(Vec<String>),
}

impl Attr {
    /// 取某个键的列表值（`key = [...]`）；标量或未写返回 None。
    pub fn kv_list(&self, key: &str) -> Option<&[String]> {
        self.kv.iter().find_map(|(k, v)| match v {
            FfiVal::List(vals) if k == key => Some(vals.as_slice()),
            _ => None,
        })
    }

    /// 取字符串标量键的值（`key = "..."`）；写成列表或未写返回 None。
    pub fn kv_str(&self, key: &str) -> Option<&str> {
        self.kv.iter().find_map(|(k, v)| match v {
            FfiVal::Str(s) if k == key => Some(s.as_str()),
            _ => None,
        })
    }

    /// 是否存在某个键（不论标量还是列表）。
    pub fn has_kv(&self, key: &str) -> bool {
        self.kv.iter().any(|(k, _)| k == key)
    }
}

#[derive(Debug, Clone)]
pub struct GenericParam {
    pub name: String,
    pub bounds: Vec<TraitRef>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelfKind {
    Value,
    Ref,
    RefMut,
    /// 关联函数：没有 self 接收者
    Static,
}

#[derive(Debug, Clone)]
pub struct Param {
    pub name: Option<String>,
    pub self_kind: Option<SelfKind>,
    pub is_mut: bool,
    pub ty: Option<Type>,
    /// 形参类型在源码中的位置（诊断定位到类型本身；self/无类型为 None）。
    pub ty_span: Option<Span>,
    /// 形参名字（或 `self` 接收者）在源码里的位置，诊断用它定箭头
    pub span: Span,
    /// `name~: T`：该形参是命名参数（P2=B：有 `~` 的函数，实参必须全命名）
    pub label: bool,
    /// `name?: T`：可选命名参数（类型为 `T?`，缺省即 `None`，不能写默认值）
    pub optional: bool,
    /// `name~: T = expr`：缺省实参表达式；`None` 表示无默认值
    pub default: Option<Box<Expr>>,
}

#[derive(Debug, Clone)]
pub struct StructDecl {
    pub span: Span,
    /// 项前属性；目前只支持 `#[derive(...)]`，解析出口由 `derive::expand` 消费
    pub attrs: Vec<Attr>,
    pub is_pub: bool,
    pub is_copy: bool,
    /// §17.2：`unsafe share struct` —— 作者显式声明该类型可跨线程共享，
    /// 编译器不再按字段推导（唯一的手写 share 入口）
    pub is_unsafe_share: bool,
    pub name: String,
    pub generics: Vec<GenericParam>,
    pub fields: Vec<FieldDecl>,
    /// 写在类型体内的方法（规范 §2.1 的 `struct File { fd, fn drop() { … } }` 形式）。
    /// 解析后由 `lower_struct_methods` 展开成 `impl Type { … }`。
    pub methods: Vec<FnDecl>,
}

#[derive(Debug, Clone)]
pub struct FieldDecl {
    pub is_pub: bool,
    pub name: String,
    pub ty: Type,
    /// `field~: T` 命名字段标签（同函数形参 `~`），用于 DSL `ui` 按名匹配。
    pub label: bool,
    /// `field~: T = default_expr` 字段默认值；struct 字面量缺该字段时注入。
    pub default: Option<Box<Expr>>,
}

#[derive(Debug, Clone)]
pub struct EnumDecl {
    pub span: Span,
    /// 项前属性；同 StructDecl，目前只支持 `#[derive(...)]`
    pub attrs: Vec<Attr>,
    pub is_pub: bool,
    pub is_copy: bool,
    /// §17.2：`unsafe share enum` —— 同 StructDecl 的手写 share 入口
    pub is_unsafe_share: bool,
    pub name: String,
    pub generics: Vec<GenericParam>,
    pub variants: Vec<VariantDecl>,
}

#[derive(Debug, Clone)]
pub struct VariantDecl {
    pub name: String,
    pub fields: VariantFields,
}

#[derive(Debug, Clone)]
pub enum VariantFields {
    Unit,
    Tuple(Vec<Type>),
    Struct(Vec<FieldDecl>),
}

/// trait 引用：路径 + 可选泛型实参（`Convert<i64>`、`a::Convert<U>`）。
/// 泛型约束、父 trait、`impl Trait<...> for T` 与 `dyn Trait<...>` 共用。
#[derive(Debug, Clone)]
pub struct TraitRef {
    pub path: Path,
    pub args: Vec<Type>,
}

#[derive(Debug, Clone)]
pub struct AssocDecl {
    pub name: String,
    /// trait 上的默认绑定（`type Item = u32;`）；impl 省略该绑定时回落默认类型。
    pub default: Option<Type>,
    /// 关联类型界限（`type Item: Copy;`）；impl 绑定时校验具体类型满足这些界限。
    pub bounds: Vec<TraitRef>,
}

#[derive(Debug, Clone)]
pub struct AssocBinding {
    pub name: String,
    pub ty: Type,
}

#[derive(Debug, Clone)]
pub struct TraitDecl {
    /// 整个 `trait … { … }` 声明的源码范围（诊断定位用）
    pub span: Span,
    pub is_pub: bool,
    pub name: String,
    /// trait 自身的泛型参数（`trait Convert<T>`）；空 = 非泛型 trait
    pub generics: Vec<GenericParam>,
    /// 父 trait：`trait B: A + C` 里的 `[A, C]`（直接父接口，按源序）
    pub supers: Vec<TraitRef>,
    pub methods: Vec<FnSig>,
    /// trait 声明的关联类型：`type Item;` 或 `type Item = u32;`。
    pub assocs: Vec<AssocDecl>,
}

#[derive(Debug, Clone)]
pub struct FnSig {
    /// trait 方法声明的源码位置（签名校验 / 缺失方法诊断用）
    pub span: Span,
    pub name: String,
    /// 方法自身的类型参数（`fn m<U: Bound>(&self, x: U): U`）。
    pub generics: Vec<GenericParam>,
    pub is_async: bool,
    pub is_blocking: bool,
    pub params: Vec<Param>,
    pub ret: Option<Type>,
    /// trait 方法的默认实现体：`fn m(&self): T { … }` 有体，纯签名 `fn m(&self): T;` 为 `None`。
    /// impl 缺省该方法时回落到这个默认体。
    pub body: Option<Block>,
}

#[derive(Debug, Clone)]
pub struct ImplBlock {
    /// 整个 `impl … { … }` 块的源码范围（诊断定位用）
    pub span: Span,
    /// `impl<T: Ord> Vec<T>` 声明的泛型参数（含界限）；空表示沿用目标里的裸名作参数
    pub generics: Vec<GenericParam>,
    pub target: Type,
    pub trait_path: Option<TraitRef>,
    pub methods: Vec<FnDecl>,
    /// 由 `#[derive(...)]` 展开出来的合成 impl（`lx doc` 不展示，且 sema 对派生
    /// 出来的 Eq 做字段类型预检）
    pub derived: bool,
    /// 关联类型绑定：`type Item = u32;`，对应 trait 上的 `type Item;`。
    pub assocs: Vec<AssocBinding>,
}

#[derive(Debug, Clone)]
pub struct ModDecl {
    /// `mod` 关键字的位置（`lx doc` 用它找上方的 `///`）
    pub span: Span,
    pub name: String,
    pub items: Option<Vec<Item>>,
}

#[derive(Debug, Clone)]
pub struct UseDecl {
    /// `pub use ...`：把导入的名字以当前模块的公开路径重导出（单项重导出，非 glob）
    pub is_pub: bool,
    pub path: Path,
    pub alias: Option<String>,
    /// 整条 `use` 语句的位置，供 `use` 校验诊断定位
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct TypeAliasDecl {
    /// `type` 关键字的位置（`lx doc` 用）
    pub span: Span,
    pub is_pub: bool,
    pub name: String,
    /// 泛型参数（`type Text[T] = Widget[T]`）；空 = 非泛型别名
    pub generics: Vec<GenericParam>,
    /// 函数类型别名（`type Cb = fn(i32): void`，无泛型）或名义类型别名
    ///（`type Text[T] = Widget[T]`，带泛型、RHS 是类型路径）
    pub ty: Type,
}

#[derive(Debug, Clone)]
pub struct ConstDecl {
    /// `const` 关键字的位置（`lx doc` 用）
    pub span: Span,
    pub is_pub: bool,
    pub name: String,
    pub ty: Type,
    pub value: Expr,
}

#[derive(Debug, Clone)]
pub struct GlobalLet {
    /// `let` 关键字的位置（`lx doc` 用）
    pub span: Span,
    pub is_pub: bool,
    pub is_mut: bool,
    pub name: String,
    pub ty: Option<Type>,
    pub value: Expr,
}

#[derive(Debug, Clone)]
pub struct Block {
    pub stmts: Vec<Stmt>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AssignOp {
    Assign,
    Add,
    Sub,
    Mul,
    Div,
}

#[derive(Debug, Clone)]
pub struct Stmt {
    pub kind: StmtKind,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub enum StmtKind {
    Let {
        pat: Pat,
        ty: Option<Type>,
        init: Expr,
        is_mut: bool,
    },
    Defer(Expr),
    /// `errdefer expr`：仅错误退出路径（`?` 早退 / panic 展开）执行的清理
    ///（错误路径设计稿 §5）。正常块尾 / `return` / `break` / `continue` 不执行。
    ErrDefer(Expr),
    Assign {
        place: Expr,
        op: AssignOp,
        value: Expr,
    },
    Return(Option<Expr>),
    /// `break` / `break 'label` / `break 值`：带值时用于把 `loop` 当表达式取值；
    /// 带标签时解析到对应的具名循环，默认仍指向最内层循环。
    Break {
        label: Option<String>,
        value: Option<Expr>,
    },
    Continue {
        label: Option<String>,
    },
    While {
        label: Option<String>,
        cond: Expr,
        body: Block,
    },
    Loop {
        label: Option<String>,
        body: Block,
    },
    For {
        label: Option<String>,
        pat: Pat,
        /// `for i, v in xs` 里的 `i`：下标模式。`None` = 单绑定（`for v in xs`）。
        index_pat: Option<Pat>,
        iter: Expr,
        body: Block,
    },
    Expr {
        expr: Expr,
        /// 该表达式语句是否写了 `;`。块值 = 最后一条未写分号的表达式语句。
        semi: bool,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnOp {
    Neg,
    Not,
    Ref,
    RefMut,
    Deref,
}

impl UnOp {
    pub fn text(self) -> &'static str {
        match self {
            UnOp::Neg => "-",
            UnOp::Not => "!",
            UnOp::Ref => "&",
            UnOp::RefMut => "&mut",
            UnOp::Deref => "*",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    And,
    Or,
    BitOr,
    BitXor,
    BitAnd,
    Shl,
    Shr,
}

impl BinOp {
    pub fn text(self) -> &'static str {
        match self {
            BinOp::Add => "+",
            BinOp::Sub => "-",
            BinOp::Mul => "*",
            BinOp::Div => "/",
            BinOp::Rem => "%",
            BinOp::Eq => "==",
            BinOp::Ne => "!=",
            BinOp::Lt => "<",
            BinOp::Le => "<=",
            BinOp::Gt => ">",
            BinOp::Ge => ">=",
            BinOp::And => "&&",
            BinOp::Or => "||",
            BinOp::BitOr => "|",
            BinOp::BitXor => "^",
            BinOp::BitAnd => "&",
            BinOp::Shl => "<<",
            BinOp::Shr => ">>",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Expr {
    pub kind: ExprKind,
    pub span: Span,
}

impl Expr {
    pub fn new(kind: ExprKind, span: Span) -> Self {
        Expr { kind, span }
    }
}

/// 把表达式印回一行源码：文档生成器展示形参默认值用（`gap~: i32 = 8`）。
///
/// 只覆盖默认值里实际会出现的形态（字面量、路径、调用、二元/一元、字段、元组、
/// 数组、结构体字面量、`?`）；其余形态退化成 `…`，不为了排版去实现完整打印器。
pub fn expr_text(e: &Expr) -> String {
    match &e.kind {
        ExprKind::Int { raw, suffix } => match suffix {
            Some(s) => format!("{raw}{s}"),
            None => raw.clone(),
        },
        ExprKind::Float { raw, suffix } => match suffix {
            Some(s) => format!("{raw}{s}"),
            None => raw.clone(),
        },
        ExprKind::Str(s) => format!("{s:?}"),
        ExprKind::Char(c) => format!("{c:?}"),
        ExprKind::Byte(b) => format!("b{}", char::from(*b).escape_default()),
        ExprKind::Bool(b) => b.to_string(),
        ExprKind::Path(p) => p.join("::"),
        ExprKind::SelfExpr => "self".to_string(),
        ExprKind::Unary { op, expr } => format!("{}{}", op.text(), expr_text(expr)),
        ExprKind::Binary { op, lhs, rhs } => {
            format!("{} {} {}", expr_text(lhs), op.text(), expr_text(rhs))
        }
        ExprKind::Group(inner) => format!("({})", expr_text(inner)),
        ExprKind::Dsl { prefix, .. } => format!("{prefix}`…`"),
        ExprKind::Call { callee, args, .. } => {
            let parts: Vec<String> = args.iter().map(expr_text).collect();
            format!("{}({})", expr_text(callee), parts.join(", "))
        }
        ExprKind::Field { base, name } => format!("{}.{name}", expr_text(base)),
        ExprKind::Index { base, index } => {
            format!("{}[{}]", expr_text(base), expr_text(index))
        }
        ExprKind::Tuple(xs) => {
            let parts: Vec<String> = xs.iter().map(expr_text).collect();
            if xs.len() == 1 {
                format!("({},)", parts[0])
            } else {
                format!("({})", parts.join(", "))
            }
        }
        ExprKind::Array(xs) => {
            let parts: Vec<String> = xs.iter().map(expr_text).collect();
            format!("[{}]", parts.join(", "))
        }
        ExprKind::StructLit { path, fields, rest } => {
            let mut parts: Vec<String> = fields
                .iter()
                .map(|f| match &f.value {
                    Some(v) => format!("{}: {}", f.name, expr_text(v)),
                    None => f.name.clone(),
                })
                .collect();
            if rest.is_some() {
                parts.push("..".to_string());
            }
            format!("{} {{ {} }}", path.join("::"), parts.join(", "))
        }
        ExprKind::Try(inner) => format!("{}?", expr_text(inner)),
        ExprKind::Raise(inner) => format!("raise {}", expr_text(inner)),
        _ => "…".to_string(),
    }
}

/// `expr or { … }` 的两种操作数形态。类型在 sema / codegen 各自的位置才知道，
/// 所以展开函数由调用方指定，展开结果是一棵普通的 `match`。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OrBase {
    Result,
    Option,
}

/// 把 `operand or { block }` 展开成等价 `match`：
///
/// ```text
/// match operand {
///     Result::Ok(__or_ok) => __or_ok,
///     Result::Err(e) => { block },
/// }
/// ```
///
/// `Option` 时两侧换成 `Some`/`None`，且**不绑定** `e`（`None` 没有载荷可给；
/// 块里引用 `e` 会照常报「未定义标识符」，与设计稿 §6.1「Option 的 e 是
/// 空载荷」等价但更诚实）。绑定名 `__or_ok` 前缀保证不会和用户标识符撞。
pub fn desugar_or(operand: Expr, block: Block, base: OrBase, span: Span) -> Expr {
    let (ty, ok_variant, err_variant) = match base {
        OrBase::Result => ("Result", "Ok", "Err"),
        OrBase::Option => ("Option", "Some", "None"),
    };
    let ok_pat = Pat::Variant {
        path: vec![ty.to_string(), ok_variant.to_string()],
        fields: Some(vec![Pat::Binding("__or_ok".into(), Span::default())]),
        rest: false,
    };
    let ok_body = Expr::new(ExprKind::Path(vec!["__or_ok".into()]), span);
    let err_pat = Pat::Variant {
        path: vec![ty.to_string(), err_variant.to_string()],
        fields: match base {
            OrBase::Result => Some(vec![Pat::Binding("e".into(), Span::default())]),
            OrBase::Option => None,
        },
        rest: false,
    };
    let err_body = Expr::new(ExprKind::Block(block), span);
    Expr::new(
        ExprKind::Match {
            scrutinee: Box::new(operand),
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

#[derive(Debug, Clone)]
pub enum ExprKind {
    Int {
        raw: String,
        suffix: Option<String>,
    },
    Float {
        raw: String,
        suffix: Option<String>,
    },
    Str(String),
    Char(char),
    /// 字节字面量 `b'x'`：值域 `0..=255`，类型 `u8`（字符串下标 `s[i]` 的元素类型）。
    Byte(u8),
    Bool(bool),
    Path(Path),
    /// 表达式位置的泛型路径：`RawBuf<f32>::zeroed(...)`。
    /// `path` 是方法段全路径（`["RawBuf", "zeroed"]`），`args` 是写在
    /// 类型段上的泛型实参（`[f32]`）。只允许出现在调用被调者位置。
    GenericPath {
        path: Path,
        args: Vec<Type>,
    },
    SelfExpr,
    Unary {
        op: UnOp,
        expr: Box<Expr>,
    },
    Binary {
        op: BinOp,
        lhs: Box<Expr>,
        rhs: Box<Expr>,
    },
    Call {
        callee: Box<Expr>,
        args: Vec<Expr>,
        /// 命名实参标记，与 `args` 同长：`Some(name)` 表示该实参写作 `name = expr` /
        /// 简写 `name~`（label 同时就是实参表达式里的同名路径）。
        labels: Vec<Option<String>>,
    },
    Index {
        base: Box<Expr>,
        index: Box<Expr>,
    },
    Slice {
        base: Box<Expr>,
        lo: Option<Box<Expr>>,
        hi: Option<Box<Expr>>,
        inclusive: bool,
    },
    Field {
        base: Box<Expr>,
        name: String,
    },
    Try(Box<Expr>),
    /// `expr or { … }`：值通道就地兜底（错误路径设计稿 §6）。
    /// 语义是 `match` 的糖——sema 与 codegen 都按操作数类型展开成 `Match`
    /// 再走既有路径（`Result` 的兜底块隐式绑定 `e: E`，`Option` 不绑定）。
    OrElse {
        operand: Box<Expr>,
        block: Block,
        /// `or 默认值` 单表达式形式（解析期包成合成块）；显式 `or { … }` 为 false。
        bare: bool,
    },
    /// `raise expr`：可恢复错误的显式抛出（错误路径设计稿 v2 §3.3）。
    /// 类型 `!`，效应 `Raise(typeof(expr))`；lower 降级为内部 `Try(Result::Err(expr))`。
    Raise(Box<Expr>),
    /// `expr catch (e) { … }`：panic 边界（错误路径设计稿 §4）。
    /// 左侧正常产出即取该值；左侧 panic 则接住载荷进 `catch` 块，块值成为整体值。
    /// `bind` 是 `catch (e)` 的可省绑定，语义上恒为 `str`（panic 载荷文本）。
    Catch {
        operand: Box<Expr>,
        bind: Option<String>,
        block: Block,
    },
    Cast {
        expr: Box<Expr>,
        ty: Type,
    },
    Tuple(Vec<Expr>),
    Array(Vec<Expr>),
    /// `{ "k": v, ... }`：只在期望类型是 `core::json::Json` 时合法，
    /// 直接构造 `Json::Object`（保留字段顺序与重复键）。
    JsonObject(Vec<(String, Expr)>),
    ArrayRepeat {
        elem: Box<Expr>,
        count: Box<Expr>,
    },
    Block(Block),
    /// `loop { … break v … }` 作为产生 `v` 的表达式（`StmtKind::Loop` 是无值语句形式）；
    /// 可带循环标签 `'outer: loop { … }`。
    Loop {
        label: Option<String>,
        body: Block,
    },
    If {
        cond: Box<Expr>,
        then_block: Block,
        else_: Option<Box<Expr>>,
    },
    Match {
        scrutinee: Box<Expr>,
        arms: Vec<MatchArm>,
    },
    Closure {
        params: Vec<Param>,
        ret: Option<Type>,
        body: ClosureBody,
    },
    /// §17.4 `spawn_thread { … }`：body 恒为 0 参闭包（parser 产出），
    /// sema 复用闭包检查拿捕获集合，codegen 复用闭包提升
    SpawnThread {
        body: Box<Expr>,
    },
    /// §17.3/§16.6 `spawn <expr>`：body 恒为 0 参闭包（parser 把后缀表达式包进
    /// 块体），只能在 task_group 块内出现（E0410），返回 TaskHandle<T>
    Spawn {
        body: Box<Expr>,
    },
    /// §17.5 `spawn_blocking <expr>`：提交阻塞池（与工作池分离），返回
    /// TaskHandle<T>；不要求在 task_group 块内（组内出现则计入 drain）
    SpawnBlocking {
        body: Box<Expr>,
    },
    /// §16.6 `task_group { … }`：唯一的并发收束方式；块退出时 drain——
    /// 等待块内全部未完成子任务完成（结构化并发）
    TaskGroup {
        body: Block,
    },
    /// §17.4 句柄上的 `.await`：等待线程结束并取回结果（v0 = 同步阻塞，决定 B）
    Await {
        base: Box<Expr>,
    },
    StructLit {
        path: Path,
        fields: Vec<FieldInit>,
        /// 函数式更新 `T { ..base, f: v }`：没显式给出的字段从 `base` 搬移。
        /// 只允许写在字段列表末尾，`..base` 之后不得再有字段。
        rest: Option<Box<Expr>>,
    },
    Range {
        lo: Option<Box<Expr>>,
        hi: Option<Box<Expr>>,
        inclusive: bool,
    },
    Group(Box<Expr>),
    /// DSL sigil 字面量占位（`xml`...`` / `ui`...``）：parser 产出原始分段数据，
    /// 由 `dsl::expand` 在 `derive::expand` 之前替换成展开产物。
    Dsl {
        prefix: String,
        raw: String,
        content_start: usize,
        /// 是否来自至少三个反引号的原始围栏（``prefix```...``` `）
        raw_fence: bool,
    },
}

#[derive(Debug, Clone)]
pub enum ClosureBody {
    Expr(Box<Expr>),
    Block(Block),
}

#[derive(Debug, Clone)]
pub struct FieldInit {
    pub name: String,
    pub value: Option<Expr>,
}

#[derive(Debug, Clone)]
pub struct MatchArm {
    pub pat: Pat,
    pub guard: Option<Expr>,
    pub body: Expr,
    /// 分支源码范围（用于不可达分支等定位在模式起点）。
    pub span: Span,
}

/// JSON 对象模式的键：字符串字面量，或编译期 `str` 常量路径。
#[derive(Debug, Clone)]
pub enum JsonPatKey {
    Str(String),
    Path(Path, Span),
}

#[derive(Debug, Clone)]
pub enum Pat {
    Wild,
    Binding(String, Span),
    Literal(Box<Expr>),
    /// 范围模式：`1..=4`、`1..4`、`1..`、`..4`、`..=4`。
    /// `lo == None` 表示无下界，`hi == None` 表示开上界；`inclusive` 仅影响上界。
    Range {
        lo: Option<Box<Expr>>,
        hi: Option<Box<Expr>>,
        inclusive: bool,
        span: Span,
    },
    Tuple(Vec<Pat>),
    /// 结构体模式：`Point { x: 0, y, .. }`
    Struct {
        path: Path,
        fields: Vec<(String, Pat)>,
        rest: bool,
    },
    Variant {
        path: Path,
        fields: Option<Vec<Pat>>,
        /// `Variant(a, ..)`：允许省略末尾未列出的字段。
        rest: bool,
    },
    Or(Vec<Pat>),
    /// 数组 / 切片 / `Vec` 模式：`[0, 1]`、`[0, ..]`、`[.., z]`、`[a, .., z]`。
    /// `rest` 是 `..` 插在 `items` 的第几个之前（`Some(0)` = 开头，`Some(items.len())`
    /// = 末尾），`None` 表示没有 `..`、元素个数必须与长度完全相等。
    Array {
        items: Vec<Pat>,
        rest: Option<usize>,
        /// `..name` 的剩余切片绑定（`None` 表示 `..` 仅丢弃或没有 `..`）。
        rest_name: Option<(String, Span)>,
    },
    /// JSON 对象模式：`{ "k": pat, .. }`；仅在 `match Json` / `match &Json` 中启用。
    JsonObject {
        /// 字段：(键, 是否可选 `"k"? : pat`, 子模式)
        fields: Vec<(JsonPatKey, bool, Pat)>,
        rest: bool,
    },
    /// 子模式值绑定：`pat as name`；目前只用于 Json 模式。
    As {
        pat: Box<Pat>,
        name: String,
        span: Span,
    },
    /// 或模式分支的默认绑定：`(None with x = 0)`。defaults 在分支命中且内层
    /// 模式没有绑定同名变量时生效；通常由 parser 与 `|` 一起展开成多条分支。
    With {
        pat: Box<Pat>,
        defaults: Vec<(String, Expr, Span)>,
    },
}

impl Pat {
    /// 收集模式（递归地）引入的绑定变量名，用于 `|` 各分支的一致性检查
    pub fn binding_names(&self, out: &mut Vec<String>) {
        match self {
            Pat::Binding(name, _) => out.push(name.clone()),
            Pat::Wild | Pat::Literal(_) | Pat::Range { .. } => {}
            Pat::Tuple(ps) | Pat::Or(ps) => {
                for p in ps {
                    p.binding_names(out);
                }
            }
            Pat::Array {
                items, rest_name, ..
            } => {
                if let Some((name, _)) = rest_name {
                    out.push(name.clone());
                }
                for p in items {
                    p.binding_names(out);
                }
            }
            Pat::Variant { fields, .. } => {
                if let Some(ps) = fields {
                    for p in ps {
                        p.binding_names(out);
                    }
                }
            }
            Pat::Struct { fields, .. } => {
                for (_, p) in fields {
                    p.binding_names(out);
                }
            }
            Pat::JsonObject { fields, .. } => {
                for (_, _, p) in fields {
                    p.binding_names(out);
                }
            }
            Pat::As { pat, name, .. } => {
                out.push(name.clone());
                pat.binding_names(out);
            }
            Pat::With { pat, defaults } => {
                for (name, _, _) in defaults {
                    out.push(name.clone());
                }
                pat.binding_names(out);
            }
        }
    }

    /// 模式是否（递归地）引入绑定变量
    pub fn binds(&self) -> bool {
        match self {
            Pat::Binding(..) => true,
            Pat::Wild | Pat::Literal(_) | Pat::Range { .. } => false,
            Pat::Tuple(ps) | Pat::Or(ps) => ps.iter().any(Pat::binds),
            Pat::Array {
                items, rest_name, ..
            } => rest_name.is_some() || items.iter().any(Pat::binds),
            Pat::Variant {
                fields: Some(ps), ..
            } => ps.iter().any(Pat::binds),
            Pat::Variant { .. } => false,
            Pat::Struct { fields, .. } => fields.iter().any(|(_, p)| p.binds()),
            Pat::JsonObject { fields, .. } => fields.iter().any(|(_, _, p)| p.binds()),
            Pat::As { .. } => true,
            Pat::With { pat, defaults } => !defaults.is_empty() || pat.binds(),
        }
    }
}

/// 函数签名的错误效应标注（错误路径设计稿 v2 §3）：
/// `raise E` 是具体错误类型；`raise?` 是错误多态（效应变量 α，§5）。
#[derive(Debug, Clone)]
pub enum RaiseAnn {
    Concrete(Box<Type>),
    Poly,
}

impl RaiseAnn {
    pub fn render(&self) -> String {
        match self {
            RaiseAnn::Concrete(t) => format!("raise {}", t.render()),
            RaiseAnn::Poly => "raise?".to_string(),
        }
    }
}

#[derive(Debug, Clone)]
pub enum Type {
    Path {
        path: Path,
        args: Vec<Type>,
    },
    Ref {
        mutable: bool,
        inner: Box<Type>,
    },
    Array {
        elem: Box<Type>,
        len: Box<Expr>,
    },
    Slice(Box<Type>),
    Tuple(Vec<Type>),
    Fn {
        is_mut: bool,
        params: Vec<Type>,
        ret: Option<Box<Type>>,
    },
    /// `dyn Trait<Args...>` / `dyn Trait<Assoc = Ty, ...>` / `dyn A + B`
    Dyn(Vec<DynTrait>),
    Never,
    /// `T raise E` / `T raise?`：只允许出现在函数返回类型位（解析期保留，
    /// 语义阶段拆成「成功类型 base + 错误效应 err」，lower 再降级成内部 `Result<base, E>`）。
    Raise {
        base: Box<Type>,
        err: RaiseAnn,
    },
}

/// `dyn` 类型里的一个成员：路径 + 泛型实参 + 关联类型绑定。
#[derive(Debug, Clone)]
pub struct DynTrait {
    pub path: Path,
    pub args: Vec<Type>,
    pub bindings: Vec<(String, Type)>,
}

impl TraitRef {
    pub fn render(&self) -> String {
        let mut s = self.path.join("::");
        if !self.args.is_empty() {
            s.push('<');
            for (i, a) in self.args.iter().enumerate() {
                if i > 0 {
                    s.push_str(", ");
                }
                s.push_str(&a.render());
            }
            s.push('>');
        }
        s
    }
}

impl Type {
    pub fn render(&self) -> String {
        match self {
            Type::Path { path, args } => {
                if path.len() == 1 && path[0] == "Option" && args.len() == 1 {
                    let inner = args[0].render();
                    let paren = matches!(
                        args[0],
                        Type::Ref { .. } | Type::Fn { .. } | Type::Dyn(_)
                    ) || matches!(&args[0], Type::Path { path, .. } if path.len() == 1 && path[0] == "Option");
                    return if paren {
                        format!("({inner})?")
                    } else {
                        format!("{inner}?")
                    };
                }
                let mut s = path.join("::");
                if !args.is_empty() {
                    s.push('<');
                    for (i, a) in args.iter().enumerate() {
                        if i > 0 {
                            s.push_str(", ");
                        }
                        s.push_str(&a.render());
                    }
                    s.push('>');
                }
                s
            }
            Type::Ref { mutable, inner } => {
                if *mutable {
                    format!("&mut {}", inner.render())
                } else {
                    format!("&{}", inner.render())
                }
            }
            Type::Array { elem, len } => {
                let l = match &len.kind {
                    ExprKind::Int { raw, .. } => raw.clone(),
                    _ => "?".to_string(),
                };
                format!("[{}; {}]", elem.render(), l)
            }
            Type::Slice(inner) => format!("[{}]", inner.render()),
            Type::Tuple(items) => {
                let mut s = String::from("(");
                for (i, t) in items.iter().enumerate() {
                    if i > 0 {
                        s.push_str(", ");
                    }
                    s.push_str(&t.render());
                }
                s.push(')');
                s
            }
            Type::Fn {
                is_mut,
                params,
                ret,
            } => {
                let mut s = String::from("fn");
                if *is_mut {
                    s.push_str(" mut");
                }
                s.push('(');
                for (i, p) in params.iter().enumerate() {
                    if i > 0 {
                        s.push_str(", ");
                    }
                    s.push_str(&p.render());
                }
                s.push(')');
                if let Some(r) = ret {
                    // `fn(): () raise E` 的返回位是单位类型时省略 `: ()`，写 `fn() raise E`
                    if matches!(&**r, Type::Raise { base, .. } if matches!(&**base, Type::Tuple(v) if v.is_empty()))
                    {
                        s.push(' ');
                        s.push_str(&r.render());
                    } else {
                        s.push_str(": ");
                        s.push_str(&r.render());
                    }
                }
                s
            }
            Type::Raise { base, err } => {
                format!("{} {}", base.render(), err.render())
            }
            Type::Dyn(parts) => {
                let mut out = String::from("dyn ");
                for (i, part) in parts.iter().enumerate() {
                    if i > 0 {
                        out.push_str(" + ");
                    }
                    out.push_str(&part.path.join("::"));
                    if !part.args.is_empty() || !part.bindings.is_empty() {
                        let mut ps: Vec<String> = part.args.iter().map(|a| a.render()).collect();
                        ps.extend(
                            part.bindings
                                .iter()
                                .map(|(n, t)| format!("{n} = {}", t.render())),
                        );
                        out.push('<');
                        out.push_str(&ps.join(", "));
                        out.push('>');
                    }
                }
                out
            }
            Type::Never => "!".to_string(),
        }
    }
}

// ---------------------------------------------------------------------------
// 树状打印
// ---------------------------------------------------------------------------

struct Dumper {
    out: String,
}

impl Dumper {
    fn line(&mut self, depth: usize, s: impl AsRef<str>) {
        for _ in 0..depth {
            self.out.push_str("  ");
        }
        self.out.push_str(s.as_ref());
        self.out.push('\n');
    }
}

pub fn dump_program(p: &Program) -> String {
    let mut d = Dumper { out: String::new() };
    d.line(0, "Program");
    for item in &p.items {
        dump_item(&mut d, 1, item);
    }
    d.out
}

fn dump_item(d: &mut Dumper, depth: usize, item: &Item) {
    match item {
        Item::Fn(f) => dump_fn(d, depth, f),
        Item::Struct(s) => {
            d.line(
                depth,
                format!(
                    "Struct {}{} fields={}",
                    if s.is_pub { "pub " } else { "" },
                    s.name,
                    s.fields.len()
                ),
            );
            for fld in &s.fields {
                d.line(
                    depth + 1,
                    format!("Field {}: {}", fld.name, fld.ty.render()),
                );
            }
        }
        Item::Enum(e) => {
            d.line(
                depth,
                format!("Enum {} variants={}", e.name, e.variants.len()),
            );
            for v in &e.variants {
                match &v.fields {
                    VariantFields::Unit => d.line(depth + 1, format!("Variant {}", v.name)),
                    VariantFields::Tuple(ts) => {
                        let names: Vec<String> = ts.iter().map(|t| t.render()).collect();
                        d.line(
                            depth + 1,
                            format!("Variant {}({})", v.name, names.join(", ")),
                        );
                    }
                    VariantFields::Struct(fs) => {
                        d.line(depth + 1, format!("Variant {}{{ … }}", v.name));
                        for f in fs {
                            d.line(depth + 2, format!("Field {}: {}", f.name, f.ty.render()));
                        }
                    }
                }
            }
        }
        Item::Trait(t) => {
            d.line(
                depth,
                format!("Trait {} methods={}", t.name, t.methods.len()),
            );
            for m in &t.methods {
                d.line(
                    depth + 1,
                    format!("Sig {} params={}", m.name, m.params.len()),
                );
            }
        }
        Item::Impl(i) => {
            let head = match &i.trait_path {
                Some(p) => format!("Impl {} for {}", p.render(), i.target.render()),
                None => format!("Impl {}", i.target.render()),
            };
            d.line(depth, head);
            for m in &i.methods {
                dump_fn(d, depth + 1, m);
            }
        }
        Item::Mod(m) => {
            let inner = m.items.as_ref().map_or(0, |v| v.len());
            d.line(depth, format!("Mod {} items={}", m.name, inner));
            if let Some(items) = &m.items {
                for it in items {
                    dump_item(d, depth + 1, it);
                }
            }
        }
        Item::Use(u) => {
            let mut s = format!(
                "Use {}{}",
                if u.is_pub { "pub " } else { "" },
                u.path.join("::")
            );
            if let Some(a) = &u.alias {
                s.push_str(&format!(" as {a}"));
            }
            d.line(depth, s);
        }
        Item::Const(c) => {
            d.line(depth, format!("Const {}: {}", c.name, c.ty.render()));
            dump_expr(d, depth + 1, &c.value);
        }
        Item::TypeAlias(t) => {
            let gens: Vec<String> = t.generics.iter().map(|g| g.name.clone()).collect();
            d.line(
                depth,
                format!(
                    "TypeAlias {}{} = {}{}",
                    if t.is_pub { "pub " } else { "" },
                    t.name,
                    if gens.is_empty() {
                        String::new()
                    } else {
                        format!("<{}>", gens.join(","))
                    },
                    t.ty.render()
                ),
            );
        }
        Item::ExternType(t) => {
            d.line(
                depth,
                format!(
                    "ExternType {}{}",
                    if t.is_pub { "pub " } else { "" },
                    t.name
                ),
            );
        }
        Item::GlobalLet(g) => {
            let ty = g.ty.as_ref().map(|t| t.render()).unwrap_or("?".into());
            d.line(
                depth,
                format!(
                    "GlobalLet {}{}: {}",
                    if g.is_mut { "mut " } else { "" },
                    g.name,
                    ty
                ),
            );
            dump_expr(d, depth + 1, &g.value);
        }
    }
}

fn dump_fn(d: &mut Dumper, depth: usize, f: &FnDecl) {
    let ret = f.ret.as_ref().map(|t| t.render()).unwrap_or("()".into());
    d.line(
        depth,
        format!(
            "Fn {}{}{} params={} -> {}",
            if f.attrs.iter().any(|a| a.name == "test") {
                "#[test] "
            } else {
                ""
            },
            if f.is_pub { "pub " } else { "" },
            f.name,
            f.params.len(),
            ret
        ),
    );
    for p in &f.params {
        let what = match p.self_kind {
            Some(SelfKind::Value) => "self".to_string(),
            Some(SelfKind::Ref) => "&self".to_string(),
            Some(SelfKind::RefMut) => "&mut self".to_string(),
            Some(SelfKind::Static) => String::new(),
            None => {
                let n = p.name.clone().unwrap_or_default();
                let t = p.ty.as_ref().map(|t| t.render()).unwrap_or("?".into());
                format!("{}{}: {}", if p.is_mut { "mut " } else { "" }, n, t)
            }
        };
        d.line(depth + 1, format!("Param {what}"));
    }
    match &f.body {
        Some(b) => dump_block(d, depth + 1, b),
        // `extern fn` 没有函数体，dump 里显式标出来
        None => d.line(depth + 1, "extern 声明（无函数体）".to_string()),
    }
}

fn dump_block(d: &mut Dumper, depth: usize, b: &Block) {
    d.line(depth, format!("Block stmts={}", b.stmts.len()));
    for s in &b.stmts {
        dump_stmt(d, depth + 1, s);
    }
}

fn dump_stmt(d: &mut Dumper, depth: usize, s: &Stmt) {
    match &s.kind {
        StmtKind::Let {
            pat,
            ty,
            init,
            is_mut,
        } => {
            let t = ty.as_ref().map(|t| t.render()).unwrap_or("?".into());
            d.line(
                depth,
                format!(
                    "Let {}{}: {}",
                    if *is_mut { "mut " } else { "" },
                    pat_text(pat),
                    t
                ),
            );
            dump_expr(d, depth + 1, init);
        }
        StmtKind::Defer(e) => {
            d.line(depth, "Defer");
            dump_expr(d, depth + 1, e);
        }
        StmtKind::ErrDefer(e) => {
            d.line(depth, "ErrDefer");
            dump_expr(d, depth + 1, e);
        }
        StmtKind::Assign { place, op, value } => {
            let op = match op {
                AssignOp::Assign => "=",
                AssignOp::Add => "+=",
                AssignOp::Sub => "-=",
                AssignOp::Mul => "*=",
                AssignOp::Div => "/=",
            };
            d.line(depth, format!("Assign {op}"));
            dump_expr(d, depth + 1, place);
            dump_expr(d, depth + 1, value);
        }
        StmtKind::Return(e) => {
            d.line(depth, "Return");
            if let Some(e) = e {
                dump_expr(d, depth + 1, e);
            }
        }
        StmtKind::Break { label, value } => {
            let head = match label {
                Some(l) => format!("Break '{l}"),
                None => "Break".to_string(),
            };
            if let Some(v) = value {
                d.line(depth, head);
                dump_expr(d, depth + 1, v);
            } else {
                d.line(depth, head);
            }
        }
        StmtKind::Continue { label } => {
            let head = match label {
                Some(l) => format!("Continue '{l}"),
                None => "Continue".to_string(),
            };
            d.line(depth, head);
        }
        StmtKind::While { label, cond, body } => {
            let head = match label {
                Some(l) => format!("While '{l}"),
                None => "While".to_string(),
            };
            d.line(depth, head);
            dump_expr(d, depth + 1, cond);
            dump_block(d, depth + 1, body);
        }
        StmtKind::Loop { label, body } => {
            let head = match label {
                Some(l) => format!("Loop '{l}"),
                None => "Loop".to_string(),
            };
            d.line(depth, head);
            dump_block(d, depth + 1, body);
        }
        StmtKind::For {
            label,
            pat,
            index_pat,
            iter,
            body,
        } => {
            let mut head = match index_pat {
                Some(ip) => format!("For {}, {}", pat_text(ip), pat_text(pat)),
                None => format!("For {}", pat_text(pat)),
            };
            if let Some(l) = label {
                head = format!("'{l}: {head}");
            }
            d.line(depth, head);
            dump_expr(d, depth + 1, iter);
            dump_block(d, depth + 1, body);
        }
        StmtKind::Expr { expr, semi } => {
            d.line(depth, if *semi { "ExprStmt ;" } else { "ExprStmt" });
            dump_expr(d, depth + 1, expr);
        }
    }
}

fn dump_expr(d: &mut Dumper, depth: usize, e: &Expr) {
    match &e.kind {
        ExprKind::Int { raw, suffix } => {
            let s = match suffix {
                Some(s) => format!("Int {raw}{s}"),
                None => format!("Int {raw}"),
            };
            d.line(depth, s);
        }
        ExprKind::Float { raw, suffix } => {
            let s = match suffix {
                Some(s) => format!("Float {raw}{s}"),
                None => format!("Float {raw}"),
            };
            d.line(depth, s);
        }
        ExprKind::Str(s) => d.line(depth, format!("Str {s:?}")),
        ExprKind::Char(c) => d.line(depth, format!("Char {c:?}")),
        ExprKind::Byte(b) => d.line(depth, format!("Byte {b}")),
        ExprKind::Bool(b) => d.line(depth, format!("Bool {b}")),
        ExprKind::Path(p) => d.line(depth, format!("Path {}", p.join("::"))),
        ExprKind::GenericPath { path, args } => d.line(
            depth,
            format!(
                "GenericPath {}<{}>",
                path.join("::"),
                args.iter()
                    .map(|a| a.render())
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        ),
        ExprKind::SelfExpr => d.line(depth, "Self"),
        ExprKind::Unary { op, expr } => {
            d.line(depth, format!("Unary {}", op.text()));
            dump_expr(d, depth + 1, expr);
        }
        ExprKind::Binary { op, lhs, rhs } => {
            d.line(depth, format!("Binary {}", op.text()));
            dump_expr(d, depth + 1, lhs);
            dump_expr(d, depth + 1, rhs);
        }
        ExprKind::Call { callee, args, .. } => {
            d.line(depth, format!("Call args={}", args.len()));
            dump_expr(d, depth + 1, callee);
            for a in args {
                dump_expr(d, depth + 1, a);
            }
        }
        ExprKind::Index { base, index } => {
            d.line(depth, "Index");
            dump_expr(d, depth + 1, base);
            dump_expr(d, depth + 1, index);
        }
        ExprKind::Slice {
            base,
            lo,
            hi,
            inclusive,
        } => {
            d.line(depth, format!("Slice inclusive={inclusive}"));
            dump_expr(d, depth + 1, base);
            if let Some(lo) = lo {
                dump_expr(d, depth + 1, lo);
            }
            if let Some(hi) = hi {
                dump_expr(d, depth + 1, hi);
            }
        }
        ExprKind::Field { base, name } => {
            d.line(depth, format!("Field .{name}"));
            dump_expr(d, depth + 1, base);
        }
        ExprKind::Try(e) => {
            d.line(depth, "Try");
            dump_expr(d, depth + 1, e);
        }
        ExprKind::OrElse { operand, block, .. } => {
            d.line(depth, "OrElse");
            dump_expr(d, depth + 1, operand);
            dump_block(d, depth + 1, block);
        }
        ExprKind::Raise(inner) => {
            d.line(depth, "Raise");
            dump_expr(d, depth + 1, inner);
        }
        ExprKind::Catch {
            operand,
            bind,
            block,
        } => {
            d.line(
                depth,
                format!("Catch bind={}", bind.clone().unwrap_or_else(|| "-".into())),
            );
            dump_expr(d, depth + 1, operand);
            dump_block(d, depth + 1, block);
        }
        ExprKind::Cast { expr, ty } => {
            d.line(depth, format!("Cast as {}", ty.render()));
            dump_expr(d, depth + 1, expr);
        }
        ExprKind::Tuple(items) => {
            d.line(depth, format!("Tuple len={}", items.len()));
            for i in items {
                dump_expr(d, depth + 1, i);
            }
        }
        ExprKind::Array(items) => {
            d.line(depth, format!("Array len={}", items.len()));
            for i in items {
                dump_expr(d, depth + 1, i);
            }
        }
        ExprKind::JsonObject(fields) => {
            d.line(depth, format!("JsonObject len={}", fields.len()));
            for (k, v) in fields {
                d.line(depth + 1, format!("Field {k:?}"));
                dump_expr(d, depth + 2, v);
            }
        }
        ExprKind::ArrayRepeat { elem, count } => {
            d.line(depth, "ArrayRepeat");
            dump_expr(d, depth + 1, elem);
            dump_expr(d, depth + 1, count);
        }
        ExprKind::Block(b) => dump_block(d, depth, b),
        ExprKind::Loop { label, body } => {
            let head = match label {
                Some(l) => format!("LoopExpr '{l}"),
                None => "LoopExpr".to_string(),
            };
            d.line(depth, head);
            dump_block(d, depth + 1, body);
        }
        ExprKind::If {
            cond,
            then_block,
            else_,
        } => {
            d.line(depth, "If");
            dump_expr(d, depth + 1, cond);
            dump_block(d, depth + 1, then_block);
            if let Some(e) = else_ {
                d.line(depth + 1, "Else");
                dump_expr(d, depth + 2, e);
            }
        }
        ExprKind::Match { scrutinee, arms } => {
            d.line(depth, format!("Match arms={}", arms.len()));
            dump_expr(d, depth + 1, scrutinee);
            for arm in arms {
                d.line(depth + 1, format!("Arm {}", pat_text(&arm.pat)));
                dump_expr(d, depth + 2, &arm.body);
            }
        }
        ExprKind::Closure { params, ret, body } => {
            let r = ret.as_ref().map(|t| t.render()).unwrap_or("?".into());
            d.line(depth, format!("Closure params={} -> {}", params.len(), r));
            for p in params {
                let what = match p.self_kind {
                    Some(k) => format!("{k:?}"),
                    None => {
                        let n = p.name.clone().unwrap_or_default();
                        let t = p.ty.as_ref().map(|t| t.render()).unwrap_or("?".into());
                        format!("{n}: {t}")
                    }
                };
                d.line(depth + 1, format!("Param {what}"));
            }
            match body {
                ClosureBody::Expr(e) => dump_expr(d, depth + 1, e),
                ClosureBody::Block(b) => dump_block(d, depth + 1, b),
            }
        }
        ExprKind::SpawnThread { body } => {
            d.line(depth, "SpawnThread");
            dump_expr(d, depth + 1, body);
        }
        ExprKind::Spawn { body } => {
            d.line(depth, "Spawn");
            dump_expr(d, depth + 1, body);
        }
        ExprKind::SpawnBlocking { body } => {
            d.line(depth, "SpawnBlocking");
            dump_expr(d, depth + 1, body);
        }
        ExprKind::TaskGroup { body } => {
            d.line(depth, "TaskGroup");
            dump_block(d, depth + 1, body);
        }
        ExprKind::Await { base } => {
            d.line(depth, "Await");
            dump_expr(d, depth + 1, base);
        }
        ExprKind::StructLit { path, fields, rest } => {
            d.line(depth, format!("StructLit {}", path.join("::")));
            for f in fields {
                match &f.value {
                    Some(v) => {
                        d.line(depth + 1, format!("Field {}", f.name));
                        dump_expr(d, depth + 2, v);
                    }
                    None => d.line(depth + 1, format!("Field {} (shorthand)", f.name)),
                }
            }
            if let Some(r) = rest {
                d.line(depth + 1, "Rest");
                dump_expr(d, depth + 2, r);
            }
        }
        ExprKind::Group(inner) => {
            d.line(depth, "Group");
            dump_expr(d, depth + 1, inner);
        }
        ExprKind::Range { lo, hi, inclusive } => {
            d.line(depth, format!("Range inclusive={inclusive}"));
            if let Some(lo) = lo {
                dump_expr(d, depth + 1, lo);
            }
            if let Some(hi) = hi {
                dump_expr(d, depth + 1, hi);
            }
        }
        ExprKind::Dsl { prefix, .. } => {
            d.line(depth, format!("Dsl {prefix}"));
        }
    }
}

pub fn pat_text(p: &Pat) -> String {
    match p {
        Pat::Wild => "_".to_string(),
        Pat::Binding(n, _) => n.clone(),
        Pat::Range {
            lo, hi, inclusive, ..
        } => {
            let dots = if *inclusive { "..=" } else { ".." };
            match (lo, hi) {
                (Some(l), Some(h)) => format!("{}{}{}", expr_text(l), dots, expr_text(h)),
                (Some(l), None) => format!("{}..", expr_text(l)),
                (None, Some(h)) => format!("{}{}", dots, expr_text(h)),
                (None, None) => "..".to_string(),
            }
        }
        Pat::Literal(e) => match &e.kind {
            ExprKind::Int { raw, .. } => raw.clone(),
            ExprKind::Float { raw, suffix } => match suffix {
                Some(s) => format!("{raw}{s}"),
                None => raw.clone(),
            },
            ExprKind::Str(s) => format!("{s:?}"),
            ExprKind::Char(c) => format!("{c:?}"),
            ExprKind::Byte(b) => format!("{b}"),
            ExprKind::Bool(b) => b.to_string(),
            _ => "<literal>".to_string(),
        },
        Pat::Tuple(items) => {
            let mut s = String::from("(");
            for (i, p) in items.iter().enumerate() {
                if i > 0 {
                    s.push_str(", ");
                }
                s.push_str(&pat_text(p));
            }
            s.push(')');
            s
        }
        Pat::Array {
            items,
            rest,
            rest_name,
        } => {
            let rest_at = rest.unwrap_or(items.len());
            let rest_text = match rest_name {
                Some((name, _)) => format!("..{name}"),
                None => "..".to_string(),
            };
            let mut s = String::from("[");
            for (i, p) in items.iter().enumerate() {
                if i > 0 {
                    s.push_str(", ");
                }
                if i == rest_at {
                    s.push_str(&rest_text);
                    s.push_str(", ");
                }
                s.push_str(&pat_text(p));
            }
            if rest_at == items.len() {
                if !items.is_empty() {
                    s.push_str(", ");
                }
                s.push_str(&rest_text);
            }
            s.push(']');
            s
        }
        Pat::Variant { path, fields, rest } => {
            let mut s = path.join("::");
            if let Some(fs) = fields {
                s.push('(');
                for (i, p) in fs.iter().enumerate() {
                    if i > 0 {
                        s.push_str(", ");
                    }
                    s.push_str(&pat_text(p));
                }
                if *rest {
                    if !fs.is_empty() {
                        s.push_str(", ");
                    }
                    s.push_str("..");
                }
                s.push(')');
            } else if *rest {
                s.push_str("(..)");
            }
            s
        }
        Pat::Struct { path, fields, rest } => {
            let mut s = path.join("::");
            s.push_str("{ ");
            let mut first = true;
            for (name, p) in fields {
                if !first {
                    s.push_str(", ");
                }
                first = false;
                match p {
                    Pat::Binding(n, _) if n == name => s.push_str(name),
                    _ => {
                        s.push_str(name);
                        s.push_str(": ");
                        s.push_str(&pat_text(p));
                    }
                }
            }
            if *rest {
                if !first {
                    s.push_str(", ");
                }
                s.push_str("..");
            }
            s.push_str(" }");
            s
        }
        Pat::JsonObject { fields, rest } => {
            let mut s = String::from("{ ");
            let mut first = true;
            for (key, optional, p) in fields {
                if !first {
                    s.push_str(", ");
                }
                first = false;
                let q = if *optional { "?" } else { "" };
                let kt = match key {
                    JsonPatKey::Str(k) => format!("{k:?}"),
                    JsonPatKey::Path(p, _) => p.join("::"),
                };
                s.push_str(&format!("{kt}{q}: {}", pat_text(p)));
            }
            if *rest {
                if !first {
                    s.push_str(", ");
                }
                s.push_str("..");
            }
            s.push_str(" }");
            s
        }
        Pat::As { pat, name, .. } => format!("{} as {}", pat_text(pat), name),
        Pat::With { pat, defaults } => {
            let ds = defaults
                .iter()
                .map(|(n, e, _)| format!("{n} = {}", expr_text(e)))
                .collect::<Vec<_>>()
                .join(", ");
            format!("({} with {ds})", pat_text(pat))
        }
        Pat::Or(parts) => parts.iter().map(pat_text).collect::<Vec<_>>().join(" | "),
    }
}

trait IntoProgram {
    fn into_program(self) -> Program;
}

impl IntoProgram for Vec<Item> {
    fn into_program(self) -> Program {
        Program {
            items: self,
            pkg_deps: Vec::new(),
            pkg_prefixes: Vec::new(),
        }
    }
}

/// 把类型体内声明的方法展开成 `impl Type { … }`。
///
/// 规范 §2.1 / §3.2 的 `drop()` 写在 `struct` 体内，而编译器的其余阶段
/// （语义登记、代码生成、泛型实例化）只认 `impl` 块。这里在解析出口做一次
/// 纯语法改写：方法体原样搬过去，位置信息不变，后续阶段不必知道两种写法。
pub fn lower_struct_methods(prog: Program) -> Program {
    let mut items = Vec::with_capacity(prog.items.len());
    for item in prog.items {
        match item {
            Item::Struct(s) => {
                let target = Type::Path {
                    path: vec![s.name.clone()],
                    args: s
                        .generics
                        .iter()
                        .map(|g| Type::Path {
                            path: vec![g.name.clone()],
                            args: Vec::new(),
                        })
                        .collect(),
                };
                let methods = s.methods.clone();
                let span = s.span;
                items.push(Item::Struct(s));
                if !methods.is_empty() {
                    items.push(Item::Impl(ImplBlock {
                        span,
                        generics: Vec::new(),
                        target,
                        trait_path: None,
                        methods,
                        derived: false,
                        assocs: Vec::new(),
                    }));
                }
            }
            Item::Mod(m) => {
                let inner = ModDecl {
                    span: m.span,
                    name: m.name,
                    items: m.items.map(|items| {
                        lower_struct_methods(Program {
                            items,
                            pkg_deps: Vec::new(),
                            pkg_prefixes: Vec::new(),
                        })
                        .items
                    }),
                };
                items.push(Item::Mod(inner));
            }
            other => items.push(other),
        }
    }
    Program {
        items,
        pkg_deps: Vec::new(),
        pkg_prefixes: Vec::new(),
    }
}

/// 生命周期方法的接收者归一化。
///
/// 规范 §2.1 规定 `drop()` 写成「无参、体内用 self」的形式（语义等价
/// `fn drop(&mut self)`），§13 的示例里 `fn close()` 也是这个写法。编译器其余
/// 阶段只认显式接收者，所以这里在解析出口补一个隐含的 `&mut self`：
/// 只对 `drop` / `close` 且参数表为空的声明生效，用户显式写接收者时保持原样。
pub fn normalize_lifecycle_methods(prog: Program) -> Program {
    fn fix(m: &mut FnDecl) {
        let lifecycle = m.name == "drop" || m.name == "close";
        if !lifecycle || !m.params.is_empty() {
            return;
        }
        m.params.push(Param {
            name: None,
            self_kind: Some(SelfKind::RefMut),
            is_mut: false,
            ty: None,
            ty_span: None,
            span: Span::default(),
            label: false,
            optional: false,
            default: None,
        });
    }
    fn walk(items: Vec<Item>) -> Vec<Item> {
        items
            .into_iter()
            .map(|item| match item {
                Item::Impl(mut b) => {
                    for m in &mut b.methods {
                        fix(m);
                    }
                    Item::Impl(b)
                }
                Item::Mod(m) => Item::Mod(ModDecl {
                    span: m.span,
                    name: m.name,
                    items: m.items.map(walk),
                }),
                other => other,
            })
            .collect()
    }
    walk(prog.items).into_program()
}
